//! The player's shots (Jazz2/Actors/Weapons): `ShotBase` and the shot types ported so far (`BlasterShot`).
//! The lights, sounds and drawing state are left out.

use super::explosion::{Explosion, ExplosionType};
use super::movement::{self, MoveType, MAX_MOVEMENT_STEP, MAX_MOVEMENT_SUBSTEPS};
use super::{anim, cmax, cmin, decrease_health, on_activated, state, ActivationDetails, Actor, ActorBase, DynActor, Vec2};
use crate::event_type::EventType;
use crate::level::{ActorId, Level};
use crate::content::level::destruct_type;
use crate::tiles::{Aabb, TileCollisionParams};

/// `ShotBase`'s data members
pub struct Shot {
    pub owner: Option<ActorId>,
    pub time_left: f32,
    pub upgrades: u8,
    pub strength: i32,
    /// `_lastRicochet`, `_lastRicochetTime` (level frames: the C++ used the wall clock, see the notes)
    pub last_ricochet: Option<ActorId>,
    pub last_ricochet_time: f32,
}

impl Default for Shot {
    fn default() -> Self {
        Shot { owner: None, time_left: 0.0, upgrades: 0, strength: 0, last_ricochet: None, last_ricochet_time: f32::NEG_INFINITY }
    }
}

/// `FrameTimer::FramesPerSecond`
const FRAMES_PER_SECOND: f32 = 60.0;

/// `ShotBase::TriggerRicochet(other)`: off a ricochet tile (`None`) at most once a second; off the same object
/// again within a second, the shot ends
pub fn trigger_ricochet(actor: &mut DynActor, level: &mut Level, other: Option<ActorId>) {
    let now = level.elapsed_frames;
    let s = actor.shot_data().expect("a ricochet of something that is not a shot");
    match other {
        None => {
            if now - s.last_ricochet_time > FRAMES_PER_SECOND {
                s.last_ricochet = None;
                s.last_ricochet_time = now;
                actor.on_ricochet(level);
            }
        }
        Some(o) => {
            if s.last_ricochet != Some(o) {
                s.last_ricochet = Some(o);
                s.last_ricochet_time = now;
                actor.on_ricochet(level);
            } else if now - s.last_ricochet_time < FRAMES_PER_SECOND {
                decrease_health(actor, level, i32::MAX, None);
            }
        }
    }
}

/// `ShotBase::OnRicochet()`: back off and turn round, a little at random
fn base_on_ricochet(actor: &mut DynActor, level: &mut Level) {
    let sp = actor.base().speed;
    let mut params = TileCollisionParams { downwards: sp.y >= 0.0, ..Default::default() };
    movement::move_instantly(actor, level, Vec2::new(sp.x * -0.4, sp.y * -0.4), MoveType::RelativeForce, &mut params);
    let b = actor.base_mut();
    b.speed.y = b.speed.y * -0.9 + level.rng.next_float_range(-2.0, 2.0);
    b.speed.x = b.speed.x * -0.9 + level.rng.next_float_range(-2.0, 2.0);
}

impl Shot {
    /// `GetMovementSubstepCount(timeMult)`
    fn substeps(a: &ActorBase, time_mult: f32) -> i32 {
        let distance = cmax((a.speed.x + a.external_force.x * time_mult).abs(), (a.speed.y + a.external_force.y * time_mult).abs()) * time_mult;
        if distance <= MAX_MOVEMENT_STEP {
            return 1;
        }
        ((distance / MAX_MOVEMENT_STEP) as i32 + 1).min(MAX_MOVEMENT_SUBSTEPS)
    }
}

/// `ShotBase::OnActivatedAsync()`
fn shot_on_activated(a: &mut ActorBase) {
    a.set(state::CAN_BE_FROZEN, false);
}

/// `ShotBase::OnUpdate()`: the time to live
fn shot_on_update(actor: &mut DynActor, level: &mut Level, time_left: &mut f32, time_mult: f32) {
    *time_left -= time_mult;
    if *time_left <= 0.0 {
        decrease_health(actor, level, i32::MAX, None);
    }
}

/// `ShotBase::OnHandleCollision()`: a shot ends on an enemy that takes shots
fn shot_on_handle_collision(actor: &mut DynActor, other: &mut DynActor, level: &mut Level) -> bool {
    if other.is_enemy() && other.can_collide_with_shots() {
        decrease_health(actor, level, i32::MAX, None);
    }
    false
}

/// `ShotBase::TryMovement(timeMult, params)`
fn try_movement(a: &mut DynActor, level: &mut Level, time_mult: f32, params: &mut TileCollisionParams) {
    let b = a.base_mut();
    let accel_y = (b.internal_force_y + b.external_force.y) * time_mult;
    b.speed.x = super::clamp(b.speed.x, -16.0, 16.0);
    b.speed.y = super::clamp(b.speed.y + accel_y, -16.0, 16.0);
    let mut sx = b.speed.x + b.external_force.x * time_mult;
    let mut sy = b.speed.y + 0.5 * accel_y;
    sx *= time_mult;
    sy *= time_mult;
    if !movement::move_instantly(a, level, Vec2::new(sx, sy), MoveType::Relative, params) {
        if hit_script_object_before_wall(a, level, sx, sy) {
            return;
        }
        a.on_hit_wall(level, time_mult);
    }
}

/// `ShotBase::HitScriptObjectBeforeWall()` (Extended): a shot stopped by a wall first hits a script object it
/// reaches this step, as JJ1 tests its bullets against the actors before the walls
fn hit_script_object_before_wall(a: &mut DynActor, level: &mut Level, sx: f32, sy: f32) -> bool {
    let i = a.base().aabb_inner;
    let aabb = Aabb { l: cmin(i.l, i.l + sx), r: cmax(i.r, i.r + sx), t: cmin(i.t, i.t + sy), b: cmax(i.b, i.b + sy) };
    let mut hit = false;
    level.find_collision_actors_by_aabb(Some(a), &aabb, |level, me, other| {
        if other.is_enemy() && other.can_collide_with_shots() && other.health() > 0 && other.is_script_object() {
            // as the frame's collision pass would: the enemy takes the shot, then the shot ends on it
            let me = me.unwrap();
            other.on_handle_collision(me, level);
            me.on_handle_collision(other, level);
            hit = true;
            return false;
        }
        true
    });
    hit
}

/// `Weapons::BlasterShot`
pub struct BlasterShot {
    pub base: ActorBase,
    pub shot: Shot,
    pub gunspot_pos: Vec2,
    pub fired: i32,
}

impl BlasterShot {
    pub fn new() -> Self {
        BlasterShot { base: ActorBase::default(), shot: Shot::default(), gunspot_pos: Vec2::default(), fired: 0 }
    }

    /// `OnFire(owner, gunspotPos, speed, angle, isFacingLeft)`
    pub fn on_fire(&mut self, owner: ActorId, gunspot_pos: Vec2, speed: Vec2, angle: f32, facing_left: bool) {
        self.shot.owner = Some(owner);
        self.base.set(state::IS_FACING_LEFT, facing_left);
        self.gunspot_pos = gunspot_pos;
        let angle_rel = angle * if facing_left { -1.0 } else { 1.0 };
        const BASE_SPEED: f32 = 12.0;
        self.base.speed.x = if facing_left { cmin(0.0, speed.x) - angle_rel.cos() * BASE_SPEED } else { cmax(0.0, speed.x) + angle_rel.cos() * BASE_SPEED };
        self.base.speed.y = angle_rel.sin() * BASE_SPEED;
        self.base.renderer.rotation = angle;
        self.base.renderer.draw_enabled = false;
    }
}

impl Default for BlasterShot {
    fn default() -> Self {
        Self::new()
    }
}

/// `EventMap::GetEventByPosition(x, y)` in tiles
fn event_at(level: &Level, x: i32, y: i32) -> EventType {
    let e = &level.events;
    if y > e.height {
        return if e.pit_type == crate::content::level::PitType::InstantDeathPit { EventType::MODIFIER_DEATH } else { EventType::EMPTY };
    }
    if x >= 0 && y >= 0 && y < e.height && x < e.width {
        return e.tile(x, y).event;
    }
    EventType::EMPTY
}

impl Actor for BlasterShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.fired >= 2 {
            lights.push(super::LightEmitter::new(self.base.pos, 0.8, 0.6, 5.0, 20.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(0)
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    fn on_ricochet(&mut self, level: &mut Level) {
        base_on_ricochet(self, level);
        self.base.renderer.rotation = self.base.speed.y.atan2(self.base.speed.x);
        level.play_sfx(&self.base, "Ricochet", 1.0, 1.0);
    }
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.blend = super::anim::BLEND_ADDITIVE;
        shot_on_activated(&mut self.base);
        self.shot.upgrades = details.params[0];
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Weapon/Blaster");
        let mut s = 0;
        if self.shot.upgrades & 0x01 != 0 {
            self.shot.time_left = 25.0;
            s |= 1;
            self.shot.strength = 2;
        } else {
            self.shot.time_left = 22.0;
            self.shot.strength = 1;
        }
        anim::set_animation(self, level, s, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let n = Shot::substeps(&self.base, time_mult);
        let mut params = TileCollisionParams { destruct_type: destruct_type::WEAPON, downwards: false, used_weapon_type: 0, weapon_strength: self.shot.strength, ..Default::default() };
        let mut i = 0;
        while i < n && params.weapon_strength > 0 {
            try_movement(self, level, time_mult / n as f32, &mut params);
            i += 1;
        }
        if params.tiles_destroyed > 0 {
            if let Some(p) = self.shot.owner.and_then(|o| level.actor(o)).and_then(|a| a.as_any().downcast_mut::<super::player::Player>()) {
                p.add_score(params.tiles_destroyed * 50);
            }
        }
        if params.weapon_strength <= 0 {
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        let mut time_left = self.shot.time_left;
        shot_on_update(self, level, &mut time_left, time_mult);
        self.shot.time_left = time_left;
        if time_left <= 0.0 {
            level.play_sfx(&self.base, "WallPoof", 1.0, 1.0);
        }
        self.fired += 1;
        if self.fired == 2 {
            self.base.renderer.draw_enabled = true;
            let mut params = TileCollisionParams::default();
            let g = self.gunspot_pos;
            movement::move_instantly(self, level, g, MoveType::AbsoluteForce, &mut params);
        }
    }

    fn on_update_hitbox(&mut self) {
        let p = self.base.pos;
        self.base.aabb_inner = Aabb { l: p.x - 3.0, t: p.y - 2.0, r: p.x + 3.0, b: p.y + 4.0 };
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        shot_on_handle_collision(self, other, level)
    }

    fn on_hit_wall(&mut self, world: &mut dyn super::World, _time_mult: f32) {
        let level = world.as_level().expect("a shot outside the level");
        let (x, y) = ((self.base.pos.x + self.base.speed.x) as i32 / 32, (self.base.pos.y + self.base.speed.y) as i32 / 32);
        if event_at(level, x, y) == EventType::MODIFIER_RICOCHET {
            trigger_ricochet(self, level, None);
            return;
        }
        decrease_health(self, level, i32::MAX, None);
        level.play_sfx(&self.base, "WallPoof", 1.0, 1.0);
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        let s = self.base.speed;
        Explosion::create(level, ((p.x + s.x) as i32, (p.y + s.y) as i32, self.base.renderer.layer as i32 + 2), ExplosionType::Small, 1.0);
        super::base_on_perish(&mut self.base, level)
    }
}


/// `OnFire()`'s speed for the straight shots: `base_speed` along the angle, plus the player's speed forward
fn straight_speed(speed: Vec2, angle: f32, facing_left: bool, base_speed: f32) -> Vec2 {
    let angle_rel = angle * if facing_left { -1.0 } else { 1.0 };
    let x = if facing_left { cmin(0.0, speed.x) - angle_rel.cos() * base_speed } else { cmax(0.0, speed.x) + angle_rel.cos() * base_speed };
    Vec2::new(x, angle_rel.sin() * base_speed)
}

/// The shot's owner, a player
fn owner_player(level: &mut Level, owner: Option<ActorId>) -> Option<&mut super::player::Player> {
    owner.and_then(|o| level.actor(o)).and_then(|a| a.as_any().downcast_mut::<super::player::Player>())
}

/// `Weapons::BouncerShot`
#[derive(Default)]
pub struct BouncerShot {
    pub base: ActorBase,
    pub shot: Shot,
    pub gunspot_pos: Vec2,
    pub fired: i32,
    pub hit_limit: f32,
    pub target_speed_x: f32,
}

impl BouncerShot {
    /// `OnHitWall()`, `OnHitFloor()` and `OnHitCeiling()`
    fn bounce(&mut self, world: &mut dyn super::World) {
        if self.hit_limit > 3.0 {
            let level = world.as_level().expect("a shot outside the level");
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        self.hit_limit += 2.0;
        if let Some(level) = world.as_level() {
            level.play_sfx(&self.base, "Bounce", 0.5, 1.0);
        }
    }
}

impl Actor for BouncerShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.fired >= 2 {
            lights.push(super::LightEmitter::new(self.base.pos, 0.8, 0.2, 0.0, 12.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(1)
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    fn on_ricochet(&mut self, _level: &mut Level) {
        self.base.speed.x = -self.base.speed.x;
    }
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        shot_on_activated(&mut self.base);
        self.shot.upgrades = details.params[0];
        self.base.metadata = level.request_metadata("Weapon/Bouncer");
        let mut s = 0;
        if self.shot.upgrades & 0x1 != 0 {
            self.shot.time_left = 130.0;
            self.shot.strength = 2;
            s |= 1;
            level.play_sfx(&self.base, "FireUpgraded", 1.0, 0.5);
        } else {
            self.shot.time_left = 90.0;
            self.shot.strength = 1;
            level.play_sfx(&self.base, "Fire", 1.0, 0.5);
        }
        anim::set_animation(self, level, s, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let mut params = TileCollisionParams {
            destruct_type: destruct_type::WEAPON,
            downwards: self.base.speed.y >= 0.0,
            used_weapon_type: 1,
            weapon_strength: self.shot.strength,
            ..Default::default()
        };
        movement::try_standard_movement(self, level, time_mult, &mut params);
        if params.tiles_destroyed > 0 {
            if let Some(p) = owner_player(level, self.shot.owner) {
                p.add_score(params.tiles_destroyed * 50);
            }
        }
        if params.weapon_strength <= 0 {
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        let mut time_left = self.shot.time_left;
        shot_on_update(self, level, &mut time_left, time_mult);
        self.shot.time_left = time_left;
        if self.hit_limit > 0.0 {
            self.hit_limit -= time_mult;
        }
        if self.shot.upgrades & 0x1 != 0 && self.target_speed_x != 0.0 {
            // (nothing sets a target speed)
            unimplemented!("BouncerShot's target speed");
        }
        self.fired += 1;
        if self.fired == 2 {
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            let g = self.gunspot_pos;
            movement::move_instantly(self, level, g, MoveType::Absolute, &mut params);
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        shot_on_handle_collision(self, other, level)
    }

    fn on_hit_wall(&mut self, world: &mut dyn super::World, time_mult: f32) {
        // Extended: as try_movement(), a script object in reach is hit before the wall
        let (sx, sy) = (self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        if let Some(level) = world.as_level() {
            if hit_script_object_before_wall(self, level, sx, sy) {
                return;
            }
        }
        self.bounce(world);
    }
    fn on_hit_floor(&mut self, world: &mut dyn super::World, _time_mult: f32) {
        self.bounce(world);
    }
    fn on_hit_ceiling(&mut self, world: &mut dyn super::World, _time_mult: f32) {
        self.bounce(world);
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        let (p, s) = (self.base.pos, self.base.speed);
        Explosion::create(level, ((p.x + s.x) as i32, (p.y + s.y) as i32, self.base.renderer.layer as i32 + 2), ExplosionType::SmallDark, 1.0);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Weapons::RFShot`
pub struct RfShot {
    pub base: ActorBase,
    pub shot: Shot,
    pub gunspot_pos: Vec2,
    pub fired: i32,
    pub smoke_timer: f32,
}

impl Default for RfShot {
    fn default() -> Self {
        RfShot { base: ActorBase::default(), shot: Shot::default(), gunspot_pos: Vec2::default(), fired: 0, smoke_timer: 3.0 }
    }
}

impl Actor for RfShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.fired >= 2 {
            lights.push(super::LightEmitter::new(self.base.pos, 0.4, 0.2, 0.0, 60.0));
            lights.push(super::LightEmitter::new(self.base.pos, 0.8, 0.8, 3.0, 14.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(4)
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    fn on_ricochet(&mut self, _level: &mut Level) {}
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        shot_on_activated(&mut self.base);
        self.shot.upgrades = details.params[0];
        self.shot.strength = 2;
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Weapon/RF");
        let mut s = 0;
        if self.shot.upgrades & 0x1 != 0 {
            self.shot.time_left = 24.0;
            s |= 1;
        } else {
            self.shot.time_left = 30.0;
        }
        anim::set_animation(self, level, s, false);
        level.play_sfx(&self.base, "Fire", 0.4, 1.0);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let n = Shot::substeps(&self.base, time_mult);
        let mut params = TileCollisionParams { destruct_type: destruct_type::WEAPON, downwards: false, used_weapon_type: 4, weapon_strength: self.shot.strength, ..Default::default() };
        let mut i = 0;
        while i < n && params.weapon_strength > 0 {
            try_movement(self, level, time_mult / n as f32, &mut params);
            i += 1;
        }
        if params.tiles_destroyed > 0 {
            if let Some(p) = owner_player(level, self.shot.owner) {
                p.add_score(params.tiles_destroyed * 50);
            }
        }
        if params.weapon_strength <= 0 {
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        let mut time_left = self.shot.time_left;
        shot_on_update(self, level, &mut time_left, time_mult);
        self.shot.time_left = time_left;
        if self.smoke_timer > 0.0 {
            self.smoke_timer -= time_mult;
        } else {
            let p = self.base.pos;
            Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), ExplosionType::TinyBlue, 1.0);
            self.smoke_timer = 6.0;
        }
        self.fired += 1;
        if self.fired == 2 {
            self.base.renderer.draw_enabled = true;
            let mut params = TileCollisionParams::default();
            let g = self.gunspot_pos;
            movement::move_instantly(self, level, g, MoveType::AbsoluteForce, &mut params);
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        shot_on_handle_collision(self, other, level)
    }

    fn on_hit_wall(&mut self, world: &mut dyn super::World, _time_mult: f32) {
        let level = world.as_level().expect("a shot outside the level");
        decrease_health(self, level, i32::MAX, None);
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        // the blast throws the players near it
        let (pos, facing_left) = (self.base.pos, self.base.has(state::IS_FACING_LEFT));
        // (a lent non-player, the partner of the collision that killed the shot, is passed over by the callback)
        // a player out of its slot (online: the one this shot hit) is thrown when it is put back
        let lent_players = std::cell::RefCell::new(Vec::new());
        let r2 = 36.0f32 * 36.0;
        level.find_collision_actors_by_radius_lent(
            Some(self),
            pos.x,
            pos.y,
            36.0,
            |l| {
                if l.is_player() {
                    lent_players.borrow_mut().push(l.base().clone_view());
                }
                true
            },
            |_level, _me, other| {
                if let Some(p) = other.and_then(|o| o.as_any().downcast_mut::<super::player::Player>()) {
                    let pp = p.base.pos;
                    let (dx, dy) = (pos.x - pp.x, pos.y - pp.y);
                    let push_left = if dx.abs() > 4.0 { dx > 0.0 } else { !facing_left };
                    // (HandlePlayerPushed() does nothing in a local session)
                    p.apply_blast_knockback(_level.is_reforged, push_left, dx * dx + dy * dy);
                }
                true
            },
        );
        let reforged = level.is_reforged;
        for (id, pp, aabb, st) in lent_players.into_inner() {
            let cx = super::clamp(pos.x, aabb.l, aabb.r);
            let cy = super::clamp(pos.y, aabb.t, aabb.b);
            if (pos.x - cx).powi(2) + (pos.y - cy).powi(2) >= r2 || st & (state::COLLIDE_WITH_OTHER_ACTORS | state::IS_DESTROYED) != state::COLLIDE_WITH_OTHER_ACTORS {
                continue;
            }
            let (dx, dy) = (pos.x - pp.x, pos.y - pp.y);
            let push_left = if dx.abs() > 4.0 { dx > 0.0 } else { !facing_left };
            level.with_actor_on_put(id, move |a| {
                if let Some(p) = a.as_any().downcast_mut::<super::player::Player>() {
                    p.apply_blast_knockback(reforged, push_left, dx * dx + dy * dy);
                }
            });
        }
        let (p, s) = (self.base.pos, self.base.speed);
        let ty = if self.shot.upgrades & 0x1 != 0 { ExplosionType::RfUpgraded } else { ExplosionType::Rf };
        Explosion::create(level, ((p.x + s.x) as i32, (p.y + s.y) as i32, self.base.renderer.layer as i32 + 2), ty, 1.0);
        level.play_sfx(&self.base, "Explode", 0.6, 1.0);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Weapons::ToasterShot`
#[derive(Default)]
pub struct ToasterShot {
    pub base: ActorBase,
    pub shot: Shot,
    pub gunspot_pos: Vec2,
    pub fired: i32,
}

impl ToasterShot {
    /// `OnFire()`: the flame's speed has four random parts
    fn on_fire(&mut self, level: &mut Level, owner: ActorId, gunspot_pos: Vec2, speed: Vec2, angle: f32, facing_left: bool) {
        self.shot.owner = Some(owner);
        self.base.set(state::IS_FACING_LEFT, facing_left);
        self.gunspot_pos = gunspot_pos;
        let (ax, ay) = (angle.cos(), angle.sin());
        const BASE_SPEED: f32 = 1.2;
        let r = &mut level.rng;
        self.base.speed.x = if facing_left {
            cmin(0.0, speed.x) - ax * (BASE_SPEED + r.next_float_range(0.0, 0.2))
        } else {
            cmax(0.0, speed.x) + ax * (BASE_SPEED + r.next_float_range(0.0, 0.2))
        };
        self.base.speed.x += ay * r.next_float_range(-0.5, 0.5);
        self.base.speed.y = if facing_left { -ay * (BASE_SPEED + r.next_float_range(0.0, 0.2)) } else { ay * (BASE_SPEED + r.next_float_range(0.0, 0.2)) };
        self.base.speed.y += ax * r.next_float_range(-0.5, 0.5);
        self.base.renderer.draw_enabled = false;
    }
}

impl Actor for ToasterShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.fired >= 2 {
            lights.push(super::LightEmitter::new(self.base.pos, 0.85, 0.6, 0.0, 30.0));
            lights.push(super::LightEmitter::new(self.base.pos, 0.2, 0.0, 0.0, 140.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(5)
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    /// `(Random().Next() % 100 - 50)` is unsigned arithmetic: below 50 it wraps round
    fn on_ricochet(&mut self, level: &mut Level) {
        let r = (level.rng.next_u32() % 100).wrapping_sub(50) as f32;
        self.base.speed.y = self.base.speed.y * -0.2 * r;
        let r = (level.rng.next_u32() % 100).wrapping_sub(50) as f32;
        self.base.speed.x = self.base.speed.x * -0.2 + r * 0.02;
    }
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        shot_on_activated(&mut self.base);
        self.shot.strength = 1;
        self.shot.upgrades = details.params[0];
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Weapon/Toaster");
        let mut s = 0;
        if self.shot.upgrades & 0x01 != 0 {
            self.shot.time_left = 80.0;
            s |= 1;
        } else {
            self.shot.time_left = 60.0;
        }
        anim::set_animation(self, level, s, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.on_update_hitbox();
        if self.base.pos.y >= level.water_level {
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        let mut params = TileCollisionParams {
            destruct_type: destruct_type::WEAPON,
            downwards: self.base.speed.y >= 0.0,
            used_weapon_type: 5,
            weapon_strength: self.shot.strength,
            ..Default::default()
        };
        let (sx, sy) = (self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        let aabb = self.base.aabb_inner;
        if level.tile_map.is_box_empty_mut(&aabb, &mut params, &mut level.rng) {
            movement::move_instantly(self, level, Vec2::new(sx, sy), MoveType::RelativeForce, &mut params);
        } else {
            movement::move_instantly(self, level, Vec2::new(sx, sy), MoveType::RelativeForce, &mut params);
            let (bx, by) = (-self.base.speed.x * time_mult, -self.base.speed.y * time_mult);
            movement::move_instantly(self, level, Vec2::new(bx, by), MoveType::RelativeForce, &mut params);
            if self.shot.upgrades & 0x1 == 0 {
                decrease_health(self, level, i32::MAX, None);
            }
        }
        if params.tiles_destroyed > 0 {
            if let Some(p) = owner_player(level, self.shot.owner) {
                p.add_score(params.tiles_destroyed * 50);
            }
        }
        self.fired += 1;
        if self.fired == 2 {
            self.base.renderer.draw_enabled = true;
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            let g = self.gunspot_pos;
            let ty = if self.shot.upgrades & 0x1 != 0 { MoveType::Absolute } else { MoveType::AbsoluteForce };
            movement::move_instantly(self, level, g, ty, &mut params);
        }
        let mut time_left = self.shot.time_left;
        shot_on_update(self, level, &mut time_left, time_mult);
        self.shot.time_left = time_left;
    }

    fn on_update_hitbox(&mut self) {
        let p = self.base.pos;
        self.base.aabb_inner = Aabb { l: p.x - 3.0, t: p.y - 3.0, r: p.x + 3.0, b: p.y + 3.0 };
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        shot_on_handle_collision(self, other, level)
    }
}

/// `Weapons::FreezerShot`: no strength; what it hits freezes (`HandleFrozenStateChange()`)
#[derive(Default)]
pub struct FreezerShot {
    pub base: ActorBase,
    pub shot: Shot,
    pub gunspot_pos: Vec2,
    pub fired: i32,
    particles_time: f32,
}

impl FreezerShot {
    /// `FrozenDuration()`
    pub fn frozen_duration(&self) -> f32 {
        if self.shot.upgrades & 0x1 != 0 {
            280.0
        } else {
            180.0
        }
    }

    /// `OnFire()`
    fn on_fire(&mut self, owner: ActorId, gunspot_pos: Vec2, speed: Vec2, angle: f32, facing_left: bool) {
        self.shot.owner = Some(owner);
        self.base.set(state::IS_FACING_LEFT, facing_left);
        self.gunspot_pos = gunspot_pos;
        let angle_rel = angle * if facing_left { -1.0 } else { 1.0 };
        let base_speed = if self.shot.upgrades & 0x01 != 0 { 8.0 } else { 6.0 };
        self.base.speed.x = if facing_left { cmin(0.0, speed.x) - angle_rel.cos() * base_speed } else { cmax(0.0, speed.x) + angle_rel.cos() * base_speed };
        self.base.speed.y = angle_rel.sin() * base_speed;
        self.base.renderer.rotation = angle;
        self.base.renderer.draw_enabled = false;
    }
}

impl Actor for FreezerShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.fired >= 2 {
            lights.push(super::LightEmitter::new(self.base.pos, 0.8, 0.2, 0.0, 20.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(2)
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    fn on_ricochet(&mut self, level: &mut Level) {
        decrease_health(self, level, i32::MAX, None);
        level.play_sfx(&self.base, "WallPoof", 1.0, 1.0);
    }
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        shot_on_activated(&mut self.base);
        self.shot.upgrades = details.params[0];
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::APPLY_GRAVITATION, false);
        self.shot.strength = 0;
        self.particles_time = 1.0;
        self.base.metadata = level.request_metadata("Weapon/Freezer");
        let mut s = 0;
        if self.shot.upgrades & 0x01 != 0 {
            self.shot.time_left = 38.0;
            s |= 1;
            level.play_sfx(&self.base, "FireUpgraded", 1.0, 1.0);
            self.base.renderer.scale = (1.2, 1.2);
        } else {
            self.shot.time_left = 44.0;
            level.play_sfx(&self.base, "Fire", 1.0, 1.0);
        }
        anim::set_animation(self, level, s, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let n = Shot::substeps(&self.base, time_mult);
        let mut params = TileCollisionParams {
            destruct_type: destruct_type::WEAPON,
            downwards: self.base.speed.y >= 0.0,
            used_weapon_type: 2,
            weapon_strength: self.shot.strength,
            ..Default::default()
        };
        for _ in 0..n {
            try_movement(self, level, time_mult / n as f32, &mut params);
        }
        let mut time_left = self.shot.time_left;
        shot_on_update(self, level, &mut time_left, time_mult);
        self.shot.time_left = time_left;
        if time_left <= 0.0 {
            level.play_sfx(&self.base, "WallPoof", 1.0, 1.0);
        }
        self.fired += 1;
        if self.fired == 2 {
            self.base.renderer.draw_enabled = true;
            let mut params = TileCollisionParams::default();
            let g = self.gunspot_pos;
            movement::move_instantly(self, level, g, MoveType::AbsoluteForce, &mut params);
        }
        // the frost needs the sprite's texture (none headless in the C++, so no draws from the game's generator)
        self.particles_time -= time_mult;
        if self.particles_time <= 0.0 {
            self.particles_time += 1.0;
            if self.base.pos.y < level.water_level {
                let gravity = level.gravity;
                level.tile_map.create_freezer_particle(&self.base, gravity);
            }
        }
    }

    fn on_update_hitbox(&mut self) {
        // "a quick fix for player cannot freeze springs"
        let p = self.base.pos;
        self.base.aabb_inner = Aabb { l: p.x - 4.0, t: p.y - 2.0, r: p.x + 4.0, b: p.y + 6.0 };
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        shot_on_handle_collision(self, other, level)
    }

    fn on_hit_wall(&mut self, world: &mut dyn super::World, _time_mult: f32) {
        let level = world.as_level().expect("a shot outside the level");
        decrease_health(self, level, i32::MAX, None);
        level.play_sfx(&self.base, "WallPoof", 1.0, 1.0);
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        let (p, s) = (self.base.pos, self.base.speed);
        Explosion::create(level, ((p.x + s.x) as i32, (p.y + s.y) as i32, self.base.renderer.layer as i32 + 2), ExplosionType::SmokeWhite, 1.0);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Weapons::ElectroShot`: goes through walls (its swirl of particles is debris: the C++ draws nothing for it
/// headless, having no texture, and here it draws from the debris' own generator)
#[derive(Default)]
pub struct ElectroShot {
    pub base: ActorBase,
    pub shot: Shot,
    pub gunspot_pos: Vec2,
    pub fired: i32,
    current_step: f32,
    particle_spawn_time: f32,
}

impl ElectroShot {
    /// `OnFire()`
    fn on_fire(&mut self, owner: ActorId, gunspot_pos: Vec2, speed: Vec2, angle: f32, facing_left: bool) {
        self.shot.owner = Some(owner);
        self.base.set(state::IS_FACING_LEFT, facing_left);
        self.gunspot_pos = gunspot_pos;
        let angle_rel = angle * if facing_left { -1.0 } else { 1.0 };
        let base_speed = if self.shot.upgrades & 0x1 != 0 { 5.0 } else { 4.0 };
        self.base.speed.x = if facing_left { cmin(0.0, speed.x) - angle_rel.cos() * base_speed } else { cmax(0.0, speed.x) + angle_rel.cos() * base_speed };
        self.base.speed.y = angle_rel.sin() * base_speed;
    }
}

impl Actor for ElectroShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.fired >= 2 {
            lights.push(super::LightEmitter::new(self.base.pos, 0.4 + 0.016 * self.current_step, 0.2 + 0.02 * self.current_step, 0.0, 12.0 + 0.4 * self.current_step));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(8)
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    fn on_ricochet(&mut self, _level: &mut Level) {}
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        shot_on_activated(&mut self.base);
        self.shot.upgrades = details.params[0];
        self.shot.strength = 4;
        self.shot.time_left = 55.0;
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Weapon/Electro");
        // `PoweredUpAnimState` (2) when upgraded and the metadata has it
        if self.shot.upgrades & 0x1 == 0 || !anim::set_animation(self, level, 2, false) {
            anim::set_animation(self, level, 0, false);
        }
        level.play_sfx(&self.base, "Fire", 1.0, 1.0);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let n = Shot::substeps(&self.base, time_mult);
        let mut params = TileCollisionParams {
            destruct_type: destruct_type::WEAPON | destruct_type::IGNORE_SOLID_TILES,
            downwards: false,
            used_weapon_type: 8,
            weapon_strength: self.shot.strength,
            ..Default::default()
        };
        let mut i = 0;
        while i < n && params.weapon_strength > 0 {
            try_movement(self, level, time_mult / n as f32, &mut params);
            i += 1;
        }
        if params.tiles_destroyed > 0 {
            if let Some(p) = owner_player(level, self.shot.owner) {
                p.add_score(params.tiles_destroyed * 50);
            }
        }
        if params.weapon_strength <= 0 {
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        let mut time_left = self.shot.time_left;
        shot_on_update(self, level, &mut time_left, time_mult);
        self.shot.time_left = time_left;
        self.fired += 1;
        if self.fired == 2 {
            let mut params = TileCollisionParams::default();
            let g = self.gunspot_pos;
            movement::move_instantly(self, level, g, MoveType::AbsoluteForce, &mut params);
        } else if self.fired > 2 {
            self.particle_spawn_time -= time_mult;
            if self.particle_spawn_time <= 0.0 {
                self.particle_spawn_time += 1.0;
                let left = self.base.state & state::IS_FACING_LEFT != 0;
                level.tile_map.create_electro_particles(&self.base, self.current_step, left, self.shot.upgrades & 0x1 != 0);
            }
            self.current_step += time_mult;
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(4, 4);
    }

    /// passes over an enemy that cannot be hurt; otherwise `ShotBase`'s
    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if other.is_enemy() && (other.base().has(state::IS_INVULNERABLE) || !other.can_collide_with_shots()) {
            return false;
        }
        shot_on_handle_collision(self, other, level)
    }

    fn on_hit_wall(&mut self, _world: &mut dyn super::World, _time_mult: f32) {}
}

/// `Weapons::SeekerShot`: a rocket that turns towards the nearest actor it could hurt
#[derive(Default)]
pub struct SeekerShot {
    pub base: ActorBase,
    pub shot: Shot,
    pub gunspot_pos: Vec2,
    pub fired: i32,
    default_recompute_time: f32,
    follow_recompute_time: f32,
}

impl SeekerShot {
    /// `OnFire()`
    fn on_fire(&mut self, owner: ActorId, gunspot_pos: Vec2, speed: Vec2, angle: f32, facing_left: bool) {
        self.shot.owner = Some(owner);
        self.base.set(state::IS_FACING_LEFT, facing_left);
        self.gunspot_pos = gunspot_pos;
        let angle_rel = angle * if facing_left { -1.0 } else { 1.0 };
        // "Upgraded rockets are slower"
        let base_speed = if self.shot.upgrades & 0x1 != 0 { 1.7 } else { 1.85 };
        self.base.speed.x = if facing_left { cmin(0.0, speed.x * 0.06) - angle_rel.cos() * base_speed } else { cmax(0.0, speed.x * 0.06) + angle_rel.cos() * base_speed };
        self.base.speed.y = angle_rel.sin() * base_speed;
        self.base.renderer.rotation = angle;
    }

    /// `FollowNeareastEnemy()`: every few frames, the nearest actor within ~8 tiles it could hurt
    fn follow_nearest_enemy(&mut self, level: &mut Level, time_mult: f32) {
        if self.follow_recompute_time > 0.0 {
            self.follow_recompute_time -= time_mult;
            return;
        }
        let pos = self.base.pos;
        let mut target = Vec2::new(f32::MAX, f32::MAX);
        let mut target_distance = f32::MAX;
        level.find_collision_actors_by_radius(Some(self), pos.x, pos.y, 260.0, |level, me, other| {
            // (the rocket itself, `other` None, cannot be hurt by itself)
            if let Some(o) = other {
                if o.can_cause_damage(level, me.expect("the rocket asks")) {
                    let np = o.base().pos;
                    let (dx, dy) = (pos.x - np.x, pos.y - np.y);
                    let distance = (dx * dx + dy * dy).sqrt();
                    if distance < 260.0 && distance < target_distance {
                        target = np;
                        target_distance = distance;
                    }
                }
            }
            true
        });
        if target_distance < 260.0 {
            let (tx, ty) = (target.x - pos.x, target.y - pos.y);
            let len = (tx * tx + ty * ty).sqrt();
            let (sx, sy) = (self.base.speed.x + tx / len * 2.0, self.base.speed.y + ty / len * 2.0);
            let len = (sx * sx + sy * sy).sqrt();
            self.base.speed.x = sx / len * 2.6;
            self.base.speed.y = sy / len * 2.6;
        }
        let sp = self.base.speed;
        if sp.x < 0.0 {
            self.base.set(state::IS_FACING_LEFT, true);
            self.base.renderer.rotation = (-sp.y).atan2(-sp.x);
        } else {
            self.base.set(state::IS_FACING_LEFT, false);
            self.base.renderer.rotation = sp.y.atan2(sp.x);
        }
        self.follow_recompute_time = self.default_recompute_time;
    }
}

impl Actor for SeekerShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.fired >= 2 {
            lights.push(super::LightEmitter::new(self.base.pos, 0.8, 0.0, 3.0, 10.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(3)
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    fn on_ricochet(&mut self, _level: &mut Level) {}
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        shot_on_activated(&mut self.base);
        self.shot.upgrades = details.params[0];
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Weapon/Seeker");
        let mut s = 0;
        if self.shot.upgrades & 0x1 != 0 {
            self.shot.time_left = 188.0;
            self.default_recompute_time = 6.0;
            self.shot.strength = 3;
            s |= 1;
        } else {
            self.shot.time_left = 144.0;
            self.default_recompute_time = 10.0;
            self.shot.strength = 2;
        }
        anim::set_animation(self, level, s, false);
        level.play_sfx(&self.base, "Fire", 1.0, 1.0);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let mut params = TileCollisionParams { destruct_type: destruct_type::WEAPON, downwards: false, used_weapon_type: 3, weapon_strength: self.shot.strength, ..Default::default() };
        try_movement(self, level, time_mult, &mut params);
        if params.tiles_destroyed > 0 {
            if let Some(p) = owner_player(level, self.shot.owner) {
                p.add_score(params.tiles_destroyed * 50);
            }
        }
        if params.weapon_strength <= 0 {
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        self.follow_nearest_enemy(level, time_mult);
        self.fired += 1;
        if self.fired == 2 {
            let mut params = TileCollisionParams::default();
            let g = self.gunspot_pos;
            movement::move_instantly(self, level, g, MoveType::AbsoluteForce, &mut params);
        }
        let mut time_left = self.shot.time_left;
        shot_on_update(self, level, &mut time_left, time_mult);
        self.shot.time_left = time_left;
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        shot_on_handle_collision(self, other, level)
    }

    fn on_hit_wall(&mut self, world: &mut dyn super::World, _time_mult: f32) {
        let level = world.as_level().expect("a shot outside the level");
        decrease_health(self, level, i32::MAX, None);
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        if level.is_reforged {
            // Reforged only: the blast pushes the players near it (HandlePlayerPushed() is the server's)
            let pos = self.base.pos;
            // a player out of its slot (online: the one this shot hit) gets the push when it is put back
            let lent_players = std::cell::RefCell::new(Vec::new());
            level.find_collision_actors_by_radius_lent(
                Some(self),
                pos.x,
                pos.y,
                36.0,
                |l| {
                    if !l.is_player() {
                        return true;
                    }
                    lent_players.borrow_mut().push(l.base().clone_view());
                    true
                },
                |_level, _me, other| {
                    if let Some(p) = other.and_then(|o| o.as_any().downcast_mut::<super::player::Player>()) {
                        let push_left = pos.x > p.base.pos.x;
                        p.base.external_force.x += if push_left { -8.0 } else { 8.0 };
                    }
                    true
                },
            );
            for (id, pp, aabb, st) in lent_players.into_inner() {
                let px = pp.x;
                // the query's own test (collides, not destroyed, within the radius)
                let cx = super::clamp(pos.x, aabb.l, aabb.r);
                let cy = super::clamp(pos.y, aabb.t, aabb.b);
                let within = (pos.x - cx).powi(2) + (pos.y - cy).powi(2) < 36.0 * 36.0;
                if within && st & (state::COLLIDE_WITH_OTHER_ACTORS | state::IS_DESTROYED) == state::COLLIDE_WITH_OTHER_ACTORS {
                    let fx = if pos.x > px { -8.0 } else { 8.0 };
                    level.with_actor_on_put(id, move |a| a.base_mut().external_force.x += fx);
                }
            }
        }
        let (p, s) = (self.base.pos, self.base.speed);
        Explosion::create(level, ((p.x + s.x) as i32, (p.y + s.y) as i32, self.base.renderer.layer as i32 + 2), ExplosionType::Large, 1.0);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Weapons::PepperShot`: a short-lived flame, two to a shot
#[derive(Default)]
pub struct PepperShot {
    pub base: ActorBase,
    pub shot: Shot,
    pub gunspot_pos: Vec2,
    pub fired: i32,
}

impl PepperShot {
    /// `OnFire()`
    fn on_fire(&mut self, level: &mut Level, owner: ActorId, gunspot_pos: Vec2, speed: Vec2, angle: f32, facing_left: bool) {
        self.shot.owner = Some(owner);
        self.base.set(state::IS_FACING_LEFT, facing_left);
        self.gunspot_pos = gunspot_pos;
        let angle_rel = angle * if facing_left { -1.0 } else { 1.0 };
        let base_speed = if self.shot.upgrades & 0x1 != 0 { level.rng.next_float_range(5.0, 7.2) } else { level.rng.next_float_range(3.0, 7.0) };
        self.base.speed.x = if facing_left { cmin(0.0, speed.x) - angle_rel.cos() * base_speed } else { cmax(0.0, speed.x) + angle_rel.cos() * base_speed };
        self.base.speed.y = angle_rel.sin() * base_speed;
        self.base.renderer.rotation = angle;
    }
}

impl Actor for PepperShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.fired >= 2 && self.shot.upgrades & 0x1 != 0 {
            lights.push(super::LightEmitter::new(self.base.pos, 1.0, 1.0, 4.0, 16.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(7)
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    fn on_ricochet(&mut self, level: &mut Level) {
        base_on_ricochet(self, level);
        self.base.renderer.rotation = self.base.speed.y.atan2(self.base.speed.x);
    }
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.blend = super::anim::BLEND_ADDITIVE;
        shot_on_activated(&mut self.base);
        self.shot.upgrades = details.params[0];
        self.shot.strength = 1;
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Weapon/Pepper");
        let mut s = 0;
        if self.shot.upgrades & 0x01 != 0 {
            self.shot.time_left = level.rng.next_float_range(32.0, 40.0);
            s |= 1;
        } else {
            self.shot.time_left = level.rng.next_float_range(26.0, 36.0);
        }
        anim::set_animation(self, level, s, false);
        level.play_sfx(&self.base, "Fire", 1.0, 1.0);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let n = Shot::substeps(&self.base, time_mult);
        let mut params = TileCollisionParams { destruct_type: destruct_type::WEAPON, downwards: false, used_weapon_type: 7, weapon_strength: self.shot.strength, ..Default::default() };
        let mut i = 0;
        while i < n && params.weapon_strength > 0 {
            try_movement(self, level, time_mult / n as f32, &mut params);
            i += 1;
        }
        if params.tiles_destroyed > 0 {
            if let Some(p) = owner_player(level, self.shot.owner) {
                p.add_score(params.tiles_destroyed * 50);
            }
        }
        if params.weapon_strength <= 0 {
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        let mut time_left = self.shot.time_left;
        shot_on_update(self, level, &mut time_left, time_mult);
        self.shot.time_left = time_left;
        self.fired += 1;
        if self.fired == 2 {
            let mut params = TileCollisionParams::default();
            let g = self.gunspot_pos;
            movement::move_instantly(self, level, g, MoveType::AbsoluteForce, &mut params);
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        shot_on_handle_collision(self, other, level)
    }

    fn on_hit_wall(&mut self, world: &mut dyn super::World, _time_mult: f32) {
        let level = world.as_level().expect("a shot outside the level");
        decrease_health(self, level, i32::MAX, None);
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        let (p, s) = (self.base.pos, self.base.speed);
        Explosion::create(level, ((p.x + s.x) as i32, (p.y + s.y) as i32, self.base.renderer.layer as i32 + 2), ExplosionType::Pepper, 1.0);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Player::FireWeaponPepper()`'s two flames: each is activated (its life drawn), then fired at the angle
/// with its own random spread
pub fn fire_pepper(level: &mut Level, owner: ActorId, initial_pos: (i32, i32, i32), upgrades: u8, gunspot: Vec2, speed: Vec2, angle: f32, facing_left: bool) {
    let mut params = [0u8; 16];
    params[0] = upgrades;
    let details = ActivationDetails { pos: initial_pos, state: 0, ty: EventType::EMPTY, params };
    for sign in [-1.0f32, 1.0] {
        let mut s = PepperShot::default();
        on_activated(&mut s, level, &details);
        let spread = level.rng.next_float_range(-0.2, 0.2);
        s.on_fire(level, owner, gunspot, speed, angle + sign * spread, facing_left);
        level.add_actor(Box::new(s));
    }
}

/// `AnimState::TransitionActivate`
const TRANSITION_ACTIVATE: i32 = 0x4F00_0000;
/// The explosion's end (`TNT`'s transition callback)
const CB_TNT_EXPLODED: u32 = 1;

/// `Weapons::TNT`
#[derive(Default)]
pub struct Tnt {
    pub base: ActorBase,
    pub owner: Option<ActorId>,
    pub time_left: f32,
    pub preexplosion_time: i32,
    pub is_exploded: bool,
    /// `_lightIntensity` (drawing only)
    pub light_intensity: f32,
    /// `_noise`: the bell
    pub noise: Option<crate::sound::SoundId>,
}

impl Actor for Tnt {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.light_intensity > 0.0 {
            lights.push(super::LightEmitter::new(self.base.pos, self.light_intensity, self.light_intensity * 0.6, 5.0, 120.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn is_tnt(&self) -> bool {
        true
    }
    fn shot_owner(&self) -> Option<ActorId> {
        self.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.time_left = 200.0;
        self.preexplosion_time = self.time_left as i32 / 16;
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS | state::COLLIDE_WITH_SOLID_OBJECTS | state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Weapon/TNT");
        anim::set_animation(self, level, 0, false);
        let p = self.base.pos;
        let aabb = Aabb { l: p.x - 34.0, t: p.y - 34.0, r: p.x + 34.0, b: p.y + 34.0 };
        let params = tnt_params();
        if level.tile_map.can_be_destroyed(&aabb, &params) {
            self.time_left = 40.0;
        }
        true
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, _level: &mut Level) -> bool {
        if let Some(t) = other.as_any().downcast_mut::<Tnt>() {
            if t.is_exploded && self.time_left > 35.0 {
                self.time_left = 35.0;
            }
        }
        // ActorBase's: TNT cannot be frozen
        false
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        if self.time_left > 0.0 {
            self.time_left -= time_mult;
            if self.time_left > 35.0 {
                // something that TNT hurts nearby sets it off
                let p = self.base.pos;
                let mut set_off = false;
                level.find_collision_actors_by_radius(Some(self), p.x, p.y, 64.0, |level, me, other| {
                    let Some(other) = other else { return true };
                    if other.can_cause_damage(level, &*me.unwrap()) {
                        set_off = true;
                        return false;
                    }
                    true
                });
                if set_off {
                    self.time_left = 35.0;
                }
            } else if self.time_left < 30.0 {
                let fraction = self.time_left as i32 / 16;
                if self.preexplosion_time != fraction {
                    self.preexplosion_time = fraction;
                    self.base.renderer.scale = (5.0, 5.0);
                    // the bell: headless there is no sound to keep, so it is picked again every time (the
                    // draw stays with sound on too, to keep the level's random numbers the same)
                    let bell = if level.rng.next_bool() { "Bell1" } else { "Bell2" };
                    if self.noise.is_none() {
                        self.noise = level.play_sfx(&self.base, bell, 1.0, 1.0);
                    } else if !level.sound.is_playing(self.noise) {
                        level.sound.send(crate::sound::SoundCmd::Resume, self.noise);
                    }
                }
                let s = self.base.renderer.scale.0 - time_mult * 0.36;
                self.base.renderer.scale = (s, s);
            }
        } else if !self.is_exploded {
            self.is_exploded = true;
            self.light_intensity = 0.8;
            anim::set_transition(self, level, TRANSITION_ACTIVATE, false, Some(CB_TNT_EXPLODED));
            self.base.renderer.scale = (1.0, 1.0);
            level.play_sfx(&self.base, "Explosion", 1.0, 1.0);
            // everything near takes the blast
            let p = self.base.pos;
            level.find_collision_actors_by_radius(Some(self), p.x, p.y, 96.0, |level, me, other| {
                match other {
                    Some(o) => {
                        o.on_handle_collision(me.unwrap(), level);
                    }
                    None => {
                        // the TNT itself (it does not collide with other actors, so it is never found)
                        unreachable!("TNT found itself");
                    }
                }
                true
            });
            let aabb = Aabb { l: p.x - 72.0, t: p.y - 72.0, r: p.x + 72.0, b: p.y + 72.0 };
            let mut params = tnt_params();
            level.tile_map.is_box_empty_mut(&aabb, &mut params, &mut level.rng);
            if params.tiles_destroyed > 0 {
                if let Some(pl) = owner_player(level, self.owner) {
                    pl.add_score(params.tiles_destroyed * 50);
                }
            }
        } else {
            self.light_intensity -= time_mult * 0.02;
            let s = self.base.renderer.scale.0 + time_mult * 0.01;
            self.base.renderer.scale = (s, s);
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn super::World) {
        if id == CB_TNT_EXPLODED {
            let level = world.as_level().expect("TNT outside the level");
            decrease_health(self, level, i32::MAX, None);
        }
    }
}

/// The TNT's tile destruction: special and weapon tiles, through solid ones, strength 8
fn tnt_params() -> TileCollisionParams {
    TileCollisionParams {
        destruct_type: destruct_type::SPECIAL | destruct_type::WEAPON | destruct_type::IGNORE_SOLID_TILES,
        downwards: false,
        used_weapon_type: 6,
        weapon_strength: 8,
        ..Default::default()
    }
}

/// A shot `ty` for `owner` (`OnActivated()` with the upgrades, `OnFire()`, `AddActor()`)
/// `ShieldType` of the shields' shots
pub const SHIELD_FIRE: u8 = 1;
pub const SHIELD_WATER: u8 = 2;
pub const SHIELD_LIGHTNING: u8 = 3;
/// `fire_shot()`'s types for them: `SHIELD_SHOTS + kind`
pub const SHIELD_SHOTS: u8 = 0x10;

/// `Weapons::ShieldFireShot`, `ShieldWaterShot`, `ShieldLightningShot`: what the blaster fires with a shield
pub struct ShieldShot {
    pub base: ActorBase,
    pub shot: Shot,
    pub kind: u8,
    pub gunspot_pos: Vec2,
    pub fired: i32,
    /// the lightning shot's `_noise`
    noise: Option<crate::sound::SoundId>,
}

impl ShieldShot {
    pub fn new(kind: u8) -> Self {
        ShieldShot { base: ActorBase::default(), shot: Shot::default(), kind, gunspot_pos: Vec2::default(), fired: 0, noise: None }
    }

    /// `OnFire(owner, gunspotPos, speed, angle, isFacingLeft)` (the water shot's angle wavers)
    pub fn on_fire(&mut self, level: &mut Level, owner: ActorId, gunspot_pos: Vec2, speed: Vec2, angle: f32, facing_left: bool) {
        self.shot.owner = Some(owner);
        self.base.set(state::IS_FACING_LEFT, facing_left);
        self.gunspot_pos = gunspot_pos;
        let (angle, base_speed) = match self.kind {
            SHIELD_FIRE => (angle, 8.0),
            SHIELD_WATER => (angle + level.rng.next_float_range(-0.2, 0.2), 7.0),
            _ => (angle, 7.0),
        };
        self.base.speed = straight_speed(speed, angle, facing_left, base_speed);
        // (the alpha is drawing only)
        self.base.renderer.rotation = angle;
        if self.kind == SHIELD_FIRE {
            self.base.renderer.draw_enabled = false;
        }
        match self.kind {
            SHIELD_FIRE => {
                level.play_sfx(&self.base, "Fire", 0.8, 1.0);
            }
            SHIELD_WATER => {
                level.play_sfx(&self.base, "Fire", 1.0, 1.0);
            }
            _ => self.noise = level.play_sfx(&self.base, "Fire", 0.5, 6.0),
        }
    }
}

impl Actor for ShieldShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        if self.fired >= 2 {
            if self.kind == SHIELD_FIRE {
                lights.push(super::LightEmitter::new(self.base.pos, 0.8, 0.6, 0.0, 50.0));
            } else if self.kind == SHIELD_LIGHTNING {
                lights.push(super::LightEmitter::new(self.base.pos, 0.2, 0.2, 5.0, 40.0));
            }
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(if self.kind == SHIELD_FIRE { 5 } else { 0 })
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.renderer.blend = super::anim::BLEND_ADDITIVE;
        shot_on_activated(&mut self.base);
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::APPLY_GRAVITATION, false);
        let (path, time_left, strength) = match self.kind {
            SHIELD_FIRE => ("Weapon/ShieldFire", 30.0, 1),
            SHIELD_WATER => ("Weapon/ShieldWater", 35.0, 2),
            _ => ("Weapon/ShieldLightning", 30.0, 2),
        };
        self.base.metadata = level.request_metadata(path);
        self.shot.time_left = time_left;
        self.shot.strength = strength;
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let n = Shot::substeps(&self.base, time_mult);
        let mut params = TileCollisionParams { destruct_type: destruct_type::WEAPON, downwards: false, used_weapon_type: 0, weapon_strength: self.shot.strength, ..Default::default() };
        let mut i = 0;
        while i < n && params.weapon_strength > 0 {
            try_movement(self, level, time_mult / n as f32, &mut params);
            i += 1;
        }
        if params.tiles_destroyed > 0 {
            if let Some(p) = owner_player(level, self.shot.owner) {
                p.add_score(params.tiles_destroyed * 50);
            }
        }
        if params.weapon_strength <= 0 {
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        // ShotBase::OnUpdate(), with the clock in the field itself: the water shot's perish reads it
        self.shot.time_left -= time_mult;
        if self.shot.time_left <= 0.0 {
            decrease_health(self, level, i32::MAX, None);
        }
        self.fired += 1;
        if self.fired == 2 {
            self.base.renderer.draw_enabled = true;
            let mut params = TileCollisionParams::default();
            let g = self.gunspot_pos;
            movement::move_instantly(self, level, g, MoveType::AbsoluteForce, &mut params);
        }
        let p = self.base.pos;
        level.sound.send(|id| crate::sound::SoundCmd::Position(id, p), self.noise);
    }

    fn on_destroyed(&mut self, level: &mut Level) {
        level.sound.stop(&mut self.noise);
    }

    fn on_update_hitbox(&mut self) {
        let p = self.base.pos;
        self.base.aabb_inner = Aabb { l: p.x - 3.0, t: p.y - 2.0, r: p.x + 3.0, b: p.y + 4.0 };
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        shot_on_handle_collision(self, other, level)
    }

    fn on_hit_wall(&mut self, world: &mut dyn super::World, _time_mult: f32) {
        let level = world.as_level().expect("a shot outside the level");
        decrease_health(self, level, i32::MAX, None);
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        let (p, s) = (self.base.pos, self.base.speed);
        let at = ((p.x + s.x) as i32, (p.y + s.y) as i32, self.base.renderer.layer as i32 + 2);
        match self.kind {
            SHIELD_FIRE => Explosion::create(level, at, ExplosionType::SmokeGray, 1.0),
            // (the water shot bursts only while it still has time)
            SHIELD_WATER if self.shot.time_left <= 0.0 => {}
            _ => Explosion::create(level, at, ExplosionType::Small, 1.0),
        }
        super::base_on_perish(&mut self.base, level)
    }
}

pub fn fire_shot(level: &mut Level, ty: u8, owner: ActorId, initial_pos: (i32, i32, i32), upgrades: u8, gunspot: Vec2, speed: Vec2, angle: f32, facing_left: bool) -> ActorId {
    let mut params = [0u8; 16];
    params[0] = upgrades;
    let details = ActivationDetails { pos: initial_pos, state: 0, ty: EventType::EMPTY, params };
    let shot: Box<DynActor> = match ty {
        0 => {
            let mut s = BlasterShot::new();
            on_activated(&mut s, level, &details);
            s.on_fire(owner, gunspot, speed, angle, facing_left);
            Box::new(s)
        }
        1 => {
            let mut s = BouncerShot::default();
            on_activated(&mut s, level, &details);
            s.shot.owner = Some(owner);
            s.base.set(state::IS_FACING_LEFT, facing_left);
            s.gunspot_pos = gunspot;
            s.base.speed = straight_speed(speed, angle, facing_left, 10.0);
            s.base.elasticity = 0.9;
            Box::new(s)
        }
        4 => {
            let mut s = RfShot::default();
            on_activated(&mut s, level, &details);
            s.shot.owner = Some(owner);
            s.base.set(state::IS_FACING_LEFT, facing_left);
            s.gunspot_pos = gunspot;
            let base_speed = if s.shot.upgrades & 0x1 != 0 { 6.4 } else { 6.0 };
            s.base.speed = straight_speed(speed, angle, facing_left, base_speed);
            // (the shot collides per pixel, so the rotation matters)
            s.base.renderer.rotation = angle;
            s.base.renderer.draw_enabled = false;
            Box::new(s)
        }
        2 => {
            let mut s = FreezerShot::default();
            on_activated(&mut s, level, &details);
            s.on_fire(owner, gunspot, speed, angle, facing_left);
            Box::new(s)
        }
        3 => {
            let mut s = SeekerShot::default();
            on_activated(&mut s, level, &details);
            s.on_fire(owner, gunspot, speed, angle, facing_left);
            Box::new(s)
        }
        5 => {
            let mut s = ToasterShot::default();
            on_activated(&mut s, level, &details);
            s.on_fire(level, owner, gunspot, speed, angle, facing_left);
            Box::new(s)
        }
        7 => {
            // (one pepper shot, as a script's jjPLAYER::fireBullet() fires it; the player fires two)
            let mut s = PepperShot::default();
            on_activated(&mut s, level, &details);
            s.on_fire(level, owner, gunspot, speed, angle, facing_left);
            Box::new(s)
        }
        8 => {
            let mut s = ElectroShot::default();
            on_activated(&mut s, level, &details);
            s.on_fire(owner, gunspot, speed, angle, facing_left);
            Box::new(s)
        }
        t if (SHIELD_SHOTS + SHIELD_FIRE..=SHIELD_SHOTS + SHIELD_LIGHTNING).contains(&t) => {
            let mut s = ShieldShot::new(t - SHIELD_SHOTS);
            on_activated(&mut s, level, &details);
            s.on_fire(level, owner, gunspot, speed, angle, facing_left);
            Box::new(s)
        }
        _ => unimplemented!("firing weapon {ty}"),
    };
    level.add_actor(shot)
}

/// `Player::FireWeaponTNT()`'s TNT
pub fn place_tnt(level: &mut Level, owner: ActorId, pos: (i32, i32, i32)) {
    let mut t = Tnt::default();
    let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params: [0; 16] };
    on_activated(&mut t, level, &details);
    t.owner = Some(owner);
    level.add_actor(Box::new(t));
}

/// `Thunderbolt::BeamDistance`
const THUNDERBOLT_BEAM_DISTANCE: f32 = 140.0;
/// `Thunderbolt::LightProgressSpeed`
const THUNDERBOLT_LIGHT_PROGRESS_SPEED: f32 = 0.123;
/// `Thunderbolt::InitialShotAnimOffset`
const THUNDERBOLT_INITIAL_SHOT_ANIM_OFFSET: i32 = 3;

/// `Weapons::Thunderbolt`: a beam from the gun to a far point 140 px away that follows the owner's aim
/// and hurts what it touches until it hits an enemy; it ends with its animation
#[derive(Default)]
pub struct Thunderbolt {
    pub base: ActorBase,
    pub shot: Shot,
    hit: bool,
    light_progress: f32,
    far_point: Vec2,
    fired_up: bool,
    /// `_initialShot`: the first bolt of a burst (the muzzle flash; drawing only)
    initial_shot: bool,
    /// `_initialLayer`
    initial_layer: u16,
}

impl Thunderbolt {
    /// `OnFire(owner, gunspotPos, speed, angle, isFacingLeft)`; the owner's `_wasUpPressed` and
    /// `_fireFramesLeft` come along (the owner is running its update)
    fn on_fire(&mut self, level: &mut Level, owner: ActorId, gunspot_pos: Vec2, angle: f32, facing_left: bool, was_up_pressed: bool, fire_frames_left: f32) {
        let angle = angle + level.rng.fast_float_range(-0.16, 0.16);
        let distance = if facing_left { -THUNDERBOLT_BEAM_DISTANCE } else { THUNDERBOLT_BEAM_DISTANCE };
        self.far_point = Vec2::new(gunspot_pos.x + angle.cos() * distance, gunspot_pos.y + angle.sin() * distance);
        self.shot.owner = Some(owner);
        self.base.set(state::IS_FACING_LEFT, facing_left);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, gunspot_pos, MoveType::AbsoluteForce, &mut params);
        self.on_update_hitbox();
        // the flip is drawing only, but drawn
        if level.rng.next_bool() {
            self.base.renderer.flip_y = true;
        }
        self.base.renderer.rotation = angle;
        self.fired_up = was_up_pressed;
        if fire_frames_left <= 0.0 {
            self.initial_shot = true;
            // the first bolt of a burst: the muzzle flash variant, when the metadata has it
            let s = self.base.active_animation().map(|a| a.state).expect("an animation");
            anim::set_animation(self, level, s + THUNDERBOLT_INITIAL_SHOT_ANIM_OFFSET, false);
        }
    }
}

impl Actor for Thunderbolt {
    /// `OnEmitLights()`: `EmitBeamLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        const LIGHT_COUNT: i32 = 4;
        const FLASH_DURATION: f32 = 0.5;
        let (pos, far) = (self.base.pos, self.far_point);
        if self.light_progress < std::f32::consts::PI {
            let intensity = self.light_progress.sin() * 0.2;
            for i in -1..=LIGHT_COUNT {
                let dist = i as f32 / LIGHT_COUNT as f32;
                let p = Vec2::new(pos.x + (far.x - pos.x) * dist, pos.y + (far.y - pos.y) * dist);
                lights.push(super::LightEmitter::new(p, intensity, intensity * (0.1 + (1.0 - dist) * 0.4), 20.0, 100.0));
            }
        }
        if self.initial_shot && self.light_progress < FLASH_DURATION {
            let flash = 1.0 - self.light_progress / FLASH_DURATION;
            lights.push(super::LightEmitter::new(pos, 0.9 * flash, 0.5 * flash, 250.0, 550.0));
            lights.push(super::LightEmitter::new(pos, 0.5 * flash, 0.2 * flash, 200.0, 1200.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        Some(9)
    }
    fn shot_strength(&self) -> Option<i32> {
        Some(self.shot.strength)
    }
    fn shot_data(&mut self) -> Option<&mut Shot> {
        Some(&mut self.shot)
    }
    fn on_ricochet(&mut self, _level: &mut Level) {}
    fn shot_owner(&self) -> Option<ActorId> {
        self.shot.owner
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        shot_on_activated(&mut self.base);
        self.shot.upgrades = details.params[0];
        self.initial_layer = self.base.renderer.layer;
        self.shot.strength = 2;
        self.base.health = i32::MAX;
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Weapon/Thunderbolt");
        let s = if level.rng.next_bool() { 1 } else { 0 };
        anim::set_animation(self, level, s, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        if let Some(oid) = self.shot.owner {
            let mut o = level.take_actor(oid).unwrap_or_else(|| unimplemented!("a thunderbolt whose owner is out of its slot"));
            if let Some(p) = o.as_any().downcast_mut::<super::player::Player>() {
                if self.fired_up != p.was_up_pressed || self.base.has(state::IS_FACING_LEFT) != p.base.has(state::IS_FACING_LEFT) {
                    level.put_actor(oid, o);
                    self.hit = true;
                    self.shot.strength = 0;
                    decrease_health(self, level, i32::MAX, None);
                    return;
                }
                if !self.fired_up {
                    let (_, gun, _) = p.fire_point_and_angle(level);
                    level.put_actor(oid, o);
                    let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                    movement::move_instantly(self, level, gun, MoveType::AbsoluteForce, &mut params);
                    let fw = self.base.renderer.frame_dimensions.0 as f32;
                    self.base.renderer.scale = (1.0 - (gun.x - self.base.pos.x).abs() / fw, 1.0);
                    let prev = self.base.renderer.rotation;
                    let (pos, far) = (self.base.pos, self.far_point);
                    let mut angle = if self.base.has(state::IS_FACING_LEFT) { (pos.y - far.y).atan2(pos.x - far.x) } else { (far.y - pos.y).atan2(far.x - pos.x) };
                    // nCine `lerp(a, b, t)`
                    angle = prev + 0.4 * time_mult * (angle - prev);
                    if (prev - angle).abs() > 0.06 {
                        self.base.renderer.rotation = angle;
                    } else {
                        angle = self.base.renderer.rotation;
                    }
                    let distance = if self.base.has(state::IS_FACING_LEFT) { -THUNDERBOLT_BEAM_DISTANCE } else { THUNDERBOLT_BEAM_DISTANCE };
                    self.far_point = Vec2::new(gun.x + angle.cos() * distance, gun.y + angle.sin() * distance);
                } else {
                    level.put_actor(oid, o);
                }
            } else {
                level.put_actor(oid, o);
            }
        }

        if self.hit {
            self.shot.strength = 0;
        } else if self.shot.strength > 0 {
            let mut params = TileCollisionParams {
                destruct_type: destruct_type::WEAPON | destruct_type::IGNORE_SOLID_TILES,
                downwards: false,
                used_weapon_type: 9,
                weapon_strength: self.shot.strength,
                ..Default::default()
            };
            let aabb = self.base.aabb_inner;
            super::World::is_position_empty(level, self, &aabb, &mut params);
            if params.tiles_destroyed > 0 {
                if let Some(p) = owner_player(level, self.shot.owner) {
                    p.add_score(params.tiles_destroyed * 50);
                }
            }
            if params.weapon_strength <= 0 {
                self.hit = true;
                self.shot.strength = 0;
            }
        }

        self.light_progress += time_mult * THUNDERBOLT_LIGHT_PROGRESS_SPEED;
        self.base.renderer.layer = (self.initial_layer as f32 - self.light_progress * 10.0) as u16;
        if self.light_progress < std::f32::consts::PI {
            // CreateSparks(): the chance is drawn from the game's generator (headless the C++ stops there, having
            // no texture); the spark itself from the debris' own
            if level.rng.fast_float_range(0.0, 1.0) <= 0.16 * time_mult {
                let far = (self.far_point.x, self.far_point.y);
                level.tile_map.create_bolt_spark(&self.base, far);
            }
        }
    }

    fn on_update_hitbox(&mut self) {
        const SIZE: f32 = 10.0;
        let (p, f) = (self.base.pos, self.far_point);
        if f.x != 0.0 && f.y != 0.0 {
            // `AABBf(_pos, _farPoint)`: the two corners, in order
            let mut a = Aabb { l: p.x.min(f.x), t: p.y.min(f.y), r: p.x.max(f.x), b: p.y.max(f.y) };
            a.l -= SIZE;
            a.t -= SIZE;
            a.r += SIZE;
            a.b += SIZE;
            self.base.aabb_inner = a;
        }
    }

    fn on_animation_finished(&mut self, world: &mut dyn super::World) {
        anim::base_on_animation_finished(self, world);
        let level = world.as_level().expect("a thunderbolt outside the level");
        decrease_health(self, level, i32::MAX, None);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, _level: &mut Level) -> bool {
        if other.is_enemy() && other.can_collide_with_shots() {
            self.hit = true;
        }
        false
    }
}

/// `FireWeaponThunderbolt()`'s shot
#[allow(clippy::too_many_arguments)]
pub fn fire_thunderbolt(level: &mut Level, owner: ActorId, initial_pos: (i32, i32, i32), upgrades: u8, gunspot: Vec2, angle: f32, facing_left: bool, was_up_pressed: bool, fire_frames_left: f32) {
    let mut params = [0u8; 16];
    params[0] = upgrades;
    let details = ActivationDetails { pos: initial_pos, state: 0, ty: EventType::EMPTY, params };
    let mut s = Thunderbolt::default();
    on_activated(&mut s, level, &details);
    s.on_fire(level, owner, gunspot, angle, facing_left, was_up_pressed, fire_frames_left);
    level.add_actor(Box::new(s));
}

/// `ToasterShot || ShieldFireShot || Thunderbolt`: what thaws and burns
pub fn is_hot_shot(c: &mut DynActor) -> bool {
    let a = c.as_any();
    a.is::<ToasterShot>() || a.is::<Thunderbolt>() || a.downcast_ref::<ShieldShot>().is_some_and(|s| s.kind == SHIELD_FIRE)
}
