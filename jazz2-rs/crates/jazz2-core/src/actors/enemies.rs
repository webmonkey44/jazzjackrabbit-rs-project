//! `Enemies::EnemyBase` and the JJ2 enemies built on it (`Enemies::Turtle`, `Enemies::TurtleShell`).
//!
//! The JJ1 levels' enemies are the JJ1 script's objects ([`crate::script::object::ScriptObject`]); these are
//! the native ones the JJ2 levels use.

use super::movement::{self, MoveType};
use super::player::{Player, SpecialMove};
use super::{anim, state, ActivationDetails, Actor, ActorBase, AsDyn, DynActor, Vec2, World};
use crate::event_type::EventType;
use crate::level::Level;
use crate::content::level::destruct_type;
use crate::tiles::{Aabb, TileCollisionParams};

/// The data members of `EnemyBase`
#[derive(Clone, Debug)]
pub struct Enemy {
    /// `CanCollideWithShots`
    pub can_collide_with_shots: bool,
    pub can_hurt_player: bool,
    pub score_value: i32,
    /// `_blinkingTimeout` (the white mask is drawing only, the clock is kept)
    pub blinking_timeout: f32,
    /// Extended: `_deflectedBy`, the player who knocked this projectile back (the deflect-projectiles mode)
    pub deflected_by: Option<crate::level::ActorId>,
}

impl Default for Enemy {
    fn default() -> Self {
        Enemy { can_collide_with_shots: true, can_hurt_player: true, score_value: 0, blinking_timeout: 0.0, deflected_by: None }
    }
}

/// `EnemyBase::SetHealthByDifficulty()`
pub fn set_health_by_difficulty(a: &mut ActorBase, level: &Level, health: i32) {
    let health = match level.difficulty {
        0 => (health as f32 * 0.6).round() as i32,
        2 => (health as f32 * 1.4).round() as i32,
        _ => health,
    };
    a.health = health.max(1);
    a.max_health = a.health;
}

/// Extended: the slowest a deflected projectile leaves the player at (a falling brick has no horizontal speed)
const DEFLECT_MIN_SPEED: f32 = 3.0;
/// Extended: the damage a knocked-back projectile does to the enemy it hits (a special move's)
pub const DEFLECT_DAMAGE: i32 = 4;

/// Extended: the motion half of `EnemyBase::Deflect()`: away from the player, at least at a walking pace, and
/// the vertical motion turned around
pub fn deflect_motion(a: &mut ActorBase, level: &mut Level, by_x: f32) {
    let dir = if a.pos.x >= by_x { 1.0 } else { -1.0 };
    a.speed.x = dir * a.speed.x.abs().max(DEFLECT_MIN_SPEED);
    a.speed.y = -a.speed.y;
    a.set(state::IS_FACING_LEFT, dir < 0.0);
    let p = a.pos;
    super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, a.renderer.layer as i32 + 2), super::explosion::ExplosionType::Small, 1.0);
}

/// `EnemyBase::PlaceOnGround()`
pub fn place_on_ground(actor: &mut DynActor, level: &mut Level) {
    let both = state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION;
    if actor.base().state & both != both {
        return;
    }
    actor.on_update_hitbox();
    let mut params = TileCollisionParams { downwards: actor.base().speed.y >= 0.0, ..Default::default() };
    let aabb = actor.base().aabb_inner;
    if level.is_position_empty(actor, &aabb, &mut params) {
        // "Apply instant gravitation"
        for _ in 0..10 {
            if !movement::move_instantly(actor, level, Vec2::new(0.0, 4.0), MoveType::Relative, &mut params) {
                break;
            }
        }
    } else {
        // "Enemy is probably stuck inside a tile, move up"
        let mut i = 1;
        while i <= 6 {
            i += 1;
            if movement::move_instantly(actor, level, Vec2::new(0.0, i as f32 * -4.0), MoveType::Relative, &mut params) {
                break;
            }
        }
    }
}

/// `EventMap::GetEventByPosition(x, y)` in pixels
fn event_at_pos(level: &Level, x: f32, y: f32) -> EventType {
    let (x, y) = (x as i32 / 32, y as i32 / 32);
    let e = &level.events;
    if y > e.height {
        return if e.pit_type == crate::content::level::PitType::InstantDeathPit { EventType::MODIFIER_DEATH } else { EventType::EMPTY };
    }
    if x >= 0 && y >= 0 && y < e.height && x < e.width {
        return e.tile(x, y).event;
    }
    EventType::EMPTY
}

/// `EnemyBase::CanMoveToPosition(x, y)`: ground ahead and nothing in the way
pub fn can_move_to_position(actor: &mut DynActor, level: &mut Level, x: f32, y: f32) -> bool {
    let p = actor.base().pos;
    if event_at_pos(level, p.x + x, p.y + y) == EventType::AREA_STOP_ENEMY {
        return false;
    }
    let prev = actor.base().state;
    actor.base_mut().set(state::COLLIDE_WITH_TILESET_REDUCED, false);
    actor.base_mut().set(state::SKIP_PER_PIXEL_COLLISIONS, true);
    let mut params = TileCollisionParams { downwards: true, ..Default::default() };
    let b = actor.base().aabb_inner;
    let above = if x < 0.0 { Aabb { l: b.l - 8.0 + x, t: b.t, r: b.l, b: b.b - 2.0 } } else { Aabb { l: b.r, t: b.t, r: b.r + 8.0 + x, b: b.b - 2.0 } };
    let success = if level.is_position_empty(actor, &above, &mut params) {
        let below = if x < 0.0 { Aabb { l: b.l - 8.0 + x, t: b.b, r: b.l - 2.0, b: b.b + 8.0 } } else { Aabb { l: b.r + 2.0, t: b.b, r: b.r + 8.0 + x, b: b.b + 8.0 } };
        !level.is_position_empty(actor, &below, &mut params)
    } else {
        false
    };
    actor.base_mut().state = prev;
    success
}

/// `EnemyBase::TryGenerateRandomDrop()`
pub fn try_generate_random_drop(a: &ActorBase, level: &mut Level) {
    const DROPS: [(EventType, u32); 4] = [(EventType::EMPTY, 10), (EventType::CARROT, 2), (EventType::FAST_FIRE, 2), (EventType::GEM, 6)];
    let combined: u32 = DROPS.iter().map(|d| d.1).sum();
    let mut drop = level.rng.next_range(0, combined);
    for (ev, chance) in DROPS {
        if drop < chance {
            if ev != EventType::EMPTY {
                let params = [0u8; 16];
                if let Some(actor) = level.spawn_event_at(ev, &params, 0, a.pos.x as i32, a.pos.y as i32, a.renderer.layer as i32) {
                    level.add_actor(actor);
                }
            }
            break;
        }
        drop -= chance;
    }
}

/// `EnemyBase::AddScoreToCollider()`
pub fn add_score_to_collider(e: &mut Enemy, level: &mut Level, collider: Option<&mut DynActor>) {
    if e.score_value > 0 {
        if let Some(c) = collider {
            if let Some(p) = c.as_any().downcast_mut::<Player>() {
                p.add_score(e.score_value);
            } else if let Some(owner) = c.shot_owner() {
                // a shot's or TNT's owner
                if let Some(p) = level.actor(owner).and_then(|a| a.as_any().downcast_mut::<Player>()) {
                    p.add_score(e.score_value);
                }
            }
        }
        e.score_value = 0;
    }
}

/// `EnemyBase::StartBlinking()`
pub fn start_blinking(e: &mut Enemy, a: &mut ActorBase) {
    if a.frozen_time_left > 0.0 {
        return;
    }
    if e.blinking_timeout <= 0.0 {
        a.renderer.renderer_type = super::anim::RENDERER_WHITE_MASK;
    }
    e.blinking_timeout = 6.0;
}

/// `EnemyBase::HandleBlinking()`
pub fn handle_blinking(e: &mut Enemy, a: &mut ActorBase, time_mult: f32) {
    if e.blinking_timeout > 0.0 {
        e.blinking_timeout -= time_mult;
        if e.blinking_timeout <= 0.0 {
            a.renderer.renderer_type = super::anim::RENDERER_DEFAULT;
        }
    }
}

/// `EnemyBase::OnHandleCollision()`: a shot takes its strength (and is left to end itself), TNT 5, and under
/// Reforged a pole falling onto it or a box falling on it 10; then `ActorBase`'s
pub fn enemy_on_handle_collision(actor: &mut DynActor, other: &mut DynActor, level: &mut Level) -> bool {
    if !actor.base().has(state::IS_INVULNERABLE) {
        if let Some(strength) = other.shot_strength() {
            if strength > 0 {
                super::decrease_health(actor, level, strength, Some(other));
            }
        } else if other.is_tnt() {
            super::decrease_health(actor, level, 5, Some(other));
            return true;
        } else if let Some(pole) = other.as_any().downcast_mut::<super::pole::Pole>() {
            if level.is_reforged && pole.falls_onto(actor.base().pos.x) {
                super::decrease_health(actor, level, 10, Some(other));
                return true;
            }
        } else if other.is_pushable_box() {
            let falls_on = { let o = other.base(); o.speed.y > 0.0 && o.aabb_inner.b < actor.base().pos.y };
            if level.is_reforged && falls_on {
                super::decrease_health(actor, level, 10, Some(other));
                return true;
            }
        }
    }
    super::base_on_handle_collision(actor, other, level)
}

/// `runtime_cast<Weapons::ToasterShot>(c) || ShieldFireShot` (the turtle shell; with the thunderbolt it is
/// `weapons::is_hot_shot`)
fn is_fire_shot(c: &mut DynActor) -> bool {
    let a = c.as_any();
    a.is::<super::weapons::ToasterShot>() || a.downcast_ref::<super::weapons::ShieldShot>().is_some_and(|s| s.kind == super::weapons::SHIELD_FIRE)
}

/// The `Actor` methods every enemy shares (`EnemyBase`'s overrides)
macro_rules! enemy_actor_methods {
    () => {
        enemy_actor_methods!(custom_health_changed);
        /// `EnemyBase::OnHealthChanged()`
        fn on_health_changed(&mut self, _level: &mut Level, _collider: Option<&mut DynActor>) {
            start_blinking(&mut self.enemy, &mut self.base);
        }
    };
    (custom_health_changed) => {
        fn base(&self) -> &ActorBase {
            &self.base
        }
        fn base_mut(&mut self) -> &mut ActorBase {
            &mut self.base
        }
        fn is_enemy(&self) -> bool {
            true
        }
        fn enemy_data(&mut self) -> Option<&mut Enemy> {
            Some(&mut self.enemy)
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
    };
}

pub(crate) use enemy_actor_methods;

// --- Turtle ---------------------------------------------------------------------------------------------------

const WITHDRAW_START: i32 = 20;
const WITHDRAW_START_FAST: i32 = 21;
const WITHDRAW_IN_PROGRESS: i32 = 22;
const WITHDRAW_END: i32 = 23;
/// `AnimState::Walk`, `AnimState::TransitionAttack`
const ANIM_WALK: i32 = 0x0000_0001;
const TRANSITION_ATTACK: i32 = 0x4F00_0001;
/// `Turtle::DefaultSpeed`
const TURTLE_SPEED: f32 = 1.0;

/// The transition callbacks
const CB_DODGE_END: u32 = 1;
const CB_TURN_FIRST: u32 = 2;
const CB_TURN_SECOND: u32 = 3;
const CB_ATTACK_END: u32 = 4;

/// `Enemies::Turtle`: walks to and fro, withdraws to turn and to dodge shots, bites a player ahead; hit, it
/// leaves its shell
pub struct Turtle {
    pub base: ActorBase,
    pub enemy: Enemy,
    theme: u8,
    is_attacking: bool,
    is_turning: bool,
    is_withdrawn: bool,
    is_dodging: bool,
    dodge_cooldown: f32,
}

impl Turtle {
    pub fn new() -> Self {
        Turtle {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            theme: 0,
            is_attacking: false,
            is_turning: false,
            is_withdrawn: false,
            is_dodging: false,
            dodge_cooldown: 0.0,
        }
    }

    fn facing_left(&self) -> bool {
        self.base.has(state::IS_FACING_LEFT)
    }

    fn walk_speed(&self) -> f32 {
        if self.facing_left() {
            -TURTLE_SPEED
        } else {
            TURTLE_SPEED
        }
    }

    /// `ShouldDodge()`: a shot heading this way, not on easy
    fn should_dodge(&mut self, level: &mut Level) -> bool {
        const DISTANCE: f32 = 96.0;
        let mut should = false;
        if level.difficulty != 0 {
            let mut aabb = self.base.aabb;
            aabb.t = aabb.b - 30.0;
            aabb.l -= DISTANCE;
            aabb.r += DISTANCE;
            let x_self = self.base.pos.x;
            level.find_collision_actors_by_aabb(Some(self.as_dyn()), &aabb, |_, _, actor| {
                if actor.shot_strength().is_some() {
                    let x_speed = actor.base().speed.x;
                    let x = actor.base().pos.x;
                    // "Check if the shot is moving towards" it
                    if x_speed.abs() > 0.0 && (x_self - x).is_sign_negative() == x_speed.is_sign_negative() {
                        should = true;
                        return false;
                    }
                }
                true
            });
        }
        should
    }

    /// `HandleTurn(isFirstPhase)`
    fn handle_turn(&mut self, world: &mut dyn World, first: bool) {
        if self.is_turning {
            if first {
                let left = !self.facing_left();
                self.base.set(state::IS_FACING_LEFT, left);
                anim::set_transition(self, world, WITHDRAW_END, false, Some(CB_TURN_SECOND));
                if let Some(level) = world.as_level() {
                    level.play_sfx(&self.base, "WithdrawEnd", 0.2, 1.0);
                }
                self.is_withdrawn = true;
            } else {
                self.enemy.can_hurt_player = true;
                self.is_withdrawn = false;
                self.is_turning = false;
                self.base.speed.x = self.walk_speed();
            }
        }
    }

    /// `Attack()`
    fn attack(&mut self, level: &mut Level) {
        self.base.speed.x = 0.0;
        self.is_attacking = true;
        level.play_sfx(&self.base, "Attack", 1.0, 1.0);
        anim::set_transition(self, level, TRANSITION_ATTACK, false, Some(CB_ATTACK_END));
    }
}

impl Default for Turtle {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Turtle {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 100;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
        self.theme = details.params[0];
        let path = if self.theme == 1 { "Enemy/TurtleXmas" } else { "Enemy/Turtle" };
        self.base.metadata = level.request_metadata(path);
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_WALK, false);
        self.base.speed.x = self.walk_speed();
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.base.has(state::CAN_JUMP) && self.base.current_transition.is_none() {
            if self.should_dodge(level) {
                if !self.is_dodging {
                    self.is_dodging = true;
                    // Random().Next(80.0f, 160.0f): there is no float Next(), so the integer one
                    self.dodge_cooldown = level.rng.next_range(80, 160) as f32;
                    self.enemy.can_hurt_player = false;
                    self.base.speed.x = 0.0;
                    anim::set_animation(self, level, WITHDRAW_IN_PROGRESS, false);
                    anim::set_transition(self, level, WITHDRAW_START_FAST, false, None);
                    level.play_sfx(&self.base, "Withdraw", 0.2, 1.0);
                }
            } else if self.is_dodging {
                self.dodge_cooldown -= time_mult;
                if self.dodge_cooldown <= 0.0 {
                    self.is_dodging = false;
                    anim::set_animation(self, level, ANIM_WALK, false);
                    anim::set_transition(self, level, WITHDRAW_END, false, Some(CB_DODGE_END));
                    level.play_sfx(&self.base, "WithdrawEnd", 0.2, 1.0);
                }
            }
            if self.base.speed.x.abs() > 0.0 {
                let x = self.base.speed.x * 4.0;
                if !can_move_to_position(self, level, x, 0.0) {
                    self.is_turning = true;
                    self.enemy.can_hurt_player = false;
                    self.base.speed.x = 0.0;
                    anim::set_transition(self, level, WITHDRAW_START, false, Some(CB_TURN_FIRST));
                    level.play_sfx(&self.base, "Withdraw", 0.2, 1.0);
                }
            }
        }
        if self.is_attacking {
            // "Turtles attack only with animation, so check collisions every frame"
            self.base.set(state::IS_DIRTY, true);
        } else if !self.is_turning && !self.is_withdrawn && !self.is_dodging && self.base.current_transition.is_none() {
            let ahead = Vec2::new(self.base.speed.x * 32.0, 0.0);
            let aabb = self.base.aabb_inner.offset(ahead);
            let mut params = TileCollisionParams::default();
            if level.tile_map.is_box_empty(&aabb, &mut params) {
                let reach = aabb.offset(ahead);
                for pid in level.players.clone() {
                    let p = level.actor(pid).unwrap_or_else(|| unimplemented!("a turtle looking for a player out of its slot"));
                    if super::solid::overlaps(&reach, &p.base().aabb) && p.health() > 0 && !p.base().has(state::IS_INVULNERABLE) {
                        self.attack(level);
                        break;
                    }
                }
            }
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        match id {
            CB_DODGE_END => {
                self.enemy.can_hurt_player = true;
                self.base.speed.x = self.walk_speed();
            }
            CB_TURN_FIRST => self.handle_turn(world, true),
            CB_TURN_SECOND => self.handle_turn(world, false),
            CB_ATTACK_END => {
                self.base.speed.x = self.walk_speed();
                self.is_attacking = false;
                if let Some(level) = world.as_level() {
                    level.play_sfx(&self.base, "Attack2", 1.0, 1.0);
                }
            }
            _ => {}
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(24, 24);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        // "Animation should be paused only if enemy is frozen"
        let mut collider = collider;
        let mut destroy = self.base.frozen_time_left > 0.0;
        if let Some(c) = collider.as_deref_mut() {
            if let Some(p) = c.as_any().downcast_mut::<Player>() {
                if p.current_special_move != SpecialMove::None {
                    destroy = true;
                }
            } else if super::weapons::is_hot_shot(c) || c.is_pushable_box() {
                destroy = true;
            }
        }
        let p = self.base.pos;
        if destroy {
            // "Add score also for turtle shell"
            debris_sound_on_perish(&self.base, level, collider.as_deref_mut());
            level.play_common_sfx("Splat", p, 1.0, 1.0);
            self.enemy.score_value += 100;
            try_generate_random_drop(&self.base, level);
        } else {
            let shell_speed_y = if p.y > level.water_level {
                -0.65
            } else if level.is_reforged {
                -1.1
            } else {
                -0.98
            };
            let mut params = [0u8; 16];
            params[0..4].copy_from_slice(&(self.base.speed.x * 1.1f32).to_le_bytes());
            params[4..8].copy_from_slice(&(shell_speed_y as f32).to_le_bytes());
            params[8] = self.theme;
            let details = ActivationDetails { pos: (p.x as i32, p.y as i32, self.base.renderer.layer as i32), state: 0, ty: EventType::TURTLE_SHELL, params };
            let mut shell = TurtleShell::new();
            super::on_activated(&mut shell, level, &details);
            level.add_actor(Box::new(shell));
            super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2), super::explosion::ExplosionType::SmokeGray, 1.0);
        }
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- TurtleShell ----------------------------------------------------------------------------------------------

/// `lerpByTime(a, b, ratio, timeMult)`
pub(crate) fn lerp_by_time(a: f32, b: f32, ratio: f32, time_mult: f32) -> f32 {
    let normalized = 1.0 - (1.0 - ratio).powf(time_mult);
    a + normalized * (b - a)
}

/// `Enemies::TurtleShell`: kicked or shot, it slides, breaking crates and hurting other enemies
pub struct TurtleShell {
    pub base: ActorBase,
    pub enemy: Enemy,
    last_angle: f32,
}

impl TurtleShell {
    pub fn new() -> Self {
        TurtleShell { base: ActorBase::default(), enemy: Enemy::default(), last_angle: 0.0 }
    }
}

impl Default for TurtleShell {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for TurtleShell {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 100;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED | state::SKIP_PER_PIXEL_COLLISIONS, true);
        if level.is_reforged {
            self.base.set(state::COLLIDE_WITH_SOLID_OBJECTS | state::COLLIDE_WITH_SOLID_OBJECTS_BELOW, true);
        }
        let p = &details.params;
        self.base.speed.x = f32::from_le_bytes([p[0], p[1], p[2], p[3]]);
        self.base.external_force.y = f32::from_le_bytes([p[4], p[5], p[6], p[7]]);
        let path = match p[8] {
            1 => "Enemy/TurtleShellXmas",
            2 => "Boss/TurtleBossShell",
            _ => "Enemy/TurtleShell",
        };
        self.base.metadata = level.request_metadata(path);
        anim::set_animation(self, level, 0, false);
        self.enemy.can_hurt_player = false;
        self.base.friction = level.gravity * 0.04;
        self.base.elasticity = 0.5;
        self.base.health = 8;
        if self.base.speed.x.abs() > 0.0 || self.base.external_force.y.abs() > 0.0 {
            level.play_sfx(&self.base, "Fly", 1.0, 1.0);
            start_blinking(&mut self.enemy, &mut self.base);
        }
        true
    }

    fn on_hit_floor(&mut self, world: &mut dyn World, _time_mult: f32) {
        if self.base.speed.y.abs() > 1.0 {
            if let Some(level) = world.as_level() {
                level.play_sfx(&self.base, "ImpactGround", 1.0, 1.0);
            }
        }
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.base.speed.x = lerp_by_time(self.base.speed.x, 0.0, self.base.friction, time_mult);
        let pos_y_before = self.base.pos.y as f64;
        let mut params = TileCollisionParams {
            destruct_type: destruct_type::WEAPON | destruct_type::SPECIAL,
            downwards: self.base.speed.y >= 0.0,
            used_weapon_type: 0,
            weapon_strength: 1,
            ..Default::default()
        };
        movement::try_standard_movement(self, level, time_mult, &mut params);
        self.on_update_hitbox();
        super::update_frozen_state(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if pos_y_before - self.base.pos.y as f64 > 0.5 && self.base.speed.y.abs() < 1.0 {
            let f = self.base.friction;
            let s = self.base.speed.x;
            self.base.speed.x = (s.abs() - 10.0 * f).max(0.0) * if s < 0.0 { -1.0 } else { 1.0 };
        }
        if level.is_reforged {
            // "Enable tilting only if Reforged"
            let target = self.base.speed.x * 0.06;
            self.last_angle += time_mult * 0.2 * (target - self.last_angle);
            self.base.renderer.rotation = self.last_angle;
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(30, 16);
    }

    fn on_perish(&mut self, level: &mut Level, mut collider: Option<&mut DynActor>) -> bool {
        debris_sound_on_perish(&self.base, level, collider.as_deref_mut());
        level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
        try_generate_random_drop(&self.base, level);
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level);
        if let Some(strength) = other.shot_strength() {
            if strength > 0 {
                if other.as_any().is::<super::weapons::FreezerShot>() {
                    return false;
                }
                if is_fire_shot(other) {
                    super::decrease_health(self, level, i32::MAX, Some(other));
                    return true;
                }
                let shot_speed = if other.as_any().is::<super::weapons::Thunderbolt>() {
                    if self.base.pos.x < other.base().pos.x { -8.0 } else { 8.0 }
                } else {
                    other.base().speed.x
                };
                self.base.speed.x = shot_speed.abs().max(4.0) * if shot_speed < 0.0 { -0.6 } else { 0.6 };
                level.play_sfx(&self.base, "Fly", 1.0, 1.0);
            }
        } else if let Some(shell) = other.as_any().downcast_mut::<TurtleShell>() {
            let os = shell.base.speed;
            if (os.y - self.base.speed.y).abs() > 1.0 && os.y > 0.0 {
                // DecreaseHealth(10, this): itself as the collider, which scores nothing
                let a = &mut self.base;
                a.health = if 10 > a.health { 0 } else { a.health - 10 };
                if a.health <= 0 {
                    self.on_perish(level, None);
                } else {
                    start_blinking(&mut self.enemy, &mut self.base);
                }
            } else if self.base.speed.x.abs() > os.x.abs() {
                // "Handle this only in the faster of the two"
                let total = self.base.speed.x.abs() + os.x.abs();
                shell.base.speed.x = total / 2.0 * if self.base.speed.x < 0.0 { -1.0 } else { 1.0 };
                self.base.speed.x = total / 2.0 * if self.base.speed.x < 0.0 { 1.0 } else { -1.0 };
                super::decrease_health(shell, level, 1, Some(self));
                level.play_sfx(&self.base, "ImpactShell", 0.8, 1.0);
                return true;
            }
        } else if other.is_enemy() {
            if other.can_collide_with_shots() {
                let abs = self.base.speed.x.abs();
                if abs > 2.0 {
                    self.base.speed.x = abs.max(2.0) * if self.base.speed.x < 0.0 { 1.0 } else { -1.0 };
                    if !other.base().has(state::IS_INVULNERABLE) {
                        super::decrease_health(other, level, 1, Some(self));
                        return true;
                    }
                }
            }
        } else if other.as_any().downcast_mut::<super::solid::AmmoCrate>().is_some() {
            // CrateContainer, AmmoCrate and GemCrate alike
            let abs = self.base.speed.x.abs();
            if abs > 2.0 {
                self.base.speed.x = abs.max(2.0) * if self.base.speed.x >= 0.0 { -1.0 } else { 1.0 };
                super::decrease_health(other, level, 1, Some(self));
                return true;
            }
        }
        false
    }
}

// --- shared bits ----------------------------------------------------------------------------------------------

/// `_currentAnimation->State`
pub(crate) fn current_anim_state(a: &ActorBase) -> Option<i32> {
    let m = a.metadata.as_ref()?;
    a.current_animation.map(|i| m.animations[i].state)
}

/// `Vector2f::Length()`
pub(crate) fn length(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// `Vector2f::Normalized()`
pub(crate) fn normalized(x: f32, y: f32) -> (f32, f32) {
    let len = length(x, y);
    (x / len, y / len)
}

/// The living players' positions, in order (`GetPlayers()` skipping `GetHealth() <= 0`)
pub(crate) fn living_player_positions(level: &mut Level) -> Vec<Vec2> {
    let mut v = Vec::new();
    for pid in level.players.clone() {
        // a player out of its slot (its callback is running) is seen through what it lent
        let (health, pos) = match level.actor(pid) {
            Some(p) => (p.health(), p.base().pos),
            None => {
                let b = level.lent_base(pid).unwrap_or_else(|| unimplemented!("an enemy looking for a player out of its slot"));
                (b.health, b.pos)
            }
        };
        if health > 0 {
            v.push(pos);
        }
    }
    v
}

/// `GetCollidingPlayers(aabb, ...)`: whether any player's `AABB` overlaps
pub(crate) fn any_player_in(level: &mut Level, aabb: &Aabb) -> bool {
    for pid in level.players.clone() {
        let p = level.actor(pid).unwrap_or_else(|| unimplemented!("an enemy looking for a player out of its slot"));
        if super::solid::overlaps(aabb, &p.base().aabb) {
            return true;
        }
    }
    false
}

const ANIM_IDLE: i32 = 0;

/// The walkers' turn at a wall (`CanMoveToPosition(_speed.X * 4, 0)` while on the ground): turn once, and
/// climb 2 px a frame while still stuck right after a turn
fn walk_turn(a: &mut DynActor, level: &mut Level, speed: f32, stuck: &mut bool) {
    if !a.base().has(state::CAN_JUMP) {
        return;
    }
    let x = a.base().speed.x * 4.0;
    if !can_move_to_position(a, level, x, 0.0) {
        if *stuck {
            let mut params = TileCollisionParams { downwards: a.base().speed.y >= 0.0, ..Default::default() };
            movement::move_instantly(a, level, Vec2::new(0.0, -2.0), MoveType::RelativeForce, &mut params);
        } else {
            let b = a.base_mut();
            let left = !b.has(state::IS_FACING_LEFT);
            b.set(state::IS_FACING_LEFT, left);
            b.speed.x = if left { -speed } else { speed };
            *stuck = true;
        }
    } else {
        *stuck = false;
    }
}

/// Faces a random way and walks (`SetFacingLeft(Random().NextBool())`, `SetAnimation(Walk)`, the speed)
fn start_walking(a: &mut DynActor, level: &mut Level, speed: f32) {
    let left = level.rng.next_bool();
    a.base_mut().set(state::IS_FACING_LEFT, left);
    anim::set_animation(a, level, ANIM_WALK, false);
    a.base_mut().speed.x = if left { -speed } else { speed };
}

/// The perishing of the plain enemies: debris, the splat, a random drop, the score
fn plain_on_perish(base: &mut ActorBase, enemy: &mut Enemy, level: &mut Level, mut collider: Option<&mut DynActor>) -> bool {
    debris_sound_on_perish(base, level, collider.as_deref_mut());
    level.play_common_sfx("Splat", base.pos, 1.0, 1.0);
    perish_with_drop(base, enemy, level, collider)
}

/// `CreateParticleDebrisOnPerish(collider)`: the ice breaking off a frozen actor, and the debris (its own generator,
/// see [`crate::debris`]): burnt by a hot shot, scattered by lightning, drifting in water, or blown along the
/// collider's way
pub(crate) fn debris_sound_on_perish(base: &ActorBase, level: &mut Level, collider: Option<&mut DynActor>) {
    if base.pos.y <= level.water_level && base.frozen_time_left > 0.0 {
        level.play_common_sfx("IceBreak", base.pos, 1.0, 1.0);
    }
    particle_debris_on_perish(base, level, collider);
}

/// `CreateParticleDebrisOnPerish(collider)`'s debris alone (where the port has no ice sound there)
pub(crate) fn particle_debris_on_perish(base: &ActorBase, level: &mut Level, mut collider: Option<&mut DynActor>) {
    use crate::debris::ParticleEffect;
    if level.tile_map.particles == 0 {
        return;
    }
    let mut any = collider.as_deref_mut().map(|c| c.as_any());
    let hot = any.as_deref_mut().is_some_and(|a| a.is::<super::weapons::ToasterShot>() || a.downcast_ref::<super::weapons::ShieldShot>().is_some_and(|s| s.kind == super::weapons::SHIELD_FIRE));
    let bolt = any.is_some_and(|a| a.is::<super::weapons::Thunderbolt>());
    let pole = collider.as_deref_mut().is_some_and(|c| c.as_any().is::<super::pole::Pole>());
    let effect = if hot {
        ParticleEffect::Fire
    } else if bolt {
        ParticleEffect::Lightning
    } else if base.pos.y > level.water_level {
        ParticleEffect::StandardInWater
    } else if base.frozen_time_left > 0.0 {
        ParticleEffect::Frozen
    } else {
        ParticleEffect::Standard
    };
    let speed = match collider {
        Some(c) if pole || c.is_pushable_box() => (0.0, -1.0),
        Some(c) if bolt => (base.pos.x - c.base().pos.x, base.pos.y - c.base().pos.y),
        Some(c) => (c.base().speed.x, c.base().speed.y),
        None => (0.0, 0.0),
    };
    level.tile_map.create_particle_debris_on_perish(base, effect, speed);
}

/// A random drop, the score, `EnemyBase::OnPerish()`
fn perish_with_drop(base: &mut ActorBase, enemy: &mut Enemy, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
    try_generate_random_drop(base, level);
    add_score_to_collider(enemy, level, collider);
    super::base_on_perish(base, level)
}

// --- Bat ------------------------------------------------------------------------------------------------------

/// `Bat::DefaultSpeed`
const BAT_SPEED: f32 = -1.0;
const CB_BAT_ATTACK: u32 = 1;

/// `Enemies::Bat`: hangs until a player comes near, then flies at them; flies back when they are gone
pub struct Bat {
    pub base: ActorBase,
    pub enemy: Enemy,
    origin_pos: Vec2,
    attacking: bool,
    noise_cooldown: f32,
}

impl Bat {
    pub fn new() -> Self {
        Bat { base: ActorBase::default(), enemy: Enemy::default(), origin_pos: Vec2::default(), attacking: false, noise_cooldown: 0.0 }
    }

    /// `FindNearestPlayer()`: the first living player within sight of its perch
    fn find_nearest_player(&self, level: &mut Level) -> Option<Vec2> {
        let vision = if current_anim_state(&self.base) == Some(ANIM_IDLE) { 120.0 } else { 320.0 };
        for t in living_player_positions(level) {
            if length(self.origin_pos.x - t.x, self.origin_pos.y - t.y) < vision {
                return Some(t);
            }
        }
        None
    }
}

impl Default for Bat {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Bat {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.origin_pos = self.base.pos;
        self.base.set(state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION, false);
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 100;
        self.base.metadata = level.request_metadata("Enemy/Bat");
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        self.base.set(state::CAN_JUMP, false);
        if let Some(mut target) = self.find_nearest_player(level) {
            if self.attacking {
                // "Can't fly into the water"
                let water = level.water_level;
                if target.y > water - 20.0 {
                    target.y = water - 20.0;
                }
                let (dx, dy) = (self.base.pos.x - target.x, self.base.pos.y - target.y);
                if length(dx, dy) > 20.0 {
                    let (nx, ny) = normalized(dx, dy);
                    self.base.speed.x = nx * BAT_SPEED;
                    self.base.speed.y = ny * BAT_SPEED;
                    let left = self.base.speed.x < 0.0;
                    self.base.set(state::IS_FACING_LEFT, left);
                }
                if self.noise_cooldown > 0.0 {
                    self.noise_cooldown -= time_mult;
                } else {
                    self.noise_cooldown = 60.0;
                    level.play_sfx(&self.base, "Noise", 1.0, 1.0);
                }
            } else {
                if self.base.current_transition.is_some() {
                    return;
                }
                self.base.speed = Vec2::default();
                self.noise_cooldown = 0.0;
                anim::set_animation(self, level, ANIM_WALK, false);
                anim::set_transition(self, level, 0x4000_0000, false, Some(CB_BAT_ATTACK));
            }
        } else if self.attacking && self.base.current_transition.is_none() {
            let (dx, dy) = (self.base.pos.x - self.origin_pos.x, self.base.pos.y - self.origin_pos.y);
            if length(dx, dy) < 2.0 {
                self.attacking = false;
                let o = self.origin_pos;
                let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                movement::move_instantly(self, level, o, MoveType::AbsoluteForce, &mut params);
                self.base.speed = Vec2::default();
                self.noise_cooldown = 210.0;
                anim::set_animation(self, level, ANIM_IDLE, false);
                anim::set_transition(self, level, 0x4000_0002, false, None);
            } else {
                let (nx, ny) = normalized(dx, dy);
                self.base.speed.x = nx * BAT_SPEED;
                self.base.speed.y = ny * BAT_SPEED;
                let left = self.base.speed.x < 0.0;
                self.base.set(state::IS_FACING_LEFT, left);
            }
        } else if self.noise_cooldown > 0.0 {
            self.noise_cooldown -= time_mult;
        } else {
            self.noise_cooldown = 210.0;
            anim::set_transition(self, level, 0x4000_0003, true, None);
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        if id == CB_BAT_ATTACK {
            self.attacking = true;
            anim::set_transition(self, world, 0x4000_0001, false, None);
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(24, 24);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- LabRat ---------------------------------------------------------------------------------------------------

/// `LabRat::DefaultSpeed`
const LAB_RAT_SPEED: f32 = 1.0;
const CB_LAB_RAT_ATTACK_END: u32 = 1;

/// `Enemies::LabRat`: walks, idles now and then, and leaps at a player ahead
pub struct LabRat {
    pub base: ActorBase,
    pub enemy: Enemy,
    is_attacking: bool,
    can_attack: bool,
    idling: bool,
    can_idle: bool,
    state_time: f32,
    attack_time: f32,
    turn_cooldown: f32,
}

impl LabRat {
    pub fn new() -> Self {
        LabRat {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            is_attacking: false,
            can_attack: true,
            idling: false,
            can_idle: false,
            state_time: 0.0,
            attack_time: 0.0,
            turn_cooldown: 0.0,
        }
    }

    fn dir(&self) -> f32 {
        if self.base.has(state::IS_FACING_LEFT) {
            -1.0
        } else {
            1.0
        }
    }

    /// `Idle()`
    fn idle(&mut self, level: &mut Level, time_mult: f32) {
        if self.state_time <= 0.0 {
            self.idling = false;
            anim::set_animation(self, level, ANIM_WALK, false);
            self.base.speed.x = self.dir() * LAB_RAT_SPEED;
            self.base.speed.y = 0.0;
            self.state_time = level.rng.next_float_range(420.0, 540.0);
        } else {
            self.state_time -= time_mult;
            if level.rng.next_float() < 0.008 * time_mult {
                level.play_sfx(&self.base, "Idle", 0.2, 1.0);
            }
        }
    }

    /// `Walking()`
    fn walking(&mut self, level: &mut Level, time_mult: f32) {
        if self.is_attacking {
            return;
        }
        if self.base.has(state::CAN_JUMP) {
            let x = self.base.speed.x * 4.0;
            if !can_move_to_position(self, level, x, 0.0) {
                if self.turn_cooldown <= 0.0 {
                    let left = !self.base.has(state::IS_FACING_LEFT);
                    self.base.set(state::IS_FACING_LEFT, left);
                    self.base.speed.x = self.dir() * LAB_RAT_SPEED;
                    self.turn_cooldown = 120.0;
                } else {
                    self.base.speed.x = 0.0;
                    self.idling = true;
                    anim::set_animation(self, level, ANIM_IDLE, false);
                    self.can_idle = false;
                    self.state_time = level.rng.next_float_range(260.0, 320.0) - self.turn_cooldown;
                    self.turn_cooldown = 0.0;
                }
            }
        }
        if self.can_attack {
            if self.base.speed.y.abs() < f32::EPSILON {
                let mut aabb = self.base.aabb_inner;
                if self.base.has(state::IS_FACING_LEFT) {
                    aabb.l -= 128.0;
                } else {
                    aabb.r += 128.0;
                }
                if any_player_in(level, &aabb) {
                    self.attack(level);
                }
            }
        } else if self.attack_time <= 0.0 {
            self.can_attack = true;
            self.attack_time = 180.0;
        } else {
            self.attack_time -= time_mult;
        }
        if level.rng.next_float() < 0.004 * time_mult {
            level.play_sfx(&self.base, "Noise", 0.2, 1.0);
        }
        if self.can_idle {
            if self.state_time <= 0.0 {
                self.base.speed.x = 0.0;
                self.idling = true;
                anim::set_animation(self, level, ANIM_IDLE, false);
                self.can_idle = false;
                self.state_time = level.rng.next_float_range(260.0, 320.0);
            }
        } else if self.state_time <= 0.0 {
            self.can_idle = true;
            self.state_time = level.rng.next_float_range(60.0, 120.0);
        }
    }

    /// `Attack()`
    fn attack(&mut self, level: &mut Level) {
        anim::set_transition(self, level, TRANSITION_ATTACK, false, Some(CB_LAB_RAT_ATTACK_END));
        self.base.speed.x = self.dir() * 2.0;
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, Vec2::new(0.0, -1.0), MoveType::Relative, &mut params);
        self.base.speed.y = if level.is_reforged { -3.0 } else { -2.0 };
        self.base.internal_force_y = -0.5;
        self.is_attacking = true;
        self.base.set(state::CAN_JUMP, false);
        level.play_sfx(&self.base, "Attack", 1.0, 1.0);
    }
}

impl Default for LabRat {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for LabRat {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 200;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
        self.base.metadata = level.request_metadata("Enemy/LabRat");
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_WALK, false);
        self.base.speed.x = self.dir() * LAB_RAT_SPEED;
        self.state_time = level.rng.next_float_range(180.0, 300.0);
        self.attack_time = level.rng.next_float_range(300.0, 400.0);
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.idling {
            self.idle(level, time_mult);
        } else {
            self.walking(level, time_mult);
        }
        self.state_time -= time_mult;
        self.turn_cooldown -= time_mult;
    }

    fn on_transition_callback(&mut self, id: u32, _world: &mut dyn World) {
        if id == CB_LAB_RAT_ATTACK_END {
            self.base.speed.x = self.dir() * LAB_RAT_SPEED;
            self.is_attacking = false;
            self.can_attack = false;
            self.attack_time = 180.0;
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(30, 30);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- TurtleTough ----------------------------------------------------------------------------------------------

/// `TurtleTough::DefaultSpeed`
const TURTLE_TOUGH_SPEED: f32 = 1.0;

/// `Enemies::TurtleTough`: walks and turns at walls; climbs when stuck right after a turn
pub struct TurtleTough {
    pub base: ActorBase,
    pub enemy: Enemy,
    stuck: bool,
}

impl TurtleTough {
    pub fn new() -> Self {
        TurtleTough { base: ActorBase::default(), enemy: Enemy::default(), stuck: false }
    }

    fn dir(&self) -> f32 {
        if self.base.has(state::IS_FACING_LEFT) {
            -1.0
        } else {
            1.0
        }
    }
}

impl Default for TurtleTough {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for TurtleTough {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 4);
        self.enemy.score_value = 500;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
        self.base.metadata = level.request_metadata("Enemy/TurtleTough");
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_WALK, false);
        self.base.speed.x = self.dir() * TURTLE_TOUGH_SPEED;
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.base.has(state::CAN_JUMP) {
            let x = self.base.speed.x * 4.0;
            if !can_move_to_position(self, level, x, 0.0) {
                if self.stuck {
                    let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                    movement::move_instantly(self, level, Vec2::new(0.0, -2.0), MoveType::RelativeForce, &mut params);
                } else {
                    let left = !self.base.has(state::IS_FACING_LEFT);
                    self.base.set(state::IS_FACING_LEFT, left);
                    self.base.speed.x = self.dir() * TURTLE_TOUGH_SPEED;
                    self.stuck = true;
                }
            } else {
                self.stuck = false;
            }
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(30, 40);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        // the explosion unless a pushable box did it
        let p = self.base.pos;
        if !collider.as_deref().is_some_and(|c| c.is_pushable_box()) {
            super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2), super::explosion::ExplosionType::Large, 1.0);
        }
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- Lizard ---------------------------------------------------------------------------------------------------

/// `Lizard::DefaultSpeed`
const LIZARD_SPEED: f32 = 1.0;

/// `Enemies::Lizard`: walks like the tough turtle; a falling one (what a floating lizard leaves) is tougher
/// until it lands
pub struct Lizard {
    pub base: ActorBase,
    pub enemy: Enemy,
    stuck: bool,
    is_falling: bool,
}

impl Lizard {
    pub fn new() -> Self {
        Lizard { base: ActorBase::default(), enemy: Enemy::default(), stuck: false, is_falling: false }
    }

    fn dir(&self) -> f32 {
        if self.base.has(state::IS_FACING_LEFT) {
            -1.0
        } else {
            1.0
        }
    }
}

impl Default for Lizard {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Lizard {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let p = &details.params;
        self.is_falling = p[1] != 0;
        let left = if self.is_falling { p[2] != 0 } else { level.rng.next_bool() };
        set_health_by_difficulty(&mut self.base, level, if self.is_falling { 6 } else { 1 });
        self.enemy.score_value = 100;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
        self.base.metadata = level.request_metadata(if p[0] == 1 { "Enemy/LizardXmas" } else { "Enemy/Lizard" });
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_WALK, false);
        self.base.speed.x = self.dir() * LIZARD_SPEED;
        if self.is_falling {
            // spawned where the floating one was: step out of a wall by 4 px (up to 12) either way
            self.on_update_hitbox();
            let aabb = self.base.aabb_inner;
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            if !super::World::is_position_empty(level, self, &aabb, &mut params) {
                for i in 1..4 {
                    let d = 4.0 * i as f32;
                    let mut p1 = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                    if movement::move_instantly(self, level, Vec2::new(d, 0.0), MoveType::Relative, &mut p1) {
                        break;
                    }
                    let mut p2 = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                    if movement::move_instantly(self, level, Vec2::new(-d, 0.0), MoveType::Relative, &mut p2) {
                        break;
                    }
                }
            }
        } else {
            place_on_ground(self, level);
        }
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 || self.is_falling {
            return;
        }
        if self.base.has(state::CAN_JUMP) {
            let x = self.base.speed.x * 4.0;
            if !can_move_to_position(self, level, x, 0.0) {
                if self.stuck {
                    let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                    movement::move_instantly(self, level, Vec2::new(0.0, -2.0), MoveType::RelativeForce, &mut params);
                } else {
                    let left = !self.base.has(state::IS_FACING_LEFT);
                    self.base.set(state::IS_FACING_LEFT, left);
                    self.base.speed.x = self.dir() * LIZARD_SPEED;
                    self.stuck = true;
                }
            } else {
                self.stuck = false;
            }
        }
        if level.rng.next_float() < 0.002 * time_mult {
            level.play_sfx(&self.base, "Noise", 0.4, 1.0);
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(30, 30);
    }

    fn on_hit_floor(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.base.set(state::CAN_JUMP, true);
        if self.is_falling {
            self.is_falling = false;
            let level = world.as_level().expect("a lizard landing outside a level");
            set_health_by_difficulty(&mut self.base, level, 1);
        }
    }

    fn on_hit_wall(&mut self, _world: &mut dyn World, _time_mult: f32) {
        self.base.set(state::CAN_JUMP, true);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- Skeleton, FatChick, Helmut -------------------------------------------------------------------------------

/// `Enemies::Skeleton`: a walker that sheds bones when hit (sprite debris: the count is drawn from the game's generator)
pub struct Skeleton {
    pub base: ActorBase,
    pub enemy: Enemy,
    stuck: bool,
}

/// `Skeleton::DefaultSpeed`
const SKELETON_SPEED: f32 = 0.7;

impl Skeleton {
    pub fn new() -> Self {
        Skeleton { base: ActorBase::default(), enemy: Enemy::default(), stuck: false }
    }
}

impl Default for Skeleton {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Skeleton {
    enemy_actor_methods!(custom_health_changed);

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 3);
        self.enemy.score_value = 200;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
        self.base.metadata = level.request_metadata("Enemy/Skeleton");
        start_walking(self, level, SKELETON_SPEED);
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        let mut stuck = self.stuck;
        walk_turn(self, level, SKELETON_SPEED, &mut stuck);
        self.stuck = stuck;
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(30, 30);
    }

    /// `CreateSpriteDebris(2, Random().Next(1, 3))`, then `EnemyBase::OnHealthChanged()`
    fn on_health_changed(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) {
        let n = level.rng.next_range(1, 3) as i32;
        level.tile_map.create_sprite_debris_of(&self.base, 2, n);
        start_blinking(&mut self.enemy, &mut self.base);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
        if self.base.frozen_time_left <= 0.0 {
            // the bones, then the skull
            let n = level.rng.next_range(9, 12) as i32;
            level.tile_map.create_sprite_debris_of(&self.base, 2, n);
            level.tile_map.create_sprite_debris_of(&self.base, 2, 1);
        }
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

/// `FatChick::DefaultSpeed`
const FAT_CHICK_SPEED: f32 = 0.9;
const CB_FAT_CHICK_ATTACK_END: u32 = 1;

/// `Enemies::FatChick`: walks, turns to a player 20 to 60 away and bumps one just ahead
pub struct FatChick {
    pub base: ActorBase,
    pub enemy: Enemy,
    is_attacking: bool,
    stuck: bool,
}

impl FatChick {
    pub fn new() -> Self {
        FatChick { base: ActorBase::default(), enemy: Enemy::default(), is_attacking: false, stuck: false }
    }

    fn dir(&self) -> f32 {
        if self.base.has(state::IS_FACING_LEFT) {
            -1.0
        } else {
            1.0
        }
    }
}

impl Default for FatChick {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for FatChick {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 3);
        self.enemy.score_value = 300;
        self.base.metadata = level.request_metadata("Enemy/FatChick");
        start_walking(self, level, FAT_CHICK_SPEED);
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        for t in living_player_positions(level) {
            let l = length(self.base.pos.x - t.x, self.base.pos.y - t.y);
            if l > 20.0 && l < 60.0 {
                let left = self.base.pos.x > t.x;
                self.base.set(state::IS_FACING_LEFT, left);
                self.base.speed.x = self.dir() * FAT_CHICK_SPEED;
                break;
            }
        }
        let mut stuck = self.stuck;
        walk_turn(self, level, FAT_CHICK_SPEED, &mut stuck);
        self.stuck = stuck;
        if !self.is_attacking {
            let aabb = self.base.aabb_inner.offset(Vec2::new(self.base.speed.x * 28.0, 0.0));
            if any_player_in(level, &aabb) {
                // Attack()
                level.play_sfx(&self.base, "Attack", 0.8, 0.6);
                anim::set_transition(self, level, TRANSITION_ATTACK, false, Some(CB_FAT_CHICK_ATTACK_END));
                self.base.speed.x = 0.0;
                self.is_attacking = true;
            }
        }
    }

    fn on_transition_callback(&mut self, id: u32, _world: &mut dyn World) {
        if id == CB_FAT_CHICK_ATTACK_END {
            self.base.speed.x = self.dir() * FAT_CHICK_SPEED;
            self.is_attacking = false;
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(20, 24);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

/// `Helmut::DefaultSpeed`
const HELMUT_SPEED: f32 = 0.9;

/// `Enemies::Helmut`: walks and idles by turns, turning at walls
pub struct Helmut {
    pub base: ActorBase,
    pub enemy: Enemy,
    idling: bool,
    state_time: f32,
    stuck: bool,
    turn_cooldown: f32,
}

impl Helmut {
    pub fn new() -> Self {
        Helmut { base: ActorBase::default(), enemy: Enemy::default(), idling: false, state_time: 0.0, stuck: false, turn_cooldown: 0.0 }
    }

    fn dir(&self) -> f32 {
        if self.base.has(state::IS_FACING_LEFT) {
            -1.0
        } else {
            1.0
        }
    }
}

impl Default for Helmut {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Helmut {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 100;
        self.base.metadata = level.request_metadata("Enemy/Helmut");
        start_walking(self, level, HELMUT_SPEED);
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.idling {
            if self.state_time <= 0.0 {
                self.idling = false;
                let left = !self.base.has(state::IS_FACING_LEFT);
                self.base.set(state::IS_FACING_LEFT, left);
                anim::set_animation(self, level, ANIM_WALK, false);
                self.base.speed.x = self.dir() * HELMUT_SPEED;
                self.state_time = level.rng.next_float_range(280.0, 360.0);
            }
        } else if self.state_time <= 0.0 {
            self.base.speed.x = 0.0;
            self.idling = true;
            anim::set_animation(self, level, ANIM_IDLE, false);
            self.state_time = level.rng.next_float_range(70.0, 190.0);
        } else if self.base.has(state::CAN_JUMP) {
            let x = self.base.speed.x * 4.0;
            if !can_move_to_position(self, level, x, 0.0) {
                if self.stuck {
                    let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                    movement::move_instantly(self, level, Vec2::new(0.0, -2.0), MoveType::RelativeForce, &mut params);
                } else if self.turn_cooldown <= 0.0 {
                    let left = !self.base.has(state::IS_FACING_LEFT);
                    self.base.set(state::IS_FACING_LEFT, left);
                    self.base.speed.x = self.dir() * HELMUT_SPEED;
                    self.turn_cooldown = 90.0;
                    self.stuck = true;
                } else {
                    self.base.speed.x = 0.0;
                    self.idling = true;
                    anim::set_animation(self, level, ANIM_IDLE, false);
                    self.state_time = level.rng.next_float_range(90.0, 190.0) - self.turn_cooldown;
                    self.turn_cooldown = 0.0;
                }
            } else {
                self.stuck = false;
            }
        }
        self.state_time -= time_mult;
        self.turn_cooldown -= time_mult;
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(28, 26);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- Doggy, Demon, Crab ---------------------------------------------------------------------------------------

/// `Enemies::Doggy` (and the TSF cat): walks; a shot makes it charge for a while
pub struct Doggy {
    pub base: ActorBase,
    pub enemy: Enemy,
    attack_speed: f32,
    attack_time: f32,
    noise_cooldown: f32,
    stuck: bool,
}

impl Doggy {
    pub fn new() -> Self {
        Doggy { base: ActorBase::default(), enemy: Enemy::default(), attack_speed: 0.0, attack_time: 0.0, noise_cooldown: 120.0, stuck: false }
    }

    fn dir(&self) -> f32 {
        if self.base.has(state::IS_FACING_LEFT) {
            -1.0
        } else {
            1.0
        }
    }
}

impl Default for Doggy {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Doggy {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 3);
        self.enemy.score_value = 200;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
        let (path, speed) = if details.params[0] == 1 { ("Enemy/Cat", 3.8) } else { ("Enemy/Doggy", 3.2) };
        self.base.metadata = level.request_metadata(path);
        self.attack_speed = speed;
        start_walking(self, level, 1.0);
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.attack_time <= 0.0 {
            self.base.speed.x = self.dir();
            anim::set_animation(self, level, ANIM_WALK, false);
            if self.noise_cooldown <= 0.0 {
                self.noise_cooldown = level.rng.next_float_range(100.0, 300.0);
                level.play_sfx(&self.base, "Noise", 0.4, 1.0);
            } else {
                self.noise_cooldown -= time_mult;
            }
        } else {
            self.attack_time -= time_mult;
            if self.noise_cooldown <= 0.0 {
                self.noise_cooldown = level.rng.next_float_range(25.0, 40.0);
                level.play_sfx(&self.base, "Woof", 1.0, 1.0);
            } else {
                self.noise_cooldown -= time_mult;
            }
        }
        let speed = if self.attack_time <= 0.0 { 1.0 } else { self.attack_speed };
        let mut stuck = self.stuck;
        walk_turn(self, level, speed, &mut stuck);
        self.stuck = stuck;
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(50, 30);
    }

    /// Only shots, and without `EnemyBase`'s invulnerability check
    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(strength) = other.shot_strength() {
            super::decrease_health(self, level, strength, Some(other));
            if self.base.health <= 0 {
                return true;
            }
            super::handle_frozen_state_change(self, other, level);
            if !other.as_any().is::<super::weapons::FreezerShot>() {
                if self.attack_time <= 0.0 {
                    level.play_sfx(&self.base, "Attack", 1.0, 1.0);
                    self.base.speed.x = self.dir() * self.attack_speed;
                    anim::set_animation(self, level, TRANSITION_ATTACK, false);
                }
                self.attack_time = 200.0;
                self.noise_cooldown = 45.0;
            }
        }
        false
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

/// The demon's `AnimState`s: the run, its start and its end
const DEMON_RUN: i32 = 0x4000_0000;
const DEMON_RUN_START: i32 = 0x4000_0001;
const DEMON_RUN_END: i32 = 0x4000_0002;

/// `Enemies::Demon`: idles, and runs at a player within 300 for a while
pub struct Demon {
    pub base: ActorBase,
    pub enemy: Enemy,
    attack_time: f32,
    attacking: bool,
    stuck: bool,
    turn_cooldown: f32,
}

impl Demon {
    pub fn new() -> Self {
        Demon { base: ActorBase::default(), enemy: Enemy::default(), attack_time: 80.0, attacking: false, stuck: false, turn_cooldown: 0.0 }
    }

    fn stop(&mut self, level: &mut Level) {
        self.base.speed.x = 0.0;
        anim::set_animation(self, level, ANIM_IDLE, false);
        anim::set_transition(self, level, DEMON_RUN_END, false, None);
    }
}

impl Default for Demon {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Demon {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 2);
        self.enemy.score_value = 100;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
        self.base.metadata = level.request_metadata("Enemy/Demon");
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_IDLE, false);
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.base.current_transition.is_none() {
            if self.attacking {
                if self.attack_time <= 0.0 {
                    self.attacking = false;
                    self.attack_time = level.rng.next_float_range(60.0, 90.0);
                    self.stop(level);
                } else if self.base.has(state::CAN_JUMP) {
                    let x = self.base.speed.x * 4.0;
                    if !can_move_to_position(self, level, x, 0.0) {
                        if self.stuck {
                            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                            movement::move_instantly(self, level, Vec2::new(0.0, -2.0), MoveType::RelativeForce, &mut params);
                        } else if self.turn_cooldown <= 0.0 {
                            let left = !self.base.has(state::IS_FACING_LEFT);
                            self.base.set(state::IS_FACING_LEFT, left);
                            self.base.speed.x = if left { -1.8 } else { 1.8 };
                            self.turn_cooldown = 90.0;
                            self.stuck = true;
                        } else {
                            self.attacking = false;
                            self.attack_time = 90.0 - self.turn_cooldown;
                            self.turn_cooldown = 0.0;
                            self.stop(level);
                        }
                    } else {
                        self.stuck = false;
                    }
                    self.attack_time -= time_mult;
                }
            } else if self.attack_time <= 0.0 {
                for t in living_player_positions(level) {
                    if length(t.x - self.base.pos.x, t.y - self.base.pos.y) <= 300.0 {
                        self.attacking = true;
                        self.attack_time = level.rng.next_float_range(130.0, 180.0);
                        let left = t.x < self.base.pos.x;
                        self.base.set(state::IS_FACING_LEFT, left);
                        self.base.speed.x = if left { -1.8 } else { 1.8 };
                        anim::set_animation(self, level, DEMON_RUN, false);
                        anim::set_transition(self, level, DEMON_RUN_START, false, None);
                        break;
                    }
                }
            } else {
                self.attack_time -= time_mult;
            }
        }
        self.turn_cooldown -= time_mult;
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(28, 26);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

/// `Crab::DefaultSpeed`
const CRAB_SPEED: f32 = 0.7;
/// `AnimState::Fall`, `AnimState::TransitionFallToIdle`
const ANIM_FALL: i32 = 0x0000_0008;
const TRANSITION_FALL_TO_IDLE: i32 = 0x4000_0002;

/// `Enemies::Crab`: a walker that falls and lands
pub struct Crab {
    pub base: ActorBase,
    pub enemy: Enemy,
    noise_cooldown: f32,
    step_cooldown: f32,
    can_jump_prev: bool,
    stuck: bool,
}

impl Crab {
    pub fn new() -> Self {
        Crab { base: ActorBase::default(), enemy: Enemy::default(), noise_cooldown: 80.0, step_cooldown: 8.0, can_jump_prev: false, stuck: false }
    }
}

impl Default for Crab {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Crab {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 3);
        self.enemy.score_value = 300;
        self.base.metadata = level.request_metadata("Enemy/Crab");
        start_walking(self, level, CRAB_SPEED);
        self.can_jump_prev = self.base.has(state::CAN_JUMP);
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.base.has(state::CAN_JUMP) {
            if !self.can_jump_prev {
                self.can_jump_prev = true;
                anim::set_animation(self, level, ANIM_WALK, false);
                anim::set_transition(self, level, TRANSITION_FALL_TO_IDLE, false, None);
            }
            let mut stuck = self.stuck;
            walk_turn(self, level, CRAB_SPEED, &mut stuck);
            self.stuck = stuck;
            if self.noise_cooldown <= 0.0 {
                self.noise_cooldown = level.rng.next_float_range(60.0, 160.0);
                level.play_sfx(&self.base, "Noise", 0.3, 1.0);
            } else {
                self.noise_cooldown -= time_mult;
            }
            if self.step_cooldown <= 0.0 {
                self.step_cooldown = level.rng.next_float_range(7.0, 10.0);
                level.play_sfx(&self.base, "Step", 0.08, 1.0);
            } else {
                self.step_cooldown -= time_mult;
            }
        } else if self.can_jump_prev {
            self.can_jump_prev = false;
            anim::set_animation(self, level, ANIM_FALL, false);
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(26, 20);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2), super::explosion::ExplosionType::Large, 1.0);
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- Raven ----------------------------------------------------------------------------------------------------

/// `AnimState::TransitionTurn`
const TRANSITION_TURN: i32 = 0x4000_0010;
const CB_RAVEN_FACE_LEFT: u32 = 1;
const CB_RAVEN_FACE_RIGHT: u32 = 2;

/// `Enemies::Raven`: hovers about its spot and swoops at the nearest player within 300, then flies back
pub struct Raven {
    pub base: ActorBase,
    pub enemy: Enemy,
    origin_pos: Vec2,
    last_pos: Vec2,
    target_pos: Vec2,
    last_speed: Vec2,
    angle_phase: f32,
    attack_time: f32,
    attacking: bool,
}

impl Raven {
    pub fn new() -> Self {
        Raven {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            origin_pos: Vec2::default(),
            last_pos: Vec2::default(),
            target_pos: Vec2::default(),
            last_speed: Vec2::default(),
            angle_phase: 0.0,
            attack_time: 160.0,
            attacking: false,
        }
    }

    /// `AttackNearestPlayer()`
    fn attack_nearest_player(&mut self, level: &mut Level) {
        let mut found = None;
        let mut target_distance = 300.0;
        for p in living_player_positions(level) {
            let d = length(self.last_pos.x - p.x, self.last_pos.y - p.y);
            if d < target_distance {
                found = Some(p);
                target_distance = d;
            }
        }
        if let Some(mut p) = found {
            anim::set_animation(self, level, TRANSITION_ATTACK, false);
            // "Can't fly into the water"
            let water = level.water_level - 12.0;
            if p.y > water - 8.0 {
                p.y = water - 8.0;
            }
            self.target_pos = Vec2::new(p.x, p.y - 30.0);
            self.attack_time = 80.0;
            self.attacking = true;
            // (the pitch is drawn whether or not a sound plays)
            let pitch = level.rng.next_float_range(1.4, 1.8);
            level.play_sfx(&self.base, "Attack", 0.7, pitch);
        }
    }
}

impl Default for Raven {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Raven {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION, false);
        set_health_by_difficulty(&mut self.base, level, 2);
        self.enemy.score_value = 300;
        self.origin_pos = self.base.pos;
        self.last_pos = self.base.pos;
        self.target_pos = self.base.pos;
        self.base.metadata = level.request_metadata("Enemy/Raven");
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    /// Not `EnemyBase::OnUpdate()`: the hitbox, the blinking and the frozen state only, then its own flight
    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.on_update_hitbox();
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        super::update_frozen_state(self, level, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.base.current_transition.is_none() {
            if self.attack_time > 0.0 {
                self.attack_time -= time_mult;
            } else if self.attacking {
                anim::set_animation(self, level, ANIM_IDLE, false);
                self.target_pos = self.origin_pos;
                self.attack_time = 120.0;
                self.attacking = false;
            } else {
                self.attack_nearest_player(level);
            }
        }
        self.angle_phase += time_mult * 0.04;
        let (dx, dy) = (self.target_pos.x - self.last_pos.x, self.target_pos.y - self.last_pos.y);
        if length(dx, dy) > 5.0 {
            let (nx, ny) = normalized(dx, dy);
            let to = if self.attacking { 4.0 } else { 2.0 };
            let speed = Vec2::new(lerp_by_time(self.last_speed.x, to, 0.1, time_mult), lerp_by_time(self.last_speed.y, to, 0.1, time_mult));
            self.last_pos.x += nx * speed.x * time_mult;
            self.last_pos.y += ny * speed.y * time_mult;
            self.last_speed = speed;
            let will_face_left = speed.x < 0.0;
            if self.base.has(state::IS_FACING_LEFT) != will_face_left {
                let cb = if will_face_left { CB_RAVEN_FACE_LEFT } else { CB_RAVEN_FACE_RIGHT };
                anim::set_transition(self, level, TRANSITION_TURN, false, Some(cb));
            }
        }
        let to = Vec2::new(self.last_pos.x, self.last_pos.y + self.angle_phase.sin() * 6.0);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, to, MoveType::AbsoluteForce, &mut params);
    }

    fn on_transition_callback(&mut self, id: u32, _world: &mut dyn World) {
        match id {
            CB_RAVEN_FACE_LEFT => self.base.set(state::IS_FACING_LEFT, true),
            CB_RAVEN_FACE_RIGHT => self.base.set(state::IS_FACING_LEFT, false),
            _ => {}
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- Bee and Rapier -------------------------------------------------------------------------------------------

/// `Enemies::Bee`: circles its spot and darts past the nearest player within 300 (the buzz is audio only)
pub struct Bee {
    pub base: ActorBase,
    pub enemy: Enemy,
    origin_pos: Vec2,
    last_pos: Vec2,
    target_pos: Vec2,
    last_speed: Vec2,
    angle_phase: f32,
    attack_time: f32,
    attacking: bool,
    returning: bool,
    /// `_noise`, the buzz (audio only)
    noise: Option<crate::sound::SoundId>,
}

impl Bee {
    pub fn new() -> Self {
        Bee {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            origin_pos: Vec2::default(),
            last_pos: Vec2::default(),
            target_pos: Vec2::default(),
            last_speed: Vec2::default(),
            angle_phase: 0.0,
            attack_time: 80.0,
            attacking: false,
            returning: false,
            noise: None,
        }
    }

    /// `AttackNearestPlayer()`
    fn attack_nearest_player(&mut self, level: &mut Level) {
        let mut found = false;
        let mut target_distance = 300.0;
        for p in living_player_positions(level) {
            let d = length(self.last_pos.x - p.x, self.last_pos.y - p.y);
            if d < target_distance {
                self.target_pos = p;
                target_distance = d;
                found = true;
            }
        }
        if found {
            self.target_pos.x += (self.target_pos.x - self.origin_pos.x) * 1.6;
            self.target_pos.y += (self.target_pos.y - self.origin_pos.y) * 1.6;
            // "Can't fly into the water"
            let water = level.water_level - 12.0;
            if self.target_pos.y > water {
                self.target_pos.y = water;
            }
            self.attack_time = 110.0;
            self.attacking = true;
            self.returning = false;
            if self.noise.is_none() {
                self.noise = level.play_sfx(&self.base, "Noise", 0.5, 2.0);
                level.sound.send(|id| crate::sound::SoundCmd::Looping(id, true), self.noise);
            }
        } else {
            self.target_pos = self.origin_pos;
            self.returning = true;
        }
    }
}

impl Default for Bee {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Bee {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION, false);
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 200;
        self.origin_pos = self.base.pos;
        self.last_pos = self.base.pos;
        self.target_pos = self.base.pos;
        self.base.metadata = level.request_metadata("Enemy/Bee");
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    /// Not `EnemyBase::OnUpdate()`: the hitbox, the blinking and the frozen state only
    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.on_update_hitbox();
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        super::update_frozen_state(self, level, time_mult);
        if self.base.frozen_time_left > 0.0 {
            level.sound.send(crate::sound::SoundCmd::Pause, self.noise);
            return;
        }
        if self.attack_time > 0.0 {
            self.attack_time -= time_mult;
        } else if self.attacking {
            self.target_pos = self.origin_pos;
            self.attack_time = 90.0;
            self.attacking = false;
            self.returning = true;
        } else {
            level.sound.stop(&mut self.noise);
            self.attack_nearest_player(level);
        }
        level.sound.send(crate::sound::SoundCmd::Resume, self.noise);
        self.angle_phase += time_mult * 0.05;
        let k = if self.returning { 0.01 } else { 0.002 };
        let speed = Vec2::new(
            ((self.target_pos.x - self.last_pos.x) * k + self.last_speed.x * 1.4) / 2.4,
            ((self.target_pos.y - self.last_pos.y) * k + self.last_speed.y * 1.4) / 2.4,
        );
        self.last_pos.x += speed.x;
        self.last_pos.y += speed.y;
        self.last_speed = speed;
        let will_face_left = speed.x < 0.0;
        if self.base.has(state::IS_FACING_LEFT) != will_face_left {
            let cb = if will_face_left { CB_RAVEN_FACE_LEFT } else { CB_RAVEN_FACE_RIGHT };
            anim::set_transition(self, level, TRANSITION_TURN, false, Some(cb));
        }
        let to = Vec2::new(self.last_pos.x + self.angle_phase.cos() * 16.0, self.last_pos.y + self.angle_phase.sin() * -16.0);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, to, MoveType::AbsoluteForce, &mut params);
    }

    fn on_transition_callback(&mut self, id: u32, _world: &mut dyn World) {
        match id {
            CB_RAVEN_FACE_LEFT => self.base.set(state::IS_FACING_LEFT, true),
            CB_RAVEN_FACE_RIGHT => self.base.set(state::IS_FACING_LEFT, false),
            _ => {}
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        level.sound.stop(&mut self.noise);
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }

    /// `~Bee()`
    fn on_destroyed(&mut self, level: &mut Level) {
        level.sound.stop(&mut self.noise);
    }
}

const CB_RAPIER_FACE_LEFT: u32 = 1;
const CB_RAPIER_FACE_RIGHT: u32 = 2;
const CB_RAPIER_ATTACK: u32 = 3;
const CB_RAPIER_RETURN: u32 = 4;

/// `Enemies::Rapier`: a ghost that drifts about its spot and lunges at the nearest player within 200
pub struct Rapier {
    pub base: ActorBase,
    pub enemy: Enemy,
    origin_pos: Vec2,
    last_pos: Vec2,
    target_pos: Vec2,
    last_speed: Vec2,
    angle_phase: f32,
    attack_time: f32,
    attacking: bool,
    noise_cooldown: f32,
    /// The attack transition's captured `foundPos`
    found_pos: Vec2,
}

impl Rapier {
    pub fn new() -> Self {
        Rapier {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            origin_pos: Vec2::default(),
            last_pos: Vec2::default(),
            target_pos: Vec2::default(),
            last_speed: Vec2::default(),
            angle_phase: 0.0,
            attack_time: 80.0,
            attacking: false,
            noise_cooldown: 0.0,
            found_pos: Vec2::default(),
        }
    }

    /// `AttackNearestPlayer()`
    fn attack_nearest_player(&mut self, level: &mut Level) {
        let mut found = false;
        let mut found_pos = Vec2::new(f32::MAX, f32::MAX);
        let sqr = |a: Vec2, b: Vec2| (a.x - b.x) * (a.x - b.x) + (a.y - b.y) * (a.y - b.y);
        for p in living_player_positions(level) {
            if sqr(self.last_pos, p) < sqr(self.last_pos, found_pos) {
                found_pos = p;
                found = true;
            }
        }
        if found && length(found_pos.x - self.last_pos.x, found_pos.y - self.last_pos.y) <= 200.0 {
            anim::set_animation(self, level, DEMON_RUN, false);
            self.found_pos = found_pos;
            anim::set_transition(self, level, DEMON_RUN_START, false, Some(CB_RAPIER_ATTACK));
        }
    }
}

impl Default for Rapier {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Rapier {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        // the constructor's `_noiseCooldown(Random().FastFloat(200, 400))`
        self.noise_cooldown = level.rng.fast_float_range(200.0, 400.0);
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::APPLY_GRAVITATION, false);
        set_health_by_difficulty(&mut self.base, level, 2);
        self.enemy.score_value = 300;
        self.origin_pos = self.base.pos;
        self.last_pos = self.base.pos;
        self.target_pos = self.base.pos;
        self.base.metadata = level.request_metadata("Enemy/Rapier");
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    /// Not `EnemyBase::OnUpdate()`: the hitbox, the blinking and the frozen state only
    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.on_update_hitbox();
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        super::update_frozen_state(self, level, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.base.current_transition.is_none() {
            if self.attack_time > 0.0 {
                self.attack_time -= time_mult;
            } else if self.attacking {
                anim::set_animation(self, level, ANIM_IDLE, false);
                anim::set_transition(self, level, DEMON_RUN_END, false, Some(CB_RAPIER_RETURN));
            } else {
                self.attack_nearest_player(level);
            }
            if self.noise_cooldown > 0.0 {
                self.noise_cooldown -= time_mult;
            } else {
                self.noise_cooldown = level.rng.fast_float_range(300.0, 600.0);
                if level.rng.next_float() < 0.5 {
                    level.play_sfx(&self.base, "Noise", 0.7, 1.0);
                }
            }
        }
        self.angle_phase += time_mult * 0.02;
        let sx = ((self.target_pos.x - self.last_pos.x) * time_mult / 26.0 + self.last_speed.x * 1.4) / 2.4;
        let sy = ((self.target_pos.y - self.last_pos.y) * time_mult / 26.0 + self.last_speed.y * 1.4) / 2.4;
        self.last_pos.x += sx;
        self.last_pos.y += sy;
        self.last_speed = Vec2::new(sx, sy);
        // (sic: `_speed`, which stays 0, not the drift)
        let will_face_left = self.base.speed.x < 0.0;
        if self.base.has(state::IS_FACING_LEFT) != will_face_left {
            let cb = if will_face_left { CB_RAPIER_FACE_LEFT } else { CB_RAPIER_FACE_RIGHT };
            anim::set_transition(self, level, TRANSITION_TURN, false, Some(cb));
        }
        let to = Vec2::new(self.last_pos.x + self.angle_phase.cos() * 10.0, self.last_pos.y + (self.angle_phase * 2.0).sin() * 10.0);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, to, MoveType::AbsoluteForce, &mut params);
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        match id {
            CB_RAPIER_FACE_LEFT => self.base.set(state::IS_FACING_LEFT, true),
            CB_RAPIER_FACE_RIGHT => self.base.set(state::IS_FACING_LEFT, false),
            CB_RAPIER_ATTACK => {
                self.target_pos = self.found_pos;
                self.attack_time = 80.0;
                self.attacking = true;
                if let Some(level) = world.as_level() {
                    level.play_sfx(&self.base, "Attack", 0.7, 1.0);
                }
            }
            CB_RAPIER_RETURN => {
                self.target_pos = self.origin_pos;
                let level = world.as_level().expect("a rapier outside a level");
                self.attack_time = level.rng.next_float_range(200.0, 260.0);
                self.attacking = false;
            }
            _ => {}
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    /// Dissolve debris and its own sound
    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Dissolve, (0.0, 0.0));
        level.play_sfx(&self.base, "Die", 1.0, 1.0);
        perish_with_drop(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- Sucker and SuckerFloat -----------------------------------------------------------------------------------

/// `Direction`
const DIR_UP: u8 = 0x01;
const DIR_DOWN: u8 = 0x02;
const DIR_LEFT: u8 = 0x04;
const DIR_RIGHT: u8 = 0x08;
/// The sucker's deflating `AnimState`
const SUCKER_DEFLATE: i32 = 0x4000_0000;
const CB_SUCKER_DEFLATED: u32 = 1;

/// `Enemies::Sucker`: shuffles along in a 12-step cycle; one a floating sucker leaves flies off deflating
pub struct Sucker {
    pub base: ActorBase,
    pub enemy: Enemy,
    cycle: i32,
    cycle_timer: f32,
    stuck: bool,
}

impl Sucker {
    pub fn new() -> Self {
        Sucker { base: ActorBase::default(), enemy: Enemy::default(), cycle: 0, cycle_timer: 0.0, stuck: false }
    }
}

impl Default for Sucker {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Sucker {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let parent_last_hit_dir = details.params[0];
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 100;
        self.base.max_health = 4;
        self.base.metadata = level.request_metadata("Enemy/Sucker");
        if parent_last_hit_dir != 0 {
            self.base.set(state::IS_FACING_LEFT, parent_last_hit_dir == DIR_LEFT);
            self.base.health = 1;
            self.base.set(state::APPLY_GRAVITATION, false);
            anim::set_animation(self, level, ANIM_WALK, false);
            anim::set_transition(self, level, SUCKER_DEFLATE, false, Some(CB_SUCKER_DEFLATED));
            if parent_last_hit_dir == DIR_LEFT || parent_last_hit_dir == DIR_RIGHT {
                self.base.speed.x = if parent_last_hit_dir == DIR_LEFT { -3.0 } else { 3.0 };
            }
            level.play_sfx(&self.base, "Deflate", 1.0, 1.0);
        } else {
            anim::set_animation(self, level, ANIM_WALK, false);
            self.base.health = 4;
            place_on_ground(self, level);
        }
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.base.current_transition.is_none() && self.base.speed.x.abs() > 0.0 && self.base.has(state::CAN_JUMP) {
            let x = self.base.speed.x * 4.0;
            if !can_move_to_position(self, level, x, 0.0) {
                if self.stuck {
                    let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                    movement::move_instantly(self, level, Vec2::new(0.0, -2.0), MoveType::RelativeForce, &mut params);
                } else {
                    let left = !self.base.has(state::IS_FACING_LEFT);
                    self.base.set(state::IS_FACING_LEFT, left);
                    self.base.speed.x *= -1.0;
                    self.stuck = true;
                }
            } else {
                self.stuck = false;
            }
        }
        if self.base.current_transition.is_none() && self.base.frozen_time_left <= 0.0 {
            if self.cycle_timer < 0.0 {
                self.cycle += 1;
                if self.cycle == 12 {
                    self.cycle = 0;
                }
                let c = self.cycle;
                match c {
                    0 => level.play_sfx(&self.base, "Walk1", 0.2, 1.0),
                    6 => level.play_sfx(&self.base, "Walk2", 0.2, 1.0),
                    2 | 7 => level.play_sfx(&self.base, "Walk3", 0.2, 1.0),
                    _ => None,
                };
                self.base.speed.x = if (4..7).contains(&c) || c >= 9 { 0.6 * if self.base.has(state::IS_FACING_LEFT) { -1.0 } else { 1.0 } } else { 0.0 };
                self.cycle_timer = 5.0;
            } else {
                self.cycle_timer -= time_mult;
            }
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        if id == CB_SUCKER_DEFLATED {
            self.base.speed.x = 0.0;
            anim::set_animation(self, world, ANIM_WALK, false);
            self.base.set(state::APPLY_GRAVITATION, true);
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

/// `Enemies::SuckerFloat`: circles its spot; shot, it leaves a deflating sucker flying the shot's way
pub struct SuckerFloat {
    pub base: ActorBase,
    pub enemy: Enemy,
    phase: f32,
    origin_pos: (i32, i32),
}

impl SuckerFloat {
    pub fn new() -> Self {
        SuckerFloat { base: ActorBase::default(), enemy: Enemy::default(), phase: 0.0, origin_pos: (0, 0) }
    }
}

impl Default for SuckerFloat {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for SuckerFloat {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.origin_pos = (details.pos.0, details.pos.1);
        self.base.set(state::APPLY_GRAVITATION, false);
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 200;
        self.base.metadata = level.request_metadata("Enemy/SuckerFloat");
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        use std::f32::consts::{FRAC_PI_2, TAU};
        if self.base.frozen_time_left <= 0.0 {
            self.phase = (self.phase + 0.05 * time_mult) % TAU;
            let to = Vec2::new(self.origin_pos.0 as f32 + 10.0 * super::cos_approx(self.phase), self.origin_pos.1 as f32 + 10.0 * super::sin_approx(self.phase));
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            movement::move_instantly(self, level, to, MoveType::AbsoluteForce, &mut params);
            let left = self.phase < FRAC_PI_2 || self.phase > 3.0 * FRAC_PI_2;
            self.base.set(state::IS_FACING_LEFT, left);
        }
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, mut collider: Option<&mut DynActor>) -> bool {
        let mut should_destroy = self.base.frozen_time_left > 0.0;
        let mut shot_speed = Vec2::default();
        match collider.as_deref_mut() {
            // (nothing hit it if a script did it)
            None => should_destroy = true,
            Some(c) => {
                if let Some(player) = c.as_any().downcast_mut::<Player>() {
                    if player.current_special_move != SpecialMove::None {
                        should_destroy = true;
                    }
                } else if c.is_tnt() || c.is_pushable_box() {
                    should_destroy = true;
                }
                shot_speed = if c.as_any().is::<super::weapons::Thunderbolt>() {
                    let (p, q) = (self.base.pos, c.base().pos);
                    Vec2::new(p.x - q.x, p.y - q.y)
                } else {
                    c.base().speed
                };
            }
        }
        if should_destroy {
            debris_sound_on_perish(&self.base, level, collider.as_deref_mut());
            level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
            try_generate_random_drop(&mut self.base, level);
        } else {
            let dir = if shot_speed.x.abs() > 0.2 {
                if shot_speed.x > 0.0 { DIR_RIGHT } else { DIR_LEFT }
            } else if shot_speed.y > 0.0 {
                DIR_DOWN
            } else {
                DIR_UP
            };
            let mut sucker = Sucker::new();
            let mut params = [0u8; 16];
            params[0] = dir;
            let p = self.base.pos;
            let details = ActivationDetails { pos: (p.x as i32, p.y as i32, self.base.renderer.layer as i32), state: 0, ty: EventType::ENEMY_SUCKER, params };
            super::on_activated(&mut sucker, level, &details);
            level.add_actor(Box::new(sucker));
        }
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- MadderHatter ---------------------------------------------------------------------------------------------

/// `MadderHatter::DefaultSpeed`
const MADDER_HATTER_SPEED: f32 = 0.7;
const MADDER_HATTER_SPIT: i32 = 0x4000_0000;
const MADDER_HATTER_SPIT_END: i32 = 0x4000_0001;
const BULLET_SPIT_ANIM: i32 = 0x4000_0002;
const CB_HATTER_SPIT: u32 = 1;
const CB_HATTER_SPIT_END: u32 = 2;

/// `Enemies::MadderHatter`: walks, and spits at a player within 200
pub struct MadderHatter {
    pub base: ActorBase,
    pub enemy: Enemy,
    attack_time: f32,
    stuck: bool,
}

impl MadderHatter {
    pub fn new() -> Self {
        MadderHatter { base: ActorBase::default(), enemy: Enemy::default(), attack_time: 0.0, stuck: false }
    }

    fn walk_speed(&self) -> f32 {
        if self.base.has(state::IS_FACING_LEFT) {
            -MADDER_HATTER_SPEED
        } else {
            MADDER_HATTER_SPEED
        }
    }
}

impl Default for MadderHatter {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for MadderHatter {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 3);
        self.enemy.score_value = 200;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
        self.base.metadata = level.request_metadata("Enemy/MadderHatter");
        start_walking(self, level, MADDER_HATTER_SPEED);
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 || self.base.current_transition.is_some() {
            return;
        }
        if self.attack_time <= 0.0 {
            for t in living_player_positions(level) {
                if length(t.x - self.base.pos.x, t.y - self.base.pos.y) <= 200.0 {
                    let left = t.x < self.base.pos.x;
                    self.base.set(state::IS_FACING_LEFT, left);
                    self.base.speed.x = 0.0;
                    anim::set_animation(self, level, MADDER_HATTER_SPIT, false);
                    anim::set_transition(self, level, MADDER_HATTER_SPIT, false, Some(CB_HATTER_SPIT));
                    break;
                }
            }
        } else {
            self.attack_time -= time_mult;
        }
        let mut stuck = self.stuck;
        walk_turn(self, level, MADDER_HATTER_SPEED, &mut stuck);
        self.stuck = stuck;
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        match id {
            CB_HATTER_SPIT => {
                let level = world.as_level().expect("a madder hatter outside a level");
                level.play_sfx(&self.base, "Spit", 1.0, 1.0);
                let left = self.base.has(state::IS_FACING_LEFT);
                let mut spit = BulletSpit::new();
                let mut params = [0u8; 16];
                params[0] = left as u8;
                let pos = ((self.base.pos.x as i32) + if left { -42 } else { 42 }, self.base.pos.y as i32 - 6, 0);
                let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params };
                super::on_activated(&mut spit, level, &details);
                level.add_actor(Box::new(spit));
                anim::set_animation(self, level, ANIM_WALK, false);
                anim::set_transition(self, level, MADDER_HATTER_SPIT_END, false, Some(CB_HATTER_SPIT_END));
            }
            CB_HATTER_SPIT_END => {
                let level = world.as_level().expect("a madder hatter outside a level");
                self.attack_time = level.rng.next_float_range(120.0, 160.0);
                self.base.speed.x = self.walk_speed();
            }
            _ => {}
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(30, 30);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    /// The cup and the hat are sprite debris with fixed counts (no draws from the game's generator)
    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        if self.base.frozen_time_left <= 0.0 {
            level.tile_map.create_sprite_debris_of(&self.base, 2, 1);
            level.tile_map.create_sprite_debris_of(&self.base, 3, 1);
        }
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

/// `MadderHatter::BulletSpit`: flies straight (Reforged: in an arc) and bursts on any tile
pub struct BulletSpit {
    pub base: ActorBase,
    pub enemy: Enemy,
    time_left: f32,
}

impl BulletSpit {
    pub fn new() -> Self {
        BulletSpit { base: ActorBase::default(), enemy: Enemy::default(), time_left: 0.0 }
    }
}

impl Default for BulletSpit {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for BulletSpit {
    enemy_actor_methods!();
    /// Extended: the deflect-projectiles game mode
    fn is_deflectable(&self) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::CAN_BE_FROZEN, false);
        self.enemy.can_collide_with_shots = false;
        let left = details.params[0] != 0;
        self.base.set(state::IS_FACING_LEFT, left);
        self.base.speed.x = if left { -6.0 } else { 6.0 };
        if level.is_reforged {
            self.time_left = 60.0;
            self.base.external_force.y = -0.4;
        } else {
            self.time_left = 30.0;
            self.base.set(state::APPLY_GRAVITATION, false);
        }
        self.base.health = i32::MAX;
        self.base.metadata = level.request_metadata("Enemy/MadderHatter");
        anim::set_animation(self, level, BULLET_SPIT_ANIM, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.time_left -= time_mult;
        if self.time_left <= 0.0 {
            super::decrease_health(self, level, i32::MAX, None);
            return;
        }
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        // (the rotation counts for the per-pixel collisions)
        let mut angle = self.base.speed.y.atan2(self.base.speed.x);
        if self.base.has(state::IS_FACING_LEFT) {
            angle -= std::f32::consts::PI;
        }
        self.base.renderer.set_rotation(angle);
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(8, 8);
    }

    fn on_handle_collision(&mut self, _other: &mut DynActor, _level: &mut Level) -> bool {
        false
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        if !level.is_reforged {
            let p = Vec2::new(self.base.pos.x + self.base.speed.x, self.base.pos.y + self.base.speed.y);
            super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::Small, 1.0);
        }
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }

    fn on_hit_floor(&mut self, world: &mut dyn World, _time_mult: f32) {
        let level = world.as_level().expect("a spit outside a level");
        super::decrease_health(self, level, i32::MAX, None);
    }

    fn on_hit_wall(&mut self, world: &mut dyn World, _time_mult: f32) {
        let level = world.as_level().expect("a spit outside a level");
        super::decrease_health(self, level, i32::MAX, None);
    }

    fn on_hit_ceiling(&mut self, world: &mut dyn World, _time_mult: f32) {
        let level = world.as_level().expect("a spit outside a level");
        super::decrease_health(self, level, i32::MAX, None);
    }
}

// --- Monkey ---------------------------------------------------------------------------------------------------

/// `Monkey::DefaultSpeed`
const MONKEY_SPEED: f32 = 1.5;
/// `AnimState::Jump`
const ANIM_JUMP: i32 = 0x0000_0004;
const MONKEY_RESUME: i32 = 0x4000_0000;
const MONKEY_STOP: i32 = 0x4000_0001;
const MONKEY_THROW: i32 = 0x4000_0002;
const MONKEY_THROW_END: i32 = 0x4000_0003;
const BANANA_ANIM: i32 = 0x4000_0004;
const BANANA_SPLAT: i32 = 0x4000_0005;
const CB_MONKEY_TURN: u32 = 1;
const CB_MONKEY_THROW_WALKING: u32 = 2;
const CB_MONKEY_THROW_END: u32 = 3;
const CB_MONKEY_RESUME: u32 = 4;
const CB_MONKEY_THROW_HANGING: u32 = 5;
const CB_BANANA_SPLAT: u32 = 1;

/// `Enemies::Monkey`: walks, or hangs; at the end of each animation throws a banana at a player 16 to 280 away
pub struct Monkey {
    pub base: ActorBase,
    pub enemy: Enemy,
    is_walking: bool,
    stuck: bool,
    /// The throw's captured `targetPos` and `distance`
    target_pos: Vec2,
    distance: u32,
}

impl Monkey {
    pub fn new() -> Self {
        Monkey { base: ActorBase::default(), enemy: Enemy::default(), is_walking: false, stuck: false, target_pos: Vec2::default(), distance: 0 }
    }

    fn throw_banana(&mut self, level: &mut Level, offset: i32) {
        let left = self.base.has(state::IS_FACING_LEFT);
        let mut params = [0u8; 16];
        params[0] = left as u8;
        params[1] = (self.distance & 0xff) as u8;
        params[2] = ((self.distance >> 8) & 0xff) as u8;
        let pos = ((self.base.pos.x as i32) + if left { -offset } else { offset }, self.base.pos.y as i32 - 8, 0);
        let mut banana = Banana::new();
        let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params };
        super::on_activated(&mut banana, level, &details);
        level.add_actor(Box::new(banana));
    }
}

impl Default for Monkey {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Monkey {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.is_walking = details.params[0] != 0;
        set_health_by_difficulty(&mut self.base, level, 3);
        self.enemy.score_value = 200;
        self.base.metadata = level.request_metadata("Enemy/Monkey");
        if self.is_walking {
            start_walking(self, level, MONKEY_SPEED);
            place_on_ground(self, level);
        } else {
            anim::set_animation(self, level, ANIM_JUMP, false);
        }
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if !self.is_walking || self.base.frozen_time_left > 0.0 {
            return;
        }
        if self.base.speed.x.abs() > 0.0 {
            let mut stuck = self.stuck;
            walk_turn(self, level, MONKEY_SPEED, &mut stuck);
            self.stuck = stuck;
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(30, 30);
    }

    fn on_animation_finished(&mut self, world: &mut dyn World) {
        anim::base_on_animation_finished(self, world);
        if self.base.current_transition.is_some() {
            return;
        }
        let level = world.as_level().expect("a monkey outside a level");
        let mut found = false;
        let mut target = Vec2::new(f32::MAX, f32::MAX);
        let pos = self.base.pos;
        for p in living_player_positions(level) {
            if length(pos.x - p.x, pos.y - p.y) < length(pos.x - target.x, pos.y - target.y) {
                target = p;
                found = true;
            }
        }
        if !found {
            return;
        }
        let (dx, dy) = (target.x - pos.x, target.y - pos.y);
        let radius_distance = length(dx, dy);
        let distance = dx.abs() as u32;
        if distance as f32 > 16.0 && radius_distance < 280.0 {
            self.target_pos = target;
            self.distance = distance;
            if self.is_walking {
                self.base.speed.x = 0.0;
                anim::set_transition(self, level, MONKEY_STOP, false, Some(CB_MONKEY_TURN));
            } else {
                self.base.set(state::IS_FACING_LEFT, target.x < pos.x);
                anim::set_transition(self, level, MONKEY_THROW, false, Some(CB_MONKEY_THROW_HANGING));
            }
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        let level = world.as_level().expect("a monkey outside a level");
        match id {
            CB_MONKEY_TURN => {
                let left = self.target_pos.x < self.base.pos.x;
                self.base.set(state::IS_FACING_LEFT, left);
                anim::set_transition(self, level, MONKEY_THROW, false, Some(CB_MONKEY_THROW_WALKING));
            }
            CB_MONKEY_THROW_WALKING => {
                self.throw_banana(level, 8);
                anim::set_transition(self, level, MONKEY_THROW_END, false, Some(CB_MONKEY_THROW_END));
            }
            CB_MONKEY_THROW_END => {
                anim::set_transition(self, level, MONKEY_RESUME, false, Some(CB_MONKEY_RESUME));
            }
            CB_MONKEY_RESUME => {
                let left = level.rng.next_bool();
                self.base.set(state::IS_FACING_LEFT, left);
                self.base.speed.x = if left { -MONKEY_SPEED } else { MONKEY_SPEED };
            }
            CB_MONKEY_THROW_HANGING => {
                self.throw_banana(level, 42);
                anim::set_transition(self, level, MONKEY_THROW_END, false, None);
            }
            _ => {}
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

/// `Monkey::Banana`: thrown in an arc; splats on a tile or when hit, and goes once the splat has played
pub struct Banana {
    pub base: ActorBase,
    pub enemy: Enemy,
}

impl Banana {
    pub fn new() -> Self {
        Banana { base: ActorBase::default(), enemy: Enemy::default() }
    }
}

impl Default for Banana {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Banana {
    enemy_actor_methods!();
    /// Extended: the deflect-projectiles game mode
    fn is_deflectable(&self) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.health = 2;
        let left = details.params[0] != 0;
        self.base.set(state::IS_FACING_LEFT, left);
        let distance = details.params[1] as u32 | (details.params[2] as u32) << 8;
        self.base.speed.x = (if left { -1.0f32 } else { 1.0 }) * distance as f32 / 32.0;
        self.base.speed.y = -3.0;
        self.base.metadata = level.request_metadata("Enemy/Monkey");
        anim::set_animation(self, level, BANANA_ANIM, false);
        level.play_sfx(&self.base, "BananaThrow", 1.0, 1.0);
        true
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(4, 4);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    /// Not yet: the splat plays first, then `EnemyBase::OnPerish()` (no score, so the collider does not matter)
    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        self.base.speed = Vec2::default();
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION, false);
        anim::set_transition(self, level, BANANA_SPLAT, false, Some(CB_BANANA_SPLAT));
        level.play_sfx(&self.base, "BananaSplat", 0.6, 1.0);
        false
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        if id == CB_BANANA_SPLAT {
            let level = world.as_level().expect("a banana outside a level");
            super::base_on_perish(&mut self.base, level);
        }
    }

    fn on_hit_floor(&mut self, world: &mut dyn World, _time_mult: f32) {
        let level = world.as_level().expect("a banana outside a level");
        super::decrease_health(self, level, i32::MAX, None);
    }

    fn on_hit_wall(&mut self, world: &mut dyn World, _time_mult: f32) {
        let level = world.as_level().expect("a banana outside a level");
        super::decrease_health(self, level, i32::MAX, None);
    }

    fn on_hit_ceiling(&mut self, world: &mut dyn World, _time_mult: f32) {
        let level = world.as_level().expect("a banana outside a level");
        super::decrease_health(self, level, i32::MAX, None);
    }
}

// --- Caterpillar ----------------------------------------------------------------------------------------------

const CATERPILLAR_IDLE: i32 = 0;
const CATERPILLAR_ATTACKING: i32 = 1;
const CATERPILLAR_DISORIENTED: i32 = 2;
const CB_CAT_INHALE: u32 = 1;
const CB_CAT_EXHALE_START: u32 = 2;
const CB_CAT_ATTACK: u32 = 3;
const CB_CAT_SMOKE: u32 = 4;
/// `CB_CAT_DISORIENTED + count`: the id carries the lambda's captured `count` (an older callback, run when a new
/// transition replaces it, must see its own)
const CB_CAT_DISORIENTED: u32 = 100;

/// `Enemies::Caterpillar`: sits, and puffs dizzying smoke; shots only disorient it
pub struct Caterpillar {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: i32,
    smokes_left: i32,
    attack_time: f32,
}

impl Caterpillar {
    pub fn new() -> Self {
        Caterpillar { base: ActorBase::default(), enemy: Enemy::default(), state: CATERPILLAR_IDLE, smokes_left: 0, attack_time: 0.0 }
    }

    /// `Disoriented(count)`
    fn disoriented(&mut self, world: &mut dyn World, count: i32) {
        self.attack_time = 0.0;
        self.smokes_left = 0;
        self.state = CATERPILLAR_DISORIENTED;
        anim::set_transition(self, world, 6, false, Some(CB_CAT_DISORIENTED + count as u32));
    }
}

impl Default for Caterpillar {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Caterpillar {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::CAN_BE_FROZEN, false);
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::IS_FACING_LEFT, true);
        self.enemy.can_hurt_player = false;
        self.base.health = i32::MAX;
        self.base.metadata = level.request_metadata("Enemy/Caterpillar");
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    /// Not `EnemyBase::OnUpdate()` at all: it never moves
    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        match self.state {
            CATERPILLAR_IDLE => {
                if self.base.current_transition.is_none() {
                    // InhaleStart
                    anim::set_transition(self, level, 1, true, Some(CB_CAT_INHALE));
                }
            }
            CATERPILLAR_ATTACKING => {
                if self.attack_time <= 0.0 {
                    self.attack_time = 60.0;
                    anim::set_animation(self, level, 5, false);
                    anim::set_transition(self, level, 4, true, Some(CB_CAT_SMOKE));
                } else {
                    self.attack_time -= time_mult;
                }
            }
            _ => {}
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        match id {
            // Inhale, then ExhaleStart
            CB_CAT_INHALE => {
                anim::set_transition(self, world, 2, true, Some(CB_CAT_EXHALE_START));
            }
            CB_CAT_EXHALE_START => {
                anim::set_transition(self, world, 3, true, Some(CB_CAT_ATTACK));
            }
            CB_CAT_ATTACK => {
                self.state = CATERPILLAR_ATTACKING;
                let level = world.as_level().expect("a caterpillar outside a level");
                self.smokes_left = level.rng.next_range(6, 12) as i32;
            }
            CB_CAT_SMOKE => {
                let level = world.as_level().expect("a caterpillar outside a level");
                let pos = (self.base.pos.x as i32 - 26, self.base.pos.y as i32 - 18, 0);
                let mut smoke = CaterpillarSmoke::new();
                let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params: [0; 16] };
                super::on_activated(&mut smoke, level, &details);
                level.add_actor(Box::new(smoke));
                self.smokes_left -= 1;
                if self.smokes_left <= 0 {
                    self.state = CATERPILLAR_IDLE;
                    anim::set_animation(self, level, ANIM_IDLE, false);
                }
            }
            id if id >= CB_CAT_DISORIENTED => {
                let count = (id - CB_CAT_DISORIENTED) as i32;
                if count > 1 {
                    self.disoriented(world, count - 1);
                } else {
                    self.state = CATERPILLAR_IDLE;
                    anim::set_animation(self, world, ANIM_IDLE, false);
                }
            }
            _ => {}
        }
    }

    /// Only shots, which disorient it
    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if other.shot_strength().is_some() && self.state != CATERPILLAR_DISORIENTED {
            let count = level.rng.next_range(8, 13) as i32;
            self.disoriented(level, count);
        }
        false
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Caterpillar::Smoke`: drifts up and left, making a player it touches dizzy
pub struct CaterpillarSmoke {
    pub base: ActorBase,
    pub enemy: Enemy,
    time: f32,
    base_speed: Vec2,
}

impl CaterpillarSmoke {
    pub fn new() -> Self {
        CaterpillarSmoke { base: ActorBase::default(), enemy: Enemy::default(), time: 0.0, base_speed: Vec2::default() }
    }
}

impl Default for CaterpillarSmoke {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for CaterpillarSmoke {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION, false);
        self.base.set(state::IS_INVULNERABLE | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.enemy.can_collide_with_shots = false;
        self.enemy.can_hurt_player = false;
        self.base.health = i32::MAX;
        self.base_speed.x = level.rng.next_float_range(-1.4, -0.8);
        self.base_speed.y = level.rng.next_float_range(-1.6, -0.8);
        self.time = 500.0;
        self.base.metadata = level.request_metadata("Enemy/Caterpillar");
        anim::set_animation(self, level, 7, false);
        true
    }

    /// Not `EnemyBase::OnUpdate()`: its own drift (the shrinking is drawing only)
    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.base.speed.x = self.base_speed.x + ((500.0 - self.time) * 0.09).cos() * 0.5;
        self.base.speed.y = self.base_speed.y + ((500.0 - self.time) * 0.05).sin() * 0.5;
        let d = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, d, MoveType::RelativeForce, &mut params);
        let s = self.base.renderer.scale.0 - 0.0011 * time_mult;
        self.base.renderer.scale = (s, s);
        if self.time <= 0.0 {
            super::decrease_health(self, level, i32::MAX, None);
        } else {
            self.time -= time_mult;
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(player) = other.as_any().downcast_mut::<Player>() {
            if player.set_dizzy(180.0) {
                level.play_sfx(&self.base, "Dizzy", 1.0, 1.0);
            }
        }
        false
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- Fish and Dragonfly ---------------------------------------------------------------------------------------

const STATE_IDLE: i32 = 0;
const STATE_ATTACKING: i32 = 1;
const STATE_BRAKING: i32 = 2;
const STATE_RETURNING: i32 = 3;
const CB_FISH_ATTACK_END: u32 = 1;

/// `Enemies::Fish`: drifts under water and darts at a player within reach, then swims back
pub struct Fish {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: i32,
    idle_time: f32,
    attack_cooldown: f32,
    direction: Vec2,
    origin_pos: Vec2,
}

impl Fish {
    pub fn new() -> Self {
        Fish { base: ActorBase::default(), enemy: Enemy::default(), state: STATE_IDLE, idle_time: 0.0, attack_cooldown: 60.0, direction: Vec2::default(), origin_pos: Vec2::default() }
    }
}

impl Default for Fish {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Fish {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::APPLY_GRAVITATION, false);
        if !level.is_reforged {
            self.base.set(state::COLLIDE_WITH_TILESET, false);
        }
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 100;
        self.origin_pos = self.base.pos;
        self.base.metadata = level.request_metadata("Enemy/Fish");
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let water = level.water_level;
        if self.base.pos.y <= water - 160.0 {
            // "Don't move if not in water"
            return;
        }
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.pos.y < water + 8.0 {
            let target = Vec2::new(self.base.pos.x, water + 8.0);
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            movement::move_instantly(self, level, target, MoveType::AbsoluteForce, &mut params);
        }
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        self.base.set(state::CAN_JUMP, false);
        match self.state {
            STATE_ATTACKING => {
                self.base.speed.x += self.direction.x * 0.11 * time_mult;
                self.base.speed.y += self.direction.y * 0.11 * time_mult;
            }
            STATE_BRAKING => {
                // lerp(speed, speed * 0.96, timeMult)
                let (sx, sy) = (self.base.speed.x, self.base.speed.y);
                self.base.speed.x = sx + time_mult * (sx * 0.96 - sx);
                self.base.speed.y = sy + time_mult * (sy * 0.96 - sy);
                if self.base.speed.x.abs() < 0.01 && self.base.speed.y.abs() < 0.01 {
                    self.state = STATE_RETURNING;
                }
            }
            STATE_RETURNING => {
                let (dx, dy) = (self.origin_pos.x - self.base.pos.x, self.origin_pos.y - self.base.pos.y);
                if length(dx, dy) < 8.0 {
                    self.state = STATE_IDLE;
                    self.attack_cooldown = 240.0;
                } else {
                    const RETURN_SPEED: f32 = 3.0;
                    let (nx, ny) = normalized(dx, dy);
                    self.base.speed = Vec2::new(nx * RETURN_SPEED, ny * RETURN_SPEED);
                    let left = self.base.speed.x < 0.0;
                    self.base.set(state::IS_FACING_LEFT, left);
                }
            }
            _ => {
                if self.attack_cooldown < 0.0 {
                    self.attack_cooldown = 60.0;
                    for t in living_player_positions(level) {
                        let (dx, dy) = (t.x - self.base.pos.x, t.y - self.base.pos.y);
                        if length(dx, dy) < 320.0 {
                            let (nx, ny) = normalized(dx, dy);
                            self.direction = Vec2::new(nx, ny);
                            self.base.speed = Vec2::default();
                            self.base.set(state::IS_FACING_LEFT, nx < 0.0);
                            self.state = STATE_ATTACKING;
                            anim::set_transition(self, level, TRANSITION_ATTACK, false, Some(CB_FISH_ATTACK_END));
                            break;
                        }
                    }
                } else if self.idle_time < 0.0 {
                    let x = level.rng.next_float_range(-1.4, 1.4);
                    let y = level.rng.next_float_range(-2.0, 2.0);
                    self.base.speed.x = (self.base.speed.x + x) * 0.2;
                    self.base.speed.y = (self.base.speed.y + y) * 0.2;
                    self.idle_time = 20.0;
                } else {
                    self.idle_time -= time_mult;
                }
                self.attack_cooldown -= time_mult;
            }
        }
    }

    fn on_transition_callback(&mut self, id: u32, _world: &mut dyn World) {
        if id == CB_FISH_ATTACK_END {
            self.state = STATE_BRAKING;
        }
    }

    fn on_hit_wall(&mut self, _world: &mut dyn World, _time_mult: f32) {
        self.base.speed = Vec2::default();
    }
    fn on_hit_floor(&mut self, _world: &mut dyn World, _time_mult: f32) {
        self.base.speed = Vec2::default();
    }
    fn on_hit_ceiling(&mut self, _world: &mut dyn World, _time_mult: f32) {
        self.base.speed = Vec2::default();
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let (p, s) = (self.base.pos, self.base.speed);
        super::explosion::Explosion::create(level, ((p.x + s.x) as i32, (p.y + s.y) as i32, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::SmallDark, 1.0);
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

/// `Enemies::Dragonfly`: hovers and dashes at a player above the water
pub struct Dragonfly {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: i32,
    idle_time: f32,
    attack_cooldown: f32,
    direction: Vec2,
    /// `_noise` (audio only)
    noise: Option<crate::sound::SoundId>,
}

impl Dragonfly {
    pub fn new() -> Self {
        Dragonfly { base: ActorBase::default(), enemy: Enemy::default(), state: STATE_IDLE, idle_time: 0.0, attack_cooldown: 60.0, direction: Vec2::default(), noise: None }
    }
}

impl Default for Dragonfly {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Dragonfly {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::APPLY_GRAVITATION, false);
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 200;
        self.base.metadata = level.request_metadata("Enemy/Dragonfly");
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            level.sound.send(crate::sound::SoundCmd::Pause, self.noise);
            return;
        }
        self.base.set(state::CAN_JUMP, false);
        if self.attack_cooldown < 0.0 {
            self.attack_cooldown = 40.0;
            let water = level.water_level;
            for t in living_player_positions(level) {
                let (dx, dy) = (t.x - self.base.pos.x, t.y - self.base.pos.y);
                if length(dx, dy) < 320.0 && t.y < water {
                    let (nx, ny) = normalized(dx, dy);
                    self.direction = Vec2::new(nx, ny);
                    self.base.speed = Vec2::default();
                    self.base.set(state::IS_FACING_LEFT, nx < 0.0);
                    self.state = STATE_ATTACKING;
                    self.idle_time = level.rng.next_float_range(40.0, 60.0);
                    self.attack_cooldown = level.rng.next_float_range(130.0, 200.0);
                    self.noise = level.play_sfx(&self.base, "Noise", 0.6, 1.0);
                    break;
                }
            }
        } else {
            if self.state == STATE_ATTACKING {
                if self.idle_time < 0.0 {
                    self.state = STATE_BRAKING;
                    level.sound.stop(&mut self.noise);
                } else {
                    self.idle_time -= time_mult;
                    self.base.speed.x += self.direction.x * 0.14 * time_mult;
                    self.base.speed.y += self.direction.y * 0.14 * time_mult;
                }
            } else if self.state == STATE_BRAKING {
                let m = 0.88f32.powf(time_mult);
                self.base.speed.x *= m;
                self.base.speed.y *= m;
                if self.base.speed.x.abs() < 0.01 && self.base.speed.y.abs() < 0.01 {
                    self.state = STATE_IDLE;
                }
            } else if self.idle_time < 0.0 {
                let x = level.rng.next_float_range(-0.4, 0.4);
                let y = level.rng.next_float_range(-2.0, 2.0);
                self.base.speed.x = (self.base.speed.x + x) * 0.2;
                self.base.speed.y = (self.base.speed.y + y) * 0.2;
                self.idle_time = 20.0;
            } else {
                self.idle_time -= time_mult;
            }
            // "Can't fly into the water"
            if self.base.pos.y > level.water_level - 12.0 {
                self.base.speed.y = -0.4;
                self.state = STATE_IDLE;
                level.sound.stop(&mut self.noise);
            }
            self.attack_cooldown -= time_mult;
        }
        level.sound.send(crate::sound::SoundCmd::Resume, self.noise);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        level.sound.stop(&mut self.noise);
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }

    /// `~Dragonfly()`
    fn on_destroyed(&mut self, level: &mut Level) {
        level.sound.stop(&mut self.noise);
    }
}

// --- LizardFloat ----------------------------------------------------------------------------------------------

/// `LizardFloat::DefaultSpeed`
const LIZARD_FLOAT_SPEED: f32 = 1.4;
const CB_LIZARD_FLOAT_THROW: u32 = 1;
const TRANSITION_ATTACK_END: i32 = 0x4F00_0002;

/// `Enemies::LizardFloat`: a lizard on a copter that flies at the nearest player and drops bombs; hit, it
/// falls as a `Lizard` (killed by a special move, TNT or frozen, it dies) and its copter flies away or
/// vanishes
pub struct LizardFloat {
    pub base: ActorBase,
    pub enemy: Enemy,
    theme: u8,
    copter_duration: u8,
    attack_time: f32,
    move_time: f32,
    /// `_copter` (held: a `shared_ptr`)
    copter: Option<crate::level::ActorId>,
}

impl LizardFloat {
    pub fn new() -> Self {
        LizardFloat { base: ActorBase::default(), enemy: Enemy::default(), theme: 0, copter_duration: 0, attack_time: 200.0, move_time: 100.0, copter: None }
    }

    /// `_copter->DecreaseHealth(INT32_MAX); _copter = nullptr;`
    fn destroy_copter(&mut self, level: &mut Level) {
        if let Some(id) = self.copter.take() {
            if let Some(mut c) = level.take_actor(id) {
                super::decrease_health(c.as_mut(), level, i32::MAX, None);
                level.put_actor(id, c);
            }
            level.release(id);
        }
    }
}

impl Default for LizardFloat {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for LizardFloat {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.theme = details.params[0];
        self.copter_duration = details.params[1];
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.set(state::COLLIDE_WITH_TILESET, level.is_reforged);
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 200;
        self.base.metadata = level.request_metadata(if self.theme == 1 { "Enemy/LizardFloatXmas" } else { "Enemy/LizardFloat" });
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_IDLE, false);

        let mut copter = super::environment::Copter::new();
        let mut params = [0u8; 16];
        params[0] = 1;
        let p = self.base.pos;
        let details = ActivationDetails { pos: (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2), state: 0, ty: EventType::EMPTY, params };
        super::on_activated(&mut copter, level, &details);
        let id = level.add_actor(Box::new(copter));
        level.hold(id);
        self.copter = Some(id);
        true
    }

    fn on_tile_deactivated(&mut self, level: &mut Level) -> bool {
        self.destroy_copter(level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);

        if let Some(id) = self.copter {
            if let Some(mut c) = level.take_actor(id) {
                let to = Vec2::new(self.base.pos.x, self.base.pos.y + 4.0);
                let mut params = TileCollisionParams { downwards: c.base().speed.y >= 0.0, ..Default::default() };
                movement::move_instantly(c.as_mut(), level, to, MoveType::AbsoluteForce, &mut params);
                level.put_actor(id, c);
            }
        }

        if self.base.frozen_time_left > 0.0 {
            return;
        }
        self.base.set(state::CAN_JUMP, false);

        let pos = self.base.pos;
        let mut target = Vec2::new(f32::MAX, f32::MAX);
        let mut found = false;
        for t in living_player_positions(level) {
            let (dx, dy) = (pos.x - t.x, pos.y - t.y);
            let (tx, ty) = (pos.x - target.x, pos.y - target.y);
            if dx * dx + dy * dy < tx * tx + ty * ty {
                target = t;
                found = true;
            }
        }
        if found {
            let distance = length(target.x - pos.x, target.y - pos.y);
            if distance < 280.0 && self.attack_time <= 0.0 {
                anim::set_transition(self, level, TRANSITION_ATTACK, false, Some(CB_LIZARD_FLOAT_THROW));
                self.attack_time = level.rng.next_float_range(120.0, 240.0);
            }
            if distance < 360.0 && self.move_time <= 0.0 {
                let diff = normalized(target.x - pos.x, target.y - pos.y);
                let speed = normalized(self.base.speed.x + diff.0 * 0.4, self.base.speed.y + diff.1 * 0.4);
                self.base.speed.x = speed.0 * LIZARD_FLOAT_SPEED;
                self.base.speed.y = speed.1 * LIZARD_FLOAT_SPEED;
                let left = self.base.speed.x < 0.0;
                self.base.set(state::IS_FACING_LEFT, left);
                self.move_time = 8.0;
            }
            self.attack_time -= time_mult;
        }
        self.move_time -= time_mult;
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        if id == CB_LIZARD_FLOAT_THROW {
            let level = world.as_level().expect("a lizard throwing outside the level");
            let left = self.base.has(state::IS_FACING_LEFT);
            let mut params = [0u8; 16];
            params[0] = self.theme + 1;
            params[1] = left as u8;
            let p = self.base.pos;
            let pos = (p.x as i32 + if left { -30 } else { 30 }, p.y as i32 - 10, 0);
            let mut bomb = super::environment::Bomb::new();
            let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params };
            super::on_activated(&mut bomb, level, &details);
            level.add_actor(Box::new(bomb));
            anim::set_transition(self, level, TRANSITION_ATTACK_END, false, None);
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        if let Some(id) = self.copter.take() {
            if let Some(mut c) = level.take_actor(id) {
                if self.copter_duration > 0 {
                    c.as_any().downcast_mut::<super::environment::Copter>().expect("the lizard's copter").unmount(level, self.copter_duration as f32 * 60.0);
                } else {
                    super::decrease_health(c.as_mut(), level, i32::MAX, None);
                }
                level.put_actor(id, c);
            }
            level.release(id);
        }

        let mut collider = collider;
        let mut should_destroy = self.base.frozen_time_left > 0.0;
        if let Some(c) = collider.as_deref_mut() {
            let tnt = c.is_tnt() || c.is_pushable_box();
            if let Some(p) = c.as_any().downcast_ref::<Player>() {
                if p.current_special_move != SpecialMove::None {
                    should_destroy = true;
                }
            } else if tnt {
                should_destroy = true;
            }
        }
        let p = self.base.pos;
        if should_destroy {
            debris_sound_on_perish(&self.base, level, collider.as_deref_mut());
            level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
            try_generate_random_drop(&self.base, level);
        } else {
            let mut lizard = Lizard::new();
            let mut params = [0u8; 16];
            params[0] = self.theme;
            params[1] = 1;
            params[2] = self.base.has(state::IS_FACING_LEFT) as u8;
            let details = ActivationDetails { pos: (p.x as i32, p.y as i32, self.base.renderer.layer as i32), state: 0, ty: EventType::EMPTY, params };
            super::on_activated(&mut lizard, level, &details);
            level.add_actor(Box::new(lizard));
            super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::SmokeGray, 1.0);
        }
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- Fencer ---------------------------------------------------------------------------------------------------

const CB_FENCER_ATTACK_END: u32 = 1;

/// `Enemies::Fencer`: turns to a player within 100 px and now and then leaps at them (or back)
pub struct Fencer {
    pub base: ActorBase,
    pub enemy: Enemy,
    state_time: f32,
}

impl Fencer {
    pub fn new() -> Self {
        Fencer { base: ActorBase::default(), enemy: Enemy::default(), state_time: 0.0 }
    }
}

impl Default for Fencer {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Fencer {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 3);
        self.enemy.score_value = 400;
        self.base.metadata = level.request_metadata("Enemy/Fencer");
        self.base.set(state::IS_FACING_LEFT, true);
        anim::set_animation(self, level, ANIM_IDLE, false);
        place_on_ground(self, level);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        if self.base.frozen_time_left <= 0.0 {
            // FindNearestPlayer(): the first living player within 100 px
            let pos = self.base.pos;
            let target = living_player_positions(level).into_iter().find(|t| length(pos.x - t.x, pos.y - t.y) < 100.0);
            if let Some(t) = target {
                let left = pos.x > t.x;
                self.base.set(state::IS_FACING_LEFT, left);
                if self.state_time <= 0.0 {
                    let sign = if left { -1.0 } else { 1.0 };
                    self.base.speed.x = if level.rng.next_float() < 0.3 { sign * 1.8 } else { sign * -1.2 };
                    let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                    movement::move_instantly(self, level, Vec2::new(0.0, -4.0), MoveType::Relative, &mut params);
                    self.base.speed.y = if level.is_reforged { -3.0 } else { -2.0 };
                    self.base.internal_force_y = -0.5;
                    level.play_sfx(&self.base, "Attack", 1.0, 1.0);
                    anim::set_transition(self, level, TRANSITION_ATTACK, false, Some(CB_FENCER_ATTACK_END));
                    self.state_time = level.rng.next_float_range(160.0, 300.0);
                } else {
                    self.state_time -= time_mult;
                }
            }
        }
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
    }

    fn on_transition_callback(&mut self, id: u32, _world: &mut dyn World) {
        if id == CB_FENCER_ATTACK_END {
            self.base.speed.x = 0.0;
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- Sparks ---------------------------------------------------------------------------------------------------

/// `Sparks::DefaultSpeed`
const SPARKS_SPEED: f32 = 2.0;

/// `Enemies::Sparks`: a floating spark that flies at a player 100–180 px away (not into the water), passing
/// through walls; its update replaces the base one
pub struct Sparks {
    pub base: ActorBase,
    pub enemy: Enemy,
}

impl Sparks {
    pub fn new() -> Self {
        Sparks { base: ActorBase::default(), enemy: Enemy::default() }
    }
}

impl Default for Sparks {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Sparks {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::APPLY_GRAVITATION, false);
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 100;
        self.base.metadata = level.request_metadata("Enemy/Sparks");
        self.base.set(state::IS_FACING_LEFT, true);
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.on_update_hitbox();
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        super::update_frozen_state(self, level, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        let step = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, step, MoveType::RelativeForce, &mut params);

        let pos = self.base.pos;
        for pid in level.players.clone() {
            let p = level.actor(pid).unwrap_or_else(|| unimplemented!("a spark looking for a player out of its slot"));
            if p.health() <= 0 || p.base().has(state::IS_INVULNERABLE) {
                continue;
            }
            let t = p.base().pos;
            let (dx, dy) = (t.x - pos.x, t.y - pos.y);
            let len = length(dx, dy);
            if len < 180.0 && t.y < level.water_level {
                if len > 100.0 {
                    let (nx, ny) = (dx / len, dy / len);
                    // the C++ switch falls through: normal +1 +2, hard +2
                    let max_speed = SPARKS_SPEED
                        + match level.difficulty {
                            1 => 3.0,
                            2 => 2.0,
                            _ => 0.0,
                        };
                    self.base.speed.x = lerp_by_time(self.base.speed.x, nx * max_speed, 0.04, time_mult);
                    self.base.speed.y = lerp_by_time(self.base.speed.y, ny * max_speed, 0.04, time_mult);
                    let left = self.base.speed.x >= 0.0;
                    self.base.set(state::IS_FACING_LEFT, left);
                }
                return;
            }
        }
        self.base.speed.x = lerp_by_time(self.base.speed.x, 0.0, 0.04, time_mult);
        self.base.speed.y = lerp_by_time(self.base.speed.y, 0.0, 0.04, time_mult);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- Witch ----------------------------------------------------------------------------------------------------

/// `Witch::DefaultSpeed`
const WITCH_SPEED: f32 = -4.0;
const CB_WITCH_CAST: u32 = 1;
const CB_WITCH_DEATH_END: u32 = 2;
const TRANSITION_DEATH: i32 = 0x4000_000F;

/// `Enemies::Witch`: flies 100 px above a player and casts a homing `MagicBullet` that turns them into a
/// frog; then she laughs and flies off. She is never deactivated and dies with a transition.
pub struct Witch {
    pub base: ActorBase,
    pub enemy: Enemy,
    attack_time: f32,
    player_hit: bool,
}

impl Witch {
    pub fn new() -> Self {
        Witch { base: ActorBase::default(), enemy: Enemy::default(), attack_time: 0.0, player_hit: false }
    }

    /// `OnPlayerHit()`
    pub fn on_player_hit(&mut self, level: &mut Level) {
        self.player_hit = true;
        self.attack_time = 400.0;
        self.base.speed.x = if self.base.has(state::IS_FACING_LEFT) { -9.0 } else { 9.0 };
        self.base.speed.y = -0.8;
        level.play_sfx(&self.base, "Laugh", 1.0, 1.0);
    }
}

impl Default for Witch {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Witch {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::APPLY_GRAVITATION, false);
        set_health_by_difficulty(&mut self.base, level, 30);
        self.enemy.score_value = 1000;
        self.base.metadata = level.request_metadata("Enemy/Witch");
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.on_update_hitbox();
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        super::update_frozen_state(self, level, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        let step = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, step, MoveType::RelativeForce, &mut params);

        if self.player_hit {
            if self.attack_time > 0.0 {
                self.attack_time -= time_mult;
            } else {
                // EnemyBase::OnPerish(nullptr)
                add_score_to_collider(&mut self.enemy, level, None);
                super::base_on_perish(&mut self.base, level);
            }
            return;
        }
        if self.attack_time > 0.0 {
            self.attack_time -= time_mult;
        }

        for t in living_player_positions(level) {
            // "Fly above the player"
            let (dx, dy) = (self.base.pos.x - t.x, self.base.pos.y - (t.y - 100.0));
            let len = length(dx, dy);
            if self.attack_time <= 0.0 && len < 260.0 {
                self.attack_time = 450.0;
                level.play_sfx(&self.base, "MagicFire", 1.0, 1.0);
                anim::set_transition(self, level, TRANSITION_ATTACK, true, Some(CB_WITCH_CAST));
            } else if len > 20.0 && len < 500.0 {
                let (nx, ny) = (dx / len, dy / len);
                self.base.speed.x = (nx * WITCH_SPEED + self.base.speed.x) * 0.5;
                self.base.speed.y = (ny * WITCH_SPEED + self.base.speed.y) * 0.5;
                let left = self.base.speed.x < 0.0;
                self.base.set(state::IS_FACING_LEFT, left);
                return;
            }
        }
        self.base.speed = Vec2::default();
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        let level = world.as_level().expect("a witch outside the level");
        match id {
            CB_WITCH_CAST => {
                let left = self.base.has(state::IS_FACING_LEFT);
                let bx = self.base.pos.x + if left { -24.0 } else { 24.0 };
                let by = self.base.pos.y;
                let mut bullet = MagicBullet::new(self.base.id);
                let details = ActivationDetails { pos: (bx as i32, by as i32, self.base.renderer.layer as i32 + 1), state: 0, ty: EventType::EMPTY, params: [0; 16] };
                super::on_activated(&mut bullet, level, &details);
                level.add_actor(Box::new(bullet));
                super::explosion::Explosion::create(level, (bx as i32, by as i32, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::TinyDark, 1.0);
            }
            CB_WITCH_DEATH_END => {
                // EnemyBase::OnPerish(collider): the score was given already (the value is 0 now)
                add_score_to_collider(&mut self.enemy, level, None);
                super::base_on_perish(&mut self.base, level);
            }
            _ => {}
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(30, 30);
    }

    fn on_tile_deactivated(&mut self, _level: &mut Level) -> bool {
        // "Witch cannot be deactivated"
        false
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let mut collider = collider;
        particle_debris_on_perish(&self.base, level, collider.as_deref_mut());
        // "It must be done here, because the player may not exist after animation callback"
        add_score_to_collider(&mut self.enemy, level, collider);
        level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
        anim::set_transition(self, level, TRANSITION_DEATH, false, Some(CB_WITCH_DEATH_END));
        false
    }
}

/// `Witch::MagicBullet`: homes in on the nearest player for 380 frames; a player it hits becomes a frog
pub struct MagicBullet {
    pub base: ActorBase,
    /// `_owner` (a raw pointer in the C++)
    owner: crate::level::ActorId,
    time: f32,
}

impl MagicBullet {
    pub fn new(owner: crate::level::ActorId) -> Self {
        MagicBullet { base: ActorBase::default(), owner, time: 380.0 }
    }
}

impl Actor for MagicBullet {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        lights.push(super::LightEmitter::new(self.base.pos, 0.7, 0.4, 0.0, 30.0));
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::IS_INVULNERABLE | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION, false);
        self.base.health = i32::MAX;
        self.base.metadata = level.request_metadata("Enemy/Witch");
        anim::set_animation(self, level, 0x4000_0004, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let step = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, step, MoveType::RelativeForce, &mut params);
        self.on_update_hitbox();
        if self.time <= 0.0 {
            super::decrease_health(self, level, i32::MAX, None);
        } else {
            self.time -= time_mult;
            // FollowNearestPlayer()
            let pos = self.base.pos;
            let mut target: Option<Vec2> = None;
            for t in living_player_positions(level) {
                let closer = match target {
                    None => true,
                    Some(o) => {
                        let (ax, ay, bx, by) = (pos.x - t.x, pos.y - t.y, pos.x - o.x, pos.y - o.y);
                        ax * ax + ay * ay < bx * bx + by * by
                    }
                };
                if closer {
                    target = Some(t);
                }
            }
            if let Some(t) = target {
                let diff = normalized(t.x - pos.x, t.y - pos.y);
                let s = normalized(self.base.speed.x + diff.0 * 0.8, self.base.speed.y + diff.1 * 0.8);
                self.base.speed = Vec2::new(s.0 * 5.0, s.1 * 5.0);
                self.base.renderer.rotation = self.base.speed.y.atan2(self.base.speed.x);
            }
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(10, 10);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if other.as_any().is::<Player>() {
            super::decrease_health(self, level, i32::MAX, None);
            let owner = self.owner;
            let mut w = level.take_actor(owner).unwrap_or_else(|| unimplemented!("a magic bullet whose witch is gone or busy"));
            w.as_any().downcast_mut::<Witch>().expect("the bullet's witch").on_player_hit(level);
            level.put_actor(owner, w);
            let p = other.as_any().downcast_mut::<Player>().unwrap();
            p.morph_to(level, super::player::player_type::FROG);
            return true;
        }
        false
    }
}

// --- Dragon ---------------------------------------------------------------------------------------------------

const CB_DRAGON_TURN_LEFT: u32 = 1;
const CB_DRAGON_TURN_RIGHT: u32 = 2;
const CB_DRAGON_ATTACK_START: u32 = 3;
const CB_DRAGON_ATTACK_END_60: u32 = 4;
const CB_DRAGON_ATTACK_END_80: u32 = 5;

/// `Enemies::Dragon`: turns to a player within 220 px and breathes `DragonFire` in bursts
pub struct Dragon {
    pub base: ActorBase,
    pub enemy: Enemy,
    attacking: bool,
    state_time: f32,
    attack_time: f32,
}

impl Dragon {
    pub fn new() -> Self {
        Dragon { base: ActorBase::default(), enemy: Enemy::default(), attacking: false, state_time: 0.0, attack_time: 0.0 }
    }

    /// `SetAnimation(0x40000001); SetTransition(0x40000000, false, [this]() { _attacking = true; ... })`
    fn start_attack(&mut self, world: &mut dyn World) {
        anim::set_animation(self, world, 0x4000_0001, false);
        anim::set_transition(self, world, 0x4000_0000, false, Some(CB_DRAGON_ATTACK_START));
    }
}

impl Default for Dragon {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Dragon {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        // "Move the dragon down a bit to avoid being stuck in the ceiling"
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, Vec2::new(0.0, 8.0), MoveType::RelativeForce, &mut params);
        set_health_by_difficulty(&mut self.base, level, 1);
        self.enemy.score_value = 200;
        self.base.metadata = level.request_metadata("Enemy/Dragon");
        let left = level.rng.next_bool();
        self.base.set(state::IS_FACING_LEFT, left);
        anim::set_animation(self, level, ANIM_IDLE, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        let pos = self.base.pos;
        let target = living_player_positions(level).into_iter().find(|t| length(t.x - pos.x, t.y - pos.y) <= 220.0);
        if let Some(t) = target {
            if self.base.current_transition.is_none() {
                if !self.attacking {
                    if self.state_time <= 0.0 {
                        let will_face_left = pos.x > t.x;
                        if self.base.has(state::IS_FACING_LEFT) != will_face_left {
                            let cb = if will_face_left { CB_DRAGON_TURN_LEFT } else { CB_DRAGON_TURN_RIGHT };
                            anim::set_transition(self, level, TRANSITION_TURN, false, Some(cb));
                        } else {
                            self.start_attack(level);
                        }
                    }
                } else if self.state_time <= 0.0 {
                    anim::set_animation(self, level, ANIM_IDLE, false);
                    anim::set_transition(self, level, 0x4000_0002, false, Some(CB_DRAGON_ATTACK_END_60));
                } else if self.attack_time <= 0.0 {
                    let left = self.base.has(state::IS_FACING_LEFT);
                    let mut params = [0u8; 16];
                    params[0] = left as u8;
                    let fpos = (self.base.pos.x as i32 + if left { -14 } else { 14 }, self.base.pos.y as i32 - 6, 0);
                    let mut fire = DragonFire::new();
                    let details = ActivationDetails { pos: fpos, state: 0, ty: EventType::EMPTY, params };
                    super::on_activated(&mut fire, level, &details);
                    level.add_actor(Box::new(fire));
                    self.attack_time = 10.0;
                } else {
                    self.attack_time -= time_mult;
                }
            }
            self.state_time -= time_mult;
        } else if self.attacking {
            anim::set_animation(self, level, ANIM_IDLE, false);
            anim::set_transition(self, level, 0x4000_0002, false, Some(CB_DRAGON_ATTACK_END_80));
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        match id {
            CB_DRAGON_TURN_LEFT | CB_DRAGON_TURN_RIGHT => {
                self.base.set(state::IS_FACING_LEFT, id == CB_DRAGON_TURN_LEFT);
                self.start_attack(world);
            }
            CB_DRAGON_ATTACK_START => {
                self.attacking = true;
                self.state_time = 30.0;
            }
            CB_DRAGON_ATTACK_END_60 | CB_DRAGON_ATTACK_END_80 => {
                self.attacking = false;
                self.state_time = if id == CB_DRAGON_ATTACK_END_60 { 60.0 } else { 80.0 };
            }
            _ => {}
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2), super::explosion::ExplosionType::Tiny, 1.0);
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

/// `Dragon::Fire`: an `EnemyBase` flame that flies for 60 frames (shots hit it under Reforged)
pub struct DragonFire {
    pub base: ActorBase,
    pub enemy: Enemy,
    time_left: f32,
}

impl DragonFire {
    pub fn new() -> Self {
        DragonFire { base: ActorBase::default(), enemy: Enemy::default(), time_left: 0.0 }
    }
}

impl Actor for DragonFire {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        lights.push(super::LightEmitter::new(self.base.pos, 0.85, 0.6, 0.0, 30.0));
        lights.push(super::LightEmitter::new(self.base.pos, 0.2, 0.0, 0.0, 140.0));
    }
    enemy_actor_methods!();
    /// Extended: the deflect-projectiles game mode
    fn is_deflectable(&self) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        // "Collide with player ammo if Reforged"
        self.enemy.can_collide_with_shots = level.is_reforged;
        let left = details.params[0] != 0;
        self.base.set(state::IS_FACING_LEFT, left);
        self.base.metadata = level.request_metadata("Weapon/Toaster");
        anim::set_animation(self, level, 0, false);
        const BASE_SPEED: f32 = 1.6;
        self.base.speed.x = if left { -1.0 } else { 1.0 } * (BASE_SPEED + level.rng.next_float_range(0.0, 0.2));
        self.base.speed.y += level.rng.next_float_range(-0.5, 0.5);
        self.time_left = 60.0;
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.time_left <= 0.0 {
            super::decrease_health(self, level, i32::MAX, None);
        } else {
            self.time_left -= time_mult;
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- TurtleTube -----------------------------------------------------------------------------------------------

/// `TurtleTube::WaterDifference`
const TURTLE_TUBE_WATER_DIFFERENCE: f32 = -16.0;

/// `Enemies::TurtleTube`: a turtle in a rubber ring that bobs on the water surface; above the water it falls
/// with its animation paused
pub struct TurtleTube {
    pub base: ActorBase,
    pub enemy: Enemy,
    on_water: bool,
    phase: f32,
}

impl TurtleTube {
    pub fn new() -> Self {
        TurtleTube { base: ActorBase::default(), enemy: Enemy::default(), on_water: false, phase: 0.0 }
    }
}

impl Default for TurtleTube {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for TurtleTube {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        set_health_by_difficulty(&mut self.base, level, 2);
        self.enemy.score_value = 200;
        self.base.metadata = level.request_metadata("Enemy/TurtleTube");
        anim::set_animation(self, level, ANIM_IDLE, false);
        let water = level.water_level + TURTLE_TUBE_WATER_DIFFERENCE;
        if water <= self.base.pos.y {
            // "it's floating on the water"
            self.base.pos.y = water;
            self.base.set(state::APPLY_GRAVITATION, false);
            self.on_water = true;
        } else {
            self.base.renderer.anim_paused = true;
        }
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        let water = level.water_level + TURTLE_TUBE_WATER_DIFFERENCE;
        if self.on_water {
            self.base.speed.x = self.phase.sin();
            self.phase += time_mult * 0.02;
            if water < self.base.pos.y {
                self.base.pos.y = water;
                self.base.reset_path_tracking();
            } else if water > self.base.pos.y {
                self.base.speed.x = 0.0;
                self.base.set(state::APPLY_GRAVITATION, true);
                self.on_water = false;
            }
        } else if water <= self.base.pos.y {
            self.base.pos.y = water;
            self.base.reset_path_tracking();
            self.base.set(state::APPLY_GRAVITATION, false);
            self.on_water = true;
            self.base.renderer.anim_paused = false;
        } else {
            self.base.renderer.anim_paused = true;
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        plain_on_perish(&mut self.base, &mut self.enemy, level, collider)
    }
}

// --- RollingRock ----------------------------------------------------------------------------------------------

/// `Environment::RollingRock`: an `EnemyBase` boulder that waits for its `RollingRockTrigger` id, then after
/// 40 frames rolls with its trigger speed, bouncing off the tiles it probes, until it comes to rest; it
/// hurts only while rolling, rocks knock each other along and a player shoves a triggered one
pub struct RollingRock {
    pub base: ActorBase,
    pub enemy: Enemy,
    id: u8,
    trigger_speed_x: f32,
    trigger_speed_y: f32,
    delay_left: f32,
    triggered: bool,
    sound_cooldown: f32,
}

impl RollingRock {
    pub fn new() -> Self {
        RollingRock {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            id: 0,
            trigger_speed_x: 0.0,
            trigger_speed_y: 0.0,
            delay_left: 40.0,
            triggered: false,
            sound_cooldown: 0.0,
        }
    }

    /// `IsPositionEmpty(x, y)`: a 2-px box
    fn is_position_empty(&mut self, level: &mut Level, x: f32, y: f32) -> bool {
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        level.is_position_empty(self, &Aabb { l: x - 1.0, t: y - 1.0, r: x + 1.0, b: y + 1.0 }, &mut params)
    }
}

impl Default for RollingRock {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for RollingRock {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.layer = self.base.renderer.layer.wrapping_add(10);
        let p = &details.params;
        self.id = p[0];
        self.trigger_speed_x = p[1] as i8 as f32;
        self.trigger_speed_y = p[2] as i8 as f32;
        self.base.set(state::COLLIDE_WITH_SOLID_OBJECTS | state::COLLIDE_WITH_SOLID_OBJECTS_BELOW | state::IS_SOLID_OBJECT | state::IS_INVULNERABLE, true);
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.elasticity = 0.4;
        self.enemy.can_hurt_player = false;
        self.base.metadata = level.request_metadata("Object/RollingRock");
        anim::set_animation(self, level, ANIM_IDLE, false);
        // the rotation also turns the sprite's bounds (`UpdateAABB()`)
        self.base.renderer.set_rotation(self.base.pos.x + self.base.pos.y);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::update_frozen_state(self, level, time_mult);
        if self.sound_cooldown > 0.0 {
            self.sound_cooldown -= time_mult;
        }
        if self.base.frozen_time_left > 0.0 {
            return;
        }

        if self.base.has(state::APPLY_GRAVITATION) {
            // "Rock is triggered"
            let gravity = level.gravity;
            self.base.speed.x = (self.base.speed.x + self.base.external_force.x * time_mult).clamp(-3.0, 3.0) * 0.6f32.powf(time_mult);

            let (x, y) = (self.base.pos.x, self.base.pos.y);
            let up = self.is_position_empty(level, x, y - 33.0);
            let down = self.is_position_empty(level, x - 4.0, y + 36.0) && self.is_position_empty(level, x + 4.0, y + 36.0);
            let left = self.is_position_empty(level, x - 36.0, y)
                && self.is_position_empty(level, x - 19.0, y - 19.0)
                && self.is_position_empty(level, x - 4.0, y + 33.0);
            let right = self.is_position_empty(level, x + 36.0, y)
                && self.is_position_empty(level, x + 19.0, y + 19.0)
                && self.is_position_empty(level, x + 4.0, y + 33.0);

            if down {
                if self.base.pos.y > level.water_level {
                    self.base.speed.y += gravity * 0.25 * time_mult;
                } else {
                    self.base.speed.y += gravity * time_mult;
                }
            }

            if (self.base.speed.x < 0.0 && !left) || (self.base.speed.x > 0.0 && !right) {
                // "Bounce on X"
                if self.sound_cooldown <= 0.0 && self.base.speed.x.abs() > 2.0 {
                    self.sound_cooldown = 140.0;
                    level.play_sfx(&self.base, "Hit", 0.6, 0.4);
                }
                self.base.speed.x *= -0.5;
                self.base.external_force.x *= -0.5;
            }
            if (self.base.speed.y < 0.0 && !up) || (self.base.speed.y > 0.0 && !down) {
                // "Bounce on Y"
                if self.sound_cooldown <= 0.0 && self.base.speed.y.abs() > 2.0 {
                    self.sound_cooldown = 140.0;
                    level.play_sfx(&self.base, "Hit", 0.6, 0.4);
                }
                self.base.speed.y *= -0.5;
            }

            let d = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
            let mut params = TileCollisionParams::default();
            movement::move_instantly(self, level, d, MoveType::RelativeForce, &mut params);

            if self.base.speed.x.abs() < 0.2 && !down {
                self.base.speed = Vec2::default();
                self.base.external_force = Vec2::default();
                self.base.set(state::APPLY_GRAVITATION, false);
                self.enemy.can_hurt_player = false;
            }
            let r = self.base.renderer.rotation + self.base.speed.x * 0.02 * time_mult;
            self.base.renderer.set_rotation(r);
        }

        // "Trigger"
        if self.triggered && self.delay_left > 0.0 {
            self.delay_left -= time_mult;
            if self.delay_left <= 0.0 {
                self.base.set(state::APPLY_GRAVITATION, true);
                self.enemy.can_hurt_player = true;
                self.base.speed.x = self.trigger_speed_x;
                self.base.speed.y = self.trigger_speed_y;
                self.base.external_force.x = if self.trigger_speed_x < 0.0 { -4.0 } else { 4.0 };
                if self.sound_cooldown <= 0.0 {
                    self.sound_cooldown = 140.0;
                    level.play_sfx(&self.base, "Hit", 0.6, 0.4);
                }
            }
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(50, 50);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(rock) = other.as_any().downcast_mut::<RollingRock>() {
            let dx = rock.base.pos.x - self.base.pos.x;
            let dy = rock.base.pos.y - self.base.pos.y;
            let distance = length(dx, dy);
            if distance < 74.0 {
                let rel_speeds = (self.base.speed.x.abs() + rock.base.speed.x.abs()) * 0.5;
                if dx > 0.0 {
                    self.base.speed.x = -rel_speeds;
                    self.base.external_force.x = -self.base.external_force.x.abs();
                } else {
                    self.base.speed.x = rel_speeds;
                    self.base.external_force.x = self.base.external_force.x.abs();
                }
                if dx < 0.0 {
                    rock.base.speed.x = -rel_speeds;
                    rock.base.external_force.x = -rock.base.external_force.x.abs();
                } else {
                    rock.base.speed.x = rel_speeds;
                    rock.base.external_force.x = rock.base.external_force.x.abs();
                }
                if rel_speeds > 1.0 {
                    self.triggered = true;
                }
                self.base.set(state::CAN_BE_FROZEN, true);
            }
            return true;
        } else if let Some(player) = other.as_any().downcast_mut::<Player>() {
            if self.triggered {
                let dx = player.base.pos.x - self.base.pos.x;
                let dy = player.base.pos.y - self.base.pos.y;
                let distance = length(dx, dy);
                if distance < 50.0 || dy > 0.0 {
                    // relSpeeds is computed and left unused in the C++
                    if dx > 0.0 {
                        self.base.speed.x = -2.0;
                        self.base.external_force.x = -self.base.external_force.x.abs();
                    } else {
                        self.base.speed.x = 2.0;
                        self.base.external_force.x = self.base.external_force.x.abs();
                    }
                    if dy > 0.0 {
                        self.base.external_force.y -= 2.0;
                    }
                    self.base.set(state::APPLY_GRAVITATION, true);
                }
            }
        }
        enemy_on_handle_collision(self, other, level)
    }

    fn on_triggered_event(&mut self, level: &mut Level, ty: EventType, params: &[u8]) {
        if !self.triggered && ty == EventType::ROLLING_ROCK_TRIGGER && params[0] == self.id {
            self.triggered = true;
            level.shake_camera_view_near(self.base.pos, 60.0);
        }
    }
}
