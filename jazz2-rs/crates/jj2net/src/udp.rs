//! UDP: checksum, the player-state and game-event packets, and the connectionless server-list packets
//! (PROTOCOL.md, "UDP packets").
//!
//! Datagram: `[a][b][id][seq or arg][payload]`, where (a, b) is a mod-251 Fletcher-style sum of everything
//! from the id on.

use crate::{Dialect, Rd};

/// Checksum over `data` (the datagram from the id on): returns (byte 0, byte 1).
pub fn checksum(data: &[u8]) -> (u8, u8) {
    let (mut a, mut b) = (1u32, 1u32);
    for &x in data {
        a = (a + x as u32) % 251;
        b = (b + a) % 251;
    }
    (a as u8, b as u8)
}

/// Builds a datagram: checksum, then `id`, then `body` (which starts with the seq/arg byte).
pub fn seal(id: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 3);
    out.extend_from_slice(&[0, 0, id]);
    out.extend_from_slice(body);
    let (a, b) = checksum(&out[2..]);
    out[0] = a;
    out[1] = b;
    out
}

/// Checks a datagram; returns (id, body after the id) when it is at least 4 bytes and the checksum is right.
pub fn open(d: &[u8]) -> Option<(u8, &[u8])> {
    if d.len() < 4 {
        return None;
    }
    if checksum(&d[2..]) != (d[0], d[1]) {
        return None;
    }
    Some((d[2], &d[3..]))
}

pub mod id {
    pub const CLIENT_STATES: u8 = 0x01;
    pub const SERVER_STATES: u8 = 0x02;
    pub const PING: u8 = 0x03;
    pub const PONG: u8 = 0x04;
    pub const QUERY: u8 = 0x05;
    pub const QUERY_REPLY: u8 = 0x06;
    pub const SERVER_EVENTS: u8 = 0x07;
    pub const CLIENT_EVENTS: u8 = 0x08;
    /// JJ2+: session bind (client, right after joining) and the per-second latency ping (both ways).
    pub const PLUS_PING: u8 = 0x09;
    pub const PASSWORD: u8 = 0x0A;
    pub const PASSWORD_REPLY: u8 = 0x0B;
}

/// Size of each game event record, type byte included (exe table 0x4f2398); 0 = not a valid type.
pub const EVENT_SIZE: [u8; 64] = {
    let mut t = [0u8; 64];
    let v: [u8; 33] = [0, 4, 4, 2, 3, 2, 2, 8, 13, 2, 3, 5, 5, 2, 5, 3, 3, 3, 3, 3, 3, 4, 5, 3, 4, 5, 4, 10, 11, 4, 5, 3, 7];
    let mut i = 0;
    while i < 33 {
        t[i] = v[i];
        i += 1;
    }
    t
};

/// One player's state, plain 1.24 layout (10 bytes); JJ2+ ↔ JJ2+ has one more byte in front (`plus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PlayerState {
    /// The extra leading byte of the JJ2+ format (meaning unknown yet).
    pub plus: Option<u8>,
    pub b0: u8,
    pub flags: u8,
    /// Pixels; bit 15 of the wire value = facing right (kept in `facing_right`).
    pub x: u16,
    pub facing_right: bool,
    pub y: u16,
    pub y_flag: bool,
    /// Offset into the character's animation set (7 bits) and the flag in bit 7.
    pub anim: u8,
    /// Frame (6 bits) and 2 state bits on top.
    pub frame: u8,
    pub vx: i8,
    pub vy: i8,
}

impl PlayerState {
    pub const PLAIN_LEN: usize = 10;

    pub fn len(d: Dialect) -> usize {
        Self::PLAIN_LEN + (d == Dialect::Plus) as usize
    }

    fn read(r: &mut Rd, d: Dialect) -> Option<Self> {
        let plus = if d == Dialect::Plus { Some(r.u8()?) } else { None };
        let b0 = r.u8()?;
        let flags = r.u8()?;
        let x = r.u16()?;
        let y = r.u16()?;
        let anim = r.u8()?;
        let frame = r.u8()?;
        let vx = r.u8()? as i8;
        let vy = r.u8()? as i8;
        Some(Self {
            plus,
            b0,
            flags,
            x: x & 0x7fff,
            facing_right: x & 0x8000 != 0,
            y: y & 0x7fff,
            y_flag: y & 0x8000 != 0,
            anim,
            frame,
            vx,
            vy,
        })
    }

    fn write(&self, o: &mut Vec<u8>) {
        if let Some(p) = self.plus {
            o.push(p);
        }
        o.push(self.b0);
        o.push(self.flags);
        o.extend_from_slice(&((self.x & 0x7fff) | (self.facing_right as u16) << 15).to_le_bytes());
        o.extend_from_slice(&((self.y & 0x7fff) | (self.y_flag as u16) << 15).to_le_bytes());
        o.push(self.anim);
        o.push(self.frame);
        o.push(self.vx as u8);
        o.push(self.vy as u8);
    }
}

/// One game event record: the type (low 6 bits of the first byte), the top 2 bits of that byte, and the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: u8,
    pub hi: u8,
    pub data: Vec<u8>,
}

impl Event {
    pub fn new(kind: u8, data: Vec<u8>) -> Self {
        Self { kind, hi: 0, data }
    }
    pub fn size(kind: u8) -> usize {
        EVENT_SIZE.get(kind as usize).copied().unwrap_or(0) as usize
    }
}

/// Splits event records; `None` when a record has an unknown type or runs past the end.
pub fn split_events(mut b: &[u8]) -> Option<Vec<Event>> {
    let mut out = Vec::new();
    while let Some(&first) = b.first() {
        let kind = first & 0x3f;
        let n = Event::size(kind);
        if n == 0 || b.len() < n {
            return None;
        }
        out.push(Event { kind, hi: first >> 6, data: b[1..n].to_vec() });
        b = &b[n..];
    }
    Some(out)
}

/// Decoded UDP packets. `Raw` keeps anything that doesn't fit a known layout exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    /// 0x01: `mask` has a bit per local player that is in game; one state per set bit.
    ClientStates { seq: u8, mask: u8, ticks: u8, states: Vec<PlayerState> },
    /// 0x02: `reset` = the `00 CC` marker (a level start: drop all remote players first) came before the states;
    /// `count` is sent as is (it counts the marker as one).
    ServerStates { seq: u8, count: u8, ticks: u8, reset: bool, states: Vec<(u8, PlayerState)> },
    Ping { idx: u8, time: u32, version: [u8; 4] },
    /// flags: mode (low 4 bits) | 0x20 passworded | 0x40 version differs | 0x80 always.
    Pong { idx: u8, time: u32, flags: u8 },
    /// `ext` is what follows the index: JJ2+ list probers and browsers send [1] and get the extended reply.
    Query { idx: u8, ext: Vec<u8> },
    QueryReply { idx: u8, data: Vec<u8> },
    /// 0x07 (server) / 0x08 (client). `plus_word` is the u32 JJ2+ puts after the seq byte when both sides are JJ2+.
    Events { server: bool, seq: u8, plus_word: Option<u32>, events: Vec<Event> },
    Password { password: Vec<u8> },
    PasswordReply { ok: u8 },
    Raw { id: u8, body: Vec<u8> },
}

impl Packet {
    /// Decodes a datagram (checksum already checked by [`open`]) from its id and body.
    pub fn decode(id: u8, body: &[u8], d: Dialect) -> Packet {
        Self::parse(id, body, d).unwrap_or_else(|| Packet::Raw { id, body: body.to_vec() })
    }

    fn parse(pid: u8, body: &[u8], d: Dialect) -> Option<Packet> {
        let mut r = Rd::new(body);
        let p = match pid {
            id::CLIENT_STATES => {
                let seq = r.u8()?;
                let mask = r.u8()?;
                let ticks = r.u8()?;
                let mut states = Vec::new();
                for _ in 0..mask.count_ones() {
                    states.push(PlayerState::read(&mut r, d)?);
                }
                Packet::ClientStates { seq, mask, ticks, states }
            }
            id::SERVER_STATES => {
                let seq = r.u8()?;
                let count = r.u8()?;
                let ticks = r.u8()?;
                let mut n = count as usize;
                let reset = body.get(3..5) == Some(&[0x00, 0xCC]);
                if reset {
                    r.bytes(2)?;
                    n = n.checked_sub(1)?;
                }
                let mut states = Vec::new();
                for _ in 0..n {
                    let who = r.u8()?;
                    states.push((who, PlayerState::read(&mut r, d)?));
                }
                Packet::ServerStates { seq, count, ticks, reset, states }
            }
            id::PING => {
                let idx = r.u8()?;
                let time = r.u32()?;
                let v = r.bytes(4)?;
                // JJ2+ list probers send three more bytes; JJ2+ answers them with a plain pong
                let _ = r.rest();
                Packet::Ping { idx, time, version: [v[0], v[1], v[2], v[3]] }
            }
            id::PONG => {
                let idx = r.u8()?;
                let time = r.u32()?;
                let flags = r.u8()?;
                Packet::Pong { idx, time, flags }
            }
            id::QUERY => Packet::Query { idx: r.u8()?, ext: r.rest().to_vec() },
            id::QUERY_REPLY => {
                let idx = r.u8()?;
                Packet::QueryReply { idx, data: r.rest().to_vec() }
            }
            id::SERVER_EVENTS | id::CLIENT_EVENTS => {
                let seq = r.u8()?;
                let plus_word = if d == Dialect::Plus { Some(r.u32()?) } else { None };
                let events = split_events(r.rest())?;
                Packet::Events { server: pid == id::SERVER_EVENTS, seq, plus_word, events }
            }
            id::PASSWORD => {
                let n = r.u8()? as usize;
                Packet::Password { password: r.bytes(n)?.to_vec() }
            }
            id::PASSWORD_REPLY => Packet::PasswordReply { ok: r.u8()? },
            _ => return None,
        };
        if !r.done() {
            return None;
        }
        Some(p)
    }

    pub fn id(&self) -> u8 {
        match self {
            Packet::ClientStates { .. } => id::CLIENT_STATES,
            Packet::ServerStates { .. } => id::SERVER_STATES,
            Packet::Ping { .. } => id::PING,
            Packet::Pong { .. } => id::PONG,
            Packet::Query { .. } => id::QUERY,
            Packet::QueryReply { .. } => id::QUERY_REPLY,
            Packet::Events { server: true, .. } => id::SERVER_EVENTS,
            Packet::Events { server: false, .. } => id::CLIENT_EVENTS,
            Packet::Password { .. } => id::PASSWORD,
            Packet::PasswordReply { .. } => id::PASSWORD_REPLY,
            Packet::Raw { id, .. } => *id,
        }
    }

    /// The body after the id (starting with the seq/arg byte).
    pub fn body(&self) -> Vec<u8> {
        let mut o = Vec::new();
        match self {
            Packet::ClientStates { seq, mask, ticks, states } => {
                o.extend_from_slice(&[*seq, *mask, *ticks]);
                states.iter().for_each(|s| s.write(&mut o));
            }
            Packet::ServerStates { seq, count, ticks, reset, states } => {
                o.extend_from_slice(&[*seq, *count, *ticks]);
                if *reset {
                    o.extend_from_slice(&[0x00, 0xCC]);
                }
                for (who, s) in states {
                    o.push(*who);
                    s.write(&mut o);
                }
            }
            Packet::Ping { idx, time, version } => {
                o.push(*idx);
                o.extend_from_slice(&time.to_le_bytes());
                o.extend_from_slice(version);
            }
            Packet::Pong { idx, time, flags } => {
                o.push(*idx);
                o.extend_from_slice(&time.to_le_bytes());
                o.push(*flags);
            }
            Packet::Query { idx, ext } => {
                o.push(*idx);
                o.extend_from_slice(ext);
            }
            Packet::QueryReply { idx, data } => {
                o.push(*idx);
                o.extend_from_slice(data);
            }
            Packet::Events { seq, plus_word, events, .. } => {
                o.push(*seq);
                if let Some(w) = plus_word {
                    o.extend_from_slice(&w.to_le_bytes());
                }
                for e in events {
                    o.push((e.hi << 6) | (e.kind & 0x3f));
                    o.extend_from_slice(&e.data);
                }
            }
            Packet::Password { password } => {
                o.push(password.len() as u8);
                o.extend_from_slice(password);
            }
            Packet::PasswordReply { ok } => o.push(*ok),
            Packet::Raw { body, .. } => o.extend_from_slice(body),
        }
        o
    }

    /// The whole datagram, checksum included.
    pub fn encode(&self) -> Vec<u8> {
        seal(self.id(), &self.body())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_examples_from_j2o() {
        // the password packets from the J2O wiki and article
        assert_eq!(checksum(&[0x0A, 0x03, b's', b'e', b'x']), (0x63, 0xE9));
        assert_eq!(checksum(b"\x0A\x08password"), (0x95, 0x90));
    }

    #[test]
    fn event_sizes_match_the_exe_table() {
        assert_eq!(Event::size(0x07), 8);
        assert_eq!(Event::size(0x1B), 10);
        assert_eq!(Event::size(0x20), 7);
        assert_eq!(Event::size(0x21), 0);
        assert_eq!(Event::size(0x00), 0);
    }
}
