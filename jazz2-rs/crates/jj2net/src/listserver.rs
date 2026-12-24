//! Registration on the public JJ2 server lists (TCP port 10054, the protocol of the
//! community list server "j2lsnek", which the JJ2 and JJ2+ list mirrors run).
//!
//! The game server connects, sends one 42-byte packet and keeps the connection open:
//!   0..2   game port, u16 LE
//!   2..32  name, 30 bytes ASCII (zero padded)
//!   32..35 unused (zero)
//!   35     players
//!   36     max players
//!   37     flags: bit 0 private, bits 1-5 list mode (1 battle, 2 treasure, 3 ctf, 4 race, 5 coop), bit 7 JJ2+ only
//!   38..42 version, 4 bytes ASCII ("24  " = 1.24)
//! Later 2-byte updates: [0, players], [1, mode], [3, max], [4, private], [5, plus only];
//! a name update is [2, name 32 bytes]. The list sends a single 0 byte after 32 s without
//! traffic and delists when the connection closes. It refuses more than two servers per address
//! and a relisting while the old entry is still there ("/!\ GURU MEDITATION /!\ " + reason).
//!
//! The mirrors share their lists, so one registration is enough: the hosts are tried in order and
//! the next one is used only when a connection fails. Registration is over IPv4 only (the lists
//! are IPv4); an IPv6 listener of the game server is not advertised.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const LIST_PORT: u16 = 10054;
/// The list servers in the order they are tried.
pub const DEFAULT_LISTS: [&str; 3] = ["list.jj2.plus", "list.digiex.net", "list.pukenukem.com"];

pub const MODE_BATTLE: u8 = 1;
pub const MODE_TREASURE: u8 = 2;
pub const MODE_CTF: u8 = 3;
pub const MODE_RACE: u8 = 4;
pub const MODE_COOP: u8 = 5;

/// The list's mode number for a JJ2 game mode (0 when the list has none).
pub fn list_mode(m: crate::GameMode) -> u8 {
    use crate::GameMode::*;
    match m {
        Battle => MODE_BATTLE,
        Treasure => MODE_TREASURE,
        Ctf => MODE_CTF,
        Race => MODE_RACE,
        Coop => MODE_COOP,
        _ => 0,
    }
}

#[derive(Clone, Debug)]
pub struct Listing {
    pub port: u16,
    pub name: String,
    pub max_players: u8,
    pub mode: u8,
    pub private: bool,
    pub plus_only: bool,
}

/// Printable ASCII only, at most `len` bytes, zero padded (the list strips what it does not like anyway).
fn name_bytes(name: &str, len: usize) -> Vec<u8> {
    let mut v: Vec<u8> = name.bytes().filter(|b| (0x20..0x7f).contains(b) && !b"#%&[]^{}~".contains(b)).take(len).collect();
    v.resize(len, 0);
    v
}

pub fn register_packet(l: &Listing, players: u8) -> [u8; 42] {
    let mut p = [0u8; 42];
    p[0..2].copy_from_slice(&l.port.to_le_bytes());
    p[2..32].copy_from_slice(&name_bytes(&l.name, 30));
    p[35] = players.min(32);
    p[36] = l.max_players.min(32);
    p[37] = (l.private as u8) | ((l.mode & 31) << 1) | if l.plus_only { 0x80 } else { 0 };
    p[38..42].copy_from_slice(b"24  ");
    p
}

/// Keeps a listing alive on a background thread; dropping it closes the connection (delists).
pub struct Lister {
    players: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
    status: Arc<Mutex<String>>,
}

impl Lister {
    pub fn start(listing: Listing, hosts: Vec<String>) -> Lister {
        let players = Arc::new(AtomicU8::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(String::from("starting")));
        let (p, s, st) = (players.clone(), stop.clone(), status.clone());
        let _ = thread::Builder::new().name("jj2 list".into()).spawn(move || run(listing, hosts, p, s, st));
        Lister { players, stop, status }
    }
    pub fn set_players(&self, n: u8) {
        self.players.store(n, Ordering::Relaxed);
    }
    /// What the last attempt did ("listed on list.jj2.plus", an error the list sent, ...).
    pub fn status(&self) -> String {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl Drop for Lister {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn set(st: &Mutex<String>, s: String) {
    if let Ok(mut g) = st.lock() {
        if *g != s {
            eprintln!("list: {s}");
            *g = s;
        }
    }
}

fn sleep_unless_stopped(stop: &AtomicBool, d: Duration) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        thread::sleep(Duration::from_millis(200));
    }
    !stop.load(Ordering::Relaxed)
}

fn run(l: Listing, hosts: Vec<String>, players: Arc<AtomicU8>, stop: Arc<AtomicBool>, st: Arc<Mutex<String>>) {
    let mut i = 0usize;
    loop {
        if hosts.is_empty() || stop.load(Ordering::Relaxed) {
            return;
        }
        let host = &hosts[i % hosts.len()];
        let wait = match session(&l, host, LIST_PORT, &players, &stop, &st) {
            // the list closed a working listing: relist on the same host after a pause
            Ok(()) => Duration::from_secs(30),
            Err(e) => {
                set(&st, format!("{host}: {e}"));
                i += 1;
                // refused by the list itself (too many servers, relisting too fast): wait longer
                if e.starts_with("refused") { Duration::from_secs(300) } else { Duration::from_secs(60) }
            }
        };
        if !sleep_unless_stopped(&stop, wait) {
            return;
        }
    }
}

fn session(l: &Listing, host: &str, port: u16, players: &AtomicU8, stop: &AtomicBool, st: &Mutex<String>) -> Result<(), String> {
    let addr: SocketAddr = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("lookup failed: {e}"))?
        .find(|a| a.is_ipv4())
        .ok_or("no IPv4 address")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(10)).map_err(|e| format!("connect: {e}"))?;
    let _ = s.set_nodelay(true);
    s.set_read_timeout(Some(Duration::from_millis(500))).map_err(|e| e.to_string())?;
    let mut sent = players.load(Ordering::Relaxed);
    s.write_all(&register_packet(l, sent)).map_err(|e| format!("send: {e}"))?;
    let mut listed = false;
    let start = Instant::now();
    let mut last_sent = Instant::now();
    let mut buf = [0u8; 512];
    let mut text = Vec::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(()); // dropping the stream delists
        }
        match s.read(&mut buf) {
            Ok(0) => {
                let t = String::from_utf8_lossy(&text).trim().to_string();
                return if t.contains("GURU MEDITATION") { Err(format!("refused: {t}")) } else if listed { Ok(()) } else { Err("closed".into()) };
            }
            Ok(n) => {
                // a lone 0 is the list's keepalive; anything else is an error text before it closes
                if !(n == 1 && buf[0] == 0) && text.len() < 1024 {
                    text.extend_from_slice(&buf[..n]);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => return Err(format!("read: {e}")),
        }
        // the list answers nothing on success: still open after 3 s means listed
        if !listed && start.elapsed() > Duration::from_secs(3) && text.is_empty() {
            listed = true;
            set(st, format!("listed on {host} ({addr})"));
        }
        let now = players.load(Ordering::Relaxed);
        // the player count, and the same count again as a lifesign every 20 s
        if now != sent || last_sent.elapsed() > Duration::from_secs(20) {
            s.write_all(&[0, now.min(32)]).map_err(|e| format!("send: {e}"))?;
            sent = now;
            last_sent = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn packet_layout() {
        let l = Listing { port: 10052, name: "Test [x] server with a very long name indeed".into(), max_players: 32, mode: MODE_CTF, private: true, plus_only: false };
        let p = register_packet(&l, 3);
        assert_eq!(&p[0..2], &[0x44, 0x27]);
        assert_eq!(&p[2..32], b"Test x server with a very long");
        assert_eq!((p[35], p[36], p[37]), (3, 32, 1 | 3 << 1));
        assert_eq!(&p[38..], b"24  ");
    }

    #[test]
    fn registers_updates_and_delists() {
        let ls = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = ls.local_addr().unwrap().port();
        let l = Listing { port: 10052, name: "T".into(), max_players: 8, mode: MODE_BATTLE, private: false, plus_only: false };
        let players = Arc::new(AtomicU8::new(1));
        let stop = Arc::new(AtomicBool::new(false));
        let (p2, s2) = (players.clone(), stop.clone());
        let h = thread::spawn(move || {
            let st = Mutex::new(String::new());
            let r = session(&l, "127.0.0.1", port, &p2, &s2, &st);
            (r, st.into_inner().unwrap())
        });
        let (mut c, _) = ls.accept().unwrap();
        let mut b = [0u8; 42];
        c.read_exact(&mut b).unwrap();
        assert_eq!((b[35], b[36], b[37]), (1, 8, 2));
        c.write_all(&[0]).unwrap(); // the list's keepalive is ignored
        players.store(2, Ordering::Relaxed);
        let mut u = [0u8; 2];
        c.read_exact(&mut u).unwrap();
        assert_eq!(u, [0, 2]);
        thread::sleep(Duration::from_millis(3600));
        stop.store(true, Ordering::Relaxed);
        let (r, st) = h.join().unwrap();
        assert!(r.is_ok());
        assert!(st.starts_with("listed"), "{st}");
        // the server closed the connection (that delists)
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert_eq!(c.read(&mut u).unwrap(), 0);
    }

    #[test]
    fn refusal_is_reported() {
        let ls = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = ls.local_addr().unwrap().port();
        let h = thread::spawn(move || {
            let (mut c, _) = ls.accept().unwrap();
            let mut b = [0u8; 42];
            c.read_exact(&mut b).unwrap();
            c.write_all(b"/!\\ GURU MEDITATION /!\\ Too many connections from this IP address").unwrap();
        });
        let l = Listing { port: 1, name: "T".into(), max_players: 8, mode: 1, private: false, plus_only: false };
        let r = session(&l, "127.0.0.1", port, &AtomicU8::new(0), &AtomicBool::new(false), &Mutex::new(String::new()));
        h.join().unwrap();
        assert!(r.unwrap_err().starts_with("refused"));
    }
}
