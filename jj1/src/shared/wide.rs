//! Expanded widescreen view: an optional, presentation-only renderer.
//!
//! The game itself always draws its 320x200 picture (167 lines of level
//! view plus the status panel) and nothing here changes that: the stock
//! renderer, the game state and the verified code paths run exactly as in
//! golden mode. When the "expanded" view is on with a widescreen aspect,
//! the frontend shows a wider picture instead:
//!
//! - the stock 320x200 frame, unchanged, in the middle;
//! - to its left and right, extra level columns drawn by this module
//!   straight from the game's level data (tile map at DS:8DF0, tile images
//!   at DS:89E6, row shade table DS:78E6) the same way the game's own
//!   level renderer (seg6:07b4) does, and the sprites of the draw list
//!   (DS:E66A) that reach into those columns.
//!
//! Which part of the level the shown frame holds is taken when the game
//! flips the level page (seg3:8DA7 writes the pel panning, attribute
//! register 13h, right after programming the new display start): the
//! camera (DS:C544 pixels, DS:C548 rows) and the display start are copied
//! into a `Tap` kept outside the emulated machine. Frames that were not
//! shown by a level page flip (menus, bonus stages, cut scenes) are shown
//! as the stock picture with black side bars.

use crate::vga::Frame;

/// Level size in pixels (256 x 64 tiles of 32x32)
const LEVEL_W: i32 = 256 * 32;
const LEVEL_H: i32 = 64 * 32;
/// Lines of level view above the status panel
const VIEW_H: usize = 167;

/// What the last level page flip showed (copied at the pel-panning write)
#[derive(Clone, Debug)]
pub struct Tap {
    /// linear address of DGROUP
    pub dgroup: u32,
    pub cam_x: u16,
    pub cam_y: u16,
    /// CRTC display start the flip programmed
    pub start: u16,
    /// vga.frame_count when it was taken
    pub frame: u64,
    pub valid: bool,
    /// the sprite draw list (DS:E66A, 8 bytes each) and its count (DS:E21C)
    /// as they were for the shown frame
    pub list: Vec<u8>,
    pub count: u16,
    /// the list as it was at the last logic-frame probe (seg4:329d, after
    /// the sprites are drawn and before the list is cleared)
    pub pending: Vec<u8>,
    pub pending_count: u16,
    /// the game's in-game menu is drawn over the last level picture: it
    /// still counts as one however long the menu stays
    pub hold: bool,
}

impl Tap {
    /// the last capture still describes the shown level picture (taken
    /// within 8 VGA frames, or held by the in-game menu)
    pub fn fresh(&self, frame_count: u64) -> bool {
        self.valid && (self.hold || frame_count.saturating_sub(self.frame) < 8)
    }

    pub fn new(dgroup: u32) -> Tap {
        Tap { dgroup, cam_x: 0, cam_y: 0, start: 0, frame: 0, valid: false, list: vec![0; 0x80 * 8], count: 0, pending: vec![0; 0x80 * 8], pending_count: 0, hold: false }
    }
}

/// setup See-through (config `see_through`): 0 off, 1 behind (the
/// player's sprite), 2 always. The game's own frame does its part in
/// redraw_foreground (game.rs SEE_THROUGH); this renderer does the same for
/// the side columns, and with 2 also shows the walls themselves half
/// see-through (`reveal`). Presentation only.
pub static SEE_THROUGH: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
fn see_mode() -> u8 {
    SEE_THROUGH.load(std::sync::atomic::Ordering::Relaxed)
}

/// Width of the expanded picture for a display aspect (same 4:3-CRT pixel
/// shape as the stock picture), or None for the 4:3 / square aspects.
pub fn width_for(aspect: &str) -> Option<usize> {
    let r: f64 = match aspect {
        "16:9" => 16.0 / 9.0,
        "16:10" => 16.0 / 10.0,
        // "window" (fit the window): as wide as the window, at most 21:9;
        // the frontend picks the width per picture (`window_width`), this
        // widest one sizes the active area and the headless dumps
        "21:9" | "window" => 64.0 / 27.0,
        _ => return None,
    };
    let w = (320.0 * r / (4.0 / 3.0)).floor() as usize;
    Some(w & !1)
}

/// Aspect "window": the expanded width for an ow x oh output (the 4:3-CRT
/// pixel shape, 200 lines: 240 * ow / oh), even, from 320 up to the 21:9
/// width
pub fn window_width(ow: u32, oh: u32) -> usize {
    let max = width_for("21:9").unwrap_or(568);
    let w = (240.0 * ow as f64 / oh.max(1) as f64).floor() as usize & !1;
    w.clamp(320, max)
}

/// Called from the port write path: a write to the attribute controller's
/// pel panning register in a level page flip.
pub fn capture(t: &mut Tap, ram: &[u8], start: u16, frame: u64) {
    let g16 = |o: u32| {
        let a = (t.dgroup + o) as usize;
        if a + 1 < ram.len() {
            u16::from_le_bytes([ram[a], ram[a + 1]])
        } else {
            0
        }
    };
    t.cam_x = g16(0xC544);
    t.cam_y = g16(0xC548);
    t.start = start;
    t.frame = frame;
    t.valid = true;
    // the draw list is cleared once a frame is drawn: take the copy from
    // the logic-frame probe of the frame being shown
    t.count = std::mem::take(&mut t.pending_count);
    std::mem::swap(&mut t.list, &mut t.pending);
}

/// At the logic-frame probe: keep a copy of the sprite draw list
pub fn capture_list(t: &mut Tap, ram: &[u8]) {
    let a = (t.dgroup + 0xE66A) as usize;
    let c = (t.dgroup + 0xE21C) as usize;
    if a + t.pending.len() > ram.len() {
        return;
    }
    t.pending_count = u16::from_le_bytes([ram[c], ram[c + 1]]).min(0x80);
    let n = t.pending.len();
    t.pending.copy_from_slice(&ram[a..a + n]);
}

/// Read access to the emulated memory, enough for the renderer
pub struct Mem<'a> {
    pub ram: &'a [u8],
    pub dgroup: u32,
    /// VGA memory, four planes per address
    pub vram: &'a [[u8; 4]],
    /// selector -> linear base
    pub base: &'a dyn Fn(u16) -> u32,
    /// a copy of the tile map to draw instead of the live one (the smooth
    /// view draws a game step that is already past)
    pub map_copy: Option<&'a [u8]>,
}

impl Mem<'_> {
    fn b(&self, a: u32) -> u8 {
        *self.ram.get(a as usize).unwrap_or(&0)
    }
    fn w(&self, a: u32) -> u16 {
        self.b(a) as u16 | (self.b(a + 1) as u16) << 8
    }
    /// tile map cell (x, y in tiles) of the map at `map`
    fn cell(&self, map: u32, tx: i32, ty: i32) -> u16 {
        let o = ((tx as u32) << 7) + ((ty as u32) << 1);
        match self.map_copy {
            Some(c) => c.get(o as usize..o as usize + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]])),
            None => self.w(map + o),
        }
    }
    /// the live tile map (256 x 64 cells), for a copy
    pub fn map_bytes(&self) -> Option<Vec<u8>> {
        let a = self.far(0x8DF0)? as usize;
        self.ram.get(a..a + 0x8000).map(|b| b.to_vec())
    }
    fn g8(&self, o: u16) -> u8 {
        self.b(self.dgroup + o as u32)
    }
    fn g16(&self, o: u16) -> u16 {
        self.w(self.dgroup + o as u32)
    }
    /// far pointer stored at DS:o -> linear address (None if null)
    fn far(&self, o: u16) -> Option<u32> {
        let (off, sel) = (self.g16(o), self.g16(o.wrapping_add(2)));
        if off == 0 && sel == 0 {
            return None;
        }
        Some((self.base)(sel).wrapping_add(off as u32))
    }
}

/// The colour of a level's tile pixel 7Fh (unflagged) on row `y`, as the
/// scroll drawers put it: the row colour 78E6h on sky-row levels (type
/// E428h 2), else 7Fh itself. Water types (3..7, 0Bh) also fill 78E6h
/// with a gradient above E17Ch, but only a full redraw there (seg6:07b4)
/// uses it; their scroll drawers (seg6:1AE6) draw 7Fh raw, so in play
/// the sky is flat (Lagunicus: the side columns showed gradient bars)
fn sky(mm: &Mem, y: i32) -> u8 {
    if mm.g8(0xE428) == 2 {
        mm.g8(0x78E6u16.wrapping_add(y as u16))
    } else {
        0x7F
    }
}

/// One level pixel, as seg6:07b4 draws it (where the game would leave the
/// screen as it was, the row's shade is shown)
fn level_px(mm: &Mem, map: u32, gfx: &[Option<u32>; 256], x: i32, y: i32) -> u8 {
    let shade = sky(mm, y);
    if !(0..LEVEL_W).contains(&x) || !(0..LEVEL_H).contains(&y) {
        return 0;
    }
    let cell = mm.cell(map, x >> 5, y >> 5);
    let Some(g) = gfx[(cell & 0xFF) as usize] else { return shade };
    // the game writes plane 0 of each 4-pixel group to all four planes
    // first, so FFh on planes 1..3 repeats the group's plane-0 pixel; FFh
    // on plane 0 leaves the screen as it was
    let row = g + (((y & 31) as u32) << 5);
    let mut al = mm.b(row + (x & 31) as u32);
    if al == 0xFF && x & 3 != 0 {
        al = mm.b(row + (x & 28) as u32);
    }
    match al {
        // the game leaves the screen as it was (stale pixels of an older
        // page, which shimmer while scrolling: Dreempipes' see-through
        // panels); the side columns have no older picture, so black
        0xFF => 0,
        0x7F if cell & 0x8000 != 0 => 0x1F,
        0x7F => shade,
        v => v,
    }
}

/// The picture to show for `front` (the stock frame) at expanded width `w`.
/// `crtc_start` is the display start the shown frame was scanned from.
pub fn compose(front: &Frame, w: usize, tap: &Tap, crtc_start: u16, frame_count: u64, mm: &Mem) -> Frame {
    if front.text_mode || front.width >= w {
        return front.clone();
    }
    // the bars are filled in at the end (finish_bars), in a colour the
    // whole picture, side columns included, does not use
    let mut bar = vec![true; w * front.height];
    let mut out = Frame { width: w, height: front.height, pixels: vec![0; w * front.height], palette: front.palette, text_mode: false };
    let left = ((w - front.width) / 2) as i32;
    let level = tap.valid
        && front.width == 320
        && front.height > VIEW_H
        && tap.start == crtc_start
        && tap.fresh(frame_count)
        && mm.far(0x8DF0).is_some();
    // where the stock picture goes, and the level x of the wide picture's
    // left edge (kept inside the level near its edges)
    let (cx, wx) = if level {
        let cam = tap.cam_x as i32;
        let wx = (cam - left).clamp(0, (LEVEL_W - w as i32).max(0));
        ((cam - wx) as usize, wx)
    } else {
        (left as usize, 0)
    };
    // the level view where it falls; the status panel below it (a CRT
    // split screen in the game) stays in the middle
    for y in 0..front.height {
        let x0 = if y < VIEW_H { cx } else { left as usize };
        let src = &front.pixels[y * front.width..(y + 1) * front.width];
        out.pixels[y * w + x0..y * w + x0 + front.width].copy_from_slice(src);
        bar[y * w + x0..y * w + x0 + front.width].fill(false);
    }
    if !level {
        finish_bars(&mut out, &bar);
        return out;
    }
    hud_plates(&mut out, &mut bar, front, left as usize);
    let map = mm.far(0x8DF0).unwrap();
    let mut gfx = [None; 256];
    for (i, g) in gfx.iter_mut().enumerate() {
        *g = mm.far(0x89E6u16.wrapping_add((i as u16) << 2));
    }
    let cy = tap.cam_y as i32;
    let side = |x: usize| x < cx || x >= cx + front.width;
    if std::env::var_os("JAZZ_WIDE_CHECK").is_some() {
        // debug: the renderer's level pixels against the game's own picture
        // in the middle, outside the listed sprites
        let mut cover = vec![false; front.width * VIEW_H];
        for k in 0..tap.count as usize {
            let d = k << 3;
            let l16 = |o: usize| u16::from_le_bytes([tap.list[o], tap.list[o + 1]]);
            let s = l16(d + 4);
            let (sw, sh) = (mm.g8(0xA09Eu16.wrapping_add(s)) as i32 * 4 + 8, mm.g8(0xA1C4u16.wrapping_add(s)) as i32 + 2);
            let sx = l16(d) as i16 as i32 * 4 - tap.cam_x as i32 - 4;
            let sy = l16(d + 2) as i16 as i32 - cy - 1;
            for yy in sy.max(0)..(sy + sh).min(VIEW_H as i32) {
                for xx in sx.max(0)..(sx + sw).min(front.width as i32) {
                    cover[yy as usize * front.width + xx as usize] = true;
                }
            }
        }
        let mut bad = std::collections::BTreeMap::new();
        for y in 0..VIEW_H {
            for x in 0..front.width {
                if cover[y * front.width + x] {
                    continue;
                }
                let (lx, ly) = (tap.cam_x as i32 + x as i32, cy + y as i32);
                let v = level_px(mm, map, &gfx, lx, ly);
                let f = front.pixels[y * front.width + x];
                if v != f && v | 0x80 != f {
                    let cell = mm.cell(map, lx >> 5, ly >> 5);
                    let e = bad.entry((ly, cell)).or_insert((0, lx, v, f));
                    e.0 += 1;
                }
            }
        }
        for ((ly, cell), (n, lx, v, f)) in bad.iter().filter(|e| e.1 .0 >= 6).take(12) {
            eprintln!("WCHK f{frame_count} ly {ly} (tile row {}) cell {cell:04x} n {n} first lx {lx} (col {}) ours {v:02x} game {f:02x}", ly & 31, lx & 31);
        }
    }
    for y in 0..VIEW_H {
        let row = &mut out.pixels[y * w..(y + 1) * w];
        for x in (0..w).filter(|&x| side(x)) {
            row[x] = level_px(mm, map, &gfx, wx + x as i32, cy + y as i32);
            bar[y * w + x] = false;
        }
    }
    sprites(&mut out, mm, tap, wx, cy, cx, front.width, &|lx, ly| foreground(mm, map, &gfx, lx, ly));
    reveal(&mut out, mm, wx, cy);
    // under water: the game draws level rows at or below the water line
    // E180h in the palette's second half (+80h, seg6:05DD) and shades the
    // sprites there (seg5:01B5); E180h is 8A6h, below every level, on
    // levels without water
    let water = mm.g16(0xE180) as i16 as i32;
    for y in 0..VIEW_H {
        if cy + y as i32 >= water {
            let row = &mut out.pixels[y * w..(y + 1) * w];
            for x in (0..w).filter(|&x| side(x)) {
                row[x] |= 0x80;
            }
        }
    }
    finish_bars(&mut out, &bar);
    out
}

/// Fill the bars (`bar` true) black: a colour the rest of the picture does
/// not use is made black in the output's palette (the darkest palette
/// colour changes with the game's palette effects, e.g. a sky that darkens
/// with height). It must be unused in the side columns too: a row's sky
/// colour can be missing from the middle when a platform covers that row
/// there, and taking it painted that row of sky black at the sides. If the
/// picture uses all 256, the darkest colour.
/// Metal plates beside the status panel, so the panel spans the wide picture:
/// one big plate per side, both panel rows tall (32 lines), drawn with the
/// panel's own pixels and colours (read from the shown stock frame, so its
/// palette effects apply). From the panel's empty plate (panel x 150..215,
/// lines 167..182): the light edge first and the seam (two dark columns)
/// at the end, as the panel's plates have them, the light top
/// line, the dark bottom line, the base grey and the lighter streak, and
/// the rivet (4 x 5 at x 208, line 169). The streaks run diagonally like
/// the panel's, but from a smooth field along the diagonal (a few slow
/// waves of unrelated lengths), so the bands vary in width and never
/// repeat; the field follows the screen column, so it runs on unbroken
/// through the whole plate. Rivets go along the top and bottom edges, at
/// both ends and evenly between. Presentation only.
fn hud_plates(out: &mut Frame, bar: &mut [bool], front: &Frame, left: usize) {
    const TOP: usize = VIEW_H;
    const H: usize = 32;
    if front.width != 320 || front.height < TOP + H {
        return;
    }
    let fw = front.width;
    let px = |x: usize, y: usize| front.pixels[(TOP + y) * fw + x];
    // the panel's colours, at their places in the empty plate
    let (dark, light) = (px(150, 7), px(152, 7));
    let (top_line, bottom_line) = (px(160, 0), px(160, 15));
    // base and streak: the two most used colours inside the plate
    let mut count = [0u32; 256];
    for y in 1..15 {
        for x in 153..215 {
            count[px(x, y) as usize] += 1;
        }
    }
    let mut by: Vec<usize> = (0..256).filter(|&i| count[i] > 0).collect();
    by.sort_by_key(|&i| std::cmp::Reverse(count[i]));
    let lum = |i: u8| {
        let c = front.palette[i as usize];
        (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255)
    };
    let (base, streak) = match by.as_slice() {
        [a, b, ..] if lum(*a as u8) <= lum(*b as u8) => (*a as u8, *b as u8),
        [a, b, ..] => (*b as u8, *a as u8),
        [a] => (*a as u8, *a as u8),
        [] => return,
    };
    // the rivet: its pixels that are not the base grey
    let mut rivet = [[None; 4]; 5];
    for (dy, row) in rivet.iter_mut().enumerate() {
        for (dx, c) in row.iter_mut().enumerate() {
            let v = px(208 + dx, 2 + dy);
            if v != base {
                *c = Some(v);
            }
        }
    }
    // the streak field: slow waves along the diagonal x + y
    let streaky = |x: usize, y: usize| -> bool {
        let d = (x + y) as f32;
        let v = (d * 0.21 + 0.9).sin() * 0.6 + (d * 0.113 + 1.3).sin() * 0.5 + (d * 0.047 + 0.4).sin() * 0.5 + (d * 0.0291 + 2.1).sin() * 0.3;
        // about a fifth streak, as on the panel's plates
        v > 0.6
    };
    let w = out.width;
    for (x0, g) in [(0, left), (left + front.width, w.saturating_sub(left + front.width))] {
        if g < 8 {
            continue;
        }
        let mut put = |x: usize, y: usize, c: u8| {
            let i = (TOP + y) * w + x0 + x;
            out.pixels[i] = c;
            bar[i] = false;
        };
        for y in 0..H {
            for x in 0..g {
                // as the panel's plates: light edge first, the dark seam
                // (two columns) at the end, before the next plate or the
                // panel (which starts with its light edge, and ends with a
                // seam before the right side's plate)
                let c = match (x, y) {
                    _ if x + 2 >= g => dark,
                    (0, 0) => top_line,
                    (0, _) if y == H - 1 => dark,
                    (0, _) => light,
                    (_, 0) => top_line,
                    (_, _) if y == H - 1 => bottom_line,
                    _ if streaky(x0 + x, y) => streak,
                    _ => base,
                };
                put(x, y, c);
            }
        }
        // rivets: 2 in from the light edge, 7 before the seam, about 32 apart
        if g >= 2 + 4 + 4 + 9 {
            let (first, last) = (2usize, g - 9);
            let n = ((last - first) + 16) / 32;
            let xs: Vec<usize> = (0..=n.max(1)).map(|k| first + (last - first) * k / n.max(1)).collect();
            for &rx in &xs {
                for ry in [2usize, H - 7] {
                    for (dy, row) in rivet.iter().enumerate() {
                        for (dx, c) in row.iter().enumerate() {
                            if let Some(c) = c {
                                put(rx + dx, ry + dy, *c);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn finish_bars(out: &mut Frame, bar: &[bool]) {
    let mut used = [false; 256];
    for (p, &b) in out.pixels.iter().zip(bar) {
        if !b {
            used[*p as usize] = true;
        }
    }
    let dark = match (0..256).rev().find(|&i| !used[i]) {
        Some(i) => {
            out.palette[i] = 0;
            i as u8
        }
        None => {
            let lum = |c: u32| (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255);
            (0..256).min_by_key(|&i| lum(out.palette[i])).unwrap_or(0) as u8
        }
    };
    for (p, &b) in out.pixels.iter_mut().zip(bar) {
        if b {
            *p = dark;
        }
    }
}

/// The draw-list sprites (DS:E66A, count DS:E21C) that reach into the side
/// columns, the way seg5:18c3 draws them when they are clipped: type
/// DS:9E54[s] 1 or 3 = four planes of FEh-keyed bytes (w columns x h rows
/// and one spare byte each, the first at plane `mode & 3`) at DS:92E8[s];
/// otherwise plane-mask bytes there, with the pixels in the off-screen VRAM
/// cache at offset DS:9E54[s]. The colour byte (hit flash, ghost) is
/// applied as there; of the special modes (80h and up) only the
/// ripple (FAh / F9h, Technoir's reflective floor) is drawn. The foreground hides them as in the
/// game's own frame (seg5:1499), half see-through by the See-through setup.
fn sprites(out: &mut Frame, mm: &Mem, tap: &Tap, wx: i32, cy: i32, cx: usize, cw: usize, hidden: &dyn Fn(i32, i32) -> bool) {
    SEE_SIDES.with(|c| c.set(true));
    sprites_occ(out, mm, &tap.list, tap.count, wx, cy, cx, cw, false, &|_| (0, 0), hidden);
    SEE_SIDES.with(|c| c.set(false));
}

thread_local! {
    /// sprites_occ applies See-through (the side columns only: the smooth
    /// view keeps its own residual of the game's frame)
    static SEE_SIDES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Draw-list sprites into `out` (level view rows). `everywhere`: over the
/// whole width (else only outside cx..cx+cw). `shift(k)`: extra (x, y)
/// pixel offset for entry k (smooth view interpolation).
#[allow(clippy::too_many_arguments)]
fn sprites_at(out: &mut Frame, mm: &Mem, list: &[u8], count: u16, wx: i32, cy: i32, cx: usize, cw: usize, everywhere: bool, shift: &dyn Fn(usize) -> (i32, i32)) {
    sprites_occ(out, mm, list, count, wx, cy, cx, cw, everywhere, shift, &|_, _| false)
}

/// sprites_at with `hidden(level x, level y)`: a foreground pixel the game
/// draws back over sprites (seg5:1499)
#[allow(clippy::too_many_arguments)]
fn sprites_occ(out: &mut Frame, mm: &Mem, list: &[u8], count: u16, wx: i32, cy: i32, cx: usize, cw: usize, everywhere: bool, shift: &dyn Fn(usize) -> (i32, i32), hidden: &dyn Fn(i32, i32) -> bool) {
    struct T<'a> {
        list: &'a [u8],
        count: u16,
    }
    let tap = T { list, count };
    // JAZZ_WIDE_ALLSPR=1 draws them over the middle too (to check them
    // against the game's own drawing)
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // JAZZ_WIDE_STATS=1 logs each sprite drawn wholly in the side columns
    static STATS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let all = everywhere || *ALL.get_or_init(|| std::env::var_os("JAZZ_WIDE_ALLSPR").is_some());
    let l8 = |o: usize| tap.list[o];
    let l16 = |o: usize| u16::from_le_bytes([tap.list[o], tap.list[o + 1]]);
    let w = out.width;
    // the game draws the entries with bit 7 of byte 7 set in a second pass
    let n = tap.count as usize;
    let late = |k: usize| tap.list[(k << 3) + 7] & 0x80 != 0;
    let order = (0..n).filter(|&k| !late(k)).chain((0..n).filter(|&k| late(k)));
    for k in order {
        let d = k << 3;
        let mode = l8(d + 6);
        let colour = l8(d + 7) & 0x7F;
        if mode == 0xFA || mode == 0xF9 {
            // the "ripple" (seg5:0811, behaviours 42 / 43: Technoir's
            // reflective floor): an 8-column x 16-row block where row i
            // copies the picture 4i rows up (the row 3i above the block's
            // top), recoloured into 20h (FAh) / 30h (F9h) keeping the low
            // nibble. Without it the side columns showed the bare floor
            // and the reflection ended at an edge that moved with the camera.
            let base = if mode == 0xFA { 0x20 } else { 0x30 };
            let (dx, dy) = shift(k);
            let x0 = l16(d) as i16 as i32 * 4 - wx + dx;
            let y0 = l16(d + 2) as i16 as i32 - cy + dy;
            for i in 0..16 {
                let (y, sy) = (y0 + i, y0 - 3 * i);
                if !(0..VIEW_H as i32).contains(&y) || !(0..VIEW_H as i32).contains(&sy) {
                    continue;
                }
                for x in x0.max(0)..(x0 + 32).min(w as i32) {
                    if all || (x as usize) < cx || x as usize >= cx + cw {
                        let v = out.pixels[sy as usize * w + x as usize];
                        out.pixels[y as usize * w + x as usize] = (v & 0x0F) + base;
                    }
                }
            }
            continue;
        }
        if mode >= 0x80 {
            static SKIPS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *SKIPS.get_or_init(|| std::env::var_os("JAZZ_WIDE_SKIPS").is_some()) {
                eprintln!("[wide skip] x {} y {} s {:#x} mode {mode:#x} colour {colour:#x}", l16(d) as i16 as i32 * 4 - wx, l16(d + 2) as i16 as i32 - cy, l16(d + 4));
            }
            continue;
        }
        let s = l16(d + 4);
        if s > 0x124 {
            continue;
        }
        let t = mm.g16(0x9E54u16.wrapping_add(s << 1));
        if t == 0 || t == 2 {
            continue;
        }
        let Some(img) = mm.far(0x92E8u16.wrapping_add(s << 2)) else { continue };
        let (sw, sh) = (mm.g8(0xA09Eu16.wrapping_add(s)) as i32, mm.g8(0xA1C4u16.wrapping_add(s)) as i32);
        if sw == 0 || sh == 0 {
            continue;
        }
        // x in 4-pixel columns; byte images start at plane `mode & 3`
        let col = l16(d) as i16 as i32;
        let (dx, dy) = shift(k);
        let sy = l16(d + 2) as i16 as i32 - cy + dy;
        let bytes = t == 1 || t == 3;
        let sx = col * 4 + if bytes { (mode & 3) as i32 } else { 0 } - wx + dx;
        if sx + sw * 4 + 4 <= 0 || sx >= w as i32 || sy + sh <= 0 || sy >= VIEW_H as i32 {
            continue;
        }
        if bytes && s >= mm.g16(0xE176) {
            continue;
        }
        if !bytes && mm.far(0x8E54u16.wrapping_add(s << 2)).is_none() {
            continue;
        }
        if (sx + sw * 4 <= cx as i32 || sx >= (cx + cw) as i32) && *STATS.get_or_init(|| std::env::var_os("JAZZ_WIDE_STATS").is_some()) {
            eprintln!("wide-side-sprite {s:#x}");
        }
        // the game puts the foreground back over the sprites, except late
        // ones (drawn after it), modes FDh+ and type-3 images (seg5:1499)
        let occludable = !late(k) && mode < 0xFD && t != 3;
        // See-through: this sprite shows on every second pixel behind the
        // foreground ("behind": only the rectangle holding the player's
        // centre, E184h / 4 + 4, E188h + 10h, as game.rs does)
        let see = SEE_SIDES.with(|c| c.get())
            && match see_mode() {
                2 => true,
                1 => {
                    let (pc, py) = ((mm.g16(0xE184) >> 2) as i16 as i32 + 4, mm.g16(0xE188) as i16 as i32 + 0x10);
                    let ly = l16(d + 2) as i16 as i32;
                    pc >= col && pc < col + sw && py >= ly && py < ly + sh
                }
                _ => false,
            };
        // the colour byte as seg5:18C3 uses it: 35h on byte images = the
        // "ghost" (the blink after a hit): GC function XOR with bit mask
        // 0Fh against the latches, which a read of VRAM offset 52h loaded
        // (the compiled sprite does not reload them), so the pixel is that
        // plane's latch byte with the low nibble XOR the sprite's; another
        // colour paints the shape in it (plane-mask images always, byte
        // images in modes 0..3: the hit flash); byte images in modes 4+
        // keep their own pixels
        let latch = mm.vram.get(0x52).copied().unwrap_or([0; 4]);
        let paint = |v: u8, dst: u8, plane: usize| -> u8 {
            let _ = dst;
            if colour == 0 {
                v
            } else if colour == 0x35 && bytes {
                let l = latch[plane];
                (l & 0xF0) | ((l ^ v) & 0x0F)
            } else if !bytes || mode < 4 {
                colour
            } else {
                v
            }
        };
        let mut put = |x: i32, y: i32, v: u8| {
            let (lx, ly) = (x + wx, y + cy);
            if (0..VIEW_H as i32).contains(&y) && (0..w as i32).contains(&x) && (all || (x as usize) < cx || x as usize >= cx + cw) && !(occludable && hidden(lx, ly) && !(see && (lx + ly) & 1 == 1)) {
                let o = y as usize * w + x as usize;
                out.pixels[o] = paint(v, out.pixels[o], (lx & 3) as usize);
            }
        };
        if bytes {
            for p in 0..4i32 {
                let plane = img + (p * (sw * sh + 1)) as u32;
                for r in 0..sh {
                    for c in 0..sw {
                        let v = mm.b(plane + (r * sw + c) as u32);
                        if v != 0xFE {
                            put(sx + c * 4 + p, sy + r, v);
                        }
                    }
                }
            }
        } else {
            // plane-mask bytes; the pixels are packed in the off-screen VRAM
            // cache at t, one 4-plane address per non-empty mask
            let mut si = t;
            for r in 0..sh {
                for c in 0..sw {
                    let mask = mm.b(img + (r * sw + c) as u32);
                    if mask == 0 {
                        continue;
                    }
                    let px = mm.vram.get(si as usize).copied().unwrap_or([0; 4]);
                    si = si.wrapping_add(1);
                    for p in 0..4 {
                        if mask >> p & 1 != 0 {
                            put(sx + c * 4 + p, sy + r, px[p as usize]);
                        }
                    }
                }
            }
        }
    }
}

/// Lines of level view above the status panel
pub const VIEW_LINES: usize = VIEW_H;

/// Smooth view: for each entry of draw list `b`, the offset (x, y) in
/// pixels from it to the matching entry of the previous list `a` (the same
/// object one game frame earlier), or None. Entries are matched greedily by
/// distance (at most 48 pixels), each entry of `a` used once.
pub fn match_lists(a: &[u8], a_count: u16, b: &[u8], b_count: u16) -> Vec<Option<(i32, i32)>> {
    let pos = |l: &[u8], k: usize| {
        let d = k << 3;
        let x = i16::from_le_bytes([l[d], l[d + 1]]) as i32 * 4;
        let y = i16::from_le_bytes([l[d + 2], l[d + 3]]) as i32;
        (x, y)
    };
    let (na, nb) = (a_count.min(0x80) as usize, b_count.min(0x80) as usize);
    let mut pairs = Vec::new();
    for j in 0..nb {
        let (bx, by) = pos(b, j);
        for i in 0..na {
            let (ax, ay) = pos(a, i);
            let d = (ax - bx).abs() + (ay - by).abs();
            if d <= 48 {
                pairs.push((d, i, j));
            }
        }
    }
    pairs.sort_unstable();
    let mut used_a = vec![false; na];
    let mut out = vec![None; nb];
    for (_, i, j) in pairs {
        if used_a[i] || out[j].is_some() {
            continue;
        }
        used_a[i] = true;
        let ((ax, ay), (bx, by)) = (pos(a, i), pos(b, j));
        out[j] = Some((ax - bx, ay - by));
    }
    out
}

/// Smooth view: the whole 320-wide level view drawn from the level data at
/// camera (cam_x, cam_y) with the draw-list sprites, each shifted by
/// `shift(k)`; the rows below the view are left as in `out` (the status
/// panel of the stock frame). False when the level data is not available.
pub fn render_view(out: &mut Frame, mm: &Mem, cam_x: i32, cam_y: i32, list: &[u8], count: u16, shift: &dyn Fn(usize) -> (i32, i32)) -> bool {
    render_view_mask(out, mm, cam_x, cam_y, list, count, shift, None)
}

/// `render_view`'s view pixels in `mask`: what was drawn there
pub const MASK_SKY: u8 = 0;
pub const MASK_TILE: u8 = 1;
pub const MASK_SPRITE: u8 = 2;

/// `render_view`, also telling per view pixel (320 x VIEW_LINES) whether
/// it shows the sky behind the tiles, a tile or a sprite
#[allow(clippy::too_many_arguments)]
pub fn render_view_mask(out: &mut Frame, mm: &Mem, cam_x: i32, cam_y: i32, list: &[u8], count: u16, shift: &dyn Fn(usize) -> (i32, i32), mask: Option<&mut Vec<u8>>) -> bool {
    let Some(map) = mm.far(0x8DF0) else { return false };
    if out.width != 320 || out.height <= VIEW_H {
        return false;
    }
    let mut gfx = [None; 256];
    for (i, g) in gfx.iter_mut().enumerate() {
        *g = mm.far(0x89E6u16.wrapping_add((i as u16) << 2));
    }
    for y in 0..VIEW_H {
        for x in 0..320 {
            out.pixels[y * 320 + x] = level_px(mm, map, &gfx, cam_x + x as i32, cam_y + y as i32);
        }
    }
    // the sprite's own interpolation shift moves with it
    let hidden = |lx: i32, ly: i32| foreground(mm, map, &gfx, lx, ly);
    let Some(mask) = mask else {
        sprites_occ(out, mm, list, count, cam_x, cam_y, 0, 0, true, shift, &hidden);
        return true;
    };
    let n = 320 * VIEW_LINES;
    mask.clear();
    mask.resize(n, MASK_TILE);
    for (i, m) in mask.iter_mut().enumerate() {
        let (x, y) = (cam_x + (i % 320) as i32, cam_y + (i / 320) as i32);
        if is_sky(mm, map, &gfx, x, y) {
            *m = MASK_SKY;
        }
    }
    // sprite pixels: a sprite was drawn there (compared with a copy, as
    // the sprite drawer has no per-pixel output)
    let before: Vec<u8> = out.pixels[..n].to_vec();
    for p in out.pixels[..n].iter_mut() {
        *p ^= 0x80;
    }
    let flipped: Vec<u8> = out.pixels[..n].to_vec();
    sprites_occ(out, mm, list, count, cam_x, cam_y, 0, 0, true, shift, &hidden);
    let mut touched = vec![false; n];
    for i in 0..n {
        touched[i] = out.pixels[i] != flipped[i];
    }
    out.pixels[..n].copy_from_slice(&before);
    sprites_occ(out, mm, list, count, cam_x, cam_y, 0, 0, true, shift, &hidden);
    for i in 0..n {
        if touched[i] || out.pixels[i] != before[i] {
            mask[i] = MASK_SPRITE;
        }
    }
    true
}

/// The foreground the game puts back over sprites (seg5:1499): tile types
/// 7Dh / kind 25h solid, 7Ch / kinds 26h 28h 2Dh where the tile has a pixel
fn foreground(mm: &Mem, map: u32, gfx: &[Option<u32>; 256], lx: i32, ly: i32) -> bool {
    if !(0..LEVEL_W).contains(&lx) || !(0..LEVEL_H).contains(&ly) {
        return false;
    }
    let cell = mm.cell(map, lx >> 5, ly >> 5);
    let t = (cell >> 8) & 0x7F;
    let kind = mm.g8(0xC550u16.wrapping_add(t << 5));
    if t == 0x7D || kind == 0x25 {
        return true;
    }
    if t == 0x7C || matches!(kind, 0x26 | 0x28 | 0x2D) {
        let Some(g) = gfx[(cell & 0xFF) as usize] else { return false };
        let row = g + (((ly & 31) as u32) << 5);
        let mut al = mm.b(row + (lx & 31) as u32);
        if al == 0xFF && lx & 3 != 0 {
            al = mm.b(row + (lx & 28) as u32);
        }
        return al != 0xFF;
    }
    false
}

/// See-through "always": the walls themselves half see-through. Over the
/// level view rows of `out` (picture x 0 = level x `wx`), every second
/// pixel (a checkerboard fixed to the level) of the foreground that still
/// shows the tile (no sprite drawn over it) becomes the row's backdrop
/// shade, as if the wall were not there; passages behind fake walls show.
pub fn reveal(out: &mut Frame, mm: &Mem, wx: i32, cy: i32) {
    if see_mode() != 2 {
        return;
    }
    let Some(map) = mm.far(0x8DF0) else { return };
    let mut gfx = [None; 256];
    for (i, g) in gfx.iter_mut().enumerate() {
        *g = mm.far(0x89E6u16.wrapping_add((i as u16) << 2));
    }
    let w = out.width;
    // the backdrop: the sky colour (`sky`: the row shade on type 2, 7Fh)
    // of the sky-gradient and water levels (type E428h 2, 3..7, 0Bh), else
    // the palette's darkest colour
    let shaded = matches!(mm.g8(0xE428), 2..=7 | 0x0B);
    let lum = |c: u32| (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255);
    let dark = (0..256).min_by_key(|&i| lum(out.palette[i])).unwrap_or(0) as u8;
    for y in 0..VIEW_H.min(out.height) {
        let ly = cy + y as i32;
        let shade = if shaded { sky(mm, ly) } else { dark };
        for x in 0..w {
            let lx = wx + x as i32;
            if (lx + ly) & 1 == 0 || !foreground(mm, map, &gfx, lx, ly) || !wall(mm, map, lx, ly) {
                continue;
            }
            let p = &mut out.pixels[y * w + x];
            if *p == level_px(mm, map, &gfx, lx, ly) {
                *p = shade;
            }
        }
    }
}

/// `reveal` shows walls only: foreground that hides sprites (7Ch / 7Dh,
/// kinds 25h 26h; not the colour effects 28h x-ray / 2Dh tint), can be
/// walked through (empty collision mask at [8DFCh] + 8 * tile: solid
/// platforms and floors stay) and has more of it above or below (a
/// one-cell-high strip is a walkway's front lip); as game.rs occluder_cell
fn wall(mm: &Mem, map: u32, lx: i32, ly: i32) -> bool {
    let occ = |cx: i32, cy: i32| {
        if !(0..LEVEL_W >> 5).contains(&cx) || !(0..LEVEL_H >> 5).contains(&cy) {
            return false;
        }
        let c = mm.cell(map, cx, cy);
        let t = (c >> 8) & 0x7F;
        let kind = mm.g8(0xC550u16.wrapping_add(t << 5));
        let mask = mm.g16(0x8DFC).wrapping_add((c & 0xFF) << 3);
        (matches!(t, 0x7C | 0x7D) || matches!(kind, 0x25 | 0x26)) && (0..8u16).all(|i| mm.g8(mask.wrapping_add(i)) == 0)
    };
    let (cx, cy) = (lx >> 5, ly >> 5);
    occ(cx, cy) && (occ(cx, cy - 1) || occ(cx, cy + 1))
}

/// The plain (not expanded) picture with `reveal` applied, when the last
/// capture describes it
pub fn reveal_front(front: &Frame, tap: &Tap, crtc_start: u16, frame_count: u64, mm: &Mem) -> Option<Frame> {
    if see_mode() != 2 || front.text_mode || front.width != 320 || front.height <= VIEW_H || tap.start != crtc_start || !tap.fresh(frame_count) {
        return None;
    }
    let mut out = front.clone();
    reveal(&mut out, mm, tap.cam_x as i32, tap.cam_y as i32);
    Some(out)
}

/// The level pixel at (x, y) is the sky shade (no tile pixel there)
fn is_sky(mm: &Mem, map: u32, gfx: &[Option<u32>; 256], x: i32, y: i32) -> bool {
    if !(0..LEVEL_W).contains(&x) || !(0..LEVEL_H).contains(&y) {
        return false;
    }
    let cell = mm.cell(map, x >> 5, y >> 5);
    let Some(g) = gfx[(cell & 0xFF) as usize] else { return true };
    let row = g + (((y & 31) as u32) << 5);
    let mut al = mm.b(row + (x & 31) as u32);
    if al == 0xFF && x & 3 != 0 {
        al = mm.b(row + (x & 28) as u32);
    }
    al == 0xFF || (al == 0x7F && cell & 0x8000 == 0)
}

/// Setup Show Coordinates: the label for a level frame ("L1.004 X200
/// Y1760": the level file LEVELl.0ww from E1D6h / E1D4h and the player's
/// pixel position E184h / E188h), or None outside levels
pub fn coords_label(ram: &[u8], tap: &Tap, front: &Frame, frame_count: u64) -> Option<String> {
    if !tap.valid || front.text_mode || front.height <= VIEW_H || !tap.fresh(frame_count) {
        return None;
    }
    let g = |o: u16| {
        let a = tap.dgroup as usize + o as usize;
        ram.get(a..a + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
    };
    Some(format!("L{}.{:03} X{} Y{}", g(0xE1D6), g(0xE1D4), g(0xE184) as i16, g(0xE188) as i16))
}

/// The label's pixels in a 3x5 font (digits, L X Y . - and space), 4 px per
/// character: put(x, y) for each lit pixel, from (0, 0)
pub fn label_pixels(text: &str, put: &mut dyn FnMut(i32, i32)) {
    for (i, ch) in text.chars().enumerate() {
        let rows: [u8; 5] = match ch {
            '0' => [7, 5, 5, 5, 7],
            '1' => [2, 6, 2, 2, 7],
            '2' => [7, 1, 7, 4, 7],
            '3' => [7, 1, 3, 1, 7],
            '4' => [5, 5, 7, 1, 1],
            '5' => [7, 4, 7, 1, 7],
            '6' => [7, 4, 7, 5, 7],
            '7' => [7, 1, 1, 2, 2],
            '8' => [7, 5, 7, 5, 7],
            '9' => [7, 5, 7, 1, 7],
            'L' => [4, 4, 4, 4, 7],
            'X' => [5, 5, 2, 5, 5],
            'Y' => [5, 5, 2, 2, 2],
            '.' => [0, 0, 0, 0, 2],
            '-' => [0, 0, 7, 0, 0],
            _ => [0; 5],
        };
        for (y, r) in rows.iter().enumerate() {
            for x in 0..3 {
                if r >> (2 - x) & 1 != 0 {
                    put(i as i32 * 4 + x, y as i32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths() {
        assert_eq!(width_for("4:3"), None);
        assert_eq!(width_for("square"), None);
        assert_eq!(width_for("16:10"), Some(384));
        assert_eq!(width_for("16:9"), Some(426));
        assert_eq!(width_for("21:9"), Some(568));
    }

    /// Outside a level the stock picture is shown unchanged, centred
    #[test]
    fn pillarbox_outside_levels() {
        let mut pal = [0x00FF_FFFFu32; 256];
        pal[5] = 0;
        let front = Frame { width: 320, height: 200, pixels: (0..64000).map(|i| (i % 251) as u8).collect(), palette: pal, text_mode: false };
        let ram = vec![0u8; 0x20000];
        let base = |_s: u16| 0u32;
        let vram = vec![[0u8; 4]; 16];
        let mm = Mem { ram: &ram, dgroup: 0x10000, vram: &vram, base: &base, map_copy: None };
        let out = compose(&front, 426, &Tap::new(0x10000), 0, 0, &mm);
        assert_eq!((out.width, out.height), (426, 200));
        for y in 0..200 {
            assert_eq!(&out.pixels[y * 426 + 53..y * 426 + 373], &front.pixels[y * 320..(y + 1) * 320]);
            assert!(out.pixels[y * 426..y * 426 + 53].iter().all(|&p| out.palette[p as usize] == 0));
        }
    }
}
