//! JJ1 level -> JJ2 level + tileset.
//!
//! Exact: the map, every tile's pixels, the collision masks (JJ1 masks
//! are 8x8 grids of 4x4-pixel blocks, expanded to JJ2's per-pixel masks),
//! the sky / row-shade colours (baked into a background layer locked to
//! the level, as JJ1 indexes them by level row), start position, links.
//! Approximate: colours beyond the 150 free JJ2 palette slots (merged to
//! the nearest), objects (mapped to the closest JJ2 event by what touching
//! them does; behaviours and sprites come with the level script, phase 2),
//! palette cycling and water tint (JJ2 has no equivalent).

use crate::j2::{self, Tile};
use crate::jj1::{self, Level, MAP_H, MAP_W};
use std::collections::HashMap;

/// JJ2 indices that JJ2's own sprites use (taken from a reference tileset)
pub fn reserved(i: usize) -> bool {
    i < 96 || i >= 246
}

pub struct Out {
    pub j2l: Vec<u8>,
    pub j2t: Vec<u8>,
    pub notes: Vec<String>,
    /// the level's 128 JJ1 animations as one .j2a set
    pub j2a: Option<Vec<u8>>,
    /// the JJ2+ level script (the JJ1 actor engine's data and hooks)
    pub j2as: Option<String>,
}

/// The shared JJ1 actor engine (written once per output as <prefix>engine.asc)
pub const ENGINE: &str = include_str!("engine.asc");

/// JJ2 food events for the JJ1 score items (JJ2's event numbers around
/// them are not all food: 0x94-0x99 hold other objects, 0x97 the Queen boss)
const FOOD: [u8; 14] = [
    0x8D, 0x8E, 0x8F, 0x90, 0x91, 0x92, 0x93, // apple .. strawberry
    0x9A, 0x9B, 0x9C, 0x9D, 0x9E, 0x9F, 0xA0, // lemon .. lettuce
];

/// JJ2 events standing in for JJ1 enemies and springs; the script takes them over
const STAND_INS: [u8; 10] = [0x6C, 0x7F, 0x66, 0x6B, 0x75, 0x55, 0x56, 0x57, 0x2C, 0x80];

/// Currents (seg5:5d30 ProbePlayerEnvironment): the template of the cell at
/// the player's middle pushes when its behaviour is 25h / 26h (tubes), its
/// class 20h (wind) or, for a standing player, 1Ch (belts). Speeds: x byte
/// 8, y byte 16h (up when byte 17h is 1); byte 18h set forces them, else
/// the player is drawn toward them and can steer against it (seg5:7B9E).
/// Behaviours 19h / 25h / 26h never spawn an object (seg3 spawn), so these
/// cells are only the push. Some(0): no push, no event.
///
/// The JJ2 stand-ins: forced speeds a tube (CEh), class 1Ch a belt (0Ah /
/// 0Bh), class 20h wind (0Fh / 10h). Rising class 20h cells get nothing:
/// JJ2's float-up (14h) holds the player at the top until he leaves
/// sideways, and JJ1's way out is often too low for him (LEVEL0.003). A tube moves
/// as JJ1 does (seg5:7D09 / 8144): x at most 10 (the normal difficulty's
/// 14C8h), y pixel by pixel up to 12 + 1 rising, 8 + 1 falling (5 + 1 with
/// jump held, not done). JJ1 pushes a riding player into the pipe's wall
/// to no effect (and gravity still pulls him), which stops a JJ2 tube: the
/// axis toward a solid cell (`open` false) is left out, and a cell left
/// with no speed gets no event.
fn current_event(t: &jj1::Template, open: impl Fn(i32, i32) -> bool) -> Option<u32> {
    let lift = matches!(t.kind(), 0x25 | 0x26);
    if !lift && !(t.kind() == 0x19 && matches!(t.class(), 0x1C | 0x20)) {
        return None;
    }
    let xs = t.raw[8] as i8 as i32;
    let ys = if t.raw[0x17] == 1 { -(t.raw[0x16] as i32) } else { t.raw[0x16] as i32 };
    if t.raw[0x18] != 0 {
        let mut x = xs.clamp(-10, 10);
        let mut y = if ys < 0 { -(ys.max(-12) - 1).abs() } else if ys > 0 { ys.min(8) + 1 } else { 0 };
        if x != 0 && !open(x.signum(), 0) {
            x = 0;
        }
        if y != 0 && !open(0, y.signum()) {
            y = 0;
        }
        if x == 0 && y == 0 {
            return Some(0);
        }
        return Some(j2::event(0xCE, (x as u32 & 0x7F) | (y as u32 & 0x7F) << 7));
    }
    if lift {
        return Some(0);
    }
    Some(match (t.class(), xs, ys) {
        (0x1C, x, _) if x > 0 => j2::event(0x0A, x as u32),
        (0x1C, x, _) if x < 0 => j2::event(0x0B, -x as u32),
        (0x20, x, _) if x > 0 => j2::event(0x10, x as u32),
        (0x20, x, _) if x < 0 => j2::event(0x0F, (256 + x) as u32),
        _ => 0,
    })
}

/// A JJ1 spring of impulse `imp` (template byte 8; negative = up) as a JJ2
/// spring event: red, green or blue by the height it throws (an impulse of
/// -k rises 2 * sum(min(i, 12) + 1, i = 1..k) pixels; JJ2's springs rise 288,
/// 467 and 630, measured), on the ceiling when it pushes down. Only the
/// stand-in: with the level's script the JJ1 rule runs (jj1SpringTouch).
fn spring_event(imp: i8) -> u32 {
    let k = (imp as i32).unsigned_abs() as i32;
    let rise: i32 = (1..=k).map(|i| 2 * (i.min(12) + 1)).sum();
    let colour = if rise <= 340 { 0x55 } else if rise <= 480 { 0x56 } else { 0x57 };
    j2::event(colour, (imp > 0) as u32)
}

fn bytes_list(b: &[u8]) -> String {
    b.chunks(32)
        .map(|c| {
            c.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect::<Vec<_>>()
        .join(",\n    ")
}

/// <name>.j2as: the level's templates, animations and enemy cells for the
/// engine, and the JJ2+ hooks
#[allow(clippy::too_many_arguments)]
fn script(
    l: &Level,
    name: &str,
    prefix: &str,
    cells: &[(u32, u8)],
    wcells: &[(u32, u8)],
    rcells: &[(u32, u8)],
    sounds: &[String],
    slots: &[i32; 256],
    base: &[u8],
) -> String {
    let slot_list = slots
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join(",");
    let snd_req: String = sounds
        .iter()
        .filter(|f| !f.is_empty())
        .map(|f| format!("#pragma require \"{f}\"\n"))
        .collect();
    let snd = sounds
        .iter()
        .map(|f| format!("\"{f}\""))
        .collect::<Vec<_>>()
        .join(",");
    // seg1:01BA (the level init) sets each template's byte 14h to its own
    // number (1..7Eh): obj[14h] names an object's template, also for objects
    // made from a map cell (the file's byte is stale in some levels)
    let tdata: Vec<u8> = l
        .templates
        .iter()
        .enumerate()
        .flat_map(|(i, t)| {
            let mut r = t.raw;
            if (1..=0x7E).contains(&i) {
                r[0x14] = i as u8;
            }
            r
        })
        .collect();
    let mut c = cells.to_vec();
    c.sort();
    let cl = c
        .iter()
        .map(|(k, t)| format!("{k},{t}"))
        .collect::<Vec<_>>()
        .join(",");
    // hazard cells (7Eh, seg5:4AF6), in key order: x << 6 | y
    let hurt = (0..MAP_W)
        .flat_map(|x| (0..MAP_H).map(move |y| (x, y)))
        .filter(|&(x, y)| (l.cell(x, y) >> 8) & 0x7F == 0x7E)
        .map(|(x, y)| (x << 6 | y).to_string())
        .collect::<Vec<_>>()
        .join(",");
    let rp_cells = rcells
        .iter()
        .map(|(k, t)| format!("{k},{t}"))
        .collect::<Vec<_>>()
        .join(",");
    let wl_cells = wcells
        .iter()
        .map(|(k, t)| format!("{k},{t}"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "// {name}: JJ1 LEVEL{lv}.{w:03} (generated by jj1to2)\n\
#pragma require \"{prefix}engine.asc\"\n\
#pragma require \"{name}.j2a\"\n\
{snd_req}\
#include \"{prefix}engine.asc\"\n\n\
// event templates, 32 bytes each (C54Ch)\n\
const array<uint8> JJ1_T = {{\n    {t}}};\n\n\
// the level's animations, 64 bytes each (78DCh)\n\
const array<uint8> JJ1_A = {{\n    {a}}};\n\n\
// weapons, 14h bytes each (DE4Ch)\n\
const array<uint8> JJ1_W = {{\n    {wp}}};\n\n\
// movement paths, 200h bytes each (A536h; trailing zeros dropped)\n\
const array<uint8> JJ1_P = {{\n    {p}}};\n\n\
// level type (E428h) and water level (E180h, from the level header)\n\
const int JJ1_TYPE = {lt};\nconst int JJ1_WATER = {wl};\n\n\
// the header's 19h bytes read to E428h .. E20Eh (seg1 level init)\n\
const array<uint8> JJ1_MISC = {{{misc}}};\n\n\
// enemy cells: x << 6 | y, template\n\
const array<int> JJ1_CELLS = {{{cl}}};\n\n\
// the start cell (the player starts at its x * 32, y * 32 + 2 in JJ1)\n\
const array<int> JJ1_START = {{{sx},{sy}}};\n\n\
// cells that hurt (7Eh, seg5:4AF6), tested by the script: x << 6 | y\n\
const array<int> JJ1_HURT = {{{hurt}}};\n\n\
// water-level pickups (class 1Fh), drawn by the script: x << 6 | y, template\n\
const array<int> JJ1_WPICK = {{{wl_cells}}};\n\n\
// ripple overlays (behaviours 42 / 43), drawn by the script: x << 6 | y, template\n\
const array<int> JJ1_RIPPLE = {{{rp_cells}}};\n\n\
// sound slots 0..32 (PlaySound n): the .wav of each slot the level's\n\
// templates use (obj[15h])\n\
const array<string> JJ1_SND = {{{snd}}};\n\n\
// JJ2 events standing in for the enemies (taken over when the set loads)\n\
const array<uint8> JJ1_STANDINS = {{{si}}};\n\n\
// palette cycles: each JJ1 colour's own JJ2 palette entry (-1: not\n\
// cycled or not used) and the JJ1 base palette (517Ch, 8-bit RGB)\n\
const array<int> JJ1_SLOT = {{{slot_list}}};\n\
const array<uint8> JJ1_PAL = {{\n    {pal}}};\n\n\
void onLevelLoad() {{\n    jj1WaterInit(JJ1_TYPE, JJ1_WATER);\n    jj1Load(\"{name}.j2a\", JJ1_STANDINS);\n    jj1PickupsInit(JJ1_WPICK);\n    jj1RippleInit(JJ1_RIPPLE);\n    jj1SoundsInit(JJ1_SND);\n    jj1PaletteInit(JJ1_TYPE, JJ1_SLOT, JJ1_PAL);\n}}\nvoid onPlayer(jjPLAYER@ p) {{\n    jj1Player(p);\n}}\n",
        lv = l.level,
        w = l.world,
        lt = l.level_type,
        wl = l.water_level as i16,
        sx = l.start_x,
        sy = l.start_y,
        misc = l.misc.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
        t = bytes_list(&tdata),
        a = bytes_list(&l.anims),
        wp = bytes_list(&l.weapons),
        p = bytes_list(&l.paths[..l.paths.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1)]),
        pal = bytes_list(base),
        si = STAND_INS.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
    )
}

fn vga(p: &[u8], i: usize) -> [u8; 3] {
    let c = |v: u8| (v & 0x3F) << 2 | (v & 0x3F) >> 4;
    [c(p[i * 3]), c(p[i * 3 + 1]), c(p[i * 3 + 2])]
}

/// JJ1's row colour for level pixel row y (seg1:2F79, table 78E6h)
fn shade(l: &Level, y: usize) -> u8 {
    let row_col = |k: usize| ((k >> 1) % 100 + 0x9C) as u8;
    match l.level_type {
        2 => row_col(y),
        3..=7 | 0x0B => {
            let top = (l.water_level as i32 - 0xA7).max(0) as usize;
            if l.water_level as i16 > 0x7FF || y <= top {
                row_col(y)
            } else {
                0x7F
            }
        }
        _ => 0x7F,
    }
}

/// The level's song (LEVEL header text 0, e.g. "song3.psm") under the
/// output prefix: the module is copied as is. JJ2+ and Jazz2 Resurrection
/// play it through libopenmpt, which reads Epic MegaGames MASI PSM.
pub fn music_name(prefix: &str, song: &str) -> Option<String> {
    let s = song.trim().to_lowercase();
    (!s.is_empty()).then(|| format!("{prefix}{s}"))
}

pub fn names(prefix: &str, world: u16, level: u16) -> String {
    format!("{prefix}w{world:02}l{level}")
}

pub fn convert(
    l: &Level,
    b: &jj1::Blocks,
    spr: Option<&jj1::Sprites>,
    ref_pal: Option<&[[u8; 3]; 256]>,
    prefix: &str,
    next: Option<(u16, u16)>,
    secret: Option<(u16, u16)>,
    sounds: &[String],
    title: &str,
) -> Out {
    let mut notes = Vec::new();
    let name = names(prefix, l.world, l.level);
    // ---- tiles in JJ1 colours (u16: 0..255 colour, 256 = transparent)
    const CLEAR: u16 = 256;
    // colour keys: 0..255 palette 0, PAL1 + i palette 1
    const PAL1: u16 = 257;
    let colour = |k: usize| {
        if k >= PAL1 as usize {
            vga(&b.palette1, k - PAL1 as usize)
        } else {
            vga(&b.palette, k)
        }
    };
    let ntiles = b.tiles.len().min(0xF0);
    let solid = |t: usize, x: usize, y: usize| l.masks[t * 8 + (y >> 2)] >> (x >> 2) & 1 != 0;
    let mut tiles: Vec<(Vec<u16>, [bool; 1024])> = Vec::new();
    tiles.push((vec![CLEAR; 1024], [false; 1024])); // JJ2 tile 0 is empty
    let mut sm = [false; 1024];
    for t in 0..256 {
        let mut px = vec![CLEAR; 1024];
        if t < ntiles {
            for i in 0..1024 {
                px[i] = match b.tiles[t][i] {
                    0xFF | 0x7F => CLEAR,
                    v => v as u16,
                };
            }
        }
        for i in 0..1024 {
            sm[i] = solid(t, i % 32, i / 32);
        }
        tiles.push((px, sm));
    }
    // cells flagged 8000h show 7Fh pixels as colour 1Fh (not on type 0)
    let mut variant: HashMap<u8, u16> = HashMap::new();
    if l.level_type != 0 {
        for x in 0..MAP_W {
            for y in 0..MAP_H {
                let c = l.cell(x, y);
                let t = (c & 0xFF) as u8;
                if c & 0x8000 != 0
                    && (t as usize) < ntiles
                    && b.tiles[t as usize].contains(&0x7F)
                    && !variant.contains_key(&t)
                {
                    let mut px = tiles[t as usize + 1].0.clone();
                    for i in 0..1024 {
                        if b.tiles[t as usize][i] == 0x7F {
                            px[i] = 0x1F;
                        }
                    }
                    let m = tiles[t as usize + 1].1;
                    variant.insert(t, tiles.len() as u16);
                    tiles.push((px, m));
                }
            }
        }
    }
    // sky. Gradient levels (types 2..7, 0Bh, sky effects on, the default
    // detail) show rows of colours 9Ch+ whose DAC entries are rewritten
    // each frame (seg5 palette effects, fx 2): screen row s shows entry
    // c/3 + s/2 of the gradient (BLOCKS palette 1), c = camera y - 10. That
    // is a layer of 2-pixel gradient rows scrolling at 2/3 vertically and
    // not at all horizontally. Other levels show colour 7Fh.
    let gradient = matches!(l.level_type, 2..=7 | 0x0B);
    let mut sky_rows = Vec::new();
    if gradient {
        for k in 0..16 {
            let mut px = vec![0u16; 1024];
            for y in 0..32 {
                for x in 0..32 {
                    px[y * 32 + x] = PAL1 + (k * 16 + y / 2) as u16;
                }
            }
            tiles.push((px, [false; 1024]));
            sky_rows.push((tiles.len() - 1) as u16);
        }
    } else {
        let mut px = vec![0u16; 1024];
        for y in 0..32 {
            for x in 0..32 {
                px[y * 32 + x] = shade(l, y) as u16;
            }
        }
        tiles.push((px, [false; 1024]));
        sky_rows.push((tiles.len() - 1) as u16);
    }
    let mut main = vec![0u16; MAP_W * MAP_H];
    for x in 0..MAP_W {
        for y in 0..MAP_H {
            let c = l.cell(x, y);
            let t = (c & 0xFF) as u8;
            main[y * MAP_W + x] = if (t as usize) >= ntiles {
                0
            } else if c & 0x8000 != 0 && variant.contains_key(&t) {
                variant[&t]
            } else {
                t as u16 + 1
            };
        }
    }
    // palette parallax (type 8, seg6:0002 fx 8): every pixel of colour
    // 80h..BFh is 80h + (y & 7) * 8 + (x & 7) of its map position, and each
    // frame entry 80h + a * 8 + b gets the base colour 80h + i + j * 8 with
    // b = (camera x / 4 + i) & 7, a = (camera y / 4 + j) & 7. So those
    // pixels are windows onto the 8 x 8 block of base colours, tiled and
    // scrolling at 3/4 of the camera's speed: a background layer at 0.75
    // seen through holes in the tiles. Behind the holes' tiles a layer at
    // the main layer's speed keeps the sky colour (7Fh) where the tiles
    // were clear.
    let parallax = l.level_type == 8;
    let mut fill = vec![0u16; MAP_W * MAP_H];
    if parallax {
        let mut fill_of: HashMap<u16, u16> = HashMap::new();
        for k in 0..MAP_W * MAP_H {
            let t = main[k];
            let f = *fill_of.entry(t).or_insert_with(|| {
                let px: Vec<u16> = tiles[t as usize]
                    .0
                    .iter()
                    .map(|&v| if v == CLEAR { 0x7F } else { CLEAR })
                    .collect();
                if px.iter().all(|&v| v == CLEAR) {
                    return 0;
                }
                tiles.push((px, [false; 1024]));
                (tiles.len() - 1) as u16
            });
            fill[k] = f;
        }
        for (px, _) in tiles.iter_mut() {
            for v in px.iter_mut() {
                if (0x80..0xC0).contains(v) {
                    *v = CLEAR;
                }
            }
        }
        let mut px = vec![0u16; 1024];
        for y in 0..32 {
            for x in 0..32 {
                px[y * 32 + x] = (0x80 + (y & 7) * 8 + (x & 7)) as u16;
            }
        }
        tiles.push((px, [false; 1024]));
        sky_rows = vec![(tiles.len() - 1) as u16];
    }
    // ---- palette
    let mut pal = [[0u8; 3]; 256];
    let mut map = [0u8; 513];
    let mut used = [0usize; 513];
    for (px, _) in &tiles {
        for &v in px {
            if v != CLEAR {
                used[v as usize] += 1;
            }
        }
    }
    // the sprites' colours (palette 0) need places too
    if let Some(sp) = spr {
        for s in sp.sprites.iter().flatten() {
            for v in s.px.iter().flatten() {
                used[*v as usize] += 1;
            }
        }
    }
    if std::env::var_os("JJ1_BANDS").is_some() {
        let n = |a: usize, z: usize| (a..=z).filter(|&i| used[i] > 0).count();
        notes.push(format!(
            "bands: type {} 70-7E {} 80-9F {} A0-BF {} C0-DF {} F0-FE {} total {}",
            l.level_type,
            n(0x70, 0x7E),
            n(0x80, 0x9F),
            n(0xA0, 0xBF),
            n(0xC0, 0xDF),
            n(0xF0, 0xFE),
            (0..513).filter(|&i| used[i] > 0).count()
        ));
    }
    // colours whose palette entries JJ1 rewrites while the level runs
    // (seg6:0002 PaletteEffects): the 70h..7Eh cycle in every level, its
    // underwater twin F0h..FEh in water levels, the rotating bands of
    // types 8 (C0h..DFh), 9 (80h..DFh, 80h..9Fh with the camera) and 10
    // (80h..DFh); type 8's 80h..BFh is the parallax layer instead
    let mut cycled = [false; 256];
    for i in 0x70..=0x7E {
        cycled[i] = true;
    }
    if matches!(l.level_type, 3..=7 | 0x0B) {
        for i in 0xF0..=0xFE {
            cycled[i] = true;
        }
    }
    let bands: &[(usize, usize)] = match l.level_type {
        8 => &[(0xC0, 0xDF)],
        9 | 10 => &[(0x80, 0xDF)],
        _ => &[],
    };
    for &(a, z) in bands {
        for i in a..=z {
            cycled[i] = true;
        }
    }
    let mut slots = [-1i32; 256];
    match ref_pal {
        None | Some(_) => {
            let rp = ref_pal.copied();
            let mut free: Vec<usize> = match rp {
                Some(r) => {
                    pal = r;
                    (0..256).filter(|&i| !reserved(i)).collect()
                }
                None => (0..256).collect(),
            };
            let mut order: Vec<usize> = (0..513).filter(|&i| used[i] > 0).collect();
            // cycled colours first, each in a slot of its own (the script
            // rewrites those slots: nothing else may share them)
            order.sort_by_key(|&i| (!(i < 256 && cycled[i]), std::cmp::Reverse(used[i])));
            let mut merged = 0;
            let mut placed: Vec<usize> = Vec::new();
            for &i in &order {
                let c = colour(i);
                if i < 256 && cycled[i] {
                    if let Some(k) = free.iter().position(|&s| s == i).or(if free.is_empty() {
                        None
                    } else {
                        Some(0)
                    }) {
                        let s = free.remove(k);
                        pal[s] = c;
                        map[i] = s as u8;
                        slots[i] = s as i32;
                    } else {
                        notes.push(format!("no palette slot left for cycling colour {i:02X}h"));
                    }
                    continue;
                }
                // the same colour already placed (palette 1 repeats palette 0)
                if let Some(&s) = placed.iter().find(|&&s| pal[s] == c) {
                    map[i] = s as u8;
                    continue;
                }
                if let Some(k) = free.iter().position(|&s| s == i).or(if free.is_empty() {
                    None
                } else {
                    Some(0)
                }) {
                    let s = free.remove(k);
                    pal[s] = c;
                    map[i] = s as u8;
                    placed.push(s);
                } else {
                    // nearest of the colours already placed
                    let d = |a: [u8; 3], b: [u8; 3]| {
                        (0..3)
                            .map(|k| (a[k] as i32 - b[k] as i32).pow(2))
                            .sum::<i32>()
                    };
                    let s = *placed.iter().min_by_key(|&&s| d(pal[s], c)).unwrap();
                    map[i] = s as u8;
                    merged += 1;
                }
            }
            if merged > 0 {
                notes.push(format!(
                    "{} of {} colours merged to their nearest",
                    merged,
                    order.len()
                ));
            }
        }
    }
    let jtiles: Vec<Tile> = tiles
        .iter()
        .map(|(px, m)| {
            let mut t = Tile::empty();
            for i in 0..1024 {
                if px[i] != CLEAR {
                    t.px[i] = map[px[i] as usize];
                    t.opaque[i] = true;
                }
            }
            t.solid = *m;
            t
        })
        .collect();
    if jtiles.len() > j2::MAX_TILES {
        notes.push(format!("{} tiles > 1024", jtiles.len()));
    }
    let j2t = j2::tileset(
        &format!("JJ1 {}", name),
        &pal,
        &jtiles[..jtiles.len().min(j2::MAX_TILES)],
    );

    // ---- layers
    // foreground cells: seg5:5xxx redraws these tiles over the sprites
    // (events 7Ch/7Dh, and templates of kind 25h/26h, plus 28h/2Dh when
    // the detail option 148Ah is on, as by default): JJ2 layer 3, in
    // front of the sprites at the main layer's speed
    let mut front = vec![0u16; MAP_W * MAP_H];
    let mut nfront = 0;
    for x in 0..MAP_W {
        for y in 0..MAP_H {
            let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
            let kind = l.templates[e].kind();
            if e == 0x7C
                || e == 0x7D
                || (e != 0 && e < 0x7A && matches!(kind, 0x25 | 0x26 | 0x28 | 0x2D))
            {
                front[y * MAP_W + x] = main[y * MAP_W + x];
                nfront += 1;
            }
        }
    }
    let mut layers: Vec<j2::Layer> = (0..8).map(|_| j2::Layer::unused()).collect();
    if nfront > 0 {
        layers[2] = j2::Layer {
            used: true,
            width: MAP_W,
            height: MAP_H,
            tiles: front,
            speed: 1.0,
            speed_y: 1.0,
            tile_x: false,
            tile_y: false,
        };
    }
    layers[3] = j2::Layer {
        used: true,
        width: MAP_W,
        height: MAP_H,
        tiles: main,
        speed: 1.0,
        speed_y: 1.0,
        tile_x: false,
        tile_y: false,
    };
    let n = sky_rows.len();
    if parallax {
        layers[4] = j2::Layer {
            used: true,
            width: MAP_W,
            height: MAP_H,
            tiles: fill,
            speed: 1.0,
            speed_y: 1.0,
            tile_x: false,
            tile_y: false,
        };
        layers[7] = j2::Layer {
            used: true,
            width: 1,
            height: n,
            tiles: sky_rows,
            speed: 0.75,
            speed_y: 0.75,
            tile_x: true,
            tile_y: true,
        };
    } else {
        layers[7] = j2::Layer {
            used: true,
            width: 1,
            height: n,
            tiles: sky_rows,
            speed: 0.0,
            speed_y: if gradient { 2.0 / 3.0 } else { 0.0 },
            tile_x: true,
            tile_y: true,
        };
    }

    // ---- events
    let mut events = vec![0u32; MAP_W * MAP_H];
    let mut warps: HashMap<(u8, u8), u32> = HashMap::new();
    let mut unmapped: HashMap<(u8, u8), usize> = HashMap::new();
    // shootable tiles (behaviour 15h, seg8 bullet hits): the cell's tile
    // until hit, then tile [+16h]: a JJ2 animated tile of the two (speed 0)
    // under a Destruct Scenery event
    let mut anim_tiles: Vec<Vec<u16>> = Vec::new();
    let mut enemy_cells: Vec<(u32, u8)> = Vec::new();
    let mut water_cells: Vec<(u32, u8)> = Vec::new();
    let mut ripple_cells: Vec<(u32, u8)> = Vec::new();
    let mut anim_index: HashMap<(u16, u16), u16> = HashMap::new();
    for x in 0..MAP_W {
        for y in 0..MAP_H {
            let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
            if e == 0x7A {
                // the player rises through it (seg5: 3618h / 3642h): JJ2's one way,
                // unless a wall is right above: there a JJ2 player stops inside the
                // tile and is stuck (JJ1's point probes are not), and no one gets
                // through anyway
                let above = if y > 0 { l.cell(x, y - 1) } else { 0 };
                let tile = (above & 0xFF) as usize;
                let open = y == 0
                    || (above >> 8) & 0x7F == 0x7A
                    || l.masks[tile * 8..tile * 8 + 8].iter().all(|&b| b == 0);
                if open {
                    events[y * MAP_W + x] = j2::event(0x01, 0);
                }
                continue;
            }
            if e == 0 || e >= 0x7A {
                continue;
            }
            let t = l.templates[e];
            let diff: u32 = match t.rule() {
                0 | 1 => 0,
                3 | 4 | 5 => 1,
                _ => 2,
            };
            let open = |dx: i32, dy: i32| {
                let (cx, cy) = (x as i32 + dx, y as i32 + dy);
                cx >= 0
                    && cy >= 0
                    && (cx as usize) < MAP_W
                    && (cy as usize) < MAP_H
                    && {
                        let tile = (l.cell(cx as usize, cy as usize) & 0xFF) as usize;
                        l.masks[tile * 8..tile * 8 + 8].iter().all(|&b| b == 0)
                    }
            };
            if let Some(v) = current_event(&t, open) {
                if v != 0 {
                    events[y * MAP_W + x] = v | diff << 8;
                }
                continue;
            }
            let ev = match (t.class(), t.hp() > 0) {
                (0, true) => Some(
                    match {
                        enemy_cells.push(((x << 6 | y) as u32, e as u8));
                        t.kind()
                    } {
                        16 | 6 | 15 | 29 | 30 | 7 => j2::event(0x6C, 0), // fliers: bat
                        27 | 34 | 53 | 57 => j2::event(0x7F, 0),         // swimmers: fish
                        3 | 33 | 35 => j2::event(0x66, 0),               // chasers: lab rat
                        13 => j2::event(0x6B, 0),                        // climbers: sparks
                        _ => j2::event(0x75, 0),                         // walkers: turtle
                    },
                ),
                (8, _) => {
                    // bosses: the script runs them (hits, dying, the level's end)
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x75, 0))
                }
                (2, _) => Some(j2::event(0x48, 0)), // energy +8: carrot
                (3, _) => Some(j2::event(0x49, 0)), // full energy
                (4, _) => Some(j2::event(0x50, 0)), // extra life
                (5, _) => {
                    // jump +1 (seg5:31B8): the script runs it, on a silver coin
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x2C, 0))
                }
                (11, _) => Some(j2::event(0x3F, 0)), // gems
                (9, _) => Some(j2::event(0xE4, 0)), // +1 minute: stopwatch
                (10, _) => Some(j2::event(0x53, 0)), // checkpoint
                (12, _) => Some(j2::event(0x3D, 0)), // faster fire
                (13, _) => {
                    let n = warps.len() as u32;
                    let id = *warps.entry((t.p16(), t.p17())).or_insert(n);
                    Some(j2::event(0xE6, id)) // warp origin
                }
                (15, true) => Some(j2::event(0x36, 0)), // ammo crates
                (16, true) => Some(j2::event(0x39, 0)),
                (17, true) => Some(j2::event(0x38, 0)),
                (15, false) | (18, _) => Some(j2::event(0x22, 0)), // ammo
                (16, false) | (19, _) => Some(j2::event(0x25, 0)),
                (17, false) | (20, _) => Some(j2::event(0x24, 0)),
                (26, _) => Some(j2::event(0x58, 0)), // invincibility
                (27, _) => Some(j2::event(0x51, 0)), // exit sign
                (0x1D, _) | (0x2B, _) => {
                    // springs (seg5 object collisions): the script runs them
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(spring_event(t.raw[8] as i8))
                }
                (28, _) | (32, _) => Some(j2::event(FOOD[e % FOOD.len()], 0)), // score items: food
                // class 0 without hit points is collected (seg5:369D's
                // default: ApplyPickup's score and sound only): food too
                (0, false) if t.kind() == 0 => Some(j2::event(FOOD[e % FOOD.len()], 0)),
                (30, _) => Some(j2::event(0x26, 0)),                                     // TNT
                (1, _) | (33, _) | (36, _) | (38, _) => {
                    // the script runs them, on a silver coin: 1 the hurt
                    // blink for obj[16h] seconds (E204h), 33 / 36 the two-
                    // and four-ball shields (E20Ch / E456h; boxes to shoot),
                    // 38 takes the airboard away (E20Ah)
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x2C, 0))
                }
                (35, _) => Some(j2::event(0x3B, 0)), // airboard (E20Ah = 457h)
                (34, _) => Some(j2::event(0x44, 0)), // bird cage: the helper bird
                (37, _) => Some(j2::event(0x43, 0)), // bonus stage token
                (41, _) => Some(j2::event(0x1A, 0)), // warp to another level
                (c, _) if c != 0 && matches!(t.kind(), 42 | 43) => {
                    // behaviours 42 / 43 draw only a ripple overlay: the script
                    ripple_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(0)
                }
                (31, _) => {
                    // water-level pickup: no JJ2 event, the script draws it
                    water_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(0)
                }
                (7, _) if t.kind() != 0x15 && t.hp() < 0 => {
                    // seg5:369D counts hit points below 0 as touching, and a
                    // touched class 7 object clears its cell: gone at once
                    Some(0)
                }
                (6, _) if t.kind() != 0x15 => {
                    // platforms: the script runs and rides them, on a moth
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x80, 0))
                }
                (7, _) if t.kind() != 0x15 => {
                    // harmless objects: the script runs them, on a moth
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x80, 0))
                }
                (_, _)
                    if t.kind() == 0x15
                        && (t.p16() as usize) < ntiles
                        && anim_tiles.len() < 128 =>
                {
                    let cur = layers[3].tiles[y * MAP_W + x];
                    let res = t.p16() as u16 + 1;
                    let n = anim_tiles.len() as u16;
                    let k = *anim_index.entry((cur, res)).or_insert_with(|| {
                        anim_tiles.push(vec![cur, res]);
                        n
                    });
                    layers[3].tiles[y * MAP_W + x] = j2::ANIM_TILE | k;
                    Some(j2::event(0xB9, 0))
                }
                _ => None,
            };
            let ev = if ev.is_none()
                && t.class() == 0
                && matches!(t.kind(), 0x25 | 0x26 | 0x28 | 0x2D)
            {
                Some(0)
            } else {
                ev
            };
            match ev {
                Some(0) => {}
                Some(v) => events[y * MAP_W + x] = v | diff << 8,
                None => *unmapped.entry((t.class(), t.kind())).or_default() += 1,
            }
        }
    }
    for (&(tx, ty), &id) in &warps {
        let (tx, ty) = (tx as usize, ty as usize);
        if tx < MAP_W && ty < MAP_H {
            events[ty * MAP_W + tx] = j2::event(0xF0, id);
        }
    }
    let (sx, sy) = (l.start_x as usize, l.start_y as usize);
    if sx < MAP_W && sy < MAP_H {
        events[sy * MAP_W + sx] = j2::event(0x1D, 0); // Jazz
        if sx + 1 < MAP_W {
            events[sy * MAP_W + sx + 1] = j2::event(0x1E, 0); // Spaz
        }
    }
    if !unmapped.is_empty() {
        let mut v: Vec<_> = unmapped.into_iter().collect();
        v.sort();
        notes.push(format!(
            "objects left for the script (class,kind:cells): {}",
            v.iter()
                .map(|((c, k), n)| format!("{c},{k}:{n}"))
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    let lvl = j2::Level {
        title: title.to_string(),
        tileset: format!("{name}.j2t"),
        next: next.map(|(w, lv)| names(prefix, w, lv)).unwrap_or_default(),
        bonus: String::new(),
        secret: secret
            .map(|(w, lv)| names(prefix, w, lv))
            .unwrap_or_default(),
        music: music_name(prefix, &l.texts[0]).unwrap_or_default(),
        layers,
        events,
        tile_count: jtiles.len(),
        help: Vec::new(),
        anims: anim_tiles,
    };
    let j2a = spr.map(|sp| j2::anim_lib(&[anims(l, sp, &map)]));
    let base_rgb: Vec<u8> = (0..256).flat_map(|k| vga(&b.palette, k)).collect();
    let j2as = j2a.as_ref().map(|_| {
        script(
            l,
            &name,
            prefix,
            &enemy_cells,
            &water_cells,
            &ripple_cells,
            sounds,
            &slots,
            &base_rgb,
        )
    });
    Out {
        j2l: j2::level(&lvl),
        j2t,
        notes,
        j2a,
        j2as,
    }
}

/// The level's animation table (Level::anims) as JJ2 animations, same
/// numbers: frame j of animation k is sprite [+7+j] with its top-left at
/// the signed offsets [+1Ah+j] (4-pixel columns), [+2Dh+j] (pixels), to
/// which the loader (seg1:1F7F) adds the sprite file's per-sprite offsets
/// as bytes; frames naming no
/// loaded sprite (FFh, or past the file's count) are empty, FEh an empty
/// 32 x 32 box
fn anims(l: &Level, sp: &jj1::Sprites, map: &[u8; 513]) -> Vec<j2::Anim> {
    let count = sp.dx.len();
    (0..128)
        .map(|k| {
            let r = &l.anims[k * 64..k * 64 + 64];
            let n = (r[6] as usize).min(0x13);
            let frames = (0..n.max(1))
                .map(|j| {
                    let s = r[7 + j] as usize;
                    match sp
                        .sprites
                        .get(s)
                        .and_then(|x| x.as_ref())
                        .filter(|_| j < n && s <= count && s != 0xFF)
                    {
                        Some(im) => {
                            let ddx = sp.dx.get(s).copied().unwrap_or(0);
                            let ddy = sp.dy.get(s).copied().unwrap_or(0);
                            j2::Frame {
                                w: im.w,
                                h: im.h,
                                // x offsets are in 4-pixel columns (mode X), y in pixels
                                hot: (
                                    r[0x1A + j].wrapping_add(ddx) as i8 as i16 * 4,
                                    r[0x2D + j].wrapping_add(ddy) as i8 as i16,
                                ),
                                px: im
                                    .px
                                    .iter()
                                    .map(|p| p.map_or(0, |c| map[c as usize]))
                                    .collect(),
                            }
                        }
                        // FEh: the invisible 8 x 20h box level init sets (A19Ch / A2C2h)
                        None if j < n && s == 0xFE => j2::Frame {
                            w: 32,
                            h: 32,
                            hot: (r[0x1A + j] as i8 as i16 * 4, r[0x2D + j] as i8 as i16),
                            px: vec![0; 32 * 32],
                        },
                        None => j2::Frame {
                            w: 1,
                            h: 1,
                            hot: (0, 0),
                            px: vec![0],
                        },
                    }
                })
                .collect();
            j2::Anim { fps: 10, frames }
        })
        .chain(std::iter::once(raw_sprites(sp, map)))
        .collect()
}

/// animation 128: every loaded sprite as frame s, for the sprites the
/// actor code puts straight into the sprite list (E66Ah: chain links,
/// hubs, bridge planks), at the sprite file's own offsets
fn raw_sprites(sp: &jj1::Sprites, map: &[u8; 513]) -> j2::Anim {
    let frames = sp
        .sprites
        .iter()
        .enumerate()
        .map(|(s, im)| match im {
            Some(im) => j2::Frame {
                w: im.w,
                h: im.h,
                hot: (
                    sp.dx.get(s).copied().unwrap_or(0) as i8 as i16 * 4,
                    sp.dy.get(s).copied().unwrap_or(0) as i8 as i16,
                ),
                px: im
                    .px
                    .iter()
                    .map(|p| p.map_or(0, |c| map[c as usize]))
                    .collect(),
            },
            None => j2::Frame {
                w: 1,
                h: 1,
                hot: (0, 0),
                px: vec![0],
            },
        })
        .collect::<Vec<_>>();
    let frames = if frames.is_empty() {
        vec![j2::Frame {
            w: 1,
            h: 1,
            hot: (0, 0),
            px: vec![0],
        }]
    } else {
        frames
    };
    j2::Anim { fps: 10, frames }
}
