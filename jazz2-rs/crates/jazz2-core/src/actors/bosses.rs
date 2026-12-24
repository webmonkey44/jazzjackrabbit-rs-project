//! `Bosses::BossBase` and the JJ2 bosses built on it (Jazz2/Actors/Enemies/Bosses).
//!
//! A boss waits, drawn or not, until a player walks into `AreaActivateBoss`; the level then calls its
//! `OnActivatedBoss()` and shows its health bar. When its health runs out the level ends (see
//! `Level::update_level`). If the player dies first, the boss goes away and its event tile is reset.

use super::enemies::{add_score_to_collider, enemy_actor_methods, enemy_on_handle_collision, handle_blinking, length, start_blinking, Enemy};
use super::movement::{self, MoveType};
use super::{anim, state, ActivationDetails, Actor, ActorBase, DynActor, Vec2, World};
use crate::event_type::EventType;
use crate::level::Level;
use crate::tiles::TileCollisionParams;

/// `BossBase::SetHealthByDifficulty()`: under Reforged each extra player adds half (up to 20 of them), then
/// `EnemyBase`'s
pub fn set_health_by_difficulty(a: &mut ActorBase, level: &Level, health: i32) {
    let mut health = health;
    if level.is_reforged {
        let extra = (level.players.len() as i32 - 1).clamp(0, 20);
        let multiplier = 1.0 + extra as f32 * 0.5;
        health = (health as f32 * multiplier) as i32;
    }
    super::enemies::set_health_by_difficulty(a, level, health);
}

/// `BossBase::OnPlayerDied()` (`on_deactivated` is the boss's `OnDeactivatedBoss()`): a boss from the event
/// map goes away and its tile can spawn it again
pub fn boss_on_player_died(a: &mut ActorBase, level: &mut Level, on_deactivated: impl FnOnce(&mut Level)) -> bool {
    if a.state & (state::IS_CREATED_FROM_EVENT_MAP | state::IS_FROM_GENERATOR) == 0 {
        return false;
    }
    let (x, y) = a.origin_tile;
    if a.has(state::IS_FROM_GENERATOR) {
        level.reset_generator(x, y);
    }
    level.deactivate(x, y);
    on_deactivated(level);
    a.state |= state::IS_DESTROYED | state::SKIP_PER_PIXEL_COLLISIONS;
    true
}

/// The nearest living player by `SqrLength()` (the first of equals), as the bosses look for one
fn nearest_player_sqr(level: &mut Level, pos: Vec2) -> Option<Vec2> {
    let mut found = None;
    let mut target = Vec2::new(f32::MAX, f32::MAX);
    for t in super::enemies::living_player_positions(level) {
        let (dx, dy) = (pos.x - t.x, pos.y - t.y);
        let (tx, ty) = (pos.x - target.x, pos.y - target.y);
        if dx * dx + dy * dy < tx * tx + ty * ty {
            target = t;
            found = Some(t);
        }
    }
    found
}

/// The `Actor` methods every boss shares (`BossBase`'s overrides, after `EnemyBase`'s)
macro_rules! boss_actor_methods {
    () => {
        enemy_actor_methods!();
        fn is_boss(&self) -> bool {
            true
        }
        /// "Boss cannot be deactivated"
        fn on_tile_deactivated(&mut self, _level: &mut Level) -> bool {
            false
        }
    };
}

// --- Bilsy ----------------------------------------------------------------------------------------------------

const BILSY_STATE_TRANSITION: i32 = -1;
const BILSY_STATE_WAITING: i32 = 0;
const BILSY_STATE_WAITING2: i32 = 1;

/// Bilsy's transitions (`(AnimState)1073741824` and on)
const BILSY_APPEAR: i32 = 0x4000_0000;
const BILSY_DISAPPEAR: i32 = 0x4000_0001;
const BILSY_THROW: i32 = 0x4000_0002;
const BILSY_THROW_END: i32 = 0x4000_0003;
const BILSY_FIREBALL: i32 = 0x4000_0004;

const CB_BILSY_THROW: u32 = 1;
const CB_BILSY_THROW_END: u32 = 2;
const CB_BILSY_TELEPORT: u32 = 3;
const CB_BILSY_APPEARED: u32 = 4;

/// `Bosses::Bilsy`: teleports to a random spot near where it was placed, faces the nearest player and throws
/// a homing fireball, then vanishes again
pub struct Bilsy {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: i32,
    state_time: f32,
    theme: u8,
    end_text: u8,
    origin_pos: Vec2,
}

impl Bilsy {
    pub fn new() -> Self {
        Bilsy { base: ActorBase::default(), enemy: Enemy::default(), state: BILSY_STATE_TRANSITION, state_time: 0.0, theme: 0, end_text: 0, origin_pos: Vec2::default() }
    }

    fn metadata_path(theme: u8) -> &'static str {
        if theme == 1 { "Boss/BilsyXmas" } else { "Boss/Bilsy" }
    }

    /// `Teleport()`
    fn teleport(&mut self, level: &mut Level) {
        for _ in 0..20 {
            // GCC evaluates the `Vector2f(x, y)` arguments right to left: y draws first
            let y = self.origin_pos.y + level.rng.next_float_range(-240.0, 240.0);
            let x = self.origin_pos.x + level.rng.next_float_range(-320.0, 320.0);
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            if movement::move_instantly(self, level, Vec2::new(x, y), MoveType::Absolute, &mut params) {
                break;
            }
        }
        self.on_update_hitbox();
        let mut j = 60;
        loop {
            let go = j > 0;
            j -= 1;
            if !go {
                break;
            }
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            if !movement::move_instantly(self, level, Vec2::new(0.0, 4.0), MoveType::Relative, &mut params) {
                break;
            }
        }
        loop {
            let go = j > 0;
            j -= 1;
            if !go {
                break;
            }
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            if !movement::move_instantly(self, level, Vec2::new(0.0, 1.0), MoveType::Relative, &mut params) {
                break;
            }
        }
        if let Some(t) = nearest_player_sqr(level, self.base.pos) {
            self.base.set(state::IS_FACING_LEFT, t.x < self.base.pos.x);
        }
        // (drawn again: drawing only)
        self.state = BILSY_STATE_TRANSITION;
        anim::set_transition(self, level, BILSY_APPEAR, false, Some(CB_BILSY_APPEARED));
        level.play_sfx(&self.base, "Appear", 0.8, 1.0);
    }
}

impl Default for Bilsy {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Bilsy {
    boss_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.theme = details.params[0];
        self.end_text = details.params[1];
        self.origin_pos = self.base.pos;
        self.enemy.score_value = 3000;
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata(Self::metadata_path(self.theme));
        anim::set_animation(self, level, 0, false);
        // (not drawn until it teleports in: drawing only)
        true
    }

    fn on_activated_boss(&mut self, level: &mut Level) -> bool {
        set_health_by_difficulty(&mut self.base, level, 120);
        self.teleport(level);
        true
    }

    fn on_player_died(&mut self, level: &mut Level) -> bool {
        boss_on_player_died(&mut self.base, level, |_| {})
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        // EnemyBase::OnUpdate()
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        match self.state {
            BILSY_STATE_WAITING => {
                if self.state_time <= 0.0 {
                    let facing_player = if level.difficulty < 2 {
                        let left = self.base.has(state::IS_FACING_LEFT);
                        nearest_player_sqr(level, self.base.pos).is_some_and(|t| (t.x < self.base.pos.x) == left)
                    } else {
                        true
                    };
                    if facing_player {
                        self.state = BILSY_STATE_TRANSITION;
                        anim::set_transition(self, level, BILSY_THROW, false, Some(CB_BILSY_THROW));
                    } else {
                        self.state = BILSY_STATE_WAITING2;
                        self.state_time = 30.0;
                    }
                }
            }
            BILSY_STATE_WAITING2 => {
                if self.state_time <= 0.0 {
                    self.base.set(state::CAN_BE_FROZEN, false);
                    if level.difficulty < 2 {
                        self.enemy.can_hurt_player = false;
                    }
                    level.play_sfx(&self.base, "Disappear", 0.8, 1.0);
                    self.state = BILSY_STATE_TRANSITION;
                    anim::set_transition(self, level, BILSY_DISAPPEAR, false, Some(CB_BILSY_TELEPORT));
                }
            }
            _ => {}
        }
        self.state_time -= time_mult;
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        let level = world.as_level().expect("Bilsy outside the level");
        match id {
            CB_BILSY_THROW => {
                level.play_sfx(&self.base, "ThrowFireball", 1.0, 1.0);
                let left = self.base.has(state::IS_FACING_LEFT);
                let x = self.base.pos.x as i32 + if left { -26 } else { 26 };
                let y = self.base.pos.y as i32 - 20;
                let mut params = [0u8; 16];
                params[0] = self.theme;
                params[1] = left as u8;
                let mut fireball = BilsyFireball::new();
                let details = ActivationDetails { pos: (x, y, self.base.renderer.layer as i32 + 2), state: 0, ty: EventType::EMPTY, params };
                super::on_activated(&mut fireball, level, &details);
                level.add_actor(Box::new(fireball));
                anim::set_transition(self, level, BILSY_THROW_END, false, Some(CB_BILSY_THROW_END));
            }
            CB_BILSY_THROW_END => {
                self.state = BILSY_STATE_WAITING2;
                self.state_time = 30.0;
            }
            CB_BILSY_TELEPORT => self.teleport(level),
            CB_BILSY_APPEARED => {
                self.base.set(state::CAN_BE_FROZEN, true);
                if level.difficulty < 2 {
                    self.enemy.can_hurt_player = true;
                }
                self.state = BILSY_STATE_WAITING;
                self.state_time = 30.0;
            }
            _ => {}
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(20, 60);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let mut collider = collider;
        super::enemies::particle_debris_on_perish(&self.base, level, collider.as_deref_mut());
        level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
        level.show_level_text(self.end_text as u32, -1, '\0');
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Bilsy::Fireball`: flies for 90 frames, turning towards the nearest player, and bursts on one
pub struct BilsyFireball {
    pub base: ActorBase,
    pub enemy: Enemy,
    time_left: f32,
}

impl BilsyFireball {
    pub fn new() -> Self {
        BilsyFireball { base: ActorBase::default(), enemy: Enemy::default(), time_left: 0.0 }
    }

    /// `FollowNearestPlayer()` (by `Length()`)
    fn follow_nearest_player(&mut self, level: &mut Level) {
        let pos = self.base.pos;
        let mut found = None;
        let mut target = Vec2::new(f32::MAX, f32::MAX);
        for t in super::enemies::living_player_positions(level) {
            if length(pos.x - t.x, pos.y - t.y) < length(pos.x - target.x, pos.y - target.y) {
                target = t;
                found = Some(t);
            }
        }
        if let Some(t) = found {
            let (dx, dy) = super::enemies::normalized(t.x - pos.x, t.y - pos.y);
            let (sx, sy) = super::enemies::normalized(self.base.speed.x + dx * 0.4, self.base.speed.y + dy * 0.4);
            self.base.speed.x = sx * 4.0;
            self.base.speed.y = sy * 4.0;
            if self.base.speed.x < 0.0 {
                self.base.set(state::IS_FACING_LEFT, true);
                self.base.renderer.set_rotation((-self.base.speed.y).atan2(-self.base.speed.x));
            } else {
                self.base.set(state::IS_FACING_LEFT, false);
                self.base.renderer.set_rotation(self.base.speed.y.atan2(self.base.speed.x));
            }
        }
    }
}

impl Default for BilsyFireball {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for BilsyFireball {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        lights.push(super::LightEmitter::new(self.base.pos, 0.85, 0.4, 0.0, 30.0));
    }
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
    fn is_deflectable(&self) -> bool {
        true
    }
    fn can_hurt_player(&self) -> bool {
        self.enemy.can_hurt_player && self.base.frozen_time_left <= 0.0
    }
    fn can_collide_with_shots(&self) -> bool {
        self.enemy.can_collide_with_shots
    }
    fn can_cause_damage(&self, _level: &Level, _collider: &DynActor) -> bool {
        !self.base.has(state::IS_INVULNERABLE) && self.enemy.can_collide_with_shots
    }
    fn on_health_changed(&mut self, _level: &mut Level, _collider: Option<&mut DynActor>) {
        start_blinking(&mut self.enemy, &mut self.base);
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let theme = details.params[0];
        self.base.set(state::IS_FACING_LEFT, details.params[1] != 0);
        self.time_left = 90.0;
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        self.enemy.can_collide_with_shots = false;
        self.base.health = i32::MAX;
        self.base.speed.x = if self.base.has(state::IS_FACING_LEFT) { -4.0 } else { 4.0 };
        self.base.speed.y = 2.0;
        self.base.metadata = level.request_metadata(Bilsy::metadata_path(theme));
        anim::set_animation(self, level, BILSY_FIREBALL, false);
        level.play_sfx(&self.base, "FireStart", 1.0, 1.0);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let d = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, d, MoveType::RelativeForce, &mut params);
        if self.time_left <= 0.0 {
            super::decrease_health(self, level, i32::MAX, None);
        } else {
            self.time_left -= time_mult;
            self.follow_nearest_player(level);
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(18, 18);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if other.as_any().is::<super::player::Player>() {
            super::decrease_health(self, level, i32::MAX, None);
        }
        super::base_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        let (x, y) = ((p.x + self.base.speed.x) as i32, (p.y + self.base.speed.y) as i32);
        super::explosion::Explosion::create(level, (x, y, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::Rf, 1.0);
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- TurtleBoss -----------------------------------------------------------------------------------------------

const TURTLE_STATE_TRANSITION: i32 = -1;
const TURTLE_STATE_WAITING: i32 = 0;
const TURTLE_STATE_WALKING1: i32 = 1;
const TURTLE_STATE_WALKING2: i32 = 2;
const TURTLE_STATE_ATTACKING: i32 = 3;

/// `AnimState::Walk`; the boss's transitions and the mace (`(AnimState)1073741824` and on)
const ANIM_WALK: i32 = 0x0000_0001;
const TURTLE_ATTACK_START: i32 = 0x4000_0000;
const TURTLE_ATTACK_SWING: i32 = 0x4000_0001;
const TURTLE_ATTACK_END: i32 = 0x4000_0002;
const TURTLE_MACE: i32 = 0x4000_0003;

const CB_TURTLE_SPAWN_MACE: u32 = 1;
const CB_TURTLE_ATTACKING: u32 = 2;
const CB_TURTLE_FOLLOW: u32 = 3;

/// `Mace::TotalTime`
const MACE_TOTAL_TIME: f32 = 60.0;

/// `Bosses::TurtleBoss`: walks towards the nearest player, stops to throw its mace, which flies out and comes
/// back; perishing, it leaves its shell
pub struct TurtleBoss {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: i32,
    state_time: f32,
    end_text: u8,
    origin_pos: Vec2,
    /// `_mace` (a `shared_ptr`: held)
    mace: Option<crate::level::ActorId>,
    mace_time: f32,
}

impl TurtleBoss {
    pub fn new() -> Self {
        TurtleBoss {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            state: TURTLE_STATE_WAITING,
            state_time: 0.0,
            end_text: 0,
            origin_pos: Vec2::default(),
            mace: None,
            mace_time: 0.0,
        }
    }

    /// `FollowNearestPlayer(newState, time)`
    fn follow_nearest_player(&mut self, level: &mut Level, new_state: i32, time: f32) {
        if let Some(t) = nearest_player_sqr(level, self.base.pos) {
            self.state = new_state;
            self.state_time = time;
            self.base.set(state::IS_FACING_LEFT, t.x < self.base.pos.x);
            self.base.speed.x = if self.base.has(state::IS_FACING_LEFT) { -1.6 } else { 1.6 };
            anim::set_animation(self, level, ANIM_WALK, false);
        }
    }

    /// `_mace->DecreaseHealth(INT32_MAX); _mace = nullptr;`
    fn drop_mace(&mut self, level: &mut Level) {
        if let Some(m) = self.mace.take() {
            if let Some(mut mace) = level.take_actor(m) {
                super::decrease_health(mace.as_mut(), level, i32::MAX, None);
                level.put_actor(m, mace);
            }
            level.release(m);
        }
    }
}

impl Default for TurtleBoss {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for TurtleBoss {
    boss_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.end_text = details.params[1];
        self.origin_pos = self.base.pos;
        self.enemy.score_value = 5000;
        self.base.metadata = level.request_metadata("Boss/TurtleBoss");
        anim::set_animation(self, level, 0, false);
        self.base.set(state::IS_FACING_LEFT, true);
        true
    }

    fn on_activated_boss(&mut self, level: &mut Level) -> bool {
        set_health_by_difficulty(&mut self.base, level, 100);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        let origin = self.origin_pos;
        movement::move_instantly(self, level, origin, MoveType::AbsoluteForce, &mut params);
        let time = level.rng.next_float_range(120.0, 160.0);
        self.follow_nearest_player(level, TURTLE_STATE_WALKING1, time);
        true
    }

    fn on_player_died(&mut self, level: &mut Level) -> bool {
        boss_on_player_died(&mut self.base, level, |_| {})
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        // EnemyBase::OnUpdate()
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        match self.state {
            TURTLE_STATE_WALKING1 => {
                if self.state_time <= 0.0 {
                    self.follow_nearest_player(level, TURTLE_STATE_WALKING2, 16.0);
                } else if { let sx = self.base.speed.x; !super::enemies::can_move_to_position(self, level, sx, 0.0) } {
                    let left = self.base.has(state::IS_FACING_LEFT);
                    self.base.set(state::IS_FACING_LEFT, !left);
                    self.base.speed.x = -self.base.speed.x;
                }
            }
            TURTLE_STATE_WALKING2 => {
                if self.state_time <= 0.0 {
                    self.base.speed.x = 0.0;
                    level.play_sfx(&self.base, "AttackStart", 1.0, 1.0);
                    self.state = TURTLE_STATE_TRANSITION;
                    anim::set_animation(self, level, 0, false);
                    anim::set_transition(self, level, TURTLE_ATTACK_START, false, Some(CB_TURTLE_SPAWN_MACE));
                } else if { let sx = self.base.speed.x; !super::enemies::can_move_to_position(self, level, sx, 0.0) } {
                    self.base.speed.x = 0.0;
                    anim::set_animation(self, level, 0, false);
                }
            }
            TURTLE_STATE_ATTACKING => {
                self.mace_time -= time_mult;
                if self.mace_time <= 0.0 && self.mace.is_some() {
                    self.drop_mace(level);
                    anim::set_transition(self, level, TURTLE_ATTACK_END, false, Some(CB_TURTLE_FOLLOW));
                }
            }
            _ => {}
        }
        self.state_time -= time_mult;
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        let level = world.as_level().expect("the turtle boss outside the level");
        match id {
            CB_TURTLE_SPAWN_MACE => {
                let p = self.base.pos;
                let mut mace = TurtleMace::new();
                let details = ActivationDetails { pos: (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), state: 0, ty: EventType::EMPTY, params: [0; 16] };
                super::on_activated(&mut mace, level, &details);
                let m = level.add_actor(Box::new(mace));
                level.hold(m);
                if let Some(old) = self.mace.replace(m) {
                    level.release(old);
                }
                anim::set_transition(self, level, TURTLE_ATTACK_SWING, false, Some(CB_TURTLE_ATTACKING));
            }
            CB_TURTLE_ATTACKING => {
                self.state = TURTLE_STATE_ATTACKING;
                self.state_time = 10.0;
                self.mace_time = 480.0;
            }
            CB_TURTLE_FOLLOW => {
                let time = level.rng.next_float_range(80.0, 160.0);
                self.follow_nearest_player(level, TURTLE_STATE_WALKING1, time);
            }
            _ => {}
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if self.state == TURTLE_STATE_ATTACKING && self.state_time <= 0.0 && self.mace == Some(other.base().id) && other.as_any().is::<TurtleMace>() {
            super::decrease_health(other, level, i32::MAX, None);
            let m = self.mace.take().unwrap();
            level.release(m);
            level.play_sfx(&self.base, "AttackEnd", 1.0, 1.0);
            anim::set_transition(self, level, TURTLE_ATTACK_END, false, Some(CB_TURTLE_FOLLOW));
            return true;
        }
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        let shell_speed_y: f32 = if p.y > level.water_level {
            -0.65
        } else if level.is_reforged {
            -1.1
        } else {
            -0.98
        };
        let mut params = [0u8; 16];
        params[0..4].copy_from_slice(&(self.base.speed.x * 1.1f32).to_le_bytes());
        params[4..8].copy_from_slice(&shell_speed_y.to_le_bytes());
        params[8] = 2;
        let details = ActivationDetails { pos: (p.x as i32, p.y as i32, self.base.renderer.layer as i32), state: 0, ty: EventType::TURTLE_SHELL, params };
        let mut shell = super::enemies::TurtleShell::new();
        super::on_activated(&mut shell, level, &details);
        level.add_actor(Box::new(shell));
        super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2), super::explosion::ExplosionType::SmokeGray, 1.0);
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
        level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
        level.show_level_text(self.end_text as u32, -1, '\0');
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }

    /// `~TurtleBoss()`: the mace goes with it
    fn on_destroyed(&mut self, level: &mut Level) {
        self.drop_mace(level);
    }
}

/// `TurtleBoss::Mace`: flies out towards the nearest player (at most 500 px) for half its time, then eases
/// back to where it was thrown from
pub struct TurtleMace {
    pub base: ActorBase,
    pub enemy: Enemy,
    origin_pos: Vec2,
    returning: bool,
    return_time: f32,
    target_speed: Vec2,
    /// `_sound`: the looping swing
    sound: Option<crate::sound::SoundId>,
}

impl TurtleMace {
    pub fn new() -> Self {
        TurtleMace { base: ActorBase::default(), enemy: Enemy::default(), origin_pos: Vec2::default(), returning: false, return_time: 0.0, target_speed: Vec2::default(), sound: None }
    }

    /// `FollowNearestPlayer()`
    fn follow_nearest_player(&mut self, level: &mut Level) {
        if let Some(t) = nearest_player_sqr(level, self.base.pos) {
            self.base.set(state::IS_FACING_LEFT, t.x < self.origin_pos.x);
            self.return_time = MACE_TOTAL_TIME / 2.0;
            let (mut dx, mut dy) = (t.x - self.origin_pos.x, t.y - self.origin_pos.y);
            let len = length(dx, dy);
            if len > 500.0 {
                dx = dx * 500.0 / len;
                dy = dy * 500.0 / len;
            }
            self.base.speed.x = dx / self.return_time;
            self.base.speed.y = dy / self.return_time;
        }
    }
}

impl Default for TurtleMace {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for TurtleMace {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        self.enemy.can_collide_with_shots = false;
        self.base.health = i32::MAX;
        self.base.metadata = level.request_metadata("Boss/TurtleBoss");
        anim::set_animation(self, level, TURTLE_MACE, false);
        self.origin_pos = self.base.pos;
        self.follow_nearest_player(level);
        self.sound = level.play_sfx(&self.base, "Mace", 0.7, 1.0);
        level.sound.send(|id| crate::sound::SoundCmd::Looping(id, true), self.sound);
        true
    }

    fn on_destroyed(&mut self, level: &mut Level) {
        level.sound.stop(&mut self.sound);
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let d = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, d, MoveType::RelativeForce, &mut params);
        let p = self.base.pos;
        level.sound.send(|id| crate::sound::SoundCmd::Position(id, p), self.sound);
        if self.returning {
            let (dx, dy) = (self.target_speed.x - self.base.speed.x, self.target_speed.y - self.base.speed.y);
            if dx * dx + dy * dy > 1.0 {
                self.base.speed.x += dx * 0.04;
                self.base.speed.y += dy * 0.04;
            }
        } else if self.return_time > 0.0 {
            self.return_time -= time_mult;
        } else {
            self.returning = true;
            let h = MACE_TOTAL_TIME / 2.0;
            self.target_speed = Vec2::new((self.origin_pos.x - self.base.pos.x) / h, (self.origin_pos.y - self.base.pos.y) / h);
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(18, 18);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- Robot and DevanRemote ------------------------------------------------------------------------------------

const ROBOT_STATE_TRANSITION: i32 = -1;
const ROBOT_STATE_WAITING: i32 = 0;
const ROBOT_STATE_COPTER: i32 = 1;
const ROBOT_STATE_RUNNING1: i32 = 2;
const ROBOT_STATE_RUNNING2: i32 = 3;
const ROBOT_STATE_PREPARING_TO_RUN: i32 = 4;

/// `AnimState::Run`; the robot's transitions (`(AnimState)1073741824` and on)
const ANIM_RUN: i32 = 0x0000_0002;
const ROBOT_ATTACK_START: i32 = 0x4000_0000;
const ROBOT_SHOOT: i32 = 0x4000_0001;
const ROBOT_ATTACK_END: i32 = 0x4000_0002;
const ROBOT_SPIKE_BALL: i32 = 0x4000_0003;
const ROBOT_COPTER: i32 = 0x4000_0004;
const ROBOT_LANDING: i32 = 0x4000_0005;
/// `AnimState::TransitionWarpOut`
const TRANSITION_WARP_OUT: i32 = 0x4000_0014;

const CB_ROBOT_LANDED: u32 = 1;
const CB_ROBOT_START_SHOOTING: u32 = 2;
const CB_ROBOT_SHOT: u32 = 3;
const CB_ROBOT_RAN: u32 = 4;
const CB_DEVAN_REMOTE_GONE: u32 = 5;

/// `Bosses::Robot`: not a boss itself; `DevanRemote` activates it. It drops in from above, runs at the
/// nearest player and stops to shoot one to three spike balls
pub struct Robot {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: i32,
    state_time: f32,
    shots: i32,
    origin_pos: Vec2,
}

impl Robot {
    pub fn new() -> Self {
        Robot { base: ActorBase::default(), enemy: Enemy::default(), state: ROBOT_STATE_WAITING, state_time: 0.0, shots: 0, origin_pos: Vec2::default() }
    }

    /// `Activate()`
    pub fn activate(&mut self, level: &mut Level) {
        super::enemies::set_health_by_difficulty(&mut self.base, level, 100);
        self.state = ROBOT_STATE_COPTER;
        let origin = self.origin_pos;
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, origin, MoveType::Absolute, &mut params);
        anim::set_animation(self, level, ROBOT_COPTER, false);
    }

    /// `Deactivate()`
    pub fn deactivate(&mut self) {
        self.state = ROBOT_STATE_WAITING;
    }

    /// `FollowNearestPlayer(newState, time)`
    fn follow_nearest_player(&mut self, level: &mut Level, new_state: i32, time: f32) {
        if let Some(t) = nearest_player_sqr(level, self.base.pos) {
            self.state = new_state;
            self.state_time = time;
            self.base.set(state::IS_FACING_LEFT, t.x < self.base.pos.x);
            let mult = level.rng.next_float_range(0.6, 0.9);
            self.base.speed.x = (if self.base.has(state::IS_FACING_LEFT) { -3.0 } else { 3.0 }) * mult;
            if let Some(d) = self.base.current_animation.and_then(|i| self.base.metadata.as_ref().map(|m| m.animations[i].anim_duration)) {
                self.base.renderer.anim_duration = d / mult;
            }
            level.play_sfx(&self.base, "Run", 1.0, 1.0);
            anim::set_animation(self, level, ANIM_RUN, false);
        }
    }

    /// `Shoot()`
    fn shoot(&mut self, level: &mut Level) {
        if self.state == ROBOT_STATE_WAITING {
            return;
        }
        let p = self.base.pos;
        let mut params = [0u8; 16];
        params[0] = self.base.has(state::IS_FACING_LEFT) as u8;
        let mut ball = RobotSpikeBall::new();
        let details = ActivationDetails { pos: (p.x as i32, p.y as i32 - 32, 0), state: 0, ty: EventType::EMPTY, params };
        super::on_activated(&mut ball, level, &details);
        level.add_actor(Box::new(ball));
        self.shots -= 1;
        level.play_sfx(&self.base, "Attack", 1.0, 1.0);
        anim::set_transition(self, level, ROBOT_SHOOT, false, Some(CB_ROBOT_SHOT));
    }

    /// `Run()`
    fn run(&mut self, level: &mut Level) {
        if self.state == ROBOT_STATE_WAITING {
            return;
        }
        level.play_sfx(&self.base, "AttackEnd", 1.0, 1.0);
        anim::set_transition(self, level, ROBOT_ATTACK_END, false, Some(CB_ROBOT_RAN));
    }
}

impl Default for Robot {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Robot {
    enemy_actor_methods!(custom_health_changed);

    /// `EnemyBase::OnHealthChanged()`, then 1 to 3 pieces of debris (their states from the game's generator)
    fn on_health_changed(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) {
        start_blinking(&mut self.enemy, &mut self.base);
        let n = level.rng.next_range(1, 4);
        for _ in 0..n {
            let st = level.rng.fast(100, 109) as i32;
            level.tile_map.create_sprite_debris_of(&self.base, st, 1);
        }
        level.play_sfx(&self.base, "Shrapnel", 1.0, 1.0);
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.enemy.score_value = 2000;
        self.origin_pos = Vec2::new(self.base.pos.x, self.base.pos.y - 300.0);
        self.base.metadata = level.request_metadata("Boss/Robot");
        anim::set_animation(self, level, 0, false);
        self.base.set(state::IS_FACING_LEFT, true);
        // (not drawn until activated: drawing only)
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        match self.state {
            ROBOT_STATE_COPTER => {
                if self.base.has(state::CAN_JUMP) {
                    self.base.speed.y = 0.0;
                    self.state = ROBOT_STATE_TRANSITION;
                    anim::set_transition(self, level, ROBOT_LANDING, false, Some(CB_ROBOT_LANDED));
                } else {
                    self.base.speed.y -= (if level.is_reforged { 0.27 } else { 0.21 }) * time_mult;
                }
            }
            ROBOT_STATE_RUNNING1 => {
                if self.state_time <= 0.0 {
                    // GCC evaluates the arguments right to left: the time draws first
                    let time = level.rng.next_float_range(10.0, 30.0);
                    let next = if level.rng.next_float() < 0.65 { ROBOT_STATE_RUNNING1 } else { ROBOT_STATE_RUNNING2 };
                    self.follow_nearest_player(level, next, time);
                }
            }
            ROBOT_STATE_RUNNING2 => {
                if self.state_time <= 0.0 {
                    self.base.speed.x = 0.0;
                    self.state = ROBOT_STATE_TRANSITION;
                    level.play_sfx(&self.base, "AttackStart", 1.0, 1.0);
                    anim::set_animation(self, level, 0, false);
                    anim::set_transition(self, level, ROBOT_ATTACK_START, false, Some(CB_ROBOT_START_SHOOTING));
                }
            }
            ROBOT_STATE_PREPARING_TO_RUN => {
                if self.state_time <= 0.0 {
                    let time = level.rng.next_float_range(10.0, 30.0);
                    self.follow_nearest_player(level, ROBOT_STATE_RUNNING1, time);
                }
            }
            _ => {}
        }
        self.state_time -= time_mult;
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        let level = world.as_level().expect("the robot outside the level");
        match id {
            CB_ROBOT_LANDED => {
                let time = level.rng.next_float_range(20.0, 40.0);
                self.follow_nearest_player(level, ROBOT_STATE_RUNNING1, time);
            }
            CB_ROBOT_START_SHOOTING => {
                self.shots = level.rng.next_range(1, 4) as i32;
                self.shoot(level);
            }
            CB_ROBOT_SHOT => {
                if self.shots > 0 {
                    level.play_sfx(&self.base, "AttackShutter", 1.0, 1.0);
                    self.shoot(level);
                } else {
                    self.run(level);
                }
            }
            CB_ROBOT_RAN => {
                self.state = ROBOT_STATE_PREPARING_TO_RUN;
                self.state_time = 10.0;
            }
            _ => {}
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
        // the pieces' states come from the game's generator
        for _ in 0..8 {
            let st = level.rng.fast(100, 109) as i32;
            level.tile_map.create_sprite_debris_of(&self.base, st, 1);
        }
        level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Robot::SpikeBall`: flies straight on and bursts on whatever tile it meets
pub struct RobotSpikeBall {
    pub base: ActorBase,
    pub enemy: Enemy,
}

impl RobotSpikeBall {
    pub fn new() -> Self {
        RobotSpikeBall { base: ActorBase::default(), enemy: Enemy::default() }
    }

    fn burst(&mut self, world: &mut dyn World) {
        let level = world.as_level().expect("a spike ball outside the level");
        super::decrease_health(self, level, i32::MAX, None);
    }
}

impl Default for RobotSpikeBall {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for RobotSpikeBall {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        lights.push(super::LightEmitter::new(self.base.pos, 0.1, 0.8, 0.0, 22.0));
    }
    enemy_actor_methods!();
    /// Extended: the deflect-projectiles game mode
    fn is_deflectable(&self) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.set(state::IS_FACING_LEFT, details.params[0] != 0);
        self.base.set(state::IS_INVULNERABLE | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::CAN_BE_FROZEN, false);
        self.enemy.can_collide_with_shots = false;
        self.base.health = i32::MAX;
        self.base.speed.x = if self.base.has(state::IS_FACING_LEFT) { -8.0 } else { 8.0 };
        self.base.metadata = level.request_metadata("Boss/Robot");
        anim::set_animation(self, level, ROBOT_SPIKE_BALL, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(8, 8);
    }

    fn on_hit_floor(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.burst(world);
    }
    fn on_hit_wall(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.burst(world);
    }
    fn on_hit_ceiling(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.burst(world);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        let (x, y) = ((p.x + self.base.speed.x) as i32, (p.y + self.base.speed.y) as i32);
        super::explosion::Explosion::create(level, (x, y, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::SmallDark, 1.0);
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Bosses::DevanRemote`: Devan on a screen; activated, it switches on the first `Robot` in the level and
/// mirrors its health for the boss bar, then warps out when the robot is beaten
pub struct DevanRemote {
    pub base: ActorBase,
    pub enemy: Enemy,
    intro_text: u8,
    end_text: u8,
    /// `_robot` (a `shared_ptr`: held)
    robot: Option<crate::level::ActorId>,
}

impl DevanRemote {
    pub fn new() -> Self {
        DevanRemote { base: ActorBase::default(), enemy: Enemy::default(), intro_text: 0, end_text: 0, robot: None }
    }

    /// `_robot->Deactivate(); _robot = nullptr;`
    fn drop_robot(&mut self, level: &mut Level) {
        if let Some(r) = self.robot.take() {
            match level.actor(r).and_then(|a| a.as_any().downcast_mut::<Robot>()) {
                Some(robot) => robot.deactivate(),
                None => unimplemented!("the robot out of its slot when Devan lets it go"),
            }
            level.release(r);
        }
    }
}

impl Default for DevanRemote {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for DevanRemote {
    boss_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.intro_text = details.params[1];
        self.end_text = details.params[2];
        self.base.set(state::COLLIDE_WITH_OTHER_ACTORS | state::CAN_BE_FROZEN, false);
        self.base.metadata = level.request_metadata("Boss/DevanRemote");
        anim::set_animation(self, level, 0, false);
        self.base.set(state::IS_FACING_LEFT, true);
        true
    }

    fn on_activated_boss(&mut self, level: &mut Level) -> bool {
        level.show_level_text(self.intro_text as u32, -1, '\0');
        for id in level.actors.clone() {
            let Some(mut a) = level.take_actor(id) else { continue };
            if let Some(robot) = a.as_any().downcast_mut::<Robot>() {
                robot.activate(level);
                // "Copy health to Devan to enable HealthBar"
                self.base.health = robot.base.health;
                self.base.max_health = robot.base.max_health;
                level.put_actor(id, a);
                level.hold(id);
                self.robot = Some(id);
                break;
            }
            level.put_actor(id, a);
        }
        true
    }

    fn on_player_died(&mut self, level: &mut Level) -> bool {
        self.drop_robot(level);
        boss_on_player_died(&mut self.base, level, |_| {})
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if let Some(r) = self.robot {
            let robot_health = level.actor(r).map(|a| a.base().health).unwrap_or_else(|| unimplemented!("the robot out of its slot"));
            if robot_health <= 0 {
                self.robot = None;
                level.release(r);
                self.base.health = 1;
                level.show_level_text(self.end_text as u32, -1, '|');
                level.play_sfx(&self.base, "WarpOut", 1.0, 1.0);
                anim::set_transition(self, level, TRANSITION_WARP_OUT, false, Some(CB_DEVAN_REMOTE_GONE));
            } else {
                self.base.health = robot_health;
            }
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        let level = world.as_level().expect("Devan outside the level");
        if id == CB_DEVAN_REMOTE_GONE {
            super::decrease_health(self, level, i32::MAX, None);
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }

    /// `~DevanRemote()`: the robot is switched off
    fn on_destroyed(&mut self, level: &mut Level) {
        self.drop_robot(level);
    }
}

// --- Queen ----------------------------------------------------------------------------------------------------

const QUEEN_STATE_TRANSITION: i32 = -1;
const QUEEN_STATE_WAITING: i32 = 0;
const QUEEN_STATE_IDLE_TO_SCREAM: i32 = 1;
const QUEEN_STATE_IDLE_TO_STOMP: i32 = 2;
const QUEEN_STATE_IDLE_TO_BACKSTEP: i32 = 3;
const QUEEN_STATE_DEAD: i32 = 4;
const QUEEN_STATE_SCREAMING: i32 = 5;

/// `AnimState::Fall`; the queen's transitions and the brick (`(AnimState)1073741824` and on)
const ANIM_FALL: i32 = 0x0000_0008;
const QUEEN_SCREAM: i32 = 0x4000_0000;
const QUEEN_STOMP: i32 = 0x4000_0001;
const QUEEN_STEP: i32 = 0x4000_0002;
const QUEEN_LEDGE: i32 = 0x4000_0003;
const QUEEN_RECOVER: i32 = 0x4000_0004;
const QUEEN_BRICK: i32 = 0x4000_0005;
const QUEEN_STOMP_END: i32 = 0x4000_0006;

const CB_QUEEN_SCREAMED: u32 = 1;
const CB_QUEEN_STOMP: u32 = 2;
const CB_QUEEN_STOMPED: u32 = 3;
const CB_QUEEN_STEPPED_BACK: u32 = 4;
const CB_QUEEN_ON_LEDGE: u32 = 5;
const CB_QUEEN_RECOVERED: u32 = 6;
const CB_QUEEN_STEPPED_FORWARD: u32 = 7;

/// `Bosses::Queen`: an invulnerable, solid boss with an invisible solid block on her head. She screams the
/// players back (open to shots meanwhile), stomps bricks down onto one, and steps back when hit twice in a
/// scream; on the ledge a hit drops her off. A spring throws her out of the level
pub struct Queen {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: i32,
    state_time: f32,
    end_text: u8,
    last_health: i32,
    queued_backstep: bool,
    step_size: f32,
    origin_pos: Vec2,
    /// `_block` (a `shared_ptr`: held)
    block: Option<crate::level::ActorId>,
}

impl Queen {
    pub fn new() -> Self {
        Queen {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            state: QUEEN_STATE_WAITING,
            state_time: 0.0,
            end_text: 0,
            last_health: 0,
            queued_backstep: false,
            step_size: 0.0,
            origin_pos: Vec2::default(),
            block: None,
        }
    }
}

impl Default for Queen {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Queen {
    boss_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.end_text = details.params[1];
        self.base.pos.y -= 8.0;
        self.origin_pos = self.base.pos;
        self.enemy.can_hurt_player = false;
        self.base.set(state::IS_INVULNERABLE | state::IS_SOLID_OBJECT | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::CAN_BE_FROZEN, false);
        self.base.health = i32::MAX;
        self.base.max_health = i32::MAX;
        self.enemy.score_value = 0;
        self.last_health = self.base.health;
        self.step_size = 0.3;
        match level.difficulty {
            0 => self.step_size *= 1.3,
            2 => self.step_size *= 0.7,
            _ => {}
        }
        self.base.metadata = level.request_metadata("Boss/Queen");
        anim::set_animation(self, level, 0, false);
        // "Invisible block above the queen"
        let p = self.base.pos;
        let mut block = QueenBlock::new();
        let details = ActivationDetails { pos: (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 1), state: 0, ty: EventType::EMPTY, params: [0; 16] };
        super::on_activated(&mut block, level, &details);
        let b = level.add_actor(Box::new(block));
        level.hold(b);
        self.block = Some(b);
        true
    }

    fn on_activated_boss(&mut self, level: &mut Level) -> bool {
        let origin = self.origin_pos;
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, origin, MoveType::AbsoluteForce, &mut params);
        self.state = QUEEN_STATE_WAITING;
        true
    }

    fn on_player_died(&mut self, level: &mut Level) -> bool {
        boss_on_player_died(&mut self.base, level, |_| {})
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        use crate::content::level::destruct_type;
        let mut params = TileCollisionParams {
            destruct_type: destruct_type::WEAPON | destruct_type::SPEED,
            downwards: self.base.speed.y >= 0.0,
            used_weapon_type: 0,
            weapon_strength: 1,
            ..Default::default()
        };
        movement::try_standard_movement(self, level, time_mult, &mut params);
        self.on_update_hitbox();
        if params.tiles_destroyed > 0 {
            level.shake_camera_view_near(self.base.pos, 20.0);
        }
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);

        if let Some(b) = self.block {
            let to = Vec2::new(self.base.pos.x, self.base.pos.y - 32.0);
            let mut block = level.take_actor(b).expect("the queen's block out of its slot");
            let mut params = TileCollisionParams { downwards: block.base().speed.y >= 0.0, ..Default::default() };
            movement::move_instantly(block.as_mut(), level, to, MoveType::AbsoluteForce, &mut params);
            level.put_actor(b, block);
        }

        match self.state {
            QUEEN_STATE_WAITING => {
                // "Waiting for player to enter the arena"
                let p = self.base.pos;
                let aabb = crate::tiles::Aabb { l: p.x - 300.0, t: p.y - 120.0, r: p.x + 60.0, b: p.y + 120.0 };
                let mut found = false;
                level.find_collision_actors_by_aabb(Some(self), &aabb, |_, _, other| {
                    if other.as_any().is::<super::player::Player>() {
                        found = true;
                        return false;
                    }
                    true
                });
                if found {
                    self.state = QUEEN_STATE_IDLE_TO_SCREAM;
                    self.state_time = 260.0;
                }
            }
            QUEEN_STATE_IDLE_TO_SCREAM => {
                // "Scream towards the player"
                if self.state_time <= 0.0 {
                    self.last_health = self.base.health;
                    self.base.set(state::IS_INVULNERABLE, false);
                    self.state = QUEEN_STATE_SCREAMING;
                    level.play_sfx(&self.base, "Scream", 1.0, 1.0);
                    anim::set_transition(self, level, QUEEN_SCREAM, false, Some(CB_QUEEN_SCREAMED));
                }
            }
            QUEEN_STATE_IDLE_TO_STOMP => {
                if self.state_time <= 0.0 {
                    self.state = QUEEN_STATE_TRANSITION;
                    anim::set_transition(self, level, QUEEN_STOMP, false, Some(CB_QUEEN_STOMP));
                }
            }
            QUEEN_STATE_IDLE_TO_BACKSTEP => {
                if self.state_time <= 0.0 {
                    if self.queued_backstep {
                        self.queued_backstep = false;
                        // "2 hits by player while screaming, step backwards"
                        self.base.speed.x = self.step_size;
                        self.state = QUEEN_STATE_TRANSITION;
                        anim::set_transition(self, level, QUEEN_STEP, false, Some(CB_QUEEN_STEPPED_BACK));
                    } else {
                        self.state = QUEEN_STATE_IDLE_TO_SCREAM;
                        self.state_time = level.rng.next_float_range(150.0, 180.0);
                    }
                }
            }
            QUEEN_STATE_DEAD => {
                // "Thrown away by spring"
                if self.state_time <= 0.0 {
                    super::decrease_health(self, level, i32::MAX, None);
                }
            }
            QUEEN_STATE_SCREAMING => {
                // the players' moves look for solid objects: she is one
                level.lend(self);
                for pid in level.players.clone() {
                    let mut p = level.take_actor(pid).unwrap_or_else(|| unimplemented!("the queen pushing a player out of its slot"));
                    if p.health() > 0 {
                        let mut params = TileCollisionParams { downwards: p.base().speed.y >= 0.0, ..Default::default() };
                        movement::move_instantly(p.as_mut(), level, Vec2::new(-1.5 * time_mult, 0.0), MoveType::Relative, &mut params);
                        // (HandlePlayerPushed(): multiplayer only)
                    }
                    level.put_actor(pid, p);
                }
                level.unlend();
            }
            _ => {}
        }
        self.state_time -= time_mult;
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        let level = world.as_level().expect("the queen outside the level");
        match id {
            CB_QUEEN_SCREAMED => {
                self.state = if level.rng.next_float() < 0.8 { QUEEN_STATE_IDLE_TO_STOMP } else { QUEEN_STATE_IDLE_TO_BACKSTEP };
                self.state_time = level.rng.next_float_range(65.0, 85.0);
                self.base.set(state::IS_INVULNERABLE, true);
                if self.last_health - self.base.health >= 2 {
                    self.queued_backstep = true;
                }
            }
            CB_QUEEN_STOMP => {
                level.play_sfx(&self.base, "Stomp", 1.0, 1.0);
                anim::set_transition(self, level, QUEEN_STOMP_END, false, Some(CB_QUEEN_STOMPED));
            }
            CB_QUEEN_STOMPED => {
                self.state = QUEEN_STATE_IDLE_TO_BACKSTEP;
                self.state_time = level.rng.next_float_range(70.0, 80.0);
                let players = level.players.clone();
                if players.is_empty() {
                    return;
                }
                let mut target = Vec2::default();
                for _ in 0..5 {
                    let pid = players[level.rng.next_range(0, players.len() as u32) as usize];
                    let p = level.actor(pid).unwrap_or_else(|| unimplemented!("the queen aiming at a player out of its slot"));
                    target = p.base().pos;
                    if p.health() > 0 {
                        break;
                    }
                }
                let x = (target.x + level.rng.next_float_range(-50.0, 50.0)) as i32;
                let y = (self.base.pos.y - 200.0) as i32;
                let mut brick = QueenBrick::new();
                let details = ActivationDetails { pos: (x, y, self.base.renderer.layer as i32 - 20), state: 0, ty: EventType::EMPTY, params: [0; 16] };
                super::on_activated(&mut brick, level, &details);
                level.add_actor(Box::new(brick));
                level.shake_camera_view_near(self.base.pos, 20.0);
            }
            CB_QUEEN_STEPPED_BACK => {
                self.base.speed.x = 0.0;
                // "Check it it's on the ledge"
                let p = self.base.pos;
                let aabb1 = crate::tiles::Aabb { l: p.x - 10.0, t: p.y + 24.0, r: p.x - 6.0, b: p.y + 28.0 };
                let aabb2 = crate::tiles::Aabb { l: p.x + 6.0, t: p.y + 24.0, r: p.x + 10.0, b: p.y + 28.0 };
                let mut params = TileCollisionParams { downwards: true, ..Default::default() };
                let on_ledge = !level.is_position_empty(self, &aabb1, &mut params) && level.is_position_empty(self, &aabb2, &mut params);
                if on_ledge {
                    self.last_health = self.base.health;
                    self.base.set(state::IS_INVULNERABLE, false);
                    // "It's on the ledge"
                    self.state = QUEEN_STATE_TRANSITION;
                    anim::set_transition(self, level, QUEEN_LEDGE, false, Some(CB_QUEEN_ON_LEDGE));
                } else {
                    self.state = QUEEN_STATE_IDLE_TO_SCREAM;
                    self.state_time = level.rng.next_float_range(160.0, 200.0);
                }
            }
            CB_QUEEN_ON_LEDGE => {
                self.base.set(state::IS_INVULNERABLE, true);
                if self.last_health - self.base.health >= 1 {
                    // "Fall off the ledge"
                    self.base.speed.x = 2.2;
                    anim::set_animation(self, level, ANIM_FALL, false);
                } else {
                    // "Recover, step forward"
                    anim::set_transition(self, level, QUEEN_RECOVER, false, Some(CB_QUEEN_RECOVERED));
                }
            }
            CB_QUEEN_RECOVERED => {
                self.base.speed.x = self.step_size * -1.3;
                anim::set_transition(self, level, QUEEN_STEP, false, Some(CB_QUEEN_STEPPED_FORWARD));
            }
            CB_QUEEN_STEPPED_FORWARD => {
                self.base.speed.x = 0.0;
                self.state = QUEEN_STATE_IDLE_TO_SCREAM;
                self.state_time = level.rng.next_float_range(150.0, 180.0);
            }
            _ => {}
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(spring) = other.as_any().downcast_mut::<super::spring::Spring>() {
            // "Collide only with hitbox"
            if anim::overlaps(&self.base.aabb_inner, &spring.base.aabb_inner) {
                let force = spring.activate(level);
                let sign = if force.x + force.y > 0.0 { 1.0 } else { -1.0 };
                if force.x.abs() > 0.0 {
                    self.base.speed.x = (4.0 + force.x.abs()) * sign;
                    self.base.external_force.x = force.x;
                } else if force.y.abs() > 0.0 {
                    self.base.speed.y = (4.0 + force.y.abs()) * sign;
                    self.base.external_force.y = force.y;
                } else {
                    return enemy_on_handle_collision(self, other, level);
                }
                self.base.set(state::CAN_JUMP, false);
                anim::set_animation(self, level, ANIM_FALL, false);
                level.play_sfx(&self.base, "Spring", 1.0, 1.0);
                if self.state != QUEEN_STATE_DEAD {
                    level.show_level_text(self.end_text as u32, -1, '\0');
                    self.state = QUEEN_STATE_DEAD;
                    self.state_time = 50.0;
                }
            }
        }
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }

    /// `~Queen()`: the block goes too
    fn on_destroyed(&mut self, level: &mut Level) {
        if let Some(b) = self.block.take() {
            if let Some(a) = level.actor(b) {
                a.base_mut().state |= state::IS_DESTROYED;
            }
            level.release(b);
        }
    }
}

/// `Queen::Brick`: falls through the tiles onto the players and breaks after 50 frames
pub struct QueenBrick {
    pub base: ActorBase,
    pub enemy: Enemy,
    time_left: f32,
}

impl QueenBrick {
    pub fn new() -> Self {
        QueenBrick { base: ActorBase::default(), enemy: Enemy::default(), time_left: 0.0 }
    }
}

impl Default for QueenBrick {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for QueenBrick {
    enemy_actor_methods!();
    /// Extended: the deflect-projectiles game mode
    fn is_deflectable(&self) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.time_left = 50.0;
        self.base.set(state::IS_INVULNERABLE | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::COLLIDE_WITH_TILESET, false);
        self.base.metadata = level.request_metadata("Boss/Queen");
        anim::set_animation(self, level, QUEEN_BRICK, false);
        level.play_sfx(&self.base, "BrickFalling", 0.3, 1.0);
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
        let mut collider = collider;
        if collider.is_some() {
            super::enemies::particle_debris_on_perish(&self.base, level, collider.as_deref_mut());
        }
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Queen::InvisibleBlock`: a solid box the queen keeps on her head; it does nothing itself
pub struct QueenBlock {
    pub base: ActorBase,
}

impl QueenBlock {
    pub fn new() -> Self {
        QueenBlock { base: ActorBase::default() }
    }
}

impl Default for QueenBlock {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for QueenBlock {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::IS_SOLID_OBJECT | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::COLLIDE_WITH_TILESET, false);
        self.base.health = i32::MAX;
        self.base.metadata = level.request_metadata("Boss/Queen");
        anim::set_animation(self, level, 0, false);
        true
    }

    /// "Nothing to update"
    fn on_update(&mut self, _level: &mut Level, _time_mult: f32) {}
}

// --- Uterus ---------------------------------------------------------------------------------------------------

const UTERUS_STATE_TRANSITION: i32 = -1;
const UTERUS_STATE_WAITING: i32 = 0;
const UTERUS_STATE_OPEN: i32 = 1;
const UTERUS_STATE_CLOSED: i32 = 2;
const UTERUS_SHIELD_PART_COUNT: usize = 6;

/// The uterus's animations and transitions (`(AnimState)1073741824` and on)
const UTERUS_CLOSING: i32 = 0x4000_0000;
const UTERUS_CLOSED: i32 = 0x4000_0001;
const UTERUS_OPENING: i32 = 0x4000_0002;
const UTERUS_SHIELD: i32 = 0x4000_0003;

const CB_UTERUS_CLOSED: u32 = 1;
const CB_UTERUS_OPENED: u32 = 2;

/// `Bosses::Uterus`: circles above the nearest player behind six orbiting shield parts, opening and closing,
/// and spawns crabs while open. Shot, a shield part drops away for a while; with none left it is open to shots
/// whenever it is open
pub struct Uterus {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: i32,
    state_time: f32,
    end_text: u8,
    /// `_shields` (`shared_ptr`s: held)
    shields: [Option<crate::level::ActorId>; UTERUS_SHIELD_PART_COUNT],
    origin_pos: Vec2,
    last_pos: Vec2,
    spawn_crab_time: f32,
    angle_phase: f32,
    has_shield: bool,
}

impl Uterus {
    pub fn new() -> Self {
        Uterus {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            state: UTERUS_STATE_WAITING,
            state_time: 0.0,
            end_text: 0,
            shields: [None; UTERUS_SHIELD_PART_COUNT],
            origin_pos: Vec2::default(),
            last_pos: Vec2::default(),
            spawn_crab_time: 0.0,
            angle_phase: 0.0,
            has_shield: false,
        }
    }

    /// `FollowNearestPlayer(timeMult)` (by `Length()`): `_lastPos`, the centre it circles, drifts to 100 px
    /// above the player
    fn follow_nearest_player(&mut self, level: &mut Level, time_mult: f32) {
        let pos = self.base.pos;
        let mut found = None;
        let mut target = Vec2::new(f32::MAX, f32::MAX);
        for t in super::enemies::living_player_positions(level) {
            if length(pos.x - t.x, pos.y - t.y) < length(pos.x - target.x, pos.y - target.y) {
                target = t;
                found = Some(t);
            }
        }
        if let Some(mut t) = found {
            t.y -= 100.0;
            let (dx, dy) = (t.x - self.last_pos.x, t.y - self.last_pos.y);
            if length(dx, dy) > 40.0 {
                let (nx, ny) = super::enemies::normalized(dx, dy);
                let (sx, sy) = super::enemies::normalized(self.base.speed.x + nx * 0.4, self.base.speed.y + ny * 0.4);
                let mut mult = (if self.has_shield { 0.8 } else { 2.0 }) * time_mult;
                match level.difficulty {
                    0 => mult *= 0.8,
                    2 => mult *= 1.1,
                    _ => {}
                }
                self.last_pos.x += sx * mult;
                self.last_pos.y += sy * mult;
            }
        }
    }
}

impl Default for Uterus {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Uterus {
    boss_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.end_text = details.params[1];
        self.origin_pos = self.base.pos;
        self.last_pos = self.base.pos;
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS | state::IS_INVULNERABLE, true);
        self.base.set(state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        self.enemy.score_value = 3000;
        self.base.metadata = level.request_metadata("Boss/Uterus");
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_activated_boss(&mut self, level: &mut Level) -> bool {
        set_health_by_difficulty(&mut self.base, level, 50);
        let origin = self.origin_pos;
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, origin, MoveType::AbsoluteForce, &mut params);
        self.state = UTERUS_STATE_OPEN;
        self.state_time = 240.0;
        self.spawn_crab_time = 500.0;
        self.has_shield = true;
        let p = self.base.pos;
        for i in 0..UTERUS_SHIELD_PART_COUNT {
            let mut part = UterusShieldPart::new();
            part.phase = std::f32::consts::TAU * i as f32 / UTERUS_SHIELD_PART_COUNT as f32;
            let details = ActivationDetails { pos: (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), state: 0, ty: EventType::EMPTY, params: [0; 16] };
            super::on_activated(&mut part, level, &details);
            let id = level.add_actor(Box::new(part));
            level.hold(id);
            if let Some(old) = self.shields[i].replace(id) {
                level.release(old);
            }
        }
        true
    }

    fn on_player_died(&mut self, level: &mut Level) -> bool {
        boss_on_player_died(&mut self.base, level, |_| {})
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.on_update_hitbox();
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        match self.state {
            UTERUS_STATE_OPEN => {
                if self.state_time <= 0.0 {
                    level.play_sfx(&self.base, "Closing", 1.0, 1.0);
                    self.state = UTERUS_STATE_TRANSITION;
                    anim::set_animation(self, level, UTERUS_CLOSED, false);
                    anim::set_transition(self, level, UTERUS_CLOSING, false, Some(CB_UTERUS_CLOSED));
                }
                if self.spawn_crab_time <= 0.0 {
                    let force = level.rng.next_float_range(-15.0, 15.0);
                    // ("TODO: Implement Crab spawn animation")
                    let p = self.base.pos;
                    let mut crab = super::enemies::Crab::new();
                    let details = ActivationDetails { pos: (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 4), state: 0, ty: EventType::EMPTY, params: [0; 16] };
                    super::on_activated(&mut crab, level, &details);
                    crab.base.external_force.x += force;
                    level.add_actor(Box::new(crab));
                    self.spawn_crab_time = if self.has_shield { level.rng.next_float_range(160.0, 220.0) } else { level.rng.next_float_range(120.0, 200.0) };
                } else {
                    self.spawn_crab_time -= time_mult;
                }
            }
            UTERUS_STATE_CLOSED => {
                if self.state_time <= 0.0 {
                    level.play_sfx(&self.base, "Opening", 1.0, 1.0);
                    self.state = UTERUS_STATE_TRANSITION;
                    anim::set_animation(self, level, 0, false);
                    anim::set_transition(self, level, UTERUS_OPENING, false, Some(CB_UTERUS_OPENED));
                }
            }
            _ => {}
        }
        self.state_time -= time_mult;

        if self.state != UTERUS_STATE_WAITING {
            self.follow_nearest_player(level, time_mult);
            self.angle_phase += time_mult * 0.02;
            self.base.renderer.set_rotation(std::f32::consts::FRAC_PI_2 + super::sin_approx(self.angle_phase) * 0.2);
            let pos = Vec2::new(self.last_pos.x + super::cos_approx(self.angle_phase) * 60.0, self.last_pos.y + super::sin_approx(self.angle_phase) * 60.0);
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            movement::move_instantly(self, level, pos, MoveType::AbsoluteForce, &mut params);

            if self.has_shield {
                let mut shield_count = 0;
                for i in 0..UTERUS_SHIELD_PART_COUNT {
                    let Some(id) = self.shields[i] else { continue };
                    let mut part = level.take_actor(id).expect("a shield part out of its slot");
                    if part.base().health > 0 {
                        let s = part.as_any().downcast_mut::<UterusShieldPart>().unwrap();
                        if s.fall_time <= 0.0 {
                            let a = self.angle_phase + s.phase;
                            let to = Vec2::new(pos.x + super::cos_approx(a) * 50.0, pos.y + super::sin_approx(a) * 50.0);
                            let mut params = TileCollisionParams { downwards: s.base.speed.y >= 0.0, ..Default::default() };
                            movement::move_instantly(s, level, to, MoveType::AbsoluteForce, &mut params);
                            s.recover(a);
                        }
                        shield_count += 1;
                        level.put_actor(id, part);
                    } else {
                        level.put_actor(id, part);
                        self.shields[i] = None;
                        level.release(id);
                    }
                }
                if shield_count == 0 {
                    self.has_shield = false;
                    self.base.set(state::IS_INVULNERABLE, self.state != UTERUS_STATE_OPEN);
                }
            }
        }
        self.on_update_hitbox();
    }

    fn on_transition_callback(&mut self, id: u32, _world: &mut dyn World) {
        match id {
            CB_UTERUS_CLOSED => {
                self.state = UTERUS_STATE_CLOSED;
                self.state_time = 280.0;
                self.base.set(state::IS_INVULNERABLE, true);
            }
            CB_UTERUS_OPENED => {
                self.state = UTERUS_STATE_OPEN;
                self.state_time = 280.0;
                self.base.set(state::IS_INVULNERABLE, self.has_shield);
            }
            _ => {}
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(38, 60);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::SmokePoof, 1.0);
        super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2), super::explosion::ExplosionType::Rf, 1.0);
        let mut collider = collider;
        super::enemies::particle_debris_on_perish(&self.base, level, collider.as_deref_mut());
        level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
        level.show_level_text(self.end_text as u32, -1, '\0');
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }

    /// `~Uterus()`: the shield parts left are destroyed, then the `_shields` array lets them go, last first
    /// (members are destroyed in reverse)
    fn on_destroyed(&mut self, level: &mut Level) {
        for id in self.shields.iter().flatten() {
            if let Some(a) = level.actor(*id) {
                a.base_mut().state |= state::IS_DESTROYED;
            }
        }
        for i in (0..UTERUS_SHIELD_PART_COUNT).rev() {
            if let Some(id) = self.shields[i].take() {
                level.release(id);
            }
        }
    }
}

/// `Uterus::ShieldPart`: orbits the uterus; a shot knocks it loose to fall for 400 frames
pub struct UterusShieldPart {
    pub base: ActorBase,
    pub enemy: Enemy,
    pub phase: f32,
    pub fall_time: f32,
}

impl UterusShieldPart {
    pub fn new() -> Self {
        UterusShieldPart { base: ActorBase::default(), enemy: Enemy::default(), phase: 0.0, fall_time: 0.0 }
    }

    /// `Recover(phase)`
    fn recover(&mut self, phase: f32) {
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::APPLY_GRAVITATION, false);
        self.base.renderer.set_rotation(phase);
    }
}

impl Default for UterusShieldPart {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for UterusShieldPart {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::APPLY_GRAVITATION, false);
        self.enemy.can_collide_with_shots = false;
        self.base.elasticity = 0.3;
        self.base.health = 3;
        self.base.metadata = level.request_metadata("Boss/Uterus");
        anim::set_animation(self, level, UTERUS_SHIELD, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::update_frozen_state(self, level, time_mult);
        if self.fall_time > 0.0 {
            super::base_on_update(self, level, time_mult);
            handle_blinking(&mut self.enemy, &mut self.base, time_mult);
            self.fall_time -= time_mult;
        } else {
            handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(6, 6);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(strength) = other.shot_strength() {
            super::decrease_health(self, level, strength, Some(other));
            self.fall_time = 400.0;
            self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::APPLY_GRAVITATION, true);
            if self.base.has(state::CAN_BE_FROZEN) {
                super::handle_frozen_state_change(self, other, level);
            }
            return true;
        }
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let mut collider = collider;
        super::enemies::particle_debris_on_perish(&self.base, level, collider.as_deref_mut());
        level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
        let p = self.base.pos;
        super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::Tiny, 1.0);
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- Bubba ----------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum BubbaState {
    Transition,
    Waiting,
    Jumping,
    Falling,
    Tornado,
    Dying,
}

/// `AnimState::Jump`, `Shoot`, `TransitionFallToIdle`, `TransitionShootToIdle`, `TransitionDeath`; Bubba's own
/// (`(AnimState)1073741825` and on)
const ANIM_JUMP: i32 = 0x0000_0004;
const ANIM_SHOOT: i32 = 0x0000_0010;
const TRANSITION_FALL_TO_IDLE: i32 = 0x4000_0002;
const TRANSITION_SHOOT_TO_IDLE: i32 = 0x4000_0004;
const TRANSITION_DEATH: i32 = 0x4000_000F;
const BUBBA_JUMP_START: i32 = 0x4000_0001;
const BUBBA_TORNADO_START: i32 = 0x4000_0006;
const BUBBA_TORNADO: i32 = 0x4000_0007;
const BUBBA_TORNADO_END: i32 = 0x4000_0008;
const BUBBA_TORNADO_FALL: i32 = 0x4000_0009;
const BUBBA_FIREBALL: i32 = 0x4000_000A;

const CB_BUBBA_LANDED: u32 = 1;
const CB_BUBBA_SNEEZE: u32 = 2;
const CB_BUBBA_FOLLOW: u32 = 3;
const CB_BUBBA_TORNADO_ENDED: u32 = 4;
const CB_BUBBA_TORNADO_STARTED: u32 = 5;
const CB_BUBBA_DEAD: u32 = 6;

/// `Bosses::Bubba`: jumps towards the nearest player; landed, he sneezes a fireball, whirls at the player as a
/// tornado, or jumps again
pub struct Bubba {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: BubbaState,
    state_time: f32,
    tornado_cooldown: f32,
    end_text: u8,
    /// the tornado transition's captured `diff`
    tornado_diff: Vec2,
    /// `_tornadoNoise`
    tornado_noise: Option<crate::sound::SoundId>,
}

impl Bubba {
    pub fn new() -> Self {
        Bubba {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            state: BubbaState::Waiting,
            state_time: 0.0,
            tornado_cooldown: 120.0,
            end_text: 0,
            tornado_diff: Vec2::default(),
            tornado_noise: None,
        }
    }

    /// `FollowNearestPlayer()`: a jump towards the nearest player (or, one time in five, either way)
    fn follow_nearest_player(&mut self, level: &mut Level) {
        let mut found = false;
        let is_facing_left;
        let r = level.rng.next_float();
        if r < 0.1 {
            found = true;
            is_facing_left = true;
        } else if r > 0.9 {
            found = true;
            is_facing_left = false;
        } else {
            let pos = self.base.pos;
            let mut target = Vec2::new(f32::MAX, f32::MAX);
            for t in super::enemies::living_player_positions(level) {
                if length(pos.x - t.x, pos.y - t.y) < length(pos.x - target.x, pos.y - target.y) {
                    target = t;
                    found = true;
                }
            }
            is_facing_left = target.x < pos.x;
        }
        if found {
            self.state = BubbaState::Jumping;
            self.state_time = 26.0;
            self.base.set(state::IS_FACING_LEFT, is_facing_left);
            self.base.speed.x = if is_facing_left { -1.3 } else { 1.3 };
            self.base.speed.y = -5.5;
            self.base.internal_force_y = -0.8;
            level.play_sfx(&self.base, "Jump", 1.0, 1.0);
            anim::set_transition(self, level, BUBBA_JUMP_START, false, None);
            anim::set_animation(self, level, ANIM_JUMP, false);
        }
    }

    /// `TornadoToNearestPlayer()`
    fn tornado_to_nearest_player(&mut self, level: &mut Level) {
        if let Some(t) = nearest_player_sqr(level, self.base.pos) {
            self.state = BubbaState::Tornado;
            self.state_time = 60.0;
            self.base.set(state::COLLIDE_WITH_TILESET_REDUCED | state::APPLY_GRAVITATION, false);
            self.tornado_diff = Vec2::new(t.x - self.base.pos.x, t.y - self.base.pos.y);
            self.tornado_noise = level.play_sfx(&self.base, "Tornado", 1.0, 1.0);
            anim::set_transition(self, level, BUBBA_TORNADO_START, false, Some(CB_BUBBA_TORNADO_STARTED));
        }
    }
}

impl Default for Bubba {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Bubba {
    boss_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.end_text = details.params[1];
        self.enemy.score_value = 4000;
        self.base.set(state::COLLIDE_WITH_TILESET_REDUCED, true);
        self.base.metadata = level.request_metadata("Boss/Bubba");
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_activated_boss(&mut self, level: &mut Level) -> bool {
        set_health_by_difficulty(&mut self.base, level, 93);
        self.follow_nearest_player(level);
        true
    }

    fn on_player_died(&mut self, level: &mut Level) -> bool {
        boss_on_player_died(&mut self.base, level, |_| {})
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.tornado_cooldown > 0.0 {
            self.tornado_cooldown -= time_mult;
        }
        // "Process level bounds"
        let (bx, _, bw, _) = level.level_bounds;
        if self.base.pos.x < bx as f32 {
            self.base.pos.x = bx as f32;
        } else if self.base.pos.x > (bx + bw) as f32 {
            self.base.pos.x = (bx + bw) as f32;
        }
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        match self.state {
            BubbaState::Jumping => {
                if self.base.speed.y >= 0.0 {
                    self.state = BubbaState::Falling;
                    anim::set_animation(self, level, ANIM_FALL, false);
                }
            }
            BubbaState::Falling => {
                if self.base.has(state::CAN_JUMP) {
                    self.base.speed.y = 0.0;
                    self.base.speed.x = 0.0;
                    self.state = BubbaState::Transition;
                    anim::set_transition(self, level, TRANSITION_FALL_TO_IDLE, false, Some(CB_BUBBA_LANDED));
                }
            }
            BubbaState::Tornado => {
                if self.state_time <= 0.0 {
                    let (min, max) = match level.difficulty {
                        0 => (600.0, 1200.0),
                        2 => (60.0, 480.0),
                        _ => (300.0, 600.0),
                    };
                    self.tornado_cooldown = level.rng.next_float_range(min, max);
                    self.state = BubbaState::Transition;
                    anim::set_transition(self, level, BUBBA_TORNADO_END, false, Some(CB_BUBBA_TORNADO_ENDED));
                }
            }
            // (Dying fades the sprite out: drawing only)
            _ => {}
        }
        self.state_time -= time_mult;
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        let level = world.as_level().expect("Bubba outside the level");
        match id {
            CB_BUBBA_LANDED => {
                let r = level.rng.next_float();
                let spew_fireball = r < 0.35;
                let tornado = r < 0.65 && self.tornado_cooldown <= 0.0;
                if spew_fireball {
                    level.play_sfx(&self.base, "Sneeze", 1.0, 1.0);
                    anim::set_transition(self, level, ANIM_SHOOT, false, Some(CB_BUBBA_SNEEZE));
                } else if tornado {
                    self.tornado_to_nearest_player(level);
                } else {
                    self.follow_nearest_player(level);
                }
            }
            CB_BUBBA_SNEEZE => {
                let left = self.base.has(state::IS_FACING_LEFT);
                let x = if left { -16.0 } else { 16.0 };
                let y = -5.0;
                let p = self.base.pos;
                let mut params = [0u8; 16];
                params[0] = left as u8;
                let mut fireball = BubbaFireball::new();
                let details = ActivationDetails { pos: ((p.x + x) as i32, (p.y + y) as i32, self.base.renderer.layer as i32 - 2), state: 0, ty: EventType::EMPTY, params };
                super::on_activated(&mut fireball, level, &details);
                level.add_actor(Box::new(fireball));
                anim::set_transition(self, level, TRANSITION_SHOOT_TO_IDLE, false, Some(CB_BUBBA_FOLLOW));
            }
            CB_BUBBA_FOLLOW => self.follow_nearest_player(level),
            CB_BUBBA_TORNADO_ENDED => {
                self.base.set(state::COLLIDE_WITH_TILESET_REDUCED | state::APPLY_GRAVITATION, true);
                self.state = BubbaState::Falling;
                level.sound.stop(&mut self.tornado_noise);
                anim::set_animation(self, level, BUBBA_TORNADO_FALL, false);
            }
            CB_BUBBA_TORNADO_STARTED => {
                let d = self.tornado_diff;
                self.base.speed.x = d.x / self.state_time;
                self.base.speed.y = d.y / self.state_time;
                self.base.internal_force_y = 0.0;
                self.base.external_force.y = 0.0;
                anim::set_animation(self, level, BUBBA_TORNADO, false);
            }
            CB_BUBBA_DEAD => {
                // BossBase::OnPerish(collider): the score was given already (the value is 0 now)
                add_score_to_collider(&mut self.enemy, level, None);
                super::base_on_perish(&mut self.base, level);
            }
            _ => {}
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(20, 24);
    }

    fn on_hit_wall(&mut self, _world: &mut dyn World, _time_mult: f32) {
        if self.state == BubbaState::Tornado && self.state_time > 1.0 {
            self.state_time = 1.0;
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        // "It must be done here, because the player may not exist after animation callback"
        add_score_to_collider(&mut self.enemy, level, collider);
        anim::force_cancel_transition(self, level);
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
        level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
        level.show_level_text(self.end_text as u32, -1, '\0');
        self.base.speed = Vec2::new(0.0, -2.0);
        self.base.external_force = Vec2::default();
        self.base.internal_force_y = 0.0;
        self.base.frozen_time_left = self.base.frozen_time_left.min(1.0);
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_TILESET_REDUCED | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION, false);
        self.state = BubbaState::Dying;
        anim::set_transition(self, level, TRANSITION_DEATH, false, Some(CB_BUBBA_DEAD));
        false
    }
}

/// `Bubba::Fireball`: flies straight on for 50 frames and bursts on a player
pub struct BubbaFireball {
    pub base: ActorBase,
    pub enemy: Enemy,
    time_left: f32,
}

impl BubbaFireball {
    pub fn new() -> Self {
        BubbaFireball { base: ActorBase::default(), enemy: Enemy::default(), time_left: 0.0 }
    }
}

impl Default for BubbaFireball {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for BubbaFireball {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        lights.push(super::LightEmitter::new(self.base.pos, 0.85, 0.4, 0.0, 30.0));
    }
    enemy_actor_methods!();
    /// Extended: the deflect-projectiles game mode
    fn is_deflectable(&self) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.set(state::IS_FACING_LEFT, details.params[0] != 0);
        self.base.speed.x = if self.base.has(state::IS_FACING_LEFT) { -4.8 } else { 4.8 };
        self.time_left = 50.0;
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        self.enemy.can_collide_with_shots = false;
        self.base.health = i32::MAX;
        self.base.metadata = level.request_metadata("Boss/Bubba");
        anim::set_animation(self, level, BUBBA_FIREBALL, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let d = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, d, MoveType::RelativeForce, &mut params);
        if self.time_left <= 0.0 {
            super::decrease_health(self, level, i32::MAX, None);
        } else {
            self.time_left -= time_mult;
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(18, 18);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if other.as_any().is::<super::player::Player>() {
            super::decrease_health(self, level, i32::MAX, None);
        }
        super::base_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        let (x, y) = ((p.x + self.base.speed.x) as i32, (p.y + self.base.speed.y) as i32);
        super::explosion::Explosion::create(level, (x, y, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::Rf, 1.0);
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- Bolly ----------------------------------------------------------------------------------------------------

const BOLLY_STATE_WAITING: i32 = 0;
const BOLLY_STATE_FLYING: i32 = 1;
const BOLLY_STATE_NEW_DIRECTION: i32 = 2;
const BOLLY_STATE_PREPARING_TO_ATTACK: i32 = 3;
const BOLLY_STATE_ATTACKING: i32 = 4;
const BOLLY_NORMAL_CHAIN_LENGTH: usize = 5 * 3;
const BOLLY_MAX_CHAIN_LENGTH: usize = 6 * 3;
/// The rocket's animation, `(AnimState)5`
const BOLLY_ROCKET: i32 = 5;

/// `Bosses::Bolly`: a flying machine with a solid bottom and a swinging chain; it drifts towards the nearest
/// player and now and then stops to fire five homing rockets
pub struct Bolly {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: i32,
    state_time: f32,
    end_text: u8,
    /// `_bottom` and `_chain` (`shared_ptr`s: held)
    bottom: Option<crate::level::ActorId>,
    chain: [Option<crate::level::ActorId>; BOLLY_MAX_CHAIN_LENGTH],
    origin_pos: Vec2,
    noise_cooldown: f32,
    rockets_left: i32,
    chain_phase: f32,
}

impl Bolly {
    pub fn new() -> Self {
        Bolly {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            state: BOLLY_STATE_WAITING,
            state_time: 0.0,
            end_text: 0,
            bottom: None,
            chain: [None; BOLLY_MAX_CHAIN_LENGTH],
            origin_pos: Vec2::default(),
            noise_cooldown: 0.0,
            rockets_left: 0,
            chain_phase: 0.0,
        }
    }

    fn add_part(level: &mut Level, pos: Vec2, layer: i32, part_type: u8) -> crate::level::ActorId {
        let mut part = BollyPart::new();
        let mut params = [0u8; 16];
        params[0] = part_type;
        let details = ActivationDetails { pos: (pos.x as i32, pos.y as i32, layer), state: 0, ty: EventType::EMPTY, params };
        super::on_activated(&mut part, level, &details);
        let id = level.add_actor(Box::new(part));
        level.hold(id);
        id
    }

    /// `FollowNearestPlayer(newState, time)`
    fn follow_nearest_player(&mut self, level: &mut Level, new_state: i32, time: f32) {
        if let Some(mut t) = nearest_player_sqr(level, self.base.pos) {
            self.state = new_state;
            self.state_time = time;
            t.y += level.rng.fast_float_range(-100.0, 20.0);
            self.base.set(state::IS_FACING_LEFT, t.x < self.base.pos.x);
            let speed_multiplier = if level.difficulty < 2 { 0.6 } else { 0.8 };
            let (sx, sy) = super::enemies::normalized(t.x - self.base.pos.x, t.y - self.base.pos.y);
            self.base.speed.x = sx * speed_multiplier;
            self.base.speed.y = sy * speed_multiplier;
        }
    }

    /// `FireRocket()`
    fn fire_rocket(&mut self, level: &mut Level) {
        if let Some(t) = nearest_player_sqr(level, self.base.pos) {
            let (dx, dy) = super::enemies::normalized(t.x - self.base.pos.x, t.y - self.base.pos.y);
            let p = self.base.pos;
            let x = p.x as i32 + if self.base.has(state::IS_FACING_LEFT) { 10 } else { -10 };
            let y = p.y as i32 + 10;
            let mut rocket = BollyRocket::new();
            let details = ActivationDetails { pos: (x, y, self.base.renderer.layer as i32 - 4), state: 0, ty: EventType::EMPTY, params: [0; 16] };
            super::on_activated(&mut rocket, level, &details);
            rocket.base.renderer.set_rotation(dy.atan2(dx));
            level.add_actor(Box::new(rocket));
        }
    }

    fn move_part(level: &mut Level, id: crate::level::ActorId, to: Vec2) -> f32 {
        let mut part = level.take_actor(id).expect("a Bolly part out of its slot");
        let mut params = TileCollisionParams { downwards: part.base().speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(part.as_mut(), level, to, MoveType::AbsoluteForce, &mut params);
        let size = part.as_any().downcast_ref::<BollyPart>().map_or(0.0, |p| p.size);
        level.put_actor(id, part);
        size
    }
}

impl Default for Bolly {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Bolly {
    boss_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.end_text = details.params[1];
        self.origin_pos = self.base.pos;
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        self.enemy.score_value = 3000;
        self.base.metadata = level.request_metadata("Boss/Bolly");
        anim::set_animation(self, level, 0, false);
        let p = self.base.pos;
        let layer = self.base.renderer.layer as i32;
        self.bottom = Some(Self::add_part(level, p, layer + 2, 1));
        let chain_length = if level.difficulty < 2 { BOLLY_NORMAL_CHAIN_LENGTH } else { BOLLY_MAX_CHAIN_LENGTH };
        for i in 0..chain_length {
            let id = Self::add_part(level, p, layer - if i % 3 == 2 { 2 } else { 4 }, if i % 3 == 2 { 3 } else { 4 });
            self.chain[i] = Some(id);
        }
        true
    }

    fn on_activated_boss(&mut self, level: &mut Level) -> bool {
        set_health_by_difficulty(&mut self.base, level, 42);
        let origin = self.origin_pos;
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, origin, MoveType::AbsoluteForce, &mut params);
        self.follow_nearest_player(level, BOLLY_STATE_FLYING, 100.0);
        true
    }

    fn on_player_died(&mut self, level: &mut Level) -> bool {
        boss_on_player_died(&mut self.base, level, |_| {})
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        let d = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, d, MoveType::RelativeForce, &mut params);

        match self.state {
            BOLLY_STATE_FLYING => {
                if self.state_time <= 0.0 {
                    if level.rng.next_float() < 0.1 {
                        self.state = BOLLY_STATE_PREPARING_TO_ATTACK;
                        self.state_time = 120.0;
                        self.base.speed = Vec2::default();
                    } else {
                        self.state = BOLLY_STATE_NEW_DIRECTION;
                        self.state_time = 50.0;
                    }
                }
            }
            BOLLY_STATE_NEW_DIRECTION => {
                if self.state_time <= 0.0 {
                    self.follow_nearest_player(level, BOLLY_STATE_FLYING, 1.0);
                }
            }
            BOLLY_STATE_PREPARING_TO_ATTACK => {
                if self.state_time <= 0.0 {
                    self.state = BOLLY_STATE_ATTACKING;
                    self.state_time = 20.0;
                    self.rockets_left = 5;
                    level.play_sfx(&self.base, "PreAttack", 1.0, 1.0);
                }
            }
            BOLLY_STATE_ATTACKING => {
                if self.state_time <= 0.0 {
                    if self.rockets_left > 0 {
                        self.state_time = 20.0;
                        self.fire_rocket(level);
                        self.rockets_left -= 1;
                        level.play_sfx(&self.base, "Attack", 1.0, 1.0);
                    } else {
                        self.state = BOLLY_STATE_NEW_DIRECTION;
                        self.state_time = 100.0;
                        level.play_sfx(&self.base, "PostAttack", 1.0, 1.0);
                    }
                }
            }
            _ => {}
        }

        if let Some(b) = self.bottom {
            let to = Vec2::new(self.base.pos.x + self.base.speed.x * time_mult, self.base.pos.y + self.base.speed.y * time_mult);
            Self::move_part(level, b, to);
            let left = self.base.has(state::IS_FACING_LEFT);
            if let Some(a) = level.actor(b) {
                a.base_mut().set(state::IS_FACING_LEFT, left);
            }
        }

        let mut distance = 30.0f32;
        for i in 0..BOLLY_MAX_CHAIN_LENGTH {
            if let Some(id) = self.chain[i] {
                let angle = super::sin_approx(self.chain_phase - i as f32 * 0.08) * 1.2 + std::f32::consts::FRAC_PI_2;
                let to = Vec2::new(self.base.pos.x + super::cos_approx(angle) * distance, self.base.pos.y + super::sin_approx(angle) * distance);
                distance += Self::move_part(level, id, to);
            }
        }

        if self.noise_cooldown > 0.0 {
            self.noise_cooldown -= time_mult;
        } else {
            self.noise_cooldown = 120.0;
            level.play_sfx(&self.base, "Noise", 0.2, 1.0);
        }
        self.state_time -= time_mult;
        self.chain_phase += time_mult * 0.06;
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::Large, 1.0);
        let mut collider = collider;
        super::enemies::particle_debris_on_perish(&self.base, level, collider.as_deref_mut());
        level.play_common_sfx("Splat", self.base.pos, 1.0, 1.0);
        level.show_level_text(self.end_text as u32, -1, '\0');
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }

    /// `~Bolly()`: the parts are destroyed; then the members let them go, the chain (last first) before the
    /// bottom (members are destroyed in reverse)
    fn on_destroyed(&mut self, level: &mut Level) {
        for id in self.bottom.iter().chain(self.chain.iter().flatten()) {
            if let Some(a) = level.actor(*id) {
                a.base_mut().state |= state::IS_DESTROYED;
            }
        }
        for i in (0..BOLLY_MAX_CHAIN_LENGTH).rev() {
            if let Some(id) = self.chain[i].take() {
                level.release(id);
            }
        }
        if let Some(id) = self.bottom.take() {
            level.release(id);
        }
    }
}

/// `Bolly::BollyPart`: the bottom (solid, shots hit it) or a chain link; Bolly moves it
pub struct BollyPart {
    pub base: ActorBase,
    pub enemy: Enemy,
    pub size: f32,
}

impl BollyPart {
    pub fn new() -> Self {
        BollyPart { base: ActorBase::default(), enemy: Enemy::default(), size: 0.0 }
    }
}

impl Default for BollyPart {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for BollyPart {
    enemy_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let part_type = details.params[0];
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        self.base.health = i32::MAX;
        self.base.metadata = level.request_metadata("Boss/Bolly");
        anim::set_animation(self, level, part_type as i32, false);
        match part_type {
            1 => {
                // "Bottom"
                self.base.set(state::IS_SOLID_OBJECT, true);
                self.base.set(state::COLLIDE_WITH_OTHER_ACTORS, false);
                self.enemy.can_collide_with_shots = true;
                self.size = 0.0;
            }
            2 => {
                // "Turret"
                self.base.set(state::COLLIDE_WITH_OTHER_ACTORS, false);
                self.enemy.can_collide_with_shots = false;
                self.size = 0.0;
            }
            3 => {
                self.enemy.can_collide_with_shots = false;
                self.size = 14.0;
            }
            4 => {
                self.enemy.can_collide_with_shots = false;
                self.size = 7.0;
            }
            _ => {}
        }
        true
    }

    fn on_update(&mut self, _level: &mut Level, _time_mult: f32) {}

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Bolly::Rocket`: accelerates along its rotation for 300 frames; bursts on a player or a tile
pub struct BollyRocket {
    pub base: ActorBase,
    pub enemy: Enemy,
    time_left: f32,
}

impl BollyRocket {
    pub fn new() -> Self {
        BollyRocket { base: ActorBase::default(), enemy: Enemy::default(), time_left: 0.0 }
    }

    fn burst(&mut self, world: &mut dyn World) {
        let level = world.as_level().expect("a rocket outside the level");
        super::decrease_health(self, level, i32::MAX, None);
    }
}

impl Default for BollyRocket {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for BollyRocket {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        lights.push(super::LightEmitter::new(self.base.pos, 0.8, 0.8, 3.0, 12.0));
    }
    enemy_actor_methods!();
    /// Extended: the deflect-projectiles game mode
    fn is_deflectable(&self) -> bool {
        true
    }
    /// `Bolly::Rocket::Deflect()`: the rocket keeps accelerating along its rotation, so that turns around with it
    fn deflect(&mut self, level: &mut Level, by: crate::level::ActorId, by_x: f32) {
        self.enemy.deflected_by = Some(by);
        self.enemy.can_hurt_player = false;
        super::enemies::deflect_motion(&mut self.base, level, by_x);
        self.base.renderer.rotation = self.base.speed.y.atan2(self.base.speed.x);
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        self.enemy.can_collide_with_shots = false;
        self.time_left = 300.0;
        self.base.health = i32::MAX;
        self.base.metadata = level.request_metadata("Boss/Bolly");
        anim::set_animation(self, level, BOLLY_ROCKET, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let angle = self.base.renderer.rotation;
        self.base.speed.x += angle.cos() * 0.14 * time_mult;
        self.base.speed.y += angle.sin() * 0.14 * time_mult;
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        if self.time_left <= 0.0 {
            super::decrease_health(self, level, i32::MAX, None);
        } else {
            self.time_left -= time_mult;
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(20, 20);
    }

    fn on_hit_floor(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.burst(world);
    }
    fn on_hit_wall(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.burst(world);
    }
    fn on_hit_ceiling(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.burst(world);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if other.as_any().is::<super::player::Player>() {
            super::decrease_health(self, level, i32::MAX, None);
        }
        super::base_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), super::explosion::ExplosionType::Rf, 1.0);
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}

// --- Devan ----------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum DevanState {
    Transition,
    Waiting,
    WarpingIn,
    Idling,
    Running1,
    Running2,
    Crouch,
    DemonFlying,
    DemonSpewingFireball,
    Falling,
}

/// Devan's animations (`(AnimState)10` and on), and `TransitionWarpIn`, `TransitionRunToIdle`, `Freefall`
const DEVAN_SHOOT_START: i32 = 10;
const DEVAN_SHOOT_IN_PROGRESS: i32 = 11;
const DEVAN_SHOOT_END: i32 = 12;
const DEVAN_SHOOT_END2: i32 = 13;
const DEVAN_CROUCH_START: i32 = 14;
const DEVAN_CROUCH_IN_PROGRESS: i32 = 15;
const DEVAN_CROUCH_END: i32 = 16;
const DEVAN_DISARMED_START: i32 = 22;
const DEVAN_DISARMED_GUN_DECOR: i32 = 23;
const DEVAN_DISORIENTED_START: i32 = 24;
const DEVAN_DISORIENTED: i32 = 25;
const DEVAN_DISORIENTED_WARP_OUT: i32 = 26;
const DEVAN_BULLET: i32 = 27;
const DEVAN_DEMON_FLY: i32 = 30;
const DEVAN_DEMON_TRANSFORM_START: i32 = 31;
const DEVAN_DEMON_TRANSFORM_END: i32 = 32;
const DEVAN_DEMON_TURN: i32 = 33;
const DEVAN_DEMON_SPEW_FIREBALL: i32 = 34;
const DEVAN_DEMON_SPEW_FIREBALL_END: i32 = 35;
const DEVAN_DEMON_FIREBALL: i32 = 36;
const TRANSITION_WARP_IN: i32 = 0x4000_0013;
const TRANSITION_RUN_TO_IDLE: i32 = 0x4000_0000;
const ANIM_FREEFALL: i32 = 0x0001_0000;

const CB_DEVAN_WARPED_IN: u32 = 1;
const CB_DEVAN_DISARMED: u32 = 2;
const CB_DEVAN_DEMON: u32 = 3;
const CB_DEVAN_STOPPED: u32 = 4;
const CB_DEVAN_SHOOT_START: u32 = 5;
const CB_DEVAN_CROUCH_END: u32 = 6;
const CB_DEVAN_SPEW: u32 = 7;
const CB_DEVAN_SPEWED: u32 = 8;
const CB_DEVAN_DISORIENTED1: u32 = 9;
const CB_DEVAN_DISORIENTED2: u32 = 10;
const CB_DEVAN_DISORIENTED3: u32 = 11;
const CB_DEVAN_WARPED_OUT: u32 = 12;
const CB_DEVAN_SHOT: u32 = 13;
const CB_DEVAN_SHOT_END: u32 = 14;
const CB_DEVAN_RUN: u32 = 15;
const CB_DEVAN_FALL: u32 = 16;

/// `Bosses::Devan`: warps in, runs at the nearest player, crouches under shots and stops to shoot; at half
/// health he drops his gun and flies as a demon spitting fireballs; beaten, he falls, reels and warps out
pub struct Devan {
    pub base: ActorBase,
    pub enemy: Enemy,
    state: DevanState,
    state_time: f32,
    attack_time: f32,
    angle_phase: f32,
    crouch_cooldown: f32,
    shots: i32,
    is_demon: bool,
    is_dead: bool,
    last_pos: Vec2,
    target_pos: Vec2,
    last_speed: Vec2,
    end_text: u8,
}

impl Devan {
    pub fn new() -> Self {
        Devan {
            base: ActorBase::default(),
            enemy: Enemy::default(),
            state: DevanState::Waiting,
            state_time: 0.0,
            attack_time: 0.0,
            angle_phase: 0.0,
            crouch_cooldown: 60.0,
            shots: 0,
            is_demon: false,
            is_dead: false,
            last_pos: Vec2::default(),
            target_pos: Vec2::default(),
            last_speed: Vec2::default(),
            end_text: 0,
        }
    }

    /// The nearest living player by `Length()`
    fn nearest_player(level: &mut Level, pos: Vec2) -> Option<Vec2> {
        let mut found = None;
        let mut target = Vec2::new(f32::MAX, f32::MAX);
        for t in super::enemies::living_player_positions(level) {
            if length(pos.x - t.x, pos.y - t.y) < length(pos.x - target.x, pos.y - target.y) {
                target = t;
                found = Some(t);
            }
        }
        found
    }

    /// `FollowNearestPlayer(newState, time)`
    fn follow_nearest_player(&mut self, level: &mut Level, new_state: DevanState, time: f32) {
        if let Some(t) = Self::nearest_player(level, self.base.pos) {
            self.state = new_state;
            self.state_time = time;
            self.base.set(state::IS_FACING_LEFT, t.x < self.base.pos.x);
            self.base.speed.x = if self.base.has(state::IS_FACING_LEFT) { -4.0 } else { 4.0 };
            anim::set_animation(self, level, ANIM_RUN, false);
        }
    }

    /// `FollowNearestPlayerDemon(timeMult)`
    fn follow_nearest_player_demon(&mut self, level: &mut Level, time_mult: f32) {
        if let Some(found) = Self::nearest_player(level, self.base.pos) {
            let will_face_left = found.x < self.base.pos.x;
            let (x_offset, y_offset, speed_mult) = if level.difficulty == 0 { (100.0, 70.0, 0.01) } else { (70.0, 30.0, 0.005) };
            self.target_pos = found;
            self.target_pos.x += if will_face_left { x_offset } else { -x_offset };
            self.target_pos.y -= y_offset;
            let sx = ((self.target_pos.x - self.last_pos.x) * speed_mult + self.last_speed.x * 1.4) / 2.4;
            let sy = ((self.target_pos.y - self.last_pos.y) * speed_mult + self.last_speed.y * 1.4) / 2.4;
            self.last_pos.x += sx;
            self.last_pos.y += sy;
            self.last_speed = Vec2::new(sx, sy);
            if self.base.has(state::IS_FACING_LEFT) != will_face_left {
                self.base.set(state::IS_FACING_LEFT, will_face_left);
                anim::set_transition(self, level, DEVAN_DEMON_TURN, false, None);
            }
        }
        self.angle_phase += time_mult * 0.02;
        let to = Vec2::new(self.last_pos.x, self.last_pos.y + self.angle_phase.sin() * 22.0);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        movement::move_instantly(self, level, to, MoveType::AbsoluteForce, &mut params);
    }

    /// `Shoot()`
    fn shoot(&mut self, level: &mut Level) {
        level.play_sfx(&self.base, "Shoot", 1.0, 1.0);
        anim::set_transition(self, level, DEVAN_SHOOT_IN_PROGRESS, false, Some(CB_DEVAN_SHOT));
    }

    /// `Crouch()`
    fn crouch(&mut self, level: &mut Level) {
        self.base.speed.x = 0.0;
        self.state = DevanState::Crouch;
        self.state_time = match level.difficulty {
            0 => level.rng.next_float_range(100.0, 240.0),
            2 => level.rng.next_float_range(30.0, 80.0),
            _ => level.rng.next_float_range(60.0, 120.0),
        };
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        anim::set_animation(self, level, DEVAN_CROUCH_IN_PROGRESS, false);
        anim::set_transition(self, level, DEVAN_CROUCH_START, false, None);
    }

    /// `ShouldCrouch()`: a shot within 64 px on either side moving towards him
    fn should_crouch(&mut self, level: &mut Level) -> bool {
        const DISTANCE: f32 = 64.0;
        let mut aabb = self.base.aabb;
        aabb.l -= DISTANCE;
        aabb.r += DISTANCE;
        let x_self = self.base.pos.x;
        let mut should_crouch = false;
        level.find_collision_actors_by_aabb(Some(self), &aabb, |_, _, other| {
            if other.shot_strength().is_some() {
                let x_speed = other.base().speed.x;
                let x = other.base().pos.x;
                // "Check if the shot is moving towards the boss"
                if x_speed.abs() > 0.0 && (x_self - x).is_sign_negative() == x_speed.is_sign_negative() {
                    should_crouch = true;
                    return false;
                }
            }
            true
        });
        should_crouch
    }
}

impl Default for Devan {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Devan {
    boss_actor_methods!();

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.end_text = details.params[1];
        self.enemy.score_value = 10000;
        self.base.set(state::COLLIDE_WITH_OTHER_ACTORS, false);
        self.base.metadata = level.request_metadata("Boss/Devan");
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_activated_boss(&mut self, level: &mut Level) -> bool {
        set_health_by_difficulty(&mut self.base, level, 140 * 2);
        self.state = DevanState::WarpingIn;
        self.state_time = 120.0;
        self.attack_time = 90.0;
        self.angle_phase = 0.0;
        self.shots = 0;
        self.is_demon = false;
        self.is_dead = false;
        self.base.set(state::COLLIDE_WITH_OTHER_ACTORS, true);
        true
    }

    fn on_player_died(&mut self, level: &mut Level) -> bool {
        boss_on_player_died(&mut self.base, level, |_| {})
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        if self.is_demon {
            self.on_update_hitbox();
            handle_blinking(&mut self.enemy, &mut self.base, time_mult);
            let d = Vec2::new(self.base.speed.x * time_mult, self.base.speed.y * time_mult);
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            movement::move_instantly(self, level, d, MoveType::RelativeForce, &mut params);
        } else {
            super::base_on_update(self, level, time_mult);
            handle_blinking(&mut self.enemy, &mut self.base, time_mult);
        }
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        match self.state {
            DevanState::WarpingIn => {
                if self.state_time <= 0.0 {
                    if let Some(t) = Self::nearest_player(level, self.base.pos) {
                        self.base.set(state::IS_FACING_LEFT, t.x < self.base.pos.x);
                    }
                    self.state = DevanState::Transition;
                    anim::set_transition(self, level, TRANSITION_WARP_IN, false, Some(CB_DEVAN_WARPED_IN));
                }
            }
            DevanState::Idling => {
                if self.state_time <= 0.0 {
                    let time = level.rng.next_float_range(60.0, 120.0);
                    self.follow_nearest_player(level, DevanState::Running1, time);
                }
            }
            DevanState::Running1 => {
                if self.crouch_cooldown <= 0.0 && self.should_crouch(level) {
                    self.crouch(level);
                } else if self.base.health < self.base.max_health / 2 {
                    self.is_demon = true;
                    self.base.speed = Vec2::default();
                    self.base.set(state::IS_INVULNERABLE, true);
                    self.base.set(state::CAN_BE_FROZEN, false);
                    let left = self.base.has(state::IS_FACING_LEFT);
                    let p = self.base.pos;
                    let mut params = [0u8; 16];
                    params[0] = left as u8;
                    let mut gun = DevanDisarmedGun::new();
                    let details = ActivationDetails { pos: (p.x as i32 + if left { 12 } else { -12 }, p.y as i32 - 8, 0), state: 0, ty: EventType::EMPTY, params };
                    super::on_activated(&mut gun, level, &details);
                    level.add_actor(Box::new(gun));
                    self.state = DevanState::Transition;
                    anim::set_transition(self, level, DEVAN_DISARMED_START, false, Some(CB_DEVAN_DISARMED));
                } else if self.state_time <= 0.0 {
                    if level.rng.next_float() < 0.5 {
                        let time = level.rng.next_float_range(60.0, 120.0);
                        self.follow_nearest_player(level, DevanState::Running1, time);
                    } else {
                        let time = level.rng.next_float_range(10.0, 30.0);
                        self.follow_nearest_player(level, DevanState::Running2, time);
                    }
                } else if { let sx = self.base.speed.x; !super::enemies::can_move_to_position(self, level, sx, 0.0) } {
                    let left = !self.base.has(state::IS_FACING_LEFT);
                    self.base.set(state::IS_FACING_LEFT, left);
                    self.base.speed.x = if left { -4.0 } else { 4.0 };
                }
            }
            DevanState::Running2 => {
                if self.state_time <= 0.0 {
                    self.base.speed.x = 0.0;
                    self.state = DevanState::Transition;
                    anim::set_transition(self, level, TRANSITION_RUN_TO_IDLE, false, Some(CB_DEVAN_STOPPED));
                }
            }
            DevanState::Crouch => {
                if self.state_time <= 0.0 {
                    self.state = DevanState::Transition;
                    self.crouch_cooldown = match level.difficulty {
                        0 => level.rng.next_float_range(360.0, 600.0),
                        2 => level.rng.next_float_range(100.0, 240.0),
                        _ => level.rng.next_float_range(180.0, 360.0),
                    };
                    self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, false);
                    anim::set_transition(self, level, DEVAN_CROUCH_END, false, Some(CB_DEVAN_CROUCH_END));
                }
            }
            DevanState::DemonFlying => {
                if self.attack_time <= 0.0 {
                    self.state = DevanState::DemonSpewingFireball;
                } else {
                    self.attack_time -= time_mult;
                    self.follow_nearest_player_demon(level, time_mult);
                }
            }
            DevanState::DemonSpewingFireball => {
                self.state = DevanState::Transition;
                anim::set_transition(self, level, DEVAN_DEMON_SPEW_FIREBALL, false, Some(CB_DEVAN_SPEW));
            }
            DevanState::Falling => {
                if self.base.has(state::CAN_JUMP) {
                    self.state = DevanState::Transition;
                    anim::set_transition(self, level, DEVAN_DISORIENTED_START, false, Some(CB_DEVAN_DISORIENTED1));
                }
            }
            _ => {}
        }
        self.state_time -= time_mult;
        self.crouch_cooldown -= time_mult;
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        let level = world.as_level().expect("Devan outside the level");
        match id {
            CB_DEVAN_WARPED_IN => {
                self.state = DevanState::Idling;
                self.state_time = 80.0;
                self.base.set(state::IS_INVULNERABLE, false);
                self.enemy.can_hurt_player = true;
            }
            CB_DEVAN_DISARMED => {
                anim::set_animation(self, level, DEVAN_DEMON_FLY, false);
                anim::set_transition(self, level, DEVAN_DEMON_TRANSFORM_START, false, Some(CB_DEVAN_DEMON));
            }
            CB_DEVAN_DEMON => {
                self.base.set(state::APPLY_GRAVITATION | state::IS_INVULNERABLE, false);
                self.state = DevanState::DemonFlying;
                self.last_pos = self.base.pos;
                self.target_pos = Vec2::new(self.last_pos.x, self.last_pos.y - 200.0);
            }
            CB_DEVAN_STOPPED => {
                anim::set_transition(self, level, DEVAN_SHOOT_START, false, Some(CB_DEVAN_SHOOT_START));
            }
            CB_DEVAN_SHOOT_START => {
                self.shots = level.rng.next_range(1, 8) as i32;
                self.shoot(level);
            }
            CB_DEVAN_SHOT => {
                let left = self.base.has(state::IS_FACING_LEFT);
                let p = self.base.pos;
                let mut params = [0u8; 16];
                params[0] = left as u8;
                let mut bullet = DevanShot::bullet();
                let details = ActivationDetails { pos: (p.x as i32 + if left { -24 } else { 24 }, p.y as i32 + 2, 0), state: 0, ty: EventType::EMPTY, params };
                super::on_activated(&mut bullet, level, &details);
                level.add_actor(Box::new(bullet));
                self.shots -= 1;
                anim::set_transition(self, level, DEVAN_SHOOT_END, false, Some(CB_DEVAN_SHOT_END));
            }
            CB_DEVAN_SHOT_END => {
                if self.shots > 0 {
                    self.shoot(level);
                } else {
                    // Run()
                    anim::set_transition(self, level, DEVAN_SHOOT_END2, false, Some(CB_DEVAN_RUN));
                }
            }
            CB_DEVAN_RUN | CB_DEVAN_CROUCH_END => {
                let time = level.rng.next_float_range(60.0, 150.0);
                self.follow_nearest_player(level, DevanState::Running1, time);
            }
            CB_DEVAN_SPEW => {
                level.play_sfx(&self.base, "SpitFireball", 1.0, 1.0);
                let left = self.base.has(state::IS_FACING_LEFT);
                let p = self.base.pos;
                let mut params = [0u8; 16];
                params[0] = left as u8;
                let mut fireball = DevanShot::fireball();
                let details = ActivationDetails { pos: (p.x as i32 + if left { -26 } else { 26 }, p.y as i32 - 14, 0), state: 0, ty: EventType::EMPTY, params };
                super::on_activated(&mut fireball, level, &details);
                level.add_actor(Box::new(fireball));
                anim::set_transition(self, level, DEVAN_DEMON_SPEW_FIREBALL_END, false, Some(CB_DEVAN_SPEWED));
            }
            CB_DEVAN_SPEWED => {
                self.state = DevanState::DemonFlying;
                self.attack_time = level.rng.next_float_range(100.0, 240.0);
            }
            CB_DEVAN_DISORIENTED1 => {
                anim::set_transition(self, level, DEVAN_DISORIENTED, false, Some(CB_DEVAN_DISORIENTED2));
            }
            CB_DEVAN_DISORIENTED2 => {
                anim::set_transition(self, level, DEVAN_DISORIENTED, false, Some(CB_DEVAN_DISORIENTED3));
            }
            CB_DEVAN_DISORIENTED3 => {
                anim::set_transition(self, level, DEVAN_DISORIENTED_WARP_OUT, false, Some(CB_DEVAN_WARPED_OUT));
            }
            CB_DEVAN_WARPED_OUT => {
                // BossBase::OnPerish(nullptr)
                add_score_to_collider(&mut self.enemy, level, None);
                super::base_on_perish(&mut self.base, level);
            }
            CB_DEVAN_FALL => {
                self.base.set(state::APPLY_GRAVITATION, true);
                self.is_demon = false;
                self.state = DevanState::Falling;
                anim::set_animation(self, level, ANIM_FREEFALL, false);
            }
            _ => {}
        }
    }

    /// `BossBase::OnUpdateHitbox()`, smaller while crouching
    fn on_update_hitbox(&mut self) {
        if let Some(bb) = self.base.metadata.as_ref().map(|m| m.bounding_box) {
            self.base.update_hitbox(bb.0, bb.1);
        }
        if self.state == DevanState::Crouch {
            // "Smaller hitbox when Devan is crouching"
            self.base.aabb_inner.t = self.base.aabb_inner.b - 16.0;
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        if self.is_dead {
            return false;
        }
        level.show_level_text(self.end_text as u32, -1, '\0');
        self.is_dead = true;
        self.base.speed = Vec2::default();
        self.base.set(state::APPLY_GRAVITATION, false);
        self.state = DevanState::Transition;
        anim::set_transition(self, level, DEVAN_DEMON_TRANSFORM_END, false, Some(CB_DEVAN_FALL));
        false
    }
}

/// `Devan::DisarmedGun`: the dropped gun, thrown up and back; it falls through everything for 10 seconds
pub struct DevanDisarmedGun {
    pub base: ActorBase,
    time_left: f32,
}

impl DevanDisarmedGun {
    pub fn new() -> Self {
        DevanDisarmedGun { base: ActorBase::default(), time_left: 0.0 }
    }
}

impl Default for DevanDisarmedGun {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for DevanDisarmedGun {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.set(state::IS_FACING_LEFT, details.params[0] != 0);
        self.base.speed.x = if self.base.has(state::IS_FACING_LEFT) { 3.5 } else { -3.5 };
        self.base.speed.y = -2.0;
        self.base.set(state::IS_INVULNERABLE | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_OTHER_ACTORS | state::COLLIDE_WITH_SOLID_OBJECTS | state::COLLIDE_WITH_TILESET, false);
        self.base.health = i32::MAX;
        self.time_left = 10.0 * 60.0;
        self.base.metadata = level.request_metadata("Boss/Devan");
        anim::set_animation(self, level, DEVAN_DISARMED_GUN_DECOR, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        self.time_left -= time_mult;
        if self.time_left <= 0.0 {
            super::decrease_health(self, level, i32::MAX, None);
        }
    }

    /// (no hitbox)
    fn on_update_hitbox(&mut self) {}
}

/// `Devan::Bullet` (shoots straight on) and `Devan::Fireball` (the demon's, falling at a slant); both burst on
/// a tile
pub struct DevanShot {
    pub base: ActorBase,
    pub enemy: Enemy,
    fireball: bool,
}

impl DevanShot {
    pub fn bullet() -> Self {
        DevanShot { base: ActorBase::default(), enemy: Enemy::default(), fireball: false }
    }

    pub fn fireball() -> Self {
        DevanShot { base: ActorBase::default(), enemy: Enemy::default(), fireball: true }
    }

    fn burst(&mut self, world: &mut dyn World) {
        let level = world.as_level().expect("Devan's shot outside the level");
        if !self.fireball {
            level.play_sfx(&self.base, "WallPoof", 1.0, 1.0);
        }
        super::decrease_health(self, level, i32::MAX, None);
    }
}

impl Actor for DevanShot {
    /// `OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        // Devan::Fireball or Devan::Bullet
        if self.fireball {
            lights.push(super::LightEmitter::new(self.base.pos, 0.85, 0.4, 0.0, 30.0));
        } else {
            lights.push(super::LightEmitter::new(self.base.pos, 0.8, 0.8, 0.0, 28.0));
        }
    }
    enemy_actor_methods!();
    /// Extended: the deflect-projectiles game mode
    fn is_deflectable(&self) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.set(state::IS_FACING_LEFT, details.params[0] != 0);
        let left = self.base.has(state::IS_FACING_LEFT);
        if self.fireball {
            self.base.speed.x = if left { -5.0 } else { 5.0 };
            self.base.speed.y = 3.5;
            // (`_timeLeft` = 50 is never read)
        } else {
            self.base.speed.x = if left { -8.0 } else { 8.0 };
        }
        self.base.set(state::IS_INVULNERABLE, true);
        self.base.set(state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        if !self.fireball {
            self.enemy.can_collide_with_shots = false;
        }
        self.base.health = i32::MAX;
        self.base.metadata = level.request_metadata("Boss/Devan");
        anim::set_animation(self, level, if self.fireball { DEVAN_DEMON_FIREBALL } else { DEVAN_BULLET }, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        handle_blinking(&mut self.enemy, &mut self.base, time_mult);
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(6, 6);
    }

    fn on_hit_floor(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.burst(world);
    }
    fn on_hit_wall(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.burst(world);
    }
    fn on_hit_ceiling(&mut self, world: &mut dyn World, _time_mult: f32) {
        self.burst(world);
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        enemy_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        let (x, y) = ((p.x + self.base.speed.x) as i32, (p.y + self.base.speed.y) as i32);
        let ty = if self.fireball { super::explosion::ExplosionType::SmallDark } else { super::explosion::ExplosionType::Small };
        super::explosion::Explosion::create(level, (x, y, self.base.renderer.layer as i32 + 2), ty, 1.0);
        if self.fireball {
            level.play_sfx(&self.base, "Flap", 1.0, 1.0);
        }
        add_score_to_collider(&mut self.enemy, level, collider);
        super::base_on_perish(&mut self.base, level)
    }
}
