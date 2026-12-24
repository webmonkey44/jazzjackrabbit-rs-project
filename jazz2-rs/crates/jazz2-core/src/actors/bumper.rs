//! `Solid::SpikeBall` (62), a spiked ball on a chain that swings or circles (an `EnemyBase`), and
//! `Solid::PinballBumper` (57), which throws a player back out, and `Solid::PinballPaddle` (58), which
//! carries a player on its sloped top and launches them while jump is held.

use super::enemies::{enemy_on_handle_collision, Enemy};
use super::movement::{self, MoveType};
use super::player::{anim_state as st, Modifier, Player, LEGACY_FRAME_RATE_SCALE};
use super::{anim, cos_approx, sin_approx, state, ActivationDetails, Actor, ActorBase, DynActor, Vec2};
use crate::level::Level;
use crate::tiles::TileCollisionParams;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub struct SpikeBall {
    pub base: ActorBase,
    pub enemy: Enemy,
    shade: bool,
    speed: f32,
    is_swing: bool,
    phase: f32,
    origin_pos: Vec2,
    /// `_pieces.size()` (headless the pieces are still made, only without their render commands)
    pieces: usize,
    /// `_originLayer`
    origin_layer: u16,
}

impl SpikeBall {
    pub fn new() -> Self {
        SpikeBall { base: ActorBase::default(), enemy: Enemy::default(), shade: false, speed: 0.0, is_swing: false, phase: 0.0, origin_pos: Vec2::default(), pieces: 0, origin_layer: 0 }
    }

    /// `GetPhasePosition(distance, &scale)`
    fn phase_position(&self, distance: usize) -> (Vec2, f32) {
        let n = self.pieces;
        let mut effective = self.phase;
        if self.is_swing {
            effective = FRAC_PI_2 + sin_approx(effective) * FRAC_PI_2;
        } else if n > 4 && distance > 0 && distance < n {
            let shift = sin_approx(PI * (distance + 1) as f32 / n as f32) * self.speed * 4.0;
            effective -= shift;
        }
        let multi_x = cos_approx(effective);
        let multi_y = sin_approx(effective);
        let scale = 1.0 + multi_x * 0.4 * distance as f32 / n as f32;
        (Vec2::new(self.origin_pos.x.round(), (self.origin_pos.y + multi_y * distance as f32 * 12.0).round()), scale)
    }
}

impl Default for SpikeBall {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for SpikeBall {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn is_enemy(&self) -> bool {
        true
    }
    fn can_hurt_player(&self) -> bool {
        self.enemy.can_hurt_player && self.base.frozen_time_left <= 0.0
    }
    fn can_collide_with_shots(&self) -> bool {
        self.enemy.can_collide_with_shots
    }
    /// `EnemyBase::CanCauseDamage()`
    fn can_cause_damage(&self, _level: &Level, _collider: &DynActor) -> bool {
        !self.base.has(state::IS_INVULNERABLE) && self.enemy.can_collide_with_shots
    }
    fn on_health_changed(&mut self, _level: &mut Level, _collider: Option<&mut DynActor>) {
        super::enemies::start_blinking(&mut self.enemy, &mut self.base);
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let p = &details.params;
        let length = p[2] as usize;
        self.speed = (p[1] as i8) as f32 * 0.0072;
        let sync = p[0];
        self.is_swing = p[3] != 0;
        self.phase = sync as f32 * FRAC_PI_2 - self.speed * level.elapsed_frames;
        self.shade = p[4] != 0;
        self.origin_pos = self.base.pos;
        self.origin_layer = self.base.renderer.layer.wrapping_sub(12);
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("MovingPlatform/SpikeBall");
        anim::set_animation(self, level, 0, false);
        self.pieces = length;
        true
    }

    /// Not `EnemyBase::OnUpdate()`: only its own motion (the scale, layer and shade are drawing only, but the
    /// scale decides whether it hurts)
    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.phase -= self.speed * time_mult;
        if self.speed > 0.0 {
            if self.phase < -TAU {
                self.phase += TAU;
            }
        } else if self.speed < 0.0 && self.phase > TAU {
            self.phase -= TAU;
        }
        let (to, scale) = self.phase_position(self.pieces);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, to, MoveType::AbsoluteForce, &mut params);
        self.enemy.can_hurt_player = (1.0 - scale).abs() < 0.06;
        self.base.renderer.scale = (scale, scale);
        self.base.renderer.layer = self.origin_layer.wrapping_add((scale * 20.0) as u16);
    }

    fn on_update_hitbox(&mut self) {
        let a = &mut self.base;
        if let Some(bb) = a.metadata.as_ref().map(|m| m.bounding_box) {
            a.update_hitbox(bb.0, bb.1);
        }
        a.aabb_inner.l += 8.0;
        a.aabb_inner.t += 8.0;
        a.aabb_inner.r -= 8.0;
        a.aabb_inner.b -= 8.0;
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        super::enemies::add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `PinballBumper::TriggerRadius`, `LegacyImpulseScale`, `LegacyImpulseBias`
const TRIGGER_RADIUS: f32 = 16.0;
const LEGACY_IMPULSE_SCALE: f32 = 0.25;
const LEGACY_IMPULSE_BIAS: f32 = 1.0;

pub struct PinballBumper {
    pub base: ActorBase,
    cooldown: f32,
}

impl PinballBumper {
    pub fn new() -> Self {
        PinballBumper { base: ActorBase::default(), cooldown: 0.0 }
    }

    /// What the radius query does to a player it finds
    fn bump(pos: Vec2, level: &mut Level, player: &mut Player, time_mult: f32) {
        // "Move the player back"
        let back = Vec2::new(-player.base.speed.x * time_mult, -player.base.speed.y * time_mult);
        let mut params = TileCollisionParams { downwards: player.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(player, level, back, MoveType::Relative, &mut params);
        if !level.is_reforged {
            let (ox, oy) = (player.base.pos.x - pos.x, player.base.pos.y - pos.y);
            player.base.speed.x = (ox + LEGACY_IMPULSE_BIAS) * LEGACY_IMPULSE_SCALE * LEGACY_FRAME_RATE_SCALE;
            player.base.speed.y = (oy + LEGACY_IMPULSE_BIAS) * LEGACY_IMPULSE_SCALE * LEGACY_FRAME_RATE_SCALE;
            if player.active_modifier == Modifier::None {
                if player.copter_frames_left > 0.0 {
                    player.copter_frames_left = 0.0;
                    let s = player.anim() & !st::COPTER;
                    player.set_anim(level, s);
                }
                player.base.set(state::APPLY_GRAVITATION, true);
                player.external_force_cooldown = 10.0;
                player.controllable = true;
                player.base.set(state::CAN_JUMP, false);
                player.end_damaging_move(level);
            }
            player.add_score(500);
            return;
        }
        let (dx, dy) = (player.base.pos.x - pos.x, player.base.pos.y - pos.y);
        let len = (dx * dx + dy * dy).sqrt();
        let force = Vec2::new(dx / len * 12.0, dy / len * 12.0);
        // "Reset speed if the force acts on the other side"
        let (sp, ef) = (&mut player.base.speed, &mut player.base.external_force);
        if force.x < 0.0 {
            if sp.x > 0.0 {
                sp.x = 0.0;
            }
            if ef.x > 0.0 {
                ef.x = 0.0;
            }
        } else if force.x > 0.0 {
            if sp.x < 0.0 {
                sp.x = 0.0;
            }
            if ef.x < 0.0 {
                ef.x = 0.0;
            }
        }
        if force.y < 0.0 {
            if sp.y > 0.0 {
                sp.y = 0.0;
            }
            if ef.y > 0.0 {
                ef.y = 0.0;
            }
        } else if force.y > 0.0 {
            if sp.y < 0.0 {
                sp.y = 0.0;
            }
            if ef.y < 0.0 {
                ef.y = 0.0;
            }
        }
        sp.x += force.x * 0.4;
        sp.y += force.y * 0.4;
        if player.active_modifier == Modifier::None {
            if player.copter_frames_left > 0.0 {
                player.copter_frames_left = 1.0;
            }
            player.base.external_force.x += force.x * 0.04;
            player.base.external_force.y += force.y * 0.04;
            player.external_force_cooldown = 10.0;
            player.controllable = true;
            player.base.set(state::CAN_JUMP, false);
            player.end_damaging_move(level);
        }
        player.add_score(500);
    }
}

impl Default for PinballBumper {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for PinballBumper {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        // the SolidObjectBase constructor's states, then its own
        self.base.set(state::COLLIDE_WITH_SOLID_OBJECTS | state::COLLIDE_WITH_SOLID_OBJECTS_BELOW | state::IS_SOLID_OBJECT | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::COLLIDE_WITH_TILESET | state::IS_SOLID_OBJECT | state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Object/PinballBumper");
        anim::set_animation(self, level, details.params[0] as i32, false);
        true
    }

    /// Not `SolidObjectBase::OnUpdate()`: no movement, and no thaw (the light is drawing only)
    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.cooldown > 0.0 {
            self.cooldown -= time_mult;
            return;
        }
        let pos = self.base.pos;
        let mut hits = 0;
        // the player's move inside the query looks for solid objects, so it must see the bumper
        level.lend(self);
        level.find_collision_actors_by_radius(Some(self), pos.x, pos.y, TRIGGER_RADIUS, |level, _me, other| {
            if let Some(player) = other.and_then(|o| o.as_any().downcast_mut::<Player>()) {
                hits += 1;
                Self::bump(pos, level, player, time_mult);
            }
            true
        });
        level.unlend();
        if hits > 0 {
            self.cooldown = 16.0;
            let s = self.base.current_animation.and_then(|i| self.base.metadata.as_ref().map(|m| m.animations[i].state)).unwrap_or(0);
            anim::set_transition(self, level, s | 0x200, true, None);
            for _ in 0..hits {
                level.play_sfx(&self.base, "Hit", 0.8, 1.0);
            }
        }
    }
}

/// `PinballPaddle`'s constants (see the C++ header for the measurements behind them)
const PADDLE_HOLD_TIME: f32 = 7.0 * (60.0 / 70.0);
const LEGACY_MOUNT_OFFSET: f32 = 16.0;
const LEGACY_LAUNCH_OFFSET: f32 = 16.0;
const LEGACY_MIN_LAUNCH: f32 = 4.0;
const LEGACY_DRIFT_OFFSET: f32 = 8.0;
const LEGACY_DRIFT_SCALE: f32 = 1.0 / 32.0;
const LEGACY_MIN_DRIFT: f32 = 0.5;
const LEGACY_SLOPE: f32 = 0.3;
const LEGACY_MAX_DISTANCE: f32 = 60.0;
const CATCH_RADIUS: f32 = 48.0;
const CATCH_ABOVE: f32 = 4.0;
const CATCH_BELOW: f32 = 32.0;
const LENGTH_AWAY: f32 = 0.6;
const LENGTH_TOWARDS: f32 = 0.3;
/// `AnimState::TransitionActivate`
const TRANSITION_ACTIVATE: i32 = 0x4F00_0000;

/// `Solid::PinballPaddle`: not a solid object; it carries a player near its top itself, sloped 0.3 px per px
/// away from the mounted end, and fires them while jump is held
pub struct PinballPaddle {
    pub base: ActorBase,
    cooldown: f32,
}

impl PinballPaddle {
    pub fn new() -> Self {
        PinballPaddle { base: ActorBase::default(), cooldown: 0.0 }
    }
}

impl Default for PinballPaddle {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for PinballPaddle {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        // the SolidObjectBase constructor's states, then its own
        self.base.set(state::COLLIDE_WITH_SOLID_OBJECTS | state::COLLIDE_WITH_SOLID_OBJECTS_BELOW | state::IS_SOLID_OBJECT | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION | state::IS_SOLID_OBJECT, false);
        self.base.metadata = level.request_metadata("Object/PinballPaddle");
        self.base.set(state::IS_FACING_LEFT, details.params[0] != 0);
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.cooldown <= 0.0 {
            let pos = self.base.pos;
            let facing_left = self.base.has(state::IS_FACING_LEFT);
            let frame_w = self.base.current_frame_dimensions().map_or(0.0, |d| d.0 as f32);
            let mut cooldown = self.cooldown;
            let mut fired = false;
            level.lend(self);
            level.find_collision_actors_by_radius(Some(self), pos.x, pos.y, CATCH_RADIUS, |level, _me, other| {
                let Some(player) = other.and_then(|o| o.as_any().downcast_mut::<Player>()) else { return true };
                let player_pos = player.base.pos;
                // "Which point of the paddle the player is over, measured from its mounted end"
                let mount_x = pos.x + if facing_left { LEGACY_MOUNT_OFFSET } else { -LEGACY_MOUNT_OFFSET };
                let distance = (player_pos.x - mount_x).abs();
                if distance > LEGACY_MAX_DISTANCE {
                    return true;
                }
                let surface_y = pos.y + LEGACY_SLOPE * (distance - LEGACY_MOUNT_OFFSET).max(0.0);
                let feet = player.base.aabb_inner.b;
                if feet < surface_y - CATCH_ABOVE || feet > surface_y + CATCH_BELOW {
                    return true;
                }
                let mut params = TileCollisionParams { downwards: player.base.speed.y >= 0.0, ..Default::default() };
                movement::move_instantly(player, level, Vec2::new(0.0, surface_y - feet), MoveType::Relative, &mut params);
                player.base.speed.y = 0.0;
                player.on_pinball_paddle_time = PADDLE_HOLD_TIME;
                // fires only while jump is held
                if cooldown <= 0.0 && level.action_pressed(player.player_index, crate::level::action::JUMP) {
                    cooldown = 10.0;
                    fired = true;
                    player.end_damaging_move(level);
                    player.jump_released = false;
                    player.float_up_rise = false;
                    if level.is_reforged {
                        player.base.speed.x = 0.0;
                        let mut mult = (player_pos.x - pos.x) / frame_w;
                        if facing_left {
                            mult = 1.0 - mult;
                        }
                        mult = (0.2 + mult * 1.6).clamp(0.4, 1.0);
                        player.base.speed.y = -1.0;
                        if player.active_modifier == Modifier::None {
                            if player.copter_frames_left > 1.0 {
                                player.copter_frames_left = 1.0;
                            }
                            player.base.external_force.y -= 1.9 * mult;
                            player.external_force_cooldown = 10.0;
                            player.base.set(state::CAN_JUMP, false);
                        }
                    } else {
                        let launch = LEGACY_MIN_LAUNCH.max(distance - LEGACY_LAUNCH_OFFSET);
                        player.base.speed.y = -launch * LEGACY_FRAME_RATE_SCALE;
                        let drift = LEGACY_MIN_DRIFT.max((distance - LEGACY_DRIFT_OFFSET) * LEGACY_DRIFT_SCALE);
                        player.base.speed.x = (if facing_left { -drift } else { drift }) * LEGACY_FRAME_RATE_SCALE;
                        if player.active_modifier == Modifier::None {
                            if player.copter_frames_left > 0.0 {
                                player.copter_frames_left = 0.0;
                                let s = player.anim() & !st::COPTER;
                                player.set_anim(level, s);
                            }
                            player.base.set(state::APPLY_GRAVITATION, true);
                            player.external_force_cooldown = 10.0;
                            player.base.set(state::CAN_JUMP, false);
                        }
                    }
                    player.add_score(500);
                    // HandlePlayerPushed(): multiplayer only
                }
                true
            });
            level.unlend();
            self.cooldown = cooldown;
            if fired {
                // the paddle's own transition; nothing in the launch reads it
                anim::set_transition(self, level, TRANSITION_ACTIVATE, false, None);
                level.play_sfx(&self.base, "Hit", 0.6, 0.4);
            }
        }
        if self.cooldown > 0.0 {
            self.cooldown -= time_mult;
        }
    }

    fn on_update_hitbox(&mut self) {
        if let Some((w, h)) = self.base.current_frame_dimensions() {
            let (w, h) = (w as f32, h as f32);
            let left = self.base.has(state::IS_FACING_LEFT);
            let p = self.base.pos;
            self.base.aabb_inner = crate::tiles::Aabb {
                l: p.x - w * if left { LENGTH_AWAY } else { LENGTH_TOWARDS },
                t: p.y - h * 0.1,
                r: p.x + w * if left { LENGTH_TOWARDS } else { LENGTH_AWAY },
                b: p.y + h * 0.3,
            };
        }
    }
}
