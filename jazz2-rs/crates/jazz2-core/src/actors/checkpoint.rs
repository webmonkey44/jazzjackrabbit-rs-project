//! `Environment::Checkpoint`: a post that the player activates by touching it; the level remembers the frame and
//! every player the position. The rollback copies (`EventMap`/`TileMap::CreateCheckpointForRollback()`, the
//! inventory) only matter when a player dies, which is not ported yet.

use super::movement::{self, MoveType};
use super::player::Player;
use super::{anim, state, ActivationDetails, Actor, ActorBase, DynActor, Vec2};
use crate::event_type::EventType;
use crate::level::Level;
use crate::tiles::TileCollisionParams;

/// `AnimState::TransitionActivate`
const TRANSITION_ACTIVATE: i32 = 0x4F00_0000;

pub struct Checkpoint {
    pub base: ActorBase,
    pub theme: u8,
    pub activated: bool,
}

impl Checkpoint {
    pub fn new() -> Self {
        Checkpoint { base: ActorBase::default(), theme: 0, activated: false }
    }

    fn move_down(&mut self, level: &mut Level, dy: f32) -> bool {
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, Vec2::new(0.0, dy), MoveType::Relative, &mut params)
    }
}

impl Default for Checkpoint {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Checkpoint {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.layer = self.base.renderer.layer.wrapping_sub(40);
        self.base.set(state::CAN_BE_FROZEN, false);
        self.theme = details.params[0];
        self.activated = details.params[1] != 0;
        self.base.metadata = level.request_metadata(if self.theme == 1 { "Object/CheckpointXmas" } else { "Object/Checkpoint" });
        anim::set_animation(self, level, self.activated as i32, false);
        if self.base.has(state::APPLY_GRAVITATION) {
            self.on_update_hitbox();
            // instant gravitation: up to 10 steps of 4 px, then 1 px steps with what is left of the 10
            // (`while (i-- > 0 && MoveInstantly(...))`, the counter shared by both loops)
            let mut i = 10;
            loop {
                let more = i > 0;
                i -= 1;
                if !more || !self.move_down(level, 4.0) {
                    break;
                }
            }
            loop {
                let more = i > 0;
                i -= 1;
                if !more || !self.move_down(level, 1.0) {
                    break;
                }
            }
        }
        true
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(20, 20);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if self.activated {
            return true;
        }
        if other.as_any().is::<Player>() {
            self.activated = true;
            anim::set_animation(self, level, 1, false);
            anim::set_transition(self, level, TRANSITION_ACTIVATE, false, None);
            level.play_sfx(&self.base, "TransitionActivate", 1.0, 1.0);
            // the event in the map becomes an activated checkpoint
            let mut params = [0u8; 16];
            params[0] = self.theme;
            params[1] = 1;
            let (x, y) = self.base.origin_tile;
            level.events.store_tile_event(x, y, EventType::CHECKPOINT, 0, Some(&params));
            // LevelHandler::SetCheckpoint(player, pos): every player (the one touching it is `other`, out of its slot)
            level.checkpoint_frames = level.elapsed_frames;
            let pos = self.base.pos;
            // the light is the activating player's
            let light = match other.as_any().downcast_mut::<Player>() {
                Some(p) => p.current_ambient_light,
                None => level.default_ambient_light,
            };
            if let Some(p) = other.as_any().downcast_mut::<Player>() {
                p.set_checkpoint(pos, light);
            }
            for id in level.players.clone() {
                if let Some(p) = level.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                    p.set_checkpoint(pos, light);
                }
            }
            if level.online_server {
                // MpLevelHandler::SetCheckpoint(): co-op joiners spawn here, and every client is told the light
                // to restore when it respawns (the server's rollback stays at the level's start)
                level.last_checkpoint_pos = Vec2::new(pos.x, pos.y - 20.0);
                level.last_checkpoint_light = light;
                let ev = crate::level::server::PlayerEvent::AmbientLight { value: light, apply_now: false, as_checkpoint: true };
                if let Some(p) = other.as_any().downcast_mut::<Player>() {
                    p.notify_server(ev);
                }
                for id in level.players.clone() {
                    if let Some(p) = level.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                        p.notify_server(ev);
                    }
                }
            } else {
                // (the tile map's copy is never rolled back in a local session, only saved)
                level.events.create_checkpoint_for_rollback();
                level.tile_map.create_checkpoint_for_rollback();
            }
            return true;
        }
        false
    }
}
