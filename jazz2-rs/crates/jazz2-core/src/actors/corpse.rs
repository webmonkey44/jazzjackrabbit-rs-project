//! `PlayerCorpse` (Jazz2/Actors/PlayerCorpse.cpp): what a dead player leaves behind. It only lies there, so
//! headless it is an actor in the scene (it counts in the trace) that survives rollbacks.

use super::{anim, on_activated, player::player_type as pt, state, ActivationDetails, Actor, ActorBase};
use crate::event_type::EventType;
use crate::level::Level;

pub struct PlayerCorpse {
    pub base: ActorBase,
    /// The player it was (`PlayerType`, the player index): the drawing recolours it as that player
    pub player_type: u8,
    pub player_index: usize,
}

impl PlayerCorpse {
    /// The corpse of a player of `player_type` at `pos` (its fur colour is decided where it is drawn, from the player
    /// index, as the C++ passes the player's effective one)
    pub fn create(level: &mut Level, pos: (i32, i32, i32), player_type: u8, player_index: usize, facing_left: bool) {
        let mut c = PlayerCorpse { base: ActorBase::default(), player_type, player_index };
        let mut params = [0u8; 16];
        params[0] = player_type;
        params[1] = facing_left as u8;
        let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params };
        on_activated(&mut c, level, &details);
        level.add_actor(Box::new(c));
    }
}

impl Actor for PlayerCorpse {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let a = &mut self.base;
        a.set(state::IS_FACING_LEFT, details.params[1] != 0);
        a.set(state::PRESERVE_ON_ROLLBACK, true);
        a.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_OTHER_ACTORS, false);
        a.metadata = level.request_metadata(match details.params[0] {
            pt::SPAZ => "Interactive/PlayerSpaz",
            pt::LORI => "Interactive/PlayerLori",
            _ => "Interactive/PlayerJazz",
        });
        anim::set_animation(self, level, 0x2000_0000, false);
        true
    }
}
