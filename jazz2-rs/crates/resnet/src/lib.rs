//! Jazz² Resurrection's multiplayer protocol, wire-compatible with the C++ tree (`Sources/Jazz2/Multiplayer`,
//! protocol 3.9.0). Every ENet packet is `[packet type u8][payload]`; payloads are written with the C++
//! `MemoryStream`: LEB128 for variable unsigned integers, zigzag + LEB128 for signed ones, fixed-size values in
//! little-endian (what the x86 builds write natively). Channel 0 = Main (reliable), 1 = UnreliableUpdates.

pub mod client;
pub mod server;
pub mod codec;
pub mod packets;
pub mod game;
pub mod game_server;
pub mod level_wire;
pub mod dump;

/// Default UDP port.
pub const DEFAULT_PORT: u16 = 7438;
/// The protocol version this side speaks (`NCINE_PROTOCOL_VERSION`): the upstream 3.9.0 wire.
pub const PROTOCOL_VERSION: &str = "3.9.0";
/// Oldest and newest client versions a server accepts (`NCINE_PROTOCOL_VERSION_MIN` / `_MAX`), inclusive.
pub const PROTOCOL_VERSION_MIN: &str = PROTOCOL_VERSION;
pub const PROTOCOL_VERSION_MAX: &str = PROTOCOL_VERSION;

/// True when a server announcing `range` (AuthResponse, discovery, public list) lets this version in.
/// A server without a range (3.8.x) is only known to speak its own version, which is not ours.
pub fn accepted_by(range: Option<(u64, u64)>) -> bool {
    let v = parse_version(PROTOCOL_VERSION);
    range.map_or(false, |(min, max)| v >= min && v <= max)
}
/// `MultiplayerProtocolVersion` in Main.cpp; the ENet connect data is `0xDEA00000 | this`.
pub const MULTIPLAYER_PROTOCOL: u32 = 1;
/// Game id at the start of the Auth packet.
pub const GAME_ID: &[u8; 4] = b"J2R ";
/// Longest player name in bytes (UTF-8) the server accepts (`MaxPlayerNameLength` in Main.cpp; the menus stop at 24).
pub const MAX_PLAYER_NAME: usize = 32;
pub const CHANNEL_MAIN: u8 = 0;
pub const CHANNEL_UPDATES: u8 = 1;
pub const CHANNEL_COUNT: usize = 2;

/// `parseVersion` of nCine/Base/Algorithms.h: major << 48 | minor << 32 | patch ("r…" patch = 0x0FFFFFFF).
pub fn parse_version(v: &str) -> u64 {
    let mut it = v.splitn(3, '.');
    let num = |s: Option<&str>| -> u64 { s.map(|x| x.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)).unwrap_or(0) };
    let major = num(it.next());
    let minor = num(it.next());
    let patch = match it.next() {
        Some(p) if p.starts_with('r') => 0x0FFF_FFFF,
        p => num(p),
    };
    (patch & 0xFFFF_FFFF) | ((minor & 0xFFFF) << 32) | ((major & 0xFFFF) << 48)
}

#[cfg(test)]
mod tests {
    #[test]
    fn version() {
        assert_eq!(super::parse_version("3.8.1"), (3 << 48) | (8 << 32) | 1);
        assert_eq!(super::parse_version("3.9.0"), (3 << 48) | (9 << 32));
        assert_eq!(super::parse_version("2026.09.r4-f3a"), (2026 << 48) | (9 << 32) | 0x0FFF_FFFF);
    }
}
