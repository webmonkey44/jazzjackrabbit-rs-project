//! The original Jazz Jackrabbit 2 (1.24) network protocol and the JJ2+ additions known so far.
//!
//! Layouts and sources: `jj2/PROTOCOL.md`. `tcp` and `udp` are a pure codec (no sockets): framing for TCP, the
//! UDP checksum, and packet types that decode and encode byte-exactly; `client` is a non-blocking client session
//! on std sockets (plain 1.24, which 1.24 and JJ2+ servers both accept). A packet whose bytes don't fit the
//! documented layout exactly decodes to a `Raw` variant, so `encode(decode(x)) == x` always holds and nothing
//! unknown is lost when a server or relay passes it on.

pub mod client;
pub mod server;
pub mod listserver;
pub mod tcp;
pub mod udp;
pub mod upnp;

/// Default game port (TCP and UDP).
pub const GAME_PORT: u16 = 10052;
/// List server port the game client queries.
pub const LIST_PORT: u16 = 10053;
/// The version bytes 1.24 sends in the join request and pings (`"1.24  "` without the "1.").
pub const VERSION_124: [u8; 4] = *b"24  ";
/// The version bytes of 1.23 / 1.21.
pub const VERSION_123: [u8; 4] = *b"21  ";
/// A client drops the server after this long without packets.
pub const TIMEOUT_MS: u32 = 10_000;
/// Event packets are cut at this many bytes (header included).
pub const MAX_EVENT_PACKET: usize = 250;

/// Which flavour of the protocol a connection speaks. A JJ2+ server talks `Plain` to a plain 1.24 client, and
/// a JJ2+ client talks `Plain` to a 1.24 server; `Plus` is used when both sides are JJ2+.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Plain,
    Plus,
}

/// Game modes as sent in the server details (0x10) and the low bits of the pong flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameMode {
    Single,
    Coop,
    Battle,
    Race,
    Treasure,
    Ctf,
    Other(u8),
}

impl GameMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Single,
            1 => Self::Coop,
            2 => Self::Battle,
            3 => Self::Race,
            4 => Self::Treasure,
            5 => Self::Ctf,
            v => Self::Other(v),
        }
    }
    pub fn to_u8(self) -> u8 {
        match self {
            Self::Single => 0,
            Self::Coop => 1,
            Self::Battle => 2,
            Self::Race => 3,
            Self::Treasure => 4,
            Self::Ctf => 5,
            Self::Other(v) => v,
        }
    }
}

/// Little reader over a byte slice; every read is bounds-checked.
pub(crate) struct Rd<'a> {
    pub b: &'a [u8],
    pub i: usize,
}

impl<'a> Rd<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Self { b, i: 0 }
    }
    pub fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.i)?;
        self.i += 1;
        Some(v)
    }
    pub fn u16(&mut self) -> Option<u16> {
        let s = self.b.get(self.i..self.i + 2)?;
        self.i += 2;
        Some(u16::from_le_bytes([s[0], s[1]]))
    }
    pub fn u32(&mut self) -> Option<u32> {
        let s = self.b.get(self.i..self.i + 4)?;
        self.i += 4;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.i..self.i + n)?;
        self.i += n;
        Some(s)
    }
    /// A zero-terminated string; the terminator is consumed but not returned.
    pub fn cstr(&mut self) -> Option<&'a [u8]> {
        let rest = self.b.get(self.i..)?;
        let n = rest.iter().position(|&c| c == 0)?;
        self.i += n + 1;
        Some(&rest[..n])
    }
    pub fn rest(&mut self) -> &'a [u8] {
        let r = &self.b[self.i.min(self.b.len())..];
        self.i = self.b.len();
        r
    }
    pub fn done(&self) -> bool {
        self.i == self.b.len()
    }
}

/// "YYYY-MM-DD HH:MM:SS" in UTC, for the log (as jjadmin's `utc_now()`: days to civil date after H. Hinnant)
pub fn utc_now() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let (days, secs) = (t.div_euclid(86400), t.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", secs / 3600, secs % 3600 / 60, secs % 60)
}
