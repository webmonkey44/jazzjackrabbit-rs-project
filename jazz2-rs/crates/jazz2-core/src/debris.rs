//! The tile map's debris (`TileMap::DestructibleDebris`, `CreateDebris()`, `CreateTileDebris()`,
//! `CreateParticleDebris()`, `CreateSpriteDebris()`, `UpdateDebris()`) and `ActorBase::CreateParticleDebrisOnPerish()`.
//!
//! The C++ makes debris only when the sprite has a texture, so a headless run makes none, and the debris' random
//! numbers come from the shared generator only in a windowed run. Here they come from the tile map's own
//! generator instead: the game plays the same whether the particles are drawn or not (and at whatever quality), so
//! a windowed game and a headless replay of it never drift apart. The particles stay off (`particles == 0`) until
//! the game sets the preference, so the headless tools make none at all.

use std::rc::Rc;

use crate::actors::ActorBase;
use crate::content::metadata::GenericGraphic;
use crate::random::RandomGenerator;
use crate::tiles::{TileMap, TILE_SIZE};

/// `ParticleQuality`
pub mod quality {
    pub const OFF: u8 = 0;
    pub const LOW: u8 = 1;
    pub const HIGH: u8 = 2;
    pub const ULTRA: u8 = 3;
}

/// `DebrisFlags`
pub mod flags {
    pub const DISAPPEAR: u8 = 0x01;
    pub const BOUNCE: u8 = 0x02;
    pub const ADDITIVE: u8 = 0x04;
}

/// What a piece of debris is cut from
#[derive(Clone, Debug)]
pub enum DebrisTexture {
    /// A tile of the map (`src` is inside the 32x32 tile)
    Tile(i32),
    /// A sprite sheet (`src` is in sheet pixels), recoloured from `palette_offset` when indexed
    Sprite(Rc<GenericGraphic>, u16),
}

/// `DestructibleDebris`: `src` (x, y, w, h) replaces the texture scale and bias
#[derive(Clone, Debug)]
pub struct Debris {
    pub pos: (f32, f32),
    pub depth: u16,
    pub size: (f32, f32),
    pub frame_offset: (f32, f32),
    pub speed: (f32, f32),
    pub acceleration: (f32, f32),
    pub scale: f32,
    pub scale_speed: f32,
    pub angle: f32,
    pub angle_speed: f32,
    pub alpha: f32,
    pub alpha_speed: f32,
    pub time: f32,
    pub elasticity: f32,
    pub src: [f32; 4],
    pub texture: DebrisTexture,
    pub flags: u8,
}

impl Debris {
    fn new(texture: DebrisTexture) -> Self {
        Debris {
            pos: (0.0, 0.0),
            depth: 0,
            size: (0.0, 0.0),
            frame_offset: (0.0, 0.0),
            speed: (0.0, 0.0),
            acceleration: (0.0, 0.0),
            scale: 0.0,
            scale_speed: 0.0,
            angle: 0.0,
            angle_speed: 0.0,
            alpha: 0.0,
            alpha_speed: 0.0,
            time: 0.0,
            elasticity: 0.8,
            src: [0.0; 4],
            texture,
            flags: 0,
        }
    }
}

/// `ParticleDebrisEffect`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ParticleEffect {
    Standard,
    StandardInWater,
    Fire,
    Lightning,
    Dissolve,
    Frozen,
}

/// `TWO_PI` as a float
const TWO_PI: f32 = std::f32::consts::PI * 2.0;

/// `GenericGraphicResource::GetFrameRect()` and `GetFrameOffset()`: the trimmed frame on the sheet and where it
/// lies inside its cell
pub fn frame_rect(g: &GenericGraphic, frame: i32) -> Option<((i32, i32, i32, i32), (i32, i32))> {
    let (fw, fh) = g.frame_dimensions;
    let (cols, _) = g.frame_configuration;
    if frame < 0 || fw <= 0 || fh <= 0 || cols <= 0 {
        return None;
    }
    if let Some(r) = g.frame_rects.get(frame as usize) {
        Some(((r.x as i32, r.y as i32, r.w as i32, r.h as i32), (r.offset_x as i32, r.offset_y as i32)))
    } else if g.frame_rects.is_empty() {
        Some((((frame % cols) * fw, (frame / cols) * fh, fw, fh), (0, 0)))
    } else {
        None
    }
}

impl TileMap {
    /// The debris quality (`PreferencesCache::Particles`, 0 = off)
    pub fn particles(&self) -> u8 {
        self.particles
    }

    /// `CreateDebris()`: one prepared piece, dropped when the particles are off or when disappearing debris would
    /// start inside a filled tile in front of the sprite layer
    pub fn create_debris(&mut self, debris: Debris) {
        if self.particles == quality::OFF {
            return;
        }
        let sl = self.sprite_layer;
        if sl < 0 {
            return;
        }
        let spr = &self.layers[sl as usize];
        if debris.flags & flags::DISAPPEAR != 0 && debris.depth <= spr.description.depth {
            let x = debris.pos.0 as i32 / TILE_SIZE;
            let y = debris.pos.1 as i32 / TILE_SIZE;
            if x < 0 || y < 0 || x >= spr.width || y >= spr.height {
                return;
            }
            let idx = (x + y * spr.width) as usize;
            let tile_id = self.resolve_tile_id(&spr.layout[idx]);
            if let Some(filled) = self.is_tile_id_filled(tile_id) {
                if filled {
                    return;
                }
                // (the C++ asks the sprite layer's tile set about the next layer's tile)
                if let Some(next) = self.layers.get(sl as usize + 1) {
                    if next.description.speed_x == 1.0 && next.description.speed_y == 1.0 {
                        if let Some(t) = next.layout.get(idx) {
                            let id = self.resolve_tile_id(t);
                            if self.is_tile_id_filled(id) == Some(true) {
                                return;
                            }
                        }
                    }
                }
            }
        }
        self.debris.push(debris);
    }

    /// `CreateTileDebris()`: a destroyed tile breaks into its four quarters
    pub fn create_tile_debris(&mut self, tile_id: i32, x: i32, y: i32) {
        const SPEED: [f32; 4] = [-2.0, 2.0, -1.0, 1.0];
        const Q: i32 = TILE_SIZE / 2;
        if tile_id == 0 || self.particles == quality::OFF || self.sprite_layer < 0 {
            return;
        }
        if self.is_tile_id_filled(tile_id).is_none() {
            return;
        }
        let z = self.layers[self.sprite_layer as usize].description.depth + 80;
        for i in 0..4 {
            let (qx, qy) = ((i % 2) * Q, (i / 2) * Q);
            let mut d = Debris::new(DebrisTexture::Tile(tile_id));
            d.pos = ((x * TILE_SIZE + qx) as f32, (y * TILE_SIZE + qy) as f32);
            d.depth = z;
            d.size = (Q as f32, Q as f32);
            let r = &mut self.debris_rng;
            let sx = SPEED[i as usize] * r.fast_float_range(0.8, 1.2);
            let sy = -4.0 * r.fast_float_range(0.8, 1.2);
            d.speed = (sx, sy);
            d.acceleration = (0.0, 0.3);
            d.scale = 1.0;
            d.scale_speed = r.fast_float_range(-0.01, -0.002);
            d.angle_speed = SPEED[i as usize] * r.fast_float_range(0.0, 0.014);
            d.alpha = 1.0;
            d.alpha_speed = -0.01;
            d.time = 120.0;
            d.src = [qx as f32, qy as f32, Q as f32, Q as f32];
            self.debris.push(d);
        }
    }

    /// `CreateParticleDebris()`: the sprite's frame crumbles into little squares pushed by `force`
    pub fn create_particle_debris(&mut self, g: &Rc<GenericGraphic>, palette_offset: u16, pos: (f32, f32, f32), force: (f32, f32), frame: i32, left: bool) {
        const DEBRIS_SIZE: i32 = 3;
        if g.pixels.is_none() || self.particles == quality::OFF {
            return;
        }
        let Some(((rx, ry, rw, rh), (ox, oy))) = frame_rect(g, frame) else { return };
        let (x, y) = (pos.0 - g.hotspot.0 as f32, pos.1 - g.hotspot.1 as f32);
        let step = DEBRIS_SIZE + 1;
        let particle_size = (step - 1) as f32;
        let halved = self.particles == quality::LOW;
        let r = &mut self.debris_rng;
        let mut fy = 0;
        while fy < rh {
            let mut fx = 0;
            while fx < rw {
                if halved && ((fx + fy) / step) & 1 != 0 {
                    fx += step;
                    continue;
                }
                let size = particle_size * r.fast_float_range(0.2, 1.1);
                let mut d = Debris::new(DebrisTexture::Sprite(g.clone(), palette_offset));
                d.pos = (x + if left { (g.frame_dimensions.0 - ox - fx) as f32 } else { (ox + fx) as f32 }, y + (oy + fy) as f32);
                d.depth = pos.2 as u16;
                d.size = (size, size);
                let a = r.fast_float_range(-2.0, 2.0);
                let b = r.fast_float_range(2.0, 8.0);
                let sx = force.0 + ((fx - rw / 2) as f32 + a) * if left { -1.0 } else { 1.0 } * b / rw as f32;
                let sy = force.1 - 1.0 * r.fast_float_range(2.2, 4.0);
                d.speed = (sx, sy);
                d.acceleration = (0.0, 0.2);
                d.scale = 1.0;
                d.alpha = 1.0;
                d.alpha_speed = -0.002;
                d.time = 320.0;
                d.src = [(rx + fx) as f32, (ry + fy) as f32, size, size];
                d.flags = flags::BOUNCE;
                self.debris.push(d);
                fx += step;
            }
            fy += step;
        }
    }

    /// `CreateSpriteDebris()`: `count` random frames of an animation fly off, turning
    pub fn create_sprite_debris(&mut self, g: &Rc<GenericGraphic>, palette_offset: u16, frame_offset: i32, frame_count: i32, pos: (f32, f32, f32), mut count: i32) {
        if g.pixels.is_none() || self.particles == quality::OFF {
            return;
        }
        let (x, y) = (pos.0 - g.hotspot.0 as f32, pos.1 - g.hotspot.1 as f32);
        if self.particles == quality::LOW {
            count = (count + 1) / 2;
        }
        for _ in 0..count {
            let r = &mut self.debris_rng;
            let speed_x = r.fast_float_range(-1.0, 1.0) * r.fast_float_range(0.2, 0.8) * count as f32;
            let frame = frame_offset + r.next_range(0, frame_count.max(0) as u32) as i32;
            let Some(((rx, ry, rw, rh), (ox, oy))) = frame_rect(g, frame) else { continue };
            let mut d = Debris::new(DebrisTexture::Sprite(g.clone(), palette_offset));
            d.pos = (x, y);
            d.depth = pos.2 as u16;
            d.size = (rw as f32, rh as f32);
            d.frame_offset = (
                ox as f32 + (rw - g.frame_dimensions.0) as f32 * 0.5,
                oy as f32 + (rh - g.frame_dimensions.1) as f32 * 0.5,
            );
            d.speed = (speed_x, -1.0 * r.fast_float_range(2.2, 4.0));
            d.acceleration = (0.0, 0.2);
            d.scale = 1.0;
            d.scale_speed = -0.002;
            d.angle = r.fast_float_range(0.0, TWO_PI);
            d.angle_speed = speed_x * 0.02;
            d.alpha = 1.0;
            d.alpha_speed = -0.002;
            d.time = 560.0;
            d.src = [rx as f32, ry as f32, rw as f32, rh as f32];
            d.flags = flags::BOUNCE;
            self.debris.push(d);
        }
    }

    /// `UpdateDebris()`
    pub fn update_debris(&mut self, time_mult: f32) {
        let mut list = std::mem::take(&mut self.debris);
        let mut i = 0;
        while i < list.len() {
            if list[i].scale <= 0.0 || list[i].alpha <= 0.0 {
                list.swap_remove(i);
                continue;
            }
            let d = &mut list[i];
            d.time -= time_mult;
            if d.time <= 0.0 {
                d.alpha_speed = d.alpha_speed.min(-0.08);
            }
            if d.flags & (flags::DISAPPEAR | flags::BOUNCE) != 0 {
                let nx = d.pos.0 + d.speed.0 * time_mult;
                let ny = d.pos.1 + d.speed.1 * time_mult;
                if self.is_tile_point_empty(nx as i32, ny as i32, true) {
                    // nothing
                } else if d.flags & flags::DISAPPEAR != 0 {
                    d.scale_speed = -0.02;
                    d.alpha_speed = -0.006;
                    d.speed = (0.0, 0.0);
                    d.acceleration = (0.0, 0.0);
                } else {
                    if self.is_tile_point_empty(nx as i32, d.pos.1 as i32, true) {
                        d.speed.1 = if d.speed.1 > 0.0 { -(d.elasticity * d.speed.1) } else { 0.0 };
                    }
                    if self.is_tile_point_empty(d.pos.0 as i32, ny as i32, true) {
                        d.speed.0 = -(d.elasticity * d.speed.0);
                        d.angle_speed = -(d.elasticity * d.angle_speed);
                    }
                }
            }
            d.pos.0 += d.speed.0 * time_mult + 0.5 * d.acceleration.0 * time_mult * time_mult;
            d.pos.1 += d.speed.1 * time_mult + 0.5 * d.acceleration.1 * time_mult * time_mult;
            if d.acceleration.0 != 0.0 {
                d.speed.0 = (d.speed.0 + d.acceleration.0 * time_mult).min(10.0);
            }
            if d.acceleration.1 != 0.0 {
                d.speed.1 = (d.speed.1 + d.acceleration.1 * time_mult).min(10.0);
            }
            d.scale += d.scale_speed * time_mult;
            d.angle += d.angle_speed * time_mult;
            d.alpha += d.alpha_speed * time_mult;
            i += 1;
        }
        self.debris = list;
    }

    /// `ActorBase::CreateParticleDebrisOnPerish(effect, speed)`'s debris (the ice shrapnel of a frozen actor are
    /// explosions, not debris, and are left out)
    pub fn create_particle_debris_on_perish(&mut self, base: &ActorBase, effect: ParticleEffect, speed: (f32, f32)) {
        // MpLevelHandler::HandleCreateParticleDebrisOnPerish() comes first
        if self.remote.is_some() {
            let e = match effect {
                ParticleEffect::Standard => 1,
                ParticleEffect::StandardInWater => 2,
                ParticleEffect::Dissolve => 3,
                ParticleEffect::Frozen => 4,
                ParticleEffect::Fire => 5,
                ParticleEffect::Lightning => 6,
            };
            self.remote_push(crate::tiles::TileRemote::ParticleDebris { actor: base.id, effect: e, speed });
        }
        if self.particles == quality::OFF {
            return;
        }
        let Some(anim) = base.active_animation() else { return };
        let Some(g) = anim.base.clone() else { return };
        if g.pixels.is_none() {
            return;
        }
        let pal = anim.palette_offset;
        let left = base.state & crate::actors::state::IS_FACING_LEFT != 0;
        let frame = base.renderer.current_frame;
        // (the actors keep no draw layer here: the main plane)
        let depth = crate::level::MAIN_PLANE_Z as u16;
        let (x, y) = (base.pos.x - g.hotspot.0 as f32, base.pos.y - g.hotspot.1 as f32);
        let Some(((rx, ry, rw, rh), (ox, oy))) = frame_rect(&g, frame) else { return };
        let sign = if left { -1.0 } else { 1.0 };
        // (Fire, Lightning, Dissolve, StandardInWater: the walk the C++ repeats for each)
        let walk = |tm: &mut TileMap, size: i32, mut make: Box<dyn FnMut(&mut RandomGenerator, i32, i32, f32, &mut Debris)>| {
            let step = size + 1;
            let particle_size = (step - 1) as f32;
            let mut fy = 0;
            while fy < rh {
                let mut fx = 0;
                while fx < rw {
                    let mut d = Debris::new(DebrisTexture::Sprite(g.clone(), pal));
                    d.pos = (x + if left { (g.frame_dimensions.0 - ox - fx) as f32 } else { (ox + fx) as f32 }, y + (oy + fy) as f32);
                    d.depth = depth;
                    d.scale = 1.0;
                    d.alpha = 1.0;
                    make(&mut tm.debris_rng, fx, fy, particle_size, &mut d);
                    let s = d.size.0;
                    d.src = [(rx + fx) as f32, (ry + fy) as f32, s, s];
                    tm.create_debris(d);
                    fx += step;
                }
                fy += step;
            }
        };
        match effect {
            ParticleEffect::Fire => walk(
                self,
                3,
                Box::new(move |r, fx, _fy, ps, d| {
                    let size = ps * r.fast_float_range(0.8, 1.1);
                    d.size = (size, size);
                    let a = r.fast_float_range(-2.0, 2.0);
                    let b = r.fast_float_range(0.5, 2.0);
                    let sx = ((fx - rw / 2) as f32 + a) * sign * b / rw as f32;
                    d.speed = (sx, r.fast_float_range(0.0, 0.2));
                    d.acceleration = (0.0, 0.06);
                    d.alpha_speed = -0.001;
                    d.time = 320.0;
                    d.flags = flags::BOUNCE;
                }),
            ),
            ParticleEffect::Lightning | ParticleEffect::Dissolve | ParticleEffect::StandardInWater => {
                let (size, lo, hi) = match effect {
                    ParticleEffect::Lightning => (3, 2.0, 4.0),
                    ParticleEffect::Dissolve => (2, 2.0, 5.0),
                    _ => (3, 1.0, 3.0),
                };
                walk(
                    self,
                    size,
                    Box::new(move |r, fx, fy, ps, d| {
                        let min = if effect == ParticleEffect::StandardInWater { 0.2 } else { 0.4 };
                        let s = ps * r.fast_float_range(min, 1.1);
                        d.size = (s, s);
                        let a = r.fast_float_range(-2.0, 2.0);
                        let b = r.fast_float_range(lo, hi);
                        let sx = ((fx - rw / 2) as f32 + a) * sign * b / rw as f32;
                        let a = r.fast_float_range(-2.0, 2.0);
                        let b = r.fast_float_range(lo, hi);
                        let sy = ((fy - rh / 2) as f32 + a) * sign * b / rh as f32;
                        d.speed = (sx, sy);
                        d.flags = flags::DISAPPEAR;
                        match effect {
                            ParticleEffect::Lightning => {
                                d.scale_speed = -0.004;
                                d.alpha_speed = -0.004;
                                d.time = r.fast_float_range(10.0, 50.0);
                            }
                            ParticleEffect::Dissolve => {
                                d.scale = 1.2;
                                d.scale_speed = -0.004;
                                d.alpha_speed = -0.01;
                                d.time = 280.0;
                            }
                            _ => {
                                d.alpha_speed = -0.004;
                                d.time = r.fast_float_range(300.0, 340.0);
                            }
                        }
                    }),
                )
            }
            ParticleEffect::Frozen => {}
            ParticleEffect::Standard => {
                let len = (speed.0 * speed.0 + speed.1 * speed.1).sqrt();
                let force = if len > 0.0 { (speed.0 / len * 1.4, speed.1 / len * 1.4) } else { (0.0, 0.0) };
                self.create_particle_debris(&g, pal, (base.pos.x, base.pos.y, depth as f32), force, frame, left);
            }
        }
    }

    /// `ActorBase::CreateSpriteDebris(state, count)`
    pub fn create_sprite_debris_of(&mut self, base: &ActorBase, state: i32, count: i32) {
        // MpLevelHandler::HandleCreateSpriteDebris() comes first
        self.remote_push(crate::tiles::TileRemote::SpriteDebris { actor: base.id, state, count });
        if self.particles == quality::OFF {
            return;
        }
        let Some(m) = base.metadata.as_ref() else { return };
        let Some(anim) = m.animations.iter().find(|a| a.state == state) else { return };
        let Some(g) = anim.base.clone() else { return };
        let (pal, fo, fc) = (anim.palette_offset, anim.frame_offset, anim.frame_count);
        self.create_sprite_debris(&g, pal, fo, fc, (base.pos.x, base.pos.y, crate::level::MAIN_PLANE_Z as f32), count);
    }

    /// `Player::OnUpdate()`'s shield afterimage (`Shield`'s first frame, additive, fading where the player
    /// stands) and, with `stars`, a sugar-rush star thrown up (`SugarRush`, a random frame)
    pub fn create_player_debris(&mut self, base: &ActorBase, stars: bool) {
        const SHIELD: i32 = 536870928;
        const SUGAR_RUSH: i32 = 536870913;
        if self.particles == quality::OFF {
            return;
        }
        let Some(m) = base.metadata.as_ref() else { return };
        let state = if stars { SUGAR_RUSH } else { SHIELD };
        let Some(anim) = m.animations.iter().find(|a| a.state == state) else { return };
        let Some(g) = anim.base.clone() else { return };
        if g.pixels.is_none() {
            return;
        }
        let (fo, fc, pal) = (anim.frame_offset, anim.frame_count, anim.palette_offset);
        let (fw, fh) = g.frame_dimensions;
        let mut d = Debris::new(DebrisTexture::Sprite(g.clone(), pal));
        d.pos = (base.pos.x, base.pos.y);
        d.depth = (crate::level::MAIN_PLANE_Z - 2) as u16;
        d.size = (fw as f32, fh as f32);
        d.time = 160.0;
        let frame = if stars {
            let r = &mut self.debris_rng;
            let frame = fo + r.next_range(0, fc.max(0) as u32) as i32;
            let speed_x = r.fast_float_range(-4.0, 4.0);
            d.speed = (speed_x, r.fast_float_range(-4.0, -2.2));
            d.acceleration = (0.0, 0.2);
            d.scale = r.fast_float_range(0.1, 0.5);
            d.scale_speed = -0.002;
            d.angle = r.fast_float_range(0.0, TWO_PI);
            d.angle_speed = speed_x * 0.04;
            d.alpha = 1.0;
            d.alpha_speed = -0.018;
            frame
        } else {
            d.scale = 0.9;
            d.scale_speed = -0.014;
            d.alpha = 0.7;
            d.alpha_speed = -0.016;
            d.flags = flags::ADDITIVE;
            fo
        };
        // (the whole cell: a trimmed frame is drawn where it lies inside it)
        let Some(((rx, ry, rw, rh), (ox, oy))) = frame_rect(&g, frame) else { return };
        d.size = (rw as f32, rh as f32);
        d.frame_offset = (ox as f32 + (rw - fw) as f32 * 0.5, oy as f32 + (rh - fh) as f32 * 0.5);
        d.src = [rx as f32, ry as f32, rw as f32, rh as f32];
        self.create_debris(d);
    }

    /// A particle animation of `base`'s metadata, if it can be drawn
    fn particle_anim(&self, base: &ActorBase, state: i32) -> Option<(Rc<GenericGraphic>, u16)> {
        if self.particles == quality::OFF {
            return None;
        }
        let m = base.metadata.as_ref()?;
        let anim = m.animations.iter().find(|a| a.state == state)?;
        let g = anim.base.clone()?;
        g.pixels.as_ref()?;
        Some((g, anim.palette_offset))
    }

    /// A piece cut from the frame `frame` of `g` whole
    fn frame_debris(g: &Rc<GenericGraphic>, pal: u16, frame: i32) -> Option<Debris> {
        let ((rx, ry, rw, rh), _) = frame_rect(g, frame)?;
        let mut d = Debris::new(DebrisTexture::Sprite(g.clone(), pal));
        d.src = [rx as f32, ry as f32, rw as f32, rh as f32];
        Some(d)
    }

    /// `ElectroShot::CreateParticles()`: the swirl (6 pieces of `Particle`) and two additive sparks crackling off it
    pub fn create_electro_particles(&mut self, base: &ActorBase, current_step: f32, left: bool, powered_up: bool) {
        let Some((g, pal)) = self.particle_anim(base, 1) else { return };
        let (px, py) = (base.pos.x, base.pos.y);
        let depth = crate::level::MAIN_PLANE_Z as u16;
        let first = if powered_up { 2 } else { 0 };
        for i in 0..6 {
            let mut angle = current_step * 0.3 + i as f32 * 0.6;
            if left {
                angle = -angle;
            }
            let size = 8.0 + current_step * 0.2;
            let dist = 2.0 + current_step * 0.01;
            let frame = first + self.debris_rng.fast(0, 2) as i32;
            let Some(mut d) = Self::frame_debris(&g, pal, frame) else { continue };
            d.pos = (px + dist * angle.cos(), py + dist * angle.sin());
            d.depth = depth;
            d.size = (size, size);
            d.scale = 1.0;
            d.scale_speed = -0.1;
            d.alpha = 1.0;
            d.alpha_speed = -0.1;
            d.angle = angle;
            d.time = 60.0;
            self.create_debris(d);
        }
        for _ in 0..2 {
            let r = &mut self.debris_rng;
            let angle = r.fast_float_range(0.0, TWO_PI);
            let speed = r.fast_float_range(0.6, 2.4);
            let (dx, dy) = (angle.cos(), angle.sin());
            let dist = 3.0 + current_step * 0.01;
            let size = r.fast_float_range(2.0, 3.5);
            let alpha_speed = r.fast_float_range(-0.07, -0.04);
            let angle_speed = r.fast_float_range(-0.3, 0.3);
            let frame = first + r.fast(0, 2) as i32;
            let Some(mut d) = Self::frame_debris(&g, pal, frame) else { continue };
            d.pos = (px + dx * dist, py + dy * dist);
            d.depth = depth;
            d.size = (size, size);
            d.speed = (dx * speed, dy * speed);
            d.acceleration = (dx * -speed * 0.03, dy * -speed * 0.03);
            d.scale = 1.0;
            d.scale_speed = -0.03;
            d.alpha = 1.0;
            d.alpha_speed = alpha_speed;
            d.angle = angle;
            d.angle_speed = angle_speed;
            d.time = 24.0;
            d.flags = flags::ADDITIVE;
            self.create_debris(d);
        }
    }

    /// `Thunderbolt::CreateSparks()` past its chance (drawn from the game's generator by the caller): a spark
    /// leaves a random point of the beam sideways and bounces off the tiles
    pub fn create_bolt_spark(&mut self, base: &ActorBase, far: (f32, f32)) {
        let Some((g, pal)) = self.particle_anim(base, 2) else { return };
        let (pos_x, pos_y) = (base.pos.x, base.pos.y);
        let (bx, by) = (far.0 - pos_x, far.1 - pos_y);
        let len = (bx * bx + by * by).sqrt();
        if len < 1.0 {
            return;
        }
        let (dx, dy) = (bx / len, by / len);
        let r = &mut self.debris_rng;
        let (perp_x, perp_y) = if r.next_bool() { (-dy, dx) } else { (dy, -dx) };
        let a = r.fast_float_range(2.4, 9.6);
        let b = r.fast_float_range(-1.8, 3.0);
        let (sx, mut sy) = (perp_x * a + dx * b, perp_y * a + dy * b);
        if sy < 0.0 {
            sy *= 0.3;
        }
        let size = r.fast_float_range(1.5, 3.0);
        let along = len * r.fast_float_range(0.05, 0.8);
        let side = r.fast_float_range(0.0, 3.0);
        let (x, y) = (pos_x + dx * along + perp_x * side, pos_y + dy * along + perp_y * side);
        if !self.is_tile_point_empty(x as i32, y as i32, false) {
            return;
        }
        let r = &mut self.debris_rng;
        let alpha_speed = r.fast_float_range(-0.018, -0.010);
        let angle_speed = r.fast_float_range(-0.2, 0.2);
        let frame = 2 + r.fast(0, 2) as i32;
        let Some(mut d) = Self::frame_debris(&g, pal, frame) else { return };
        d.pos = (x, y);
        d.depth = crate::level::MAIN_PLANE_Z as u16;
        d.size = (size, size);
        d.speed = (sx, sy);
        d.acceleration = (0.0, 0.2);
        d.elasticity = 0.4;
        d.scale = 1.0;
        d.scale_speed = -0.004;
        d.alpha = 1.0;
        d.alpha_speed = alpha_speed;
        d.angle = sy.atan2(sx);
        d.angle_speed = angle_speed;
        d.time = 70.0;
        d.flags = flags::BOUNCE | flags::ADDITIVE;
        self.create_debris(d);
    }

    /// `FreezerShot::OnUpdate()`'s frost: one texel of the shot's frame near its middle, falling and melting on the
    /// first tile it meets (above the water only)
    pub fn create_freezer_particle(&mut self, base: &ActorBase, gravity: f32) {
        if self.particles == quality::OFF {
            return;
        }
        let Some(anim) = base.metadata.as_ref().and_then(|m| base.current_animation.map(|i| &m.animations[i])) else { return };
        let Some(g) = anim.base.clone() else { return };
        if g.pixels.is_none() {
            return;
        }
        let pal = anim.palette_offset;
        let Some(((rx, ry, rw, rh), _)) = frame_rect(&g, base.renderer.current_frame) else { return };
        let r = &mut self.debris_rng;
        let dx = r.fast_float_range(-8.0, 8.0);
        let dy = r.fast_float_range(-3.0, 3.0);
        let mut d = Debris::new(DebrisTexture::Sprite(g, pal));
        d.pos = (base.pos.x + dx, base.pos.y + dy);
        d.depth = crate::level::MAIN_PLANE_Z as u16;
        d.size = (1.0, 1.0);
        d.acceleration = (0.0, gravity);
        d.scale = 1.2;
        d.alpha = 1.0;
        d.time = 300.0;
        d.src = [rx as f32 + rw as f32 * 0.5 + dx, ry as f32 + rh as f32 * 0.5 + dy, 1.0, 1.0];
        d.flags = flags::DISAPPEAR;
        self.create_debris(d);
    }

    /// `AmbientBubbles::SpawnBubbles()`: `count` bubbles rising from `base`, each a random frame of its animation
    pub fn create_bubbles(&mut self, base: &ActorBase, count: i32) {
        let Some(m) = base.metadata.as_ref() else { return };
        // `AnimState::Default`
        let Some(anim) = m.animations.iter().find(|a| a.state == 0) else { return };
        let Some(g) = anim.base.clone() else { return };
        if self.particles == quality::OFF || g.pixels.is_none() {
            return;
        }
        let (fo, fc, pal) = (anim.frame_offset, anim.frame_count, anim.palette_offset);
        for _ in 0..count {
            let r = &mut self.debris_rng;
            let scale = r.next_float_range(0.3, 1.0);
            let speed_x = r.next_float_range(-0.5, 0.5) * scale;
            let speed_y = r.next_float_range(-3.0, -2.0) * scale;
            let accel = r.next_float_range(-0.008, -0.001) * scale;
            let frame = fo + r.next_range(0, fc.max(0) as u32) as i32;
            let Some(((rx, ry, rw, rh), (ox, oy))) = frame_rect(&g, frame) else { continue };
            let (fw, fh) = g.frame_dimensions;
            let mut d = Debris::new(DebrisTexture::Sprite(g.clone(), pal));
            d.pos = (base.pos.x, base.pos.y);
            d.depth = crate::level::MAIN_PLANE_Z as u16;
            d.size = (rw as f32, rh as f32);
            d.frame_offset = (ox as f32 + (rw - fw) as f32 * 0.5, oy as f32 + (rh - fh) as f32 * 0.5);
            d.speed = (speed_x, speed_y);
            d.acceleration = (0.0, accel);
            d.scale = scale;
            d.alpha = 0.9;
            d.alpha_speed = -0.009;
            d.time = 110.0;
            d.src = [rx as f32, ry as f32, rw as f32, rh as f32];
            self.create_debris(d);
        }
    }
}

impl crate::level::Level {
    /// `LevelHandler::ProcessWeather()` around the view `zone` (x, y, w, h): snow or rain (the flowers and the
    /// leaves are snow too, as in the C++), none with the particles off. The game calls it before each update,
    /// as the C++ does; the headless tools never do.
    pub fn process_weather(&mut self, zone: (f32, f32, f32, f32), time_mult: f32) {
        const OUTDOORS_ONLY: u8 = 0x80;
        const RAIN: u8 = 3;
        let (ty, intensity) = self.weather;
        let q = self.tile_map.particles;
        if ty == 0 || q == quality::OFF {
            return;
        }
        let effective = if q == quality::LOW { intensity as f32 * 0.5 } else { intensity as f32 };
        let count = ((effective * time_mult) as i32).max(1);
        let is_rain = ty & !OUTDOORS_ONLY == RAIN;
        let Some(m) = self.request_metadata("Common/Scenery") else { return };
        let state = if is_rain { 1 } else { 0 };
        let Some(anim) = m.animations.iter().find(|a| a.state == state) else { return };
        let Some(g) = anim.base.clone() else { return };
        if g.pixels.is_none() {
            return;
        }
        let (fo, fc, pal) = (anim.frame_offset, anim.frame_count, anim.palette_offset);
        let (zx, zy, zw, zh) = zone;
        let tm = &mut self.tile_map;
        for _ in 0..count {
            let r = &mut tm.debris_rng;
            let flags = if ty & OUTDOORS_ONLY != 0 {
                flags::DISAPPEAR
            } else if r.fast_float() > 0.7 {
                0
            } else {
                flags::DISAPPEAR
            };
            let x = zx + r.fast_float_range(-zw, zw * 2.0);
            let y = zy + r.next_float_range(-zh, zh * 2.0);
            let scale = r.fast_float_range(0.4, 1.1);
            let frame = fo + r.next_range(0, fc.max(0) as u32) as i32;
            let Some(((rx, ry, rw, rh), (ox, oy))) = frame_rect(&g, frame) else { continue };
            let (fw, fh) = g.frame_dimensions;
            let mut d = Debris::new(DebrisTexture::Sprite(g.clone(), pal));
            d.pos = (x, y);
            d.depth = (crate::level::MAIN_PLANE_Z - 100) as u16 + (200.0 * scale) as u16;
            d.size = (rw as f32, rh as f32);
            d.frame_offset = (ox as f32 + (rw - fw) as f32 * 0.5, oy as f32 + (rh - fh) as f32 * 0.5);
            if is_rain {
                let sx = r.fast_float_range(2.2, 2.7) * scale;
                let sy = r.fast_float_range(7.6, 8.6) * scale;
                d.speed = (sx, sy);
                d.angle = sy.atan2(sx);
            } else {
                let sx = r.fast_float_range(-1.6, -1.2) * scale;
                let sy = r.fast_float_range(3.0, 4.0) * scale;
                let accel = r.fast_float_range(-0.008, 0.008) * scale;
                d.speed = (sx, sy);
                d.acceleration = (accel, -accel.abs());
                d.angle = r.fast_float_range(0.0, TWO_PI);
                d.angle_speed = sx * 0.02;
            }
            d.scale = scale;
            d.alpha = 1.0;
            d.time = 180.0;
            d.src = [rx as f32, ry as f32, rw as f32, rh as f32];
            d.flags = flags;
            tm.create_debris(d);
        }
    }
}
