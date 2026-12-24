//! `jjParticles[]` (Extended): JJ2's pool of small effects, moved by the rules measured in the real JJ2+ (6.6d). They
//! are only looks, so their chances come from a generator of their own and never from the game's.

use super::draw::{Draw, Shape};

pub const COUNT: usize = 1024;

/// `PARTICLE::Type`
pub mod ty {
    pub const PIXEL: u8 = 1;
    pub const FIRE: u8 = 2;
    pub const SMOKE: u8 = 3;
    pub const ICETRAIL: u8 = 4;
    pub const SPARK: u8 = 5;
    pub const STRING: u8 = 6;
    pub const SNOW: u8 = 7;
    pub const RAIN: u8 = 8;
    pub const FLOWER: u8 = 9;
    pub const LEAF: u8 = 10;
    pub const STAR: u8 = 11;
    pub const TILE: u8 = 64;
    /// a fragment of collapsing scenery
    pub const TILE_COLLAPSE: u8 = 65;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub xs: f32,
    pub ys: f32,
    pub ty: u8,
    pub active: bool,
    /// what the kinds keep, as the structures of the scripts have it (`jjPARTICLEFIRE`...)
    pub d: [u8; 9],
}

pub struct Particles {
    pub all: Vec<Particle>,
    seed: u32,
}

impl Default for Particles {
    fn default() -> Self {
        Particles { all: Vec::new(), seed: 0x2545_f491 }
    }
}

impl Particles {
    pub fn next(&mut self) -> u32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed >> 8
    }

    /// 0 to 1
    fn chance(&mut self) -> f32 {
        (self.next() & 0xffff) as f32 / 65536.0
    }

    pub fn get(&mut self, i: i64) -> Option<&mut Particle> {
        if self.all.is_empty() {
            self.all.resize(COUNT, Particle::default());
        }
        self.all.get_mut(usize::try_from(i).ok()?)
    }

    /// `jjAddParticle(type)`: its number, if there is room
    pub fn add(&mut self, kind: u8, rain: u32) -> Option<usize> {
        self.get(0);
        let i = self.all.iter().position(|p| p.ty == 0)?;
        let mut p = Particle { ty: kind, active: true, ..Particle::default() };
        match kind {
            ty::FIRE => p.d[..4].copy_from_slice(&[3, 40, 48, 1]),
            ty::SMOKE => p.d[1] = 71,
            ty::ICETRAIL => p.d[1..4].copy_from_slice(&[32, 40, 1]),
            ty::SPARK => p.d[1..4].copy_from_slice(&[40, 46, 1]),
            ty::RAIN => {
                p.ys = 6.0;
                p.d[1..3].copy_from_slice(&(rain as u16).to_le_bytes());
            }
            ty::FLOWER => {
                p.ys = 0.5;
                p.d[..5].copy_from_slice(&[64, 16, 0, 0, 5]);
            }
            ty::LEAF => {
                p.ys = 1.0;
                p.d[3] = 2;
            }
            ty::STAR => p.d[..2].copy_from_slice(&[16, 40]),
            _ => {}
        }
        self.all[i] = p;
        Some(i)
    }

    /// `jjAddParticleTileExplosion()`: the four quarters of a tile
    pub fn tile_explosion(&mut self, x: u16, y: u16, tile: u16, collapse: bool) {
        for q in 0..4u8 {
            let Some(i) = self.add(if collapse { ty::TILE_COLLAPSE } else { ty::TILE }, 0) else { return };
            let (xs, ys) = (self.chance(), self.chance());
            let p = &mut self.all[i];
            p.x = x as f32 * 32.0 + (q & 1) as f32 * 16.0;
            p.y = y as f32 * 32.0 + (q >> 1) as f32 * 16.0;
            p.xs = if collapse { xs * 0.125 } else if q & 1 == 0 { -xs } else { xs };
            p.ys = ys;
            p.d[0] = q;
            p.d[1..3].copy_from_slice(&tile.to_le_bytes());
        }
    }

    /// `jjAddParticlePixelExplosion()`: a sixteenth of the frame's pixels, or as many flames
    pub fn pixel_explosion(&mut self, (x, y): (f32, f32), (w, h): (i32, i32), px: &[u8], spot: (i32, i32), direction: i32, mode: i32) {
        if w <= 0 || h <= 0 || px.len() < (w * h) as usize {
            return;
        }
        let at = |x: i32, y: i32| if x < w && y < h { px[(y * w + x) as usize] } else { 0 };
        for _ in 0..(w * h) >> 4 {
            let (u, v) = (self.next() as i32 % w, self.next() as i32 % h);
            let color = at(u, v);
            if color == 0 {
                continue;
            }
            let fire = mode != 0 && mode != 2;
            let Some(i) = self.add(if fire { ty::FIRE } else { ty::PIXEL }, 0) else { return };
            let (a, b, size) = (self.chance(), self.chance(), self.next());
            let p = &mut self.all[i];
            p.x = x + if direction < 0 { -(spot.0 + u) } else { spot.0 + u } as f32;
            p.y = y + (spot.1 + v) as f32;
            if fire {
                p.ys = b * 0.5;
                p.d[0] = (size & 3) as u8;
                if mode >= 14 {
                    p.d[1] = mode as u8;
                    p.d[2] = (mode as u8).wrapping_add(8);
                }
                // one flame in eight smokes
                let (x, y) = (p.x, p.y);
                if self.next() & 7 == 0 {
                    let Some(i) = self.add(ty::SMOKE, 0) else { return };
                    (self.all[i].x, self.all[i].y) = (x, y);
                }
            } else {
                let k = if mode == 2 { 2.0 } else { 1.0 };
                (p.xs, p.ys) = ((a * 2.0 - 1.0) * k, -(1.0 + b * 2.0) * k);
                p.d[0] = (size % 3) as u8;
                p.d[1..5].copy_from_slice(&[color, at(u + 1, v), at(u, v + 1), at(u + 1, v + 1)]);
            }
        }
    }

    /// One tick. `masked`: whether a pixel is solid; `view`: the camera's corner and the view's size
    pub fn step(&mut self, masked: &dyn Fn(i32, i32) -> bool, view: (f32, f32, f32, f32)) {
        for i in 0..self.all.len() {
            let mut p = self.all[i];
            if p.ty == 0 {
                continue;
            }
            p.active = false;
            let mut gone = false;
            // a color that moves on every now and then, until it reaches the last one
            let fade = |s: &mut Self, p: &mut Particle, at: usize, mask: u32| {
                if s.next() & mask == 0 {
                    p.d[at] = p.d[at].wrapping_add(p.d[at + 2]);
                }
                p.d[at] == p.d[at + 1]
            };
            match p.ty {
                ty::PIXEL => {
                    p.xs = if p.xs > 0.0 { (p.xs - 1.0 / 256.0).max(0.0) } else { (p.xs + 1.0 / 256.0).min(0.0) };
                    p.x += p.xs;
                    if masked(p.x as i32, p.y as i32) {
                        p.x -= p.xs;
                        p.xs *= -0.875;
                    }
                    p.y += p.ys;
                    p.ys += 1.0 / 16.0;
                    if masked(p.x as i32, p.y as i32) {
                        gone = p.ys.abs() < 0.5;
                        p.ys *= -0.5;
                        p.y += p.ys;
                    }
                }
                ty::FIRE | ty::ICETRAIL | ty::SPARK => {
                    p.ys += if p.ty == ty::ICETRAIL { 1.0 / 32.0 } else { 1.0 / 64.0 };
                    p.x += p.xs;
                    p.y += p.ys;
                    let mask = if p.ty == ty::SPARK { 3 } else { 7 };
                    gone = fade(self, &mut p, 1, mask);
                }
                ty::SMOKE => {
                    p.x += p.xs + self.chance() * 2.0 - 1.0;
                    p.y += p.ys - self.chance();
                    if self.next() & 15 == 0 {
                        p.d[1] = p.d[1].wrapping_sub(1);
                    }
                    gone = p.d[1] <= 64;
                }
                ty::STRING => {
                    p.x += p.xs;
                    p.y += p.ys;
                    p.xs *= 1.0625;
                    p.ys *= 1.0625;
                }
                // (without their weather they are gone at once)
                ty::SNOW | ty::LEAF => {
                    p.x += p.xs;
                    p.y += p.ys;
                    p.d[8] = p.d[8].wrapping_add(1);
                    gone = p.d[8] >= 2;
                }
                ty::RAIN => {
                    p.x += p.xs;
                    p.y += p.ys;
                    p.d[0] = (p.d[0] + 1) & 7;
                }
                ty::FLOWER => {
                    p.x += p.xs;
                    p.y += p.ys;
                    p.d[2] = p.d[2].wrapping_add(p.d[3]);
                    p.d[0] = p.d[0].wrapping_sub(1);
                    gone = p.d[0] == 0;
                }
                ty::STAR => {
                    p.ys += 1.0 / 64.0;
                    p.x += p.xs;
                    p.y += p.ys;
                    p.d[2] = p.d[2].wrapping_add(p.d[3]);
                    if p.d[6] > 0 {
                        p.d[5] = p.d[5].wrapping_add(1);
                        if p.d[5] >= p.d[6] {
                            p.d[5] = 0;
                            p.d[1] = p.d[1].wrapping_add(1);
                        }
                    }
                    if self.next() & 3 == 0 {
                        p.d[0] = p.d[0].wrapping_sub(1);
                    }
                    gone = p.d[0] == 0;
                }
                _ => {
                    p.x += p.xs;
                    p.y += p.ys;
                    p.ys += 1.0 / 16.0;
                }
            }
            let (l, t) = (p.x - view.0, p.y - view.1);
            if gone || !(l > -64.0 && t > -64.0 && l < view.2 + 64.0 && t < view.3 + 64.0) {
                p = Particle::default();
            }
            self.all[i] = p;
        }
    }

    /// The simple ones as rectangles, tiles and sprites: `each` gets them; texts and rain are the caller's
    pub fn draw(&self, each: &mut dyn FnMut(Draw)) {
        let mut put = |x: f32, y: f32, shape: Shape| each(Draw { x, y, shape, mode: 0, param: 0, layer: 4, layer_xy: 4, map: None });
        for p in self.all.iter().filter(|p| p.ty != 0) {
            let (x, y) = (p.x.floor(), p.y.floor());
            let mut rect = |dx: i32, dy: i32, w: i32, h: i32, color: u8| put(x + dx as f32, y + dy as f32, Shape::Rect { w, h, color });
            match p.ty {
                ty::PIXEL => match p.d[0] {
                    1 => (0..4).filter(|&k| p.d[1 + k] != 0).for_each(|k| rect((k & 1) as i32, (k >> 1) as i32, 1, 1, p.d[1 + k])),
                    2 => [(0, 0), (1, 0), (2, 0), (0, 1)].iter().enumerate().filter(|&(k, _)| p.d[1 + k] != 0).for_each(|(k, &(u, v))| rect(u, v, 1, 1, p.d[1 + k])),
                    _ => rect(0, 0, 1, 1, p.d[1]),
                },
                ty::FIRE => match p.d[0] {
                    0 => rect(0, 0, 1, 1, p.d[1]),
                    3 => {
                        rect(0, 0, 3, 3, p.d[1]);
                        rect(-1, 1, 5, 1, p.d[1]);
                    }
                    _ => rect(0, 0, 2, 2, p.d[1]),
                },
                ty::SMOKE => rect(0, 0, 2, 1, p.d[1]),
                ty::ICETRAIL | ty::SPARK => rect(0, 0, 1, 1, p.d[1]),
                ty::STAR => star(p.d[0] as f32 * 0.5, p.d[2], &mut |v, u, w| rect(u, v, w, 1, p.d[1])),
                ty::FLOWER => {
                    let length = (p.d[0] as f32 / 8.0).ceil();
                    let n = p.d[4].max(1) as i32;
                    for k in 0..n {
                        // (three petals have one down, five one up)
                        let a = (p.d[2] as f32 / 256.0 + k as f32 / n as f32 + if n == 3 { 0.5 } else { 0.0 }) * std::f32::consts::TAU;
                        let mut r = 1.0;
                        while r <= length {
                            let color = p.d[1].wrapping_add(if r * 2.0 > length { 4 } else { 0 });
                            rect((a.sin() * r).round() as i32, (-a.cos() * r).round() as i32, if length > 6.0 { 2 } else { 1 }, 1, color);
                            r += 1.0;
                        }
                    }
                }
                ty::TILE | ty::TILE_COLLAPSE => put(x, y, Shape::Tile { tile: u16::from_le_bytes([p.d[1], p.d[2]]), quadrant: p.d[0] & 3 }),
                _ => {}
            }
        }
    }
}

/// A filled star with five points, row by row (row, first column, width)
fn star(radius: f32, angle: u8, row: &mut dyn FnMut(i32, i32, i32)) {
    let corner = |k: i32| {
        let a = (angle as f32 / 256.0 + k as f32 / 10.0) * std::f32::consts::TAU;
        let r = if k % 2 == 0 { radius } else { radius * 0.45 };
        (a.sin() * r, -a.cos() * r)
    };
    let r = radius.ceil() as i32;
    for y in -r..=r {
        // where the row's middle crosses the outline
        let at = y as f32 + 0.25;
        let mut cuts = [0.0f32; 10];
        let mut n = 0;
        for k in 0..10 {
            let ((x0, y0), (x1, y1)) = (corner(k), corner(k + 1));
            if (y0 <= at) != (y1 <= at) {
                cuts[n] = x0 + (at - y0) / (y1 - y0) * (x1 - x0);
                n += 1;
            }
        }
        cuts[..n].sort_by(|a, b| a.total_cmp(b));
        for c in cuts[..n].chunks_exact(2) {
            let (l, r) = (c[0].round() as i32, c[1].round() as i32);
            if r >= l {
                row(y, l, r - l + 1);
            }
        }
    }
}
