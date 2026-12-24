//! `jjPIXELMAP`: an image of palette indices a script can read, change and transform. The rules (which way it
//! turns, what makes no sense and is ignored) are those of JJ2+ 6.6d.

/// Width, height, pixels
pub type Map = (u32, u32, Vec<u8>);

fn too_big(w: u64, h: u64) -> bool {
    w > 16384 || h > 16384 || w * h > 16 * 1024 * 1024
}

/// An empty image; more than any image needs gives none
pub fn new(w: u32, h: u32) -> Map {
    if too_big(w as u64, h as u64) {
        return (0, 0, Vec::new());
    }
    (w, h, vec![0; w as usize * h as usize])
}

/// Turns a tile's 32x32 pixels as the bits of its number say
pub fn flip_tile(px: &mut [u8], id: u16) {
    if id & 0x1000 != 0 {
        px.chunks_exact_mut(32).for_each(|r| r.reverse());
    }
    if id & 0x2000 != 0 {
        for y in 0..16 {
            for x in 0..32 {
                px.swap(y * 32 + x, (31 - y) * 32 + x);
            }
        }
    }
}

pub fn index(m: &Map, x: i64, y: i64) -> Option<usize> {
    let (x, y) = (x as u32, y as u32);
    (x < m.0 && y < m.1).then(|| y as usize * m.0 as usize + x as usize)
}

/// A `w` by `h` image with each pixel from `f(x, y)`
fn build(w: u32, h: u32, mut f: impl FnMut(u32, u32) -> u8) -> Map {
    let mut px = Vec::with_capacity(w as usize * h as usize);
    for y in 0..h {
        for x in 0..w {
            px.push(f(x, y));
        }
    }
    (w, h, px)
}

pub fn crop(m: &mut Map, left: u32, top: u32, w: u32, h: u32) {
    if w != 0 && h != 0 && left as u64 + w as u64 <= m.0 as u64 && top as u64 + h as u64 <= m.1 as u64 {
        let new = build(w, h, |x, y| m.2[(top + y) as usize * m.0 as usize + (left + x) as usize]);
        *m = new;
    }
}

pub fn add_borders(m: &mut Map, left: i32, top: i32, right: i32, bottom: i32, color: u8) {
    let (l, t, r, b) = (left as i64, top as i64, right as i64, bottom as i64);
    let (w, h) = (m.0 as i64 + l + r, m.1 as i64 + t + b);
    let (cut_x, cut_y) = (-l.min(0) - r.min(0), -t.min(0) - b.min(0));
    if w <= 0 || h <= 0 || cut_x > m.0 as i64 || cut_y > m.1 as i64 || too_big(w as u64, h as u64) {
        return;
    }
    let new = build(w as u32, h as u32, |x, y| {
        let (fx, fy) = (x as i64 - l, y as i64 - t);
        if fx >= 0 && fx < m.0 as i64 && fy >= 0 && fy < m.1 as i64 { m.2[fy as usize * m.0 as usize + fx as usize] } else { color }
    });
    *m = new;
}

/// `SPRITE::FLIPH` -1, `SPRITE::FLIPV` 64, `SPRITE::FLIPHV` -65
pub fn flip(m: &mut Map, direction: i32) {
    let (fx, fy) = (direction < 0, direction == 64 || direction == -65);
    let new = build(m.0, m.1, |x, y| {
        let (x, y) = (if fx { m.0 - 1 - x } else { x }, if fy { m.1 - 1 - y } else { y });
        m.2[y as usize * m.0 as usize + x as usize]
    });
    *m = new;
}

/// 90 degrees clockwise
pub fn rotate(m: &mut Map) {
    let new = build(m.1, m.0, |x, y| m.2[(m.1 - 1 - x) as usize * m.0 as usize + y as usize]);
    *m = new;
}

pub fn resize(m: &mut Map, w: u32, h: u32) {
    if w == 0 || h == 0 || m.2.is_empty() || too_big(w as u64, h as u64) {
        return;
    }
    let new = build(w, h, |x, y| {
        let (fx, fy) = (x as u64 * m.0 as u64 / w as u64, y as u64 * m.1 as u64 / h as u64);
        m.2[fy as usize * m.0 as usize + fx as usize]
    });
    *m = new;
}

/// Removes the edges that hold nothing but `color`; what was removed on the left, top, right and bottom
pub fn trim(m: &mut Map, color: u8) -> [u32; 4] {
    let (w, h) = (m.0, m.1);
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if m.2[y as usize * w as usize + x as usize] != color {
                (x0, x1) = (x0.min(x), x1.max(x));
                (y0, y1) = (y0.min(y), y1.max(y));
            }
        }
    }
    if x0 > x1 || y0 > y1 {
        // nothing else in it: a single pixel remains
        (x0, y0, x1, y1) = (0, 0, 0, 0);
    }
    crop(m, x0, y0, x1 - x0 + 1, y1 - y0 + 1);
    [x0, y0, w.saturating_sub(1 + x1), h.saturating_sub(1 + y1)]
}
