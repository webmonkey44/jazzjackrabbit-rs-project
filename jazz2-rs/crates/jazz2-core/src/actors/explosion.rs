//! `Explosion` (Jazz2/Actors/Explosion.cpp): the short-lived effect actors (dust, smoke, splashes, sparks).
//! Headless only their life matters: they are actors in the scene until their animation ends, so they
//! count in the trace and take their turn in the update order. The lights (drawing only) follow from the
//! type, the scale and the time, so they are worked out when asked for rather than kept.

use super::{anim, decrease_health, on_activated, state, ActivationDetails, Actor, ActorBase, World};
use crate::event_type::EventType;
use crate::level::Level;

/// `Explosion::Type`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum ExplosionType {
    Tiny,
    TinyBlue,
    TinyDark,
    Small,
    SmallDark,
    Large,
    SmokeBrown,
    SmokeGray,
    SmokeWhite,
    SmokePoof,
    WaterSplash,
    Pepper,
    Rf,
    RfUpgraded,
    Generator,
    IceShrapnel,
}

pub struct Explosion {
    pub base: ActorBase,
    pub ty: ExplosionType,
    pub scale: f32,
    pub time: f32,
    /// the sprite's alpha (the shrapnel fades out)
    pub alpha: f32,
}

impl Explosion {
    /// `Explosion::Create(levelHandler, pos, type, scale)`
    pub fn create(level: &mut Level, pos: (i32, i32, i32), ty: ExplosionType, scale: f32) {
        // PreferencesCache::Particles is never Off with the default settings, so the smoke is always made
        let mut e = Explosion { base: ActorBase::default(), ty, scale, time: 0.0, alpha: 1.0 };
        let mut params = [0u8; 16];
        params[0..2].copy_from_slice(&(ty as u16).to_le_bytes());
        params[4..8].copy_from_slice(&scale.to_le_bytes());
        let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params };
        on_activated(&mut e, level, &details);
        level.add_actor(Box::new(e));
    }
}

impl Explosion {
    /// `_lightIntensity`, `_lightBrightness`, `_lightRadiusNear`, `_lightRadiusFar` as `OnActivatedAsync()`
    /// sets them and `OnUpdate()` has changed them by now (the C++ steps them each frame; the same up to rounding)
    fn light(&self) -> (f32, f32, f32, f32) {
        let (s, t) = (self.scale, self.time);
        // phase2 of the RF ones: sinApprox(phase1) until 270 degrees, then -1
        let phase2 = |phase1: f32| if phase1 < 1.5 * std::f32::consts::PI { phase1.sin() } else { -1.0 };
        match self.ty {
            ExplosionType::Large => (0.8, 0.9, 0.0, 55.0 * s - t * s * 5.0),
            ExplosionType::Pepper => (0.5 - t * 0.05, 0.2, 7.0 * s, 14.0 * s),
            ExplosionType::Rf if t > 0.0 => {
                let p2 = phase2(t * 0.16);
                (0.2 + p2, 0.2 + p2, 0.0, 50.0 * s * (1.0 + p2))
            }
            ExplosionType::Rf => (0.2, 0.2, 0.0, 50.0 * s),
            ExplosionType::RfUpgraded if t > 0.0 => {
                let phase1 = t * 0.18;
                let p2 = phase2(phase1);
                (0.1 + p2 * 0.1, 0.2 + p2 * 0.4, 2.0 * s + phase1 * 1.4, 16.0 * s + phase1 * 5.0)
            }
            ExplosionType::RfUpgraded => (0.2, 0.2, 0.0, 18.0 * s),
            _ => (0.0, 0.0, 0.0, 0.0),
        }
    }
}

impl Actor for Explosion {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        let (intensity, brightness, near, far) = self.light();
        let pos = self.base.pos;
        if far > 0.0 {
            lights.push(super::LightEmitter::new(pos, intensity, brightness, near, far));
        }
        if self.ty == ExplosionType::RfUpgraded {
            // a ring of lights
            let distance = 20.0 + self.time * 6.0;
            let count = (distance * 0.5) as i32;
            for i in 0..count {
                let angle = i as f32 * std::f32::consts::TAU / count as f32;
                let p = super::Vec2::new(pos.x + angle.cos() * distance, pos.y + angle.sin() * distance);
                lights.push(super::LightEmitter::new(p, intensity, brightness, near, far));
            }
        } else if self.ty == ExplosionType::Pepper {
            lights.push(super::LightEmitter::new(pos, 0.1, 0.0, 0.0, 160.0 * self.scale));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        let a = &mut self.base;
        a.set(state::FORCE_DISABLE_COLLISIONS, true);
        a.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION, false);
        a.metadata = level.request_metadata("Common/Explosions");
        if self.ty != ExplosionType::IceShrapnel {
            anim::set_animation(self, level, self.ty as i32, false);
        }
        match self.ty {
            ExplosionType::IceShrapnel => {
                // a random one of the four shrapnel animations, from a random frame, flying off
                let k = level.rng.fast(0, 4);
                anim::set_animation(self, level, ExplosionType::IceShrapnel as i32 + k as i32, false);
                let a = &mut self.base;
                a.set(state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION | state::SKIP_PER_PIXEL_COLLISIONS, true);
                a.set(state::FORCE_DISABLE_COLLISIONS, false);
                a.renderer.renderer_type = anim::RENDERER_FROZEN_MASK;
                let r = &mut a.renderer;
                r.current_frame = (r.first_frame as u32).wrapping_add(level.rng.fast(0, r.frame_count as u32)) as i32;
                self.alpha = 1.0;
                let speed_x = level.rng.fast_float_range(0.5, 2.0);
                r.anim_duration /= speed_x * 0.7;
                // (the Vector2f's arguments: GCC evaluates them right to left)
                let sy = self.scale * level.rng.fast_float_range(-4.0, -1.0);
                let sx = speed_x * self.scale * if level.rng.next_bool() { -1.0 } else { 1.0 };
                a.speed = super::Vec2::new(sx, sy);
                a.pos.x += sx * self.scale * self.scale;
                a.pos.y += sy * self.scale * self.scale;
                a.elasticity = 0.2;
                a.set(state::IS_FACING_LEFT, sx < 0.0);
            }
            ExplosionType::Generator => {
                // the rotation is drawing only, but it draws from the generator
                let _rotation = level.rng.next_float_range(0.0, 4.0 * std::f32::consts::FRAC_PI_2);
                let left = level.rng.next_float() < 0.5;
                self.base.set(state::IS_FACING_LEFT, left);
            }
            _ => {}
        }
        self.base.renderer.scale = (self.scale, self.scale);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.time += time_mult;
        // Only the shrapnel moves (ActorBase::OnUpdate()) and fades; the rest just light
        if self.ty == ExplosionType::IceShrapnel {
            super::base_on_update(self, level, time_mult);
            let new_alpha = self.alpha - 0.014 * time_mult;
            if new_alpha > 0.0 {
                self.alpha = new_alpha.clamp(0.0, 1.0);
                let s = (self.scale * new_alpha * 2.0).min(self.scale);
                self.base.renderer.scale = (s, s);
            } else {
                decrease_health(self, level, i32::MAX, None);
            }
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(2, 2);
    }

    fn on_animation_finished(&mut self, world: &mut dyn World) {
        if self.ty != ExplosionType::IceShrapnel {
            let level = world.as_level().expect("explosions live in a level");
            decrease_health(self, level, i32::MAX, None);
        }
    }
}
