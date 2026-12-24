//! `Lighting::` actors: `StaticRadialLight` (43), `PulsatingRadialLight` (44) and `FlickerLight` (45). They
//! only emit lights, but the flicker draws from the generator (`FastFloat()` shares its state) every frame, so
//! a run must keep it. None of them calls `ActorBase::OnUpdate()`.

use super::{state, ActivationDetails, Actor, ActorBase};
use crate::event_type::EventType;
use crate::level::Level;

/// `FlickerLight::LightPartCount`
const LIGHT_PARTS: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
pub struct LightPart {
    pub radius: f32,
    pub pos: (f32, f32),
    pub phase: f32,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Static,
    Pulsating { radius_near2: f32, speed: f32, phase: f32 },
    Flicker { phase: f32, parts: Vec<LightPart> },
}

pub struct Light {
    pub base: ActorBase,
    pub kind: Kind,
    pub intensity: f32,
    pub brightness: f32,
    /// `_radiusNear` (`_radiusNear1` of the pulsating one)
    pub radius_near: f32,
    pub radius_far: f32,
}

impl Light {
    pub fn for_event(ty: EventType) -> Option<Self> {
        let kind = match ty {
            EventType::LIGHT_STEADY => Kind::Static,
            EventType::LIGHT_PULSE => Kind::Pulsating { radius_near2: 0.0, speed: 0.0, phase: 0.0 },
            EventType::LIGHT_FLICKER => Kind::Flicker { phase: 0.0, parts: Vec::new() },
            _ => return None,
        };
        Some(Light { base: ActorBase::default(), kind, intensity: 0.0, brightness: 0.0, radius_near: 0.0, radius_far: 0.0 })
    }

    /// A part's radius and place: three `FastFloat()` draws in order
    fn new_part(level: &mut Level, pos: (f32, f32), radius_far: f32, phase: f32) -> LightPart {
        let radius = level.rng.fast_float_range(radius_far * 0.5, radius_far * 0.8);
        let angle = level.rng.fast_float_range(0.0, std::f32::consts::TAU);
        let distance = level.rng.fast_float_range(0.0, radius_far * 0.6);
        LightPart { radius, pos: (pos.0 + angle.cos() * distance, pos.1 + angle.sin() * distance), phase }
    }
}

fn u16_at(p: &[u8; 16], i: usize) -> f32 {
    u16::from_le_bytes([p[i], p[i + 1]]) as f32
}

impl Actor for Light {
    /// `OnEmitLights()` of the three kinds
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        use super::LightEmitter;
        let pos = self.base.pos;
        match &self.kind {
            Kind::Static => lights.push(LightEmitter::new(pos, self.intensity, self.brightness, self.radius_near, self.radius_far)),
            Kind::Pulsating { radius_near2, phase, .. } => {
                let near = self.radius_near + phase.sin() * radius_near2;
                lights.push(LightEmitter::new(pos, self.intensity, self.brightness, near, near + self.radius_far));
            }
            Kind::Flicker { phase, parts } => {
                let far = self.radius_near + (self.radius_far - self.radius_near) * phase;
                lights.push(LightEmitter::new(pos, self.intensity * phase * 0.2, self.brightness * 0.4, self.radius_near, far));
                for part in parts {
                    let ph = (part.phase * std::f32::consts::PI).sin();
                    let p = super::Vec2::new(part.pos.0, part.pos.1);
                    lights.push(LightEmitter::new(p, self.intensity * ph * 0.6, self.brightness * ph * 0.4, 0.0, part.radius));
                }
            }
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let p = &details.params;
        self.intensity = p[0] as f32 / 255.0;
        self.brightness = p[1] as f32 / 255.0;
        self.radius_near = u16_at(p, 2);
        let pos = (self.base.pos.x, self.base.pos.y);
        match &mut self.kind {
            Kind::Static => self.radius_far = u16_at(p, 4),
            Kind::Pulsating { radius_near2, speed, phase } => {
                *radius_near2 = u16_at(p, 4);
                self.radius_far = u16_at(p, 6);
                *speed = p[8] as f32 * 0.0072;
                *phase = p[9] as f32 * std::f32::consts::FRAC_PI_2 + *speed * level.elapsed_frames;
            }
            Kind::Flicker { phase, parts } => {
                self.radius_far = u16_at(p, 4);
                *phase = 0.6;
                for i in 0..LIGHT_PARTS {
                    parts.push(Light::new_part(level, pos, self.radius_far, i as f32 / LIGHT_PARTS as f32));
                }
            }
        }
        self.base.set(state::FORCE_DISABLE_COLLISIONS, true);
        self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let pos = (self.base.pos.x, self.base.pos.y);
        let radius_far = self.radius_far;
        match &mut self.kind {
            Kind::Static => {}
            Kind::Pulsating { speed, phase, .. } => *phase += *speed * time_mult,
            Kind::Flicker { phase, parts } => {
                // lerp(_phase, FastFloat(), 0.04 * timeMult)
                let r = level.rng.fast_float();
                *phase += (r - *phase) * (0.04 * time_mult);
                for part in parts.iter_mut() {
                    part.phase += time_mult * 0.02;
                    if part.phase >= 1.0 {
                        *part = Light::new_part(level, pos, radius_far, 0.0);
                    }
                }
            }
        }
    }
}
