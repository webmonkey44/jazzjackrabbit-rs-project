//! The server half of the in-game packets (MpLevelHandler.cpp): what a Resurrection server sends about the
//! level and its actors, and the client packets it reads. The byte layout follows the C++ writers exactly
//! (InitializeCreateRemoteActorPacket, the UpdateAllActors loop, the player spawn); `game` has the client half.
//! Every client read is bounds-checked and caps its lengths: client packets come from strangers.

use crate::codec::{Malformed, Reader, Writer, R};
use crate::packets::client as cp;

/// Positions on the wire are fixed point, 1/512 px
const FIXED: f32 = 512.0;
/// `MaxRemotedLights`
pub const MAX_LIGHTS: usize = 16;
const MAX_MESSAGE: usize = 4096;

/// `Half::PackHalf` (float_to_half_fast3): the scale on the wire is a half float, rounded as the C++ rounds it
pub fn pack_half(value: f32) -> u16 {
    const FLOAT_INFINITY: u32 = 255 << 23;
    const HALF_INFINITY: u32 = 31 << 23;
    const MAGIC: u32 = 15 << 23;
    const ROUND_MASK: u32 = !0xfff;
    let mut u = value.to_bits();
    let sign = u & 0x8000_0000;
    u ^= sign;
    let mut h: u16 = if u >= FLOAT_INFINITY {
        if u > FLOAT_INFINITY { 0x7e00 } else { 0x7c00 }
    } else {
        u &= ROUND_MASK;
        u = (f32::from_bits(u) * f32::from_bits(MAGIC)).to_bits();
        u = u.wrapping_sub(ROUND_MASK);
        if u > HALF_INFINITY {
            u = HALF_INFINITY;
        }
        (u >> 13) as u16
    };
    h |= (sign >> 16) as u16;
    h
}

/// Rotation on the wire: [0, 2 pi) mapped to u16, as the C++ (`rotation * UINT16_MAX / fRadAngle360`)
pub fn pack_rotation(radians: f32) -> u16 {
    const TAU: f32 = std::f32::consts::TAU;
    let r = if radians < 0.0 { radians + TAU } else { radians };
    (r * u16::MAX as f32 / TAU) as u16
}

/// A light an actor emits, as `LightEmitter`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoteLight {
    pub x: f32,
    pub y: f32,
    pub intensity: f32,
    pub brightness: f32,
    pub radius_near: f32,
    pub radius_far: f32,
}

/// `EncodeRemotedLights`: count, then up to 16 lights picked evenly across the list, relative to `origin`
pub fn encode_lights(origin: (f32, f32), lights: &[RemoteLight]) -> Vec<u8> {
    let total = lights.len();
    let count = total.min(MAX_LIGHTS);
    let mut w = Writer::new();
    w.u8(count as u8);
    for i in 0..count {
        let l = &lights[i * total / count];
        w.u16((l.x - origin.0).clamp(-32768.0, 32767.0) as i16 as u16);
        w.u16((l.y - origin.1).clamp(-32768.0, 32767.0) as i16 as u16);
        w.u8((l.intensity.clamp(0.0, 1.0) * 255.0) as u8);
        w.u8((l.brightness.clamp(0.0, 1.0) * 255.0) as u8);
        w.u16(l.radius_near.clamp(0.0, 32767.0) as u16);
        w.u16(l.radius_far.clamp(0.0, 65535.0) as u16);
    }
    w.buf
}

/// What clients see of an actor: everything CreateRemoteActor and UpdateAllActors carry
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActorView {
    pub pos: (f32, f32),
    /// `_renderer.layer()`
    pub layer: i32,
    /// `ActorState` (Illuminated already cleared when the actor does not remote it)
    pub state: u32,
    /// Metadata path with forward slashes
    pub metadata: String,
    /// `AnimState` of the current transition, else of the current animation
    pub anim: u32,
    pub rotation: f32,
    pub scale: (f32, f32),
    /// `ActorRendererType`
    pub renderer: u8,
    /// `blendingPreset()`
    pub blend: u8,
    pub draw: bool,
    pub paused: bool,
    pub flip_x: bool,
    pub flip_y: bool,
    pub lights: Vec<RemoteLight>,
}

impl ActorView {
    /// Flags 0x04 draw, 0x08 paused, 0x10 flipped X, 0x20 flipped Y
    fn render_flags(&self) -> u8 {
        (self.draw as u8) << 2 | (self.paused as u8) << 3 | (self.flip_x as u8) << 4 | (self.flip_y as u8) << 5
    }
}

/// Server packets: payloads without the type byte, for `Server::send(peer, channel, TYPE, payload, ..)`
pub mod write {
    use super::*;

    /// CreateControllablePlayer. `flags`: 0x01 controllable, 0x02 controllable externally, 0x10 skip the
    /// fade-in. No carried-over progression (the trailing flag is 0).
    pub fn create_controllable_player(index: u32, player_type: u8, health: i32, flags: u8, team: u8, x: i32, y: i32) -> Vec<u8> {
        let mut w = Writer::new();
        w.var_u32(index).u8(player_type).var_i32(health).u8(flags).u8(team).var_i32(x).var_i32(y).u8(0);
        w.buf
    }

    /// CreateRemoteActor (InitializeCreateRemoteActorPacket)
    pub fn create_remote_actor(id: u32, a: &ActorView) -> Vec<u8> {
        let mut w = Writer::new();
        w.var_u32(id).u8(a.render_flags());
        w.var_i32(a.pos.0 as i32).var_i32(a.pos.1 as i32).var_i32(a.layer);
        w.var_u32(a.state).str_var(a.metadata.as_bytes()).var_u32(a.anim);
        w.u16(pack_rotation(a.rotation)).u16(pack_half(a.scale.0)).u16(pack_half(a.scale.1));
        w.u8(a.renderer).u8(a.blend);
        w.bytes(&encode_lights(a.pos, &a.lights));
        w.buf
    }

    pub fn destroy_remote_actor(id: u32) -> Vec<u8> {
        let mut w = Writer::new();
        w.var_u32(id);
        w.buf
    }

    /// MarkRemoteActorAsPlayer, with fur color and team (flags 0x02 | 0x04, as the server sends it)
    pub fn mark_remote_actor_as_player(id: u32, name: &str, fur: u32, team: u8) -> Vec<u8> {
        let mut w = Writer::new();
        w.var_u32(id).u8(0x02 | 0x04).str_var(name.as_bytes()).u32(fur).u8(team);
        w.buf
    }

    /// ChatMessage to clients: the sender's player index (0 for the server), `MessageLevel`, the text
    pub fn chat(index: u32, level: u8, text: &str) -> Vec<u8> {
        let t = text.as_bytes();
        let mut w = Writer::new();
        w.var_u32(index).u8(level).str_var(&t[..t.len().min(MAX_MESSAGE)]);
        w.buf
    }
}

/// What the server last sent of an actor: UpdateAllActors only repeats what changed
#[derive(Clone, Debug, Default)]
pub struct SentState {
    pos: (i32, i32),
    anim: u32,
    rotation: u16,
    scale: (u16, u16),
    renderer: u8,
    lights: Vec<u8>,
    sent: bool,
}

/// One UpdateAllActors packet being put together
pub struct ActorUpdates {
    w: Writer,
    count: u32,
    header: (u32, u64, bool),
}

impl ActorUpdates {
    /// `now`: the server's update counter; `frames`: the level's elapsed frames; `resync`: everything is sent
    pub fn new(now: u32, frames: u64, resync: bool) -> ActorUpdates {
        ActorUpdates { w: Writer::new(), count: 0, header: (now, frames, resync) }
    }

    /// A player: position and animation always, 0x40 when it was just warped. `Outline` (local-only, 4) goes
    /// out as `Default` (0), as the C++ does.
    pub fn player(&mut self, index: u32, a: &ActorView, just_warped: bool, last_lights: &mut Vec<u8>) {
        let lights = encode_lights(a.pos, &a.lights);
        let lights_changed = self.header.2 || lights != *last_lights;
        let flags = 0x03 | a.render_flags() | (just_warped as u8) << 6 | (lights_changed as u8) << 7;
        let renderer = if a.renderer == 4 { 0 } else { a.renderer };
        self.w.var_u32(index).u8(flags);
        self.w.i32((a.pos.0 * FIXED) as i32).i32((a.pos.1 * FIXED) as i32);
        self.w.var_u32(a.anim).u16(pack_rotation(a.rotation)).u16(pack_half(a.scale.0)).u16(pack_half(a.scale.1)).u8(renderer);
        if lights_changed {
            self.w.bytes(&lights);
            *last_lights = lights;
        }
        self.count += 1;
    }

    /// Any other remoted actor: only what changed since `last` (all of it on a resync). A mirrored actor is
    /// recreated on the client from its real class and makes its own lights, so they are not sent.
    pub fn actor(&mut self, id: u32, a: &ActorView, mirrored: bool, last: &mut SentState) {
        let resync = self.header.2 || !last.sent;
        let pos = ((a.pos.0 * FIXED) as i32, (a.pos.1 * FIXED) as i32);
        let pos_changed = resync || pos != last.pos;
        let (rotation, scale) = (pack_rotation(a.rotation), (pack_half(a.scale.0), pack_half(a.scale.1)));
        let anim_changed = resync || a.anim != last.anim || rotation != last.rotation || scale != last.scale || a.renderer != last.renderer;
        let lights = if mirrored { None } else { Some(encode_lights(a.pos, &a.lights)) };
        let lights_changed = lights.as_ref().map_or(false, |l| resync || *l != last.lights);
        let flags = pos_changed as u8 | (anim_changed as u8) << 1 | a.render_flags() | (lights_changed as u8) << 7;
        self.w.var_u32(id).u8(flags);
        if pos_changed {
            self.w.i32(pos.0).i32(pos.1);
            last.pos = pos;
        }
        if anim_changed {
            self.w.var_u32(a.anim).u16(rotation).u16(scale.0).u16(scale.1).u8(a.renderer);
            (last.anim, last.rotation, last.scale, last.renderer) = (a.anim, rotation, scale, a.renderer);
        }
        if lights_changed {
            let l = lights.unwrap_or_default();
            self.w.bytes(&l);
            last.lights = l;
        }
        last.sent = true;
        self.count += 1;
    }

    /// The packet payload: raw deflate of the header and the actors
    pub fn finish(self) -> Vec<u8> {
        let (now, frames, resync) = self.header;
        let mut h = Writer::new();
        h.var_u32(now).var_u64(frames).var_u32(self.count << 1 | resync as u32);
        h.bytes(&self.w.buf);
        miniz_oxide::deflate::compress_to_vec(&h.buf, 6)
    }
}

/// A client packet, parsed
#[derive(Clone, Debug, PartialEq)]
pub enum ClientGame {
    Ping,
    /// flags 0x02: ledge climbing enabled
    LevelReady { flags: u8 },
    Chat { index: u32, text: String },
    ForceResyncActors,
    PlayerReady { player_type: u8, team: u8 },
    PlayerUpdate { index: u32, now: u64, pos: (f32, f32), speed: (f32, f32), flags: u32 },
    KeyPress { index: u32, keys: u64 },
    ChangeWeapon { index: u32, weapon: u8 },
    Spectate { index: u32, enable: bool },
    AckWarped { index: u32, seq: u64, pos: (f32, f32), speed: (f32, f32) },
    ChangeCharacter { index: u32, player_type: u8 },
    ChangeTeam { team: u8 },
    /// Anything else (type, payload): handshake packets, RPC
    Other(u8, Vec<u8>),
}

fn speed(r: &mut Reader) -> R<f32> {
    Ok(r.u16()? as i16 as f32 / FIXED)
}

/// Parses a client packet (`kind` is its first byte, `payload` the rest)
pub fn read_client(kind: u8, payload: &[u8]) -> R<ClientGame> {
    let mut r = Reader::new(payload);
    Ok(match kind {
        cp::PING => ClientGame::Ping,
        cp::LEVEL_READY => ClientGame::LevelReady { flags: r.u8()? },
        cp::CHAT_MESSAGE => {
            let index = r.var_u32()?;
            let _reserved = r.u8()?;
            let text = String::from_utf8_lossy(r.str_var(MAX_MESSAGE)?).into_owned();
            ClientGame::Chat { index, text }
        }
        cp::FORCE_RESYNC_ACTORS => ClientGame::ForceResyncActors,
        cp::PLAYER_READY => ClientGame::PlayerReady { player_type: r.u8()?, team: r.u8()? },
        cp::PLAYER_UPDATE => {
            let index = r.var_u32()?;
            let now = r.var_u64()?;
            let pos = (r.i32()? as f32 / FIXED, r.i32()? as f32 / FIXED);
            let speed = (speed(&mut r)?, speed(&mut r)?);
            let flags = r.var_u32()?;
            ClientGame::PlayerUpdate { index, now, pos, speed, flags }
        }
        cp::PLAYER_KEY_PRESS => ClientGame::KeyPress { index: r.var_u32()?, keys: r.var_u64()? },
        cp::PLAYER_CHANGE_WEAPON_REQUEST => ClientGame::ChangeWeapon { index: r.var_u32()?, weapon: r.u8()? },
        cp::PLAYER_SPECTATE_REQUEST => ClientGame::Spectate { index: r.var_u32()?, enable: r.u8()? != 0 },
        cp::PLAYER_ACK_WARPED => {
            let index = r.var_u32()?;
            let seq = r.var_u64()?;
            let pos = (r.i32()? as f32 / FIXED, r.i32()? as f32 / FIXED);
            let speed = (speed(&mut r)?, speed(&mut r)?);
            ClientGame::AckWarped { index, seq, pos, speed }
        }
        cp::PLAYER_CHANGE_CHARACTER => ClientGame::ChangeCharacter { index: r.var_u32()?, player_type: r.u8()? },
        cp::PLAYER_CHANGE_TEAM_REQUEST => ClientGame::ChangeTeam { team: r.u8()? },
        _ => ClientGame::Other(kind, payload.to_vec()),
    })
    .and_then(|g| match g {
        // a position that is not a number would poison the simulation
        ClientGame::PlayerUpdate { pos, speed, .. } | ClientGame::AckWarped { pos, speed, .. }
            if !(pos.0.is_finite() && pos.1.is_finite() && speed.0.is_finite() && speed.1.is_finite()) =>
        {
            Err(Malformed)
        }
        g => Ok(g),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{self, read_server, ServerGame};
    use crate::packets::server as sp;

    #[test]
    fn half_matches_the_cpp() {
        // values from Half::PackHalf (x86 build)
        assert_eq!(pack_half(1.0), 0x3c00);
        assert_eq!(pack_half(-1.0), 0xbc00);
        assert_eq!(pack_half(0.5), 0x3800);
        assert_eq!(pack_half(0.0), 0);
        assert_eq!(pack_half(65504.0), 0x7bff);
        assert_eq!(pack_half(1e9), 0x7c00);
        assert_eq!(pack_half(f32::NAN), 0x7e00);
        assert_eq!(pack_half(1.0009766), 0x3c01);
        assert_eq!(pack_rotation(0.0), 0);
        assert_eq!(pack_rotation(-std::f32::consts::PI), pack_rotation(std::f32::consts::PI));
    }

    fn view() -> ActorView {
        ActorView {
            pos: (100.5, 200.25),
            layer: 500,
            state: 0x20,
            metadata: "Enemy/Turtle".into(),
            anim: 7,
            scale: (1.0, 1.0),
            draw: true,
            flip_x: true,
            lights: vec![RemoteLight { x: 110.0, y: 190.0, intensity: 1.0, brightness: 0.5, radius_near: 10.0, radius_far: 40.0 }],
            ..Default::default()
        }
    }

    #[test]
    fn server_packets_read_back() {
        let p = write::create_controllable_player(3, 1, 5, 0x11, 0, 1000, -20);
        assert_eq!(
            read_server(sp::CREATE_CONTROLLABLE_PLAYER, &p).unwrap(),
            ServerGame::CreateControllablePlayer { index: 3, player_type: 1, health: 5, flags: 0x11, team: 0, x: 1000, y: -20 }
        );
        let p = write::create_remote_actor(9, &view());
        assert_eq!(
            read_server(sp::CREATE_REMOTE_ACTOR, &p).unwrap(),
            ServerGame::CreateRemoteActor { id: 9, flags: 0x14, x: 100, y: 200, state: 0x20, metadata: "Enemy/Turtle".into(), anim: 7 }
        );
        let p = write::mark_remote_actor_as_player(4, "Jazzy", 0x11223344, 1);
        assert_eq!(
            read_server(sp::MARK_REMOTE_ACTOR_AS_PLAYER, &p).unwrap(),
            ServerGame::MarkRemoteActorAsPlayer { id: 4, flags: 6, name: "Jazzy".into(), fur: Some(0x11223344), team: Some(1) }
        );
        assert_eq!(read_server(sp::CHAT_MESSAGE, &write::chat(0, 1, "hi")).unwrap(), ServerGame::Chat { index: 0, level: 1, text: "hi".into() });
    }

    #[test]
    fn updates_send_only_changes() {
        let mut last = SentState::default();
        let mut pl = Vec::new();
        let mut u = ActorUpdates::new(1, 60, false);
        u.player(2, &view(), true, &mut pl);
        u.actor(9, &view(), false, &mut last);
        let ServerGame::UpdateAllActors { now, resync, actors } = read_server(sp::UPDATE_ALL_ACTORS, &u.finish()).unwrap() else { panic!() };
        assert_eq!((now, resync, actors.len()), (1, false, 2));
        assert_eq!(actors[0].flags, 0x03 | 0x04 | 0x10 | 0x40 | 0x80);
        assert_eq!(actors[0].pos, Some((100.5, 200.25)));
        assert_eq!(actors[1].flags, 0x03 | 0x04 | 0x10 | 0x80);
        // nothing changed: the actor goes out with its render flags only
        let mut u = ActorUpdates::new(2, 61, false);
        u.actor(9, &view(), false, &mut last);
        let ServerGame::UpdateAllActors { actors, .. } = read_server(sp::UPDATE_ALL_ACTORS, &u.finish()).unwrap() else { panic!() };
        assert_eq!(actors[0], game::ActorUpdate { id: 9, flags: 0x14, pos: None, anim: None });
        // moved
        // moved, its light with it (lights are relative to the actor, so they did not change)
        let mut v = view();
        v.pos.0 += 1.0;
        v.lights[0].x += 1.0;
        let mut u = ActorUpdates::new(3, 62, false);
        u.actor(9, &v, false, &mut last);
        let ServerGame::UpdateAllActors { actors, .. } = read_server(sp::UPDATE_ALL_ACTORS, &u.finish()).unwrap() else { panic!() };
        assert_eq!((actors[0].flags & 0x83, actors[0].pos), (0x01, Some((101.5, 200.25))));
    }

    #[test]
    fn client_packets_read_back() {
        let p = game::write::player_update(3, 1000, (100.0, 50.5), (1.0, -2.0), game::player_flags::VISIBLE);
        assert_eq!(
            read_client(p[0], &p[1..]).unwrap(),
            ClientGame::PlayerUpdate { index: 3, now: 1000, pos: (100.0, 50.5), speed: (1.0, -2.0), flags: game::player_flags::VISIBLE }
        );
        let p = game::write::chat(3, "hello");
        assert_eq!(read_client(p[0], &p[1..]).unwrap(), ClientGame::Chat { index: 3, text: "hello".into() });
        let p = game::write::ack_warped(3, 7, (1.0, 2.0), (0.0, 0.0));
        assert_eq!(read_client(p[0], &p[1..]).unwrap(), ClientGame::AckWarped { index: 3, seq: 7, pos: (1.0, 2.0), speed: (0.0, 0.0) });
        let p = game::write::player_ready(2, 1);
        assert_eq!(read_client(p[0], &p[1..]).unwrap(), ClientGame::PlayerReady { player_type: 2, team: 1 });
    }

    #[test]
    fn hostile_client_input_is_malformed_not_a_panic() {
        let mut seed = 0x9e37_79b9u32;
        for kind in 0..=40u8 {
            for len in 0..48 {
                let data: Vec<u8> = (0..len)
                    .map(|_| {
                        seed ^= seed << 13;
                        seed ^= seed >> 17;
                        seed ^= seed << 5;
                        seed as u8
                    })
                    .collect();
                let _ = read_client(kind, &data);
            }
        }
        let mut w = Writer::new();
        w.var_u32(1).var_u64(1).i32(0).i32(0).u16(0).u16(0).var_u32(0);
        assert!(read_client(cp::PLAYER_UPDATE, &w.buf).is_ok());
        let mut w = Writer::new();
        w.var_u32(1).var_u32(u32::MAX).u8(0);
        assert!(read_client(cp::CHAT_MESSAGE, &w.buf).is_err());
    }
}
