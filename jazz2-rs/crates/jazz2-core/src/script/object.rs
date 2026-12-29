//! Script objects: the JJ2+ `jjOBJ` and the native actor that hosts one (`Legacy::ScriptLegacyObject`,
//! JJ2PlusDefinitions.cpp), the object numbers (`LevelScriptLoader::RegisterScriptObject()`) and the event
//! types a script's object presets take over (`SpawnPresetOverride()`).
//!
//! The host is a boss (`BossBase`, so an `EnemyBase`): players' special moves take its energy, touching it
//! hurts, and its hitbox is the frame in `curFrame`. Each frame it runs the object's behavior, then follows
//! the object's position.

use super::j2a;
use crate::actors::{state, ActivationDetails, Actor, ActorBase, DynActor, Vec2};
use crate::level::{ActorId, Level};
use crate::tiles::{Aabb, TileCollisionParams};
use std::rc::Rc;

/// `STATE::State`
pub mod st {
    pub const START: i8 = 0;
    pub const KILL: i8 = 3;
    pub const DEACTIVATE: i8 = 4;
    pub const WALK: i8 = 5;
    pub const FLY: i8 = 8;
    pub const BOUNCE: i8 = 9;
    pub const ACTION: i8 = 16;
    pub const EXPLODE: i8 = 10;
    pub const FREEZE: i8 = 23;
}

/// `HANDLING::Player` / `HANDLING::Bullet`
pub mod handling {
    pub const ENEMY: u32 = 0;
    pub const PARTICLE: u32 = 3;
    pub const HURT_BY_BULLET: u32 = 0;
    pub const IGNORE_BULLET: u32 = 1;
    pub const DESTROY_BULLET: u32 = 2;
    pub const PICKUP: u32 = 5;
    pub const SPECIAL: u32 = 8;
}

/// `jjOBJ::behavior`: none (`BEHAVIOR::DEFAULT`, never run for a script object) or a script function
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Behavior {
    #[default]
    None,
    /// A `BEHAVIOR::Behavior`: kept for the script to read, never run
    Native(u32),
    /// `jj1Behavior` of `jj1engine.asc`
    Jj1,
    /// A script function of the AngelScript engine (its index in the script's behavior table)
    Script(u32),
}

/// `AnimFrameIndexBits`, `AnimAnimIndexBits`: `curFrame` packs set, animation and frame
pub const FRAME_BITS: u32 = 10;
pub const ANIM_BITS: u32 = 10;
/// `ANIM::CUSTOM[0]`; the native sets have no frame metrics
pub const CUSTOM_SET: u32 = 142;

/// `jjAnimations[jjAnimSets[ANIM::CUSTOM[0]].firstAnim + n].firstFrame + f`
pub fn custom_frame(n: i32, f: i32) -> u32 {
    ((((CUSTOM_SET << ANIM_BITS) as i32 + n) as u32) << FRAME_BITS).wrapping_add(f as u32)
}

/// `LevelScriptLoader::GetCurFrameMetrics(sprite)`
pub fn frame_metrics(anims: Option<&Rc<Vec<j2a::Anim>>>, sprite: u32) -> Option<j2a::Frame> {
    let global = sprite >> FRAME_BITS;
    let frame = (sprite & ((1 << FRAME_BITS) - 1)) as usize;
    if global >> ANIM_BITS != CUSTOM_SET {
        return None;
    }
    let anim = anims?.get((global & ((1 << ANIM_BITS) - 1)) as usize)?;
    anim.frames.get(frame).copied()
}

/// `jjOBJ`: what scripts read and write
#[derive(Clone, Debug)]
pub struct JjObj {
    pub x_org: f32,
    pub y_org: f32,
    pub x_pos: f32,
    pub y_pos: f32,
    pub x_speed: f32,
    pub y_speed: f32,
    pub x_acc: f32,
    pub y_acc: f32,
    pub cur_frame: u32,
    pub cur_anim: i32,
    pub age: i32,
    pub energy: i8,
    pub state: i8,
    pub points: u16,
    pub event_id: u8,
    pub direction: i8,
    pub object_id: i16,
    pub behavior: Behavior,
    pub bullet_handling: u32,
    pub player_handling: u32,
    pub is_target: bool,
    pub deactivates: bool,
    pub scripted_collisions: bool,
    pub counter: i32,
    pub creator: i32,
    pub kill_anim: i16,
    pub freeze: u8,
    pub light_type: u8,
    pub frame_id: i8,
    pub no_hit: i8,
    pub light: i8,
    pub obj_type: u8,
    pub just_hit: u8,
    pub old_state: i8,
    pub anim_speed: i32,
    pub special: i32,
    pub does_hurt: u8,
    pub counter_end: u8,
    pub creator_id: u16,
    pub creator_type: u32,
    pub causes_ricochet: bool,
    pub freezable: bool,
    pub blastable: bool,
    pub triggers_tnt: bool,
    /// `var[]`
    pub vars: [i32; 16],
    /// `beSolid()` asked for the host to be solid
    pub solid: bool,
    /// `deleteObject()` / `deactivate()` asked for the host's removal (`Remove()`)
    pub remove: bool,
    /// `bePlatform()` this tick: where it was before it moved, and a size of its own (0: its frame's)
    pub platform_request: Option<(f32, f32, i32, i32)>,
    /// `clearPlatform()` asked for while it was behaving
    pub clear_platform: bool,
    /// `_platform`: a platform (`bePlatform()`) until `clearPlatform()`
    pub is_platform: bool,
    /// `_lastRicochetTick`: `jjGameTicks` of the last `ricochet()` (it works once every 8 ticks)
    pub last_ricochet: i32,
}

impl Default for JjObj {
    fn default() -> Self {
        JjObj {
            x_org: 0.0,
            y_org: 0.0,
            x_pos: 0.0,
            y_pos: 0.0,
            x_speed: 0.0,
            y_speed: 0.0,
            x_acc: 0.0,
            y_acc: 0.0,
            cur_frame: 0,
            cur_anim: 0,
            age: 0,
            energy: 0,
            state: 0,
            points: 0,
            event_id: 0,
            direction: 0,
            object_id: 0,
            behavior: Behavior::None,
            bullet_handling: 0,
            player_handling: 0,
            is_target: false,
            deactivates: true,
            scripted_collisions: false,
            counter: 0,
            creator: 0,
            kill_anim: 0,
            freeze: 0,
            light_type: 0,
            frame_id: 0,
            no_hit: 0,
            light: 0,
            obj_type: 0,
            just_hit: 0,
            old_state: 0,
            anim_speed: 0,
            special: 0,
            does_hurt: 0,
            counter_end: 0,
            creator_id: 0,
            creator_type: 0,
            causes_ricochet: false,
            freezable: true,
            blastable: true,
            triggers_tnt: false,
            vars: [0; 16],
            solid: false,
            platform_request: None,
            clear_platform: false,
            is_platform: false,
            last_ricochet: i32::MIN / 2,
            remove: false,
        }
    }
}

impl JjObj {
    /// `ApplyPreset(obj, eventId)`: what JJ2 has for an event (no animations without a table of them)
    pub fn from_preset(event_id: u8, mut anims: Option<(&mut super::anims::AnimTable, super::anims::Reader)>) -> JjObj {
        use super::presets as pr;
        let p = &pr::PRESETS[event_id as usize];
        let mut anim = |set: u8, n: i32| match &mut anims {
            Some((t, read)) if set != 255 => t.first_anim(set as u32, *read) as i32 + n,
            _ if set != 255 => 0,
            _ => n,
        };
        let cur_anim = anim(p.anim_set, p.anim as i32) as i16 as i32;
        let kill_anim = anim(p.kill_set, p.kill_anim as i32) as i16;
        let special = anim(p.special_set, p.special as i32);
        JjObj {
            event_id,
            energy: p.energy,
            points: p.points,
            cur_anim,
            cur_frame: anims.map_or(0, |(t, _)| if p.anim_set != 255 { t.cur_frame(cur_anim as u32, p.frame as u32) } else { 0 }),
            frame_id: p.frame_id,
            direction: p.direction,
            light_type: p.light_type,
            light: p.light,
            bullet_handling: p.bullet_handling as u32,
            player_handling: p.player_handling as u32,
            is_target: p.flags & pr::TARGET != 0,
            freezable: p.flags & pr::FREEZABLE != 0,
            blastable: p.flags & pr::BLASTABLE != 0,
            triggers_tnt: p.flags & pr::TRIGGERS_TNT != 0,
            deactivates: p.flags & pr::DEACTIVATES != 0,
            scripted_collisions: p.flags & pr::SCRIPTED_COLLISIONS != 0,
            kill_anim,
            special,
            anim_speed: p.anim_speed as i32,
            counter: p.counter as i32,
            counter_end: p.counter_end,
            x_speed: p.x_speed,
            y_speed: p.y_speed,
            x_acc: p.x_acc,
            y_acc: p.y_acc,
            obj_type: p.obj_type,
            no_hit: p.no_hit as i8,
            // the presets with a freeze in JJ2+ 6.6d (st138): ICEBULLET, ICEBULLETPU, the frozen spring
            freeze: match event_id {
                3 => 200,
                11 => 254,
                60 => 255,
                _ => 0,
            },
            behavior: if p.behavior != 0 { Behavior::Native(p.behavior) } else { Behavior::None },
            vars: preset_vars(event_id),
            // (measured in JJ2+ 6.6d: of the presets only the horizontal springs throw bullets back)
            causes_ricochet: (91..=93).contains(&event_id),
            ..JjObj::default()
        }
    }

    /// `CopyPresetFrom(preset)`: all but the numbers and places
    pub fn copy_preset_from(&mut self, p: &JjObj) {
        *self = JjObj {
            event_id: self.event_id,
            object_id: self.object_id,
            x_org: self.x_org,
            y_org: self.y_org,
            x_pos: self.x_pos,
            y_pos: self.y_pos,
            creator_id: self.creator_id,
            creator_type: self.creator_type,
            last_ricochet: self.last_ricochet,
            ..p.clone()
        };
    }
}

/// `Legacy::ScriptLegacyObject`
pub struct ScriptObject {
    pub base: ActorBase,
    pub obj: JjObj,
    synced_health: i32,
    is_active_boss: bool,
    /// `EnemyBase::_scoreValue`, `_canHurtPlayer`, `CanCollideWithShots`
    pub score_value: i32,
    pub can_hurt_player: bool,
    pub can_collide_with_shots: bool,
    /// The script's custom animation set (the frames' sizes for the hitbox)
    anims: Option<super::anims::Source>,
    /// `_platformSize`
    platform_size: (i32, i32),
    /// how far the platform moved in this tick, for `CarryPlayers()` once it is back in its slot
    pub(crate) carry: Option<Vec2>,
}

impl ScriptObject {
    pub fn new(obj: JjObj, anims: Option<super::anims::Source>) -> Self {
        ScriptObject {
            base: ActorBase::default(),
            obj,
            synced_health: 1,
            is_active_boss: false,
            score_value: 0,
            can_hurt_player: true,
            can_collide_with_shots: true,
            anims,
            platform_size: (0, 0),
            carry: None,
        }
    }

    /// `SyncFromObject()`
    fn sync_from_object(&mut self, level: &mut Level) {
        let energy = self.obj.energy as i32;
        let b = &mut self.base;
        b.health = energy.max(0);
        if b.health > b.max_health {
            b.max_health = b.health;
        }
        self.synced_health = b.health;
        self.score_value = self.obj.points as i32;
        let alive = energy > 0 && self.obj.state != st::KILL;
        self.can_hurt_player = alive && self.obj.player_handling == handling::ENEMY;
        // Shots hit ENEMY and SPECIAL objects that don't ignore them (isTarget is only for seekers, as in JJ2+).
        // A SPECIAL object of scripted collisions is left out: the shot flies on through it, see on_handle_collision()
        let h = self.obj.player_handling;
        let bh = self.obj.bullet_handling;
        let scripted_special = h == handling::SPECIAL && self.obj.scripted_collisions && bh == handling::HURT_BY_BULLET;
        self.can_collide_with_shots = alive && (h == handling::ENEMY || h == handling::SPECIAL) && bh != handling::IGNORE_BULLET && !scripted_special;
        self.base.set(state::IS_INVULNERABLE, !self.can_collide_with_shots);
        if !alive {
            self.release_boss(level);
        }
    }

    /// `LevelScriptLoader::ShotHitsObject()`: a player's shot reaching the object, as JJ2+ 6.6d handles it (measured;
    /// isTarget plays no part): IGNOREBULLET lets it pass, and so do PICKUP and other objects; DESTROYBULLET ends it
    /// without harm; a SPECIAL object of scripted collisions takes it as `jjOBJ::objectHit()` does (the damage, then
    /// onObjectHit with the shot, which flies on); ENEMY and other SPECIAL objects are the engine's (the damage, and
    /// the shot ends). False leaves it to the engine.
    fn shot_hits(&mut self, shot: &mut DynActor, level: &mut Level) -> bool {
        let o = &self.obj;
        let h = o.player_handling;
        let alive = o.energy > 0 && o.state != st::KILL;
        if !alive || (h != handling::ENEMY && h != handling::SPECIAL) || o.bullet_handling == handling::IGNORE_BULLET {
            return true;
        }
        if o.bullet_handling == handling::DESTROY_BULLET {
            if shot.health() > 0 {
                crate::actors::decrease_health(shot, level, i32::MAX, None);
            }
            return true;
        }
        if h != handling::SPECIAL || !o.scripted_collisions {
            // Extended: ice freezes a freezable object for 200 ticks (powered up 254) as jjOBJ::objectHit() does,
            // the engine's own path left it out; the shot ends as on any enemy
            if shot.shot_weapon() == Some(2) && o.freezable && o.bullet_handling == handling::HURT_BY_BULLET {
                let up = shot.shot_data().is_some_and(|s| s.upgrades & 1 != 0);
                let o = &mut self.obj;
                if o.state != st::FREEZE {
                    o.old_state = o.state;
                }
                o.state = st::FREEZE;
                o.freeze = if up { 254 } else { 200 };
            }
            return false;
        }
        if shot.health() <= 0 {
            return true;
        }
        level.script_shot_hit(&mut self.obj, shot)
    }

    /// `ReleaseBoss()`
    fn release_boss(&mut self, level: &mut Level) {
        if self.is_active_boss {
            self.is_active_boss = false;
            level.set_active_boss(None);
        }
    }

    /// `ActivateAsBoss()` (`jjP.activateBoss()` naming this object)
    pub fn activate_as_boss(&mut self, level: &mut Level) -> bool {
        self.sync_from_object(level);
        if self.base.health > 0 {
            level.set_active_boss(Some(self.base.id));
            self.is_active_boss = true;
        }
        self.is_active_boss
    }

    /// `Tick()`: JJ2 runs every object once a game tick (70 a second), in the order of their numbers, at the
    /// start of the tick (`Level::tick_script_objects()`)
    pub fn tick(&mut self, level: &mut Level) {
        // (JJ2 counts a hit down as it processes the object, before the shots of the tick hit it again)
        if self.obj.just_hit > 0 {
            self.obj.just_hit -= 1;
        }
        if self.base.health != self.synced_health && self.obj.state != st::KILL {
            if self.base.health < self.synced_health {
                self.obj.just_hit = 5; // JJ2 shows the hit for 5 ticks
            }
            self.obj.energy = self.base.health.clamp(0, 127) as i8;
        }
        // (a bullet tests what it touches before it moves; it may be gone then)
        if !self.bullet_hits(level) {
            return;
        }
        self.run_behavior(level);
        // `BePlatform()` / `ClearPlatform()` the behavior asked for
        if std::mem::take(&mut self.obj.clear_platform) {
            self.clear_platform();
        }
        if let Some((x_old, y_old, w, h)) = self.obj.platform_request.take() {
            self.obj.is_platform = true;
            self.platform_size = (w, h);
            self.base.set(state::IS_SOLID_OBJECT, true);
            self.carry = Some(Vec2::new(self.obj.x_pos - x_old, self.obj.y_pos - y_old));
        }
        let pos = Vec2::new(self.obj.x_pos, self.obj.y_pos);
        let mut params = TileCollisionParams { downwards: self.base.speed.y >= 0.0, ..Default::default() };
        crate::actors::movement::move_instantly(self, level, pos, crate::actors::movement::MoveType::AbsoluteForce, &mut params);
        let left = self.obj.direction < 0;
        self.base.set(state::IS_FACING_LEFT, left);
        // (no native animation: curFrame is the behavior's own)
        self.sync_from_object(level);
        // Extended: a platform's own size (bePlatform()) holds from this tick on, also when it did not move
        if self.obj.is_platform {
            self.on_update_hitbox();
        }
    }

    /// `ClearPlatform()`'s own half (the players let go in [`Level::release_script_platform()`])
    pub fn clear_platform(&mut self) {
        if self.obj.is_platform {
            self.obj.is_platform = false;
            self.carry = None;
            self.base.set(state::IS_SOLID_OBJECT, false);
        }
    }

    /// `LevelScriptLoader::BulletHitsObjects()`: the script objects through the script, then the engine's own enemies,
    /// which have no jjOBJ: one the bullet's box touches, if no object was hit, takes the bullet's animSpeed as damage and
    /// the bullet explodes unless it pierces (var[6] & 16); they don't throw bullets back. False if the bullet is gone
    fn bullet_hits(&mut self, level: &mut Level) -> bool {
        const PLAYER_BULLET: u32 = 1;
        const CREATOR_PLAYER: u32 = 32768;
        if self.obj.player_handling != PLAYER_BULLET || self.obj.state == st::START || self.obj.state == st::EXPLODE {
            return true;
        }
        let Some(mut host) = level.script.take() else { return true };
        let ticks = host.game_ticks;
        let r = host.script.bullet_hits(level, &mut self.obj, ticks);
        level.script = Some(host);
        if r == 2 || self.obj.remove {
            self.base.state |= state::IS_DESTROYED;
            return false;
        }
        if r != 0 || self.obj.state == st::EXPLODE {
            return true;
        }
        crate::actors::anim::update_aabb(self);
        let aabb = self.base.aabb_inner;
        let mut found = None;
        {
            let me: &mut DynActor = self;
            level.find_collision_actors_by_aabb(Some(me), &aabb, |level, _, other| {
                if other.is_script_object() || other.base().has(state::IS_DESTROYED) {
                    return true;
                }
                if !other.is_enemy() || !other.can_collide_with_shots() || other.base().has(state::IS_INVULNERABLE) || other.health() <= 0 {
                    return true;
                }
                // (one a script holds a jjOBJ of was tested above)
                if level.script.as_ref().is_some_and(|h| h.script.holds_native(other.base().id)) {
                    return true;
                }
                found = Some(other.base().id);
                false
            });
        }
        if let Some(target) = found {
            let owner = if self.obj.creator_type == CREATOR_PLAYER { level.players.get(self.obj.creator_id as usize).copied() } else { None };
            let damage = self.obj.anim_speed as i32;
            if let Some(mut t) = level.take_actor(target) {
                match owner.and_then(|p| level.take_actor(p).map(|a| (p, a))) {
                    Some((pid, mut p)) => {
                        crate::actors::decrease_health(&mut *t, level, damage, Some(&mut *p));
                        level.put_actor(pid, p);
                    }
                    None => crate::actors::decrease_health(&mut *t, level, damage, None),
                }
                level.put_actor(target, t);
            }
            if self.obj.vars[6] & 16 == 0 {
                self.obj.state = st::EXPLODE;
            }
        }
        true
    }

    /// `RunBehavior()`
    fn run_behavior(&mut self, level: &mut Level) {
        if let Behavior::Native(b) = self.obj.behavior {
            // (of the built-in behaviors only the bullets and TNT are emulated)
            if b == TNT_BEHAVIOR {
                let anims = self.anims.clone();
                let step = tnt_behavior(&mut self.obj, &|i| source_anim(anims.as_ref(), i));
                if step != TntStep::Nothing {
                    if let Some(mut host) = level.script.take() {
                        let ticks = host.game_ticks;
                        host.script.tnt(level, &mut self.obj, ticks, step == TntStep::Blast);
                        level.script = Some(host);
                    }
                }
                if self.obj.remove {
                    self.base.state |= state::IS_DESTROYED;
                }
                return;
            }
            if b == EXPLOSION_BEHAVIOR || b == EXPLOSION2_BEHAVIOR {
                let ticks = level.script.as_ref().map_or(0, |h| h.game_ticks);
                let anims = self.anims.clone();
                explosion_behavior(&mut self.obj, b == EXPLOSION2_BEHAVIOR, ticks, &|i| source_anim(anims.as_ref(), i));
                if self.obj.remove {
                    self.base.state |= state::IS_DESTROYED;
                }
                return;
            }
            if is_bullet_behavior(b) {
                let creator = creator_direction(level, &self.obj);
                let ticks = level.script.as_ref().map_or(0, |h| h.game_ticks);
                let anims = self.anims.clone();
                bullet_behavior(&mut self.obj, b, level, &|i| source_anim(anims.as_ref(), i), ticks, creator);
                if self.obj.remove {
                    self.base.state |= state::IS_DESTROYED;
                }
            }
            return;
        }
        if matches!(self.obj.behavior, Behavior::None) {
            return;
        }
        let Some(mut host) = level.script.take() else { return };
        let mut boss = false;
        let ticks = host.game_ticks;
        host.script.behave(level, &mut self.obj, ticks, &mut boss);
        level.script = Some(host);
        if boss {
            self.activate_as_boss(level);
        }
        if self.obj.remove {
            self.base.state |= state::IS_DESTROYED;
        }
    }

    /// `EnemyBase::AddScoreToCollider()`
    fn add_score_to_collider(&mut self, level: &mut Level, collider: Option<&mut DynActor>) {
        if self.score_value > 0 {
            if let Some(c) = collider {
                if let Some(p) = c.as_any().downcast_mut::<crate::actors::player::Player>() {
                    p.add_score(self.score_value);
                } else if let Some(owner) = c.shot_owner() {
                    // a shot's or TNT's owner
                    if let Some(p) = level.actor(owner).and_then(|a| a.as_any().downcast_mut::<crate::actors::player::Player>()) {
                        p.add_score(self.score_value);
                    }
                }
            }
            self.score_value = 0;
        }
    }
}

/// `EmitScriptLight()`: the light of a `lightType` and `light`, as measured in JJ2+: most are discs of a radius four
/// times `light`. Drawn only, so the random ones take their numbers from `seed`.
pub fn emit_light(lights: &mut Vec<crate::actors::LightEmitter>, (ty, light): (u8, i8), pos: Vec2, seed: u32) {
    let mut add = |x: f32, y: f32, i: f32, near: f32, far: f32| lights.push(crate::actors::LightEmitter::new(Vec2::new(pos.x + x, pos.y + y), i, 0.0, near, far));
    let radius = light as f32 * 4.0;
    let mut seed = seed.wrapping_mul(0x9e37_79b9) | 1;
    let mut next = |range: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 % range as f32
    };
    match ty {
        // (points)
        1 => add(0.0, 0.0, 0.3, 3.0, 22.0),
        2 => add(0.0, 0.0, 0.8, 3.0, 22.0),
        _ if radius <= 0.0 => {}
        // (normal, bright, the player's)
        3 | 5 | 10 => add(0.0, 0.0, 1.0, radius, radius + 12.0),
        // (flicker)
        4 => add(0.0, 0.0, 0.1 + next(100) * 0.001, radius, radius * 2.0),
        // (sparks)
        7 => (0..8).for_each(|_| add((next(201) * 0.01 - 1.0) * radius * 0.8, (next(201) * 0.01 - 1.0) * radius * 0.8, 0.6, 2.0, 16.0)),
        // (rings)
        8 | 9 => (0..32).for_each(|i| {
            let (sin, cos) = (i as f32 * std::f32::consts::TAU / 32.0).sin_cos();
            let (light, near, far) = if ty == 8 { (0.35, 0.04, 0.2) } else { (0.8, 0.2, 0.35) };
            add(cos * radius * 0.95, sin * radius * 0.95, light, radius * near, radius * far);
        }),
        _ => {}
    }
}

impl Actor for ScriptObject {
    fn emit_lights(&self, lights: &mut Vec<crate::actors::LightEmitter>) {
        if self.obj.light_type != 0 {
            emit_light(lights, (self.obj.light_type, self.obj.light), Vec2::new(self.obj.x_pos, self.obj.y_pos), self.obj.age as u32 ^ (self.obj.x_pos as u32) << 4);
        }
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
    fn can_hurt_player(&self) -> bool {
        self.can_hurt_player && self.base.frozen_time_left <= 0.0
    }
    fn is_script_object(&self) -> bool {
        true
    }

    /// `ScriptLegacyObject::OnActivatedBoss()`: always takes it (its energy shows once it has some)
    fn on_activated_boss(&mut self, _level: &mut Level) -> bool {
        true
    }

    fn on_activated_async(&mut self, level: &mut Level, _details: &ActivationDetails) -> bool {
        self.obj.x_pos = self.base.pos.x;
        self.obj.x_org = self.base.pos.x;
        self.obj.y_pos = self.base.pos.y;
        self.obj.y_org = self.base.pos.y;
        self.base.set(state::APPLY_GRAVITATION | state::CAN_BE_FROZEN | state::COLLIDE_WITH_TILESET, false);
        self.base.set(state::COLLIDE_WITH_OTHER_ACTORS | state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.health = 1;
        self.base.max_health = 1;
        self.sync_from_object(level);
        true
    }

    fn on_update(&mut self, _level: &mut Level, _time_mult: f32) {
        // (the behavior runs in the game ticks, see tick())
    }

    fn on_update_hitbox(&mut self) {
        let p = self.base.pos;
        match self.anims.as_ref().and_then(|a| a.frame(self.obj.cur_frame)) {
            Some(f) if f.width > 0 && f.height > 0 => {
                let (w, h) = (f.width as f32, f.height as f32);
                let left = if self.obj.direction < 0 { p.x - f.hotspot.0 as f32 - w } else { p.x + f.hotspot.0 as f32 };
                let top = p.y + f.hotspot.1 as f32;
                self.base.aabb_inner = Aabb { l: left, t: top, r: left + w, b: top + h };
                // a platform of a size of its own is that big around its position
                let (pw, ph) = self.platform_size;
                if self.obj.is_platform && pw > 0 {
                    self.base.aabb_inner.l = p.x - pw as f32 * 0.5;
                    self.base.aabb_inner.r = self.base.aabb_inner.l + pw as f32;
                }
                if self.obj.is_platform && ph > 0 {
                    self.base.aabb_inner.t = p.y - ph as f32 * 0.5;
                    self.base.aabb_inner.b = self.base.aabb_inner.t + ph as f32;
                }
            }
            _ => {
                self.base.aabb_inner = Aabb { l: p.x - 8.0, t: p.y - 8.0, r: p.x + 8.0, b: p.y + 8.0 };
                // Extended: a frameless platform (an invisible box) is the size bePlatform() gave it too
                let (pw, ph) = self.platform_size;
                if self.obj.is_platform && pw > 0 && ph > 0 {
                    self.base.aabb_inner = Aabb { l: p.x - pw as f32 * 0.5, t: p.y - ph as f32 * 0.5, r: p.x + pw as f32 * 0.5, b: p.y + ph as f32 * 0.5 };
                }
            }
        }
    }

    /// `EnemyBase::OnHandleCollision()`: a shot takes its strength (and is left to end itself), TNT 5; poles
    /// and pushable boxes are not ported yet; then `ActorBase`'s (a script object cannot be frozen)
    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        // Extended: what a player's shot does to it is JJ2's
        if other.shot_strength().is_some() && self.shot_hits(other, level) {
            return true;
        }
        if !self.base.has(state::IS_INVULNERABLE) {
            if let Some(strength) = other.shot_strength() {
                if strength > 0 {
                    crate::actors::decrease_health(self, level, strength, Some(other));
                }
            } else if other.is_tnt() {
                crate::actors::decrease_health(self, level, 5, Some(other));
                return true;
            }
        }
        false
    }

    /// `EnemyBase::CanCauseDamage()`
    fn can_cause_damage(&self, _level: &Level, _collider: &DynActor) -> bool {
        !self.base.has(state::IS_INVULNERABLE) && self.can_collide_with_shots
    }

    fn can_collide_with_shots(&self) -> bool {
        self.can_collide_with_shots
    }

    fn on_health_changed(&mut self, _level: &mut Level, _collider: Option<&mut DynActor>) {
        // the behavior shows hits itself
    }

    fn on_perish(&mut self, level: &mut Level, collider: Option<&mut DynActor>) -> bool {
        if self.obj.state != st::KILL {
            self.obj.state = st::KILL;
            self.add_score_to_collider(level, collider);
        }
        self.obj.energy = 0;
        self.synced_health = 0;
        self.release_boss(level);
        false
    }

    /// `BossBase::OnPlayerDied()` (`OnDeactivatedBoss()` does nothing here)
    fn on_player_died(&mut self, level: &mut Level) -> bool {
        let b = &mut self.base;
        if b.state & (state::IS_CREATED_FROM_EVENT_MAP | state::IS_FROM_GENERATOR) == 0 {
            return false;
        }
        let (x, y) = b.origin_tile;
        if b.has(state::IS_FROM_GENERATOR) {
            level.reset_generator(x, y);
        }
        level.deactivate(x, y);
        self.base.state |= state::IS_DESTROYED | state::SKIP_PER_PIXEL_COLLISIONS;
        true
    }

    fn on_tile_deactivated(&mut self, level: &mut Level) -> bool {
        if self.is_active_boss || !self.obj.deactivates {
            return false;
        }
        self.obj.state = st::DEACTIVATE;
        self.run_behavior(level);
        true
    }
}

/// The object numbers (`_scriptObjects`, weak references) and `jjObjectCount`
#[derive(Default)]
pub struct Registry {
    pub ids: Vec<Option<ActorId>>,
    pub count: i32,
    /// `lightType` and `light` scripts gave to natively spawned objects (drawing only)
    pub lights: Vec<(ActorId, (u8, i8))>,
    /// what the objects that are gone were left as, by number, until it is reused: a deleted object still reads as
    /// it was, as in JJ2+ (st177)
    pub left: std::collections::HashMap<i32, JjObj>,
}

/// `jjObjectMax`
pub const OBJECT_MAX: i32 = 2048;

/// BEHAVIOR:: ids of JJ2's player bullets
pub fn is_bullet_behavior(b: u32) -> bool {
    // BULLET, ICEBULLETPU, BOUNCERBULLET, BOUNCERBULLETPU, RFBULLET, TOASTERBULLET, SEEKERBULLET, PEPPERBULLET, ELECTROBULLET
    // (Extended: and TNT, emulated as well, tnt_behavior())
    // (Extended: and EXPLOSION/EXPLOSION2, explosion_behavior())
    matches!(b, 4288304 | 4289712 | 4291504 | 4292320 | 4293904 | 4294992 | 4297648 | 4299568 | 4299952 | TNT_BEHAVIOR | EXPLOSION_BEHAVIOR | EXPLOSION2_BEHAVIOR)
}

/// BEHAVIOR::EXPLOSION, EXPLOSION2
pub const EXPLOSION_BEHAVIOR: u32 = 4205904;
pub const EXPLOSION2_BEHAVIOR: u32 = 4199984;

/// Extended: JJ2's BEHAVIOR::EXPLOSION and EXPLOSION2, measured in JJ2+ 6.6d (st175/st176). EXPLOSION: the counter
/// goes up, the frame every 4 of it, and the object goes after its animation's last frame. EXPLOSION2 first takes
/// the kill animation (the frame stays) and HANDLING::EXPLOSION, then the frame goes on every 8 game ticks
pub fn explosion_behavior(o: &mut JjObj, second: bool, ticks: i32, anim: &dyn Fn(u32) -> Option<super::anims::Anim>) {
    if second {
        if o.player_handling != 4 {
            o.player_handling = 4; // HANDLING::EXPLOSION
            if o.kill_anim != 0 {
                o.cur_anim = o.kill_anim as u16 as i32;
            }
        } else if ticks & 7 == 0 {
            o.frame_id = o.frame_id.wrapping_add(1);
        }
    } else {
        o.counter = o.counter.wrapping_add(1);
        if o.counter & 3 == 0 {
            o.frame_id = o.frame_id.wrapping_add(1);
        }
    }
    let a = if o.cur_anim != 0 { anim(o.cur_anim as u32) } else { None };
    let frame_count = a.as_ref().map_or(1, |a| a.frame_count as i32);
    if o.frame_id as i32 >= frame_count {
        o.remove = true;
        return;
    }
    if let Some(a) = a {
        o.cur_frame = a.first_frame + o.frame_id as u32;
    }
}

/// BEHAVIOR::TNT
pub const TNT_BEHAVIOR: u32 = 4296832;

/// What [`tnt_behavior`] needs of the script engine
#[derive(PartialEq)]
pub enum TntStep {
    Nothing,
    /// armed, every 4th tick: whether an object that triggersTNT is near (`LevelScriptLoader::TntTriggered()`)
    CheckTriggers,
    /// the blast, now
    Blast,
}

/// `LevelScriptLoader::RunTnt()`: JJ2's TNT (1.24's Obj_TntArmedExplosiveNoPickup, 0x419090), measured in JJ2+ 6.6d (st144,
/// st146, st149). Armed (any state but EXPLODE) it counts up and turns EXPLODE past counterEnd, or every 4th tick when an
/// object that triggersTNT (a jjOBJ, or one of the engine's enemies) is less than 64 px away each way; the counter starts
/// again then. Exploding, it counts on and blasts at 20: the players as jjOBJ::blast() does, and the objects within
/// sqrt(0x2400) = 96 px (with TNT's own rules); 16 ticks later it is gone. Not emulated: the explosion object it leaves,
/// its sounds, players setting it off in the multiplayer modes
pub fn tnt_behavior(o: &mut JjObj, anim: &dyn Fn(u32) -> Option<super::anims::Anim>) -> TntStep {
    let a = anim(o.cur_anim as u32);
    let next_frame = |o: &mut JjObj| {
        o.frame_id = o.frame_id.wrapping_add(1);
        if a.as_ref().map_or(true, |a| o.frame_id as i32 >= a.frame_count as i32) {
            o.frame_id = 0;
        }
    };
    let frame = |o: &mut JjObj, n: i32| {
        if let Some(a) = a.as_ref().filter(|a| a.frame_count > 0) {
            o.cur_frame = a.first_frame + (n % a.frame_count as i32) as u32;
        }
    };
    if o.state != st::EXPLODE {
        o.state = 1; // STATE::DELAYEDSTART
        o.counter += 1;
        let mut step = TntStep::Nothing;
        if o.counter > o.counter_end as i32 {
            o.counter = 0;
            o.state = st::EXPLODE;
        } else if o.counter & 3 == 0 {
            next_frame(o);
            step = TntStep::CheckTriggers;
        }
        let n = o.frame_id as i32;
        frame(o, n);
        return step;
    }
    o.counter += 1;
    if o.counter & 3 == 3 {
        next_frame(o);
    }
    if o.counter < 20 {
        frame(o, 0);
        return TntStep::Nothing;
    }
    if o.obj_type != 4 {
        o.obj_type = 4;
        o.blastable = false;
        return TntStep::Blast;
    }
    if o.counter >= 36 {
        o.remove = true;
    }
    TntStep::Nothing
}

/// An animation of the script's table (none for the JJ1 conversions' own set)
fn source_anim(s: Option<&super::anims::Source>, i: u32) -> Option<super::anims::Anim> {
    match s {
        Some(super::anims::Source::Table(t)) => Some(t.borrow().anim(i)),
        _ => None,
    }
}

/// The direction of the object that made a bullet (CREATOR::OBJECT), as `GetObjectByID()` finds it
/// The direction and horizontal speed of a bullet's creator (an object)
pub fn creator_direction(level: &mut Level, o: &JjObj) -> Option<(i8, f32)> {
    if o.creator_type != 0 {
        return None;
    }
    let id = o.creator_id as i32;
    let a = level.script_object(id)?;
    if let Some(d) = level.actor(a).and_then(|x| x.as_any().downcast_mut::<ScriptObject>().map(|c| (c.obj.direction, c.obj.x_speed))) {
        return Some(d);
    }
    level.script.as_ref().and_then(|h| h.script.native_direction(id))
}

/// `LevelScriptLoader::RunBouncer()`: JJ2's BOUNCERBULLET (Jazz2.exe 1.24 at 0x417BB0, the address the id is), in its
/// 16.16 fixed point: it falls (a quarter as fast under water), and bounces off the mask at 7/8 of its speed; the 17th
/// bounce or counterEnd explodes it. var[0] counts the bounces, var[7] is a push along x that fades by 1/8 px a tick.
/// BOUNCERBULLETPU (0x417EF0): caps of 6, bounces at 9/8 (off a ceiling at a random 9/8 to 16/8), doesn't step back
/// off the floor, turns its acceleration on one wall bounce in four and lasts 32 bounces. Its random numbers are
/// jjRandom()'s here, not JJ2's own. Not emulated: its bounce sound
fn bouncer_behavior(o: &mut JjObj, pu: bool, level: &mut Level, anim: &dyn Fn(u32) -> Option<super::anims::Anim>, creator: Option<(i8, f32)>) {
    let fx = |v: f32| (v as f64 * 65536.0).round() as i32;
    let fl = |v: i32| v as f32 / 65536.0;
    let masked = |x: i32, y: i32| {
        let (px, py) = ((x >> 16) as f32, (y >> 16) as f32);
        !level.tile_map.is_box_empty(&Aabb { l: px, t: py, r: px, b: py }, &mut TileCollisionParams::default())
    };
    let seven8 = |v: i32| ((v as i64 * -7) / 8) as i32;
    let nine8 = |v: i32| ((v as i64 * -9) / 8) as i32;
    match o.state {
        st::START => {
            if let Some((d, xs)) = creator {
                o.direction = d;
                o.x_speed = fl(d as i32 * fx(o.x_speed) + fx(xs));
                o.x_acc = fl(d as i32 * fx(o.x_acc));
            }
            o.state = st::BOUNCE;
        }
        st::KILL | st::DEACTIVATE => {
            o.remove = true;
            return;
        }
        _ => {}
    }
    let (mut x, mut y, mut xs) = (fx(o.x_pos), fx(o.y_pos), fx(o.x_speed));
    let old_ys = fx(o.y_speed);
    let push = o.vars[7];
    x += push + xs;
    y += old_ys;
    o.vars[7] = if push > 0x2000 { push - 0x2000 } else if push < -0x2000 { push + 0x2000 } else { 0 };
    xs += fx(o.x_acc);
    const GRAVITY: i32 = 0x2000;
    let mut ys = old_ys + fx(o.y_acc) + if y > fx(level.water_level) { GRAVITY / 4 } else { GRAVITY };
    if (o.counter_end as i32) < o.counter {
        o.state = st::EXPLODE;
        o.frame_id = 0;
        o.counter = 0;
        o.just_hit = 0;
    }
    let (cx, cy) = if pu { (0x60000, 0x60000) } else { (0x80000, 0x40000) };
    xs = xs.clamp(-cx, cx);
    ys = ys.clamp(-cy, cy);
    let (up, down) = (masked(x, y - 0x40000), masked(x, y + 0x40000));
    let (left, right) = (masked(x - 0x20000, y), masked(x + 0x20000, y));
    if ys < 0 && up {
        o.vars[0] += 1;
        ys = if pu { -((((level.rng.next_u32() & 7) + 9) as i64 * ys as i64) / 8) as i32 } else { seven8(ys) };
    } else if ys > 0 && down {
        o.vars[0] += 1;
        if !pu {
            y -= ys;
        }
        ys = if pu { nine8(ys) } else { seven8(ys) };
    }
    if (xs < 0 && left) || (xs > 0 && right) {
        o.vars[0] += 1;
        if pu {
            xs = nine8(xs);
            if level.rng.next_u32() & 3 == 0 {
                o.x_acc = -o.x_acc;
            }
        } else {
            xs = seven8(xs);
            o.x_acc = -o.x_acc;
        }
    }
    (o.x_pos, o.y_pos, o.x_speed, o.y_speed) = (fl(x), fl(y), fl(xs), fl(ys));
    if o.vars[0] > if pu { 32 } else { 16 } {
        o.state = st::EXPLODE;
        o.frame_id = 0;
        o.counter = -1;
        o.just_hit = 0;
    }
    o.counter += 1;
    if o.counter & 3 == 0 {
        o.frame_id = o.frame_id.wrapping_add(1);
        if let Some(a) = anim(o.cur_anim as u32) {
            if o.frame_id as i32 >= a.frame_count as i32 || o.frame_id < 0 {
                o.frame_id = 0;
            }
            o.cur_frame = a.first_frame + o.frame_id as u32;
        }
    }
}

/// The vars of the presets that have any, read from JJ2+ 6.6d (st142): (event, var, value). var[3] of a bullet is its
/// gun, var[6] its kind (2 fire, 4 laser, 8 powered up, 16 not ended by a hit...); var[0] of a gem its colour
const PRESET_VARS: &[(u8, usize, i32)] = &[
    (1,3,1),(2,3,2),(3,3,3),(4,3,4),(5,3,5),(6,3,6),(6,6,2),(7,3,8),
    (7,6,16),(8,1,40),(8,3,9),(8,6,2),(9,3,1),(9,6,8),(10,3,2),(10,6,8),
    (11,3,3),(11,6,8),(12,3,4),(12,6,8),(13,3,5),(13,6,8),(14,3,6),(14,6,10),
    (15,3,8),(15,6,24),(16,1,32),(16,3,9),(16,6,10),(17,3,6),(17,6,2),(18,3,1),
    (18,6,8),(19,3,1),(19,6,8),(25,0,1),(26,3,8),(26,6,14),(28,0,-1),(33,3,2),
    (34,3,1),(35,3,3),(36,3,4),(37,3,5),(38,3,6),(39,3,7),(40,3,8),(53,2,33),
    (53,3,2),(54,2,34),(54,3,1),(55,2,35),(55,3,3),(56,2,36),(56,3,4),(57,2,37),
    (57,3,5),(58,3,7),(60,2,-1),(63,0,1),(64,0,2),(65,0,3),(66,0,4),(67,0,1),
    (68,0,32768),(85,2,-1),(86,2,-1),(87,2,-1),(91,2,-1),(92,2,-1),(93,2,-1),(97,0,1),
    (98,0,2),(99,0,3),(132,3,1),(133,3,2),(134,3,3),(135,3,4),(136,3,5),(184,3,1),
    (200,0,200),(219,3,6),(220,3,7),(221,3,8),
];

fn preset_vars(event_id: u8) -> [i32; 16] {
    let mut vars = [0; 16];
    for &(e, i, v) in PRESET_VARS {
        if e == event_id {
            vars[i] = v;
        }
    }
    vars
}

/// `jjOBJ::pathMovement()` as JJ2+ 6.6d's plus.dll (0x100941d0, measured in st155), in 16.16. Entering a tile (var[6]
/// keeps it as y << 16 | x) reads its event: 15/16 push left/right by the signed 8 bits of the parameter (xAcc), 20
/// lifts by 2 (yAcc), and 242 (a path) sets the angle (var[7], 1024 a turn; turned on by it if relative), at random
/// turned round (bit 10), the speed (6 bits, a quarter pixel each, along the truncated sine table), snaps the other
/// axis to the tile's line and waits 70 ticks per step; any other event stops the pushes. Waiting counts down; else
/// the speeds and pushes move it (no walls). Online JJ2+ draws the random turn from the object's own seed; here it's
/// the game's random numbers
pub fn path_movement(o: &mut JjObj, level: &mut Level) {
    let fx = |v: f32| (v as f64 * 65536.0).round() as i32;
    let fl = |v: i32| v as f32 / 65536.0;
    let sine = |a: i32| (((a & 1023) as f64 * 6.283185307179586 / 1024.0).sin() * 65536.0) as i32;
    let (mut x, mut y) = (fx(o.x_pos), fx(o.y_pos));
    let (tx, ty) = (x / 0x200000, y / 0x200000);
    let (mut xa, mut ya) = (fx(o.x_acc), fx(o.y_acc));
    if ty.wrapping_mul(0x10000).wrapping_add(tx) != o.vars[6] {
        o.vars[6] = ty.wrapping_mul(0x10000).wrapping_add(tx);
        let ev = level.events.original(tx as u16 as i32, ty as u16 as i32);
        let param = |offset: u32, length: i32| {
            let bits = length.unsigned_abs();
            let v = (ev >> (offset + 12)) & ((1u32 << bits) - 1);
            (if length < 0 && v & (1 << (bits - 1)) != 0 { v | !((1u32 << bits) - 1) } else { v }) as i32
        };
        let mut lift = false;
        match ev & 0xff {
            15 => xa = -param(0, -8) * 0x10000,
            16 => xa = param(0, -8) * 0x10000,
            20 => {
                xa = 0;
                ya = -0x20000;
                lift = true;
            }
            242 => {
                let mut angle = if param(9, 1) != 0 { (o.vars[7].wrapping_add(param(6, 3) * 0x80)) & 0x3ff } else { param(6, 3) << 7 };
                if param(10, 1) != 0 && level.rng.next_u32() & 1 != 0 {
                    angle += 0x200;
                }
                o.vars[7] = angle;
                let xs = param(0, 6) * sine(angle + 0x100) / 4;
                o.x_speed = fl(xs);
                if xs != 0 {
                    y = ty * 0x200000 + 0xc0000;
                    o.direction = if xs > 0 { 0 } else { -1 };
                }
                let ys = param(0, 6) * sine(angle) / 4;
                o.y_speed = fl(ys);
                if ys != 0 {
                    x = tx * 0x200000 + 0xa0000;
                }
                o.counter = param(11, 3) * 70;
                xa = 0;
            }
            _ => xa = 0,
        }
        if !lift {
            ya = 0;
        }
        o.x_acc = fl(xa);
        o.y_acc = fl(ya);
    }
    if o.counter != 0 {
        o.counter -= 1;
    } else {
        x = x.wrapping_add(xa).wrapping_add(fx(o.x_speed));
        y = y.wrapping_add(ya).wrapping_add(fx(o.y_speed));
    }
    o.x_pos = fl(x);
    o.y_pos = fl(y);
}

/// `LevelScriptLoader::RunToaster()`: JJ2's TOASTERBULLET (1.24's Obj_fn_418960 and Obj_fn_418740), measured in JJ2+
/// 6.6d (st140, st141), in 16.16. Starting, it takes its creator's direction (and speed, added); the other way it drifts
/// at random by -1/64..2/64 a tick. It slows by 1/64 a tick (6 at most); its frames turn every 8 ticks and it is gone
/// after the last; into a wall it is gone. var[0] is -4. Not emulated: its bubbles under water (it's gone instead),
/// following the player that fired it, the powered-up one's burst
fn toaster_behavior(o: &mut JjObj, level: &mut Level, anim: &dyn Fn(u32) -> Option<super::anims::Anim>, creator: Option<(i8, f32)>) {
    let fx = |v: f32| (v as f64 * 65536.0).round() as i32;
    let fl = |v: i32| v as f32 / 65536.0;
    if o.y_pos > level.water_level {
        o.remove = true;
        return;
    }
    match o.state {
        st::START => {
            o.vars[0] = -0x40000;
            if o.creator_type == 0 {
                if let Some((d, xs)) = creator {
                    o.direction = d;
                    o.x_speed = fl(d as i32 * fx(o.x_speed) + fx(xs));
                    o.x_acc = fl(d as i32 * fx(o.x_acc));
                } else if o.creator_id == 0 {
                    // (object 0, which a script names as no creator, faces right and stands still)
                    o.direction = 1;
                    o.x_acc = 0.0;
                }
            }
            let drift = (level.rng.next_u32() & 3) as i32 * 0x400 - 0x400;
            if o.direction != 0 {
                o.y_acc = fl(drift);
            } else {
                o.x_acc = fl(drift);
            }
            o.state = st::FLY;
        }
        st::FLY | 23 => {
            let (mut x, mut y, mut xs, mut ys) = (fx(o.x_pos), fx(o.y_pos), fx(o.x_speed), fx(o.y_speed));
            let (xa, ya) = (fx(o.x_acc), fx(o.y_acc));
            let slow = |v: i32| if v > 0x400 { v - 0x400 } else if v < -0x400 { v + 0x400 } else { 0 };
            if o.direction != 0 {
                xs = if xs > 0x60000 { 0x60000 } else if xs < -0x60000 { -0x60000 } else { slow(xs) };
                x += o.vars[7] + xs;
                ys += ya;
                y += ys;
            } else {
                ys = slow(ys);
                y += ys;
                xs += xa;
                x += xs;
            }
            (o.x_pos, o.y_pos, o.x_speed, o.y_speed) = (fl(x), fl(y), fl(xs), fl(ys));
            let (px, py) = ((x >> 16) as f32, (y >> 16) as f32);
            let wall = !level.tile_map.is_box_empty(&Aabb { l: px, t: py, r: px, b: py }, &mut TileCollisionParams::default());
            let a = anim(o.cur_anim as u32);
            if !wall {
                if o.counter & 7 == 0 {
                    o.frame_id = o.frame_id.wrapping_add(1);
                }
                if a.as_ref().map_or(true, |a| o.frame_id as i32 >= a.frame_count as i32) {
                    o.remove = true;
                    return;
                }
            } else {
                (o.x_speed, o.x_acc, o.y_speed, o.y_acc) = (0.0, 0.0, 0.0, 0.0);
                o.state = st::EXPLODE;
                o.counter = 4;
            }
            if let Some(a) = a.filter(|a| a.frame_count > 0) {
                o.cur_frame = a.first_frame + (o.frame_id as i32 % a.frame_count as i32) as u32;
            }
            o.counter += 1;
        }
        st::KILL | 4 | st::EXPLODE => o.remove = true,
        _ => {}
    }
}

/// `LevelScriptLoader::RunNativeBehavior()`: JJ2's BEHAVIOR::BULLET as measured in JJ2+ 6.6d; the other bullets of the
/// players fly as it does (their own turns, bounces and trails aren't emulated). Nothing is hurt by it: a bullet of an
/// object passes through players even as ENEMYBULLET, and hits on objects are the engine's own shots' business
pub fn bullet_behavior(o: &mut JjObj, behavior: u32, level: &mut Level, anim: &dyn Fn(u32) -> Option<super::anims::Anim>, game_ticks: i32, creator: Option<(i8, f32)>) {
    if matches!(behavior, 4291504 | 4292320) && o.state != st::EXPLODE {
        bouncer_behavior(o, behavior == 4292320, level, anim, creator);
        return;
    }
    if behavior == 4294992 {
        toaster_behavior(o, level, anim, creator);
        return;
    }
    let creator = creator.map(|c| c.0);
    match o.state {
        st::START | st::FLY => {
            if o.state == st::START {
                // the bullet of an object takes its creator's direction now, and turns its speed by it once more
                // (+ 0.0: JJ2's fixed point has no negative zero)
                if let Some(d) = creator {
                    o.direction = d;
                    o.x_speed = o.x_speed * d as f32 + 0.0;
                    o.x_acc = o.x_acc * d as f32 + 0.0;
                }
                o.state = st::FLY;
            }
            // out of time or into a wall: it explodes where it is (jjMaskedPixel() where it is)
            let (x, y) = (o.x_pos as i32 as f32, o.y_pos as i32 as f32);
            let wall = !level.tile_map.is_box_empty(&Aabb { l: x, t: y, r: x, b: y }, &mut TileCollisionParams::default());
            if o.counter > o.counter_end as i32 || wall {
                o.state = st::EXPLODE;
                o.counter = 1;
                return;
            }
            o.x_pos += o.x_speed;
            o.y_pos += o.y_speed;
            o.x_speed = (o.x_speed + o.x_acc).clamp(-10.0, 10.0);
            o.y_speed = (o.y_speed + o.y_acc).clamp(-10.0, 10.0);
            o.counter += 1;
            if o.counter & 3 == 0 {
                if let Some(a) = anim(o.cur_anim as u32).filter(|a| a.frame_count > 0) {
                    o.cur_frame = a.first_frame + ((o.counter / 4) % a.frame_count as i32) as u32;
                }
            }
        }
        st::EXPLODE => {
            // the tick after, the explosion's animation; its frames go on every 8 game ticks, then it's gone
            if o.cur_anim != o.kill_anim as i32 {
                let a = if o.kill_anim != 0 { anim(o.kill_anim as i32 as u32) } else { None };
                match a.filter(|a| a.frame_count > 0) {
                    Some(a) => {
                        o.cur_anim = o.kill_anim as i32;
                        o.cur_frame = a.first_frame;
                        o.player_handling = 4; // HANDLING::EXPLOSION
                    }
                    None => o.remove = true,
                }
            } else if game_ticks % 8 == 0 {
                match anim(o.cur_anim as u32) {
                    Some(a) if o.cur_frame + 1 < a.first_frame + a.frame_count as u32 => {
                        o.cur_frame += 1;
                        o.frame_id = o.frame_id.wrapping_add(1);
                    }
                    _ => o.remove = true,
                }
            }
        }
        _ => {}
    }
}

impl Level {
    /// `RegisterScriptObject(actor)`: the lowest number whose object is gone; `actor` is the slot the actor has
    /// or is about to get
    pub fn register_script_object(&mut self, actor: ActorId) -> i32 {
        for id in 1..OBJECT_MAX {
            if self.objects.ids.len() <= id as usize {
                self.objects.ids.resize(id as usize + 1, None);
            }
            let free = match self.objects.ids[id as usize] {
                None => true,
                Some(a) => !self.is_alive(a),
            };
            if free {
                self.objects.ids[id as usize] = Some(actor);
                self.objects.left.remove(&id);
                if id >= self.objects.count {
                    self.objects.count = id + 1;
                }
                return id;
            }
        }
        0
    }

    /// `LevelScriptLoader::TickScriptObjects()`: every script object once, by number; one made on the way (a higher
    /// number) runs in this tick as well
    pub fn tick_script_objects(&mut self) {
        let mut id = 1;
        while id < self.objects.count {
            if let Some(a) = self.script_object(id) {
                if let Some(mut actor) = self.take_actor(a) {
                    let mut carry = None;
                    let mut native = false;
                    if !actor.base().has(state::IS_DESTROYED) {
                        // queries the behaviour makes (a jjPLAYER call moving the player) see the object
                        // as it was at the tick's start, like a collision pair's partner
                        self.lend(actor.as_mut());
                        if let Some(o) = actor.as_any().downcast_mut::<ScriptObject>() {
                            o.tick(self);
                            carry = o.carry.take();
                        } else {
                            native = true;
                        }
                        self.unlend();
                    }
                    self.put_actor(a, actor);
                    if native {
                        if let Some(mut host) = self.script.take() {
                            let ticks = host.game_ticks;
                            host.script.step_native(self, id, ticks);
                            self.script = Some(host);
                        }
                    }
                    if let Some(diff) = carry {
                        self.carry_players(a, diff);
                    }
                }
            }
            id += 1;
        }
    }

    /// `CarryPlayers(diff)`: a script platform moves the players standing on it along, as `MovingPlatform` does
    pub fn carry_players(&mut self, id: ActorId, diff: Vec2) {
        use crate::actors::movement::{self, MoveType};
        use crate::actors::player::Player;
        use crate::actors::solid::overlaps;
        let Some(mut aabb) = self.actor(id).map(|a| a.base().aabb_inner) else { return };
        aabb.t -= 4.0;
        for pid in self.players.clone() {
            let Some(mut boxed) = self.take_actor(pid) else { continue };
            if let Some(p) = boxed.as_any().downcast_mut::<Player>() {
                if p.carrying_object == Some(id) {
                    let mut aabb3 = aabb;
                    aabb3.t -= 4.0;
                    if overlaps(&aabb3, &p.base.aabb_inner) && p.base.has(state::APPLY_GRAVITATION) {
                        let mut success = false;
                        let mut adjusted = Vec2::new(p.base.pos.x + diff.x, p.base.pos.y + diff.y);
                        for _ in 0..8 {
                            let mut params = p.move_params();
                            if movement::move_instantly(p, self, adjusted, MoveType::Absolute, &mut params) {
                                success = true;
                                break;
                            }
                            adjusted.y -= 0.5;
                        }
                        if !success {
                            let mut params = p.move_params();
                            movement::move_instantly(p, self, Vec2::new(0.0, diff.y), MoveType::Relative, &mut params);
                        }
                        p.update_carrying_object(id);
                    } else {
                        p.cancel_carrying_object(None);
                    }
                } else if overlaps(&aabb, &p.base.aabb_inner) && p.base.speed.y >= diff.y && !p.can_move_vertically() {
                    p.update_carrying_object(id);
                }
            }
            self.put_actor(pid, boxed);
        }
    }

    /// `ClearPlatform()`'s players' half: they let go of script platform `id`
    pub fn release_script_platform(&mut self, id: ActorId) {
        for pid in self.players.clone() {
            if let Some(a) = self.actor(pid) {
                if let Some(p) = a.as_any().downcast_mut::<crate::actors::player::Player>() {
                    if p.carrying_object == Some(id) {
                        p.cancel_carrying_object(Some(id));
                    }
                }
            }
        }
    }

    /// The script object a player stands on (`jjPLAYER::platform`), 0 if none
    pub fn script_platform_of(&mut self, carrying: Option<ActorId>) -> i32 {
        carrying.and_then(|c| self.actor(c)).and_then(|a| a.as_any().downcast_mut::<ScriptObject>().map(|o| o.obj.object_id as i32)).unwrap_or(0)
    }

    /// `GetScriptObject(id)`: the actor while it exists
    /// `wrapper->UpdateAABB()` of `TouchScriptObjects()`: the hitbox of script object `id` from its current frame,
    /// once a tick before the players touch it
    pub fn update_script_aabb(&mut self, id: i32) {
        let Some(a) = self.script_object(id) else { return };
        if let Some(o) = self.actor(a) {
            if !o.base().has(state::IS_DESTROYED) && o.as_any().downcast_ref::<ScriptObject>().is_some() {
                crate::actors::anim::update_aabb(o);
            }
        }
    }

    pub fn script_object(&self, id: i32) -> Option<ActorId> {
        let a = (*self.objects.ids.get(usize::try_from(id).ok()?)?)?;
        self.is_alive(a).then_some(a)
    }

    /// `SpawnPresetOverride(type, details)`: an event the script's presets took over, as a script object
    pub fn spawn_preset_override(&mut self, details: &ActivationDetails) -> Option<Box<DynActor>> {
        let host = self.script.as_ref()?;
        let (event_id, preset) = host.script.preset_override(details.ty)?;
        let anims = host.script.anims();
        let mut obj = JjObj::default();
        obj.copy_preset_from(&preset);
        obj.event_id = event_id;
        obj.x_pos = details.pos.0 as f32;
        obj.x_org = obj.x_pos;
        obj.y_pos = details.pos.1 as f32;
        obj.y_org = obj.y_pos;
        let mut a = ScriptObject::new(obj, anims);
        crate::actors::on_activated(&mut a, self, details);
        // (registered before it is added: the slot it gets is the next one)
        let slot = self.next_actor_id();
        a.obj.object_id = self.register_script_object(slot) as i16;
        Some(Box::new(a))
    }

    /// `AddScriptControlledObject(eventId, x, y, behavior)` (`jjAddObject()` with a script behavior): the
    /// object's number
    pub fn add_script_controlled_object(&mut self, preset: JjObj, x: f32, y: f32, behavior: Behavior, anims: Option<super::anims::Source>) -> i32 {
        let obj = JjObj { x_pos: x, x_org: x, y_pos: y, y_org: y, behavior, ..preset };
        self.host_script_object(obj, 0, anims)
    }

    /// `HostScriptObject(obj, id)`: puts the object into the level under the number `id`, or a new one if it is 0
    pub fn host_script_object(&mut self, obj: JjObj, id: i32, anims: Option<super::anims::Source>) -> i32 {
        let (x, y, x_org, y_org) = (obj.x_pos, obj.y_pos, obj.x_org, obj.y_org);
        let mut a = ScriptObject::new(obj, anims);
        let details = ActivationDetails {
            pos: (x as i32, y as i32, crate::level::MAIN_PLANE_Z),
            state: 0,
            ty: crate::event_type::EventType::EMPTY,
            params: [0; 16],
        };
        crate::actors::on_activated(&mut a, self, &details);
        let slot = self.add_actor(Box::new(a));
        let known = id != 0;
        let id = if known {
            self.objects.ids[id as usize] = Some(slot);
            self.objects.left.remove(&id);
            id
        } else {
            self.register_script_object(slot)
        };
        if let Some(o) = self.actor(slot).and_then(|a| a.as_any().downcast_mut::<ScriptObject>()) {
            if known {
                (o.obj.x_pos, o.obj.y_pos, o.obj.x_org, o.obj.y_org) = (x, y, x_org, y_org);
            }
            o.obj.object_id = id as i16;
        }
        id
    }
}
