//! Packet ids and the handshake packets (Main.cpp of the C++ tree). Every parse is bounds-checked and caps
//! every length it reads, so hostile input yields `Malformed` and never a large allocation.

use crate::codec::{Malformed, Reader, Writer, R};

pub mod client {
    pub const PING: u8 = 1;
    pub const RPC: u8 = 3;
    pub const AUTH: u8 = 10;
    pub const LEVEL_READY: u8 = 11;
    pub const CHAT_MESSAGE: u8 = 12;
    pub const VALIDATE_ASSETS_RESPONSE: u8 = 13;
    pub const FORCE_RESYNC_ACTORS: u8 = 20;
    pub const PLAYER_READY: u8 = 30;
    pub const PLAYER_UPDATE: u8 = 31;
    pub const PLAYER_KEY_PRESS: u8 = 32;
    pub const PLAYER_CHANGE_WEAPON_REQUEST: u8 = 33;
    pub const PLAYER_SPECTATE_REQUEST: u8 = 34;
    pub const PLAYER_ACK_WARPED: u8 = 35;
    pub const PLAYER_CHANGE_CHARACTER: u8 = 36;
    pub const PLAYER_CHANGE_TEAM_REQUEST: u8 = 37;
}

pub mod server {
    pub const PONG: u8 = 1;
    pub const RPC: u8 = 3;
    pub const AUTH_RESPONSE: u8 = 70;
    pub const PEER_SET_PROPERTY: u8 = 71;
    pub const VALIDATE_ASSETS: u8 = 72;
    pub const STREAM_ASSET: u8 = 73;
    pub const LOAD_LEVEL: u8 = 80;
    pub const LEVEL_SET_PROPERTY: u8 = 81;
    pub const LEVEL_RESET_PROPERTIES: u8 = 82;
    pub const SHOW_IN_GAME_LOBBY: u8 = 83;
    pub const FADE_OUT: u8 = 84;
    pub const PLAY_SFX: u8 = 85;
    pub const PLAY_COMMON_SFX: u8 = 86;
    pub const SHOW_ALERT: u8 = 87;
    pub const CHAT_MESSAGE: u8 = 88;
    pub const SYNC_TILE_MAP: u8 = 89;
    pub const SET_TRIGGER: u8 = 90;
    pub const ADVANCE_TILE_ANIMATION: u8 = 91;
    pub const REVERT_TILE_ANIMATION: u8 = 92;
    pub const CREATE_DEBRIS: u8 = 93;
    /// 3.9.0: stops a sound started with the Exclusive flag (VarU32 actor id, VarU32 length + identifier)
    pub const STOP_SFX: u8 = 94;
    pub const CREATE_CONTROLLABLE_PLAYER: u8 = 110;
    pub const CREATE_REMOTE_ACTOR: u8 = 111;
    pub const CREATE_MIRRORED_ACTOR: u8 = 112;
    pub const DESTROY_REMOTE_ACTOR: u8 = 113;
    pub const UPDATE_ALL_ACTORS: u8 = 114;
    pub const CHANGE_REMOTE_ACTOR_METADATA: u8 = 115;
    pub const MARK_REMOTE_ACTOR_AS_PLAYER: u8 = 116;
    pub const UPDATE_POSITIONS_IN_ROUND: u8 = 117;
    pub const SYNC_RACE_CHECKPOINTS: u8 = 118;
    pub const SYNC_TEAM_SCORES: u8 = 119;
    pub const SYNC_SCOREBOARD: u8 = 120;
    pub const SYNC_ROUND_RESULTS: u8 = 121;
    pub const PLAYER_SET_PROPERTY: u8 = 130;
    pub const PLAYER_RESET_PROPERTIES: u8 = 131;
    pub const PLAYER_RESPAWN: u8 = 132;
    pub const PLAYER_MOVE_INSTANTLY: u8 = 133;
    pub const PLAYER_ACK_WARPED: u8 = 134;
    pub const PLAYER_ACTIVATE_FORCE: u8 = 135;
    pub const PLAYER_EMIT_WEAPON_FLARE: u8 = 136;
    pub const PLAYER_CHANGE_WEAPON: u8 = 137;
    pub const PLAYER_TAKE_DAMAGE: u8 = 138;
    pub const PLAYER_PUSH: u8 = 139;
    pub const PLAYER_ACTIVATE_SPRING: u8 = 140;
    pub const PLAYER_WARP_IN: u8 = 141;
}

/// Disconnect / kick reasons (Reason.h), sent as the ENet disconnect data.
#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Unknown,
    Disconnected,
    InvalidParameter,
    IncompatibleVersion,
    ProtocolViolation,
    SecurityPolicyViolation,
    AuthFailed,
    InvalidPassword,
    InvalidPlayerName,
    NotInWhitelist,
    Requires3rdPartyAuthProvider,
    ServerIsFull,
    ServerNotReady,
    ServerStopped,
    ServerStoppedForMaintenance,
    ServerStoppedForReconfiguration,
    ServerStoppedForUpdate,
    ConnectionLost,
    ConnectionTimedOut,
    Kicked,
    Banned,
    CheatingDetected,
    AssetStreamingNotAllowed,
    Idle,
}

impl Reason {
    pub fn from_u32(v: u32) -> Reason {
        const ALL: [Reason; 24] = [
            Reason::Unknown, Reason::Disconnected, Reason::InvalidParameter, Reason::IncompatibleVersion,
            Reason::ProtocolViolation, Reason::SecurityPolicyViolation, Reason::AuthFailed, Reason::InvalidPassword,
            Reason::InvalidPlayerName, Reason::NotInWhitelist, Reason::Requires3rdPartyAuthProvider, Reason::ServerIsFull,
            Reason::ServerNotReady, Reason::ServerStopped, Reason::ServerStoppedForMaintenance,
            Reason::ServerStoppedForReconfiguration, Reason::ServerStoppedForUpdate, Reason::ConnectionLost,
            Reason::ConnectionTimedOut, Reason::Kicked, Reason::Banned, Reason::CheatingDetected,
            Reason::AssetStreamingNotAllowed, Reason::Idle,
        ];
        ALL.get(v as usize).copied().unwrap_or(Reason::Unknown)
    }
}

/// Caps on lengths read from the network.
pub const MAX_PASSWORD: usize = 256;
pub const MAX_PATH: usize = 1024;
pub const MAX_LEVEL_NAME: usize = 256;
pub const MAX_ASSETS: u32 = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Auth {
    pub protocol_version: u64,
    pub uuid: [u8; 16],
    pub password: Vec<u8>,
    pub name: Vec<u8>,
    pub device_id: Vec<u8>,
    pub user_id: u64,
    pub fur_color: u32,
}

impl Auth {
    pub fn write(&self, w: &mut Writer) {
        w.bytes(crate::GAME_ID).var_u64(self.protocol_version).bytes(&self.uuid).str_var(&self.password);
        w.str_u8(&self.name).str_u8(&self.device_id).var_u64(self.user_id).u32(self.fur_color);
    }
    /// Reads Auth. Fails on a bad game id; the version is returned for the caller to compare.
    pub fn read(r: &mut Reader) -> R<Auth> {
        if r.bytes(4)? != crate::GAME_ID {
            return Err(Malformed);
        }
        let protocol_version = r.var_u64()?;
        let mut uuid = [0; 16];
        uuid.copy_from_slice(r.bytes(16)?);
        let password = r.str_var(MAX_PASSWORD)?.to_vec();
        let name = r.str_u8()?.to_vec();
        let device_id = r.str_u8()?.to_vec();
        let user_id = r.var_u64()?;
        let fur_color = r.u32()?;
        Ok(Auth { protocol_version, uuid, password, name, device_id, user_id, fur_color })
    }
}

/// Player name rules (server side): 1..=24 bytes of UTF-8 without control characters.
pub fn valid_player_name(name: &[u8]) -> bool {
    !name.is_empty() && name.len() <= crate::MAX_PLAYER_NAME && std::str::from_utf8(name).map_or(false, |s| !s.chars().any(char::is_control))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthResponse {
    pub flags: u8,
    /// 14 bytes of the server's id followed by its port (little-endian).
    pub server_id: [u8; 16],
    /// 3.9.0: the client versions the server accepts (flag 0x01), `None` from a 3.8.x server.
    pub version_range: Option<(u64, u64)>,
}

impl AuthResponse {
    /// Flags bit: the accepted version range follows the server id.
    pub const FLAG_VERSION_RANGE: u8 = 0x01;

    pub fn write(&self, w: &mut Writer) {
        let flags = if self.version_range.is_some() { self.flags | Self::FLAG_VERSION_RANGE } else { self.flags & !Self::FLAG_VERSION_RANGE };
        w.u8(flags).bytes(&self.server_id);
        if let Some((min, max)) = self.version_range {
            w.var_u64(min).var_u64(max);
        }
    }
    pub fn read(r: &mut Reader) -> R<AuthResponse> {
        let flags = r.u8()?;
        let mut server_id = [0; 16];
        server_id.copy_from_slice(r.bytes(16)?);
        let version_range = if flags & Self::FLAG_VERSION_RANGE != 0 { Some((r.var_u64()?, r.var_u64()?)) } else { None };
        Ok(AuthResponse { flags, server_id, version_range })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetRef {
    pub kind: u8,
    pub path: Vec<u8>,
}

/// ValidateAssets: a list of (type, path).
pub fn read_validate_assets(r: &mut Reader) -> R<Vec<AssetRef>> {
    let n = r.var_u32()?;
    if n > MAX_ASSETS {
        return Err(Malformed);
    }
    let mut v = Vec::new();
    for _ in 0..n {
        let kind = r.u8()?;
        let path = r.str_var(MAX_PATH)?.to_vec();
        v.push(AssetRef { kind, path });
    }
    Ok(v)
}

pub fn write_validate_assets(w: &mut Writer, assets: &[AssetRef]) {
    w.var_u32(assets.len() as u32);
    for a in assets {
        w.u8(a.kind).str_var(&a.path);
    }
}

/// One answer in ValidateAssetsResponse: size 0 + crc 0 = missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetState {
    pub asset: AssetRef,
    pub size: i64,
    pub crc32: u32,
}

pub fn write_validate_assets_response(w: &mut Writer, states: &[AssetState]) {
    w.var_u32(states.len() as u32);
    for s in states {
        w.u8(s.asset.kind).str_var(&s.asset.path).var_i64(s.size).u32(s.crc32);
    }
}

pub fn read_validate_assets_response(r: &mut Reader) -> R<Vec<AssetState>> {
    let n = r.var_u32()?;
    if n > MAX_ASSETS {
        return Err(Malformed);
    }
    let mut v = Vec::new();
    for _ in 0..n {
        let kind = r.u8()?;
        let path = r.str_var(MAX_PATH)?.to_vec();
        let size = r.var_i64()?;
        let crc32 = r.u32()?;
        v.push(AssetState { asset: AssetRef { kind, path }, size, crc32 });
    }
    Ok(v)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadLevel {
    pub flags: u32,
    pub level_state: u8,
    pub game_mode: u8,
    pub last_exit_type: u8,
    pub level_name: Vec<u8>,
    pub initial_health: i32,
    pub max_game_time_secs: u32,
    pub total_kills: u32,
    pub total_laps: u32,
    pub total_treasure: u32,
    pub allowed_player_types: u8,
}

impl LoadLevel {
    pub const REFORGED: u32 = 0x01;
    pub const LEDGE_CLIMB: u32 = 0x02;
    pub const ELIMINATION: u32 = 0x04;
    pub const SPECTATE: u32 = 0x08;
    pub const STACKING: u32 = 0x10;

    pub fn write(&self, w: &mut Writer) {
        w.var_u32(self.flags).u8(self.level_state).u8(self.game_mode).u8(self.last_exit_type).str_var(&self.level_name);
        w.var_i32(self.initial_health).var_u32(self.max_game_time_secs).var_u32(self.total_kills);
        w.var_u32(self.total_laps).var_u32(self.total_treasure).u8(self.allowed_player_types);
    }
    pub fn read(r: &mut Reader) -> R<LoadLevel> {
        Ok(LoadLevel {
            flags: r.var_u32()?,
            level_state: r.u8()?,
            game_mode: r.u8()?,
            last_exit_type: r.u8()?,
            level_name: r.str_var(MAX_LEVEL_NAME)?.to_vec(),
            initial_health: r.var_i32()?,
            max_game_time_secs: r.var_u32()?,
            total_kills: r.var_u32()?,
            total_laps: r.var_u32()?,
            total_treasure: r.var_u32()?,
            allowed_player_types: r.u8()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_round_trip_and_bad_input() {
        let a = Auth { protocol_version: crate::parse_version("3.9.0"), uuid: [7; 16], password: b"pw".to_vec(), name: b"Jazz".to_vec(), device_id: b"dev".to_vec(), user_id: 0, fur_color: 0x11223344 };
        let mut w = Writer::new();
        a.write(&mut w);
        assert_eq!(Auth::read(&mut Reader::new(&w.buf)).unwrap(), a);
        // every truncation fails cleanly
        for n in 0..w.buf.len() {
            assert!(Auth::read(&mut Reader::new(&w.buf[..n])).is_err(), "len {n}");
        }
        // a 4 GB password length is refused without allocating
        let mut bad = Writer::new();
        bad.bytes(crate::GAME_ID).var_u64(1).bytes(&[0; 16]).var_u32(u32::MAX);
        assert!(Auth::read(&mut Reader::new(&bad.buf)).is_err());
    }

    #[test]
    fn names() {
        assert!(valid_player_name(b"Spaz"));
        assert!(!valid_player_name(b""));
        assert!(!valid_player_name(b"a\nb"));
        assert!(!valid_player_name(&[b'x'; 33]));
        assert!(!valid_player_name(&[0xFF]));
    }

    #[test]
    fn load_level_round_trip() {
        let l = LoadLevel { flags: 0x1B, level_state: 2, game_mode: 1, last_exit_type: 0, level_name: b"unknown/battle1".to_vec(), initial_health: -1, max_game_time_secs: 600, total_kills: 10, total_laps: 0, total_treasure: 0, allowed_player_types: 7 };
        let mut w = Writer::new();
        l.write(&mut w);
        assert_eq!(LoadLevel::read(&mut Reader::new(&w.buf)).unwrap(), l);
    }

    #[test]
    fn fuzz_never_panics() {
        let mut x = 0x2545F491u32;
        for _ in 0..20000 {
            let n = (x % 64) as usize;
            let buf: Vec<u8> = (0..n).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x as u8 }).collect();
            let _ = Auth::read(&mut Reader::new(&buf));
            let _ = LoadLevel::read(&mut Reader::new(&buf));
            let _ = read_validate_assets(&mut Reader::new(&buf));
            let _ = read_validate_assets_response(&mut Reader::new(&buf));
            let _ = AuthResponse::read(&mut Reader::new(&buf));
        }
    }

    #[test]
    fn auth_response_version_range() {
        let v = crate::parse_version("3.9.0");
        let mut w = Writer::new();
        AuthResponse { flags: 0, server_id: [5; 16], version_range: Some((v, v)) }.write(&mut w);
        assert_eq!(w.buf[0], AuthResponse::FLAG_VERSION_RANGE);
        let a = AuthResponse::read(&mut Reader::new(&w.buf)).unwrap();
        assert_eq!(a.version_range, Some((v, v)));
        assert!(crate::accepted_by(a.version_range));
        // A 3.8.x server sends no range: not accepted, and the 17-byte packet still parses
        let old = AuthResponse::read(&mut Reader::new(&[0; 17])).unwrap();
        assert_eq!(old.version_range, None);
        assert!(!crate::accepted_by(old.version_range));
        assert!(!crate::accepted_by(Some((crate::parse_version("3.8.0"), crate::parse_version("3.8.1")))));
    }
}
