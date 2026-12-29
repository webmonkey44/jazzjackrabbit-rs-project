//! Small `Environment::` actors: `EndOfLevel` (the end sign, decoration only: the level ends at the
//! `AreaEndOfLevel` tile event, which the player handles), `AirboardGenerator`, `BirdCage` and `Bird`.

use super::explosion::{Explosion, ExplosionType};
use super::player::{Modifier, Player};
use super::movement::{self, MoveType};
use super::solid::{init_solid, push, solid_on_update, CarryUpdate, Solid, SolidActor};
use super::{anim, state, ActivationDetails, Actor, ActorBase, DynActor, Vec2, World};
use crate::event_type::EventType;
use crate::level::ActorId;
use crate::level::Level;
use crate::tiles::{Aabb, TileCollisionParams};

/// `Environment::EndOfLevel`
pub struct EndOfLevel {
    pub base: ActorBase,
    /// `_exitType`
    pub exit_type: u8,
}

impl EndOfLevel {
    pub fn new() -> Self {
        EndOfLevel { base: ActorBase::default(), exit_type: 0 }
    }
}

impl Default for EndOfLevel {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for EndOfLevel {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.layer = self.base.renderer.layer.wrapping_sub(40);
        self.exit_type = details.params[0];
        self.base.set(state::CAN_BE_FROZEN, false);
        // (the layer is drawing only)
        self.base.metadata = level.request_metadata("Object/SignEol");
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(24, 24);
    }
}

/// `Environment::AirboardGenerator`: gives a player the airboard, then waits `delay` seconds to give
/// another
pub struct AirboardGenerator {
    pub base: ActorBase,
    /// `_delay` (seconds)
    pub delay: u8,
    pub time_left: f32,
    pub active: bool,
}

impl AirboardGenerator {
    pub fn new() -> Self {
        AirboardGenerator { base: ActorBase::default(), delay: 0, time_left: 0.0, active: false }
    }
}

impl Default for AirboardGenerator {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for AirboardGenerator {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.delay = details.params[0];
        self.active = true;
        self.base.metadata = level.request_metadata("Object/Airboard");
        anim::set_animation(self, level, 0, false);
        true
    }

    /// No movement: only the wait (the drawing switches are drawing only)
    fn on_update(&mut self, _level: &mut Level, time_mult: f32) {
        if !self.active {
            if self.time_left <= 0.0 {
                self.active = true;
            }
            self.time_left -= time_mult;
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(p) = other.as_any().downcast_mut::<Player>() {
            if self.active && p.set_modifier(level, Modifier::Airboard) {
                self.active = false;
                self.time_left = self.delay as f32 * 60.0;
                let (x, y) = (self.base.pos.x as i32, self.base.pos.y as i32);
                Explosion::create(level, (x, y, self.base.renderer.layer as i32 - 2), ExplosionType::Generator, 1.0);
            }
            return true;
        }
        super::base_on_handle_collision(self, other, level)
    }
}

/// `AnimState::Activated`
const ANIM_ACTIVATED: i32 = 0x0000_0020;

/// `Environment::BirdCage`: a player's special move (or a shot, once the weapons are ported) opens it and
/// the bird inside follows that player
/// (a `SolidObjectBase` that cannot be pushed)
pub struct BirdCage {
    pub base: ActorBase,
    pub solid: Solid,
    /// `_type`: 0 Chuck (red), 1 Birdy (yellow)
    pub ty: u8,
    pub activated: bool,
    /// Extended: a converted JJ1 cage, not solid (`_notSolid`)
    pub not_solid: bool,
    carry: Option<CarryUpdate>,
}

impl BirdCage {
    pub fn new() -> Self {
        let mut base = ActorBase::default();
        init_solid(&mut base);
        BirdCage { base, solid: Solid::default(), ty: 0, activated: false, not_solid: false, carry: None }
    }

    /// `TryApplyToPlayer(player)`
    fn try_apply_to_player(&mut self, level: &mut Level, player: &mut Player) -> bool {
        if !player.spawn_bird(level, self.ty, self.base.pos) {
            return false;
        }
        self.activated = true;
        self.base.set(state::COLLIDE_WITH_SOLID_OBJECTS | state::IS_SOLID_OBJECT, false);
        anim::set_animation(self, level, ANIM_ACTIVATED, false);
        level.play_sfx(&self.base, "Break", 1.0, 1.0);
        let p = self.base.pos;
        Explosion::create(level, ((p.x - 12.0) as i32, (p.y - 6.0) as i32, self.base.renderer.layer as i32 + 90), ExplosionType::SmokeBrown, 1.0);
        Explosion::create(level, ((p.x - 8.0) as i32, (p.y + 28.0) as i32, self.base.renderer.layer as i32 + 90), ExplosionType::SmokeBrown, 1.0);
        Explosion::create(level, ((p.x + 12.0) as i32, (p.y + 10.0) as i32, self.base.renderer.layer as i32 + 90), ExplosionType::SmokeBrown, 1.0);
        Explosion::create(level, (p.x as i32, (p.y + 12.0) as i32, self.base.renderer.layer as i32 + 110), ExplosionType::SmokePoof, 1.0);
        let mut params = [0u8; 16];
        params[0] = self.ty;
        params[1] = 1;
        params[2] = self.not_solid as u8;
        let (x, y) = self.base.origin_tile;
        level.events.store_tile_event(x, y, EventType::BIRD_CAGE, 0, Some(&params));
        true
    }
}

impl Default for BirdCage {
    fn default() -> Self {
        Self::new()
    }
}

impl SolidActor for BirdCage {
    fn solid(&mut self) -> &mut Solid {
        &mut self.solid
    }
}

impl Actor for BirdCage {
    /// `CanCauseDamage()`: Reforged, or TNT
    fn can_cause_damage(&self, level: &Level, collider: &DynActor) -> bool {
        level.is_reforged || collider.is_tnt()
    }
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

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.carry = Some(solid_on_update(self, level, time_mult));
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.layer = self.base.renderer.layer.wrapping_sub(16);
        self.ty = details.params[0];
        self.activated = details.params[1] != 0;
        // Extended: a converted JJ1 cage is not solid (JJ1's never is: a player already holding a bird could
        // be shut in one, as it stays closed)
        self.not_solid = details.params[2] != 0;
        self.base.set(state::COLLIDE_WITH_SOLID_OBJECTS | state::IS_SOLID_OBJECT, !self.activated && !self.not_solid);
        self.base.metadata = match self.ty {
            0 => level.request_metadata("Object/BirdCageChuck"),
            1 => level.request_metadata("Object/BirdCageBirdy"),
            _ => None,
        };
        anim::set_animation(self, level, if self.activated { ANIM_ACTIVATED } else { 0 }, false);
        true
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if !self.activated {
            if other.shot_strength().is_some() || other.is_tnt() {
                // their owner gets the bird (a shot only with strength left, and then it loses one)
                let strength = other.shot_strength();
                let owner = other.shot_owner();
                if strength.is_none_or(|s| s > 0) {
                    if let Some(owner) = owner {
                        let mut p = level.take_actor(owner).expect("a shot's owner is out of its slot");
                        let applied = self.try_apply_to_player(level, p.as_any().downcast_mut::<Player>().expect("a player"));
                        level.put_actor(owner, p);
                        if applied {
                            if strength.is_some() {
                                super::decrease_health(other, level, 1, None);
                            }
                            return true;
                        }
                    }
                }
            } else if let Some(p) = other.as_any().downcast_mut::<Player>() {
                if p.can_break_solid_objects() && self.try_apply_to_player(level, p) {
                    return true;
                }
            }
        }
        super::base_on_handle_collision(self, other, level)
    }
}

/// `Environment::Bird`: follows its player 55 px behind and 50 px up, and attacks enemies near it
pub struct Bird {
    pub base: ActorBase,
    /// `_type`: 0 Chuck (red, shoots), 1 Birdy (yellow, dives)
    pub ty: u8,
    /// `_owner` (a plain pointer in the C++: no reference)
    pub owner: Option<ActorId>,
    pub fire_cooldown: f32,
    pub attack_time: f32,
}

impl Bird {
    /// The bird of the player `owner` (`Player::SpawnBird()` makes it; the C++ finds the owner by its index
    /// in `OnActivatedAsync()`, but the owner is busy spawning it, out of its slot)
    pub fn new(owner: ActorId) -> Self {
        Bird { base: ActorBase::default(), ty: 0, owner: Some(owner), fire_cooldown: 60.0, attack_time: 0.0 }
    }

    /// `FlyAway()`
    pub fn fly_away(&mut self, level: &mut Level) {
        self.owner = None;
        self.fire_cooldown = 300.0;
        if self.attack_time > 0.0 {
            self.end_attack(level);
        }
    }

    /// `TryFire()`: the enemies within 260 px in front. The shots join the level during the query, as in the
    /// C++, so the query walks the tree they change ([`Level::find_collision_actors_by_radius_live`]).
    fn try_fire(&mut self, level: &mut Level) {
        let (x, y) = (self.base.pos.x, self.base.pos.y);
        let me = self.base.id;
        level.find_collision_actors_by_radius_live(me, x, y, 260.0, |level, id| {
            let e = match level.actor(id) {
                Some(o) if o.is_enemy() => o.base().pos,
                _ => return true,
            };
            let left = self.base.has(state::IS_FACING_LEFT);
            if if left { e.x > self.base.pos.x } else { e.x < self.base.pos.x } {
                return true;
            }
            match self.ty {
                // Chuck (red): two blaster shots, if there is room
                0 => {
                    let Some(owner) = self.owner else { return true };
                    self.base.set(state::COLLIDE_WITH_TILESET, true);
                    let mut params = TileCollisionParams { downwards: true, ..Default::default() };
                    let p = self.base.pos;
                    let aabb = Aabb { l: p.x - 2.0, t: p.y - 2.0, r: p.x + 2.0, b: p.y + 2.0 };
                    if level.is_position_empty(self, &aabb, &mut params) {
                        let at = (p.x as i32, p.y as i32, self.base.renderer.layer as i32 - 2);
                        let speed = self.base.speed;
                        super::weapons::fire_shot(level, 0, owner, at, 0, p, speed, 0.0, left);
                        super::weapons::fire_shot(level, 0, owner, at, 0, p, speed, if left { -0.18 } else { 0.18 }, left);
                        level.play_sfx(&self.base, "Fire", 0.5, 1.0);
                        self.fire_cooldown = 32.0;
                    }
                    self.base.set(state::COLLIDE_WITH_TILESET, false);
                }
                // Birdy (yellow): dives at the enemy
                1 => {
                    anim::set_animation(self, level, super::player::anim_state::SHOOT, false);
                    let (dx, dy) = (e.x - self.base.pos.x, e.y - self.base.pos.y);
                    let (nx, ny) = super::enemies::normalized(dx, dy);
                    self.base.speed = Vec2::new(nx * 6.0, ny * 6.0);
                    let mut angle = self.base.speed.y.atan2(self.base.speed.x);
                    if left {
                        angle += std::f32::consts::PI;
                    }
                    self.base.renderer.rotation = angle;
                    self.attack_time = super::enemies::length(dx, dy) * 0.2;
                    self.fire_cooldown = 140.0;
                    self.base.set(state::COLLIDE_WITH_OTHER_ACTORS, true);
                }
                _ => {}
            }
            true
        });
    }

    /// The end of a dive (`SetAnimation(Idle)`, no collisions, no rotation)
    fn end_attack(&mut self, level: &mut Level) {
        anim::set_animation(self, level, 0, false);
        self.attack_time = 0.0;
        self.base.set(state::COLLIDE_WITH_OTHER_ACTORS, false);
        self.base.renderer.rotation = 0.0;
    }
}

impl Actor for Bird {
    fn base(&self) -> &ActorBase {
        &self.base
    }

    fn on_animation_finished(&mut self, world: &mut dyn super::World) {
        anim::base_on_animation_finished(self, world);
        if let Some(level) = world.as_level() {
            level.play_sfx(&self.base, "Fly", 0.3, 1.0);
        }
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(
            state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION,
            false,
        );
        self.ty = details.params[0];
        self.base.metadata = match self.ty {
            0 => level.request_metadata("Object/BirdChuck"),
            1 => level.request_metadata("Object/BirdBirdy"),
            _ => None,
        };
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        let mut params = crate::tiles::TileCollisionParams::default();
        let Some(owner) = self.owner else {
            // fly away
            if self.fire_cooldown <= 0.0 {
                super::decrease_health(self, level, i32::MAX, None);
            } else {
                self.fire_cooldown -= time_mult;
                let dx = if self.base.has(state::IS_FACING_LEFT) { -8.0 } else { 8.0 };
                movement::move_instantly(self, level, Vec2::new(dx * time_mult, -time_mult), MoveType::RelativeForce, &mut params);
                let s = self.base.renderer.scale.0 + 0.014 * time_mult;
                self.base.renderer.scale = (s, s);
            }
            return;
        };
        if self.ty == 1 && self.attack_time > 0.0 {
            let v = self.base.speed;
            movement::move_instantly(self, level, Vec2::new(v.x * time_mult, v.y * time_mult), MoveType::RelativeForce, &mut params);
            self.attack_time -= time_mult;
            if self.attack_time <= 0.0 {
                anim::set_animation(self, level, 0, false);
                self.base.set(state::COLLIDE_WITH_OTHER_ACTORS, false);
                self.base.renderer.rotation = 0.0;
            }
            return self.tick_fire(level, time_mult);
        }
        // follow the player
        let (pp, player_left) = match level.actor(owner) {
            Some(p) => (p.base().pos, p.base().has(state::IS_FACING_LEFT)),
            None => unimplemented!("a bird updating while its player is out of its slot"),
        };
        let mut target = pp;
        target.x += if player_left { 55.0 } else { -55.0 };
        target.y -= 50.0;
        if self.base.has(state::IS_FACING_LEFT) != player_left {
            self.base.set(state::IS_FACING_LEFT, player_left);
            self.fire_cooldown = 40.0;
        }
        let t = 0.02 * time_mult;
        target.x = self.base.pos.x + t * (target.x - self.base.pos.x);
        target.y = self.base.pos.y + t * (target.y - self.base.pos.y);
        movement::move_instantly(self, level, target, MoveType::AbsoluteForce, &mut params);
        self.tick_fire(level, time_mult);
    }

    /// `OnHandleCollision()`: a diving Birdy hurts the first vulnerable enemy it touches
    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if self.attack_time > 0.0 && !other.base().has(state::IS_INVULNERABLE) && other.is_enemy() {
            super::decrease_health(other, level, 1, Some(self));
            self.end_attack(level);
            return true;
        }
        super::base_on_handle_collision(self, other, level)
    }
}

impl Bird {
    /// The fire step at the end of `OnUpdate()`
    fn tick_fire(&mut self, level: &mut Level, time_mult: f32) {
        if self.fire_cooldown <= 0.0 {
            self.try_fire(level);
        } else {
            self.fire_cooldown -= time_mult;
        }
    }
}

/// `Environment::BonusWarp`: for enough coins, a warp to a target (the player's side is in `Player`)
pub struct BonusWarp {
    pub base: ActorBase,
    warp_target: u8,
    fast: bool,
    cost: u8,
}

impl BonusWarp {
    pub fn new() -> Self {
        BonusWarp { base: ActorBase::default(), warp_target: u8::MAX, fast: false, cost: u8::MAX }
    }

    /// `GetCost()`
    pub fn cost(&self) -> i32 {
        self.cost as i32
    }

    /// `Activate(player)`
    pub fn activate(&mut self, level: &mut Level, player: &mut super::player::Player) {
        let (x, y) = level.warp_target(self.warp_target as u32);
        if x < 0.0 || y < 0.0 {
            return;
        }
        let flags = if self.fast { super::player::warp_flags::FAST } else { 0 };
        player.warp_to_position(level, Vec2::new(x, y), flags);
    }
}

impl Default for BonusWarp {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for BonusWarp {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.layer = self.base.renderer.layer.wrapping_sub(20);
        let p = &details.params;
        self.warp_target = p[0];
        self.fast = p[1] != 0;
        // (p[2], set laps, is read but not used by the C++)
        self.cost = p[3];
        self.base.set(state::CAN_BE_FROZEN, false);
        self.base.metadata = level.request_metadata("Object/BonusWarp");
        let anim_state = match self.cost {
            10 | 20 | 50 | 100 => self.cost as i32,
            _ => 0,
        };
        anim::set_animation(self, level, anim_state, false);
        true
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(28, 28);
    }
}


/// `Environment::SteamNote`: a puff that plays, hides for 80 frames and plays again (decoration only)
pub struct SteamNote {
    pub base: ActorBase,
    cooldown: f32,
}

impl SteamNote {
    pub fn new() -> Self {
        SteamNote { base: ActorBase::default(), cooldown: 0.0 }
    }
}

impl Default for SteamNote {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for SteamNote {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.pos.x -= 10.0;
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Object/SteamNote");
        anim::set_animation(self, level, 0, false);
        level.play_sfx(&self.base, "Appear", 0.4, 1.0);
        // "incorrectly positioned one tile up in share2.j2l": drop it onto the ground (`while (i-- > 0 && ...)`)
        self.on_update_hitbox();
        let mut moved = false;
        let mut i = 10;
        for step in [4.0, 1.0] {
            loop {
                let go = i > 0;
                i -= 1;
                if !go {
                    break;
                }
                let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                if !movement::move_instantly(self, level, Vec2::new(0.0, step), MoveType::Relative, &mut params) {
                    break;
                }
                moved = true;
            }
        }
        if moved {
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            movement::move_instantly(self, level, Vec2::new(0.0, 18.0), MoveType::RelativeForce, &mut params);
        }
        true
    }

    /// Not `ActorBase::OnUpdate()`: only the wait
    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        if self.cooldown > 0.0 {
            self.cooldown -= time_mult;
            if self.cooldown <= 0.0 {
                self.base.renderer.anim_time = 0.0;
                self.base.renderer.anim_paused = false;
                level.play_sfx(&self.base, "Appear", 0.4, 1.0);
            }
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(6, 6);
    }

    fn on_animation_finished(&mut self, _world: &mut dyn super::World) {
        self.base.renderer.anim_paused = true;
        self.cooldown = 80.0;
    }
}

/// `Environment::Moth`: rests until a player touches it, then flutters up and settles again
pub struct Moth {
    pub base: ActorBase,
    timer: f32,
    direction: i32,
}

impl Moth {
    pub fn new() -> Self {
        Moth { base: ActorBase::default(), timer: 0.0, direction: 0 }
    }
}

impl Default for Moth {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Moth {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.renderer.layer = self.base.renderer.layer.wrapping_add(20);
        self.base.set(state::CAN_BE_FROZEN, false);
        self.base.metadata = level.request_metadata("Object/Moth");
        anim::set_animation(self, level, details.params[0] as i32, false);
        self.base.renderer.anim_paused = true;
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        if self.timer > 0.0 {
            if self.base.has(state::CAN_JUMP) {
                self.timer = 0.0;
            } else {
                self.timer -= time_mult;
                let lerp = super::enemies::lerp_by_time;
                let fx = ((100.0 - self.timer) / 6.0).sin() * 4.0 * self.direction as f32;
                self.base.external_force.x = lerp(self.base.external_force.x, fx, 0.6, time_mult);
                let fy = -0.00005 * self.timer * self.timer;
                self.base.external_force.y = lerp(self.base.external_force.y, fy, 0.6, time_mult);
                let left = self.base.speed.x < 0.0;
                self.base.set(state::IS_FACING_LEFT, left);
            }
        } else if self.base.has(state::CAN_JUMP) {
            self.base.speed.x = 0.0;
            self.base.external_force = Vec2::default();
            self.base.renderer.anim_time = 0.0;
            self.base.renderer.anim_paused = true;
        } else if self.base.has(state::APPLY_GRAVITATION) {
            self.base.external_force.y = level.gravity * -0.8;
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if other.as_any().is::<Player>() {
            if self.timer <= 50.0 {
                self.timer = 100.0 - self.timer * 0.2;
                self.base.set(state::CAN_JUMP, false);
                self.direction = if level.rng.next_bool() { -1 } else { 1 };
                self.base.speed.x = level.rng.next_float_range(-1.4, 0.0) * self.direction as f32;
                self.base.speed.y = level.rng.next_float_range(-0.4, 0.0);
                self.base.renderer.anim_paused = false;
            }
            return true;
        }
        false
    }
}

/// `Copter::State`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopterState {
    Free,
    Mounted,
    Unmounted,
}

/// `Environment::Copter`: the floating lizard's copter (or a free one, event 64). A player without a
/// modifier mounts a free or an unmounted one. `SetModifier(LizardCopter, copter)` calls the copter's
/// `OnDetach()` at once, which destroys it; the player's reference keeps it in the scene (the update order).
pub struct Copter {
    pub base: ActorBase,
    phase: f32,
    pub state: CopterState,
    origin_pos: Vec2,
    /// `_noise` and its gain, fading out (audio only)
    noise: Option<crate::sound::SoundId>,
    noise_gain: f32,
    noise_dec: f32,
}

impl Copter {
    pub fn new() -> Self {
        Copter { base: ActorBase::default(), phase: 0.0, state: CopterState::Free, origin_pos: Vec2::default(), noise: None, noise_gain: 0.0, noise_dec: 0.0 }
    }

    /// `Unmount(timeLeft)`: it rises and fades away
    pub fn unmount(&mut self, level: &mut Level, time_left: f32) {
        if self.state == CopterState::Mounted {
            self.state = CopterState::Unmounted;
            self.phase = time_left;
            self.noise = level.play_sfx(&self.base, "Copter", 0.8, 0.8);
            if self.noise.is_some() {
                level.sound.send(|id| crate::sound::SoundCmd::Looping(id, true), self.noise);
                self.noise_gain = 0.8 * crate::sound::SFX_VOLUME;
                self.noise_dec = self.noise_gain * 0.005;
            }
            self.base.set(state::APPLY_GRAVITATION, true);
        }
    }
}

impl Default for Copter {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Copter {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.state = if details.params[0] != 0 { CopterState::Mounted } else { CopterState::Free };
        self.base.set(state::CAN_BE_FROZEN | state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Enemy/LizardFloat");
        anim::set_animation(self, level, 1, false);
        self.origin_pos = self.base.pos;
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        match self.state {
            CopterState::Free => {
                self.phase += time_mult * 0.05;
                let to = Vec2::new(self.origin_pos.x, self.origin_pos.y + self.phase.sin() * 4.0);
                let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
                movement::move_instantly(self, level, to, MoveType::Absolute, &mut params);
                self.on_update_hitbox();
            }
            CopterState::Unmounted => {
                super::base_on_update(self, level, time_mult);
                self.base.speed.y = level.gravity * -0.5;
                // (the fading is drawing only)
                self.phase -= time_mult;
                if self.phase <= 0.0 {
                    super::decrease_health(self, level, i32::MAX, None);
                }
            }
            CopterState::Mounted => {}
        }
        if self.noise.is_some() {
            let g = self.noise_gain - self.noise_dec * time_mult;
            if g <= 0.0 {
                level.sound.stop(&mut self.noise);
            } else {
                self.noise_gain = g;
                level.sound.send(|id| crate::sound::SoundCmd::Gain(id, g), self.noise);
                level.sound.send(|id| crate::sound::SoundCmd::Position(id, self.base.pos), self.noise);
            }
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if matches!(self.state, CopterState::Free | CopterState::Unmounted) {
            if let Some(p) = other.as_any().downcast_mut::<Player>() {
                if p.active_modifier == Modifier::None && p.set_modifier_with_decor(level, Modifier::LizardCopter, Some(self.base.id)) {
                    // SetModifier() → OnDetach(): the copter destroys itself
                    super::decrease_health(self, level, i32::MAX, None);
                    self.state = CopterState::Mounted;
                    // (the alpha: nothing headless)
                    level.play_sfx(&self.base, "CopterPre", 1.0, 1.0);
                    return true;
                }
            }
        }
        super::base_on_handle_collision(self, other, level)
    }

    /// `~Copter()`
    fn on_destroyed(&mut self, level: &mut Level) {
        level.sound.stop(&mut self.noise);
    }
}

/// `Environment::Bomb`: the floating lizard's bomb (or event 56); it goes off after 40–90 frames and hurts
/// the players within 40 px
pub struct Bomb {
    pub base: ActorBase,
    time_left: f32,
}

impl Bomb {
    pub fn new() -> Self {
        Bomb { base: ActorBase::default(), time_left: 0.0 }
    }
}

impl Default for Bomb {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Bomb {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        // the constructor's `Random().NextFloat(40.0f, 90.0f)`
        self.time_left = level.rng.next_float_range(40.0, 90.0);
        self.base.set(state::IS_FACING_LEFT, details.params[1] != 0);
        self.base.health = i32::MAX;
        self.base.elasticity = 0.3;
        self.base.metadata = level.request_metadata(match details.params[0] {
            1 => "Enemy/LizardFloat",
            2 => "Enemy/LizardFloatXmas",
            _ => "Object/Bomb",
        });
        anim::set_animation(self, level, 2, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        if self.base.frozen_time_left > 0.0 {
            return;
        }
        self.time_left -= time_mult;
        if self.time_left <= 0.0 {
            super::decrease_health(self, level, i32::MAX, None);
        }
    }

    fn on_update_hitbox(&mut self) {
        self.base.update_hitbox(6, 6);
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        level.find_collision_actors_by_radius_lent(Some(self), p.x, p.y, 40.0, |l| !l.is_player(), |level, _me, other| {
            if let Some(pl) = other.and_then(|o| o.as_any().downcast_mut::<Player>()) {
                if pl.sugar_rush_left <= 0.0 {
                    let push_left = p.x > pl.base.pos.x;
                    pl.take_damage(level, 1, if push_left { -8.0 } else { 8.0 });
                }
            }
            true
        });
        Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32), ExplosionType::Large, 1.0);
        level.play_common_sfx("Bomb", p, 1.0, 1.0);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Environment::AmbientSound` (34) and `Environment::AmbientBubbles` (35): a looping sound and bubble debris,
/// nothing headless (no audio, and the bubbles need a texture before they draw a random number; here they draw
/// from the debris' own generator). They still take their place in the actor list and the update order.
pub struct Ambient {
    pub base: ActorBase,
    /// `AmbientSound`'s update is `ActorBase::OnUpdate()`; the bubbles' only spawns bubbles
    sound: bool,
    /// The bubbles' `_speed`, `_cooldown`, `_bubblesLeft`, `_delay`
    bubbles: (i32, f32, i32, f32),
    /// `_sound` (audio only; the level change silences it, as the C++ destructor does)
    playing: Option<crate::sound::SoundId>,
}

impl Ambient {
    pub fn sound() -> Self {
        Ambient { base: ActorBase::default(), sound: true, bubbles: (0, 0.0, 0, 0.0), playing: None }
    }
    pub fn bubbles() -> Self {
        Ambient { base: ActorBase::default(), sound: false, bubbles: (0, 0.0, 0, 0.0), playing: None }
    }
}

impl Actor for Ambient {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.base.set(state::FORCE_DISABLE_COLLISIONS, true);
        if self.sound {
            self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_SOLID_OBJECTS | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION, false);
            self.base.metadata = level.request_metadata("Common/AmbientSound");
            let gain = 0.2 * (details.params[1] as f32 / 255.0);
            let key = match details.params[0] {
                0 => "AmbientWind",
                1 => "AmbientFire",
                2 => "AmbientScienceNoise",
                _ => "",
            };
            if !key.is_empty() {
                self.playing = level.play_sfx(&self.base, key, gain, 1.0);
                level.sound.send(|id| crate::sound::SoundCmd::Looping(id, true), self.playing);
            }
        } else {
            self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION, false);
            self.base.metadata = level.request_metadata("Common/AmbientBubbles");
            self.bubbles.0 = details.params[0] as i32;
        }
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        if self.sound {
            super::base_on_update(self, level, time_mult);
            return;
        }
        // `AmbientBubbles::OnUpdate()`: nothing at all with the particles off
        const BASE_TIME: f32 = 20.0;
        if level.tile_map.particles == 0 {
            return;
        }
        let (speed, cooldown, left, delay) = &mut self.bubbles;
        *cooldown -= time_mult;
        if *cooldown <= 0.0 {
            let n = *left;
            *left = *speed;
            *cooldown = BASE_TIME;
            level.tile_map.create_bubbles(&self.base, n);
        } else if *left > 0 {
            *delay -= time_mult;
            if *delay <= 0.0 {
                *left -= 1;
                *delay = BASE_TIME / *speed as f32;
                level.tile_map.create_bubbles(&self.base, 1);
            }
        }
    }

    /// `~AmbientSound()`
    fn on_destroyed(&mut self, level: &mut Level) {
        level.sound.stop(&mut self.playing);
    }
}

const EVA_TRANSITION_IDLE_BORED: i32 = 0x4000_0019;
const EVA_TRANSITION_ATTACK: i32 = 0x4F00_0001;
const EVA_TRANSITION_ATTACK_END: i32 = 0x4F00_0002;
/// The kiss's callback; the id carries the captured player (`CB_EVA_KISS + player id`)
const CB_EVA_KISS: u32 = 0x1000_0000;

/// `Environment::Eva`: Eva Earlong; a frog touching her is kissed back into the player's own character
pub struct Eva {
    pub base: ActorBase,
    animation_time: f32,
}

impl Eva {
    pub fn new() -> Self {
        Eva { base: ActorBase::default(), animation_time: 0.0 }
    }
}

impl Default for Eva {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for Eva {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Object/Eva");
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        if self.base.current_transition.is_none() {
            if self.animation_time <= 0.0 {
                anim::set_transition(self, level, EVA_TRANSITION_IDLE_BORED, true, None);
                self.animation_time = level.rng.next_float_range(160.0, 200.0);
            } else {
                self.animation_time -= time_mult;
            }
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn super::World) {
        if id >= CB_EVA_KISS {
            let pid = (id - CB_EVA_KISS) as ActorId;
            let level = world.as_level().expect("Eva outside the level");
            let mut p = level.take_actor(pid).unwrap_or_else(|| unimplemented!("Eva kissing a player out of its slot"));
            let pl = p.as_any().downcast_mut::<Player>().expect("a player");
            // MorphRevert()
            let original = pl.player_type_original;
            pl.morph_to(level, original);
            level.put_actor(pid, p);
            level.play_sfx(&self.base, "Kiss", 0.8, 1.0);
            anim::set_transition(self, level, EVA_TRANSITION_ATTACK_END, false, None);
        }
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(p) = other.as_any().downcast_mut::<Player>() {
            if p.player_type == super::player::player_type::FROG && p.disable_controllable(level, 160.0) {
                let cb = CB_EVA_KISS + p.base.id as u32;
                anim::set_transition(self, level, EVA_TRANSITION_ATTACK, false, Some(cb));
            }
            return true;
        }
        super::base_on_handle_collision(self, other, level)
    }
}

/// `SwingingVine::ChunkCount`
const VINE_CHUNK_COUNT: usize = 16;
/// `SwingingVine::ChunkSize`
const VINE_CHUNK_SIZE: f32 = 136.0 / VINE_CHUNK_COUNT as f32;
/// `SwingingVine::ChunkPhaseStep`
const VINE_CHUNK_PHASE_STEP: f32 = 0.64 / VINE_CHUNK_COUNT as f32;

/// `Environment::SwingingVine`: a vine of 16 chunks swinging with the level clock; a player touching its tip
/// hangs from it and swings along
pub struct SwingingVine {
    pub base: ActorBase,
    phase: f32,
    just_turned: bool,
}

impl SwingingVine {
    pub fn new() -> Self {
        SwingingVine { base: ActorBase::default(), phase: 0.0, just_turned: false }
    }
}

impl Default for SwingingVine {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for SwingingVine {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    /// `~SwingingVine()` lets go of the players hanging from it
    fn carries_players(&self) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET | state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata("Object/SwingingVine");
        anim::set_animation(self, level, 0, false);
        let o = self.base.origin_tile;
        self.phase = o.0 as f32 + o.1 as f32 * 0.5;
        self.base.renderer.anim_paused = true;
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        super::base_on_update(self, level, time_mult);
        let current_phase = self.phase + 0.04 * level.elapsed_frames;
        let pos = self.base.pos;
        let mut last = Vec2::default();
        for i in 0..VINE_CHUNK_COUNT {
            let angle = super::sin_approx(current_phase - i as f32 * VINE_CHUNK_PHASE_STEP) * 1.2 + std::f32::consts::FRAC_PI_2;
            let distance = VINE_CHUNK_SIZE * (i as f32).powf(0.95);
            last = Vec2::new(pos.x + super::cos_approx(angle) * distance, pos.y + super::sin_approx(angle) * distance);
        }
        self.base.aabb_inner = Aabb { l: last.x - 10.0, t: last.y - 10.0, r: last.x + 10.0, b: last.y + 10.0 };

        let me = self.base.id;
        level.lend(self);
        for pid in level.players.clone() {
            let Some(mut pa) = level.take_actor(pid) else { unimplemented!("a swinging vine meeting a player out of its slot") };
            let p = pa.as_any().downcast_mut::<Player>().expect("a player");
            if p.carrying_object == Some(me) {
                let chunk_angle = super::sin_approx(current_phase - (VINE_CHUNK_COUNT - 1) as f32 * VINE_CHUNK_PHASE_STEP) * 0.6;
                let prev = p.base.pos;
                // `lastChunk + Vector2(chunkAngle * -22.0f, 20.0f + std::abs(chunkAngle) * -10.0f)`: the offset first
                let new_pos = Vec2::new(last.x + chunk_angle * -22.0, last.y + (20.0 + chunk_angle.abs() * -10.0));
                let mut params = p.move_params();
                movement::move_instantly(p, level, new_pos, MoveType::Absolute, &mut params);
                if self.just_turned {
                    let left = p.base.has(state::IS_FACING_LEFT);
                    p.base.set(state::IS_FACING_LEFT, !left);
                    self.just_turned = false;
                } else if p.base.has(state::IS_FACING_LEFT) {
                    if new_pos.x > prev.x {
                        p.base.renderer.anim_time = 0.0;
                        self.just_turned = true;
                    }
                } else if new_pos.x < prev.x {
                    p.base.renderer.anim_time = 0.0;
                    self.just_turned = true;
                }
                p.base.renderer.rotation = chunk_angle;
            }
            level.put_actor(pid, pa);
        }
        level.unlend();
        self.base.state |= state::IS_DIRTY;
    }

    fn on_update_hitbox(&mut self) {}

    fn on_handle_collision(&mut self, other: &mut DynActor, _level: &mut Level) -> bool {
        if let Some(p) = other.as_any().downcast_mut::<Player>() {
            if p.spring_cooldown <= 0.0 {
                p.update_carrying_object_vine(self.base.id);
            }
            return true;
        }
        false
    }
}
