//! `SolidObjectBase`, `Solid::GenericContainer` and the actors built on them (`Solid::AmmoCrate`,
//! `Solid::PowerUpWeaponMonitor`).
//!
//! A solid object is out of its slot while it updates, but the players it carries collide with it when they
//! move. So the carrying half of `SolidObjectBase::OnUpdate()` runs after the object is back in its slot: its
//! `on_update` leaves a [`CarryUpdate`] that the level picks up with [`Actor::take_carry_update`] and passes to
//! [`update_carried_players`] (nothing else happens in between).

use super::movement::{self, MoveType};
use super::player::Player;
use super::{anim, state, ActivationDetails, Actor, ActorBase, Aabb, DynActor, Vec2, World};
use crate::event_type::EventType;
use crate::level::{ActorId, Level};
use crate::tiles::TileCollisionParams;

/// `SolidObjectBase::PushSpeed`
const PUSH_SPEED: f32 = 0.5;
/// `SolidObjectBase::PushDecayTime`
const PUSH_DECAY_TIME: f32 = 6.0;

/// `WeaponType::Count`
const WEAPON_COUNT: usize = 10;

/// The data members of `SolidObjectBase`
#[derive(Clone, Debug, Default)]
pub struct Solid {
    /// `IsOneWay`
    pub is_one_way: bool,
    /// `Movable`
    pub movable: bool,
    pub pushing_speed_x: f32,
    pub pushing_time: f32,
}

/// The half of `SolidObjectBase::OnUpdate()` that moves the players (see the module docs)
#[derive(Clone, Copy, Debug)]
pub struct CarryUpdate {
    /// `_pushingTime > 0`: otherwise every player just stops being carried by it
    pub pushing: bool,
    /// How far the object moved this update
    pub diff: Vec2,
    /// `AABBInner` with the top 1 px higher
    pub aabb: Aabb,
    pub time_mult: f32,
    /// A moving platform's type: its own carrying ([`super::moving_platform::update_players`])
    pub platform: Option<u8>,
}

/// `SolidObjectBase::SolidObjectBase()`: the state flags
pub fn init_solid(a: &mut ActorBase) {
    a.set(
        state::COLLIDE_WITH_SOLID_OBJECTS | state::COLLIDE_WITH_SOLID_OBJECTS_BELOW | state::IS_SOLID_OBJECT | state::SKIP_PER_PIXEL_COLLISIONS,
        true,
    );
}

/// The solid-object half of an actor: lets the player push it and lets it carry players
pub trait SolidActor: Actor {
    fn solid(&mut self) -> &mut Solid;
}

/// `SolidObjectBase::TryPushInternal()`
fn try_push_internal<A: SolidActor + ?Sized>(actor: &mut A, level: &mut Level, time_mult: f32, speed_x: f32) -> bool {
    let a = actor.base();
    let far_x = if speed_x < 0.0 { a.aabb_inner.l } else { a.aabb_inner.r };
    let far_y = (a.aabb_inner.t + a.aabb_inner.b) * 0.5;
    let mut params = TileCollisionParams { downwards: a.speed.y >= 0.0, ..Default::default() };
    let prev = a.state;
    actor.base_mut().set(state::COLLIDE_WITH_SOLID_OBJECTS_BELOW, false);
    let aabb = Aabb { l: far_x - 1.0, t: far_y - 1.0, r: far_x + 1.0, b: far_y + 1.0 };
    let success = level.is_position_empty(actor.as_dyn(), &aabb, &mut params);
    actor.base_mut().state = prev;
    if success {
        let mut i = 0;
        while i >= -2 {
            let d = Vec2::new(speed_x * time_mult, i as f32 * time_mult);
            if movement::move_instantly(actor.as_dyn(), level, d, MoveType::Relative, &mut params) {
                return true;
            }
            i -= 2;
        }
    }
    false
}

/// `SolidObjectBase::Push(left, timeMult)`: the object's speed (0 when it does not move)
pub fn push<A: SolidActor + ?Sized>(actor: &mut A, level: &mut Level, left: bool, time_mult: f32) -> f32 {
    if actor.solid().movable {
        let s = actor.solid();
        if s.pushing_time > 0.0 {
            s.pushing_time = PUSH_DECAY_TIME;
            return s.pushing_speed_x;
        }
        let speed_x = if left { -PUSH_SPEED } else { PUSH_SPEED };
        if try_push_internal(actor, level, time_mult, speed_x) {
            let s = actor.solid();
            s.pushing_speed_x = speed_x;
            s.pushing_time = PUSH_DECAY_TIME;
            return speed_x;
        }
    }
    0.0
}

/// `SolidObjectBase::OnUpdate()` up to the players (`ActorBase::OnUpdate()`, then the push): what to do with
/// them once the object is back in its slot
pub fn solid_on_update<A: SolidActor + ?Sized>(actor: &mut A, level: &mut Level, time_mult: f32) -> CarryUpdate {
    super::base_on_update(actor.as_dyn(), level, time_mult);
    let last_pos = actor.base().pos;
    if actor.solid().pushing_time > 0.0 {
        if actor.base().frozen_time_left <= 0.0 {
            actor.solid().pushing_time -= time_mult;
        }
        let speed_x = actor.solid().pushing_speed_x;
        if !try_push_internal(actor, level, time_mult, speed_x) {
            actor.solid().pushing_time = 0.0;
        }
    }
    let pushing = actor.solid().pushing_time > 0.0;
    let a = actor.base();
    let mut aabb = a.aabb_inner;
    aabb.t -= 1.0;
    CarryUpdate { pushing, diff: Vec2::new(a.pos.x - last_pos.x, a.pos.y - last_pos.y), aabb, time_mult, platform: None }
}

pub(crate) fn overlaps(a: &Aabb, b: &Aabb) -> bool {
    a.l <= b.r && a.r >= b.l && a.t <= b.b && a.b >= b.t
}

/// The rest of `SolidObjectBase::OnUpdate()`, with the object `id` back in its slot
pub fn update_carried_players(level: &mut Level, id: ActorId, carry: CarryUpdate) {
    if let Some(ty) = carry.platform {
        return super::moving_platform::update_players(level, id, carry, ty);
    }
    for pid in level.players.clone() {
        let Some(mut boxed) = level.take_actor(pid) else {
            unimplemented!("a solid object updating while a player is out of its slot");
        };
        let p = boxed.as_any().downcast_mut::<Player>().expect("a player");
        if !carry.pushing {
            p.cancel_carrying_object(Some(id));
        } else if p.carrying_object == Some(id) {
            let mut aabb3 = carry.aabb;
            aabb3.t -= 1.0;
            if overlaps(&aabb3, &p.base.aabb_inner) && p.base.has(state::APPLY_GRAVITATION) {
                // "Try to adjust Y, because it collides with the box sometimes"
                let mut success = false;
                let pp = p.base.pos;
                let mut adjusted = Vec2::new(pp.x + carry.diff.x, pp.y + carry.diff.y);
                for _ in 0..8 {
                    let mut params = TileCollisionParams { downwards: p.base.speed.y >= 0.0, ..Default::default() };
                    if movement::move_instantly(p, level, adjusted, MoveType::Absolute, &mut params) {
                        success = true;
                        break;
                    }
                    adjusted.y -= 0.5 * carry.time_mult;
                }
                if !success {
                    let mut params = TileCollisionParams { downwards: p.base.speed.y >= 0.0, ..Default::default() };
                    movement::move_instantly(p, level, Vec2::new(0.0, carry.diff.y), MoveType::Relative, &mut params);
                }
                p.update_carrying_object(id);
            } else {
                p.cancel_carrying_object(None);
            }
        } else if overlaps(&carry.aabb, &p.base.aabb_inner) && p.base.speed.y >= carry.diff.y * carry.time_mult && !p.can_move_vertically() {
            p.update_carrying_object(id);
        }
        level.put_actor(pid, boxed);
    }
}

/// One `GenericContainer::ContainerContent`
#[derive(Clone, Copy, Debug)]
pub struct ContainerContent {
    pub ty: EventType,
    pub count: i32,
    pub params: [u8; 16],
}

/// `GenericContainer::AddContent()`
pub fn add_content(content: &mut Vec<ContainerContent>, ty: EventType, count: i32, params: &[u8]) {
    if count > 0 {
        let mut p = [0u8; 16];
        p[..params.len()].copy_from_slice(params);
        content.push(ContainerContent { ty, count, params: p });
    }
}

/// `GenericContainer::SpawnContent()`
pub fn spawn_content(actor: &mut DynActor, content: &mut Vec<ContainerContent>, level: &mut Level) {
    if content.is_empty() {
        return;
    }
    let a = actor.base();
    let mut extended = a.aabb;
    extended.l -= 20.0;
    extended.r += 20.0;
    extended.t -= 20.0;
    // (the C++ sets the collision flags for the test and puts them back before it: the test runs with the
    // object's own flags)
    let mut params = TileCollisionParams { downwards: true, ..Default::default() };
    let max_count = content.iter().map(|c| c.count).max().unwrap_or(0);
    let can_throw_far = max_count > 1 && level.is_position_empty(actor, &extended, &mut params);
    let n = content.len() as f32;
    let pos = actor.base().pos;
    for item in content.iter() {
        for _ in 0..item.count {
            let (x, y, fx, fy);
            if item.count > 1 {
                if can_throw_far {
                    fx = level.rng.next_float_range(-6.0, 6.0);
                    fy = level.rng.next_float_range(-0.8, 0.0);
                    x = pos.x + fx * (2.0 + n * 0.1);
                    y = pos.y + fy * (12.0 + n * 0.2);
                } else {
                    fx = level.rng.next_float_range(-4.0, 4.0);
                    fy = level.rng.next_float_range(-0.4, 0.0);
                    x = pos.x + fx * (1.0 + n * 0.1);
                    y = pos.y + fy * (4.0 + n * 0.2);
                }
            } else {
                fx = 0.0;
                fy = 0.0;
                x = pos.x;
                y = pos.y;
            }
            if let Some(mut spawned) = level.spawn_event_at(item.ty, &item.params, 0, x as i32, y as i32, actor.base().renderer.layer as i32 - 10) {
                let b = spawned.base_mut();
                b.external_force.x += fx;
                b.external_force.y += fy;
                level.add_actor(spawned);
            }
        }
    }
    content.clear();
}

/// `Player::CanBreakSolidObjects()` for the actor on the other side of a collision
fn breaks_solid_objects(other: &mut DynActor) -> bool {
    other.as_any().downcast_mut::<Player>().is_some_and(|p| p.can_break_solid_objects())
}

/// `AnimState::TransitionDeath`
const TRANSITION_DEATH: i32 = 0x4000_000F;
/// The death transition's callback (`GenericContainer::OnPerish()`)
const CB_PERISH: u32 = 1;

/// Which crate (`Solid::AmmoCrate`, `Solid::CrateContainer`, `Solid::GemCrate`: the same but for what they hold
/// and how they perish)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrateKind {
    Ammo,
    Generic,
    Gem,
    /// `AmmoBarrel`, `BarrelContainer`, `GemBarrel`: the same contents, but only some weapons break a barrel
    BarrelAmmo,
    Barrel,
    BarrelGem,
}

/// The weapons that break a barrel (RF, seeker, pepper, electro); the rest ricochet off it
fn breaks_barrel(c: &mut DynActor) -> bool {
    use super::weapons::{ElectroShot, PepperShot, RfShot, SeekerShot};
    let a = c.as_any();
    a.is::<RfShot>() || a.is::<SeekerShot>() || a.is::<PepperShot>() || a.is::<ElectroShot>()
}

/// `Solid::AmmoCrate`, `Solid::CrateContainer` and `Solid::GemCrate`
pub struct AmmoCrate {
    pub base: ActorBase,
    pub solid: Solid,
    pub content: Vec<ContainerContent>,
    pub kind: CrateKind,
    carry: Option<CarryUpdate>,
}

impl AmmoCrate {
    pub fn new() -> Self {
        Self::of(CrateKind::Ammo)
    }

    pub fn of(kind: CrateKind) -> Self {
        let mut base = ActorBase::default();
        init_solid(&mut base);
        AmmoCrate { base, solid: Solid::default(), content: Vec::new(), kind, carry: None }
    }

    /// The death transition, its callback `GenericContainer::OnPerish()`, and the content out at once
    fn perish_with_transition(&mut self, level: &mut Level) -> bool {
        self.base.frozen_time_left = self.base.frozen_time_left.min(1.0);
        anim::set_transition(self, level, TRANSITION_DEATH, false, Some(CB_PERISH));
        let mut content = std::mem::take(&mut self.content);
        spawn_content(self, &mut content, level);
        self.content = content;
        true
    }

    /// `GenericContainer::OnPerish()`: the content, then `ActorBase::OnPerish()`
    fn container_on_perish(&mut self, level: &mut Level) -> bool {
        let mut content = std::mem::take(&mut self.content);
        spawn_content(self, &mut content, level);
        self.content = content;
        super::base_on_perish(&mut self.base, level)
    }
}

impl Default for AmmoCrate {
    fn default() -> Self {
        Self::new()
    }
}

impl SolidActor for AmmoCrate {
    fn solid(&mut self) -> &mut Solid {
        &mut self.solid
    }
}

impl Actor for AmmoCrate {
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

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.solid.movable = true;
        let p = &details.params;
        let barrel = matches!(self.kind, CrateKind::BarrelAmmo | CrateKind::Barrel | CrateKind::BarrelGem);
        match self.kind {
            CrateKind::Barrel | CrateKind::BarrelGem | CrateKind::BarrelAmmo => {
                match self.kind {
                    CrateKind::Barrel => {
                        let ty = EventType(u16::from_le_bytes([p[0], p[1]]));
                        let count = p[2] as i32;
                        if ty != EventType::EMPTY && count > 0 {
                            add_content(&mut self.content, ty, count, &p[3..16]);
                        }
                    }
                    CrateKind::BarrelGem => {
                        for g in 0..4u8 {
                            add_content(&mut self.content, EventType::GEM, p[g as usize] as i32, &[g]);
                        }
                    }
                    _ => {
                        if p[0] != 0 {
                            add_content(&mut self.content, EventType::AMMO, 5, &p[..1]);
                        }
                    }
                }
                debug_assert!(barrel);
                self.base.metadata = level.request_metadata("Object/BarrelContainer");
                anim::set_animation(self, level, 0, false);
                return true;
            }
            CrateKind::Generic => {
                let ty = EventType(u16::from_le_bytes([p[0], p[1]]));
                let count = p[2] as i32;
                if ty != EventType::EMPTY && count > 0 {
                    add_content(&mut self.content, ty, count, &p[3..16]);
                }
                self.base.metadata = level.request_metadata("Object/Crate/Generic");
                anim::set_animation(self, level, 0, false);
                return true;
            }
            CrateKind::Gem => {
                for g in 0..4u8 {
                    add_content(&mut self.content, EventType::GEM, p[g as usize] as i32, &[g]);
                }
                self.base.metadata = level.request_metadata("Object/Crate/Generic");
                anim::set_animation(self, level, 0, false);
                return true;
            }
            _ => {}
        }
        let weapon = details.params[0];
        if weapon != 0 {
            add_content(&mut self.content, EventType::AMMO, 5, &details.params[..1]);
        }
        let path = match weapon {
            1 => "Object/Crate/AmmoBouncer",
            2 => "Object/Crate/AmmoFreezer",
            3 => "Object/Crate/AmmoSeeker",
            4 => "Object/Crate/AmmoRF",
            5 => "Object/Crate/AmmoToaster",
            6 => "Object/Crate/AmmoTNT",
            7 => "Object/Crate/AmmoPepper",
            8 => "Object/Crate/AmmoElectro",
            _ => "Object/Crate/Generic",
        };
        self.base.metadata = level.request_metadata(path);
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.carry = Some(solid_on_update(self, level, time_mult));
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if self.base.health == 0 {
            return super::base_on_handle_collision(self, other, level);
        }
        let barrel = matches!(self.kind, CrateKind::BarrelAmmo | CrateKind::Barrel | CrateKind::BarrelGem);
        if let Some(strength) = other.shot_strength() {
            if barrel {
                // (the gem barrel breaks without Reforged too)
                if (level.is_reforged || self.kind == CrateKind::BarrelGem) && breaks_barrel(other) {
                    super::decrease_health(self, level, strength, Some(other));
                    super::decrease_health(other, level, i32::MAX, None);
                } else {
                    let id = self.base.id;
                    super::weapons::trigger_ricochet(other, level, Some(id));
                }
                return true;
            }
            if strength > 0 {
                super::decrease_health(self, level, strength, Some(other));
                super::decrease_health(other, level, 1, None);
                return true;
            }
        } else if other.is_tnt() {
            super::decrease_health(self, level, i32::MAX, Some(other));
            return true;
        } else if breaks_solid_objects(other) {
            super::decrease_health(self, level, i32::MAX, Some(other));
            return true;
        }
        super::base_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        level.play_sfx(&self.base, "Break", 1.0, 1.0);
        // the debris (its own generator): the crumbling sprite, then the planks or staves and hoops
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
        let pieces: &[(i32, i32)] = if matches!(self.kind, CrateKind::Barrel | CrateKind::BarrelGem | CrateKind::BarrelAmmo) {
            &[(1, 3), (2, 3), (3, 2), (4, 1)]
        } else {
            &[(1, 3), (2, 2)]
        };
        for &(st, n) in pieces {
            level.tile_map.create_sprite_debris_of(&self.base, st, n);
        }
        if matches!(self.kind, CrateKind::Barrel | CrateKind::BarrelGem) || (self.kind == CrateKind::BarrelAmmo && !self.content.is_empty()) {
            // a barrel breaks at once
            return self.container_on_perish(level);
        }
        if self.kind != CrateKind::BarrelAmmo {
            self.base.set(state::COLLIDE_WITH_TILESET | state::COLLIDE_WITH_OTHER_ACTORS | state::APPLY_GRAVITATION, false);
        }
        if self.kind != CrateKind::Ammo && self.kind != CrateKind::BarrelAmmo {
            return self.perish_with_transition(level);
        }
        if self.content.is_empty() {
            // Random ammo: of the weapons the living players have ammo for (the player breaking it may be the
            // collider, out of its slot)
            let mut weapon_types = Vec::new();
            let collider_id = collider.as_ref().map(|c| c.base().id);
            let mut collider = collider;
            for pid in level.players.clone() {
                let ammo = if Some(pid) == collider_id {
                    let p = collider.as_deref_mut().and_then(|c| c.as_any().downcast_mut::<Player>()).expect("a player");
                    (p.health(), p.weapon_ammo)
                } else {
                    let p = level.actor(pid).and_then(|a| a.as_any().downcast_mut::<Player>());
                    let p = p.unwrap_or_else(|| unimplemented!("an ammo crate perishing while a player is out of its slot"));
                    (p.health(), p.weapon_ammo)
                };
                if ammo.0 <= 0 {
                    continue;
                }
                for (i, &n) in ammo.1.iter().enumerate().take(WEAPON_COUNT).skip(1) {
                    if n > 0 {
                        weapon_types.push(i as u8);
                    }
                }
            }
            if weapon_types.is_empty() {
                weapon_types.push(1);
            }
            let n = level.rng.next_range(4, 7);
            for _ in 0..n {
                let w = weapon_types[level.rng.next_range(0, weapon_types.len() as u32) as usize];
                add_content(&mut self.content, EventType::AMMO, 1, &[w]);
            }
            if self.kind == CrateKind::BarrelAmmo {
                return self.container_on_perish(level);
            }
            self.perish_with_transition(level)
        } else {
            self.container_on_perish(level)
        }
    }

    fn on_transition_callback(&mut self, id: u32, world: &mut dyn World) {
        if id == CB_PERISH {
            let level = world.as_level().expect("a container perishing outside the level");
            self.container_on_perish(level);
        }
    }
}

/// `Solid::PowerUpWeaponMonitor`: a pushable monitor; a player's special move (or a shot, once the weapons
/// are ported) breaks it for 25 ammo and the weapon's upgrade
pub struct PowerUpWeaponMonitor {
    pub base: ActorBase,
    pub solid: Solid,
    /// `_weaponType` (`_shieldType` of a shield monitor)
    pub weapon: u8,
    /// `PowerUpShieldMonitor`: the same monitor, giving a 30-second shield instead
    pub shield: bool,
    /// `PowerUpMorphMonitor`: the same monitor, morphing the player instead (`weapon` holds the `MorphType`)
    pub morph: bool,
    carry: Option<CarryUpdate>,
}

impl PowerUpWeaponMonitor {
    pub fn new() -> Self {
        let mut base = ActorBase::default();
        init_solid(&mut base);
        PowerUpWeaponMonitor { base, solid: Solid::default(), weapon: 0, shield: false, morph: false, carry: None }
    }

    pub fn shield() -> Self {
        PowerUpWeaponMonitor { shield: true, ..Self::new() }
    }

    pub fn morph() -> Self {
        PowerUpWeaponMonitor { morph: true, ..Self::new() }
    }

    /// `GetTargetType(currentType)`: Swap2 trades Jazz and Spaz, Swap3 cycles the three (the bird is a TODO
    /// in the C++ too)
    fn morph_target(&self, current: u8) -> Option<u8> {
        use super::player::player_type as pt;
        match self.weapon {
            0 => Some(if current != pt::JAZZ { pt::JAZZ } else { pt::SPAZ }),
            1 => Some(match current {
                pt::SPAZ => pt::LORI,
                pt::LORI => pt::JAZZ,
                _ => pt::SPAZ,
            }),
            _ => None,
        }
    }

    /// `DestroyAndApplyToPlayer(player)`
    fn destroy_and_apply_to_player(&mut self, level: &mut Level, other: &mut DynActor) {
        let p = other.as_any().downcast_mut::<Player>().expect("a player");
        if self.morph {
            if let Some(ty) = self.morph_target(p.player_type) {
                if !p.morph_to(level, ty) {
                    p.morph_to(level, super::player::player_type::JAZZ);
                }
                // (`OnPerish()`'s debris, made while the monitor still has its frame)
                level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
                super::decrease_health(self, level, i32::MAX, Some(other));
                level.play_sfx(&self.base, "Break", 1.0, 1.0);
            }
            return;
        }
        if self.shield {
            // SetShield() always succeeds
            p.set_shield(self.weapon, 30.0 * 60.0);
        } else {
            let gp = level.prefs;
            p.add_ammo(self.weapon as usize, 25, &gp);
            p.add_weapon_upgrade(self.weapon as usize, 0x01);
        }
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
        super::decrease_health(self, level, i32::MAX, Some(other));
        level.play_sfx(&self.base, "Break", 1.0, 1.0);
    }
}

impl Default for PowerUpWeaponMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl SolidActor for PowerUpWeaponMonitor {
    fn solid(&mut self) -> &mut Solid {
        &mut self.solid
    }
}

impl Actor for PowerUpWeaponMonitor {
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

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.weapon = details.params[0];
        self.base.set(state::CAN_BE_FROZEN, true);
        self.solid.movable = true;
        if self.morph {
            let path = match self.weapon {
                0 => "Object/PowerUp/Swap2",
                1 => "Object/PowerUp/Swap3",
                2 => "Object/PowerUp/Bird",
                _ => "Object/PowerUp/Empty",
            };
            self.base.metadata = level.request_metadata(path);
            anim::set_animation(self, level, 0, false);
            // (the target characters' metadata is preloaded: nothing to draw)
            return true;
        }
        if self.shield {
            let path = match self.weapon {
                1 => "Object/PowerUp/ShieldFire",
                2 => "Object/PowerUp/ShieldWater",
                3 => "Object/PowerUp/ShieldLightning",
                4 => "Object/PowerUp/ShieldLaser",
                _ => "Object/PowerUp/Empty",
            };
            self.base.metadata = level.request_metadata(path);
            anim::set_animation(self, level, 0, false);
            return true;
        }
        let path = match self.weapon {
            0 => "Object/PowerUp/Blaster",
            1 => "Object/PowerUp/Bouncer",
            2 => "Object/PowerUp/Freezer",
            3 => "Object/PowerUp/Seeker",
            4 => "Object/PowerUp/RF",
            5 => "Object/PowerUp/Toaster",
            7 => "Object/PowerUp/Pepper",
            8 => "Object/PowerUp/Electro",
            _ => "Object/PowerUp/Empty",
        };
        self.base.metadata = level.request_metadata(path);
        if self.weapon == 0 {
            // the blaster shows the first player's face (a local session)
            let first = level.players.first().copied();
            let ty = first.and_then(|id| level.player_type_of(id));
            let ty = match ty {
                Some(t @ (1..=3)) => t,
                Some(_) => 1,
                None if first.is_some() => unimplemented!("a power-up activating while the first player is out of its slot"),
                None => 1,
            };
            anim::set_animation(self, level, ty as i32, false);
        } else {
            anim::set_animation(self, level, 0, false);
        }
        true
    }

    fn on_update_hitbox(&mut self) {
        let a = &mut self.base;
        if let Some(bb) = a.metadata.as_ref().map(|m| m.bounding_box) {
            a.update_hitbox(bb.0, bb.1);
        }
        // "Mainly to fix the power up in `tube1.j2l`"
        a.aabb_inner.l += 2.0;
        a.aabb_inner.r -= 2.0;
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.carry = Some(solid_on_update(self, level, time_mult));
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if self.base.health == 0 {
            return super::base_on_handle_collision(self, other, level);
        }
        if let Some(strength) = other.shot_strength() {
            match other.shot_owner() {
                Some(owner) if strength > 0 => {
                    let mut p = level.take_actor(owner).expect("a shot's owner is out of its slot");
                    self.destroy_and_apply_to_player(level, p.as_mut());
                    level.put_actor(owner, p);
                    super::decrease_health(other, level, i32::MAX, None);
                }
                _ if other.as_any().is::<super::weapons::FreezerShot>() => {
                    self.base.frozen_time_left = 10.0 * 60.0;
                    super::decrease_health(other, level, i32::MAX, None);
                }
                _ => {}
            }
            return true;
        }
        if other.is_tnt() {
            if let Some(owner) = other.shot_owner() {
                let mut p = level.take_actor(owner).expect("the TNT's owner is out of its slot");
                self.destroy_and_apply_to_player(level, p.as_mut());
                level.put_actor(owner, p);
            }
            return true;
        }
        if breaks_solid_objects(other) {
            self.destroy_and_apply_to_player(level, other);
            return true;
        }
        super::base_on_handle_collision(self, other, level)
    }
}

/// `Solid::TriggerCrate`: breaking it sets, clears or toggles a trigger
pub struct TriggerCrate {
    pub base: ActorBase,
    pub solid: Solid,
    trigger_id: u8,
    /// `TriggerCrateState`: Some(on) or None for toggle
    new_state: Option<bool>,
    carry: Option<CarryUpdate>,
}

impl TriggerCrate {
    pub fn new() -> Self {
        let mut base = ActorBase::default();
        init_solid(&mut base);
        TriggerCrate { base, solid: Solid::default(), trigger_id: 0, new_state: None, carry: None }
    }
}

impl Default for TriggerCrate {
    fn default() -> Self {
        Self::new()
    }
}

impl SolidActor for TriggerCrate {
    fn solid(&mut self) -> &mut Solid {
        &mut self.solid
    }
}

impl Actor for TriggerCrate {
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

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        let p = &details.params;
        self.trigger_id = p[0];
        self.new_state = if p[2] != 0 { None } else { Some(p[1] != 0) };
        self.solid.movable = true;
        self.base.metadata = level.request_metadata("Object/TriggerCrate");
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.carry = Some(solid_on_update(self, level, time_mult));
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if self.base.health == 0 {
            return super::base_on_handle_collision(self, other, level);
        }
        if let Some(strength) = other.shot_strength() {
            // Reforged: RF, seeker, pepper and electro shots break it, the others ricochet
            if level.is_reforged && breaks_barrel(other) {
                super::decrease_health(self, level, strength, Some(other));
                super::decrease_health(other, level, i32::MAX, None);
            } else {
                super::weapons::trigger_ricochet(other, level, Some(self.base.id));
            }
            return true;
        } else if other.is_tnt() {
            super::decrease_health(self, level, i32::MAX, Some(other));
            return true;
        } else if breaks_solid_objects(other) {
            super::decrease_health(self, level, i32::MAX, Some(other));
            return true;
        }
        super::base_on_handle_collision(self, other, level)
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        let id = self.trigger_id;
        let on = match self.new_state {
            None => level.tile_map.trigger_state & (1u32 << id) == 0,
            Some(on) => on,
        };
        level.tile_map.set_trigger(id, on);
        level.play_sfx(&self.base, "Break", 1.0, 1.0);
        level.tile_map.create_particle_debris_on_perish(&self.base, crate::debris::ParticleEffect::Standard, (0.0, 0.0));
        let p = self.base.pos;
        super::explosion::Explosion::create(level, (p.x as i32, p.y as i32, 0), super::explosion::ExplosionType::SmokeBrown, 1.0);
        super::base_on_perish(&mut self.base, level)
    }
}

/// `Solid::PushableBox`: a rock or a crate the players push; it crushes enemies it falls on (Reforged)
pub struct PushableBox {
    pub base: ActorBase,
    pub solid: Solid,
    carry: Option<CarryUpdate>,
}

impl PushableBox {
    pub fn new() -> Self {
        let mut base = ActorBase::default();
        init_solid(&mut base);
        PushableBox { base, solid: Solid::default(), carry: None }
    }
}

impl Default for PushableBox {
    fn default() -> Self {
        Self::new()
    }
}

impl SolidActor for PushableBox {
    fn solid(&mut self) -> &mut Solid {
        &mut self.solid
    }
}

impl Actor for PushableBox {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn is_pushable_box(&self) -> bool {
        true
    }
    fn ice_shrapnel_scale(&self) -> f32 {
        1.4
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
        self.base.set(state::CAN_BE_FROZEN, true);
        self.solid.movable = true;
        self.base.metadata = level.request_metadata(if details.params[0] == 1 { "Object/PushBoxCrate" } else { "Object/PushBoxRock" });
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.carry = Some(solid_on_update(self, level, time_mult));
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if other.shot_strength().is_some() {
            use super::weapons::{BlasterShot, ElectroShot, FreezerShot, PepperShot, RfShot, SeekerShot, ShieldShot, ToasterShot, SHIELD_WATER};
            let a = other.as_any();
            // the water shield's shot is a blaster shot; the fire and lightning ones are `WeaponType::Unknown`
            let ends = a.is::<BlasterShot>()
                || a.is::<RfShot>()
                || a.is::<SeekerShot>()
                || a.is::<PepperShot>()
                || a.downcast_ref::<ShieldShot>().is_some_and(|s| s.kind == SHIELD_WATER);
            if ends {
                super::decrease_health(other, level, i32::MAX, None);
            } else if a.is::<FreezerShot>() {
                self.base.frozen_time_left = 10.0 * 60.0;
                super::decrease_health(other, level, i32::MAX, None);
            } else if a.is::<ToasterShot>() {
                self.base.frozen_time_left = self.base.frozen_time_left.min(1.0);
                super::decrease_health(other, level, i32::MAX, None);
            } else if !a.is::<ElectroShot>() {
                super::weapons::trigger_ricochet(other, level, Some(self.base.id));
            }
            return true;
        }
        super::base_on_handle_collision(self, other, level)
    }
}
