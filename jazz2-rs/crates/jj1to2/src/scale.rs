//! Scaled levels: a converted level and its tile set made `num/den` times
//! bigger (3/2: JJ2's jump is 126 px against JJ1's 88, so the gaps and the
//! head room of the JJ1 design are kept in proportion).
//!
//! Every layer is resampled pixel for pixel (nearest pixel), so an output
//! tile can be made of parts of up to 2x2 source tiles; equal results share
//! one tile. Animated source tiles make animated output tiles with the
//! frames composed in step. Events: those that cover their cell (one way,
//! belts, pushes, destructible scenery) go to every cell the source cell
//! overlaps; the others (objects, warps, the start) to the one cell under
//! the source cell's centre, floor(c * num/den + num/(2*den)); the engine
//! script maps such a cell back with floor(c * den/num).

use crate::j2::{self, Layer, Level, Tile, ANIM_TILE};
use std::collections::HashMap;

/// Event numbers that cover the whole cell
const AREA_EVENTS: [u32; 7] = [0x01, 0x0A, 0x0B, 0x0F, 0x10, 0xCE, 0xB9];

pub struct Scaled {
    pub level: Level,
    pub tiles: Vec<Tile>,
    /// The bosses' tile edits on the scaled sprite layer (JJ1_SCALE_EDITS):
    /// per output cell x, y, k, the k editable source cells (x << 6 | y)
    /// it shows, then 2^k tiles: bit i set = cell i edited
    pub edits: Vec<i32>,
}

/// The output cell that holds the centre of source cell `c`
pub fn point_cell(c: usize, num: usize, den: usize) -> usize {
    (2 * c * num + num) / (2 * den)
}

struct Builder<'a> {
    src: &'a [Tile],
    src_anims: &'a [Vec<u16>],
    tiles: Vec<Tile>,
    index: HashMap<Vec<u8>, u16>,
    anims: Vec<Vec<u16>>,
    anim_index: HashMap<Vec<u16>, u16>,
}

impl Builder<'_> {
    /// The static source tile a tile number shows in animation frame `f`
    fn frame(&self, t: u16, f: usize) -> u16 {
        if t & ANIM_TILE != 0 {
            let a = &self.src_anims[(t & !ANIM_TILE) as usize];
            if a.is_empty() {
                0
            } else {
                a[f % a.len()]
            }
        } else {
            t
        }
    }

    fn add(&mut self, t: Tile) -> u16 {
        let mut key = Vec::with_capacity(3 * 1024);
        key.extend_from_slice(&t.px);
        key.extend(t.opaque.iter().map(|&b| b as u8));
        key.extend(t.solid.iter().map(|&b| b as u8));
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        let i = self.tiles.len() as u16;
        self.tiles.push(t);
        self.index.insert(key, i);
        i
    }

    /// One output tile: `pick(x, y)` gives the source tile number, the
    /// pixel in it and the source cell column for each output pixel
    fn compose(&mut self, pick: &dyn Fn(usize, usize) -> (u16, usize, usize, usize), mode: Mode) -> u16 {
        self.compose_art(pick, None, None, mode)
    }

    /// `compose` with the art (not the collision) from `art` when given
    fn compose_art(
        &mut self,
        pick: &dyn Fn(usize, usize) -> (u16, usize, usize, usize),
        art: Option<&dyn Fn(usize, usize) -> (u16, usize, usize, usize)>,
        mask: Option<&dyn Fn(usize, usize) -> (u16, usize)>,
        mode: Mode,
    ) -> u16 {
        // frames: the longest animation among the parts (all start together)
        let mut n = 1;
        let mut any = false;
        for y in (0..32).step_by(31) {
            for x in (0..32).step_by(31) {
                let (t, _, _, _) = pick(x, y);
                if t & ANIM_TILE != 0 {
                    any = true;
                    n = n.max(self.src_anims[(t & !ANIM_TILE) as usize].len().max(1));
                }
            }
        }
        if let Some(art) = art {
            for y in 0..32 {
                for x in 0..32 {
                    let (t, _, _, _) = art(x, y);
                    if t & ANIM_TILE != 0 {
                        any = true;
                        n = n.max(self.src_anims[(t & !ANIM_TILE) as usize].len().max(1));
                    }
                }
            }
        }
        // split layers: animated parts (destructible) stay whole on the sprite layer
        let mode = match mode {
            Mode::MaskOnly if any => Mode::Full,
            Mode::Art(..) if any => return 0,
            m => m,
        };
        let mut frames = Vec::with_capacity(n);
        for f in 0..n {
            let mut out = Tile::empty();
            for y in 0..32 {
                for x in 0..32 {
                    let (t, p, cx, cy) = pick(x, y);
                    let (at, ap, acx, acy) = match art {
                        Some(a) => a(x, y),
                        None => (t, p, cx, cy),
                    };
                    if mode != Mode::MaskOnly {
                        let skip = matches!(mode, Mode::Art(g, ways) if group(acx, acy, ways) != g);
                        let s = self.frame(at, f) as usize;
                        if !skip && s != 0 && s < self.src.len() {
                            out.px[y * 32 + x] = self.src[s].px[ap];
                            out.opaque[y * 32 + x] = self.src[s].opaque[ap];
                        }
                    }
                    if !matches!(mode, Mode::Art(..)) {
                        let (t, p) = match mask {
                            Some(m) => m(x, y),
                            None => (t, p),
                        };
                        let s = self.frame(t, f) as usize;
                        if s != 0 && s < self.src.len() {
                            out.solid[y * 32 + x] = self.src[s].solid[p];
                        }
                    }
                }
            }
            frames.push(self.add(out));
        }
        if !any {
            return frames[0];
        }
        if let Some(&k) = self.anim_index.get(&frames) {
            return ANIM_TILE | k;
        }
        let k = self.anims.len() as u16;
        self.anims.push(frames.clone());
        self.anim_index.insert(frames, k);
        ANIM_TILE | k
    }
}

/// What a scaled layer keeps
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Full,
    /// collision only (art kept where animated)
    MaskOnly,
    /// art of one group of source cells (see `group`), no collision
    Art(usize, usize),
}

/// Split art layers: with 2 layers by source column parity; with 3 the
/// (even, even) and (odd, odd) cells alone, the rest (which meet only
/// corner to corner) together
fn group(cx: usize, cy: usize, ways: usize) -> usize {
    match (ways, cx % 2, cy % 2) {
        (2, p, _) => p,
        (_, 0, 0) => 0,
        (_, 1, 1) => 1,
        _ => 2,
    }
}

/// `keep`: cells whose art stays at its own size (the signs: JJ1 draws their
/// sprite over the tile, see `sign_cells`), at the place `jj1Place` puts a
/// sprite of the cell's size (its middle and bottom scaled); the rest of
/// the cells they cover show the tile's background colour (its corner
/// pixel), or nothing where that is clear. Their collision goes with the
/// art: the cell's mask at the sprite's place, open in the rest (JJ1 tests
/// the cell's mask, which the sign covers; a scaled one stood out of it).
fn scale_layer(b: &mut Builder, ly: &Layer, num: usize, den: usize, mode: Mode, keep: &[(usize, usize)], erase: &[Rect]) -> Layer {
    if !ly.used {
        return Layer::unused();
    }
    // a repeating layer needs a width (height) that scales to whole tiles
    let rep_x = if ly.tile_x && (ly.width * num) % den != 0 { den } else { 1 };
    let rep_y = if ly.tile_y && (ly.height * num) % den != 0 { den } else { 1 };
    let (sw, sh) = (ly.width * rep_x, ly.height * rep_y);
    let (w, h) = ((sw * num).div_ceil(den), (sh * num).div_ceil(den));
    let mut tiles = vec![0u16; w * h];
    for ty in 0..h {
        for tx in 0..w {
            let pick = |x: usize, y: usize| {
                let mut sx = ((tx * 32 + x) * den / num).min(sw * 32 - 1);
                let sy = ((ty * 32 + y) * den / num).min(sh * 32 - 1);
                // under a button's sprite: the background beside it, mirrored
                if let Some(r) = erase.iter().find(|r| r.contains(sx as i64, sy as i64)) {
                    sx = r.mirror(sx as i64).clamp(0, (sw * 32 - 1) as i64) as usize;
                }
                let (cx, cy) = ((sx / 32) % ly.width, (sy / 32) % ly.height);
                (ly.tiles[cy * ly.width + cx], (sy % 32) * 32 + sx % 32, sx / 32, sy / 32)
            };
            if keep.is_empty() {
                tiles[ty * w + tx] = b.compose(&pick, mode);
                continue;
            }
            let (src, anims) = (b.src, b.src_anims);
            let art = |x: usize, y: usize| {
                let (px, py) = ((tx * 32 + x) as i64, (ty * 32 + y) as i64);
                for &(kx, ky) in keep {
                    let ox = ((kx * 32 + 16) * num / den) as i64 - 16;
                    let oy = ((ky + 1) * 32 * num / den) as i64 - 32;
                    let (dx, dy) = (px - ox, py - oy);
                    if (0..32).contains(&dx) && (0..32).contains(&dy) {
                        let t = ly.tiles[ky * ly.width + kx];
                        let p = (dy * 32 + dx) as usize;
                        let s = if t & ANIM_TILE != 0 { anims[(t & !ANIM_TILE) as usize].first().copied().unwrap_or(0) } else { t } as usize;
                        if s != 0 && s < src.len() && src[s].opaque[p] {
                            return (t, p, kx, ky);
                        }
                    }
                }
                let r = pick(x, y);
                if keep.contains(&(r.2, r.3)) {
                    // the rest of the cell: the tile's background (its corner pixel) when it has one
                    let t = ly.tiles[r.3 * ly.width + r.2];
                    let s = if t & ANIM_TILE != 0 { anims[(t & !ANIM_TILE) as usize].first().copied().unwrap_or(0) } else { t } as usize;
                    if s != 0 && s < src.len() && src[s].opaque[0] {
                        return (t, 0, r.2, r.3);
                    }
                    return (0, 0, r.2, r.3);
                }
                r
            };
            let mask = |x: usize, y: usize| {
                let (px, py) = ((tx * 32 + x) as i64, (ty * 32 + y) as i64);
                for &(kx, ky) in keep {
                    let ox = ((kx * 32 + 16) * num / den) as i64 - 16;
                    let oy = ((ky + 1) * 32 * num / den) as i64 - 32;
                    let (dx, dy) = (px - ox, py - oy);
                    if (0..32).contains(&dx) && (0..32).contains(&dy) {
                        return (ly.tiles[ky * ly.width + kx], (dy * 32 + dx) as usize);
                    }
                }
                let r = pick(x, y);
                if keep.contains(&(r.2, r.3)) {
                    return (0, 0);
                }
                (r.0, r.1)
            };
            let near = keep.iter().any(|&(kx, ky)| {
                let (x0, y0) = (tx * 32 * den / num / 32, ty * 32 * den / num / 32);
                kx + 2 >= x0 && kx <= x0 + 2 && ky + 2 >= y0 && ky <= y0 + 2
            });
            tiles[ty * w + tx] = if near { b.compose_art(&pick, Some(&art), Some(&mask), mode) } else { b.compose(&pick, mode) };
        }
    }
    Layer { used: true, width: w, height: h, tiles, ..*ly }
}

/// `level` and its tile set `src` (tile 0 empty) made num/den times bigger
/// `edits`: source cells a boss may change (x, y, new tile) on the sprite layer
/// `keep`: sprite-layer cells whose art keeps its size (see `scale_layer`)
/// `erase`: the places of sprites drawn over their tile (the water-level
/// buttons): JJ1 hides the tile's own copy of it there; scaled it would show
/// beside the sprite, so the background beside it is put in its place
pub fn scale(level: &Level, src: &[Tile], num: usize, den: usize, edits: &[(usize, usize, u16)], keep: &[(usize, usize)], erase: &[Rect]) -> Result<Scaled, String> {
    match scale_with(level, src, num, den, false, edits, keep, erase) {
        Err(e) if !level.layers[5].used && !level.layers[6].used => {
            scale_with(level, src, num, den, true, edits, keep, erase).map_err(|e2| format!("{e}; split layers: {e2}"))
        }
        r => r,
    }
}

/// The edit table (see [`Scaled::edits`]): each output cell over an
/// editable source cell gets its tile for every combination of the
/// editable cells it shows being edited
fn edit_table(b: &mut Builder, ly: &Layer, num: usize, den: usize, edits: &[(usize, usize, u16)]) -> Vec<i32> {
    let new: HashMap<(usize, usize), u16> = edits.iter().map(|&(x, y, t)| ((x, y), t)).collect();
    let (w, h) = ((ly.width * num).div_ceil(den), (ly.height * num).div_ceil(den));
    let mut cells: Vec<(usize, usize)> = Vec::new();
    for &(cx, cy, _) in edits {
        let (x0, x1) = (cx * 32 * num / den / 32, ((cx + 1) * 32 * num / den - 1) / 32);
        let (y0, y1) = (cy * 32 * num / den / 32, ((cy + 1) * 32 * num / den - 1) / 32);
        for y in y0..=y1.min(h - 1) {
            for x in x0..=x1.min(w - 1) {
                if !cells.contains(&(x, y)) {
                    cells.push((x, y));
                }
            }
        }
    }
    let src_cell = |tx: usize, ty: usize, x: usize, y: usize| {
        let sx = ((tx * 32 + x) * den / num).min(ly.width * 32 - 1);
        let sy = ((ty * 32 + y) * den / num).min(ly.height * 32 - 1);
        (sx, sy)
    };
    let mut out = Vec::new();
    for (tx, ty) in cells {
        let mut keys: Vec<(usize, usize)> = Vec::new();
        for y in 0..32 {
            for x in 0..32 {
                let (sx, sy) = src_cell(tx, ty, x, y);
                let c = (sx / 32, sy / 32);
                if new.contains_key(&c) && !keys.contains(&c) {
                    keys.push(c);
                }
            }
        }
        out.extend([tx as i32, ty as i32, keys.len() as i32]);
        out.extend(keys.iter().map(|&(x, y)| (x << 6 | y) as i32));
        for mask in 0..1usize << keys.len() {
            let pick = |x: usize, y: usize| {
                let (sx, sy) = src_cell(tx, ty, x, y);
                let c = (sx / 32, sy / 32);
                let mut t = ly.tiles[c.1 * ly.width + c.0];
                if let Some(i) = keys.iter().position(|&k| k == c) {
                    if mask >> i & 1 != 0 {
                        t = new[&c];
                    }
                }
                (t, (sy % 32) * 32 + sx % 32, c.0, c.1)
            };
            out.push(b.compose(&pick, Mode::Full) as i32);
        }
    }
    out
}

/// `split`: the sprite layer keeps the collision (and animated tiles), its
/// art goes to layers 5 and 6 (by source column parity, fewer mixed tiles);
/// layer 5's own content moves to layer 7 (all at speed 1, same look)
fn scale_with(level: &Level, src: &[Tile], num: usize, den: usize, split: bool, edits: &[(usize, usize, u16)], keep: &[(usize, usize)], erase: &[Rect]) -> Result<Scaled, String> {
    let mut b = Builder {
        src,
        src_anims: &level.anims,
        tiles: vec![Tile::empty()],
        index: HashMap::new(),
        anims: Vec::new(),
        anim_index: HashMap::new(),
    };
    b.index.insert(
        {
            let t = Tile::empty();
            let mut k = t.px.to_vec();
            k.extend(t.opaque.iter().map(|&v| v as u8));
            k.extend(t.solid.iter().map(|&v| v as u8));
            k
        },
        0,
    );
    let mut per_layer = Vec::new();
    let layers: Vec<Layer> = level
        .layers
        .iter()
        .map(|ly| {
            let before = b.tiles.len();
            let k: &[(usize, usize)] = if std::ptr::eq(ly, &level.layers[3]) { keep } else { &[] };
            let e: &[Rect] = if std::ptr::eq(ly, &level.layers[3]) { erase } else { &[] };
            let l = scale_layer(&mut b, ly, num, den, if split && std::ptr::eq(ly, &level.layers[3]) { Mode::MaskOnly } else { Mode::Full }, k, e);
            per_layer.push(b.tiles.len() - before);
            l
        })
        .collect();
    let mut layers = layers;
    if split {
        // layers 5..7 behind the sprite layer: a parallax level's fill (5) moves to 7
        let ways = if level.layers[4].used { 2 } else { 3 };
        if ways == 2 {
            layers[6] = std::mem::replace(&mut layers[4], Layer::unused());
        }
        for g in 0..ways {
            layers[4 + g] = scale_layer(&mut b, &level.layers[3], num, den, Mode::Art(g, ways), keep, erase);
        }
        per_layer.push(b.tiles.len());
    }
    // the edits redraw the whole cell (split levels: their art is on other layers, so none)
    let edits = if split || edits.is_empty() { Vec::new() } else { edit_table(&mut b, &level.layers[3], num, den, edits) };
    let s = &level.layers[3];
    let o = &layers[3];
    let mut events = vec![0u32; o.width * o.height];
    for cy in 0..s.height {
        for cx in 0..s.width {
            let e = level.events[cy * s.width + cx];
            if e == 0 {
                continue;
            }
            if AREA_EVENTS.contains(&(e & 0xFF)) {
                let (mut x0, mut x1) = (cx * 32 * num / den / 32, ((cx + 1) * 32 * num / den - 1) / 32);
                let (mut y0, mut y1) = (cy * 32 * num / den / 32, ((cy + 1) * 32 * num / den - 1) / 32);
                if e & 0xFF == 0xCE {
                    // a straight tube: JJ2 snaps the player to the middle of the
                    // event's cell across the tube, so only the cells nearest the
                    // pipe's centre line (inside the source cell) hold it
                    let (xs, ys) = ((e >> 12) & 0x7F, (e >> 19) & 0x7F);
                    if xs == 0 && ys != 0 {
                        (x0, x1) = (point_cell(cx, num, den), point_cell(cx, num, den));
                    } else if ys == 0 && xs != 0 {
                        (y0, y1) = (point_cell(cy, num, den), point_cell(cy, num, den));
                    }
                }
                for y in y0..=y1.min(o.height - 1) {
                    for x in x0..=x1.min(o.width - 1) {
                        // a cell showing part of a one-way platform stays one-way (its
                        // mask would be solid with the other event, a tube's ceiling)
                        let c = &mut events[y * o.width + x];
                        if *c & 0xFF != 0x01 || e & 0xFF == 0x01 {
                            *c = e;
                        }
                    }
                }
            } else {
                let (x, y) = (point_cell(cx, num, den), point_cell(cy, num, den));
                if x < o.width && y < o.height {
                    events[y * o.width + x] = e;
                }
            }
        }
    }
    if b.tiles.len() + b.anims.len() > j2::TSF_MAX_TILES {
        return Err(format!("{} tiles + {} animated > 4096 (new tiles per layer {:?})", b.tiles.len(), b.anims.len(), per_layer));
    }
    if b.anims.len() > j2::TSF_MAX_ANIMS {
        return Err(format!("{} animated tiles > 256", b.anims.len()));
    }
    let tile_count = b.tiles.len();
    Ok(Scaled {
        level: Level {
            tsf: true,
            title: level.title.clone(),
            tileset: level.tileset.clone(),
            next: level.next.clone(),
            bonus: level.bonus.clone(),
            secret: level.secret.clone(),
            music: level.music.clone(),
            layers,
            events,
            tile_count,
            help: level.help.clone(),
            anims: b.anims,
        },
        tiles: b.tiles,
        edits,
    })
}

/// The level script of a scaled level: JJ1_SCALE (num, den) and the JJ1
/// tiles of the cells the bosses edit (JJ1_SCALE_TILES: key x << 6 | y,
/// tile; row 0Eh and cells (10h, 7), (12h, 7)), handed to the engine
/// first thing in onLevelLoad(). See jj1ScaleInit() in engine.asc.
/// `shots`: the destructible cells (shot_edits), when the edit table has them
pub fn script(src: &str, l: &crate::jj1::Level, num: usize, den: usize, edits: &[i32], shots: &[(usize, usize, u16)]) -> String {
    let mut cells: Vec<(usize, usize)> = (0..crate::jj1::MAP_W).map(|x| (x, 0x0E)).collect();
    cells.push((0x10, 7));
    cells.push((0x12, 7));
    let tiles: Vec<String> = cells
        .iter()
        .flat_map(|&(x, y)| [(x << 6 | y).to_string(), (l.cell(x, y) & 0xFF).to_string()])
        .collect();
    let consts = format!(
        "// scaled {num}/{den} (jj1to2 --scale): the engine converts at the JJ1 / JJ2 boundary\n\
         const array<int> JJ1_SCALE = {{{num},{den}}};\n\
         const array<int> JJ1_SCALE_TILES = {{{}}};\n\
         const array<int> JJ1_SCALE_EDITS = {{{}}};\n\
         const array<int> JJ1_SCALE_SHOT = {{{}}};\n\n",
        tiles.join(","),
        edits.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
        shots
            .iter()
            .flat_map(|&(x, y, t)| [(x << 6 | y).to_string(), (t as i32 - 1).to_string()])
            .collect::<Vec<_>>()
            .join(",")
    );
    let load = "void onLevelLoad() {\n";
    match src.find(load) {
        Some(i) => format!(
            "{}{consts}{load}    jj1ScaleInit(JJ1_SCALE, JJ1_SCALE_TILES, JJ1_SCALE_EDITS);\n    jj1ShotInit(JJ1_SCALE_SHOT);\n{}",
            &src[..i],
            &src[i + load.len()..]
        ),
        None => src.to_string(),
    }
}

/// The destructible cells (Destruct Scenery on an animated tile, see
/// convert.rs): x, y and the tile shot shows. A scaled map shows such a
/// cell in up to 4 cells that JJ2 breaks one by one; with these in the edit
/// table the script breaks the others too (JJ1_SCALE_SHOT, jj1ShotStep)
pub fn shot_edits(level: &Level) -> Vec<(usize, usize, u16)> {
    let s = &level.layers[3];
    let mut v = Vec::new();
    for y in 0..s.height {
        for x in 0..s.width {
            let t = s.tiles[y * s.width + x];
            if level.events[y * s.width + x] & 0xFF != 0xB9 || t & ANIM_TILE == 0 {
                continue;
            }
            if let Some(a) = level.anims.get((t & !ANIM_TILE) as usize) {
                if a.len() >= 2 && a[1] & ANIM_TILE == 0 {
                    v.push((x, y, a[1]));
                }
            }
        }
    }
    v
}

/// A sprite's place in map pixels (x0..x1, y0..y1)
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
    /// the background is to the left (else to the right)
    pub left: bool,
}

impl Rect {
    fn contains(&self, x: i64, y: i64) -> bool {
        self.x0 <= x && x < self.x1 && self.y0 <= y && y < self.y1
    }
    fn mirror(&self, x: i64) -> i64 {
        if self.left { 2 * self.x0 - 1 - x } else { 2 * self.x1 - 1 - x }
    }
}

/// The places of the water-level buttons (class 31) of a level (its sprite
/// at the first frame, as the script puts it: the cell's bottom less the
/// animation's height, then the frame's offsets)
pub fn button_rects(l: &crate::jj1::Level, sp: Option<&crate::jj1::Sprites>) -> Vec<Rect> {
    let Some(sp) = sp else { return Vec::new() };
    let mut v = Vec::new();
    for y in 0..crate::jj1::MAP_H {
        for x in 0..crate::jj1::MAP_W {
            let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
            if e == 0 || e >= l.templates.len() || l.templates[e].class() != 31 {
                continue;
            }
            let t = &l.templates[e].raw;
            let n = (if (t[8] as i8) < 0 { t[5] } else { t[6] }) as usize & 0x7F;
            let Some(r) = l.anims.get(n * 64..n * 64 + 64) else { continue };
            let s = r[7] as usize;
            let Some(im) = sp.sprites.get(s).and_then(|x| x.as_ref()) else { continue };
            if im.h == 0 {
                continue;
            }
            let w = (im.px.len() / im.h) as i64;
            let hx = r[0x1A].wrapping_add(sp.dx.get(s).copied().unwrap_or(0)) as i8 as i64 * 4;
            let hy = r[0x2D].wrapping_add(sp.dy.get(s).copied().unwrap_or(0)) as i8 as i64;
            let x0 = x as i64 * 32 + hx;
            let y0 = y as i64 * 32 + 32 - r[5] as i8 as i64 + hy;
            // the background: the side of the cell the sprite leaves free
            let left = x0 + w / 2 >= x as i64 * 32 + 16;
            v.push(Rect { x0, y0, x1: x0 + w, y1: y0 + im.h as i64, left });
        }
    }
    v
}

/// The cells of the checkpoint, exit and level-warp signs (classes 10, 27,
/// 41): JJ1 draws the sign's sprite over its tile, so the tile keeps the
/// sprite's size on a scaled map (else a bigger copy shows behind it)
pub fn sign_cells(l: &crate::jj1::Level) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    for y in 0..crate::jj1::MAP_H {
        for x in 0..crate::jj1::MAP_W {
            let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
            if e != 0 && e < l.templates.len() && matches!(l.templates[e].class(), 10 | 27 | 41) {
                v.push((x, y));
            }
        }
    }
    v
}

/// An unscaled level's script with its destructible cells (JJ1_SCALE_SHOT,
/// for jj1MeleeStep)
pub fn shot_script(src: &str, shots: &[(usize, usize, u16)]) -> String {
    if shots.is_empty() {
        return src.to_string();
    }
    let consts = format!(
        "const array<int> JJ1_SCALE_SHOT = {{{}}};\n\n",
        shots.iter().flat_map(|&(x, y, t)| [(x << 6 | y).to_string(), (t as i32 - 1).to_string()]).collect::<Vec<_>>().join(",")
    );
    let load = "void onLevelLoad() {\n";
    match src.find(load) {
        Some(i) => format!("{}{consts}{load}    jj1ShotInit(JJ1_SCALE_SHOT);\n{}", &src[..i], &src[i + load.len()..]),
        None => src.to_string(),
    }
}

/// The cells the level's bosses change (x, y, new JJ2 tile): the stomp
/// boss (behaviour 41) sets row 0Eh to tile 5, the machine boss (60) cell
/// (10h, 7) from A3h to A0h and (12h, 7) from A5h to A2h (engine.asc)
pub fn boss_edits(l: &crate::jj1::Level) -> Vec<(usize, usize, u16)> {
    let has = |kind: u8| {
        (0..crate::jj1::MAP_W).any(|x| {
            (0..crate::jj1::MAP_H).any(|y| {
                let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
                e != 0 && e < l.templates.len() && l.templates[e].kind() == kind
            })
        })
    };
    let tile = |x: usize, y: usize| (l.cell(x, y) & 0xFF) as u16;
    let mut v = Vec::new();
    if has(41) {
        for x in 0..crate::jj1::MAP_W {
            if tile(x, 0x0E) != 5 {
                v.push((x, 0x0E, 5 + 1));
            }
        }
    }
    if has(60) {
        if tile(0x10, 7) == 0xA3 {
            v.push((0x10, 7, 0xA0 + 1));
        }
        if tile(0x12, 7) == 0xA5 {
            v.push((0x12, 7, 0xA2 + 1));
        }
    }
    v
}
