//! The level's lighting and water over the drawn scene, on the CPU: the C++ game's shader path
//! (`LightingRenderer` + `LightingFs.inc`, the `Downsample` and `Blur` passes of `PlayerViewport`, and the
//! `Combine` / `CombineWithWater` fragment shaders) at the desktop defaults (a full-resolution lighting buffer,
//! high water quality).
//!
//! - The lighting buffer starts at the ambient level in R and 0 in G; every light (`OnEmitLights()`,
//!   [`jazz2_core::actors::Actor::emit_lights`]) adds `strength * intensity` to R and `strength * brightness`
//!   to G, `strength` being 1 to the near radius and then `((1 - dist) / (1 - near))^3` to the far one. The
//!   buffer is RG8, so both end clamped to [0, 1].
//! - With blur effects on, the scene is downsampled to half size, blurred (9-tap Gaussian as 5 linear taps,
//!   horizontally then vertically), downsampled again to a quarter and blurred again. Off, the blur textures
//!   are unbound and sample as black. Only the blurs' grayscale is ever used, and the gray of a blur is the
//!   blur of the gray, so the chain runs on one channel.
//! - Each pixel is lit (`main * (1 + g) + max(g - 0.7, 0)`), mixed toward the grayscale of the two blurs as
//!   the light falls off (`(1 - r) / sqrt(max(ambient, 0.35))`) and then toward the ambient colour by `1 - r`.
//! - Below the water line (`CombineWithWater`): waves along the surface, a noise-texture shimmer and a sine
//!   sway, chromatic aberration and the water tint, light rays (simplex noise, tabulated a frame at a time),
//!   the reflection band under the surface and the highlight on it; deep water (the line in the view's top
//!   40%) darkens what is above it.
//!
//! The shaders' sin-based hash (the lighting lookup's jitter) is an integer hash here, and the noise texture
//! comes from its own generator: both are drawing only. The rows are shared out between threads.

use jazz2_core::actors::LightEmitter;

static BLUR_EFFECTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// `PreferencesCache::BlurEffects` (on by default, as on desktop)
pub fn set_blur_effects(on: bool) {
    BLUR_EFFECTS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn blur_effects() -> bool {
    BLUR_EFFECTS.load(std::sync::atomic::Ordering::Relaxed)
}

const NOISE_SIZE: usize = 64;
/// The light rays' noise table: entries per unit of its input
const RAYS_STEPS: f32 = 512.0;

/// What the combine needs besides the frame
pub struct Combine<'a> {
    /// The camera's middle (`_cameraPos`)
    pub camera: (f32, f32),
    pub lights: &'a [LightEmitter],
    /// `_ambientLight`: the colour (XYZ) and the level (W)
    pub ambient: [f32; 4],
    /// `_waterLevel` in world pixels
    pub water_level: f32,
    /// `_elapsedFrames`
    pub elapsed_frames: f32,
    /// `PreferencesCache::BlurEffects`
    pub blur: bool,
    /// `uWaterColorTop`/`uWaterColorBottom`: the water colour at its surface and at the bottom of the view
    pub water_colors: ([f32; 3], [f32; 3]),
    /// Whether the lighting applies above the water (not with JJ2+'s NONE and LAGUNICUS water lighting)
    pub lit_above_water: bool,
    /// Extended: colours (0x00BBGGRR) left as drawn: no darkness, no water tint (`Level::glow_entries`,
    /// JJ1's glow in the dark)
    pub glow: &'a [u32],
}

/// A one-channel float image (a render target's gray), sampled with clamp-to-edge
#[derive(Default)]
struct Gray {
    w: usize,
    h: usize,
    px: Vec<f32>,
}

impl Gray {
    fn resize(&mut self, w: usize, h: usize) {
        self.w = w.max(1);
        self.h = h.max(1);
        self.px.clear();
        self.px.resize(self.w * self.h, 0.0);
    }

    /// `texture()` with linear filtering at a UV
    fn linear(&self, u: f32, v: f32) -> f32 {
        let (x0, x1, fx) = taps(u * self.w as f32 - 0.5, self.w);
        let (y0, y1, fy) = taps(v * self.h as f32 - 0.5, self.h);
        let (r0, r1) = (y0 * self.w, y1 * self.w);
        mix(mix(self.px[r0 + x0], self.px[r0 + x1], fx), mix(self.px[r1 + x0], self.px[r1 + x1], fx), fy)
    }
}

/// Linear filtering along one axis of `n` texels: the two texels (clamped) and the weight of the second
fn taps(pos: f32, n: usize) -> (usize, usize, f32) {
    let p0 = pos.floor();
    let last = n as i32 - 1;
    let i0 = (p0 as i32).clamp(0, last) as usize;
    let i1 = (p0 as i32 + 1).clamp(0, last) as usize;
    (i0, i1, pos - p0)
}

/// Linear-filtering taps of every pixel of a `dst`-long axis over a `src`-long one, the centres lined up
fn axis_taps(dst: usize, src: usize) -> Vec<(usize, usize, f32)> {
    let scale = src as f32 / dst as f32;
    (0..dst).map(|d| taps((d as f32 + 0.5) * scale - 0.5, src)).collect()
}

/// The render targets, kept from frame to frame
#[derive(Default)]
pub struct Lighting {
    /// R and G of the lighting buffer
    light: Vec<[f32; 2]>,
    /// The scene before the combine (the water samples around each pixel)
    src: Vec<u32>,
    down: Gray,
    half_a: Gray,
    half_b: Gray,
    quarter_a: Gray,
    quarter_b: Gray,
    /// `GetNoiseTexture()`: 64x64 random texels (RG used)
    noise: Vec<[f32; 2]>,
    /// The light rays' noise over this frame's range of inputs
    rays: Vec<f32>,
}

fn ch(c: u32, k: u32) -> f32 {
    ((c >> (8 * k)) & 0xff) as f32 * (1.0 / 255.0)
}

fn to_u(v: f32) -> u32 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn luma(c: u32) -> f32 {
    ch(c, 0) * 0.299 + ch(c, 1) * 0.587 + ch(c, 2) * 0.114
}

/// The shaders' `hash2D()` stand-in: two values in [-1, 1] from a pixel and a frame
fn hash2(x: u32, y: u32, frame: u32) -> (f32, f32) {
    let mut h = x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ frame.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    let a = (h & 0xffff) as f32 * (1.0 / 65535.0);
    let b = (h >> 16) as f32 * (1.0 / 65535.0);
    (a * 2.0 - 1.0, b * 2.0 - 1.0)
}

/// `wave(x, time)`: the surface's offset in view heights
fn wave(x: f32, time: f32) -> f32 {
    let o = ((x - time) * 60.0).cos() * 0.004
        + ((x - 2.0 * time) * 20.0).cos() * 0.008
        + ((x + 2.0 * time) * 35.0).sin() * 0.01
        + ((x + 4.0 * time) * 70.0).cos() * 0.001;
    o * 0.4
}

/// `snoise(v)`: 2D simplex noise (Ashima Arts), as the shader has it
fn snoise(v: (f32, f32)) -> f32 {
    const C: [f32; 4] = [0.211_324_87, 0.366_025_4, -0.577_350_26, 0.024_390_243];
    let m289 = |x: f32| x - (x / 289.0).floor() * 289.0;
    let permute = |x: f32| m289(((x * 34.0) + 1.0) * x);
    let d = (v.0 + v.1) * C[1];
    let (mut ix, mut iy) = ((v.0 + d).floor(), (v.1 + d).floor());
    let d2 = (ix + iy) * C[0];
    let x0 = (v.0 - ix + d2, v.1 - iy + d2);
    let i1 = if x0.0 > x0.1 { (1.0, 0.0) } else { (0.0, 1.0) };
    let x12 = [x0.0 + C[0] - i1.0, x0.1 + C[0] - i1.1, x0.0 + C[2], x0.1 + C[2]];
    ix = m289(ix);
    iy = m289(iy);
    let p = [
        permute(permute(iy) + ix),
        permute(permute(iy + i1.1) + ix + i1.0),
        permute(permute(iy + 1.0) + ix + 1.0),
    ];
    let mut m = [
        (0.5 - (x0.0 * x0.0 + x0.1 * x0.1)).max(0.0),
        (0.5 - (x12[0] * x12[0] + x12[1] * x12[1])).max(0.0),
        (0.5 - (x12[2] * x12[2] + x12[3] * x12[3])).max(0.0),
    ];
    for v in &mut m {
        *v = *v * *v;
        *v = *v * *v;
    }
    let pts = [(x0.0, x0.1), (x12[0], x12[1]), (x12[2], x12[3])];
    let mut sum = 0.0;
    for k in 0..3 {
        let f = p[k] * C[3];
        let x = 2.0 * (f - f.floor()) - 1.0;
        let h = x.abs() - 0.5;
        let a0 = x - (x + 0.5).floor();
        let mk = m[k] * (1.792_842_9 - 0.853_734_7 * (a0 * a0 + h * h));
        sum += mk * (a0 * pts[k].0 + h * pts[k].1);
    }
    130.0 * sum
}

/// `Blur.shader`'s taps: offsets in target pixels and weights
const BLUR_TAPS: [(f32, f32); 5] = [
    (0.0, 0.227_027_03),
    (1.384_615_4, 0.316_216_22),
    (-1.384_615_4, 0.316_216_22),
    (3.230_769_3, 0.070_270_27),
    (-3.230_769_3, 0.070_270_27),
];

/// A horizontal `Blur` pass into `dst` (`w` by `h`) from `src` of any size
fn blur_h(src: &Gray, dst: &mut Gray, w: usize, h: usize) {
    dst.resize(w, h);
    let scale = src.w as f32 / dst.w as f32;
    let rows = axis_taps(dst.h, src.h);
    // the taps of every column, as texel pairs and weights in the (vertically filtered) source row
    let cols: Vec<[(usize, usize, f32, f32); 5]> = (0..dst.w)
        .map(|x| {
            let c = (x as f32 + 0.5) * scale - 0.5;
            BLUR_TAPS.map(|(o, wgt)| {
                let (i0, i1, f) = taps(c + o * scale, src.w);
                (i0, i1, f, wgt)
            })
        })
        .collect();
    let mut row = vec![0.0f32; src.w];
    for (y, &(r0, r1, fy)) in rows.iter().enumerate() {
        let (a, b) = (&src.px[r0 * src.w..][..src.w], &src.px[r1 * src.w..][..src.w]);
        for ((d, &a), &b) in row.iter_mut().zip(a).zip(b) {
            *d = mix(a, b, fy);
        }
        let out = &mut dst.px[y * dst.w..][..dst.w];
        for (o, col) in out.iter_mut().zip(&cols) {
            *o = col.iter().map(|&(i0, i1, f, wgt)| mix(row[i0], row[i1], f) * wgt).sum();
        }
    }
}

/// A vertical `Blur` pass into `dst` from `src` of the same size
fn blur_v(src: &Gray, dst: &mut Gray) {
    let (w, h) = (src.w, src.h);
    dst.resize(w, h);
    for y in 0..h {
        let out = &mut dst.px[y * w..][..w];
        for &(o, wgt) in &BLUR_TAPS {
            let (r0, r1, f) = taps(y as f32 + o, h);
            let (a, b) = (&src.px[r0 * w..][..w], &src.px[r1 * w..][..w]);
            for ((d, &a), &b) in out.iter_mut().zip(a).zip(b) {
                *d += mix(a, b, f) * wgt;
            }
        }
    }
}

/// Everything a band of rows needs, made once a frame
struct Pass<'a> {
    c: &'a Combine<'a>,
    w: usize,
    h: usize,
    light: &'a [[f32; 2]],
    src: &'a [u32],
    noise: &'a [[f32; 2]],
    /// The two blurs, or none
    blur: Option<(&'a Gray, &'a Gray)>,
    /// Their linear taps at every column and row of the view (half, quarter)
    blur_cols: (Vec<(usize, usize, f32)>, Vec<(usize, usize, f32)>),
    blur_rows: (Vec<(usize, usize, f32)>, Vec<(usize, usize, f32)>),
    /// `uWaterLevel`, or none without water in the view
    level: Option<f32>,
    /// The first row the waves can reach
    water_top_row: usize,
    /// `wave()` at every column
    waves: Vec<f32>,
    /// The rays' noise input: its column part, its row part, and the table's start
    rays_cols: Vec<f32>,
    rays_rows: Vec<f32>,
    rays_min: f32,
    rays: &'a [f32],
    time: f32,
    frame_seed: u32,
    blur_divisor: f32,
}

impl Pass<'_> {
    /// The noise texture with linear filtering and wrapping (RG only)
    fn noise_at(&self, u: f32, v: f32) -> [f32; 2] {
        let n = NOISE_SIZE as f32;
        let (x, y) = (u * n - 0.5, v * n - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let wrap = |i: f32| (i as i64).rem_euclid(NOISE_SIZE as i64) as usize;
        let (xa, xb, ya, yb) = (wrap(x0), wrap(x0 + 1.0), wrap(y0), wrap(y0 + 1.0));
        let t = |x: usize, y: usize| self.noise[y * NOISE_SIZE + x];
        let mut o = [0.0; 2];
        for k in 0..2 {
            o[k] = mix(mix(t(xa, ya)[k], t(xb, ya)[k], fx), mix(t(xa, yb)[k], t(xb, yb)[k], fx), fy);
        }
        o
    }

    /// The scene before the combine with nearest filtering at a UV
    fn scene(&self, u: f32, v: f32) -> u32 {
        let x = ((u * self.w as f32) as i32).clamp(0, self.w as i32 - 1) as usize;
        let y = ((v * self.h as f32) as i32).clamp(0, self.h as i32 - 1) as usize;
        self.src[y * self.w + x]
    }

    /// The scene before the combine with linear filtering at a UV
    fn scene_linear(&self, u: f32, v: f32) -> [f32; 3] {
        let (x0, x1, fx) = taps(u * self.w as f32 - 0.5, self.w);
        let (y0, y1, fy) = taps(v * self.h as f32 - 0.5, self.h);
        let p = |x: usize, y: usize| self.src[y * self.w + x];
        let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
        [0, 1, 2].map(|k| mix(mix(ch(a, k), ch(b, k), fx), mix(ch(c, k), ch(d, k), fx), fy))
    }

    /// Rows `y0..` into `out` (whole rows)
    fn rows(&self, y0: usize, out: &mut [u32]) {
        let (w, h) = (self.w, self.h);
        let (wf, hf) = (w as f32, h as f32);
        let c = self.c;
        let [amb_r, amb_g, amb_b, _] = c.ambient;
        let amb = [amb_r, amb_g, amb_b];
        let world_center = (c.camera.0 / wf, c.camera.1 / hf);
        let afwidth = 0.707_106_77 / hf;
        let dis_shift = (self.time * 0.4) % 2.0;
        for (dy, out) in out.chunks_mut(w).enumerate() {
            let y = y0 + dy;
            let v_local = (y as f32 + 0.5) / hf;
            let water = self.level.filter(|_| y >= self.water_top_row);
            let sway = water.map_or(0.0, |_| 0.004 * (self.time * 16.0 + (v_local + world_center.1) * 20.0).sin());
            let rays_falloff = (1.0 - v_local * 1.4).max(0.0) * 0.6;
            // the water colour of this row: from the surface to the bottom of the view (JJ2+ jjSetWaterGradient)
            let water_color = self.level.map_or(c.water_colors.0, |level| {
                let t = ((v_local - level) / (1.0 - level).max(0.001)).clamp(0.0, 1.0);
                [0, 1, 2].map(|k| mix(c.water_colors.0[k], c.water_colors.1[k], t))
            });
            for (x, p) in out.iter_mut().enumerate() {
                if !c.glow.is_empty() && c.glow.contains(&(*p & 0x00ff_ffff)) {
                    continue;
                }
                let u_local = (x as f32 + 0.5) / wf;
                let mut uv = (u_local, v_local);
                let mut below = 0.0;
                let mut main = [ch(*p, 0), ch(*p, 1), ch(*p, 2)];
                if let Some(level) = water {
                    let world = (u_local + world_center.0, v_local + world_center.1);
                    let wave_h = self.waves[x];
                    below = smoothstep(wave_h - afwidth, wave_h + afwidth, v_local - level);
                    if below > 0.0 {
                        let dis = self.noise_at(world.0 * 0.1 + dis_shift, world.1 * 0.1 + dis_shift);
                        let dis = ((dis[0] - 0.5) * 0.01, (dis[1] - 0.5) * 0.01);
                        uv = ((u_local + (sway + dis.0) * below).clamp(0.0, 1.0), (v_local + dis.1 * below).clamp(0.0, 1.0));
                        let s = self.scene(uv.0, uv.1);
                        main = [ch(s, 0), ch(s, 1), ch(s, 2)];
                        let aberration = (u_local - 0.5).abs() * 0.012;
                        let tinted = [ch(self.scene(uv.0 - aberration, uv.1), 0), main[1], ch(self.scene(uv.0 + aberration, uv.1), 2)];
                        for k in 0..3 {
                            main[k] = mix(main[k], water_color[k] * (0.4 + 1.2 * tinted[k]), below * 0.5);
                        }
                        if rays_falloff > 0.0 {
                            let t = (self.rays_cols[x] + self.rays_rows[y] - self.rays_min) * RAYS_STEPS;
                            let i = (t as usize).min(self.rays.len() - 2);
                            let rays = mix(self.rays[i], self.rays[i + 1], t - i as f32);
                            let add = rays * below * rays_falloff;
                            for m in &mut main {
                                *m += add;
                            }
                        }
                    }
                    // the reflection band under the surface and the highlight on it
                    let top_dist = (v_local - level - wave_h).abs();
                    let near = 2.8 / hf;
                    let near_top = 1.0 - smoothstep(near - afwidth, near + afwidth, top_dist);
                    let very_near = (0.8 - 100.0 * wave_h) / hf;
                    let very_near_top = 1.0 - smoothstep(very_near - afwidth, very_near + afwidth, top_dist);
                    let fac = near_top * below * 0.6;
                    if fac > 0.0 {
                        let r = self.scene_linear(u_local, (level - v_local + level) * 0.97 - wave_h + 1.0 / hf);
                        for k in 0..3 {
                            main[k] = mix(main[k], r[k], fac);
                        }
                    }
                    for m in &mut main {
                        *m += 0.2 * very_near_top;
                    }
                }

                // the lighting buffer, at a jittered spot (`noiseTexCoords()`; nearest filtering)
                let (jx, jy) = hash2(x as u32, y as u32, self.frame_seed);
                let lx = (((uv.0 + jx * 1.4 / wf).clamp(0.0, 1.0) * wf) as usize).min(w - 1);
                let ly = (((uv.1 + jy * 1.4 / hf).clamp(0.0, 1.0) * hf) as usize).min(h - 1);
                let [lr, lg] = self.light[ly * w + lx];
                let gray = match self.blur {
                    None => 0.0,
                    Some((half, quarter)) if below > 0.0 => (half.linear(uv.0, uv.1) + quarter.linear(uv.0, uv.1)) * 0.5,
                    Some((half, quarter)) => {
                        let s = |g: &Gray, (x0, x1, fx): (usize, usize, f32), (y0, y1, fy): (usize, usize, f32)| {
                            let (r0, r1) = (y0 * g.w, y1 * g.w);
                            mix(mix(g.px[r0 + x0], g.px[r0 + x1], fx), mix(g.px[r1 + x0], g.px[r1 + x1], fx), fy)
                        };
                        (s(half, self.blur_cols.0[x], self.blur_rows.0[y]) + s(quarter, self.blur_cols.1[x], self.blur_rows.1[y])) * 0.5
                    }
                };
                let mut darkness = 1.0 - lr;
                if let Some(level) = self.level.filter(|&l| l < 0.4) {
                    darkness = (darkness + (1.0 - below) * (0.4 - level)).min(1.0);
                }
                let mut blur_t = ((1.0 - lr) / self.blur_divisor).clamp(0.0, 1.0);
                if self.level.is_some() && !c.lit_above_water {
                    let light_above = below;
                    darkness *= light_above;
                    blur_t *= light_above;
                }
                let core = (lg - 0.7).max(0.0);
                let mut o = 0xff00_0000u32;
                for k in 0..3 {
                    let lit = main[k] * (1.0 + lg) + core;
                    o |= to_u(mix(mix(lit, gray, blur_t), amb[k], darkness)) << (8 * k);
                }
                *p = o;
            }
        }
    }
}

impl Lighting {
    /// Lights and water over `frame` (`w` by `h`, `r | g << 8 | b << 16 | a << 24`)
    pub fn apply(&mut self, frame: &mut [u32], w: usize, h: usize, c: &Combine) {
        if w == 0 || h == 0 || frame.len() < w * h {
            return;
        }
        let frame = &mut frame[..w * h];
        let (wf, hf) = (w as f32, h as f32);
        // `uWaterLevel`: the line in view heights from the top
        let level = (c.water_level - c.camera.1 + hf * 0.5) / hf;
        let has_water = level < 1.0;
        let ambient_level = c.ambient[3];
        if !has_water && ambient_level >= 1.0 && c.lights.is_empty() {
            // fully lit with nothing to add: the combine leaves every pixel as it is
            return;
        }
        let time = c.elapsed_frames * 0.0018;

        self.splat(c, w, h);
        // fully lit, the blur's weight is 0 everywhere
        let blur = c.blur && ambient_level < 1.0;
        if blur {
            self.blur_chain(frame, w, h);
        }

        let world_center = (c.camera.0 / wf, c.camera.1 / hf);
        let mut waves = Vec::new();
        let (mut rays_cols, mut rays_rows, mut rays_min) = (Vec::new(), Vec::new(), 0.0);
        // the waves reach about 0.0093 view heights up: rows above them are plain `Combine`
        let water_top_row = if has_water { (((level - 0.0093) * hf).floor() - 2.0).max(0.0) as usize } else { h };
        if has_water {
            self.src.clear();
            self.src.extend_from_slice(frame);
            if self.noise.is_empty() {
                let mut s = 0x1234_5678u32;
                self.noise = (0..NOISE_SIZE * NOISE_SIZE)
                    .map(|_| {
                        s ^= s << 13;
                        s ^= s >> 17;
                        s ^= s << 5;
                        [(s & 0xff) as f32 / 255.0, ((s >> 8) & 0xff) as f32 / 255.0]
                    })
                    .collect();
            }
            waves = (0..w).map(|x| wave((x as f32 + 0.5) / wf + world_center.0, time)).collect();
            // the rays' input, `uvWorldCenter.x * 6 + uvLocal.x * 1.4 + uvWorldCenter.y * 0.5
            // + (1 - uvNormalized.x * 1.2 - uvNormalized.y) * -5`, split into its column and row parts
            rays_cols = (0..w)
                .map(|x| {
                    let u = (x as f32 + 0.5) / wf;
                    u * 1.4 + ((x as f32 + 0.5) % 720.0 / 720.0) * 6.0
                })
                .collect();
            let base = world_center.0 * 6.0 + world_center.1 * 0.5 - 5.0;
            rays_rows = (0..h).map(|y| base + ((y as f32 + 0.5) % 720.0 / 720.0) * 5.0).collect();
            let fold = |v: &[f32]| v.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
            let ((c0, c1), (r0, r1)) = (fold(&rays_cols), fold(&rays_rows));
            rays_min = c0 + r0;
            let n = ((c1 + r1 - rays_min) * RAYS_STEPS) as usize + 3;
            let t = time * 5.0 + world_center.1;
            self.rays.clear();
            self.rays.extend((0..n).map(|i| snoise((rays_min + i as f32 / RAYS_STEPS, t)) * 0.55 + 0.3));
        }

        let (half, quarter) = (&self.half_b, &self.quarter_b);
        let pass = Pass {
            c,
            w,
            h,
            light: &self.light,
            src: &self.src,
            noise: &self.noise,
            blur: if blur { Some((half, quarter)) } else { None },
            blur_cols: if blur { (axis_taps(w, half.w), axis_taps(w, quarter.w)) } else { Default::default() },
            blur_rows: if blur { (axis_taps(h, half.h), axis_taps(h, quarter.h)) } else { Default::default() },
            level: if has_water { Some(level) } else { None },
            water_top_row,
            waves,
            rays_cols,
            rays_rows,
            rays_min,
            rays: &self.rays,
            time,
            frame_seed: c.elapsed_frames as u32,
            blur_divisor: ambient_level.max(0.35).sqrt(),
        };
        let band = (h + THREADS - 1) / THREADS;
        std::thread::scope(|sc| {
            for (i, chunk) in frame.chunks_mut(band * w).enumerate() {
                let pass = &pass;
                sc.spawn(move || pass.rows(i * band, chunk));
            }
        });
    }

    /// `_downsamplePass` (the gray of each 2x2 block) and the four blur passes
    fn blur_chain(&mut self, frame: &[u32], w: usize, h: usize) {
        let (hw, hh) = ((w / 2).max(1), (h / 2).max(1));
        self.down.resize(hw, hh);
        for y in 0..hh {
            let (r0, r1) = ((2 * y).min(h - 1) * w, (2 * y + 1).min(h - 1) * w);
            for x in 0..hw {
                let (x0, x1) = ((2 * x).min(w - 1), (2 * x + 1).min(w - 1));
                self.down.px[y * hw + x] =
                    (luma(frame[r0 + x0]) + luma(frame[r0 + x1]) + luma(frame[r1 + x0]) + luma(frame[r1 + x1])) * 0.25;
            }
        }
        blur_h(&self.down, &mut self.half_a, hw, hh);
        blur_v(&self.half_a, &mut self.half_b);
        blur_h(&self.half_b, &mut self.quarter_a, (w / 4).max(1), (h / 4).max(1));
        blur_v(&self.quarter_a, &mut self.quarter_b);
    }

    /// The lighting buffer: the ambient level, then every light added (and the RG8 clamp), in bands of rows
    fn splat(&mut self, c: &Combine, w: usize, h: usize) {
        self.light.clear();
        self.light.resize(w * h, [c.ambient[3], 0.0]);
        let band = (h + THREADS - 1) / THREADS;
        std::thread::scope(|sc| {
            for (i, chunk) in self.light.chunks_mut(band * w).enumerate() {
                sc.spawn(move || splat_rows(c, w, h, i * band, chunk));
            }
        });
    }
}

/// The threads the combine shares its rows between
const THREADS: usize = 8;

/// Every light over rows `first..` of the lighting buffer (`out`, whole rows), then the clamp
fn splat_rows(c: &Combine, w: usize, h: usize, first: usize, out: &mut [[f32; 2]]) {
    let last = first + out.len() / w;
    let (cam_x, cam_y) = c.camera;
    let (half_w, half_h) = (w as f32 * 0.5, h as f32 * 0.5);
    for light in c.lights {
        let far = light.radius_far;
        if far <= 0.0 {
            continue;
        }
        let cx = light.pos.x - cam_x + half_w;
        let cy = light.pos.y - cam_y + half_h;
        let near = (light.radius_near / far).min(0.999);
        let inv_span = 1.0 / (1.0 - near);
        let y0 = ((cy - far).floor() as i32).max(first as i32);
        let y1 = ((cy + far).ceil() as i32).min(last as i32 - 1);
        let inv_far = 1.0 / far;
        for y in y0..=y1 {
            let dy = (y as f32 + 0.5 - cy) * inv_far;
            let span = 1.0 - dy * dy;
            if span < 0.0 {
                continue;
            }
            // only the columns inside the circle
            let half_chord = span.sqrt() * far;
            let x0 = ((cx - half_chord).floor() as i32).max(0);
            let x1 = ((cx + half_chord).ceil() as i32).min(w as i32 - 1);
            if x0 > x1 {
                continue;
            }
            let row = &mut out[(y as usize - first) * w..][x0 as usize..=x1 as usize];
            let dy2 = dy * dy;
            for (i, p) in row.iter_mut().enumerate() {
                let dx = ((x0 + i as i32) as f32 + 0.5 - cx) * inv_far;
                let dist = (dx * dx + dy2).sqrt();
                if dist > 1.0 {
                    continue;
                }
                // LightingFs.inc: lightBlend(clamp(1 - (dist - near) / (1 - near), 0, 1))
                let t = (1.0 - (dist - near) * inv_span).clamp(0.0, 1.0);
                let s = t * t * t;
                p[0] += s * light.intensity;
                p[1] += s * light.brightness;
            }
        }
    }
    for p in out {
        p[0] = p[0].clamp(0.0, 1.0);
        p[1] = p[1].clamp(0.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_in_the_dark() {
        // a dark level (ambient 0) with one light in the middle: lit there, black in the corners
        let (w, h) = (64, 64);
        let mut frame = vec![0xff80_8080u32; w * h];
        let lights = [LightEmitter::new(jazz2_core::actors::Vec2::new(100.0, 100.0), 1.0, 0.0, 10.0, 20.0)];
        let c = Combine {
            camera: (100.0, 100.0),
            lights: &lights,
            ambient: [0.0, 0.0, 0.0, 0.0],
            water_level: 10000.0,
            water_colors: ([0.4, 0.6, 0.8], [0.4, 0.6, 0.8]),
            lit_above_water: true,
            glow: &[],
            elapsed_frames: 0.0,
            blur: true,
        };
        Lighting::default().apply(&mut frame, w, h, &c);
        assert_eq!(frame[32 * w + 32], 0xff80_8080);
        assert_eq!(frame[0] & 0x00ff_ffff, 0);
    }

    #[test]
    fn fully_lit_is_untouched() {
        let (w, h) = (16, 16);
        let mut frame: Vec<u32> = (0..w * h).map(|i| 0xff00_0000 | (i as u32 * 977)).collect();
        let before = frame.clone();
        let c = Combine { camera: (0.0, 0.0), lights: &[], ambient: [0.0, 0.0, 0.0, 1.0], water_level: 1e6, elapsed_frames: 3.0, blur: true, water_colors: ([0.4, 0.6, 0.8], [0.4, 0.6, 0.8]), lit_above_water: true, glow: &[] };
        Lighting::default().apply(&mut frame, w, h, &c);
        assert_eq!(frame, before);
    }

    #[test]
    fn noise_is_bounded() {
        for i in 0..200 {
            let v = snoise((i as f32 * 0.37, i as f32 * -0.21));
            assert!(v.abs() <= 1.01, "{v}");
        }
    }

    /// The cost of a frame at the game's view size: `cargo test --release -p jazz2 -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn frame_cost() {
        let (w, h) = (720, 405);
        let lights: Vec<LightEmitter> = (0..40)
            .map(|i| LightEmitter::new(jazz2_core::actors::Vec2::new(i as f32 * 18.0, 200.0), 1.0, 0.3, 20.0, 80.0))
            .collect();
        let mut l = Lighting::default();
        for (name, water) in [("dark", 1e6), ("underwater", 0.0)] {
            let mut frame = vec![0xff40_8060u32; w * h];
            let c = Combine { camera: (360.0, 300.0), lights: &lights, ambient: [0.0, 0.0, 0.0, 0.4], water_level: water, elapsed_frames: 100.0, blur: true, water_colors: ([0.4, 0.6, 0.8], [0.4, 0.6, 0.8]), lit_above_water: true, glow: &[] };
            let t = std::time::Instant::now();
            for _ in 0..20 {
                l.apply(&mut frame, w, h, &c);
            }
            eprintln!("{name}: {:.2} ms a frame", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
        }
    }
}
