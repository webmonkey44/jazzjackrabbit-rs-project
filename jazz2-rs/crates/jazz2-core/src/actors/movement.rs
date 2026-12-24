//! `ActorBase::TryStandardMovement()` and what it calls (Jazz2/Actors/ActorBase.cpp)

use super::{clamp, cmax, cmin, state, DynActor, Vec2, World};
use crate::tiles::{Aabb, TileCollisionParams};

pub const COLLISION_CHECK_STEP: f32 = 0.5;
pub const MAX_MOVEMENT_STEP: f32 = 8.0;
pub const MAX_MOVEMENT_SUBSTEPS: i32 = 24;
pub const MAX_UNSTUCK_DISTANCE: f32 = 24.0;
pub const UNSTUCK_RETRY_NOT_STUCK: f32 = 8.0;
pub const UNSTUCK_RETRY_TRAPPED: f32 = 20.0;
pub const UNSTUCK_COOLDOWN: f32 = 60.0;

/// `MovementResult`
#[derive(Clone, Copy, Debug, Default)]
struct MovementResult {
    hit_wall: bool,
    hit_ceiling: bool,
    hit_floor: bool,
}

/// `MoveType`
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MoveType {
    Absolute,
    Relative,
    AbsoluteForce,
    RelativeForce,
}

/// `MoveInstantly(pos, type, params)`
pub fn move_instantly(actor: &mut DynActor, world: &mut dyn World, pos: Vec2, ty: MoveType, params: &mut TileCollisionParams) -> bool {
    let relative = matches!(ty, MoveType::Relative | MoveType::RelativeForce);
    let force = matches!(ty, MoveType::AbsoluteForce | MoveType::RelativeForce);
    let a = actor.base();
    let (new_pos, aabb) = if relative {
        if pos.x == 0.0 && pos.y == 0.0 {
            return true;
        }
        (Vec2::new(a.pos.x + pos.x, a.pos.y + pos.y), a.aabb_inner.offset(pos))
    } else {
        (pos, a.aabb_inner.offset(Vec2::new(pos.x - a.pos.x, pos.y - a.pos.y)))
    };
    let free = force || world.is_position_empty(actor, &aabb, params);
    if free {
        let a = actor.base_mut();
        a.aabb_inner = aabb;
        a.pos = new_pos;
        if !relative {
            a.reset_path_tracking();
        }
        if !a.has(state::FORCE_DISABLE_COLLISIONS) {
            a.state |= state::IS_DIRTY;
        }
    }
    free
}

fn rel(a: &mut DynActor, world: &mut dyn World, x: f32, y: f32, params: &mut TileCollisionParams) -> bool {
    move_instantly(a, world, Vec2::new(x, y), MoveType::Relative, params)
}

/// `IsSupportedAfterMove()`: ground right under the hitbox moved by (step_x, step_y)
fn is_supported_after_move(a: &mut DynActor, world: &mut dyn World, step_x: f32, step_y: f32) -> bool {
    let mut aabb = a.base().aabb_inner.offset(Vec2::new(step_x, step_y));
    aabb.t = aabb.b;
    aabb.b += COLLISION_CHECK_STEP;
    let mut probe = TileCollisionParams { downwards: true, ..Default::default() };
    !world.is_position_empty(a, &aabb, &mut probe)
}

/// `TryMoveSubstep()`
#[allow(clippy::too_many_arguments)]
fn try_move_substep(
    a: &mut DynActor,
    world: &mut dyn World,
    step_x: f32,
    step_y: f32,
    current_gravity: f32,
    current_elasticity: f32,
    params: &mut TileCollisionParams,
    result: &mut MovementResult,
) -> bool {
    if a.base().has(state::CAN_JUMP | state::APPLY_GRAVITATION) {
        // On the ground: walk along slopes, up or down
        let mut success = false;
        let max_y_diff = cmax(3.0, step_x.abs() + 2.5);
        let mut y_diff = max_y_diff + step_y;
        while y_diff >= -max_y_diff + step_y {
            if !(y_diff > step_y && !is_supported_after_move(a, world, step_x, y_diff)) && rel(a, world, step_x, y_diff, params) {
                success = true;
                break;
            }
            y_diff -= COLLISION_CHECK_STEP;
        }
        if success {
            return true;
        }
        let mut x_diff = step_x.abs();
        if x_diff > COLLISION_CHECK_STEP {
            let sign = if step_x > 0.0 { 1.0 } else { -1.0 };
            while x_diff > COLLISION_CHECK_STEP {
                if rel(a, world, x_diff * sign, 0.0, params) {
                    success = true;
                    break;
                }
                x_diff -= COLLISION_CHECK_STEP;
            }
        }
        if x_diff > COLLISION_CHECK_STEP || (x_diff > 0.0 && current_elasticity > 0.0) {
            let b = a.base_mut();
            b.speed.x = -(current_elasticity * b.speed.x);
            b.external_force.x = 0.0;
        }
        result.hit_wall = true;
        return success;
    }

    if rel(a, world, step_x, step_y, params) {
        return true;
    }

    let mut x_diff = step_x.abs();
    let mut moved_horizontally = rel(a, world, step_x, 0.0, params);
    if !moved_horizontally && step_x.abs() > step_y.abs() {
        // A step up in the way
        let mut max_climb = step_x.abs() + 2.5;
        if step_y > COLLISION_CHECK_STEP && a.base().landing_tolerance > 0.0 {
            max_climb = cmax(max_climb, a.base().landing_tolerance);
        }
        let mut y_up = COLLISION_CHECK_STEP;
        while y_up <= max_climb {
            if rel(a, world, step_x, -y_up, params) {
                moved_horizontally = true;
                break;
            }
            y_up += COLLISION_CHECK_STEP;
        }
    }
    if !moved_horizontally {
        while x_diff > f32::EPSILON {
            if rel(a, world, x_diff.copysign(step_x), 0.0, params) {
                break;
            }
            x_diff -= COLLISION_CHECK_STEP;
        }
    }

    let mut y_diff = step_y.abs();
    while y_diff > f32::EPSILON {
        let signed = y_diff.copysign(step_y);
        if rel(a, world, 0.0, signed, params) || rel(a, world, y_diff * 0.2, signed, params) || rel(a, world, y_diff * -0.2, signed, params) {
            break;
        }
        y_diff -= COLLISION_CHECK_STEP;
    }

    if step_y < 0.0 {
        if -y_diff > step_y {
            let b = a.base_mut();
            b.speed.y = 0.0;
            if b.internal_force_y < 0.0 {
                b.internal_force_y = 0.0;
            }
            result.hit_ceiling = true;
        }
    } else if step_y > 0.0 && y_diff < step_y && current_gravity <= 0.0 {
        result.hit_floor = true;
    }

    if x_diff < step_x.abs() * 0.3 {
        if x_diff > 0.0 && current_elasticity > 0.0 {
            let b = a.base_mut();
            b.speed.x = -(current_elasticity * b.speed.x);
            b.external_force.x = 0.0;
        }
        result.hit_wall = true;
    }

    x_diff > f32::EPSILON || y_diff > f32::EPSILON
}

/// `TryUnstuck()`: out of solid geometry to the nearest free spot within reach
pub fn try_unstuck(a: &mut DynActor, world: &mut dyn World) -> bool {
    if a.base().unstuck_cooldown > 0.0 || !a.base().has(state::COLLIDE_WITH_TILESET) {
        return false;
    }
    let mut aabb = a.base().aabb_inner;
    let t = aabb.b - 14.0;
    if aabb.t < t {
        aabb.t = t;
    }
    let mut probe = TileCollisionParams { downwards: true, ..Default::default() };
    if world.is_position_empty(a, &aabb, &mut probe) {
        a.base_mut().unstuck_cooldown = UNSTUCK_RETRY_NOT_STUCK;
        return false;
    }
    const DIRECTIONS: [(f32, f32); 8] = [(0.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (0.0, 1.0), (-0.7, -0.7), (0.7, -0.7), (-0.7, 0.7), (0.7, 0.7)];
    let mut escape = TileCollisionParams { downwards: true, ..Default::default() };
    let mut distance = 2.0f32;
    while distance <= MAX_UNSTUCK_DISTANCE {
        for &(dx, dy) in &DIRECTIONS {
            if rel(a, world, dx * distance, dy * distance, &mut escape) {
                let b = a.base_mut();
                b.reset_path_tracking();
                b.unstuck_cooldown = UNSTUCK_COOLDOWN;
                return true;
            }
        }
        distance += 2.0;
    }
    a.base_mut().unstuck_cooldown = UNSTUCK_RETRY_TRAPPED;
    false
}

/// `TryStandardMovement(timeMult, params)`
pub fn try_standard_movement(actor: &mut DynActor, world: &mut dyn World, time_mult: f32, params: &mut TileCollisionParams) {
    let a = actor.base_mut();
    if a.unstuck_cooldown > 0.0 {
        a.unstuck_cooldown -= time_mult;
    }

    let mut current_gravity;
    let mut current_elasticity = a.elasticity;
    if a.has(state::APPLY_GRAVITATION) {
        current_gravity = world.gravity();
        if a.pos.y >= world.water_level() {
            current_gravity *= 0.5;
            current_elasticity *= 0.7;
        }
    } else {
        current_gravity = 0.0;
    }

    let accel_y = (a.internal_force_y + a.external_force.y) * time_mult;
    a.speed.x = clamp(a.speed.x, -a.horizontal_speed_limit, a.horizontal_speed_limit);
    a.speed.y = clamp(a.speed.y + accel_y, -a.vertical_speed_limit, a.vertical_speed_limit);

    let mut eff_x;
    let mut eff_y;
    if a.frozen_time_left > 0.0 {
        eff_x = clamp(a.external_force.x * time_mult, -16.0, 16.0);
        eff_y = if a.has(state::APPLY_GRAVITATION) {
            a.speed.y + 0.5 * accel_y
        } else {
            clamp(((current_gravity * 2.0) + a.internal_force_y) * time_mult, -16.0, 16.0)
        };
    } else {
        eff_x = a.speed.x + a.external_force.x * time_mult;
        eff_y = a.speed.y + 0.5 * accel_y;
    }

    // Half a step of gravity while in flight (velocity Verlet), before the rise cap
    if current_gravity > 0.0 && a.has(state::APPLY_GRAVITATION) && (a.speed.y < 0.0 || !a.has(state::CAN_JUMP)) {
        let rising = a.speed.y < 0.0;
        let g = actor.gravity_modifier(&*world, current_gravity, rising);
        eff_y += 0.5 * g * time_mult;
    }
    let a = actor.base_mut();
    if a.max_rise_speed > 0.0 && eff_y < -a.max_rise_speed {
        eff_y = -a.max_rise_speed;
    }
    if a.max_applied_speed_x > 0.0 {
        eff_x = clamp(eff_x, -a.max_applied_speed_x, a.max_applied_speed_x);
    }

    eff_x *= time_mult;
    eff_y *= time_mult;

    let pos_before = a.pos;
    let movement_attempted = eff_x.abs() > 0.0 || eff_y.abs() > 0.0;
    if movement_attempted {
        let distance = cmax(eff_x.abs(), eff_y.abs());
        let mut substeps: i32 = 1;
        if distance > MAX_MOVEMENT_STEP {
            substeps = (time_mult as i32).max(1);
            if (substeps as f32) < time_mult {
                substeps += 1;
            }
            if distance > substeps as f32 * MAX_MOVEMENT_STEP {
                substeps = (distance / MAX_MOVEMENT_STEP) as i32 + 1;
            }
            if substeps > MAX_MOVEMENT_SUBSTEPS {
                substeps = MAX_MOVEMENT_SUBSTEPS;
            }
        }
        let mut step_x = eff_x / substeps as f32;
        let mut step_y = eff_y / substeps as f32;
        let mut result = MovementResult::default();
        for _ in 0..substeps {
            let mut r = MovementResult::default();
            let moved = try_move_substep(actor, world, step_x, step_y, current_gravity, current_elasticity, params, &mut r);
            result.hit_wall |= r.hit_wall;
            result.hit_ceiling |= r.hit_ceiling;
            result.hit_floor |= r.hit_floor;
            if r.hit_wall {
                step_x = 0.0;
            }
            if r.hit_ceiling || r.hit_floor {
                step_y = 0.0;
            }
            if !moved || (step_x == 0.0 && step_y == 0.0) {
                break;
            }
        }
        let mut hit_called = false;
        if result.hit_ceiling {
            actor.on_hit_ceiling(world, time_mult);
            hit_called = true;
        } else if result.hit_floor {
            actor.on_hit_floor(world, time_mult);
            hit_called = true;
        }
        if result.hit_wall && !hit_called {
            actor.on_hit_wall(world, time_mult);
        }
    }

    let a = actor.base();
    if a.pos == pos_before && (movement_attempted || a.has(state::APPLY_GRAVITATION)) {
        try_unstuck(actor, world);
    }

    // Forces fade
    let a = actor.base_mut();
    if a.external_force.x.abs() > 0.0 {
        if a.external_force.x > 0.0 {
            a.external_force.x = cmax(a.external_force.x - a.friction * time_mult, 0.0);
        } else {
            a.external_force.x = cmin(a.external_force.x + a.friction * time_mult, 0.0);
        }
    }

    // Gravity and the floor (the state is re-read: a hit callback may have turned gravitation off)
    if current_gravity > 0.0 && a.has(state::APPLY_GRAVITATION) {
        if a.speed.y >= 0.0 {
            let mut aabb: Aabb = a.aabb_inner;
            aabb.b += COLLISION_CHECK_STEP;
            if world.is_position_empty(actor, &aabb, params) {
                actor.base_mut().set(state::CAN_JUMP, false);
                let g = actor.gravity_modifier(&*world, current_gravity, false);
                actor.base_mut().speed.y += g * time_mult;
            } else {
                actor.on_hit_floor(world, time_mult);
                let a = actor.base_mut();
                if current_elasticity != 0.0 {
                    a.set(state::CAN_JUMP, false);
                    a.speed.y = -(current_elasticity * eff_y / time_mult);
                } else {
                    a.set(state::CAN_JUMP, true);
                    a.speed.y = 0.0;
                }
            }
        } else {
            actor.base_mut().set(state::CAN_JUMP, false);
            let g = actor.gravity_modifier(&*world, current_gravity, true);
            actor.base_mut().speed.y += g * time_mult;
        }
        let a = actor.base_mut();
        a.external_force.y = cmin(a.external_force.y + current_gravity * 0.33 * time_mult, 0.0);
        a.internal_force_y = cmin(a.internal_force_y + current_gravity * 0.33 * time_mult, 0.0);
    }
}
