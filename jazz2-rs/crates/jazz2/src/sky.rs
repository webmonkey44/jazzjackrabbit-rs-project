//! The warped textured background (`TexturedBackground.shader`, `TexturedBackgroundCircle.shader`), drawn in
//! software: the menu's and a level's sky layer

static DITHERING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// `PreferencesCache::BackgroundDithering` (on by default, as on desktop), for the levels' sky
pub fn set_dithering(on: bool) {
    DITHERING.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn dithering() -> bool {
    DITHERING.load(std::sync::atomic::Ordering::Relaxed)
}

/// `hash2D()`
fn hash2d(x: f32, y: f32) -> (f32, f32) {
    let h = x * 12.9898 + y * 78.233;
    let h2 = x * 37.271 + y * 377.632;
    let fr = |v: f32| v - v.floor();
    (-1.0 + 2.0 * fr(h.sin() * 43758.547), -1.0 + 2.0 * fr(h2.sin() * 43758.547))
}

/// `addStarField()`
pub fn star_field(px: f32, py: f32, threshold: f32) -> f32 {
    let (nx, ny) = (px.floor(), py.floor());
    let (fx, fy) = (px - nx, py - ny);
    let mut md = 8.0f32;
    for j in -1..=1 {
        for i in -1..=1 {
            let (gx, gy) = (i as f32, j as f32);
            let (ox, oy) = hash2d(nx + gx, ny + gy);
            let (rx, ry) = (gx + ox - fx, gy + oy - fy);
            md = md.min(rx * rx + ry * ry);
        }
    }
    if md < threshold {
        let p = 1.0 - md / threshold;
        (p * p * p).min(0.5)
    } else {
        0.0
    }
}

/// The warped background: its 256x256 picture and the parts of the shader that do not move
pub struct Sky {
    /// RGBA, `tw` x `th` (powers of two: the texture repeats)
    pub tex: Vec<u32>,
    pub tw: usize,
    pub th: usize,
    /// `uHorizonColor.rgb`
    pub horizon: [f32; 3],
    /// `TexturedBackgroundCircle.shader` (the tunnel) instead of the warped horizon
    pub circle: bool,
    /// the star field (`addStarField()` twice), per view pixel; empty without stars
    pub stars: Vec<f32>,
}

/// Both star fields of the shaders for a camera at `cam` (`uCameraPos`), per view pixel, into `out`. A star is
/// under a pixel only within `sqrt(threshold)` of its cell's point, about a pixel, so each point is drawn
/// where it falls instead of searching the nine cells around every pixel; the value is the same, `max` over
/// the points standing for `min` over their distances
pub fn live_stars(view: (i32, i32), cam: (f32, f32), out: &mut Vec<f32>) {
    const THRESHOLD: f32 = 0.00008;
    const SCALE: f32 = 7.0;
    let (w, h) = (view.0.max(0) as usize, view.1.max(0) as usize);
    out.clear();
    out.resize(w * h, 0.0);
    if w == 0 || h == 0 {
        return;
    }
    let wf = w as f32;
    for (k, add) in [(0.00012f32, 0.0f32), (0.00018, 0.5)] {
        let (ox, oy) = (cam.0 * k + add, cam.1 * k + add);
        let mut field = vec![0.0f32; w * h];
        // the cells the view samples, one more on each side for the points that lean over
        let (cx0, cx1) = (((0.5 / wf + ox) * SCALE).floor() as i32 - 2, (((wf - 0.5) / wf + ox) * SCALE).floor() as i32 + 2);
        let (cy0, cy1) = (((0.5 / wf + oy) * SCALE).floor() as i32 - 2, (((h as f32 - 0.5) / wf + oy) * SCALE).floor() as i32 + 2);
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                let (hx, hy) = hash2d(cx as f32, cy as f32);
                let (px, py) = (cx as f32 + hx, cy as f32 + hy);
                // the point's pixel: s = ((x + 0.5) / w + o) * 7
                let (fx, fy) = ((px / SCALE - ox) * wf - 0.5, (py / SCALE - oy) * wf - 0.5);
                for y in (fy.floor() as i32 - 1)..=(fy.ceil() as i32 + 1) {
                    if y < 0 || y >= h as i32 {
                        continue;
                    }
                    let sy = ((y as f32 + 0.5) / wf + oy) * SCALE;
                    for x in (fx.floor() as i32 - 1)..=(fx.ceil() as i32 + 1) {
                        if x < 0 || x >= w as i32 {
                            continue;
                        }
                        let sx = ((x as f32 + 0.5) / wf + ox) * SCALE;
                        // voronoi() looks at the nine cells around the pixel's only
                        if (sx.floor() as i32 - cx).abs() > 1 || (sy.floor() as i32 - cy).abs() > 1 {
                            continue;
                        }
                        let (rx, ry) = (px - sx, py - sy);
                        let md = rx * rx + ry * ry;
                        if md < THRESHOLD {
                            let p = 1.0 - md / THRESHOLD;
                            let v = (p * p * p).min(0.5);
                            let at = y as usize * w + x as usize;
                            field[at] = field[at].max(v);
                        }
                    }
                }
            }
        }
        for (o, f) in out.iter_mut().zip(&field) {
            *o += f;
        }
    }
}

/// `TexturedBackground.shader` or `TexturedBackgroundCircle.shader` over the whole frame, `shift` being
/// `uShift`. Along a row of the warped horizon the texture coordinate moves by a constant step, so the texture
/// is walked in 8-bit fixed point; the dithering's second tap is offset by a per-pixel hash (an integer one:
/// the GLSL `sin` hash is noise all the same, and no closer on a GPU)
pub fn sky_pass(sky: &Sky, view: (i32, i32), shift: (f32, f32), dithering: bool, frame: &mut [u32]) {
    let (w, h) = (view.0.max(0) as usize, view.1.max(0) as usize);
    if w == 0 || h == 0 || frame.len() < w * h {
        return;
    }
    let (vw, vh) = (w as f32, h as f32);
    let correction = (vw * 9.0) / (vh * 16.0);
    let (tw, th) = (sky.tw as i32, sky.th as i32);
    if tw <= 0 || th <= 0 || tw & (tw - 1) != 0 || th & (th - 1) != 0 || sky.tex.len() < sky.tw * sky.th {
        return;
    }
    let (mx, my) = (tw - 1, th - 1);
    let px: &[u32] = &sky.tex;
    let stride = sky.tw;
    let all_stars: &[f32] = &sky.stars;
    let horizon = sky.horizon;
    let circle = sky.circle;
    // one bilinear tap at a texel position in 8-bit fixed point (x, y), RGB in 0..255*65536
    let tap = |x: i32, y: i32| -> [u32; 3] {
        let (x0, y0) = (x >> 8, y >> 8);
        let (fx, fy) = ((x & 255) as u32, (y & 255) as u32);
        let (xa, xb) = ((x0 & mx) as usize, ((x0 + 1) & mx) as usize);
        let (ra, rb) = ((y0 & my) as usize * stride, ((y0 + 1) & my) as usize * stride);
        let (a, b, c, d) = (px[ra + xa], px[ra + xb], px[rb + xa], px[rb + xb]);
        let mut o = [0u32; 3];
        for (i, o) in o.iter_mut().enumerate() {
            let sh = 8 * i;
            let top = ((a >> sh) & 255) * (256 - fx) + ((b >> sh) & 255) * fx;
            let bot = ((c >> sh) & 255) * (256 - fx) + ((d >> sh) & 255) * fx;
            *o = top * (256 - fy) + bot * fy;
        }
        o
    };
    // a texture coordinate (repeating) in 8-bit fixed texels, -0.5 for the texel centres
    let fixed = |u: f32, size: i32| -> i32 {
        let t = u * size as f32 - 0.5;
        let t = t - (t / size as f32).floor() * size as f32;
        (t * 256.0).floor() as i32
    };
    let sky_shift = (shift.0 / 256.0, shift.1 / 256.0);
    // the dither offsets: 8 pixels of the view in texels, times a hash in -1..1
    let (dx, dy) = (8.0 / vw * tw as f32 * 256.0, 8.0 / vh * th as f32 * 256.0);
    let seed = (shift.0 * 1000.0) as i32 as u32 ^ ((shift.1 * 1000.0) as i32 as u32).rotate_left(16);
    let aspect = vw / vh;
    // rows in bands, one a core
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 8);
    let band = ((h + threads - 1) / threads).max(1);
    let rows = |y0: usize, out: &mut [u32]| {
        for (ry, row) in out.chunks_mut(w).enumerate() {
            let py = y0 + ry;
            let uv_y = (py as f32 + 0.5) / vh;
            // the warped horizon: one texture row and one opacity a screen row
            let distance = 1.3 - (2.0 * uv_y - 1.0).abs();
            let depth = distance.powf(1.4);
            let y_shift = if uv_y > 0.5 { 1.0 } else { 0.0 };
            let ty = sky_shift.1 + (uv_y - y_shift) * 1.4 * distance;
            let row_op = ((distance.powf(1.5) - 0.3).clamp(0.0, 1.0) * 256.0) as u32;
            let kx = (0.5 + 1.5 * depth) * correction;
            let y_fix = ((ty * th as f32 - 0.5) * 256.0).floor() as i32;
            let x_start = (sky_shift.0 + (0.5 / vw - 0.5) * kx) * tw as f32 - 0.5;
            let x_step = kx / vw * tw as f32;
            // wrap the start into the texture so the fixed point stays in range
            let x_start = x_start - (x_start / tw as f32).floor() * tw as f32;
            let mut x_acc = (x_start * 65536.0) as i64;
            let x_inc = (x_step * 65536.0) as i64;
            let stars = all_stars.get(py * w..py * w + w);
            let ty_c = 2.0 * uv_y - 1.0;
            for (pxi, out) in row.iter_mut().enumerate() {
                let (x_fix, y_fix, op) = if circle {
                    // the tunnel: the angle around the middle of the screen and the inverse distance from it
                    let tx_c = (2.0 * (pxi as f32 + 0.5) / vw - 1.0) * aspect;
                    let dist = (tx_c * tx_c + ty_c * ty_c).sqrt();
                    let x_shift = if tx_c == 0.0 {
                        if ty_c > 0.0 { 0.5 } else if ty_c < 0.0 { -0.5 } else { 0.0 }
                    } else {
                        ty_c.atan2(tx_c) * std::f32::consts::FRAC_1_PI
                    };
                    let u = x_shift + shift.0 * 0.01;
                    let v = 1.4 / dist + shift.1 * 0.002;
                    let op = 1.0 - (dist.powf(1.4) - 0.3).clamp(0.0, 1.0);
                    let v = if v.is_finite() { v } else { 0.0 };
                    (fixed(u, tw), fixed(v, th), (op * 256.0) as u32)
                } else {
                    let x_fix = (x_acc >> 8) as i32;
                    x_acc += x_inc;
                    (x_fix, y_fix, row_op)
                };
                let mut c = tap(x_fix, y_fix);
                if dithering {
                    let mut k = (pxi as u32).wrapping_mul(0x9E37_79B1) ^ (py as u32).wrapping_mul(0x85EB_CA77) ^ seed;
                    k ^= k >> 15;
                    k = k.wrapping_mul(0x2C1B_3C6D);
                    k ^= k >> 12;
                    let hx = (k & 0xffff) as f32 * (2.0 / 65535.0) - 1.0;
                    let hy = (k >> 16) as f32 * (2.0 / 65535.0) - 1.0;
                    let c2 = tap(x_fix + (hx * dx) as i32, y_fix + (hy * dy) as i32);
                    for i in 0..3 {
                        // c + (c2 - c) / 3
                        c[i] = (c[i] * 2 + c2[i]) / 3;
                    }
                }
                let star = stars.map_or(0.0, |s| s[pxi]);
                let mut o = 0u32;
                for i in 0..3 {
                    let hc = ((horizon[i] + star).min(1.0) * (255.0 * 65536.0)) as u32;
                    let v = (c[i] as u64 * (256 - op) as u64 + hc as u64 * op as u64) >> 8;
                    let v = ((v + 32768) >> 16).min(255) as u32;
                    o |= v << (8 * i);
                }
                *out = o | 0xff00_0000;
            }
        }
    };
    if threads == 1 {
        rows(0, &mut frame[..w * h]);
        return;
    }
    std::thread::scope(|sc| {
        for (i, chunk) in frame[..w * h].chunks_mut(band * w).enumerate() {
            let rows = &rows;
            sc.spawn(move || rows(i * band, chunk));
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn sky_speed() {
        let mut px = vec![0u32; 256 * 256];
        for (i, p) in px.iter_mut().enumerate() {
            *p = (i as u32).wrapping_mul(2654435761) | 0xff00_0000;
        }
        let (w, h) = (720usize, 405usize);
        let mut frame = vec![0u32; w * h];
        for circle in [false, true] {
            let mut sky = super::Sky { tex: px.clone(), tw: 256, th: 256, horizon: [0.0, 0.0, 0.06], circle, stars: Vec::new() };
            for dither in [false, true] {
                let t = std::time::Instant::now();
                for i in 0..20 {
                    super::live_stars((w as i32, h as i32), (i as f32 * 40.0, 300.0), &mut sky.stars);
                    super::sky_pass(&sky, (w as i32, h as i32), (i as f32, 0.0), dither, &mut frame);
                }
                eprintln!("circle {circle} dither {dither}: {:.2?} a frame", t.elapsed() / 20);
            }
        }
    }

    /// The drawn stars are the shader's, searched pixel by pixel
    #[test]
    fn live_stars_match() {
        let (w, h) = (320usize, 200usize);
        let cam = (1234.5f32, 678.0f32);
        let mut out = Vec::new();
        super::live_stars((w as i32, h as i32), cam, &mut out);
        let mut worst = 0.0f32;
        let mut lit = 0;
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / w as f32);
                let a = super::star_field((sx + cam.0 * 0.00012) * 7.0, (sy + cam.1 * 0.00012) * 7.0, 0.00008);
                let b = super::star_field((sx + cam.0 * 0.00018 + 0.5) * 7.0, (sy + cam.1 * 0.00018 + 0.5) * 7.0, 0.00008);
                worst = worst.max((a + b - out[y * w + x]).abs());
                lit += (a + b > 0.0) as i32;
            }
        }
        eprintln!("lit {lit} worst {worst}");
        assert!(worst < 1e-4, "worst {worst}");
    }
}
