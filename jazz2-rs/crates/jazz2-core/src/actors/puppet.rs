//! Extended: `RemotePlayer`, another player in an online game on the original JJ2 protocol (jj2net). It has no
//! physics, collisions or input of its own: the network sets where it is and which JJ2 animation and frame it
//! shows, and it only draws that. Spawned only in online games, so single-player (and lockstep) never see it.

use super::{anim, on_activated, player::player_type as pt, state, ActivationDetails, Actor, ActorBase};
use crate::event_type::EventType;
use crate::level::{ActorId, Level};

pub struct RemotePlayer {
    pub base: ActorBase,
    /// The player number on the server (0..31)
    pub net_player: u8,
    pub name: String,
    /// `PlayerType` (Jazz, Spaz, Lori)
    pub player_type: u8,
    /// Where the network last put it; the shown position moves an eighth of the way there each tick, as JJ2 does
    target: (f32, f32),
    shown: Option<(u8, u8, u8)>,
}

/// The JJ2 animation set of a character (the sets in `rabbit_anims`)
pub fn jj2_set(player_type: u8) -> u8 {
    match player_type {
        pt::SPAZ => 89,
        pt::LORI => 61,
        pt::FROG => 47,
        _ => 55,
    }
}

impl RemotePlayer {
    pub fn create(level: &mut Level, player_type: u8, net_player: u8, name: &str, pos: (f32, f32)) -> ActorId {
        let mut p = RemotePlayer { base: ActorBase::default(), net_player, name: name.to_string(), player_type, target: pos, shown: None };
        let mut params = [0u8; 16];
        params[0] = player_type;
        let details = ActivationDetails { pos: (pos.0 as i32, pos.1 as i32, 0), state: 0, ty: EventType::EMPTY, params };
        on_activated(&mut p, level, &details);
        level.add_actor(Box::new(p))
    }

    /// The state from the network: position in pixels, facing, and the JJ2 animation (offset into the
    /// character's set) and frame. An animation the converted set doesn't have keeps the one shown.
    pub fn apply(&mut self, level: &mut Level, x: f32, y: f32, facing_right: bool, anim: u8, frame: u8) {
        self.target = (x, y);
        self.base.set(state::IS_FACING_LEFT, !facing_right);
        let set = jj2_set(self.player_type);
        if self.shown == Some((set, anim, frame)) {
            return;
        }
        let Some(m) = self.base.metadata.clone() else { return };
        let Some(i) = m.animations.iter().position(|a| a.jj2 == Some((set, anim)) && a.base.is_some()) else { return };
        if self.base.current_animation != Some(i) {
            self.base.current_transition = None;
            self.base.current_animation = Some(i);
            anim::refresh_animation(self, level, false);
        }
        // show exactly the frame the other game shows
        let a = &m.animations[i];
        let r = &mut self.base.renderer;
        r.loop_mode = anim::LoopMode::FixedSingle;
        r.first_frame = a.frame_offset + (frame as i32).rem_euclid(a.frame_count.max(1));
        r.frame_count = 1;
        r.anim_time = 0.0;
        r.update_visible_frames();
        self.shown = Some((set, anim, frame));
    }
}

impl Actor for RemotePlayer {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let a = &mut self.base;
        a.set(state::PRESERVE_ON_ROLLBACK, true);
        a.set(
            state::CAN_BE_FROZEN
                | state::COLLIDE_WITH_TILESET
                | state::COLLIDE_WITH_OTHER_ACTORS
                | state::COLLIDE_WITH_SOLID_OBJECTS
                | state::APPLY_GRAVITATION,
            false,
        );
        a.metadata = level.request_metadata(match details.params[0] {
            pt::SPAZ => "Interactive/PlayerSpaz",
            pt::LORI => "Interactive/PlayerLori",
            pt::FROG => "Interactive/PlayerFrog",
            _ => "Interactive/PlayerJazz",
        });
        // idle until the first state arrives
        let set = jj2_set(details.params[0]);
        if let Some(i) = a.metadata.as_ref().and_then(|m| m.animations.iter().position(|x| x.jj2 == Some((set, 61)) && x.base.is_some())) {
            a.current_animation = Some(i);
            anim::refresh_animation(self, level, false);
        }
        true
    }

    fn on_update(&mut self, _level: &mut Level, time_mult: f32) {
        let p = &mut self.base.pos;
        let k = (time_mult / 8.0).min(1.0);
        p.x += (self.target.0 - p.x) * k;
        p.y += (self.target.1 - p.y) * k;
    }

    fn on_tile_deactivated(&mut self, _level: &mut Level) -> bool {
        false
    }
}
