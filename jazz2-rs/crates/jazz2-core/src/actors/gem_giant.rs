//! `Collectibles::GemGiant`: a big gem in the air that bursts into 5..11 red gems when a player's special
//! move (or a shot, once the weapons are ported) breaks it.

use super::player::Player;
use super::{anim, state, ActivationDetails, Actor, ActorBase, DynActor};
use crate::event_type::EventType;
use crate::level::Level;

pub struct GemGiant {
    pub base: ActorBase,
}

impl GemGiant {
    pub fn new() -> Self {
        GemGiant { base: ActorBase::default() }
    }
}

impl Default for GemGiant {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for GemGiant {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Object/GemGiant");
        anim::set_animation(self, level, 0, false);
        // (the alpha is drawing only)
        true
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(strength) = other.shot_strength() {
            if strength > 0 {
                super::decrease_health(self, level, strength, Some(other));
                super::decrease_health(other, level, 1, None);
                return true;
            }
            return false;
        } else if other.is_tnt() {
            super::decrease_health(self, level, i32::MAX, Some(other));
            return true;
        }
        if other.as_any().downcast_mut::<Player>().is_some_and(|p| p.can_break_solid_objects()) {
            super::decrease_health(self, level, i32::MAX, Some(other));
            return true;
        }
        super::base_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        level.play_sfx(&self.base, "Break", 1.0, 1.0);
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
        let count = level.rng.next_range(5, 12);
        let pos = self.base.pos;
        for _ in 0..count {
            let fx = level.rng.next_float_range(-16.0, 16.0);
            let fy = level.rng.next_float_range(-2.0, 2.0);
            let mut params = [0u8; 16];
            params[1] = 0x01;
            let (x, y) = ((pos.x + fx * 2.0) as i32, (pos.y + fy * 4.0) as i32);
            if let Some(mut a) = level.spawn_event_at(EventType::GEM, &params, 0, x, y, 0) {
                let b = a.base_mut();
                b.external_force.x += fx;
                b.external_force.y += fy;
                level.add_actor(a);
            }
        }
        super::base_on_perish(&mut self.base, level)
    }
}
