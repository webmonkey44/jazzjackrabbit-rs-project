//! The server side of the original protocol (plain 1.24, which 1.24 and JJ2+ clients both speak to a 1.24
//! server): lobby, join sequence, player list, chat, ping / query / password, player-state relay and game-event
//! relay. Non-blocking on std sockets, IPv4 and native IPv6 (both listening on the same port).
//!
//! The game decides what happens (hits, kills, pickups, scores, level cycle): it reads [`ServerEvent`]s from
//! [`Server::poll`] and sends its own records with [`Server::broadcast_events`]. Without a game on top the server
//! is a plain relay.
//!
//! Fair play and hardening (the wire stays as JJ2 has it): a client only speaks for its own players (records
//! naming another client's player are dropped), server-only event types from clients are dropped, names and chat
//! are cleaned of control bytes and capped, the TCP send buffer per client is capped (a client that stops
//! reading is dropped), connections per IP address are limited, a join must finish within `join_timeout`, and
//! UDP from unknown or flooding addresses is rate-limited.

use crate::tcp::{self, Frame, Framer, PlayerInfo};
use crate::udp::{self, Event, PlayerState};
use crate::{Dialect, GameMode, VERSION_124};
use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

/// Players per server: the player index is 5 bits wide.
pub const MAX_PLAYERS: usize = 32;
/// See keepalive_states()
const KEEPALIVE_EVERY: Duration = Duration::from_millis(70);
/// Client connections: sockets 1..=15 (socket 0 is the host).
pub const MAX_CLIENTS: usize = 15;
/// Local players per client (split screen).
pub const MAX_LOCAL: usize = 4;
/// Longest player name kept (JJ2's own limit is 20 visible characters plus colour codes).
pub const MAX_NAME: usize = 32;
/// Longest chat line relayed.
pub const MAX_CHAT: usize = 200;
/// Query replies per second, all senders together (list probers query once a minute, browsers a few times).
pub const QUERY_REPLIES_PER_SEC: u32 = 40;

#[derive(Clone)]
pub struct ServerConfig {
    pub name: String,
    /// Level file name as clients load it ("BATTLE1.j2l").
    pub level: String,
    pub level_crc: u32,
    pub tileset_crc: u32,
    pub mode: GameMode,
    pub max_score: u8,
    pub max_clients: usize,
    pub max_players: usize,
    /// Compared case-insensitively, as JJ2 does; 1..=14 bytes.
    pub password: Option<String>,
    pub port: u16,
    pub listen_v4: bool,
    pub listen_v6: bool,
    pub per_ip: usize,
    pub join_timeout: Duration,
    /// Bytes waiting to be sent to one client before it is dropped.
    pub max_send_buffer: usize,
    /// UDP datagrams per second accepted from one address.
    pub max_udp_per_sec: u32,
    /// CRC of the level's music file, in the JJ2+ tail of 0x10 (0 = none).
    pub music_crc: u32,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            name: "Jazz2 Extended".into(),
            level: "BATTLE1.j2l".into(),
            level_crc: 0,
            tileset_crc: 0,
            mode: GameMode::Battle,
            max_score: 10,
            max_clients: MAX_CLIENTS,
            max_players: MAX_PLAYERS,
            password: None,
            port: crate::GAME_PORT,
            listen_v4: true,
            listen_v6: true,
            per_ip: 3,
            join_timeout: Duration::from_secs(30),
            max_send_buffer: 256 * 1024,
            max_udp_per_sec: 400,
            music_crc: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientPhase {
    /// TCP connected, nothing or only the join request received.
    Connected,
    /// Server details sent, waiting for the joining details.
    Details,
    /// In the level (game start sent).
    Playing,
}

pub struct Client {
    pub socket: u8,
    pub addr: SocketAddr,
    pub phase: ClientPhase,
    pub version: [u8; 4],
    pub udp_port: u16,
    pub udp_addr: Option<SocketAddr>,
    /// (global player index, info), in local order.
    pub players: Vec<(u8, PlayerInfo)>,
    pub states: Vec<Option<PlayerState>>,
    tcp: TcpStream,
    framer: Framer,
    out: Vec<u8>,
    local_count: u8,
    first_player: u8,
    joined: Instant,
    last_heard: Instant,
    udp_seq: u8,
    /// A JJ2+ client (it sent the 0x3F hello): JJ2+ layouts on TCP, the Plus dialect on UDP.
    pub plus: bool,
    /// Per local player, the JJ2+ bytes of its 0x0E entry: the byte between team/character and fur, and the six
    /// bytes between fur and name (meaning not known yet; passed on as they came).
    plus_extra: Vec<(u8, [u8; 6])>,
    last_ping: Instant,
    /// the last 0x02 sent to it (a plain client alone would otherwise hear nothing on UDP)
    last_states: Instant,
}

impl Client {
    /// Milliseconds since anything (TCP or UDP) came from this client
    pub fn last_heard_ms(&self) -> u64 {
        self.last_heard.elapsed().as_millis() as u64
    }
    /// Seconds since it connected
    pub fn connected_secs(&self) -> u64 {
        self.joined.elapsed().as_secs()
    }
    pub fn owns(&self, player: u8) -> bool {
        self.players.iter().any(|(g, _)| *g == player)
    }
}

#[derive(Debug, Clone)]
pub enum ServerEvent {
    /// A client finished joining; its players are in the game.
    Joined { socket: u8, players: Vec<(u8, PlayerInfo)> },
    Left { socket: u8, players: Vec<u8>, reason: u8 },
    Chat { socket: u8, text: Vec<u8> },
    /// Event records a client sent for its own players (already relayed where JJ2 relays them).
    Events { socket: u8, events: Vec<Event> },
    /// Any other TCP packet from a playing client.
    Tcp { socket: u8, packet: tcp::Packet },
}

struct Rate {
    start: Instant,
    count: u32,
}

pub struct Server {
    pub config: ServerConfig,
    listeners: Vec<TcpListener>,
    udp: Vec<UdpSocket>,
    pub clients: HashMap<u8, Client>,
    /// Players that are not JJ2 clients (a bridge's players from another stack): socket -> player. JJ2 clients
    /// see them as players of a client with that socket; the bridge sends their states and events.
    pub virtuals: HashMap<u8, PlayerInfo>,
    /// Team scores for the extended query reply (red, blue, green, yellow); the game keeps them current.
    pub team_scores: [u8; 4],
    /// Query replies sent in the current second (start, count): a reply is up to 1.2 KB for a 5-byte query, so
    /// spoofed queries could use the server as an amplifier; at most QUERY_REPLIES_PER_SEC go out.
    query_window: (Instant, u32),
    /// Addresses refused at connect with reason 12 (an admin's /ban); kept for this session only
    pub banned: HashMap<IpAddr, String>,
    pending: std::collections::VecDeque<ServerEvent>,
    password_ok: HashMap<IpAddr, Instant>,
    udp_rate: HashMap<IpAddr, Rate>,
    started: Instant,
    /// Per-session value in the JJ2+ tail of 0x10; JJ2+ clients bind their UDP with its second half (0x09).
    nonce: [u8; 8],
    upnp: Option<crate::upnp::Forward>,
    lister: Option<crate::listserver::Lister>,
}

/// Maps an IPv4-mapped IPv6 address back to IPv4, so one client has one key.
fn norm(a: SocketAddr) -> SocketAddr {
    if let SocketAddr::V6(v6) = a {
        if let Some(v4) = v6.ip().to_ipv4_mapped() {
            return SocketAddr::from((v4, v6.port()));
        }
    }
    a
}

/// Keeps printable bytes (JJ2 text is Latin-1 with `|` / `§` colour codes, no control bytes), capped.
pub fn clean_text(b: &[u8], max: usize) -> Vec<u8> {
    b.iter().copied().filter(|&c| c >= 0x20 && c != 0x7F).take(max).collect()
}

impl Server {
    pub fn bind(config: ServerConfig) -> std::io::Result<Server> {
        let mut listeners = Vec::new();
        let mut udp = Vec::new();
        // IPv6 first and IPv6-only where the OS allows it is not reachable through std; binding IPv6 first and
        // then IPv4 works on Linux and Windows either way: if the IPv6 socket is dual-stack the IPv4 bind fails
        // and IPv4 clients arrive as mapped addresses (`norm`).
        if config.listen_v6 {
            if let Ok(l) = TcpListener::bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, config.port))) {
                listeners.push(l);
            }
            if let Ok(u) = UdpSocket::bind(SocketAddr::from((Ipv6Addr::UNSPECIFIED, config.port))) {
                udp.push(u);
            }
        }
        if config.listen_v4 {
            if let Ok(l) = TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, config.port))) {
                listeners.push(l);
            }
            if let Ok(u) = UdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, config.port))) {
                udp.push(u);
            }
        }
        if listeners.is_empty() || udp.is_empty() {
            return Err(std::io::Error::new(ErrorKind::AddrInUse, "cannot bind the game port"));
        }
        for l in &listeners {
            l.set_nonblocking(true)?;
        }
        for u in &udp {
            u.set_nonblocking(true)?;
        }
        Ok(Server {
            config,
            listeners,
            udp,
            clients: HashMap::new(),
            pending: Default::default(),
            password_ok: HashMap::new(),
            udp_rate: HashMap::new(),
            started: Instant::now(),
            nonce: session_nonce(),
            upnp: None,
            lister: None,
            virtuals: HashMap::new(),
            team_scores: [0; 4],
            query_window: (Instant::now(), 0),
            banned: HashMap::new(),
        })
    }

    /// The 23 bytes JJ2+ servers append to 0x10 (plain clients ignore them): the session nonce, the JJ2+
    /// version, a byte, the music CRC, four zero bytes and `00 01`, as captured from JJ2+ 6.6d servers.
    fn plus_tail(&self) -> Vec<u8> {
        let mut t = self.nonce.to_vec();
        t.extend_from_slice(&PLUS_VERSION);
        t.push(1);
        t.extend_from_slice(&self.config.music_crc.to_le_bytes());
        t.extend_from_slice(&[0, 0, 0, 0, 0, 1]);
        t
    }

    /// One player in the JJ2+ layout of 0x11 / 0x12 (without the socket byte): id, team/character, the extra
    /// byte, fur, seven bytes, name. Players of plain clients get the values a JJ2+ client sent for itself in
    /// the captures (the meaning of these bytes is not known yet).
    fn write_plus_player(&self, b: &mut Vec<u8>, socket: u8, info: &PlayerInfo) {
        let extra = self.clients.get(&socket).and_then(|c| {
            let local = c.players.iter().position(|(g, _)| *g == info.player_id)?;
            c.plus_extra.get(local).copied()
        });
        let (x, ext) = extra.unwrap_or((info.player_id, [0x11, info.player_id, 0x0A, 0x0D, 0, 0]));
        b.push(info.player_id);
        b.push(info.team_char);
        b.push(x);
        b.extend_from_slice(&info.fur);
        b.extend_from_slice(&ext);
        b.push(0);
        b.extend_from_slice(&info.name);
        b.push(0);
    }

    /// Asks the router (UPnP) to forward the game port, TCP and UDP; runs in the background and quietly does
    /// nothing without a UPnP router. The mapping is removed when the server is dropped.
    pub fn forward_ports(&mut self) {
        let port = self.local_port();
        self.upnp = Some(crate::upnp::Forward::start(vec![(crate::upnp::Proto::Tcp, port), (crate::upnp::Proto::Udp, port)], "JJ2 server"));
    }

    /// Registers the server on the public JJ2 lists (IPv4; see `listserver`). A password makes the listing private.
    pub fn list_publicly(&mut self, hosts: Vec<String>) {
        let l = crate::listserver::Listing {
            port: self.local_port(),
            name: self.config.name.clone(),
            max_players: self.config.max_players.min(32) as u8,
            mode: crate::listserver::list_mode(self.config.mode),
            private: self.config.password.is_some(),
            plus_only: false,
        };
        let lister = crate::listserver::Lister::start(l, hosts);
        lister.set_players(self.player_count().min(255) as u8);
        self.lister = Some(lister);
    }

    pub fn list_status(&self) -> Option<String> {
        self.lister.as_ref().map(|l| l.status())
    }

    pub fn upnp_state(&self) -> Option<crate::upnp::ForwardState> {
        self.upnp.as_ref().map(|f| f.state())
    }

    pub fn local_port(&self) -> u16 {
        self.listeners.first().and_then(|l| l.local_addr().ok()).map(|a| a.port()).unwrap_or(0)
    }

    pub fn player_count(&self) -> usize {
        self.clients.values().map(|c| c.players.len()).sum::<usize>() + self.virtuals.len()
    }

    fn used_players(&self) -> Vec<u8> {
        self.clients.values().flat_map(|c| c.players.iter().map(|(g, _)| *g)).chain(self.virtuals.values().map(|p| p.player_id)).collect()
    }

    /// Adds a player that is not a JJ2 client (see `virtuals`): every JJ2 client is told it joined. Returns its
    /// (socket, player), or None when the server is full.
    pub fn add_virtual(&mut self, name: &[u8], team_char: u8, fur: [u8; 4]) -> Option<(u8, u8)> {
        let socket = (1..=MAX_CLIENTS as u8).find(|i| !self.clients.contains_key(i) && !self.virtuals.contains_key(i))?;
        let g = self.free_players(1)?;
        let taken: Vec<Vec<u8>> = self.clients.values().flat_map(|c| c.players.iter().map(|(_, p)| p.name.clone())).chain(self.virtuals.values().map(|p| p.name.clone())).collect();
        let name = clean_text(name, MAX_NAME - 1);
        let name = unique_name(if name.is_empty() { b"Player".to_vec() } else { name }, &taken);
        let info = PlayerInfo { player_id: g, team_char: team_char & 0x13, fur, name };
        self.virtuals.insert(socket, info.clone());
        let plain = tcp::Packet::JoinNotify { socket, players: vec![info.clone()] };
        let plus = {
            let mut b = vec![socket, 1];
            self.write_plus_player(&mut b, socket, &info);
            tcp::Packet::Raw { id: tcp::id::JOIN_NOTIFY, payload: b }
        };
        let all: Vec<(u8, bool)> = self.clients.iter().filter(|(_, c)| c.phase == ClientPhase::Playing).map(|(&o, c)| (o, c.plus)).collect();
        for (o, is_plus) in all {
            self.send_tcp(o, if is_plus { &plus } else { &plain });
        }
        Some((socket, g))
    }

    /// Removes a virtual player: the JJ2 clients see it leave.
    pub fn remove_virtual(&mut self, socket: u8) {
        if self.virtuals.remove(&socket).is_none() {
            return;
        }
        let note = tcp::Packet::Disconnect { reason: tcp::reason::CONNECTION_LOST, socket, version: VERSION_124 };
        let all: Vec<u8> = self.clients.iter().filter(|(_, c)| c.phase == ClientPhase::Playing).map(|(&s, _)| s).collect();
        for o in all {
            self.send_tcp(o, &note);
        }
    }

    /// States of virtual players to every JJ2 client
    pub fn send_virtual_states(&mut self, states: Vec<(u8, PlayerState)>) {
        if !states.is_empty() {
            self.relay_states(u8::MAX, 0, states);
        }
    }

    /// A chat line from a virtual player
    pub fn virtual_chat(&mut self, socket: u8, text: &str) {
        let text = clean_text(text.as_bytes(), MAX_CHAT);
        let team = self.virtuals.get(&socket).map(|p| p.team()).unwrap_or(0);
        let p = tcp::Packet::Chat { from: (socket & 15) | team << 4, sep: 0x20, text };
        let all: Vec<u8> = self.clients.iter().filter(|(_, c)| c.phase == ClientPhase::Playing).map(|(&o, _)| o).collect();
        for o in all {
            self.send_tcp(o, &p);
        }
    }

    /// The first index of `n` consecutive free players (the join protocol hands out one first index).
    fn free_players(&self, n: usize) -> Option<u8> {
        let used = self.used_players();
        let max = self.config.max_players.min(MAX_PLAYERS);
        // Index 0 is the host's in JJ2; a dedicated server leaves it unused, as JJ2+ does.
        (1..max).find(|&s| s + n <= max && (s..s + n).all(|i| !used.contains(&(i as u8)))).map(|s| s as u8)
    }

    fn send_tcp(&mut self, socket: u8, p: &tcp::Packet) {
        let max = self.config.max_send_buffer;
        let Some(c) = self.clients.get_mut(&socket) else { return };
        c.out.extend_from_slice(&p.to_frame(false).encode());
        if c.out.len() > max {
            self.drop_client(socket, tcp::reason::CONNECTION_LOST);
        }
    }

    fn send_udp_to(&self, to: SocketAddr, id: u8, body: &[u8]) {
        let d = udp::seal(id, body);
        for u in &self.udp {
            let local_v6 = u.local_addr().map(|a| a.is_ipv6()).unwrap_or(false);
            let target = match (to, local_v6) {
                (SocketAddr::V4(v4), true) if self.udp.len() == 1 => SocketAddr::from((v4.ip().to_ipv6_mapped(), v4.port())),
                (t, _) => t,
            };
            if target.is_ipv6() == local_v6 && u.send_to(&d, target).is_ok() {
                return;
            }
        }
    }

    pub fn drop_client(&mut self, socket: u8, reason: u8) {
        let Some(mut c) = self.clients.remove(&socket) else { return };
        // Best effort: tell the client why
        let bye = tcp::Packet::Disconnect { reason, socket, version: VERSION_124 }.to_frame(false).encode();
        c.out.extend_from_slice(&bye);
        let _ = c.tcp.set_nonblocking(true);
        let _ = c.tcp.write(&c.out);
        let _ = c.tcp.shutdown(std::net::Shutdown::Both);
        if c.phase == ClientPhase::Playing {
            // The others see "%s was kicked off" style messages for reason 11/12 and drop the players otherwise
            let note = tcp::Packet::Disconnect { reason, socket, version: VERSION_124 };
            let others: Vec<u8> = self.clients.iter().filter(|(_, o)| o.phase == ClientPhase::Playing).map(|(&s, _)| s).collect();
            for o in others {
                self.send_tcp(o, &note);
            }
        }
        self.pending.push_back(ServerEvent::Left { socket, players: c.players.iter().map(|(g, _)| *g).collect(), reason });
    }

    /// Sends event records from the game (the server's own records: hits, kills, scores...) to every playing
    /// client, or to all but `except`.
    pub fn broadcast_events(&mut self, events: &[Event], except: Option<u8>) {
        let targets: Vec<u8> = self
            .clients
            .iter()
            .filter(|(&s, c)| c.phase == ClientPhase::Playing && Some(s) != except && c.udp_addr.is_some())
            .map(|(&s, _)| s)
            .collect();
        for chunk in pack_events(events) {
            for &t in &targets {
                let Some(c) = self.clients.get_mut(&t) else { continue };
                let seq = c.udp_seq;
                c.udp_seq = c.udp_seq.wrapping_add(1);
                // JJ2+ servers put 3 after the seq when talking to JJ2+ clients (captured; meaning unknown)
                let plus_word = if c.plus { Some(3) } else { None };
                let addr = c.udp_addr.unwrap();
                let p = udp::Packet::Events { server: true, seq, plus_word, events: chunk.clone() };
                self.send_udp_to(addr, udp::id::SERVER_EVENTS, &p.body());
            }
        }
    }

    /// A chat line from the server (socket 0) to everyone.
    pub fn say(&mut self, text: &str) {
        let p = tcp::Packet::Chat { from: 0, sep: 0x20, text: text.bytes().filter(|&c| c >= 0x20).take(MAX_CHAT).collect() };
        let all: Vec<u8> = self.clients.iter().filter(|(_, c)| c.phase == ClientPhase::Playing).map(|(&s, _)| s).collect();
        for s in all {
            self.send_tcp(s, &p);
        }
    }

    /// Sends a raw TCP packet to one client (for the game: level cycle, events update, player sync).
    pub fn send_packet(&mut self, socket: u8, p: &tcp::Packet) {
        self.send_tcp(socket, p);
    }

    pub fn poll(&mut self) -> Option<ServerEvent> {
        if let Some(e) = self.pending.pop_front() {
            return Some(e);
        }
        self.accept();
        self.read_tcp();
        self.read_udp();
        self.plus_pings();
        self.keepalive_states();
        self.flush();
        self.housekeeping();
        self.pending.pop_front()
    }

    fn accept(&mut self) {
        let mut new = Vec::new();
        for l in &self.listeners {
            while let Ok((s, a)) = l.accept() {
                new.push((s, norm(a)));
            }
        }
        for (s, a) in new {
            let same_ip = self.clients.values().filter(|c| c.addr.ip() == a.ip()).count();
            let socket = (1..=self.config.max_clients.min(MAX_CLIENTS) as u8).find(|i| !self.clients.contains_key(i) && !self.virtuals.contains_key(i));
            let reason = if self.banned.contains_key(&a.ip()) {
                Some(tcp::reason::BANNED)
            } else if same_ip >= self.config.per_ip || socket.is_none() {
                Some(tcp::reason::SERVER_FULL)
            } else {
                None
            };
            if s.set_nonblocking(true).is_err() {
                continue;
            }
            let _ = s.set_nodelay(true);
            if let Some(r) = reason {
                let mut s = s;
                let _ = s.write(&tcp::Packet::Disconnect { reason: r, socket: 0, version: VERSION_124 }.to_frame(false).encode());
                continue;
            }
            let socket = socket.unwrap();
            let now = Instant::now();
            self.clients.insert(
                socket,
                Client {
                    socket,
                    addr: a,
                    phase: ClientPhase::Connected,
                    version: [0; 4],
                    udp_port: 0,
                    udp_addr: None,
                    players: Vec::new(),
                    states: Vec::new(),
                    tcp: s,
                    framer: Framer::new(),
                    out: Vec::new(),
                    local_count: 0,
                    first_player: 0,
                    joined: now,
                    last_heard: now,
                    udp_seq: 0,
                    plus: false,
                    plus_extra: Vec::new(),
                    last_ping: now,
                    last_states: now,
                },
            );
        }
    }

    fn read_tcp(&mut self) {
        let sockets: Vec<u8> = self.clients.keys().copied().collect();
        let mut buf = [0u8; 4096];
        for s in sockets {
            let mut frames = Vec::new();
            let mut closed = None;
            if let Some(c) = self.clients.get_mut(&s) {
                // Bounded per poll so one fast sender can't starve the others
                for _ in 0..16 {
                    match c.tcp.read(&mut buf) {
                        Ok(0) => {
                            closed = Some(tcp::reason::CONNECTION_LOST);
                            break;
                        }
                        Ok(n) => {
                            c.framer.push(&buf[..n]);
                            c.last_heard = Instant::now();
                        }
                        Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                        Err(_) => {
                            closed = Some(tcp::reason::CONNECTION_LOST);
                            break;
                        }
                    }
                }
                loop {
                    match c.framer.next() {
                        Ok(Some(f)) => frames.push(f),
                        Ok(None) => break,
                        Err(_) => {
                            closed = Some(tcp::reason::HANDSHAKE);
                            break;
                        }
                    }
                    if frames.len() > 64 {
                        break;
                    }
                }
                if c.framer.pending() > 64 * 1024 {
                    closed = Some(tcp::reason::HANDSHAKE);
                }
            }
            for f in frames {
                self.on_tcp(s, f);
                if !self.clients.contains_key(&s) {
                    break;
                }
            }
            if let Some(r) = closed {
                self.drop_client(s, r);
            }
        }
    }

    fn on_tcp(&mut self, s: u8, f: Frame) {
        let Some((phase, plus)) = self.clients.get(&s).map(|c| (c.phase, c.plus)) else { return };
        // JJ2+ hello after the server details: answer as a JJ2+ server does
        if phase == ClientPhase::Details && f.id == tcp::id::PLUS_HELLO {
            if let Some(c) = self.clients.get_mut(&s) {
                c.plus = true;
            }
            let reply = tcp::Packet::Raw { id: tcp::id::PLUS_HELLO, payload: PLUS_HELLO_REPLY.to_vec() };
            return self.send_tcp(s, &reply);
        }
        let p = if phase == ClientPhase::Details && plus && f.id == tcp::id::JOINING_DETAILS {
            match parse_plus_joining(&f.payload) {
                Some((players, extra)) => {
                    if let Some(c) = self.clients.get_mut(&s) {
                        c.plus_extra = extra;
                    }
                    tcp::Packet::JoiningDetails { players }
                }
                None => return self.drop_client(s, tcp::reason::HANDSHAKE),
            }
        } else {
            tcp::Packet::decode(&f)
        };
        if phase == ClientPhase::Playing && plus && f.id == tcp::id::UPDATE_REQUEST {
            for (id, payload) in PLUS_UPDATE_REPLY {
                let mut payload = payload.to_vec();
                if *id == 0x4A {
                    payload[2] = self.config.max_score;
                }
                self.send_tcp(s, &tcp::Packet::Raw { id: *id, payload });
            }
            return;
        }
        match (phase, p) {
            (ClientPhase::Connected, tcp::Packet::JoinRequest { udp_port, version, local_players }) => {
                let n = local_players as usize;
                let ip = self.clients[&s].addr.ip();
                let password_needed = self.config.password.is_some() && !self.password_ok.contains_key(&ip);
                if version != VERSION_124 {
                    return self.drop_client(s, tcp::reason::VERSION);
                }
                if n == 0 || n > MAX_LOCAL || password_needed {
                    return self.drop_client(s, tcp::reason::HANDSHAKE);
                }
                let Some(first) = self.free_players(n) else { return self.drop_client(s, tcp::reason::SERVER_FULL) };
                if let Some(c) = self.clients.get_mut(&s) {
                    c.version = version;
                    c.udp_port = udp_port;
                    c.local_count = local_players;
                    c.first_player = first;
                    c.phase = ClientPhase::Details;
                    // Reserve the indexes now so two joins in flight can't get the same ones
                    c.players = (0..n as u8).map(|i| (first + i, PlayerInfo { player_id: i, team_char: 0, fur: [0; 4], name: Vec::new() })).collect();
                }
                let details = tcp::Packet::ServerDetails {
                    socket: s,
                    local_players: first,
                    level: self.config.level.as_bytes().to_vec(),
                    level_crc: self.config.level_crc,
                    tileset_crc: self.config.tileset_crc,
                    mode: self.config.mode,
                    max_score: self.config.max_score,
                    plus_tail: self.plus_tail(),
                };
                self.send_tcp(s, &details);
            }
            (ClientPhase::Details, tcp::Packet::JoiningDetails { players }) => {
                let (first, count) = {
                    let c = &self.clients[&s];
                    (c.first_player, c.local_count)
                };
                if players.len() != count as usize {
                    return self.drop_client(s, tcp::reason::HANDSHAKE);
                }
                let mut taken: Vec<Vec<u8>> = self.clients.values().filter(|c| c.phase == ClientPhase::Playing).flat_map(|c| c.players.iter().map(|(_, p)| p.name.clone())).collect();
                let mut list = Vec::new();
                for (i, p) in players.into_iter().enumerate() {
                    let name = clean_text(&p.name, MAX_NAME - 1);
                    let name = if name.is_empty() { b"Player".to_vec() } else { name };
                    // Two players with one name can't be told apart in chat and kills: JJ2+ appends a digit
                    let name = unique_name(name, &taken);
                    taken.push(name.clone());
                    list.push((first + i as u8, PlayerInfo { player_id: first + i as u8, team_char: p.team_char & 0x13, fur: p.fur, name }));
                }
                if let Some(c) = self.clients.get_mut(&s) {
                    c.players = list.clone();
                    c.states = vec![None; list.len()];
                    c.phase = ClientPhase::Playing;
                }
                // The joiner gets everyone (itself included), the others get a join notification
                let all: Vec<(u8, PlayerInfo)> = {
                    let mut v: Vec<(u8, PlayerInfo)> = self
                        .clients
                        .iter()
                        .filter(|(_, c)| c.phase == ClientPhase::Playing)
                        .flat_map(|(&sock, c)| c.players.iter().map(move |(_, p)| (sock, p.clone())))
                        .chain(self.virtuals.iter().map(|(&sock, p)| (sock, p.clone())))
                        .collect();
                    v.sort_by_key(|(_, p)| p.player_id);
                    v
                };
                let joiner_plus = self.clients[&s].plus;
                for part in all.chunks(8) {
                    let p = if joiner_plus {
                        let mut b = vec![part.len() as u8];
                        for (sock, info) in part {
                            b.push(*sock);
                            self.write_plus_player(&mut b, *sock, info);
                        }
                        tcp::Packet::Raw { id: tcp::id::PLAYER_LIST, payload: b }
                    } else {
                        tcp::Packet::PlayerList { players: part.to_vec() }
                    };
                    self.send_tcp(s, &p);
                }
                let plain_note = tcp::Packet::JoinNotify { socket: s, players: list.iter().map(|(_, p)| p.clone()).collect() };
                let plus_note = {
                    let mut b = vec![s, list.len() as u8];
                    for (_, info) in &list {
                        self.write_plus_player(&mut b, s, info);
                    }
                    tcp::Packet::Raw { id: tcp::id::JOIN_NOTIFY, payload: b }
                };
                let others: Vec<(u8, bool)> = self.clients.iter().filter(|(&o, c)| o != s && c.phase == ClientPhase::Playing).map(|(&o, c)| (o, c.plus)).collect();
                for (o, plus) in others {
                    self.send_tcp(o, if plus { &plus_note } else { &plain_note });
                }
                if joiner_plus {
                    for (id, payload) in PLUS_AFTER_LIST {
                        if *id == tcp::id::GAME_START {
                            self.send_tcp(s, &tcp::Packet::GameStart);
                        } else {
                            self.send_tcp(s, &tcp::Packet::Raw { id: *id, payload: payload.to_vec() });
                        }
                    }
                } else {
                    self.send_tcp(s, &tcp::Packet::GameStart);
                }
                self.pending.push_back(ServerEvent::Joined { socket: s, players: list });
            }
            (ClientPhase::Playing, tcp::Packet::Chat { text, .. }) => {
                let text = clean_text(&text, MAX_CHAT);
                if text.is_empty() {
                    return;
                }
                let team = self.clients[&s].players.first().map(|(_, p)| p.team()).unwrap_or(0);
                let p = tcp::Packet::Chat { from: (s & 15) | team << 4, sep: 0x20, text: text.clone() };
                let all: Vec<u8> = self.clients.iter().filter(|(&o, c)| o != s && c.phase == ClientPhase::Playing).map(|(&o, _)| o).collect();
                for o in all {
                    self.send_tcp(o, &p);
                }
                self.pending.push_back(ServerEvent::Chat { socket: s, text });
            }
            (ClientPhase::Playing, p) => self.pending.push_back(ServerEvent::Tcp { socket: s, packet: p }),
            // Anything else before the join is done breaks the handshake
            _ => self.drop_client(s, tcp::reason::HANDSHAKE),
        }
    }

    fn rate_ok(&mut self, ip: IpAddr) -> bool {
        let now = Instant::now();
        let r = self.udp_rate.entry(ip).or_insert(Rate { start: now, count: 0 });
        if now.duration_since(r.start) >= Duration::from_secs(1) {
            r.start = now;
            r.count = 0;
        }
        r.count += 1;
        r.count <= self.config.max_udp_per_sec
    }

    fn read_udp(&mut self) {
        let mut buf = [0u8; 2048];
        let mut got = Vec::new();
        for u in &self.udp {
            for _ in 0..512 {
                match u.recv_from(&mut buf) {
                    Ok((n, from)) => got.push((norm(from), buf[..n].to_vec())),
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
                    Err(_) => break,
                }
            }
        }
        for (from, d) in got {
            if !self.rate_ok(from.ip()) {
                continue;
            }
            let Some((id, body)) = udp::open(&d) else { continue };
            self.on_udp(from, id, body);
        }
    }

    /// JJ2+ 0x09: `[n][nonce 4..8]` binds the UDP address of a JJ2+ client (the second half of the 0x10
    /// nonce identifies the session); `[seq][0][4 bytes]` answers the server's latency ping.
    fn on_plus_udp(&mut self, from: SocketAddr, body: &[u8]) {
        // `[n]` alone is the hello a JJ2+ client repeats until the server's UDP reaches it (it sends the nonce
        // form after that); bound by IP when only one JJ2+ client from there is still unbound
        let with_nonce = body.len() == 5 && body[1..5] == self.nonce[4..8];
        if with_nonce || (body.len() == 1 && self.client_by_udp(from).is_none()) {
            let unbound: Vec<u8> = self
                .clients
                .iter()
                .filter(|(_, c)| c.plus && c.udp_addr.is_none() && c.phase != ClientPhase::Connected && c.addr.ip() == from.ip())
                .map(|(&s, _)| s)
                .collect();
            if let (true, Some(&s)) = (with_nonce || unbound.len() == 1, unbound.first()) {
                if let Some(c) = self.clients.get_mut(&s) {
                    c.udp_addr = Some(from);
                    c.last_heard = Instant::now();
                }
            }
            return;
        }
        if let Some(s) = self.client_by_udp(from) {
            if let Some(c) = self.clients.get_mut(&s) {
                c.last_heard = Instant::now();
            }
        }
    }

    /// The JJ2+ latency ping, once a second to every bound JJ2+ client: `[seq][0][4 random bytes]`.
    fn plus_pings(&mut self) {
        let now = Instant::now();
        let due: Vec<u8> = self
            .clients
            .iter()
            .filter(|(_, c)| c.plus && c.udp_addr.is_some() && now.duration_since(c.last_ping) >= Duration::from_secs(1))
            .map(|(&s, _)| s)
            .collect();
        let r = session_nonce();
        for s in due {
            let Some(c) = self.clients.get_mut(&s) else { continue };
            c.last_ping = now;
            let seq = c.udp_seq;
            c.udp_seq = c.udp_seq.wrapping_add(1);
            let addr = c.udp_addr.unwrap();
            self.send_udp_to(addr, udp::id::PLUS_PING, &[seq, 0, r[0], r[1], r[2], r[3]]);
        }
    }

    /// A dedicated server has no player of its own, so a plain client alone in the game gets no 0x02, goes
    /// quiet and times out (JJ2+ clients have the 0x09 pings). A 1.24 server sends a lone client 0x02 with only
    /// the 00 CC record about 15 times a second (capture: 1.24 server, one 1.24 client); this does the same
    /// whenever a client had no states for KEEPALIVE_EVERY.
    fn keepalive_states(&mut self) {
        let now = Instant::now();
        let due: Vec<u8> = self
            .clients
            .iter()
            .filter(|(_, c)| !c.plus && c.phase == ClientPhase::Playing && (c.udp_addr.is_some() || c.udp_port != 0) && now.duration_since(c.last_states) >= KEEPALIVE_EVERY)
            .map(|(&s, _)| s)
            .collect();
        for s in due {
            let Some(c) = self.clients.get_mut(&s) else { continue };
            c.last_states = now;
            let seq = c.udp_seq;
            c.udp_seq = c.udp_seq.wrapping_add(1);
            // before its first UDP packet: the port it announced, at its TCP connection's address (the 1.24
            // server's states come first, the client answers them)
            let addr = c.udp_addr.unwrap_or(SocketAddr::new(c.addr.ip(), c.udp_port));
            // as the 1.24 server sends a lone client: only the 00 CC record (counted), game ticks at 70 a second
            let ticks = (self.started.elapsed().as_millis() * 70 / 1000) as u8;
            let p = udp::Packet::ServerStates { seq, count: 1, ticks, reset: true, states: Vec::new() };
            self.send_udp_to(addr, udp::id::SERVER_STATES, &p.body());
        }
    }

    fn client_by_udp(&self, from: SocketAddr) -> Option<u8> {
        self.clients.iter().find(|(_, c)| c.udp_addr == Some(from)).map(|(&s, _)| s)
    }

    /// Binds a joined client's UDP address on its first valid packet. The real client doesn't always say hello
    /// (0x05) first and starts with its states, and a NAT (or relay) may change the port it announced in the
    /// join request: an exact address match wins, otherwise the one unbound client from that IP. Two unbound
    /// clients behind one IP with changed ports can't be told apart and wait for an exact match.
    fn bind_udp(&mut self, from: SocketAddr, exact_only: bool) -> Option<u8> {
        if let Some(s) = self.client_by_udp(from) {
            return Some(s);
        }
        let unbound: Vec<u8> = self
            .clients
            .iter()
            .filter(|(_, c)| c.udp_addr.is_none() && c.phase != ClientPhase::Connected && c.addr.ip() == from.ip())
            .map(|(&s, _)| s)
            .collect();
        let exact = unbound.iter().copied().find(|s| self.clients[s].udp_port == from.port());
        let pick = exact.or(if unbound.len() == 1 && !exact_only { Some(unbound[0]) } else { None })?;
        let c = self.clients.get_mut(&pick)?;
        c.udp_addr = Some(from);
        c.last_heard = Instant::now();
        Some(pick)
    }

    fn on_udp(&mut self, from: SocketAddr, id: u8, body: &[u8]) {
        if id == udp::id::PLUS_PING {
            return self.on_plus_udp(from, body);
        }
        let dialect = match self.client_by_udp(from).map(|s| self.clients[&s].plus) {
            Some(true) => Dialect::Plus,
            _ => Dialect::Plain,
        };
        match udp::Packet::decode(id, body, dialect) {
            udp::Packet::Ping { idx, time, version } => {
                let mut flags = self.config.mode.to_u8() & 15 | 0x80;
                if self.config.password.is_some() {
                    flags |= 0x20;
                }
                if version != VERSION_124 {
                    flags |= 0x40;
                }
                let p = udp::Packet::Pong { idx, time, flags };
                self.send_udp_to(from, udp::id::PONG, &p.body());
            }
            udp::Packet::Query { idx, ext } => {
                // A joining client says hello from its game UDP port; bind it to the TCP connection from that IP
                // which announced this port
                // Queries also come from other sockets (list and ping tools, a second socket of the client):
                // only an exact match with the announced port binds
                self.bind_udp(from, true);
                let now = Instant::now();
                if now.duration_since(self.query_window.0) >= Duration::from_secs(1) {
                    self.query_window = (now, 0);
                }
                if self.query_window.1 >= QUERY_REPLIES_PER_SEC {
                    return;
                }
                self.query_window.1 += 1;
                let reply = self.query_reply(idx, ext == [1]);
                self.send_udp_to(from, udp::id::QUERY_REPLY, &reply);
            }
            udp::Packet::Password { password } => {
                let ok = match &self.config.password {
                    None => true,
                    Some(p) => !password.is_empty() && password.len() <= 14 && p.as_bytes().eq_ignore_ascii_case(&password),
                };
                if ok {
                    self.password_ok.insert(from.ip(), Instant::now());
                }
                let p = udp::Packet::PasswordReply { ok: ok as u8 };
                self.send_udp_to(from, udp::id::PASSWORD_REPLY, &p.body());
            }
            udp::Packet::ClientStates { mask, ticks, states, .. } => {
                let Some(s) = self.bind_udp(from, false) else { return };
                let mut out = Vec::new();
                if let Some(c) = self.clients.get_mut(&s) {
                    c.last_heard = Instant::now();
                    let mut it = states.into_iter();
                    for local in 0..c.players.len().min(8) {
                        if mask & (1 << local) != 0 {
                            let Some(st) = it.next() else { break };
                            c.states[local] = Some(st);
                            out.push((c.players[local].0, st));
                        }
                    }
                }
                if out.is_empty() {
                    return;
                }
                self.relay_states(s, ticks, out);
            }
            udp::Packet::Events { server: false, events, .. } => {
                let Some(s) = self.bind_udp(from, false) else { return };
                if let Some(c) = self.clients.get_mut(&s) {
                    c.last_heard = Instant::now();
                }
                let (relay, keep) = self.filter_client_events(s, events);
                if !relay.is_empty() {
                    self.broadcast_events(&relay, Some(s));
                }
                if !keep.is_empty() {
                    self.pending.push_back(ServerEvent::Events { socket: s, events: keep });
                }
            }
            _ => {}
        }
    }

    /// Splits a client's records into the ones relayed as they are and the ones handed to the game. Records
    /// that name a player of another client, and server-only types, are dropped.
    fn filter_client_events(&self, s: u8, events: Vec<Event>) -> (Vec<Event>, Vec<Event>) {
        let c = &self.clients[&s];
        let mut relay = Vec::new();
        let mut keep = Vec::new();
        for e in events {
            let player = match e.kind {
                // obj:u16 then a byte with the player in the low 5 bits
                0x01 | 0x18 => e.data.get(2).map(|b| b & 31),
                0x16 => e.data.get(2).map(|b| b & 31),
                // player byte first
                0x09 | 0x0F | 0x1F => e.data.first().map(|b| b & 31),
                // shot: u16 LE with the player in bits 10-14
                0x07 => e.data.get(0..2).map(|w| ((u16::from_le_bytes([w[0], w[1]]) >> 10) & 31) as u8),
                // object-only records: no player named
                0x11..=0x15 | 0x17 | 0x19 | 0x1A | 0x1D | 0x20 => None,
                // server-only (0A 0B 0C 0E 1B 1C 1E) and unused types
                _ => continue,
            };
            if let Some(p) = player {
                if !c.owns(p) {
                    continue;
                }
            }
            match e.kind {
                // JJ2 relays these unchanged (0F gets the server's state bits; the game can rewrite them)
                0x01 | 0x0F | 0x11..=0x19 => {
                    relay.push(e.clone());
                    keep.push(e);
                }
                // applied by the server, which sends its own records
                _ => keep.push(e),
            }
        }
        (relay, keep)
    }

    fn relay_states(&mut self, from: u8, ticks: u8, states: Vec<(u8, PlayerState)>) {
        let targets: Vec<u8> = self
            .clients
            .iter()
            .filter(|(&o, c)| o != from && c.phase == ClientPhase::Playing && c.udp_addr.is_some())
            .map(|(&o, _)| o)
            .collect();
        for o in targets {
            let Some(c) = self.clients.get_mut(&o) else { continue };
            let seq = c.udp_seq;
            c.udp_seq = c.udp_seq.wrapping_add(1);
            // The JJ2+ layout has one more byte per player; a plain sender's players get 0 there, as the
            // JJ2+ host's own player had in the captures
            let plus = c.plus;
            let converted: Vec<(u8, PlayerState)> = states
                .iter()
                .map(|&(i, mut st)| {
                    st.plus = if plus { Some(st.plus.unwrap_or(0)) } else { None };
                    (i, st)
                })
                .collect();
            let addr = c.udp_addr.unwrap();
            let p = udp::Packet::ServerStates { seq, count: converted.len() as u8, ticks, reset: false, states: converted };
            c.last_states = Instant::now();
            self.send_udp_to(addr, udp::id::SERVER_STATES, &p.body());
        }
    }

    /// The 0x06 reply as the 1.24 server sends it: idx, a u32, version, players, ?, mode, max players, name, flags.
    /// The 0x06 reply. Plain: the 1.24 layout. `extended` (a JJ2+ query, "05 idx 01"), as JJ2+ 6.6 sends it
    /// (captured from it; the web lists take ping, player names and level from it): after the name 00 00, max
    /// score, four team scores, then per player name, 0, team, socket, then the level file name and one byte
    /// (it varies in JJ2+ and looks unset; parsers skip it).
    fn query_reply(&self, idx: u8, extended: bool) -> Vec<u8> {
        let players: Vec<(u8, &PlayerInfo)> = self
            .clients
            .values()
            .flat_map(|c| c.players.iter().map(move |(_, p)| (c.socket, p)))
            .chain(self.virtuals.iter().map(|(&s, p)| (s, p)))
            .take(MAX_PLAYERS)
            .collect();
        let mut b = vec![idx];
        b.extend_from_slice(&(self.started.elapsed().as_secs() as u32).to_le_bytes());
        b.extend_from_slice(&VERSION_124);
        b.push(players.len() as u8);
        b.push(if extended { players.len() as u8 } else { 1 });
        b.push(self.config.mode.to_u8());
        b.push(self.config.max_players.min(MAX_PLAYERS) as u8);
        let name = clean_text(self.config.name.as_bytes(), 32);
        b.push(name.len() as u8);
        b.extend_from_slice(&name);
        if !extended {
            b.push(0x80 | if self.config.password.is_some() { 0x20 } else { 0 });
            return b;
        }
        b.extend_from_slice(&[0, 0, self.config.max_score]);
        b.extend_from_slice(&self.team_scores);
        for (socket, p) in players {
            b.extend_from_slice(&clean_text(&p.name, MAX_NAME));
            b.extend_from_slice(&[0, p.team(), socket]);
        }
        b.extend_from_slice(&clean_text(self.config.level.as_bytes(), 32));
        b.push(0);
        b
    }

    fn flush(&mut self) {
        let mut dead = Vec::new();
        for (&s, c) in self.clients.iter_mut() {
            while !c.out.is_empty() {
                match c.tcp.write(&c.out) {
                    Ok(0) => {
                        dead.push(s);
                        break;
                    }
                    Ok(n) => {
                        c.out.drain(..n);
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => {
                        dead.push(s);
                        break;
                    }
                }
            }
        }
        for s in dead {
            self.drop_client(s, tcp::reason::CONNECTION_LOST);
        }
    }

    fn housekeeping(&mut self) {
        if let Some(l) = &self.lister {
            l.set_players(self.player_count().min(255) as u8);
        }
        let now = Instant::now();
        let timeout = Duration::from_millis(crate::TIMEOUT_MS as u64);
        let late: Vec<(u8, u8)> = self
            .clients
            .iter()
            .filter_map(|(&s, c)| {
                if c.phase != ClientPhase::Playing && now.duration_since(c.joined) > self.config.join_timeout {
                    Some((s, tcp::reason::TIMEOUT))
                } else if now.duration_since(c.last_heard) > timeout {
                    Some((s, tcp::reason::TIMEOUT))
                } else {
                    None
                }
            })
            .collect();
        for (s, r) in late {
            self.drop_client(s, r);
        }
        self.password_ok.retain(|_, t| now.duration_since(*t) < Duration::from_secs(120));
        if self.udp_rate.len() > 4096 {
            self.udp_rate.retain(|_, r| now.duration_since(r.start) < Duration::from_secs(2));
        }
    }
}

/// The JJ2+ version bytes JJ2+ 6.6d servers send (0x10 tail, 0x3F).
const PLUS_VERSION: [u8; 4] = [0x06, 0x00, 0x06, 0x00];
/// The server's answer to the JJ2+ hello, as JJ2+ 6.6d sends it.
const PLUS_HELLO_REPLY: [u8; 10] = [0x06, 0x00, 0x06, 0x00, 0, 0, 0, 0, 0x80, 0x07];
/// What a JJ2+ server sends a JJ2+ joiner after the player list (captured; 0x13 is the game start).
const PLUS_AFTER_LIST: &[(u8, &[u8])] = &[(0x5B, &[0, 0]), (0x13, &[]), (0x49, &[0x00, 0xFF, 0xFF, 0x01, 0x1A, 0x00]), (0x51, &[])];
/// A JJ2+ server's answer to a JJ2+ client's 0x1A (captured).
const PLUS_UPDATE_REPLY: &[(u8, &[u8])] = &[
    (0x44, &[0x00, 0x20, 0x00, 0x03, 0, 0, 0, 0x01, 0, 0, 0, 0, 0x02, 0x03, 0, 0, 0]),
    (0x4C, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01, 0, 0, 0, 0, 0, 0, 0, 0]),
    (0x41, &[0x00, 0x20, 0, 0, 0, 0]),
    (0x52, &[0x00]),
    (0x55, &[0x20, 0x03, 0x58, 0x02]),
    (0x45, &[0x01, 0x80, 0xFC, 0x0A, 0x00, 0x80, 0xFC, 0x0A, 0x00]),
    // byte 2 = the max score (patched in `plus_update_reply`)
    (0x4A, &[0x02, 0x00, 0x0A, 0x00, 0x00, 0x00, 0x03]),
    // generator/trigger states: the closing empty part only (no level objects tracked yet)
    (0x18, &[0x00]),
];

/// A random-enough per-session value without outside crates (std's hasher keys are random per process).
fn session_nonce() -> [u8; 8] {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.finish().to_le_bytes()
}

/// `name`, or `name` with a digit appended (2..9) when another player has it already.
fn unique_name(name: Vec<u8>, taken: &[Vec<u8>]) -> Vec<u8> {
    if !taken.contains(&name) {
        return name;
    }
    for d in b'2'..=b'9' {
        let mut n = name.clone();
        n.push(d);
        if !taken.contains(&n) {
            return n;
        }
    }
    name
}

/// The JJ2+ layout of 0x0E: count, then per player id, team/character, one byte, fur, six bytes, name.
fn parse_plus_joining(b: &[u8]) -> Option<(Vec<PlayerInfo>, Vec<(u8, [u8; 6])>)> {
    let n = *b.first()? as usize;
    let mut i = 1;
    let mut players = Vec::new();
    let mut extra = Vec::new();
    for _ in 0..n {
        let h = b.get(i..i + 13)?;
        let mut ext = [0u8; 6];
        ext.copy_from_slice(&h[7..13]);
        i += 13;
        let end = i + b.get(i..)?.iter().position(|&c| c == 0)?;
        players.push(PlayerInfo { player_id: h[0], team_char: h[1], fur: [h[3], h[4], h[5], h[6]], name: b[i..end].to_vec() });
        extra.push((h[2], ext));
        i = end + 1;
    }
    if i != b.len() || n == 0 {
        return None;
    }
    Some((players, extra))
}

/// Packs event records into packets of at most `MAX_EVENT_PACKET` bytes (4-byte header included).
pub fn pack_events(events: &[Event]) -> Vec<Vec<Event>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    let mut size = 4;
    for e in events {
        let n = Event::size(e.kind);
        if n == 0 {
            continue;
        }
        if size + n > crate::MAX_EVENT_PACKET && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            size = 4;
        }
        cur.push(e.clone());
        size += n;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{Incoming, Phase, Session};

    fn run(server: &mut Server, sessions: &mut [&mut Session], ms: u64) -> (Vec<ServerEvent>, Vec<Vec<Incoming>>) {
        let mut se = Vec::new();
        let mut ce: Vec<Vec<Incoming>> = sessions.iter().map(|_| Vec::new()).collect();
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            while let Some(e) = server.poll() {
                se.push(e);
            }
            for (i, s) in sessions.iter_mut().enumerate() {
                ce[i].extend(s.poll());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        (se, ce)
    }

    fn server() -> Server {
        Server::bind(ServerConfig { port: 0, level_crc: 0x1234, tileset_crc: 0x5678, ..Default::default() }).unwrap()
    }

    fn pick_port() -> u16 {
        // A free port for both TCP and UDP on v4 and v6
        loop {
            let l = TcpListener::bind("[::]:0").or_else(|_| TcpListener::bind("0.0.0.0:0")).unwrap();
            let p = l.local_addr().unwrap().port();
            drop(l);
            if UdpSocket::bind(("::", p)).is_ok() || UdpSocket::bind(("0.0.0.0", p)).is_ok() {
                return p;
            }
        }
    }

    fn bound() -> (Server, u16) {
        let p = pick_port();
        let s = Server::bind(ServerConfig { port: p, level_crc: 0x1234, tileset_crc: 0x5678, ..Default::default() }).unwrap();
        (s, p)
    }

    #[test]
    fn two_clients_join_chat_and_see_each_other() {
        let _ = server;
        let (mut srv, port) = bound();
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let mut a = Session::connect(addr, &[("Alice".into(), 0, 0, [0x10, 0x18, 0x20, 0x28])]).unwrap();
        let (se, ce) = run(&mut srv, &mut [&mut a], 400);
        assert_eq!(a.phase, Phase::Playing, "{:?}", ce);
        assert!(se.iter().any(|e| matches!(e, ServerEvent::Joined { socket: 1, .. })));
        let mut b = Session::connect(addr, &[("Bob\n\x07".into(), 1, 1, [0; 4])]).unwrap();
        let (_, ce) = run(&mut srv, &mut [&mut a, &mut b], 400);
        assert_eq!(b.phase, Phase::Playing);
        // a hears about b (name cleaned), b's list has both
        assert!(ce[0].iter().any(|e| matches!(e, Incoming::Joined { socket: 2, players } if players[0].name == b"Bob")));
        assert!(ce[1].iter().any(|e| matches!(e, Incoming::PlayerList(l) if l.len() == 2)));
        b.chat("hello").unwrap();
        let (se, ce) = run(&mut srv, &mut [&mut a, &mut b], 300);
        assert!(se.iter().any(|e| matches!(e, ServerEvent::Chat { socket: 2, text } if text == b"hello")));
        assert!(ce[0].iter().any(|e| matches!(e, Incoming::Chat { socket: 2, text, .. } if text == "hello")));
        // positions are relayed to the other client with b's player index
        let st = PlayerState { x: 321, y: 123, ..Default::default() };
        b.set_state(st);
        let (_, ce) = run(&mut srv, &mut [&mut a, &mut b], 300);
        let bidx = srv.clients[&2].players[0].0;
        assert!(ce[0].iter().any(|e| matches!(e, Incoming::States { states, .. } if states.iter().any(|(i, s)| *i == bidx && s.x == 321))));
        // events: b's own pickup is relayed, one naming a's player and a server-only kill are dropped
        let aidx = srv.clients[&1].players[0].0;
        b.send_event(Event::new(0x01, vec![5, 0, bidx]));
        b.send_event(Event::new(0x01, vec![6, 0, aidx]));
        b.send_event(Event::new(0x0E, vec![aidx, 0, bidx, 0]));
        let (se, ce) = run(&mut srv, &mut [&mut a, &mut b], 300);
        let got: Vec<&Event> = ce[0].iter().filter_map(|e| if let Incoming::Events(v) = e { Some(v) } else { None }).flatten().collect();
        assert!(got.iter().any(|e| e.kind == 1 && e.data[0] == 5));
        assert!(!got.iter().any(|e| e.kind == 1 && e.data[0] == 6));
        assert!(!got.iter().any(|e| e.kind == 0x0E));
        assert!(se.iter().any(|e| matches!(e, ServerEvent::Events { socket: 2, events } if events.len() == 1)));
        // b leaves: a is told
        drop(b);
        let (se, _) = run(&mut srv, &mut [&mut a], 300);
        assert!(se.iter().any(|e| matches!(e, ServerEvent::Left { socket: 2, .. })));
        assert_eq!(srv.clients.len(), 1);
    }

    #[test]
    fn plus_joining_layout_from_capture() {
        // JJ2+ 6.6d client's 0x0E payload (capture c2)
        let b = [0x01, 0x01, 0x00, 0x01, 0x10, 0x18, 0x20, 0x28, 0x11, 0x01, 0x0A, 0x0D, 0x00, 0x00, b'P', b'l', b'a', b'y', b'e', b'r', b' ', b'1', 0x00];
        let (players, extra) = parse_plus_joining(&b).unwrap();
        assert_eq!(players[0].player_id, 1);
        assert_eq!(players[0].fur, [0x10, 0x18, 0x20, 0x28]);
        assert_eq!(players[0].name, b"Player 1");
        assert_eq!(extra[0], (0x01, [0x11, 0x01, 0x0A, 0x0D, 0x00, 0x00]));
        assert!(parse_plus_joining(&b[..b.len() - 1]).is_none());
        assert_eq!(unique_name(b"Player 1".to_vec(), &[b"Player 1".to_vec()]), b"Player 12");
        // the server's 0x12 entry for it is the capture's: socket, then the entry with one more zero byte
        let srv = server();
        let mut out = Vec::new();
        let info = PlayerInfo { player_id: 1, team_char: 0, fur: [0x10, 0x18, 0x20, 0x28], name: b"Player 12".to_vec() };
        srv.write_plus_player(&mut out, 9, &info);
        assert_eq!(out, [&[0x01, 0x00, 0x01, 0x10, 0x18, 0x20, 0x28, 0x11, 0x01, 0x0A, 0x0D, 0x00, 0x00, 0x00][..], b"Player 12\0"].concat());
    }

    #[test]
    fn ipv6_join() {
        let (mut srv, port) = bound();
        let Ok(probe) = UdpSocket::bind("[::1]:0") else { return }; // no IPv6 here
        drop(probe);
        let addr: SocketAddr = (Ipv6Addr::LOCALHOST, port).into();
        let mut a = Session::connect(addr, &[("Six".into(), 0, 0, [0; 4])]).unwrap();
        run(&mut srv, &mut [&mut a], 400);
        assert_eq!(a.phase, Phase::Playing);
        assert!(srv.clients[&1].udp_addr.map_or(false, |u| u.is_ipv6()));
    }

    #[test]
    fn password_ping_query() {
        let p = pick_port();
        let mut srv = Server::bind(ServerConfig { port: p, password: Some("Secret".into()), ..Default::default() }).unwrap();
        let u = UdpSocket::bind("127.0.0.1:0").unwrap();
        u.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        let to: SocketAddr = ([127, 0, 0, 1], p).into();
        let ask = |srv: &mut Server, id: u8, body: &[u8]| -> Option<(u8, Vec<u8>)> {
            u.send_to(&udp::seal(id, body), to).unwrap();
            let end = Instant::now() + Duration::from_millis(500);
            let mut b = [0u8; 512];
            while Instant::now() < end {
                srv.poll();
                u.set_nonblocking(true).unwrap();
                if let Ok((n, _)) = u.recv_from(&mut b) {
                    let (i, body) = udp::open(&b[..n])?;
                    return Some((i, body.to_vec()));
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            None
        };
        let (id, body) = ask(&mut srv, udp::id::PING, &[3, 1, 2, 3, 4, b'2', b'4', b' ', b' ']).unwrap();
        assert_eq!(id, udp::id::PONG);
        assert_eq!(body[5], 0x80 | 0x20 | 2);
        let (_, body) = ask(&mut srv, udp::id::PASSWORD, &[6, b's', b'e', b'c', b'r', b'e', b't']).unwrap();
        assert_eq!(body, vec![1]);
        let (_, body) = ask(&mut srv, udp::id::PASSWORD, &[5, b'w', b'r', b'o', b'n', b'g']).unwrap();
        assert_eq!(body, vec![0]);
        let (id, body) = ask(&mut srv, udp::id::QUERY, &[9]).unwrap();
        assert_eq!(id, udp::id::QUERY_REPLY);
        assert_eq!(body[0], 9);
        assert_eq!(&body[5..9], b"24  ");
    }

    #[test]
    fn hostile_tcp_and_limits() {
        let (mut srv, port) = bound();
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        // garbage before joining is a handshake error; more than per_ip connections are refused
        let mut junk = TcpStream::connect(addr).unwrap();
        junk.write_all(&[0x05, 0x1B, 1, 2, 3, 0xFF, 0x00, 0x00]).unwrap();
        let mut extra: Vec<TcpStream> = (0..5).map(|_| TcpStream::connect(addr).unwrap()).collect();
        let end = Instant::now() + Duration::from_millis(300);
        while Instant::now() < end {
            srv.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(srv.clients.len() <= 3, "per-IP limit: {}", srv.clients.len());
        // a join request with a wrong version is refused with reason 2
        let mut v = TcpStream::connect(addr);
        let _ = &mut extra;
        if let Ok(s) = v.as_mut() {
            s.write_all(&[9, 0x0F, 0, 0, b'2', b'1', b' ', b' ', 1]).unwrap();
        }
        // random frames from a joined-looking client never panic the server
        let mut x = 0x2545_F491u32;
        for _ in 0..200 {
            let Ok(mut s) = TcpStream::connect(addr) else { continue };
            let n = (x % 40) as usize + 2;
            let b: Vec<u8> = (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
            let _ = s.write_all(&b);
            srv.poll();
        }
        let end = Instant::now() + Duration::from_millis(200);
        while Instant::now() < end {
            srv.poll();
        }
        // a hostile UDP flood is rate limited, and random datagrams are ignored
        let u = UdpSocket::bind("127.0.0.1:0").unwrap();
        for i in 0..2000u32 {
            let _ = u.send_to(&udp::seal((i % 12) as u8, &i.to_le_bytes()), (Ipv4Addr::LOCALHOST, port));
        }
        let end = Instant::now() + Duration::from_millis(200);
        while Instant::now() < end {
            srv.poll();
        }
        // still serving
        drop(junk);
        drop(extra);
        let end = Instant::now() + Duration::from_millis(11_000);
        while Instant::now() < end && !srv.clients.is_empty() {
            srv.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut ok = Session::connect(addr, &[("Fine".into(), 0, 0, [0; 4])]).unwrap();
        run(&mut srv, &mut [&mut ok], 500);
        assert_eq!(ok.phase, Phase::Playing);
    }
}
