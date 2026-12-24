//! A client session for the original protocol (plain 1.24, which both 1.24 and JJ2+ servers accept).
//!
//! Non-blocking: call [`Session::poll`] every frame; it sends what is due and returns what arrived. The game
//! (or a bot, or a test tool) decides what the player does and calls [`Session::set_state`], [`Session::chat`],
//! [`Session::send_event`].

use crate::tcp::{self, Frame, Framer, PlayerInfo};
use crate::udp::{self, Event, PlayerState};
use crate::{Dialect, GameMode, VERSION_124};
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

/// Where the join stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// TCP connected, join request sent, waiting for the server details.
    Joining,
    /// Server details received, our players sent; waiting for the game start.
    Loading,
    /// In the level.
    Playing,
    /// Disconnected (see [`Session::closed`]).
    Closed,
}

/// What the server told us when we joined.
#[derive(Clone, Debug)]
pub struct ServerInfo {
    pub socket: u8,
    pub first_player: u8,
    pub level: String,
    pub level_crc: u32,
    pub tileset_crc: u32,
    pub mode: GameMode,
    pub max_score: u8,
    /// The server is JJ2+ (it sent the 23-byte tail in 0x10).
    pub plus_server: bool,
}

/// Things that arrived, for the caller to act on.
#[derive(Clone, Debug)]
pub enum Incoming {
    ServerDetails(ServerInfo),
    PlayerList(Vec<(u8, PlayerInfo)>),
    Joined { socket: u8, players: Vec<PlayerInfo> },
    GameStart,
    Chat { socket: u8, team: u8, text: String },
    LevelCycle { level: String, level_crc: u32, tileset_crc: u32 },
    States { reset: bool, states: Vec<(u8, PlayerState)> },
    Events(Vec<Event>),
    /// Any other TCP packet, decoded (or raw).
    Tcp(tcp::Packet),
    Disconnected { reason: u8 },
}

pub struct Session {
    tcp: TcpStream,
    udp: UdpSocket,
    server_udp: SocketAddr,
    framer: Framer,
    pub phase: Phase,
    pub info: Option<ServerInfo>,
    pub closed: Option<String>,
    players: Vec<PlayerInfo>,
    state: PlayerState,
    udp_seq: u8,
    ticks: u8,
    events_out: Vec<Event>,
    last_hello: Option<Instant>,
    last_states: Instant,
    last_heard: Instant,
    /// How often the player state goes out (the real client sends about every 50 ms).
    pub state_interval: Duration,
    /// UPnP mapping of our UDP port (see `forward_udp`); removed when the session ends.
    upnp: Option<crate::upnp::Forward>,
}

/// Latin-1 bytes to a String (JJ2 text is Latin-1).
pub fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn to_latin1(s: &str) -> Vec<u8> {
    s.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
}

impl Session {
    /// Connects and sends the join request. `players`: name, character (0 Jazz, 1 Spaz, 2 Lori), team, fur.
    pub fn connect(server: SocketAddr, players: &[(String, u8, u8, [u8; 4])]) -> std::io::Result<Self> {
        let tcp = TcpStream::connect_timeout(&server, Duration::from_secs(5))?;
        tcp.set_nodelay(true)?;
        let bind: SocketAddr = if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" }.parse().unwrap();
        let udp = UdpSocket::bind(bind)?;
        udp.set_nonblocking(true)?;
        let udp_port = udp.local_addr()?.port();
        let mut s = Self {
            tcp,
            udp,
            server_udp: server,
            framer: Framer::new(),
            phase: Phase::Joining,
            info: None,
            closed: None,
            players: players
                .iter()
                .enumerate()
                .map(|(i, (name, ch, team, fur))| PlayerInfo {
                    player_id: i as u8,
                    team_char: (ch & 3) | (team & 1) << 4,
                    fur: *fur,
                    name: to_latin1(name),
                })
                .collect(),
            state: PlayerState::default(),
            udp_seq: 0,
            ticks: 0,
            events_out: Vec::new(),
            last_hello: None,
            last_states: Instant::now(),
            last_heard: Instant::now(),
            state_interval: Duration::from_millis(50),
            upnp: None,
        };
        let join = tcp::Packet::JoinRequest { udp_port, version: VERSION_124, local_players: players.len() as u8 };
        s.send_tcp(&join)?;
        s.tcp.set_nonblocking(true)?;
        Ok(s)
    }

    /// Asks the router (UPnP) to forward our UDP port, so a server can reach us behind strict NATs. Runs in the
    /// background; without a router it quietly does nothing. Only for internet servers: the mapping is pointless
    /// on a LAN.
    pub fn forward_udp(&mut self) {
        if let Ok(port) = self.udp.local_addr().map(|a| a.port()) {
            self.upnp = Some(crate::upnp::Forward::start(vec![(crate::upnp::Proto::Udp, port)], "JJ2 client"));
        }
    }

    /// What the UPnP mapping has done (None when `forward_udp` wasn't called).
    pub fn upnp_state(&self) -> Option<crate::upnp::ForwardState> {
        self.upnp.as_ref().map(|f| f.state())
    }

    fn send_tcp(&mut self, p: &tcp::Packet) -> std::io::Result<()> {
        let bytes = p.to_frame(false).encode();
        // TCP packets are small; a blocking write keeps them whole
        self.tcp.set_nonblocking(false)?;
        let r = self.tcp.write_all(&bytes);
        self.tcp.set_nonblocking(true)?;
        r
    }

    fn send_udp(&mut self, id: u8, mut body: Vec<u8>) {
        if body.is_empty() {
            body.push(0);
        }
        let _ = self.udp.send_to(&udp::seal(id, &body), self.server_udp);
    }

    /// The local player's state to send (position in pixels etc.).
    pub fn set_state(&mut self, s: PlayerState) {
        self.state = s;
    }

    /// Queues a game event record (sent with the next event packet).
    pub fn send_event(&mut self, e: Event) {
        self.events_out.push(e);
    }

    pub fn chat(&mut self, text: &str) -> std::io::Result<()> {
        let Some(info) = &self.info else { return Ok(()) };
        let team = self.players.first().map(|p| p.team()).unwrap_or(0);
        let p = tcp::Packet::Chat { from: (info.socket & 15) | team << 4, sep: 0x20, text: to_latin1(text) };
        self.send_tcp(&p)
    }

    fn close(&mut self, why: String) {
        if self.phase != Phase::Closed {
            self.phase = Phase::Closed;
            self.closed = Some(why);
        }
    }

    /// Sends what is due and returns what arrived since the last call.
    pub fn poll(&mut self) -> Vec<Incoming> {
        let mut out = Vec::new();
        if self.phase == Phase::Closed {
            return out;
        }
        let now = Instant::now();
        // UDP hello until we play (opens NAT, tells the server our UDP address)
        if self.phase != Phase::Playing && self.last_hello.map_or(true, |t| now - t >= Duration::from_secs(1)) {
            self.last_hello = Some(now);
            self.send_udp(udp::id::QUERY, vec![0]);
        }
        // TCP in
        let mut buf = [0u8; 4096];
        loop {
            match self.tcp.read(&mut buf) {
                Ok(0) => {
                    self.close("server closed the connection".into());
                    break;
                }
                Ok(n) => self.framer.push(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.close(format!("tcp: {e}"));
                    break;
                }
            }
        }
        loop {
            match self.framer.next() {
                Ok(Some(f)) => {
                    self.last_heard = now;
                    self.on_tcp(f, &mut out);
                }
                Ok(None) => break,
                Err(e) => {
                    self.close(format!("tcp framing: {e}"));
                    break;
                }
            }
        }
        // UDP in
        let mut d = [0u8; 2048];
        loop {
            match self.udp.recv_from(&mut d) {
                Ok((n, from)) => {
                    if from.ip() != self.server_udp.ip() {
                        continue;
                    }
                    let Some((id, body)) = udp::open(&d[..n]) else { continue };
                    self.last_heard = now;
                    match udp::Packet::decode(id, body, Dialect::Plain) {
                        udp::Packet::ServerStates { reset, states, .. } => out.push(Incoming::States { reset, states }),
                        udp::Packet::Events { events, .. } => out.push(Incoming::Events(events)),
                        _ => {}
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
                Err(_) => break,
            }
        }
        if now - self.last_heard > Duration::from_millis(crate::TIMEOUT_MS as u64) {
            self.close("server timed out".into());
        }
        // UDP out
        if self.phase == Phase::Playing && now - self.last_states >= self.state_interval {
            self.last_states = now;
            self.ticks = self.ticks.wrapping_add(1);
            let seq = self.next_seq();
            let p = udp::Packet::ClientStates { seq, mask: 1, ticks: self.ticks, states: vec![self.state] };
            self.send_udp(udp::id::CLIENT_STATES, p.body());
            if !self.events_out.is_empty() {
                self.flush_events();
            }
        }
        out
    }

    fn next_seq(&mut self) -> u8 {
        let s = self.udp_seq;
        self.udp_seq = self.udp_seq.wrapping_add(1);
        s
    }

    fn flush_events(&mut self) {
        let mut events = std::mem::take(&mut self.events_out);
        while !events.is_empty() {
            let mut size = 4;
            let mut n = 0;
            while n < events.len() && size + 1 + events[n].data.len() <= crate::MAX_EVENT_PACKET {
                size += 1 + events[n].data.len();
                n += 1;
            }
            let batch: Vec<Event> = events.drain(..n.max(1)).collect();
            let seq = self.next_seq();
            let p = udp::Packet::Events { server: false, seq, plus_word: None, events: batch };
            self.send_udp(udp::id::CLIENT_EVENTS, p.body());
        }
    }

    fn on_tcp(&mut self, f: Frame, out: &mut Vec<Incoming>) {
        let p = tcp::Packet::decode(&f);
        match p {
            tcp::Packet::ServerDetails { socket, local_players, level, level_crc, tileset_crc, mode, max_score, plus_tail } => {
                let info = ServerInfo {
                    socket,
                    first_player: local_players,
                    level: latin1(&level),
                    level_crc,
                    tileset_crc,
                    mode,
                    max_score,
                    plus_server: !plus_tail.is_empty(),
                };
                // our players get ids from the one the server gave us
                for (i, pl) in self.players.iter_mut().enumerate() {
                    pl.player_id = info.first_player.wrapping_add(i as u8);
                }
                let details = tcp::Packet::JoiningDetails { players: self.players.clone() };
                if let Err(e) = self.send_tcp(&details) {
                    self.close(format!("tcp: {e}"));
                }
                self.info = Some(info.clone());
                self.phase = Phase::Loading;
                out.push(Incoming::ServerDetails(info));
            }
            tcp::Packet::PlayerList { players } => out.push(Incoming::PlayerList(players)),
            tcp::Packet::JoinNotify { socket, players } => out.push(Incoming::Joined { socket, players }),
            tcp::Packet::GameStart => {
                self.phase = Phase::Playing;
                // ask for the generator/trigger states (1.24 sends an empty 0x1A)
                if let Err(e) = self.send_tcp(&tcp::Packet::UpdateRequest { data: Vec::new() }) {
                    self.close(format!("tcp: {e}"));
                }
                out.push(Incoming::GameStart);
            }
            tcp::Packet::Chat { from, text, .. } => {
                out.push(Incoming::Chat { socket: from & 15, team: from >> 4, text: latin1(&text) })
            }
            tcp::Packet::LevelCycle { level_crc, tileset_crc, level } => {
                self.phase = Phase::Loading;
                out.push(Incoming::LevelCycle { level: latin1(&level), level_crc, tileset_crc })
            }
            tcp::Packet::Disconnect { reason, socket, .. } => {
                let ours = self.info.as_ref().map_or(true, |i| i.socket == socket);
                if ours {
                    self.close(format!("disconnected by the server, reason {reason}"));
                    out.push(Incoming::Disconnected { reason });
                } else {
                    out.push(Incoming::Tcp(tcp::Packet::Disconnect { reason, socket, version: VERSION_124 }));
                }
            }
            tcp::Packet::ServerStopped => {
                self.close("server stopped".into());
                out.push(Incoming::Disconnected { reason: tcp::reason::SERVER_STOPPED });
            }
            other => out.push(Incoming::Tcp(other)),
        }
    }
}
