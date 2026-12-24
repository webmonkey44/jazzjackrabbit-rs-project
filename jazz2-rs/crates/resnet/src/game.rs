//! The in-game packets of a Resurrection client (MpLevelHandler.cpp of the C++ tree): what the server tells a
//! player about the level, and what a player sends. Only the packets a client needs to take part in a game are
//! here (enough for the JJ2 bridge); every read is bounds-checked and caps its lengths.

use crate::codec::{Malformed, Reader, Writer, R};
use crate::packets::server as sp;

/// Positions on the wire are fixed point, 1/512 px
const FIXED: f32 = 512.0;

/// `PlayerAction` bits of PlayerKeyPress
pub mod keys {
    pub const LEFT: u64 = 1 << 0;
    pub const RIGHT: u64 = 1 << 1;
    pub const UP: u64 = 1 << 2;
    pub const DOWN: u64 = 1 << 3;
    pub const BUTTSTOMP: u64 = 1 << 4;
    pub const FIRE: u64 = 1 << 5;
    pub const JUMP: u64 = 1 << 6;
    pub const RUN: u64 = 1 << 7;
}

/// `RemotePlayerOnServer::PlayerFlags` of PlayerUpdate
pub mod player_flags {
    pub const FACING_LEFT: u32 = 0x10;
    pub const VISIBLE: u32 = 0x20;
}

/// `PeerPropertyType`
pub mod peer_property {
    pub const CONNECTED: u8 = 1;
    pub const DISCONNECTED: u8 = 2;
    pub const ROASTED: u8 = 3;
}

/// A light of a remote actor (only skipped over by the bridge)
const MAX_LIGHTS: usize = 16;
const MAX_METADATA: usize = 512;
const MAX_NAME: usize = 256;
const MAX_MESSAGE: usize = 4096;
/// More actors than any level has: a decompressed UpdateAllActors claiming more is malformed
const MAX_ACTORS: u32 = 16384;
/// Decompressed size cap of UpdateAllActors
const MAX_INFLATED: usize = 4 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct ActorUpdate {
    pub id: u32,
    pub flags: u8,
    /// px
    pub pos: Option<(f32, f32)>,
    /// `AnimState`
    pub anim: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerGame {
    /// The player this connection controls
    CreateControllablePlayer { index: u32, player_type: u8, health: i32, flags: u8, team: u8, x: i32, y: i32 },
    CreateRemoteActor { id: u32, flags: u8, x: i32, y: i32, state: u32, metadata: String, anim: u32 },
    DestroyRemoteActor { id: u32 },
    /// Another player's actor: its name (and fur, team when given)
    MarkRemoteActorAsPlayer { id: u32, flags: u8, name: String, fur: Option<u32>, team: Option<u8> },
    UpdateAllActors { now: u32, resync: bool, actors: Vec<ActorUpdate> },
    PlayerTakeDamage { index: u32, health: i32 },
    PlayerRespawn { index: u32, x: f32, y: f32 },
    PlayerMoveInstantly { index: u32, x: f32, y: f32 },
    Chat { index: u32, level: u8, text: String },
    Roasted { victim: String, attacker: String },
    PeerConnected { name: String, connected: bool },
    /// Any other packet (type, payload)
    Other(u8, Vec<u8>),
}

fn string(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Bit 15 of a remoted light's near radius: a ring light, its ring radius follows (3.9.0)
const RING_FLAG: u16 = 0x8000;

fn skip_lights(r: &mut Reader) -> R<()> {
    let n = r.u8()? as usize;
    if n > MAX_LIGHTS {
        return Err(Malformed);
    }
    for _ in 0..n {
        // EncodeRemotedLights: x, y i16, intensity, brightness u8, near, far radius u16 (10 bytes);
        // 3.9.0 adds a ring radius u16 when bit 15 of the near radius is set
        let fixed = r.bytes(10)?;
        let radius_near = u16::from_le_bytes([fixed[6], fixed[7]]);
        if radius_near & RING_FLAG != 0 {
            r.bytes(2)?;
        }
    }
    Ok(())
}

/// Raw deflate, capped at `MAX_INFLATED`
fn inflate(data: &[u8]) -> R<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_INFLATED).map_err(|_| Malformed)
}

/// Parses a server packet (`kind` is its first byte, `payload` the rest)
pub fn read_server(kind: u8, payload: &[u8]) -> R<ServerGame> {
    let mut r = Reader::new(payload);
    Ok(match kind {
        sp::CREATE_CONTROLLABLE_PLAYER => {
            let index = r.var_u32()?;
            let player_type = r.u8()?;
            let health = r.var_i32()?;
            let flags = r.u8()?;
            let team = r.u8()?;
            let x = r.var_i32()?;
            let y = r.var_i32()?;
            ServerGame::CreateControllablePlayer { index, player_type, health, flags, team, x, y }
        }
        sp::CREATE_REMOTE_ACTOR => {
            let id = r.var_u32()?;
            let flags = r.u8()?;
            let x = r.var_i32()?;
            let y = r.var_i32()?;
            let _z = r.var_i32()?;
            let state = r.var_u32()?;
            let metadata = string(r.str_var(MAX_METADATA)?);
            let anim = r.var_u32()?;
            ServerGame::CreateRemoteActor { id, flags, x, y, state, metadata, anim }
        }
        sp::DESTROY_REMOTE_ACTOR => ServerGame::DestroyRemoteActor { id: r.var_u32()? },
        sp::MARK_REMOTE_ACTOR_AS_PLAYER => {
            let id = r.var_u32()?;
            let flags = r.u8()?;
            let name = string(r.str_var(MAX_NAME)?);
            let fur = if flags & 0x02 != 0 { Some(r.u32()?) } else { None };
            let team = if flags & 0x04 != 0 { Some(r.u8()?) } else { None };
            ServerGame::MarkRemoteActorAsPlayer { id, flags, name, fur, team }
        }
        sp::UPDATE_ALL_ACTORS => {
            let raw = inflate(payload)?;
            let mut r = Reader::new(&raw);
            let now = r.var_u32()?;
            let _frames = r.var_u64()?;
            let count = r.var_u32()?;
            let (resync, count) = (count & 1 == 1, count >> 1);
            if count > MAX_ACTORS {
                return Err(Malformed);
            }
            let mut actors = Vec::with_capacity(count.min(1024) as usize);
            for _ in 0..count {
                let id = r.var_u32()?;
                let flags = r.u8()?;
                let pos = if flags & 0x01 != 0 { Some((r.i32()? as f32 / FIXED, r.i32()? as f32 / FIXED)) } else { None };
                let anim = if flags & 0x02 != 0 {
                    let a = r.var_u32()?;
                    r.bytes(7)?; // rotation, scale x, scale y, renderer
                    Some(a)
                } else {
                    None
                };
                if flags & 0x80 != 0 {
                    skip_lights(&mut r)?;
                }
                actors.push(ActorUpdate { id, flags, pos, anim });
            }
            ServerGame::UpdateAllActors { now, resync, actors }
        }
        sp::PLAYER_TAKE_DAMAGE => ServerGame::PlayerTakeDamage { index: r.var_u32()?, health: r.var_i32()? },
        sp::PLAYER_RESPAWN | sp::PLAYER_MOVE_INSTANTLY => {
            let index = r.var_u32()?;
            let x = r.i32()? as f32 / FIXED;
            let y = r.i32()? as f32 / FIXED;
            if kind == sp::PLAYER_RESPAWN {
                ServerGame::PlayerRespawn { index, x, y }
            } else {
                ServerGame::PlayerMoveInstantly { index, x, y }
            }
        }
        sp::CHAT_MESSAGE => {
            let index = r.var_u32()?;
            let level = r.u8()?;
            let text = string(r.str_var(MAX_MESSAGE)?);
            ServerGame::Chat { index, level, text }
        }
        sp::PEER_SET_PROPERTY => {
            let ty = r.u8()?;
            let _peer = r.var_u64()?;
            match ty {
                peer_property::CONNECTED | peer_property::DISCONNECTED => {
                    ServerGame::PeerConnected { name: string(r.str_u8()?), connected: ty == peer_property::CONNECTED }
                }
                peer_property::ROASTED => {
                    let victim = string(r.str_u8()?);
                    let _attacker_peer = r.var_u64()?;
                    let attacker = string(r.str_u8()?);
                    ServerGame::Roasted { victim, attacker }
                }
                _ => ServerGame::Other(kind, payload.to_vec()),
            }
        }
        _ => ServerGame::Other(kind, payload.to_vec()),
    })
}

/// The client's packets (type byte first, ready for `Client::send`)
pub mod write {
    use super::*;
    use crate::packets::client as cp;

    /// LevelReady: flags 0x02 = ledge climbing enabled
    pub fn level_ready(flags: u8) -> Vec<u8> {
        vec![cp::LEVEL_READY, flags]
    }
    /// PlayerReady: `PlayerType` (1 Jazz, 2 Spaz, 3 Lori) and the preferred team
    pub fn player_ready(player_type: u8, team: u8) -> Vec<u8> {
        vec![cp::PLAYER_READY, player_type, team]
    }
    pub fn player_update(index: u32, now_ms: u64, pos: (f32, f32), speed: (f32, f32), flags: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(cp::PLAYER_UPDATE).var_u32(index).var_u64(now_ms);
        w.i32((pos.0 * FIXED) as i32).i32((pos.1 * FIXED) as i32);
        w.u16(((speed.0 * FIXED) as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16);
        w.u16(((speed.1 * FIXED) as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16);
        w.var_u32(flags);
        w.buf
    }
    pub fn key_press(index: u32, keys: u64) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(cp::PLAYER_KEY_PRESS).var_u32(index).var_u64(keys);
        w.buf
    }
    /// `WeaponType` (0 Blaster .. 8 Electro)
    pub fn change_weapon(index: u32, weapon: u8) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(cp::PLAYER_CHANGE_WEAPON_REQUEST).var_u32(index).u8(weapon);
        w.buf
    }
    /// PlayerAckWarped: the player is where the server's warp or respawn put it (`seq` as PlayerUpdate's time)
    pub fn ack_warped(index: u32, seq: u64, pos: (f32, f32), speed: (f32, f32)) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(cp::PLAYER_ACK_WARPED).var_u32(index).var_u64(seq);
        w.i32((pos.0 * FIXED) as i32).i32((pos.1 * FIXED) as i32);
        w.u16(((speed.0 * FIXED) as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16);
        w.u16(((speed.1 * FIXED) as i32).clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16);
        w.buf
    }
    /// ChatMessage: the sender's player index, a reserved byte, the text. The server drops a message whose
    /// index is not the sender's player, so it can only be sent once the player exists.
    pub fn chat(index: u32, text: &str) -> Vec<u8> {
        let mut w = Writer::new();
        let t = text.as_bytes();
        w.u8(cp::CHAT_MESSAGE).var_u32(index).u8(0).str_var(&t[..t.len().min(super::MAX_MESSAGE)]);
        w.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controllable_player_and_mark() {
        let mut w = Writer::new();
        w.var_u32(3).u8(1).var_i32(5).u8(1).u8(0).var_i32(1000).var_i32(-20).u8(0);
        assert_eq!(
            read_server(sp::CREATE_CONTROLLABLE_PLAYER, &w.buf).unwrap(),
            ServerGame::CreateControllablePlayer { index: 3, player_type: 1, health: 5, flags: 1, team: 0, x: 1000, y: -20 }
        );
        let mut w = Writer::new();
        w.var_u32(7).u8(0x06).str_var(b"Jazzy").u32(0x11223344).u8(1);
        assert_eq!(
            read_server(sp::MARK_REMOTE_ACTOR_AS_PLAYER, &w.buf).unwrap(),
            ServerGame::MarkRemoteActorAsPlayer { id: 7, flags: 6, name: "Jazzy".into(), fur: Some(0x11223344), team: Some(1) }
        );
    }

    #[test]
    fn update_all_actors_deflated() {
        let mut w = Writer::new();
        w.var_u32(42).var_u64(1000).var_u32(2 << 1);
        w.var_u32(7).u8(0x03).i32(100 * 512).i32(200 * 512).var_u32(5).bytes(&[0; 7]);
        w.var_u32(9).u8(0x80).u8(1).bytes(&[0; 10]);
        let raw = w.buf;
        let packed = miniz_oxide::deflate::compress_to_vec(&raw, 6);
        let ServerGame::UpdateAllActors { now, resync, actors } = read_server(sp::UPDATE_ALL_ACTORS, &packed).unwrap() else { panic!() };
        assert_eq!((now, resync), (42, false));
        assert_eq!(actors[0], ActorUpdate { id: 7, flags: 3, pos: Some((100.0, 200.0)), anim: Some(5) });
        assert_eq!(actors[1], ActorUpdate { id: 9, flags: 0x80, pos: None, anim: None });
    }

    #[test]
    fn roasted() {
        let mut w = Writer::new();
        w.u8(peer_property::ROASTED).var_u64(1).str_u8(b"Victim").var_u64(2).str_u8(b"Hunter");
        assert_eq!(read_server(sp::PEER_SET_PROPERTY, &w.buf).unwrap(), ServerGame::Roasted { victim: "Victim".into(), attacker: "Hunter".into() });
    }

    #[test]
    fn hostile_input_is_malformed_not_a_panic() {
        // a deflate bomb claiming a huge actor count, truncated packets, random bytes
        let mut w = Writer::new();
        w.var_u32(1).var_u64(0).var_u32(u32::MAX);
        let packed = miniz_oxide::deflate::compress_to_vec(&w.buf, 6);
        assert!(read_server(sp::UPDATE_ALL_ACTORS, &packed).is_err());
        let zeros = miniz_oxide::deflate::compress_to_vec(&vec![0u8; 64 << 20], 9);
        assert!(read_server(sp::UPDATE_ALL_ACTORS, &zeros).is_err());
        let mut seed = 0x1234_5678u32;
        for kind in [110u8, 111, 113, 114, 116, 132, 133, 138, 88, 71] {
            for len in 0..64 {
                let data: Vec<u8> = (0..len)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        seed as u8
                    })
                    .collect();
                let _ = read_server(kind, &data);
            }
        }
    }

    #[test]
    fn client_packets() {
        let p = write::player_update(3, 1000, (100.0, 50.5), (1.0, -2.0), player_flags::VISIBLE);
        let mut r = Reader::new(&p[1..]);
        assert_eq!(p[0], crate::packets::client::PLAYER_UPDATE);
        assert_eq!((r.var_u32().unwrap(), r.var_u64().unwrap(), r.i32().unwrap(), r.i32().unwrap()), (3, 1000, 51200, 25856));
        assert_eq!(write::key_press(3, keys::FIRE), vec![32, 3, 32]);
    }

    #[test]
    fn ring_lights_are_skipped() {
        // Two lights, the first a 3.9.0 ring light (near radius 0x8000 | 40, then a ring radius), then a marker
        let mut b = vec![2u8];
        b.extend_from_slice(&[1, 0, 2, 0, 255, 128]);
        b.extend_from_slice(&(0x8000u16 | 40).to_le_bytes());
        b.extend_from_slice(&80u16.to_le_bytes());
        b.extend_from_slice(&60u16.to_le_bytes());
        b.extend_from_slice(&[3, 0, 4, 0, 255, 128, 10, 0, 20, 0]);
        b.push(0xAB);
        let mut r = Reader::new(&b);
        skip_lights(&mut r).unwrap();
        assert_eq!(r.u8().unwrap(), 0xAB);
        // Truncated ring radius
        assert!(skip_lights(&mut Reader::new(&b[..17])).is_err());
    }
}
