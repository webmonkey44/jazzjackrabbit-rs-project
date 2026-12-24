//! `Solid::MovingPlatform`: a platform on a chain that swings or circles around its origin and carries the
//! players standing on it; the spiked kinds hurt them instead. (The chain pieces are drawing only: a headless
//! run keeps just their count.)
//!
//! Like the other solid objects, the players are moved after the platform is back in its slot (they collide
//! with it): its `on_update` leaves a [`CarryUpdate`] with `platform` set, and [`update_players`] runs the
//! rest of `MovingPlatform::OnUpdate()`.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::movement::{self, MoveType};
use super::player::Player;
use super::solid::{init_solid, overlaps, push, CarryUpdate, Solid, SolidActor};
use super::{anim, state, ActivationDetails, Actor, ActorBase, AsDyn, DynActor, Vec2};
use crate::level::{ActorId, Level};
use crate::tiles::TileCollisionParams;

/// `PlatformType`
mod platform_type {
    pub const LAB: u8 = 4;
    pub const SONIC: u8 = 5;
    pub const SPIKE: u8 = 6;
    pub const SPIKE_BALL: u8 = 7;
    pub const CARROTUS_FRUIT: u8 = 1;
}
use platform_type::*;

use super::{cos_approx, sin_approx};

pub struct MovingPlatform {
    pub base: ActorBase,
    pub solid: Solid,
    ty: u8,
    speed: f32,
    is_swing: bool,
    phase: f32,
    origin_pos: Vec2,
    /// `_pieces.size()`
    length: i32,
    carry: Option<CarryUpdate>,
}

impl MovingPlatform {
    pub fn new() -> Self {
        let mut base = ActorBase::default();
        init_solid(&mut base);
        MovingPlatform { base, solid: Solid::default(), ty: 0, speed: 0.0, is_swing: false, phase: 0.0, origin_pos: Vec2::new(0.0, 0.0), length: 0, carry: None }
    }

    /// `GetPhasePosition(distance)`
    fn phase_position(&self, distance: i32) -> Vec2 {
        let mut ph = self.phase;
        if self.is_swing {
            ph = FRAC_PI_2 + sin_approx(ph) * FRAC_PI_2;
        } else if self.length > 4 && distance > 0 && distance < self.length {
            let shift = sin_approx(PI * (distance + 1) as f32 / self.length as f32) * self.speed * 4.0;
            ph -= shift;
        }
        let mx = cos_approx(ph);
        let my = sin_approx(ph);
        Vec2::new((self.origin_pos.x + mx * distance as f32 * 12.0).round(), (self.origin_pos.y + my * distance as f32 * 12.0).round())
    }
}

impl Default for MovingPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl SolidActor for MovingPlatform {
    fn solid(&mut self) -> &mut Solid {
        &mut self.solid
    }
}

impl Actor for MovingPlatform {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn solid_one_way(&self) -> Option<bool> {
        Some(self.solid.is_one_way)
    }
    fn solid_push(&mut self, level: &mut Level, left: bool, time_mult: f32) -> Option<f32> {
        Some(push(self, level, left, time_mult))
    }
    fn take_carry_update(&mut self) -> Option<CarryUpdate> {
        self.carry.take()
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let p = &details.params;
        self.ty = p[0];
        let length = p[3];
        self.speed = p[2] as i8 as f32 * 0.0072;
        let sync = p[1];
        self.is_swing = p[4] != 0;
        self.phase = sync as f32 * FRAC_PI_2 - self.speed * level.elapsed_frames;
        self.origin_pos = self.base.pos;
        self.solid.is_one_way = true;
        self.base.set(state::COLLIDE_WITH_TILESET | state::IS_SOLID_OBJECT | state::APPLY_GRAVITATION, false);
        let path = match self.ty {
            2 => "MovingPlatform/Ball",
            3 => "MovingPlatform/CarrotusGrass",
            LAB => "MovingPlatform/Lab",
            SONIC => "MovingPlatform/Sonic",
            SPIKE => "MovingPlatform/Spike",
            SPIKE_BALL => "MovingPlatform/SpikeBall",
            _ => "MovingPlatform/CarrotusFruit",
        };
        self.base.metadata = level.request_metadata(path);
        if self.ty == SPIKE_BALL {
            self.base.max_health = 8;
            self.base.health = 8;
        }
        anim::set_animation(self, level, 0, false);
        self.length = length as i32;
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::update_frozen_state(self.as_dyn(), level, time_mult);
        let last_pos = self.base.pos;
        if self.base.frozen_time_left <= 0.0 {
            self.phase -= self.speed * time_mult;
            if self.speed > 0.0 {
                if self.phase < -TAU {
                    self.phase += TAU;
                }
            } else if self.speed < 0.0 && self.phase > TAU {
                self.phase -= TAU;
            }
            let target = self.phase_position(self.length);
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            movement::move_instantly(self, level, target, MoveType::AbsoluteForce, &mut params);
            // (the chain pieces' positions: drawing only)
        }
        let mut aabb = self.base.aabb_inner;
        aabb.t -= 4.0;
        let p = self.base.pos;
        self.carry = Some(CarryUpdate { pushing: false, diff: Vec2::new(p.x - last_pos.x, p.y - last_pos.y), aabb, time_mult, platform: Some(self.ty) });
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if self.ty == SPIKE_BALL && self.base.health > 0 {
            if let Some(strength) = other.shot_strength() {
                if strength > 0 {
                    super::decrease_health(self, level, strength, Some(other));
                    super::decrease_health(other, level, i32::MAX, None);
                    return true;
                }
            }
        }
        super::base_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
        super::base_on_perish(&mut self.base, level)
    }

    fn on_update_hitbox(&mut self) {
        let a = &mut self.base;
        if let Some(bb) = a.metadata.as_ref().map(|m| m.bounding_box) {
            a.update_hitbox(bb.0, bb.1);
        }
        let b = &mut a.aabb_inner;
        let (l, t, r) = match self.ty {
            CARROTUS_FRUIT => (10.0, 14.0, 10.0),
            LAB => (18.0, 2.0, 18.0),
            SONIC => (14.0, 16.0, 14.0),
            SPIKE => (16.0, 30.0, 16.0),
            SPIKE_BALL => {
                b.l -= 8.0;
                b.t -= 8.0;
                b.r += 8.0;
                b.b += 8.0;
                return;
            }
            _ => (8.0, 10.0, 8.0),
        };
        b.l -= l;
        b.t -= t;
        b.r += r;
        b.b = b.t + if self.ty == SPIKE { 20.0 } else { 16.0 };
    }
}

/// The players' half of `MovingPlatform::OnUpdate()`, with the platform `id` back in its slot
pub fn update_players(level: &mut Level, id: ActorId, carry: CarryUpdate, ty: u8) {
    let aabb = carry.aabb;
    let diff = carry.diff;
    let tm = carry.time_mult;
    let set_solid = |level: &mut Level, on: bool| {
        level.actor(id).expect("a moving platform out of its slot").base_mut().set(state::IS_SOLID_OBJECT, on);
    };
    if ty != SPIKE_BALL {
        for pid in level.players.clone() {
            let Some(mut boxed) = level.take_actor(pid) else {
                unimplemented!("a moving platform updating while a player is out of its slot");
            };
            let p = boxed.as_any().downcast_mut::<Player>().expect("a player");
            if p.carrying_object == Some(id) {
                let mut aabb3 = aabb;
                aabb3.t -= 4.0;
                if overlaps(&aabb3, &p.base.aabb_inner) && p.base.has(state::APPLY_GRAVITATION) {
                    // "Try to adjust Y, because it collides with carrying platform sometimes"
                    let mut success = false;
                    let pp = p.base.pos;
                    let mut adjusted = Vec2::new(pp.x + diff.x, pp.y + diff.y);
                    for _ in 0..8 {
                        let mut params = p.move_params();
                        if movement::move_instantly(p, level, adjusted, MoveType::Absolute, &mut params) {
                            success = true;
                            break;
                        }
                        adjusted.y -= 0.5 * tm;
                    }
                    if !success {
                        let mut params = p.move_params();
                        movement::move_instantly(p, level, Vec2::new(0.0, diff.y), MoveType::Relative, &mut params);
                    }
                    p.update_carrying_object(id);
                } else {
                    p.cancel_carrying_object(None);
                    set_solid(level, false);
                }
            } else if overlaps(&aabb, &p.base.aabb_inner) && p.base.speed.y >= diff.y * tm && !p.can_move_vertically() {
                p.update_carrying_object(id);
                set_solid(level, true);
            }
            level.put_actor(pid, boxed);
        }
        if ty == SPIKE {
            let mut aabb2 = aabb;
            aabb2.t += 40.0;
            aabb2.b += 20.0;
            hurt_players(level, &aabb2, true);
        }
    } else {
        hurt_players(level, &aabb, false);
    }
}

/// `GetCollidingPlayers(aabb, ...)` with `TakeDamage(1, 2.0f)` (only the rising ones when `rising_only`)
fn hurt_players(level: &mut Level, aabb: &crate::tiles::Aabb, rising_only: bool) {
    for pid in level.players.clone() {
        let Some(mut boxed) = level.take_actor(pid) else {
            unimplemented!("a moving platform hurting a player out of its slot");
        };
        let p = boxed.as_any().downcast_mut::<Player>().expect("a player");
        if overlaps(aabb, &p.base.aabb) && (!rising_only || p.base.speed.y < 0.0) {
            p.take_damage(level, 1, 2.0);
        }
        level.put_actor(pid, boxed);
    }
}
