//! Extended: the JJ1 ammo mode's bullets (single player, `crate::level::jj1_ammo`), as JJ1 fires and moves
//! the player's (the jazz14Sdl decompile: seg9:0D72 FireWeapon with the weapon records at DE4Ch, the same
//! in every level; seg9:1442 UpdateBullets):
//!
//! - blaster: one bullet, 1 column (4 px) a frame; toaster: one, 2 columns; RF: two, 2 columns, one up and
//!   one down a pixel a frame; launcher: one, 1 column, 3 px up, falling (1 px a frame every second frame)
//!   and bouncing off walls 16 times;
//! - the others stop at a wall; all go once out of view (here: far from the player) and end on the first
//!   enemy they hit, for 1 hit point.
//!
//! They are drawn with JJ2's shot of the weapon (`Weapon/Blaster`, `Toaster`, `RF`, `Bouncer`), or with
//! JJ1's own sprite when the front end has the JJ1 files ([`Jj1Shot::sprite`]).

use super::explosion::{Explosion, ExplosionType};
use super::movement::{self, MoveType};
use super::weapons::Shot;
use super::{anim, decrease_health, on_activated, state, ActivationDetails, Actor, ActorBase, DynActor, Vec2};
use crate::content::level::destruct_type;
use crate::event_type::EventType;
use crate::level::{ActorId, Level};
use crate::tiles::{Aabb, TileCollisionParams};

/// JJ1's weapons 0..3 (blaster, toaster, RF, launcher): per bullet x speed in columns, y speed in pixels,
/// the sprite facing left and right (DE4Ch records 0..3)
const RECORDS: [&[(i32, i32, u8, u8)]; 4] = [
    &[(1, 0, 0x29, 0x29)],
    &[(2, 0, 0x2A, 0x33)],
    &[(2, -1, 0x34, 0x2B), (2, 1, 0x34, 0x2B)],
    &[(1, -3, 0x31, 0x31)],
];

/// The JJ2 shot each JJ1 weapon is drawn as without the JJ1 files
const LOOKS: [&str; 4] = ["Weapon/Blaster", "Weapon/Toaster", "Weapon/RF", "Weapon/Bouncer"];

/// Gone this far from its owner (JJ1: out of its 320 x 167 view)
const FAR_X: f32 = 480.0;
const FAR_Y: f32 = 320.0;

pub struct Jj1Shot {
    pub base: ActorBase,
    pub shot: Shot,
    /// JJ1 weapon 0..3
    pub kind: u8,
    /// JJ1's sprite number (MAINCHAR.000), for the JJ1 look
    pub sprite: u8,
    bounces: i32,
    ticks: i32,
}

impl Jj1Shot {
    fn owner_pos(&self, level: &mut Level) -> Option<Vec2> {
        self.shot.owner.and_then(|o| level.actor(o)).map(|a| a.base().pos)
    }

    /// One frame's move: false when a wall stops it
    fn step(&mut self, level: &mut Level, d: Vec2, params: &mut TileCollisionParams) -> bool {
        movement::move_instantly(self, level, d, MoveType::Relative, params)
    }
}

/// Fires JJ1 weapon `kind` (0..3) from `pos`, `drift` the player's speed along
pub fn fire(level: &mut Level, owner: ActorId, pos: (i32, i32, i32), kind: u8, facing_left: bool, drift: f32) {
    let Some(rec) = RECORDS.get(kind as usize) else { return };
    let dir = if facing_left { -1.0 } else { 1.0 };
    for &(vx, vy, l, r) in rec.iter() {
        let details = ActivationDetails { pos, state: 0, ty: EventType::EMPTY, params: [kind; 16] };
        let mut s = Jj1Shot { base: ActorBase::default(), shot: Shot::default(), kind, sprite: if facing_left { l } else { r }, bounces: 0, ticks: 0 };
        on_activated(&mut s, level, &details);
        s.shot.owner = Some(owner);
        s.base.set(state::IS_FACING_LEFT, facing_left);
        s.base.speed = Vec2::new(dir * (vx * 4) as f32 + drift, vy as f32);
        level.add_actor(Box::new(s));
    }
}

impl Actor for Jj1Shot {
    fn base(&self) -> &ActorBase {
        &self.base
    }
    fn base_mut(&mut self) -> &mut ActorBase {
        &mut self.base
    }
    fn shot_weapon(&self) -> Option<u8> {
        // as JJ2's weapon it stands for (blaster, toaster, RF, bouncer)
        Some([0u8, 5, 4, 1][self.kind as usize & 3])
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
    fn on_ricochet(&mut self, _level: &mut Level) {
        self.base.speed.x = -self.base.speed.x;
    }
    fn jj1_sprite(&self) -> Option<u8> {
        Some(self.sprite)
    }

    fn on_activated_async(&mut self, level: &mut Level, details: &ActivationDetails) -> bool {
        self.kind = details.params[0] & 3;
        self.base.set(state::CAN_BE_FROZEN, false);
        self.base.set(state::SKIP_PER_PIXEL_COLLISIONS, true);
        self.base.set(state::APPLY_GRAVITATION, false);
        self.base.metadata = level.request_metadata(LOOKS[self.kind as usize]);
        self.shot.strength = 1;
        anim::set_animation(self, level, 0, false);
        true
    }

    fn on_update(&mut self, level: &mut Level, time_mult: f32) {
        self.ticks += 1;
        let mut params = TileCollisionParams { destruct_type: destruct_type::WEAPON, downwards: self.base.speed.y >= 0.0, used_weapon_type: 0, weapon_strength: self.shot.strength, ..Default::default() };
        let (sx, sy) = (self.base.speed.x * time_mult, self.base.speed.y * time_mult);
        if self.kind == 3 {
            // the launcher's: each way on its own, a wall turns it (seg9:1442's left/right/top/bottom tests)
            let mut turned = false;
            if !self.step(level, Vec2::new(sx, 0.0), &mut params) {
                self.base.speed.x = -self.base.speed.x;
                turned = true;
            }
            if !self.step(level, Vec2::new(0.0, sy), &mut params) {
                self.base.speed.y = -self.base.speed.y;
                turned = true;
            }
            if turned {
                self.bounces += 1;
                level.play_sfx(&self.base, "Bounce", 0.5, 1.0);
                if self.bounces > 16 {
                    decrease_health(self, level, i32::MAX, None);
                    return;
                }
            }
            // gravity every second frame
            if self.ticks & 1 == 0 {
                self.base.speed.y += 1.0;
            }
        } else if !self.step(level, Vec2::new(sx, sy), &mut params) {
            decrease_health(self, level, i32::MAX, None);
            level.play_sfx(&self.base, "WallPoof", 1.0, 1.0);
            return;
        }
        if params.weapon_strength <= 0 {
            decrease_health(self, level, i32::MAX, None);
            return;
        }
        let far = match self.owner_pos(level) {
            Some(o) => (self.base.pos.x - o.x).abs() > FAR_X || (self.base.pos.y - o.y).abs() > FAR_Y,
            None => true,
        };
        if far {
            self.base.state |= state::IS_DESTROYED;
        }
    }

    fn on_update_hitbox(&mut self) {
        let p = self.base.pos;
        self.base.aabb_inner = Aabb { l: p.x - 4.0, t: p.y - 3.0, r: p.x + 4.0, b: p.y + 3.0 };
    }

    fn on_handle_collision(&mut self, other: &mut DynActor, level: &mut Level) -> bool {
        if other.is_enemy() && other.can_collide_with_shots() {
            decrease_health(self, level, i32::MAX, None);
        }
        false
    }

    fn on_perish(&mut self, level: &mut Level, _collider: Option<&mut DynActor>) -> bool {
        let p = self.base.pos;
        Explosion::create(level, (p.x as i32, p.y as i32, self.base.renderer.layer as i32 + 2), ExplosionType::Small, 1.0);
        super::base_on_perish(&mut self.base, level)
    }
}
