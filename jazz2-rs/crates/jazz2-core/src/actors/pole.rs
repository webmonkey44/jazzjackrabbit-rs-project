//! `Solid::Pole` (52): a solid pole that a shot or TNT fells. It swings down, bounces three times and stays
//! fallen. Not a `SolidObjectBase`: it is an `ActorBase` with `IsSolidObject`.

use super::{base_on_update, decrease_health, state, ActivationDetails, Actor, ActorBase, DynActor};
use crate::level::Level;
use crate::tiles::{Aabb, TileCollisionParams};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Fall {
    None,
    Left,
    Right,
    Fallen,
}

/// `Pole::BouncesMax`
const BOUNCES_MAX: i32 = 3;

pub struct Pole {
    pub base: ActorBase,
    fall: Fall,
    angle_vel: f32,
    angle_vel_last: f32,
    fall_time: f32,
    bounces_left: i32,
}

impl Pole {
    pub fn new() -> Self {
        Pole { base: ActorBase::default(), fall: Fall::None, angle_vel: 0.0, angle_vel_last: 0.0, fall_time: 0.0, bounces_left: BOUNCES_MAX }
    }

    /// `EnemyBase::OnHandleCollision()`'s test: falling towards `x`
    pub fn falls_onto(&self, x: f32) -> bool {
        match self.fall {
            Fall::Left => x < self.base.pos.x,
            Fall::Right => x > self.base.pos.x,
            _ => false,
        }
    }

    /// `Fall(dir)`
    fn start_fall(&mut self, level: &mut Level, dir: Fall) {
        if self.fall != Fall::None {
            return;
        }
        self.fall = dir;
        self.base.set(state::IS_INVULNERABLE | state::IS_SOLID_OBJECT, true);
        level.play_sfx(&self.base, "FallStart", 0.6, 1.0);
        // FallDirection on the wire: None 0, Right 1, Left 2, Fallen 3
        let wire = match self.fall {
            Fall::None => 0u8,
            Fall::Right => 1,
            Fall::Left => 2,
            Fall::Fallen => 3,
        };
        level.send_packet(self.base.id, &[wire]);
    }

    /// `IsPositionBlocked()`: four (two before 20 frames of falling) probes along the pole
    fn is_position_blocked(&mut self, level: &mut Level) -> bool {
        let angle = self.base.renderer.rotation - std::f32::consts::FRAC_PI_2;
        let (rx, ry) = (angle.cos(), angle.sin());
        let radius = self.base.renderer.frame_dimensions.1 as f32;
        let ratios: &[f32] = if self.fall_time > 20.0 { &[0.96, 0.8, 0.6, 0.3] } else { &[0.6, 0.3] };
        for &r in ratios {
            let x = self.base.pos.x + (rx * r * radius);
            let y = self.base.pos.y + (ry * r * radius);
            let aabb = Aabb { l: x - 3.0, t: y - 3.0, r: x + 7.0, b: y + 7.0 };
            let mut params = TileCollisionParams { downwards: true, ..Default::default() };
            if !super::World::is_position_empty(level, self, &aabb, &mut params) {
                return true;
            }
        }
        false
    }

    /// One side of `OnUpdate()`'s swing: `sign` is +1 falling right, -1 falling left
    fn swing(&mut self, level: &mut Level, time_mult: f32, sign: f32) {
        if self.angle_vel * sign > 0.0 && self.is_position_blocked(level) {
            if self.bounces_left > 0 {
                if self.bounces_left == BOUNCES_MAX {
                    self.angle_vel_last = self.angle_vel;
                    level.play_sfx(&self.base, "FallEnd", 0.8, 1.0);
                }
                self.bounces_left -= 1;
                self.angle_vel = -0.2 * self.bounces_left as f32 * self.angle_vel_last;
            } else {
                self.fall = Fall::Fallen;
                if self.fall_time < 10.0 {
                    self.base.set(state::IS_SOLID_OBJECT, false);
                }
            }
        } else {
            if sign > 0.0 {
                self.angle_vel += 0.0036 * time_mult;
            } else {
                self.angle_vel -= 0.0036 * time_mult;
            }
            self.base.renderer.rotation += self.angle_vel * time_mult;
            self.base.set(state::IS_DIRTY, true);
        }
    }
}

impl Default for Pole {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Pole {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.layer = self.base.renderer.layer.wrapping_sub(20);
        let p = &details.params;
        let x = i16::from_le_bytes([p[1], p[2]]);
        let y = i16::from_le_bytes([p[3], p[4]]);
        self.base.pos.x += x as f32;
        self.base.pos.y += y as f32;
        self.base.set(state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        let (path, solid) = match p[0] {
            1 => ("Pole/Diamondus", true),
            2 => ("Pole/DiamondusTree", false),
            3 => ("Pole/Jungle", true),
            4 => ("Pole/Psych", true),
            _ => ("Pole/Carrotus", true),
        };
        self.base.metadata = level.request_metadata(path);
        if solid {
            self.base.set(state::IS_SOLID_OBJECT, true);
        }
        super::anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        base_on_update(self, level, time_mult);
        let sign = match self.fall {
            Fall::Right => 1.0,
            Fall::Left => -1.0,
            _ => return,
        };
        self.fall_time += time_mult;
        self.swing(level, time_mult, sign);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(strength) = other.shot_strength() {
            if strength > 0 {
                let dir = if other.as_any().is::<super::weapons::Thunderbolt>() {
                    // away from the bolt
                    if self.base.pos.x < other.base().pos.x { Fall::Left } else { Fall::Right }
                } else if other.base().speed.x < 0.0 {
                    Fall::Left
                } else {
                    Fall::Right
                };
                self.start_fall(level, dir);
                decrease_health(other, level, 1, None);
                return true;
            } else if other.as_any().is::<super::weapons::FreezerShot>() {
                decrease_health(other, level, i32::MAX, None);
                return true;
            }
        } else if other.is_tnt() {
            let dir = if other.base().pos.x > self.base.pos.x { Fall::Left } else { Fall::Right };
            self.start_fall(level, dir);
            return true;
        }
        false
    }

    /// `CanCauseDamage()`: Reforged, or TNT
    fn can_cause_damage(&self, level: &Level, collider: &DynActor) -> bool {
        level.is_reforged || collider.is_tnt()
    }
}
