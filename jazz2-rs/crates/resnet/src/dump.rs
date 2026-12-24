//! Normalised text lines of the packets a client receives, for comparing the C++ and the Rust servers (the
//! two must send the same; RES-SERVER-RUST.md). What depends on the clock or on the server's own numbering
//! is left out or renumbered:
//!  - UpdateAllActors: the server time and frame count are dropped, the rest is inflated and shown;
//!  - PeerSetProperty: peer ids become p1, p2... in the order they are first seen;
//!  - Pong is dropped;
//!  - LevelSetProperty State: the time left is dropped (it is the clock's), the waiting count kept;
//!  - SyncScoreboard: the rows sorted by player index, the ping dropped (the C++ walks a hash map);
//!  - an asset stream becomes one line when it ends; a level is shown by its inflated contents (the two
//!    servers' deflate output differs), anything else by its CRC.

use crate::codec::Reader;
use crate::packets::server as sp;
use std::collections::HashMap;
use std::fmt::Write;

/// Peer ids in the order first seen
#[derive(Default)]
pub struct Normaliser {
    peers: HashMap<u64, usize>,
    /// the asset being streamed: (type, path, bytes so far)
    stream: Option<(u8, String, Vec<u8>)>,
}

impl Normaliser {
    fn peer(&mut self, id: u64) -> String {
        if id == 0 {
            return "p0".into();
        }
        let n = self.peers.len() + 1;
        format!("p{}", self.peers.entry(id).or_insert(n))
    }

    /// One line for the packet (`None`: left out)
    pub fn line(&mut self, channel: u8, kind: u8, payload: &[u8]) -> Option<String> {
        let mut out = format!("ch{channel} {}", name(kind));
        match kind {
            sp::PONG => return None,
            sp::STREAM_ASSET => {
                let mut r = Reader::new(payload);
                match r.u8().ok()? {
                    1 => {
                        let kind = r.u8().ok()?;
                        let path = String::from_utf8_lossy(r.str_var(4096).ok()?).into_owned();
                        self.stream = Some((kind, path, Vec::new()));
                        return None;
                    }
                    2 => {
                        let n = r.var_i64().ok()? as usize;
                        self.stream.as_mut()?.2.extend_from_slice(r.rest().get(..n)?);
                        return None;
                    }
                    _ => {
                        let (kind, path, data) = self.stream.take()?;
                        let _ = write!(out, " type={kind} {path:?}");
                        match crate::level_wire::wire_contents(&data) {
                            Some((flags, body, trailer)) => {
                                let _ = write!(out, " level flags={flags:04x} body={}:{:08x} trailer={}:{:08x}", body.len(), crate::codec::crc32(&body), trailer.len(), crate::codec::crc32(&trailer));
                            }
                            None => {
                                let _ = write!(out, " size={} crc={:08x}", data.len(), crate::codec::crc32(&data));
                            }
                        }
                    }
                }
            }
            sp::UPDATE_ALL_ACTORS => {
                let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(payload, 1 << 22).ok()?;
                let mut r = Reader::new(&raw);
                let _now = r.var_u32().ok()?;
                let _frames = r.var_u64().ok()?;
                let count = r.var_u32().ok()?;
                let _ = write!(out, " count={} resync={} {}", count >> 1, count & 1, hex(r.rest()));
            }
            sp::LEVEL_SET_PROPERTY if payload.first() == Some(&1) && payload.len() >= 2 => {
                let st = payload[1];
                if st == 3 {
                    let _ = write!(out, " {}", hex(payload));
                } else {
                    let _ = write!(out, " 01{st:02x} time");
                    // RESNET_DUMP_TIME=1: the value as well (for timing checks, not for diffs)
                    if std::env::var_os("RESNET_DUMP_TIME").is_some() {
                        let _ = write!(out, " {}", hex(&payload[2..]));
                    }
                }
            }
            sp::SYNC_SCOREBOARD => {
                let mut r = Reader::new(payload);
                let n = r.var_u32().ok()?;
                let mut rows = Vec::new();
                for _ in 0..n.min(256) {
                    let index = r.var_u32().ok()?;
                    let team = r.u8().ok()?;
                    let (k, d, p, e) = (r.var_u32().ok()?, r.var_u32().ok()?, r.var_u32().ok()?, r.var_u32().ok()?);
                    let _ping = r.var_i32().ok()?;
                    let name = String::from_utf8_lossy(r.str_var(4096).ok()?).into_owned();
                    rows.push((index, format!("[{index} t{team} k{k} d{d} p{p} e{e} {name:?}]")));
                }
                rows.sort();
                let _ = write!(out, " {n}");
                for (_, row) in rows {
                    let _ = write!(out, " {row}");
                }
            }
            sp::PEER_SET_PROPERTY => {
                let mut r = Reader::new(payload);
                let ty = r.u8().ok()?;
                let id = r.var_u64().ok()?;
                let p = self.peer(id);
                let _ = write!(out, " type={ty} {p}");
                if ty == 3 {
                    // Roasted: victim name, attacker peer, attacker name
                    let victim = r.str_u8().ok()?.to_vec();
                    let a = r.var_u64().ok()?;
                    let attacker = r.str_u8().ok()?.to_vec();
                    let pa = self.peer(a);
                    let _ = write!(out, " {:?} by {pa} {:?}", String::from_utf8_lossy(&victim), String::from_utf8_lossy(&attacker));
                } else {
                    let _ = write!(out, " {}", hex(r.rest()));
                }
            }
            _ => {
                let _ = write!(out, " {}", hex(payload));
            }
        }
        Some(out)
    }
}

fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        let _ = write!(s, "{x:02x}");
    }
    s
}

/// `ServerPacketType` names
pub fn name(kind: u8) -> String {
    let n = match kind {
        sp::PONG => "Pong",
        sp::RPC => "Rpc",
        sp::AUTH_RESPONSE => "AuthResponse",
        sp::PEER_SET_PROPERTY => "PeerSetProperty",
        sp::VALIDATE_ASSETS => "ValidateAssets",
        sp::STREAM_ASSET => "StreamAsset",
        sp::LOAD_LEVEL => "LoadLevel",
        sp::LEVEL_SET_PROPERTY => "LevelSetProperty",
        sp::LEVEL_RESET_PROPERTIES => "LevelResetProperties",
        sp::SHOW_IN_GAME_LOBBY => "ShowInGameLobby",
        sp::FADE_OUT => "FadeOut",
        sp::PLAY_SFX => "PlaySfx",
        sp::PLAY_COMMON_SFX => "PlayCommonSfx",
        sp::SHOW_ALERT => "ShowAlert",
        sp::CHAT_MESSAGE => "ChatMessage",
        sp::SYNC_TILE_MAP => "SyncTileMap",
        sp::SET_TRIGGER => "SetTrigger",
        sp::ADVANCE_TILE_ANIMATION => "AdvanceTileAnimation",
        sp::REVERT_TILE_ANIMATION => "RevertTileAnimation",
        sp::CREATE_DEBRIS => "CreateDebris",
        sp::STOP_SFX => "StopSfx",
        sp::CREATE_CONTROLLABLE_PLAYER => "CreateControllablePlayer",
        sp::CREATE_REMOTE_ACTOR => "CreateRemoteActor",
        sp::CREATE_MIRRORED_ACTOR => "CreateMirroredActor",
        sp::DESTROY_REMOTE_ACTOR => "DestroyRemoteActor",
        sp::UPDATE_ALL_ACTORS => "UpdateAllActors",
        sp::CHANGE_REMOTE_ACTOR_METADATA => "ChangeRemoteActorMetadata",
        sp::MARK_REMOTE_ACTOR_AS_PLAYER => "MarkRemoteActorAsPlayer",
        sp::UPDATE_POSITIONS_IN_ROUND => "UpdatePositionsInRound",
        sp::SYNC_RACE_CHECKPOINTS => "SyncRaceCheckpoints",
        sp::SYNC_TEAM_SCORES => "SyncTeamScores",
        sp::SYNC_SCOREBOARD => "SyncScoreboard",
        sp::SYNC_ROUND_RESULTS => "SyncRoundResults",
        sp::PLAYER_SET_PROPERTY => "PlayerSetProperty",
        sp::PLAYER_RESET_PROPERTIES => "PlayerResetProperties",
        sp::PLAYER_RESPAWN => "PlayerRespawn",
        sp::PLAYER_MOVE_INSTANTLY => "PlayerMoveInstantly",
        sp::PLAYER_ACK_WARPED => "PlayerAckWarped",
        sp::PLAYER_ACTIVATE_FORCE => "PlayerActivateForce",
        sp::PLAYER_EMIT_WEAPON_FLARE => "PlayerEmitWeaponFlare",
        sp::PLAYER_CHANGE_WEAPON => "PlayerChangeWeapon",
        sp::PLAYER_TAKE_DAMAGE => "PlayerTakeDamage",
        sp::PLAYER_PUSH => "PlayerPush",
        sp::PLAYER_ACTIVATE_SPRING => "PlayerActivateSpring",
        sp::PLAYER_WARP_IN => "PlayerWarpIn",
        _ => return format!("type{kind}"),
    };
    n.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peers_are_renumbered_and_times_dropped() {
        let mut n = Normaliser::default();
        let mut w = crate::codec::Writer::new();
        w.u8(1).var_u64(0x2aa1_ac0c_460).str_u8(b"Bob");
        assert_eq!(n.line(0, sp::PEER_SET_PROPERTY, &w.buf).unwrap(), "ch0 PeerSetProperty type=1 p1 03426f62");
        assert!(n.line(0, sp::PONG, &[]).is_none());
        let a = crate::game_server::ActorUpdates::new(123, 456, false).finish();
        let b = crate::game_server::ActorUpdates::new(999, 7, false).finish();
        assert_eq!(n.line(1, sp::UPDATE_ALL_ACTORS, &a), n.line(1, sp::UPDATE_ALL_ACTORS, &b));
    }
}
