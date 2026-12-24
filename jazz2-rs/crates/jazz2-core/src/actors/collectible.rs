//! `CollectibleBase` and the collectibles the JJ1 conversions use (Jazz2/Actors/Collectibles): food, ammo, gems,
//! carrots, fast fire, 1-ups, stopwatches, the invincibility carrot. One actor type with the kind as data;
//! each kind's `OnActivatedAsync()` / `OnCollect()` is a match arm.
//!
//! Headless, sounds draw no random numbers (`ResolveSound()` refuses) and the lights are drawing only, except
//! that seeding an illuminated collectible's swarm draws 80 numbers.

use super::explosion::{Explosion, ExplosionType};
use super::movement::{self, MoveType};
use super::player::{InvulnerableType, Player};
use super::{anim, base_on_update, decrease_health, state, ActivationDetails, Actor, ActorBase, DynActor, Vec2};
use crate::event_type::EventType;
use crate::level::Level;
use crate::tiles::TileCollisionParams;

/// `FrameTimer::FramesPerSecond`
const FPS: f32 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Food { drinkable: bool },
    Ammo { weapon: u8 },
    Gem { ty: u8, ignore_time: f32 },
    Carrot { max: bool },
    FastFire,
    OneUp,
    Stopwatch,
    CarrotInvincible,
    Coin { value: i32 },
    /// `GemRing`: its pieces are only made with a renderer, so headless it awards no gems
    GemRing { speed: f32, collected: bool, collected_phase: f32 },
    CarrotFly,
}

/// `FoodType` 1..=36: the metadata of each
const FOOD: [&str; 36] = [
    "Apple", "Banana", "Cherry", "Orange", "Pear", "Pretzel", "Strawberry", "Lemon", "Lime", "Thing", "WaterMelon", "Peach",
    "Grapes", "Lettuce", "Eggplant", "Cucumber", "Pepsi", "Coke", "Milk", "Pie", "Cake", "Donut", "Cupcake", "Chips", "Candy",
    "Chocolate", "IceCream", "Burger", "Pizza", "Fries", "ChickenLeg", "Sandwich", "Taco", "HotDog", "Ham", "Cheese",
];

/// `WeaponType` 1..=9 (the blaster has no ammo pickup)
const AMMO: [&str; 10] = ["", "Bouncer", "Freezer", "Seeker", "RF", "Toaster", "TNT", "Pepper", "Electro", "Thunderbolt"];

pub struct Collectible {
    pub base: ActorBase,
    pub kind: Kind,
    pub untouched: bool,
    pub score_value: i32,
    pub time_left: f32,
    pub phase: f32,
    pub starting_y: f32,
    /// `_illuminateLights`: intensity, distance, phase, speed of each (drawing only, but seeded from the generator)
    pub illuminate: Vec<[f32; 4]>,
    /// Extended: added by a script, which moves it once it is knocked loose
    pub script_moved: bool,
    /// Extended: the speed a shot of the engine's gave it while still (half the shot's, as 1.24), taken once
    pub knock: Vec2,
}

impl Collectible {
    pub fn new(kind: Kind) -> Self {
        Collectible { base: ActorBase::default(), kind, untouched: true, score_value: 0, time_left: 0.0, phase: 0.0, starting_y: 0.0, illuminate: Vec::new(), script_moved: false, knock: Vec2::default() }
    }

    /// Extended `MakeUntouched()`: stays where it is, as JJ2's pickups a script adds (jjAddObject) do; the script
    /// engine moves it once it is knocked loose
    pub fn make_untouched(&mut self) {
        self.untouched = true;
        self.script_moved = true;
        self.time_left = 0.0;
        self.starting_y = self.base.pos.y;
        self.base.speed = Vec2::default();
        self.base.set(state::APPLY_GRAVITATION, false);
    }

    /// Extended `LetScriptMove()`: knocked loose; from now on the script engine moves it (as JJ2 does a falling pickup)
    pub fn let_script_move(&mut self, level: &mut Level) {
        if self.untouched {
            let to = Vec2::new(self.base.pos.x, self.starting_y);
            movement::move_instantly(self, level, to, MoveType::AbsoluteForce, &mut TileCollisionParams::default());
        }
        self.untouched = false;
        self.base.speed = Vec2::default();
        self.base.external_force = Vec2::default();
        self.base.set(state::APPLY_GRAVITATION | state::COLLIDE_WITH_TILESET, false);
    }

    /// Extended `TakeKnock()`
    pub fn take_knock(&mut self) -> Vec2 {
        std::mem::replace(&mut self.knock, Vec2::default())
    }

    /// The kind an event spawns (`EventSpawner`'s table for these types)
    pub fn for_event(ty: EventType, params: &[u8; 16]) -> Option<Kind> {
        Some(match ty {
            EventType::FOOD => Kind::Food { drinkable: false },
            EventType::AMMO => Kind::Ammo { weapon: params[0] },
            EventType::GEM => Kind::Gem { ty: 0, ignore_time: 0.0 },
            EventType::CARROT => Kind::Carrot { max: false },
            EventType::FAST_FIRE => Kind::FastFire,
            EventType::ONE_UP => Kind::OneUp,
            EventType::STOPWATCH => Kind::Stopwatch,
            EventType::CARROT_INVINCIBLE => Kind::CarrotInvincible,
            EventType::COIN => Kind::Coin { value: 0 },
            EventType::GEM_RING => Kind::GemRing { speed: 0.0, collected: false, collected_phase: 0.0 },
            EventType::CARROT_FLY => Kind::CarrotFly,
            _ => return None,
        })
    }

    /// `SetFacingDirection(inverse)`
    fn set_facing_direction(&mut self, inverse: bool) {
        let p = self.base.pos;
        let left = ((((p.x + p.y) as i32) / 32) & 1 == 0) ^ inverse;
        self.base.set(state::IS_FACING_LEFT, left);
    }

    /// `CollectibleBase::OnCollect()`
    fn base_collect(&mut self, level: &mut Level, player: &mut Player) {
        player.add_score(self.score_value);
        let p = self.base.pos;
        Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32), ExplosionType::Generator, 1.0);
        decrease_health(self, level, i32::MAX, None);
    }

    /// The kinds' `OnCollect()`
    fn on_collect(&mut self, level: &mut Level, player: &mut Player) {
        match self.kind {
            Kind::Food { drinkable } => {
                player.consume_food(drinkable, level.can_activate_sugar_rush());
                self.base_collect(level, player);
            }
            Kind::Ammo { weapon } => {
                if player.add_ammo(weapon as usize, 3, &{ level.prefs }) {
                    self.base_collect(level, player);
                }
            }
            Kind::Gem { ty, ignore_time } => {
                if ignore_time > 0.0 {
                    return;
                }
                player.add_gems(level, ty as usize, 1);
                self.base_collect(level, player);
            }
            Kind::Carrot { max } => {
                if max {
                    // always collected when Reforged
                    if player.add_health(-1) || level.is_reforged {
                        player.grant_invulnerability(5.0 * FPS, InvulnerableType::Shielded);
                        self.base_collect(level, player);
                    }
                } else if player.add_health(1) {
                    player.grant_invulnerability(0.8 * FPS, InvulnerableType::Shielded);
                    self.base_collect(level, player);
                }
            }
            Kind::FastFire => {
                if player.add_fast_fire(1) {
                    self.base_collect(level, player);
                }
            }
            Kind::OneUp => {
                if player.add_lives(1) {
                    self.base_collect(level, player);
                }
            }
            Kind::Stopwatch => {
                // always collected when not Reforged
                if player.increase_shield_time(10.0 * FPS) || !level.is_reforged {
                    self.base_collect(level, player);
                }
            }
            Kind::CarrotInvincible => {
                player.grant_invulnerability(30.0 * FPS, InvulnerableType::Shielded);
                self.base_collect(level, player);
            }
            Kind::Coin { value } => {
                player.add_coins(value);
                self.base_collect(level, player);
            }
            Kind::GemRing { ref mut collected, .. } => {
                if !*collected {
                    *collected = true;
                    self.base.set(state::COLLIDE_WITH_OTHER_ACTORS, false);
                    // AddGems(0, pieces.size()): no pieces headless
                    player.add_gems(level, 0, 0);
                    player.add_score(800);
                }
            }
            Kind::CarrotFly => {
                if player.active_modifier == super::player::Modifier::Copter || player.set_modifier(level, super::player::Modifier::Copter) {
                    self.base_collect(level, player);
                }
            }
        }
    }
}

impl Actor for Collectible {
    /// every client makes the swarm from the remoted `Illuminated` instead
    fn emit_remoted_lights(&self, _lights: &mut Vec<super::LightEmitter>) {}
    fn illuminated_state_remoted(&self) -> bool {
        true
    }
    /// `OnEmitLights()`: `IlluminateLights::OnEmitLights()`
    fn emit_lights(&self, lights: &mut Vec<super::LightEmitter>) {
        let pos = self.base.pos;
        for &[intensity, distance, phase, _] in &self.illuminate {
            let p = super::Vec2::new(
                pos.x + (phase + (phase * 0.33).cos() * 0.33).cos() * distance,
                pos.y + (phase + phase.sin() * 0.33).sin() * distance,
            );
            lights.push(super::LightEmitter::new(p, intensity * 0.7, intensity, 0.0, intensity * 86.0));
        }
    }
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        // CollectibleBase::OnActivatedAsync()
        self.base.elasticity = 0.6;
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        let pos = self.base.pos;
        self.phase = ((pos.x / 32.0) + (pos.y / 32.0)) * 2.0;
        if self.base.state & (state::IS_CREATED_FROM_EVENT_MAP | state::IS_FROM_GENERATOR) != 0 {
            self.untouched = true;
            self.base.set(state::APPLY_GRAVITATION, false);
            self.starting_y = pos.y;
        } else {
            self.untouched = false;
            self.base.set(state::APPLY_GRAVITATION, true);
            if level.can_event_disappear(details.ty) {
                self.time_left = 90.0 * FPS;
            }
        }
        if details.state & state::ILLUMINATED != 0 {
            // IlluminateLights::Create(): 20 lights, 4 draws each
            for _ in 0..20 {
                let intensity = level.rng.next_float_range(0.22, 0.42);
                let distance = level.rng.next_float_range(4.0, 36.0);
                let phase = level.rng.next_float_range(0.0, 2.0 * std::f32::consts::PI);
                let speed = level.rng.next_float_range(-0.12, -0.04);
                self.illuminate.push([intensity, distance, phase, speed]);
            }
        }

        // the kind's own
        let p = &details.params;
        let mut flipped = false;
        let mut face = true;
        let (path, anim_state): (String, i32) = match &mut self.kind {
            Kind::Food { drinkable } => {
                self.score_value = 50;
                let f = p[0] as usize;
                *drinkable = matches!(f, 17..=19);
                (FOOD.get(f.wrapping_sub(1)).map_or(String::new(), |n| format!("Collectible/Food{n}")), 0)
            }
            Kind::Ammo { weapon } => {
                self.score_value = 100;
                *weapon = p[0];
                let path = AMMO.get(p[0] as usize).filter(|n| !n.is_empty()).map_or(String::new(), |n| format!("Collectible/Ammo{n}"));
                // the first player's upgrade of that weapon
                let w = p[0] as usize;
                let upgraded = level
                    .players
                    .first()
                    .copied()
                    .and_then(|id| level.actor(id))
                    .and_then(|a| a.as_any().downcast_mut::<Player>().map(|pl| w < 10 && pl.weapon_upgrades[w] & 1 != 0))
                    .unwrap_or(false);
                (path, upgraded as i32)
            }
            Kind::Gem { ty, ignore_time } => {
                *ty = p[0] & 0x03;
                let limited = p[1] & 0x01 != 0;
                flipped = p[1] & 0x02 != 0;
                if limited {
                    self.time_left = 8.0 * FPS;
                }
                if p[1] & 0x04 != 0 {
                    *ignore_time = 40.0;
                }
                self.score_value = match *ty {
                    1 => 5,
                    2 => 10,
                    _ => 1,
                } * 100;
                ("Collectible/Gems".into(), *ty as i32)
            }
            Kind::Carrot { max } => {
                *max = p[0] != 0;
                self.score_value = if *max { 500 } else { 200 };
                ((if *max { "Collectible/CarrotFull" } else { "Collectible/Carrot" }).into(), 0)
            }
            Kind::FastFire => {
                self.score_value = 200;
                // the first player's character (the fur colour is 0 by default: no recolouring)
                let ty = level.players.first().copied().and_then(|id| level.actor(id)).and_then(|a| a.as_any().downcast_mut::<Player>().map(|pl| pl.player_type));
                let name = match ty {
                    Some(super::player::player_type::SPAZ) => "Spaz",
                    Some(super::player::player_type::LORI) => "Lori",
                    _ => "Jazz",
                };
                (format!("Collectible/FastFire{name}"), 0)
            }
            Kind::OneUp => {
                self.score_value = 2000;
                face = false;
                ("Collectible/OneUp".into(), 0)
            }
            Kind::Stopwatch => ("Collectible/Stopwatch".into(), 0),
            Kind::CarrotInvincible => {
                self.score_value = 500;
                ("Collectible/CarrotInvincible".into(), 0)
            }
            Kind::Coin { value } => {
                // silver (0, and any other) or gold (1)
                let gold = p[0] == 1;
                *value = if gold { 5 } else { 1 };
                self.score_value = if gold { 1000 } else { 500 };
                ("Collectible/Coins".into(), p[0] as i32)
            }
            Kind::GemRing { speed, .. } => {
                // the length (params[0]) only sizes the pieces
                *speed = (if p[1] > 0 { p[1] } else { 8 }) as f32 * 0.00625;
                self.untouched = false;
                self.base.metadata = level.request_metadata("Collectible/Gems");
                return true;
            }
            Kind::CarrotFly => {
                self.score_value = 500;
                ("Collectible/CarrotFly".into(), 0)
            }
        };
        if !path.is_empty() {
            self.base.metadata = level.request_metadata(&path);
        }
        anim::set_animation(self, level, anim_state, false);
        if face {
            self.set_facing_direction(flipped);
        }
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        // IlluminateLights::OnUpdate() (not the gem ring's, which replaces the whole update)
        if !matches!(self.kind, Kind::GemRing { .. }) {
            for l in &mut self.illuminate {
                l[2] += l[3] * time_mult;
            }
        }
        if let Kind::GemRing { speed, collected, collected_phase } = &mut self.kind {
            // GemRing::OnUpdate() replaces the whole update
            if *collected {
                if *collected_phase > 100.0 {
                    decrease_health(self, level, i32::MAX, None);
                    return;
                }
                self.phase += time_mult * *speed * 3.0;
                *collected_phase += time_mult;
            } else {
                self.phase += time_mult * *speed;
            }
            return;
        }
        base_on_update(self, level, time_mult);
        if self.untouched {
            self.phase += time_mult * 0.15;
            let wave = 3.2 * ((self.phase * 0.25) * std::f32::consts::PI).cos() + 0.6;
            let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
            let to = Vec2::new(self.base.pos.x, self.starting_y + wave);
            movement::move_instantly(self, level, to, MoveType::Absolute, &mut params);
        } else if self.time_left > 0.0 {
            self.time_left -= time_mult;
            if self.time_left <= 0.0 {
                let p = self.base.pos;
                Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32), ExplosionType::Generator, 1.0);
                decrease_health(self, level, i32::MAX, None);
            }
        }
        if let Kind::Gem { ignore_time, .. } = &mut self.kind {
            if *ignore_time > 0.0 {
                *ignore_time -= time_mult;
            }
        }
    }

    fn on_update_hitbox(&mut self) {
        if matches!(self.kind, Kind::GemRing { .. }) {
            let p = self.base.pos;
            self.base.aabb_inner = super::Aabb { l: p.x - 20.0, t: p.y - 20.0, r: p.x + 20.0, b: p.y + 20.0 };
        } else if matches!(self.kind, Kind::Gem { .. }) {
            self.base.update_hitbox(20, 20);
        } else if let Some(bb) = self.base.metadata.as_ref().map(|m| m.bounding_box) {
            self.base.update_hitbox(bb.0, bb.1);
        }
    }

    /// `CollectibleBase::OnHandleCollision()`
    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if let Some(player) = other.as_any().downcast_mut::<Player>() {
            self.on_collect(level, player);
            return true;
        }
        // an untouched collectible hit by a shot, TNT or a turtle shell drops
        let drop = self.untouched && (other.shot_strength().is_some() || other.is_tnt() || other.as_any().downcast_mut::<super::enemies::TurtleShell>().is_some());
        if drop && self.script_moved {
            // Extended: one a script added is knocked as 1.24 does (half the shot's speed), by the script engine
            if self.knock == Vec2::default() {
                let s = other.base().speed;
                self.knock = Vec2::new(s.x / 2.0, s.y / 2.0);
            }
        } else if drop {
            let speed = other.base().speed;
            let fx = 0.9 + level.rng.next_float_range(0.0, 0.2);
            self.base.external_force.x += speed.x / 2.0 * fx;
            let fy = 0.9 + level.rng.next_float_range(0.0, 0.2);
            self.base.external_force.y += speed.y / 4.0 * fy;
            self.untouched = false;
            self.base.set(state::APPLY_GRAVITATION, true);
        }
        false
    }
}
