//! The actors (Jazz2/Actors): so far `ActorBase`'s state and its movement (`TryStandardMovement()`,
//! the sub-steps and the slope search in `TryMoveSubstep()`, `TryUnstuck()`, `MoveInstantly()`).
//!
//! The C++ is a class hierarchy with virtual callbacks; here an actor is a type implementing [`Actor`],
//! which hands out its [`ActorBase`] and overrides the callbacks it needs. What the C++ asks the level
//! handler (gravity, water level, `IsPositionEmpty()`) comes through [`World`].
//!
//! Floating point follows the C++ operation for operation, so the results are bit-identical: `std::max`
//! and `std::min` keep their argument order (they differ from `f32::max` for signed zeros), `std::clamp`
//! is [`clamp`].

pub mod anim;
pub mod checkpoint;
pub mod collectible;
pub mod environment;
pub mod gem_giant;
pub mod solid;
pub mod explosion;
pub mod movement;
pub mod bridge;
pub mod enemies;
pub mod bosses;
pub mod moving_platform;
pub mod lighting;
pub mod pole;
pub mod bumper;
pub mod corpse;
pub mod spring;
pub mod weapons;
pub mod jj1shot;
pub mod player;
pub mod puppet;

use crate::content::metadata::Metadata;
use crate::random::RandomGenerator;
use crate::tiles::{Aabb, TileCollisionParams};
use std::rc::Rc;

/// `ActorState` bits
pub mod state {
    pub const IS_CREATED_FROM_EVENT_MAP: u32 = 0x01;
    pub const IS_FROM_GENERATOR: u32 = 0x02;
    pub const ILLUMINATED: u32 = 0x04;
    pub const ASYNC: u32 = 0x08;
    pub const INITIALIZED: u32 = 0x0100;
    pub const IS_INVULNERABLE: u32 = 0x0200;
    pub const CAN_JUMP: u32 = 0x0400;
    pub const CAN_BE_FROZEN: u32 = 0x0800;
    pub const IS_FACING_LEFT: u32 = 0x1000;
    pub const PRESERVE_ON_ROLLBACK: u32 = 0x4000;
    pub const COLLIDE_WITH_TILESET: u32 = 0x10000;
    pub const COLLIDE_WITH_OTHER_ACTORS: u32 = 0x20000;
    pub const COLLIDE_WITH_SOLID_OBJECTS: u32 = 0x40000;
    pub const FORCE_DISABLE_COLLISIONS: u32 = 0x80000;
    pub const IS_DIRTY: u32 = 0x100000;
    pub const IS_DESTROYED: u32 = 0x200000;
    pub const APPLY_GRAVITATION: u32 = 0x400000;
    pub const IS_SOLID_OBJECT: u32 = 0x800000;
    pub const SKIP_PER_PIXEL_COLLISIONS: u32 = 0x1000000;
    pub const COLLIDE_WITH_TILESET_REDUCED: u32 = 0x2000000;
    pub const COLLIDE_WITH_SOLID_OBJECTS_BELOW: u32 = 0x4000000;
    pub const EXCLUDE_SIMILAR: u32 = 0x8000000;
}

/// `LightEmitter`: a light an actor gives off this frame (drawing only; see [`Actor::emit_lights`])
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LightEmitter {
    pub pos: Vec2,
    pub intensity: f32,
    pub brightness: f32,
    pub radius_near: f32,
    pub radius_far: f32,
}

impl LightEmitter {
    pub fn new(pos: Vec2, intensity: f32, brightness: f32, radius_near: f32, radius_far: f32) -> Self {
        LightEmitter { pos, intensity, brightness, radius_near, radius_far }
    }
}

/// `Vector2f`
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Vec2 { x, y }
    }
}

impl Aabb {
    /// `AABBf + Vector2f`
    pub fn offset(&self, d: Vec2) -> Aabb {
        Aabb { l: self.l + d.x, t: self.t + d.y, r: self.r + d.x, b: self.b + d.y }
    }
}

/// `std::max(a, b)`: `a` unless `a < b`
#[inline]
pub fn cmax(a: f32, b: f32) -> f32 {
    if a < b { b } else { a }
}

/// `std::min(a, b)`: `a` unless `b < a`
#[inline]
pub fn cmin(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

/// `std::clamp(v, lo, hi)` as libstdc++ has it, `std::min(std::max(v, lo), hi)`: for an inverted range
/// (`hi < lo`, an upside-down hitbox) that is `hi`, where the textbook form gives `lo`
#[inline]
pub fn clamp(v: f32, lo: f32, hi: f32) -> f32 {
    cmin(cmax(v, lo), hi)
}

/// The data members of `ActorBase` the ported code uses
#[derive(Clone, Debug)]
pub struct ActorBase {
    pub state: u32,
    pub pos: Vec2,
    pub frame_start_pos: Vec2,
    pub speed: Vec2,
    pub external_force: Vec2,
    pub internal_force_y: f32,
    pub elasticity: f32,
    pub friction: f32,
    pub max_rise_speed: f32,
    pub vertical_speed_limit: f32,
    pub horizontal_speed_limit: f32,
    pub max_applied_speed_x: f32,
    pub landing_tolerance: f32,
    pub unstuck_cooldown: f32,
    pub frozen_time_left: f32,
    pub max_health: i32,
    pub health: i32,
    /// `AABBInner`: the hitbox the movement collides with
    pub aabb_inner: Aabb,
    /// `AABB`: the bounds the collision tree knows the actor by
    pub aabb: Aabb,
    /// `_metadata`
    pub metadata: Option<Rc<Metadata>>,
    /// `_currentAnimation` / `_currentTransition`: indices into the metadata's animations
    pub current_animation: Option<usize>,
    pub current_transition: Option<usize>,
    /// the metadata `current_transition` indexes when it isn't `metadata`: a player that morphed during a transition
    /// the new character does not have keeps playing it out of the old character's animations, as the C++ does
    pub transition_metadata: Option<Rc<Metadata>>,
    pub current_transition_cancellable: bool,
    /// `_currentTransitionCallback`: an id the actor's [`Actor::on_transition_callback`] knows
    pub current_transition_callback: Option<u32>,
    /// The game-logic half of `ActorRenderer` (the animation clock and frame)
    pub renderer: anim::AnimRenderer,
    /// The actor's slot in the level ([`crate::level::NO_ACTOR`] until it is added)
    pub id: crate::level::ActorId,
    /// `_collisionProxyID`
    pub collision_proxy_id: i32,
    /// `_originTile`
    pub origin_tile: (i32, i32),
    /// `_spawnFrames`: the level's elapsed frames when the actor was activated
    pub spawn_frames: f32,
}

impl Default for ActorBase {
    /// The constructor's initial values
    fn default() -> Self {
        let zero = Aabb { l: 0.0, t: 0.0, r: 0.0, b: 0.0 };
        ActorBase {
            state: 0,
            pos: Vec2::default(),
            frame_start_pos: Vec2::default(),
            speed: Vec2::default(),
            external_force: Vec2::default(),
            internal_force_y: 0.0,
            elasticity: 0.0,
            friction: 1.5,
            max_rise_speed: 0.0,
            vertical_speed_limit: 16.0,
            horizontal_speed_limit: 16.0,
            max_applied_speed_x: 0.0,
            landing_tolerance: 0.0,
            unstuck_cooldown: 0.0,
            frozen_time_left: 0.0,
            max_health: 1,
            health: 1,
            aabb_inner: zero,
            aabb: zero,
            metadata: None,
            current_animation: None,
            current_transition: None,
            transition_metadata: None,
            current_transition_cancellable: false,
            current_transition_callback: None,
            renderer: anim::AnimRenderer::default(),
            id: crate::level::NO_ACTOR,
            collision_proxy_id: crate::collisions::NULL_NODE,
            origin_tile: (0, 0),
            spawn_frames: 0.0,
        }
    }
}

impl ActorBase {
    /// (id, position, AABB, state): what a query needs of an actor out of its slot
    pub fn clone_view(&self) -> (crate::level::ActorId, Vec2, crate::tiles::Aabb, u32) {
        (self.id, self.pos, self.aabb, self.state)
    }

    /// `GetState(flags)`: all of them set
    #[inline]
    pub fn has(&self, flags: u32) -> bool {
        self.state & flags == flags
    }

    /// `SetState(flag, value)`
    #[inline]
    pub fn set(&mut self, flags: u32, value: bool) {
        if value {
            self.state |= flags;
        } else {
            self.state &= !flags;
        }
    }

    /// `ResetPathTracking()`
    pub fn reset_path_tracking(&mut self) {
        self.frame_start_pos = self.pos;
    }
}

/// What an actor asks the level (`ILevelHandler`)
pub trait World {
    fn gravity(&self) -> f32;
    fn water_level(&self) -> f32;
    /// `IsReforged()`
    fn is_reforged(&self) -> bool {
        true
    }
    /// `IsPositionEmpty(self, aabb, params)`: `actor` is the one asking (it is not in the level's slots
    /// while it moves, and its collision handler may be called with a solid object)
    fn is_position_empty(&mut self, actor: &mut DynActor, aabb: &Aabb, params: &mut TileCollisionParams) -> bool;
    /// The game's `Random()`
    fn rng(&mut self) -> &mut RandomGenerator {
        unimplemented!("this world has no random generator")
    }
    /// The level itself, where the world is one (actor callbacks that reach further than the movement)
    fn as_level(&mut self) -> Option<&mut crate::level::Level> {
        None
    }
}

/// A world that is only a random generator (the animation dumps: nothing there moves)
pub struct RngWorld<'a>(pub &'a mut RandomGenerator);

impl World for RngWorld<'_> {
    fn gravity(&self) -> f32 {
        unreachable!()
    }
    fn water_level(&self) -> f32 {
        unreachable!()
    }
    fn is_position_empty(&mut self, _: &mut DynActor, _: &Aabb, _: &mut TileCollisionParams) -> bool {
        unreachable!()
    }
    fn rng(&mut self) -> &mut RandomGenerator {
        self.0
    }
}

/// An actor as a trait object (actors own their data, so the object is `'static`)
pub type DynActor = dyn Actor + 'static;

/// `self` as a trait object, for the default methods of [`Actor`] (implemented for every actor type)
pub trait AsDyn {
    fn as_dyn(&mut self) -> &mut DynActor;
    /// For `runtime_cast<T>()` on a concrete actor type
    fn as_any(&mut self) -> &mut dyn std::any::Any;
    /// Read-only [`AsDyn::as_any`]
    fn as_any_ref(&self) -> &dyn std::any::Any;
}

impl<T: Actor + 'static> AsDyn for T {
    fn as_dyn(&mut self) -> &mut DynActor {
        self
    }
    fn as_any(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn as_any_ref(&self) -> &dyn std::any::Any {
        self
    }
}

/// An actor: its `ActorBase` and its virtual callbacks
pub trait Actor: AsDyn {
    fn base(&self) -> &ActorBase;
    fn base_mut(&mut self) -> &mut ActorBase;
    fn on_hit_floor(&mut self, _world: &mut dyn World, _time_mult: f32) {}
    fn on_hit_ceiling(&mut self, _world: &mut dyn World, _time_mult: f32) {}
    fn on_hit_wall(&mut self, _world: &mut dyn World, _time_mult: f32) {}
    /// `GetGravityModifier()`
    fn gravity_modifier(&self, _world: &dyn World, base_gravity: f32, _is_rising: bool) -> f32 {
        base_gravity
    }
    /// `OnAnimationStarted()`
    fn on_animation_started(&mut self) {}
    /// `OnAnimationFinished()`: ends a transition by default
    fn on_animation_finished(&mut self, world: &mut dyn World) {
        anim::base_on_animation_finished(self, world);
    }
    /// A transition callback (`SetTransition(state, cancellable, callback)`) by the id it was given
    fn on_transition_callback(&mut self, _id: u32, _world: &mut dyn World) {}
    /// `OnUpdateHitbox()`: the metadata's bounding box by default
    fn on_update_hitbox(&mut self) {
        let a = self.base_mut();
        if let Some(bb) = a.metadata.as_ref().map(|m| m.bounding_box) {
            a.update_hitbox(bb.0, bb.1);
        }
    }
    /// `OnUpdate()`: the standard movement, the hitbox and the frozen state by default
    fn on_update(&mut self, level: &mut crate::level::Level, time_mult: f32) {
        base_on_update(self.as_dyn(), level, time_mult);
    }
    /// `OnHandleCollision(other)`: `true` when handled (the other side is then not asked)
    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut crate::level::Level) -> bool {
        base_on_handle_collision(self.as_dyn(), other, level)
    }
    /// `OnTriggeredEvent(eventType, eventParams)`, from `LevelHandler::BroadcastTriggeredEvent()`
    fn on_triggered_event(&mut self, _level: &mut crate::level::Level, _ty: crate::event_type::EventType, _params: &[u8]) {}
    /// `OnTileDeactivated()`: whether the actor goes away when no player is near its origin tile
    fn on_tile_deactivated(&mut self, _level: &mut crate::level::Level) -> bool {
        true
    }
    /// `runtime_cast<SolidObjectBase>(this)->IsOneWay`, `None` for anything but a solid object
    fn solid_one_way(&self) -> Option<bool> {
        None
    }
    /// Whether players may be carried by it, so its destruction cancels that (`~SolidObjectBase()`, `~Bridge()`)
    fn carries_players(&self) -> bool {
        self.solid_one_way().is_some()
    }
    /// `runtime_cast<SolidObjectBase>(this)->Push(left, timeMult)`, `None` for anything but a solid object
    fn solid_push(&mut self, _level: &mut crate::level::Level, _left: bool, _time_mult: f32) -> Option<f32> {
        None
    }
    /// The carrying half of a solid object's update, left by its `on_update` (see [`solid`])
    fn take_carry_update(&mut self) -> Option<solid::CarryUpdate> {
        None
    }
    /// `runtime_cast<Enemies::EnemyBase>(this)`
    fn is_enemy(&self) -> bool {
        false
    }
    /// `OnEmitLights(lights)`: the lights this actor gives off (drawing only)
    fn emit_lights(&self, _lights: &mut Vec<LightEmitter>) {}
    /// `OnEmitRemotedLights()`: the lights an online server describes to its clients
    fn emit_remoted_lights(&self, lights: &mut Vec<LightEmitter>) {
        self.emit_lights(lights);
    }
    /// `IsIlluminatedStateRemoted()`: clients make the `Illuminated` swarm themselves
    fn illuminated_state_remoted(&self) -> bool {
        false
    }
    /// Extended: `EnemyBase`'s data members, for an enemy (the deflect-projectiles game mode reads them)
    fn enemy_data(&mut self) -> Option<&mut enemies::Enemy> {
        None
    }
    /// Extended: `EnemyBase::IsDeflectable()`: a projectile a player's special move can knock back
    fn is_deflectable(&self) -> bool {
        false
    }
    /// Extended: `EnemyBase::Deflect(by)`: knocked back, away from the player at `by_x`; it stops hurting
    /// players and hits the next enemy
    fn deflect(&mut self, level: &mut crate::level::Level, by: crate::level::ActorId, by_x: f32) {
        if let Some(e) = self.enemy_data() {
            e.deflected_by = Some(by);
            e.can_hurt_player = false;
        }
        enemies::deflect_motion(self.base_mut(), level, by_x);
    }
    /// `ShotBase::GetStrength()`, for a shot
    fn shot_strength(&self) -> Option<i32> {
        None
    }
    /// Extended: a JJ1 ammo mode bullet's JJ1 sprite, which the front end draws instead when it has the JJ1 files
    fn jj1_sprite(&self) -> Option<u8> {
        None
    }
    /// `ShotBase::GetWeaponType()`, for a shot (`WeaponType` as a number; `None` is `Unknown`)
    fn shot_weapon(&self) -> Option<u8> {
        None
    }
    /// `ShotBase::GetOwner()`, for a shot
    /// `ShotBase`'s data members, for a shot
    fn shot_data(&mut self) -> Option<&mut weapons::Shot> {
        None
    }
    /// `ShotBase::OnRicochet()` (a shot only)
    fn on_ricochet(&mut self, _level: &mut crate::level::Level) {
        unreachable!("a ricochet of something that is not a shot")
    }
    fn shot_owner(&self) -> Option<crate::level::ActorId> {
        None
    }
    /// Whether this is a `Weapons::TNT`
    fn is_tnt(&self) -> bool {
        false
    }
    /// Whether this is a `Solid::PushableBox`
    fn is_pushable_box(&self) -> bool {
        false
    }
    /// `GetIceShrapnelScale()`
    fn ice_shrapnel_scale(&self) -> f32 {
        1.0
    }
    /// `CanCauseDamage(collider)`: whether this actor sets off TNT nearby (`collider` is the TNT)
    fn can_cause_damage(&self, _level: &crate::level::Level, _collider: &DynActor) -> bool {
        false
    }
    /// `EnemyBase::CanCollideWithShots` (an enemy only)
    fn can_collide_with_shots(&self) -> bool {
        false
    }
    /// The destructor's work, when the last reference goes (the actor has left its slot)
    fn on_destroyed(&mut self, _level: &mut crate::level::Level) {}
    /// `runtime_cast<Bosses::BossBase>(this)`
    fn is_boss(&self) -> bool {
        false
    }
    /// `BossBase::OnActivatedBoss()` (a boss only)
    fn on_activated_boss(&mut self, _level: &mut crate::level::Level) -> bool {
        unreachable!("OnActivatedBoss() of something that is not a boss")
    }
    /// `BossBase::OnPlayerDied()` (the active boss only): whether it stops being the active boss
    fn on_player_died(&mut self, _level: &mut crate::level::Level) -> bool {
        unimplemented!("OnPlayerDied() of this boss")
    }
    /// `EnemyBase::CanHurtPlayer()` (an enemy only)
    fn can_hurt_player(&self) -> bool {
        false
    }
    /// `LevelScriptLoader::IsScriptObject(this)`
    fn is_script_object(&self) -> bool {
        false
    }
    /// `OnActivatedAsync()`: the actor's own set-up; `false` when it failed (the actor is added anyway)
    fn on_activated_async(&mut self, _level: &mut crate::level::Level, _details: &ActivationDetails) -> bool {
        false
    }
    /// `OnPerish(collider)`: the event tile is used up and the actor goes by default
    fn on_perish(&mut self, level: &mut crate::level::Level, _collider: Option<&mut DynActor>) -> bool {
        base_on_perish(self.base_mut(), level)
    }
    /// `OnHealthChanged(collider)`
    fn on_health_changed(&mut self, _level: &mut crate::level::Level, _collider: Option<&mut DynActor>) {}
    /// `GetHealth()`
    fn health(&self) -> i32 {
        self.base().health
    }
}

/// `ActorActivationDetails`
#[derive(Clone, Copy, Debug)]
pub struct ActivationDetails {
    /// x, y and the layer
    pub pos: (i32, i32, i32),
    pub state: u32,
    pub ty: crate::event_type::EventType,
    pub params: [u8; 16],
}

/// `ActorBase::OnActivated()`
pub fn on_activated(actor: &mut DynActor, level: &mut crate::level::Level, details: &ActivationDetails) -> bool {
    let a = actor.base_mut();
    a.state |= details.state | state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION;
    a.pos = Vec2::new(details.pos.0 as f32, details.pos.1 as f32);
    a.frame_start_pos = a.pos;
    a.origin_tile = (details.pos.0 / 32, details.pos.1 / 32);
    a.spawn_frames = level.elapsed_frames;
    a.renderer.layer = details.pos.2 as u16;
    let success = actor.on_activated_async(level, details);
    actor.base_mut().reset_path_tracking();
    actor.on_update_hitbox();
    actor.base_mut().state |= state::INITIALIZED;
    success
}

/// `ActorBase::OnPerish()`
pub fn base_on_perish(a: &mut ActorBase, level: &mut crate::level::Level) -> bool {
    if a.has(state::IS_CREATED_FROM_EVENT_MAP) {
        let (x, y) = a.origin_tile;
        level.handle_event_consumed(x, y);
        level.deactivate(x, y);
        level.events.store_tile_event(x, y, crate::event_type::EventType::EMPTY, 0, None);
    }
    a.state |= state::IS_DESTROYED | state::SKIP_PER_PIXEL_COLLISIONS;
    true
}

/// `DecreaseHealth(amount, collider)`
pub fn decrease_health(actor: &mut DynActor, level: &mut crate::level::Level, amount: i32, collider: Option<&mut DynActor>) {
    if amount == 0 {
        return;
    }
    let a = actor.base_mut();
    if amount > a.health {
        a.health = 0;
    } else {
        a.health -= amount;
    }
    if a.health <= 0 {
        actor.on_perish(level, collider);
    } else {
        actor.on_health_changed(level, collider);
    }
}

/// `ActorBase::OnUpdate()`
pub fn base_on_update(actor: &mut DynActor, level: &mut crate::level::Level, time_mult: f32) {
    let mut params = TileCollisionParams { downwards: actor.base().speed.y >= 0.0, ..Default::default() };
    movement::try_standard_movement(actor, level, time_mult, &mut params);
    actor.on_update_hitbox();
    update_frozen_state(actor, level, time_mult);
}

/// `ActorBase::OnHandleCollision(other)`: what can be frozen reacts to freezing and fire
pub fn base_on_handle_collision(actor: &mut DynActor, other: &mut DynActor, level: &mut crate::level::Level) -> bool {
    if actor.base().has(state::CAN_BE_FROZEN) {
        handle_frozen_state_change(actor, other, level);
    }
    false
}

/// `HandleFrozenStateChange(shot)`: a freezer shot (not its owner's own) freezes it, fire thaws it at once
/// (a toaster, fire shield or thunderbolt shot)
pub fn handle_frozen_state_change(actor: &mut DynActor, shot: &mut DynActor, level: &mut crate::level::Level) {
    if let Some(f) = shot.as_any().downcast_mut::<weapons::FreezerShot>() {
        if f.shot.owner != Some(actor.base().id) {
            let d = f.frozen_duration();
            let a = actor.base_mut();
            a.frozen_time_left = d;
            a.renderer.anim_paused = true;
            decrease_health(shot, level, i32::MAX, None);
        }
    } else if weapons::is_hot_shot(shot) {
        let a = actor.base_mut();
        a.frozen_time_left = cmin(1.0, a.frozen_time_left);
    }
}

/// `UpdateFrozenState()`
pub fn update_frozen_state(actor: &mut DynActor, level: &mut crate::level::Level, time_mult: f32) {
    let scale = actor.ice_shrapnel_scale();
    let a = actor.base_mut();
    if a.frozen_time_left > 0.0 {
        a.frozen_time_left -= time_mult;
        if a.frozen_time_left > 0.0 {
            a.renderer.renderer_type = anim::RENDERER_FROZEN_MASK;
        } else {
            a.renderer.anim_paused = false;
            a.renderer.renderer_type = anim::RENDERER_DEFAULT;
            // the ice breaks: ten shrapnels and a white smoke
            let (x, y, l) = (a.pos.x as i32, a.pos.y as i32, a.renderer.layer as i32);
            for _ in 0..10 {
                explosion::Explosion::create(level, (x, y, l + 10), explosion::ExplosionType::IceShrapnel, scale);
            }
            explosion::Explosion::create(level, (x, y, l + 90), explosion::ExplosionType::SmokeWhite, scale);
            let pos = a.pos;
            level.play_common_sfx("IceBreak", pos, 1.0, 1.0);
        }
    }
}

/// `HasCrossedOver(other)`: whether this frame's path went through the other's hitbox (fast movers)
pub fn has_crossed_over(a: &ActorBase, other: &ActorBase) -> bool {
    let delta = Vec2::new(a.pos.x - a.frame_start_pos.x, a.pos.y - a.frame_start_pos.y);
    if cmax(delta.x.abs(), delta.y.abs()) <= movement::MAX_MOVEMENT_STEP {
        return false;
    }
    let ext = Vec2::new((a.aabb_inner.r - a.aabb_inner.l) / 2.0, (a.aabb_inner.b - a.aabb_inner.t) / 2.0);
    let o = &other.aabb_inner;
    let (el, et, er, eb) = (o.l - ext.x, o.t - ext.y, o.r + ext.x, o.b + ext.y);
    let end = Vec2::new((a.aabb_inner.l + a.aabb_inner.r) / 2.0, (a.aabb_inner.t + a.aabb_inner.b) / 2.0);
    let start = Vec2::new(end.x - delta.x, end.y - delta.y);
    let mut t_min = 0.0f32;
    let mut t_max = 1.0f32;
    if delta.x == 0.0 {
        if start.x < el || start.x > er {
            return false;
        }
    } else {
        let t1 = (el - start.x) / delta.x;
        let t2 = (er - start.x) / delta.x;
        t_min = cmax(t_min, cmin(t1, t2));
        t_max = cmin(t_max, cmax(t1, t2));
    }
    if delta.y == 0.0 {
        if start.y < et || start.y > eb {
            return false;
        }
    } else {
        let t1 = (et - start.y) / delta.y;
        let t2 = (eb - start.y) / delta.y;
        t_min = cmax(t_min, cmin(t1, t2));
        t_max = cmin(t_max, cmax(t1, t2));
    }
    t_min <= t_max
}

/// A level answering `IsPositionEmpty()` from its tile map alone (no solid objects yet)
pub struct TileWorld<'a> {
    pub tile_map: &'a crate::tiles::TileMap,
    pub gravity: f32,
    pub water_level: f32,
}

impl World for TileWorld<'_> {
    fn gravity(&self) -> f32 {
        self.gravity
    }
    fn water_level(&self) -> f32 {
        self.water_level
    }
    fn is_position_empty(&mut self, actor: &mut DynActor, aabb: &Aabb, params: &mut TileCollisionParams) -> bool {
        is_position_empty_tiles(self.tile_map, actor.base(), aabb, params)
    }
}

/// The tile half of `LevelHandler::IsPositionEmpty()`
pub fn is_position_empty_tiles(tm: &crate::tiles::TileMap, actor: &ActorBase, aabb: &Aabb, params: &mut TileCollisionParams) -> bool {
    if actor.has(state::COLLIDE_WITH_TILESET) {
        if actor.has(state::COLLIDE_WITH_TILESET_REDUCED) && aabb.b - aabb.t >= 20.0 {
            // Taller than 20 px: the bottom, and the top only when not going down
            let mut top = *aabb;
            top.b = top.t + 6.0;
            let mut bottom = *aabb;
            bottom.t = bottom.b - cmax(14.0, (aabb.b - aabb.t) - 10.0);
            if !tm.is_box_empty(&bottom, params) {
                return false;
            }
            if !params.downwards {
                params.downwards = false;
                if !tm.is_box_empty(&top, params) {
                    return false;
                }
            }
        } else if !tm.is_box_empty(aabb, params) {
            return false;
        }
    }
    true
}

/// [`is_position_empty_tiles`] with the destructive tile query (`TileMap::IsTileEmpty()`), as the level runs it
pub fn is_position_empty_tiles_mut(
    tm: &mut crate::tiles::TileMap,
    actor: &ActorBase,
    aabb: &Aabb,
    params: &mut TileCollisionParams,
    rng: &mut RandomGenerator,
) -> bool {
    if actor.has(state::COLLIDE_WITH_TILESET) {
        if actor.has(state::COLLIDE_WITH_TILESET_REDUCED) && aabb.b - aabb.t >= 20.0 {
            let mut top = *aabb;
            top.b = top.t + 6.0;
            let mut bottom = *aabb;
            bottom.t = bottom.b - cmax(14.0, (aabb.b - aabb.t) - 10.0);
            if !tm.is_box_empty_mut(&bottom, params, rng) {
                return false;
            }
            if !params.downwards {
                params.downwards = false;
                if !tm.is_box_empty_mut(&top, params, rng) {
                    return false;
                }
            }
        } else if !tm.is_box_empty_mut(aabb, params, rng) {
            return false;
        }
    }
    true
}

/// A C++ `(std::int32_t)f` on x86 (`cvttss2si`): out of range and NaN give `i32::MIN`, where Rust's `as`
/// saturates
pub(crate) fn x86_i32(f: f32) -> i32 {
    if f >= -2147483648.0 && f < 2147483648.0 {
        f as i32
    } else {
        i32::MIN
    }
}

/// `sinApprox()` is `sinf()` on x86-64
pub(crate) fn sin_approx(x: f32) -> f32 {
    x.sin()
}

/// `cosApprox(x)` is `sinApprox(x + fPiOver2)`
pub(crate) fn cos_approx(x: f32) -> f32 {
    sin_approx(x + std::f32::consts::FRAC_PI_2)
}

/// `EventSpawner::SpawnEvent()`'s table for the ported actor types: creates and activates the actor (the level
/// adds it). Panics for a type not ported yet, so a run never quietly differs from the C++.
/// The event types `EventSpawner::RegisterKnownSpawnables()` registers (by name); any other type spawns nothing
const SPAWNABLE: &[&str] = &[
    "AirboardGenerator",
    "Ammo",
    "AreaAmbientBubbles",
    "AreaAmbientSound",
    "Barrel",
    "BarrelAmmo",
    "BarrelGem",
    "BirdCage",
    "Bomb",
    "BossBilsy",
    "BossBolly",
    "BossBubba",
    "BossDevan",
    "BossDevanRemote",
    "BossQueen",
    "BossRobot",
    "BossTurtleTough",
    "BossTweedle",
    "BossUterus",
    "Bridge",
    "Carrot",
    "CarrotFly",
    "CarrotInvincible",
    "Checkpoint",
    "Coin",
    "Copter",
    "Crate",
    "CrateAmmo",
    "CrateGem",
    "EnemyBat",
    "EnemyBee",
    "EnemyBeeSwarm",
    "EnemyCaterpillar",
    "EnemyCrab",
    "EnemyDemon",
    "EnemyDoggy",
    "EnemyDragon",
    "EnemyDragonfly",
    "EnemyFatChick",
    "EnemyFencer",
    "EnemyFish",
    "EnemyHelmut",
    "EnemyLabRat",
    "EnemyLizard",
    "EnemyLizardFloat",
    "EnemyMadderHatter",
    "EnemyMonkey",
    "EnemyRapier",
    "EnemyRaven",
    "EnemySkeleton",
    "EnemySparks",
    "EnemySucker",
    "EnemySuckerFloat",
    "EnemyTurtle",
    "EnemyTurtleTough",
    "EnemyTurtleTube",
    "EnemyWitch",
    "Eva",
    "FastFire",
    "Food",
    "Gem",
    "GemGiant",
    "GemRing",
    "LightFlicker",
    "LightIlluminate",
    "LightPulse",
    "LightSteady",
    "Moth",
    "MovingPlatform",
    "OneUp",
    "PinballBumper",
    "PinballPaddle",
    "Pole",
    "PowerUpMorph",
    "PowerUpShield",
    "PowerUpWeapon",
    "PushableBox",
    "RollingRock",
    "SignEOL",
    "SpikeBall",
    "Spring",
    "SteamNote",
    "Stopwatch",
    "SwingingVine",
    "TriggerCrate",
    "TurtleShell",
    "WarpCoinBonus",
];

/// Whether `EventSpawner` has an actor for this type (`_spawnableEvents`)
pub fn is_spawnable(ty: crate::event_type::EventType) -> bool {
    ty.name().is_some_and(|n| SPAWNABLE.contains(&n))
}

pub fn create_event_actor(level: &mut crate::level::Level, details: &ActivationDetails) -> Option<Box<DynActor>> {
    if !is_spawnable(details.ty) {
        return None;
    }
    // an event whose JJ2 object preset the level script gave a behavior spawns as a script object
    if details.state & (state::IS_CREATED_FROM_EVENT_MAP | state::IS_FROM_GENERATOR) != 0 {
        if let Some(a) = level.spawn_preset_override(details) {
            return Some(a);
        }
    }
    if let Some(kind) = collectible::Collectible::for_event(details.ty, &details.params) {
        let mut c = collectible::Collectible::new(kind);
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if let Some(mut c) = lighting::Light::for_event(details.ty) {
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::STEAM_NOTE {
        let mut c = environment::SteamNote::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::MOTH {
        let mut c = environment::Moth::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::SPIKE_BALL {
        let mut c = bumper::SpikeBall::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::PINBALL_BUMPER {
        let mut c = bumper::PinballBumper::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::POLE {
        let mut c = pole::Pole::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::CRATE_AMMO {
        let mut c = solid::AmmoCrate::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::SIGN_EOL {
        let mut c = environment::EndOfLevel::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::AIRBOARD_GENERATOR {
        let mut c = environment::AirboardGenerator::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::GEM_GIANT {
        let mut c = gem_giant::GemGiant::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::SWINGING_VINE {
        let mut c = environment::SwingingVine::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::EVA {
        let mut c = environment::Eva::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::AREA_AMBIENT_SOUND || details.ty == crate::event_type::EventType::AREA_AMBIENT_BUBBLES {
        let mut c = if details.ty == crate::event_type::EventType::AREA_AMBIENT_SOUND { environment::Ambient::sound() } else { environment::Ambient::bubbles() };
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOSS_TURTLE_TOUGH {
        let mut c = bosses::TurtleBoss::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOSS_ROBOT {
        let mut c = bosses::Robot::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOSS_DEVAN_REMOTE {
        let mut c = bosses::DevanRemote::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOSS_QUEEN {
        let mut c = bosses::Queen::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOSS_UTERUS {
        let mut c = bosses::Uterus::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOSS_BUBBA {
        let mut c = bosses::Bubba::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOSS_BOLLY {
        let mut c = bosses::Bolly::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOSS_DEVAN {
        let mut c = bosses::Devan::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOSS_BILSY {
        let mut c = bosses::Bilsy::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::PINBALL_PADDLE {
        let mut c = bumper::PinballPaddle::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ROLLING_ROCK {
        let mut c = enemies::RollingRock::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_TURTLE_TUBE {
        let mut c = enemies::TurtleTube::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_DRAGON {
        let mut c = enemies::Dragon::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_WITCH {
        let mut c = enemies::Witch::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_SPARKS {
        let mut c = enemies::Sparks::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_FENCER {
        let mut c = enemies::Fencer::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::PUSHABLE_BOX {
        let mut c = solid::PushableBox::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_LIZARD_FLOAT {
        let mut c = enemies::LizardFloat::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::COPTER {
        let mut c = environment::Copter::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BOMB {
        let mut c = environment::Bomb::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::POWER_UP_MORPH {
        let mut c = solid::PowerUpWeaponMonitor::morph();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::POWER_UP_SHIELD {
        let mut c = solid::PowerUpWeaponMonitor::shield();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::POWER_UP_WEAPON {
        let mut c = solid::PowerUpWeaponMonitor::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::CRATE || details.ty == crate::event_type::EventType::CRATE_GEM {
        let kind = if details.ty == crate::event_type::EventType::CRATE { solid::CrateKind::Generic } else { solid::CrateKind::Gem };
        let mut c = solid::AmmoCrate::of(kind);
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if let Some(kind) = match details.ty {
        crate::event_type::EventType::BARREL => Some(solid::CrateKind::Barrel),
        crate::event_type::EventType::BARREL_AMMO => Some(solid::CrateKind::BarrelAmmo),
        crate::event_type::EventType::BARREL_GEM => Some(solid::CrateKind::BarrelGem),
        _ => None,
    } {
        let mut c = solid::AmmoCrate::of(kind);
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::TRIGGER_CRATE {
        let mut c = solid::TriggerCrate::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::WARP_COIN_BONUS {
        let mut c = environment::BonusWarp::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_TURTLE {
        let mut c = enemies::Turtle::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_TURTLE_TOUGH {
        let mut c = enemies::TurtleTough::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_RAVEN {
        let mut c = enemies::Raven::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_LIZARD {
        let mut c = enemies::Lizard::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_SKELETON {
        let mut c = enemies::Skeleton::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_FAT_CHICK {
        let mut c = enemies::FatChick::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_HELMUT {
        let mut c = enemies::Helmut::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_DOGGY {
        let mut c = enemies::Doggy::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_DEMON {
        let mut c = enemies::Demon::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_CRAB {
        let mut c = enemies::Crab::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_BEE {
        let mut c = enemies::Bee::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_RAPIER {
        let mut c = enemies::Rapier::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_SUCKER {
        let mut c = enemies::Sucker::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_SUCKER_FLOAT {
        let mut c = enemies::SuckerFloat::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_MADDER_HATTER {
        let mut c = enemies::MadderHatter::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_MONKEY {
        let mut c = enemies::Monkey::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_CATERPILLAR {
        let mut c = enemies::Caterpillar::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_BAT {
        let mut c = enemies::Bat::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_LAB_RAT {
        let mut c = enemies::LabRat::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_FISH {
        let mut c = enemies::Fish::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::ENEMY_DRAGONFLY {
        let mut c = enemies::Dragonfly::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::TURTLE_SHELL {
        let mut c = enemies::TurtleShell::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::MOVING_PLATFORM {
        let mut c = moving_platform::MovingPlatform::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BRIDGE {
        let mut c = bridge::Bridge::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::SPRING {
        let mut c = spring::Spring::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::BIRD_CAGE {
        let mut c = environment::BirdCage::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    if details.ty == crate::event_type::EventType::CHECKPOINT {
        let mut c = checkpoint::Checkpoint::new();
        on_activated(&mut c, level, details);
        return Some(Box::new(c));
    }
    // the rest have no actor (`_spawnableEvents` without the type)
    None
}

#[cfg(test)]
mod spawnable_tests {
    /// Every name in `SPAWNABLE` is an `EventType`'s
    #[test]
    fn names_resolve() {
        for n in super::SPAWNABLE {
            assert!((0..1024u16).any(|t| crate::event_type::EventType(t).name() == Some(*n)), "no event type named {n}");
        }
    }
}
