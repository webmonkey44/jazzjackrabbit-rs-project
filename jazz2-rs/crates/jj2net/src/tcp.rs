//! TCP: framing and the lobby/control packets (PROTOCOL.md, "TCP packets").
//!
//! Frame: `[u8 length incl. header][id][payload]`. JJ2+ adds a long form `[0][u16 length of what follows the
//! three header bytes][id][payload]`.

use crate::{GameMode, Rd};

/// Splits a TCP byte stream into frames.
#[derive(Default)]
pub struct Framer {
    buf: Vec<u8>,
}

/// One TCP frame: the id, the payload after it, and whether it came in the JJ2+ long form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub long: bool,
    pub id: u8,
    pub payload: Vec<u8>,
}

/// Longest payload a short frame can hold.
pub const SHORT_MAX_PAYLOAD: usize = 255 - 2;

impl Framer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }
    /// The next complete frame, if any. `Err` = the stream is broken (a zero-length short frame or a frame
    /// too short to hold an id); the connection should be dropped.
    pub fn next(&mut self) -> Result<Option<Frame>, &'static str> {
        let Some(&n) = self.buf.first() else { return Ok(None) };
        let (long, total, head) = if n == 0 {
            if self.buf.len() < 3 {
                return Ok(None);
            }
            let len = u16::from_le_bytes([self.buf[1], self.buf[2]]) as usize;
            if len == 0 {
                return Err("long frame without an id");
            }
            (true, 3 + len, 3)
        } else {
            if n < 2 {
                return Err("frame without an id");
            }
            (false, n as usize, 1)
        };
        if self.buf.len() < total {
            return Ok(None);
        }
        let id = self.buf[head];
        let payload = self.buf[head + 1..total].to_vec();
        self.buf.drain(..total);
        Ok(Some(Frame { long, id, payload }))
    }
    /// Bytes waiting for the rest of a frame.
    pub fn pending(&self) -> usize {
        self.buf.len()
    }
}

impl Frame {
    pub fn new(id: u8, payload: Vec<u8>) -> Self {
        let long = payload.len() > SHORT_MAX_PAYLOAD;
        Self { long, id, payload }
    }
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.payload.len() + 4);
        if self.long || self.payload.len() > SHORT_MAX_PAYLOAD {
            out.push(0);
            out.extend_from_slice(&((self.payload.len() + 1) as u16).to_le_bytes());
        } else {
            out.push((self.payload.len() + 2) as u8);
        }
        out.push(self.id);
        out.extend_from_slice(&self.payload);
        out
    }
}

/// Packet ids (1.24).
pub mod id {
    pub const DISCONNECT: u8 = 0x0D;
    pub const JOINING_DETAILS: u8 = 0x0E;
    pub const JOIN_REQUEST: u8 = 0x0F;
    pub const SERVER_DETAILS: u8 = 0x10;
    pub const JOIN_NOTIFY: u8 = 0x11;
    pub const PLAYER_LIST: u8 = 0x12;
    pub const GAME_START: u8 = 0x13;
    pub const FILE_DATA: u8 = 0x14;
    pub const DOWNLOAD_REQUEST: u8 = 0x15;
    pub const LEVEL_CYCLE: u8 = 0x16;
    pub const PLAYER_SYNC: u8 = 0x17;
    pub const EVENTS_UPDATE: u8 = 0x18;
    pub const SERVER_STOPPED: u8 = 0x19;
    pub const UPDATE_REQUEST: u8 = 0x1A;
    pub const CHAT: u8 = 0x1B;
    /// JJ2+ hello, both ways, right after the server details.
    pub const PLUS_HELLO: u8 = 0x3F;
}

/// Disconnect reasons (0x0D).
pub mod reason {
    pub const SERVER_FULL: u8 = 1;
    pub const VERSION: u8 = 2;
    pub const HANDSHAKE: u8 = 4;
    pub const SHAREWARE: u8 = 5;
    pub const DOWNLOAD: u8 = 6;
    pub const CONNECTION_LOST: u8 = 7;
    pub const WINSOCK: u8 = 8;
    pub const TIMEOUT: u8 = 9;
    pub const SERVER_STOPPED: u8 = 10;
    pub const KICKED: u8 = 11;
    pub const BANNED: u8 = 12;
}

/// A player as sent in 0x0E / 0x11 (and with a socket in 0x12), plain 1.24 layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerInfo {
    pub player_id: u8,
    /// Character in bits 0-1 (0 Jazz, 1 Spaz, 2 Bird, 3 Lori/Frog), team in bit 4; other bits kept as sent.
    pub team_char: u8,
    pub fur: [u8; 4],
    /// Name bytes (no terminator; JJ2 uses Latin-1 with colour codes).
    pub name: Vec<u8>,
}

impl PlayerInfo {
    pub fn character(&self) -> u8 {
        self.team_char & 3
    }
    pub fn team(&self) -> u8 {
        (self.team_char >> 4) & 1
    }
    fn read(r: &mut Rd) -> Option<Self> {
        let player_id = r.u8()?;
        let team_char = r.u8()?;
        let f = r.bytes(4)?;
        let name = r.cstr()?.to_vec();
        Some(Self { player_id, team_char, fur: [f[0], f[1], f[2], f[3]], name })
    }
    fn write(&self, out: &mut Vec<u8>) {
        out.push(self.player_id);
        out.push(self.team_char);
        out.extend_from_slice(&self.fur);
        out.extend_from_slice(&self.name);
        out.push(0);
    }
}

/// Decoded TCP packets. `Raw` keeps anything that doesn't fit a known layout exactly (JJ2+ ids and variants).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    Disconnect { reason: u8, socket: u8, version: [u8; 4] },
    JoinRequest { udp_port: u16, version: [u8; 4], local_players: u8 },
    JoiningDetails { players: Vec<PlayerInfo> },
    ServerDetails {
        socket: u8,
        local_players: u8,
        level: Vec<u8>,
        level_crc: u32,
        tileset_crc: u32,
        mode: GameMode,
        max_score: u8,
        /// JJ2+ servers append 23 bytes (also to plain clients, which ignore them); empty from 1.24.
        plus_tail: Vec<u8>,
    },
    JoinNotify { socket: u8, players: Vec<PlayerInfo> },
    PlayerList { players: Vec<(u8, PlayerInfo)> },
    GameStart,
    LevelCycle { level_crc: u32, tileset_crc: u32, level: Vec<u8> },
    /// 0x17: per-player state sync (fields partly unknown, see PROTOCOL.md).
    PlayerSync { player: u8, data: Vec<u8> },
    EventsUpdate { data: Vec<u8> },
    ServerStopped,
    /// 0x1A; JJ2+ clients send 4 bytes (the level checksum part of the 0x10 tail).
    UpdateRequest { data: Vec<u8> },
    /// Socket in the low nibble, team in the high nibble of `from`; `sep` is 0x20 in 1.24, 0 in JJ2+ long form.
    Chat { from: u8, sep: u8, text: Vec<u8> },
    Raw { id: u8, payload: Vec<u8> },
}

impl Packet {
    /// Decodes one frame. `long` frames (JJ2+) are kept raw unless a layout is known to hold for them; the
    /// frame's `long` flag is kept by the caller through [`Packet::to_frame`].
    pub fn decode(f: &Frame) -> Packet {
        Self::parse(f).unwrap_or_else(|| Packet::Raw { id: f.id, payload: f.payload.clone() })
    }

    fn parse(f: &Frame) -> Option<Packet> {
        let mut r = Rd::new(&f.payload);
        let p = match f.id {
            id::DISCONNECT => {
                let reason = r.u8()?;
                let socket = r.u8()?;
                let v = r.bytes(4)?;
                Packet::Disconnect { reason, socket, version: [v[0], v[1], v[2], v[3]] }
            }
            id::JOIN_REQUEST => {
                let udp_port = r.u16()?;
                let v = r.bytes(4)?;
                let local_players = r.u8()?;
                Packet::JoinRequest { udp_port, version: [v[0], v[1], v[2], v[3]], local_players }
            }
            id::JOINING_DETAILS => {
                let n = r.u8()?;
                let mut players = Vec::new();
                for _ in 0..n {
                    players.push(PlayerInfo::read(&mut r)?);
                }
                Packet::JoiningDetails { players }
            }
            id::SERVER_DETAILS => {
                let socket = r.u8()?;
                let local_players = r.u8()?;
                let n = r.u8()? as usize;
                let level = r.bytes(n)?.to_vec();
                let level_crc = r.u32()?;
                let tileset_crc = r.u32()?;
                let mode = GameMode::from_u8(r.u8()?);
                let max_score = r.u8()?;
                let plus_tail = r.rest().to_vec();
                Packet::ServerDetails { socket, local_players, level, level_crc, tileset_crc, mode, max_score, plus_tail }
            }
            id::JOIN_NOTIFY => {
                let socket = r.u8()?;
                let n = r.u8()?;
                let mut players = Vec::new();
                for _ in 0..n {
                    players.push(PlayerInfo::read(&mut r)?);
                }
                Packet::JoinNotify { socket, players }
            }
            id::PLAYER_LIST => {
                let n = r.u8()?;
                let mut players = Vec::new();
                for _ in 0..n {
                    let s = r.u8()?;
                    players.push((s, PlayerInfo::read(&mut r)?));
                }
                Packet::PlayerList { players }
            }
            id::GAME_START => Packet::GameStart,
            id::LEVEL_CYCLE => {
                let level_crc = r.u32()?;
                let tileset_crc = r.u32()?;
                let n = r.u8()? as usize;
                let level = r.bytes(n)?.to_vec();
                Packet::LevelCycle { level_crc, tileset_crc, level }
            }
            id::PLAYER_SYNC => {
                let player = r.u8()?;
                Packet::PlayerSync { player, data: r.rest().to_vec() }
            }
            id::EVENTS_UPDATE => Packet::EventsUpdate { data: r.rest().to_vec() },
            id::SERVER_STOPPED => Packet::ServerStopped,
            id::UPDATE_REQUEST => Packet::UpdateRequest { data: r.rest().to_vec() },
            id::CHAT => {
                let from = r.u8()?;
                let sep = r.u8()?;
                Packet::Chat { from, sep, text: r.rest().to_vec() }
            }
            _ => return None,
        };
        // exact fit only; anything left over means a variant we don't know (kept raw)
        if !r.done() {
            return None;
        }
        Some(p)
    }

    pub fn id(&self) -> u8 {
        match self {
            Packet::Disconnect { .. } => id::DISCONNECT,
            Packet::JoinRequest { .. } => id::JOIN_REQUEST,
            Packet::JoiningDetails { .. } => id::JOINING_DETAILS,
            Packet::ServerDetails { .. } => id::SERVER_DETAILS,
            Packet::JoinNotify { .. } => id::JOIN_NOTIFY,
            Packet::PlayerList { .. } => id::PLAYER_LIST,
            Packet::GameStart => id::GAME_START,
            Packet::LevelCycle { .. } => id::LEVEL_CYCLE,
            Packet::PlayerSync { .. } => id::PLAYER_SYNC,
            Packet::EventsUpdate { .. } => id::EVENTS_UPDATE,
            Packet::ServerStopped => id::SERVER_STOPPED,
            Packet::UpdateRequest { .. } => id::UPDATE_REQUEST,
            Packet::Chat { .. } => id::CHAT,
            Packet::Raw { id, .. } => *id,
        }
    }

    pub fn payload(&self) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            Packet::Disconnect { reason, socket, version } => {
                o.push(*reason);
                o.push(*socket);
                o.extend_from_slice(version);
            }
            Packet::JoinRequest { udp_port, version, local_players } => {
                o.extend_from_slice(&udp_port.to_le_bytes());
                o.extend_from_slice(version);
                o.push(*local_players);
            }
            Packet::JoiningDetails { players } => {
                o.push(players.len() as u8);
                players.iter().for_each(|p| p.write(&mut o));
            }
            Packet::ServerDetails { socket, local_players, level, level_crc, tileset_crc, mode, max_score, plus_tail } => {
                o.push(*socket);
                o.push(*local_players);
                o.push(level.len() as u8);
                o.extend_from_slice(level);
                o.extend_from_slice(&level_crc.to_le_bytes());
                o.extend_from_slice(&tileset_crc.to_le_bytes());
                o.push(mode.to_u8());
                o.push(*max_score);
                o.extend_from_slice(plus_tail);
            }
            Packet::JoinNotify { socket, players } => {
                o.push(*socket);
                o.push(players.len() as u8);
                players.iter().for_each(|p| p.write(&mut o));
            }
            Packet::PlayerList { players } => {
                o.push(players.len() as u8);
                for (s, p) in players {
                    o.push(*s);
                    p.write(&mut o);
                }
            }
            Packet::GameStart | Packet::ServerStopped => {}
            Packet::LevelCycle { level_crc, tileset_crc, level } => {
                o.extend_from_slice(&level_crc.to_le_bytes());
                o.extend_from_slice(&tileset_crc.to_le_bytes());
                o.push(level.len() as u8);
                o.extend_from_slice(level);
            }
            Packet::PlayerSync { player, data } => {
                o.push(*player);
                o.extend_from_slice(data);
            }
            Packet::EventsUpdate { data } | Packet::UpdateRequest { data } => o.extend_from_slice(data),
            Packet::Chat { from, sep, text } => {
                o.push(*from);
                o.push(*sep);
                o.extend_from_slice(text);
            }
            Packet::Raw { payload, .. } => o.extend_from_slice(payload),
        }
        o
    }

    /// The frame for this packet; `long` asks for the JJ2+ long form (used anyway when the payload is too big).
    pub fn to_frame(&self, long: bool) -> Frame {
        let payload = self.payload();
        Frame { long: long || payload.len() > SHORT_MAX_PAYLOAD, id: self.id(), payload }
    }
}
