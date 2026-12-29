//! JJ1 level -> JJ2 level + tileset.
//!
//! Exact: the map, every tile's pixels, the collision masks (JJ1 masks
//! are 8x8 grids of 4x4-pixel blocks, expanded to JJ2's per-pixel masks;
//! except slopes, see smooth_slope(), and one-way ends over slopes),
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
    /// the level j2l was written from (the boss rush writes copies with another next level)
    pub level: j2::Level,
    /// the tile set j2t was written from, its palette and title (for scale.rs)
    pub tiles: Vec<j2::Tile>,
    pub palette: [[u8; 3]; 256],
    pub tileset_title: String,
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
/// Speeds of a tube event (0, 0 for none).
fn tube_speed(e: u32) -> (i32, i32) {
    if e & 0xFF != 0xCE {
        return (0, 0);
    }
    let s = |v: u32| if v & 0x40 != 0 { v as i32 - 128 } else { v as i32 };
    (s((e >> 12) & 0x7F), s((e >> 19) & 0x7F))
}

/// A pipe's corner cell often has no tube (W01L0 (127,1): the cell past
/// the up pipe's end, under the ceiling, with the left pipe beside it).
/// JJ1's wider probes reach the next pipe; JJ2 snaps the player to the
/// pipe's middle and he stops. A free cell with no event that a tube runs
/// into, and exactly one tube running out of it sideways, gets that tube.
fn tube_corners(events: &mut [u32], l: &jj1::Level) {
    let at = |x: i32, y: i32| -> u32 {
        if x < 0 || y < 0 || x as usize >= MAP_W || y as usize >= MAP_H {
            0
        } else {
            events[y as usize * MAP_W + x as usize]
        }
    };
    let mut fill = Vec::new();
    for y in 0..MAP_H as i32 {
        for x in 0..MAP_W as i32 {
            if at(x, y) != 0 {
                continue;
            }
            let tile = (l.cell(x as usize, y as usize) & 0xFF) as usize;
            if !l.masks[tile * 8..tile * 8 + 8].iter().all(|&b| b == 0) {
                continue;
            }
            const D: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
            // a neighbour at -d running along d comes in
            let into = D.iter().find(|&&(dx, dy)| {
                let (sx, sy) = tube_speed(at(x - dx, y - dy));
                (dx != 0 && sx.signum() == dx) || (dy != 0 && sy.signum() == dy)
            });
            let Some(&(ix, iy)) = into else { continue };
            // the way on is not a tube; one side tube runs away from here
            if tube_speed(at(x + ix, y + iy)) != (0, 0) {
                continue;
            }
            let out: Vec<u32> = D
                .iter()
                .filter(|&&(dx, dy)| dx * ix + dy * iy == 0)
                .map(|&(dx, dy)| (at(x + dx, y + dy), dx, dy))
                .filter(|&(e, dx, dy)| {
                    let (sx, sy) = tube_speed(e);
                    (dx != 0 && sx.signum() == dx) || (dy != 0 && sy.signum() == dy)
                })
                .map(|(e, _, _)| e)
                .collect();
            if out.len() == 1 {
                fill.push((y as usize * MAP_W + x as usize, out[0]));
            }
        }
    }
    for (i, e) in fill {
        events[i] = e;
    }
}

/// A funnel: tubes on both sides of up to 4 free cells push into them and
/// the same way along (W05L0 (52..54, 9..42): right and up, nothing, left
/// and up; (80..83, 4..)).
/// JJ1's player box touches both sides, the pushes across cancel and he
/// rises up the middle; JJ2 reads the cell under him only and he fell. The
/// free cells get the push along (the weaker of the two); a cell holding a
/// pickup keeps it, and the player coasts through it. A cell holding the
/// airboard trigger (class 26h) is taken: it means nothing in a tube. In
/// the funnel's top row the sides push across only (a ceiling over them):
/// there the middle gets the sides' push along from the row below, else
/// the player bounced from side to side there for good (W05L0 (53,9)).
/// Also a lift's half pushing into its wall (see below).
fn tube_funnels(events: &mut [u32], l: &jj1::Level) {
    let at = |x: i32, y: i32| -> u32 {
        if x < 0 || y < 0 || x as usize >= MAP_W || y as usize >= MAP_H {
            0
        } else {
            events[y as usize * MAP_W + x as usize]
        }
    };
    let weaker = |a: i32, b: i32| if a.abs() <= b.abs() { a } else { b };
    // free (no mask); a free cell holding nothing or the airboard trigger may be filled
    let free = |x: i32, y: i32| {
        let tile = (l.cell(x as usize, y as usize) & 0xFF) as usize;
        l.masks[tile * 8..tile * 8 + 8].iter().all(|&b| b == 0)
    };
    let trigger = |x: i32, y: i32| {
        let ne = ((l.cell(x as usize, y as usize) >> 8) & 0x7F) as usize;
        ne != 0 && ne < 0x7A && ne < l.templates.len() && l.templates[ne].class() == 0x26
    };
    let mut fill = Vec::new();
    for y in 0..MAP_H as i32 {
        for x0 in 0..MAP_W as i32 {
            // across: a tube pushing right, up to 4 free cells, a tube pushing left
            let a = at(x0, y);
            let (ax, ay) = tube_speed(a);
            if ax <= 0 {
                continue;
            }
            let mut xb = x0 + 1;
            while xb < MAP_W as i32 && xb - x0 <= 5 && tube_speed(at(xb, y)) == (0, 0) && free(xb, y) {
                xb += 1;
            }
            if xb == x0 + 1 || xb - x0 > 5 || xb >= MAP_W as i32 {
                continue;
            }
            // one side only, a wall on the other (the funnel's foot beside its way
            // in, W05L0 (53, 60..61)): one cell gets the side's push up
            if tube_speed(at(xb, y)) == (0, 0) {
                if xb == x0 + 2 && ay < 0 && (at(x0 + 1, y) == 0 || trigger(x0 + 1, y)) {
                    fill.push((y as usize * MAP_W + x0 as usize + 1, (a & !(0xFFFFF << 12)) | (ay as u32 & 0x7F) << 19));
                }
                continue;
            }
            let (bx, by) = tube_speed(at(xb, y));
            if bx >= 0 {
                continue;
            }
            let v = if ay != 0 && ay.signum() == by.signum() {
                weaker(ay, by)
            } else if ay == 0 && by == 0 {
                // the top row: the sides' push along from the row below
                let ((_, cy), (_, dy)) = (tube_speed(at(x0, y + 1)), tube_speed(at(xb, y + 1)));
                if cy < 0 && dy < 0 { weaker(cy, dy) } else { continue }
            } else {
                continue;
            };
            for x in x0 + 1..xb {
                if at(x, y) == 0 || trigger(x, y) {
                    fill.push((y as usize * MAP_W + x as usize, (a & !(0xFFFFF << 12)) | (v as u32 & 0x7F) << 19));
                }
            }
        }
    }
    for y in 0..MAP_H as i32 {
        for x in 1..MAP_W as i32 - 1 {
            // the foot's mirror: a wall, one free cell, a tube pushing left and up
            let b = at(x + 1, y);
            let (bx, by) = tube_speed(b);
            if bx < 0 && by < 0 && free(x, y) && !free(x - 1, y) && tube_speed(at(x - 1, y)) == (0, 0)
                && (at(x, y) == 0 || trigger(x, y)) {
                fill.push((y as usize * MAP_W + x as usize, (b & !(0xFFFFF << 12)) | (by as u32 & 0x7F) << 19));
            }
        }
    }
    for y in 0..MAP_H as i32 {
        for x in 0..MAP_W as i32 {
            // along: one free cell between a tube pushing down and one pushing up
            if at(x, y) != 0 || !free(x, y) {
                continue;
            }
            let (a, b) = (at(x, y - 1), at(x, y + 1));
            let ((ax, ay), (bx, by)) = (tube_speed(a), tube_speed(b));
            if ay > 0 && by < 0 && ax != 0 && ax.signum() == bx.signum() {
                let v = weaker(ax, bx);
                fill.push((y as usize * MAP_W + x as usize, (a & !(0xFFFFF << 12)) | (v as u32 & 0x7F) << 12));
            }
        }
    }
    for y in 0..MAP_H as i32 {
        for x in 0..MAP_W as i32 {
            // a two-wide lift whose halves push apart (W05L1 (99, 100), left and
            // right): the half against a wall lost its push (into the wall) and
            // held the player under the lift's ceiling for good. It gets the other
            // half's push, out to the open side.
            let (ax, ay) = tube_speed(at(x, y));
            if ax != 0 || ay == 0 {
                continue;
            }
            for d in [-1i32, 1] {
                let b = at(x - d, y);
                let (bx, by) = tube_speed(b);
                let wall = x + d < 0 || x + d >= MAP_W as i32 || !free(x + d, y);
                if bx.signum() == -d && by.signum() == ay.signum() && wall {
                    fill.push((y as usize * MAP_W + x as usize, (at(x, y) & !(0x7F << 12)) | (bx as u32 & 0x7F) << 12));
                    break;
                }
            }
        }
    }
    for (i, e) in fill {
        events[i] = e;
    }
}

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
        // belts sit in the rider's own row (JJ2's belt is read under his feet,
        // so it never ran; scaled, the row under him had it at JJ1's raw speed,
        // 35 px a frame): JJ2's wind, read at his box, at about JJ1's pull
        // (W05L0 (54, 62), speed 1Eh: up to 5 px a frame standing, 2 against
        // a walk; wind 4 is 2.3 px a frame)
        (0x1C, x, _) if x > 0 => j2::event(0x10, ((x + 4) / 8).max(1) as u32),
        (0x1C, x, _) if x < 0 => j2::event(0x0F, (256 - ((-x + 4) / 8).max(1)) as u32),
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
    masks: &[i32],
    secret_name: Option<&str>,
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
    // cells under a difficulty rule (template +0, seg5:4682), in key order:
    // (x << 6 | y) << 3 | rule
    let rules = (0..MAP_W)
        .flat_map(|x| (0..MAP_H).map(move |y| (x, y)))
        .filter_map(|(x, y)| {
            let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
            let r = if e != 0 && e < 0x7A { l.templates[e].rule() } else { 0 };
            (r != 0).then(|| ((x << 6 | y) << 3 | r as usize).to_string())
        })
        .collect::<Vec<_>>()
        .join(",");
    let secret_name = secret_name.map(|n| format!("\"{n}\"")).unwrap_or_default();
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
const int JJ1_TYPE = {lt};\nconst int JJ1_WATER = {wl};\n// the dark version of a type 0Bh level (jj1Dark(); the light one is JJ1's\n// look without the fade)\nconst bool JJ1_DARK = false;\n\n\
// the header's 19h bytes read to E428h .. E20Eh (seg1 level init)\n\
const array<uint8> JJ1_MISC = {{{misc}}};\n\n\
// enemy cells: x << 6 | y, template\n\
const array<int> JJ1_CELLS = {{{cl}}};\n\n\
// the start cell (the player starts at its x * 32, y * 32 + 2 in JJ1)\n\
const array<int> JJ1_START = {{{sx},{sy}}};\n\n\
// cells that hurt (7Eh, seg5:4AF6), tested by the script: x << 6 | y\n\
const array<int> JJ1_HURT = {{{hurt}}};\n\n\
// cells whose template has a difficulty rule (+0: shown when rule <= E41Ch,\n\
// 3 easy, 4 medium, 5 easy or medium only; seg5:4682): (x << 6 | y) << 3 | rule\n\
const array<int> JJ1_RULES = {{{rules}}};\n\n\
// the level the level-warp sign (class 41) leads to\n\
const array<string> JJ1_SECRET = {{{secret_name}}};\n\n\
// water-level pickups (class 1Fh), drawn by the script: x << 6 | y, template\n\
const array<int> JJ1_WPICK = {{{wl_cells}}};\n\n\
// ripple overlays (behaviours 42 / 43), drawn by the script: x << 6 | y, template\n\
const array<int> JJ1_RIPPLE = {{{rp_cells}}};\n\n\
// sound slots 0..32 (PlaySound n): the .wav of each slot the level's\n\
// templates use (obj[15h])\n\
const array<string> JJ1_SND = {{{snd}}};\n\n\
// cells whose JJ2 mask differs from JJ1's (slopes, low ceilings, one-way\n\
// ends) and the one-way cells: x << 6 | y, the JJ2 tile there, JJ1's 8 mask rows. The actors\n\
// test JJ1's (seg9:0002) while the cell keeps that tile\n\
const array<int> JJ1_MASKS = {{{mk}}};\n\n\
// JJ2 events standing in for the enemies (taken over when the set loads)\n\
const array<uint8> JJ1_STANDINS = {{{si}}};\n\n\
// palette cycles: each JJ1 colour's own JJ2 palette entry (-1: not\n\
// cycled or not used) and the JJ1 base palette (517Ch, 8-bit RGB)\n\
const array<int> JJ1_SLOT = {{{slot_list}}};\n\
const array<uint8> JJ1_PAL = {{\n    {pal}}};\n\n\
void onLevelLoad() {{\n    jj1WaterInit(JJ1_TYPE, JJ1_WATER);\n    jj1Load(\"{name}.j2a\", JJ1_STANDINS);\n    jj1RulesInit(JJ1_RULES);\n    jj1PickupsInit(JJ1_WPICK);\n    jj1RippleInit(JJ1_RIPPLE);\n    jj1SoundsInit(JJ1_SND);\n    jj1MasksInit(JJ1_MASKS);\n    jj1PaletteInit(JJ1_TYPE, JJ1_SLOT, JJ1_PAL);\n}}\nvoid onPlayer(jjPLAYER@ p) {{\n    jj1Player(p);\n}}\n",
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
        mk = masks.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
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
    // colour keys: 0..255 palette 0, PAL1 + i the sky (palettes 1 and 3)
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
        smooth_slope(&l.masks[t * 8..t * 8 + 8], &mut sm);
        if checker_mask(&l.masks[t * 8..t * 8 + 8]) {
            // a checkerboard band (a rope): its rows made whole, the cell one way (below)
            for (r, &bits) in l.masks[t * 8..t * 8 + 8].iter().enumerate() {
                if bits != 0 {
                    sm[r * 128..r * 128 + 128].fill(true);
                }
            }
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
        // palette 1, palette 3, palette 1 again (the copy at 4E7Ch): a
        // camera at y reads entries y/3 .. y/3+99, so as deep as the
        // lowest used row needs (the whole 768 would crowd out tile
        // colours where nothing is down there)
        let low = (0..MAP_H)
            .rev()
            .find(|&y| (0..MAP_W).any(|x| l.cell(x, y) & 0xFF != 0))
            .unwrap_or(MAP_H - 1);
        let entries = ((low + 1) * 32 / 3 + 110).min(768);
        for k in 0..(entries + 15) / 16 {
            let mut px = vec![0u16; 1024];
            for y in 0..32 {
                for x in 0..32 {
                    px[y * 32 + x] = PAL1 + ((k * 16 + y / 2) % 512) as u16;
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
    // A one-way platform (7Ah) ending where a slope rises out from under
    // it: JJ2's ground movement treats one-way tiles as solid for the whole
    // body while not rising (Downwards = speed.y >= 0), so a player walking
    // up the slope hits the platform's end with its head and stops (JJ1
    // only tests the feet). That end cell gets a copy of its tile without
    // a mask.
    let mut unmasked: HashMap<u16, u16> = HashMap::new();
    for y in 0..MAP_H {
        for x in 0..MAP_W {
            let c = l.cell(x, y);
            if (c >> 8) & 0x7F != 0x7A || main[y * MAP_W + x] == 0 {
                continue;
            }
            let dir = |cx: usize| slope_dir(&l.masks[(l.cell(cx, y) & 0xFF) as usize * 8..][..8]);
            let under = (x + 1 < MAP_W && dir(x + 1) > 0) || (x > 0 && dir(x - 1) < 0);
            if !under {
                continue;
            }
            let t = main[y * MAP_W + x];
            let v = *unmasked.entry(t).or_insert_with(|| {
                tiles.push((tiles[t as usize].0.clone(), [false; 1024]));
                (tiles.len() - 1) as u16
            });
            main[y * MAP_W + x] = v;
            notes.push(format!("one-way end ({x},{y}) over a slope: no mask"));
        }
    }
    // Low ceilings. JJ1 tests walls only 8 and 18 pixels below the top of
    // the player (the feet are at 31), so it walks under a ceiling 24
    // pixels above the floor with its head inside the ceiling's tiles.
    // JJ2's hitbox is solid all over (28 pixels high, Reforged 30), so
    // those tunnels are tight or closed, and JJ2's player is drawn taller
    // than JJ1's (Lori's ears about 47 pixels above the feet). Where a
    // column has 24..55 free pixels between ceiling and floor, the
    // ceiling's lowest pixels lose their mask until 56 are free (a hard
    // minimum that clears the drawn player), if 4 or more of the ceiling stay; a ceiling thinner
    // than that gives what it can and the floor below loses the rest (if 4
    // or more of it stay). The art stays (moving it column by column
    // broke ledges and fringes into steps). A second scan
    // takes shootable cells as open, for the tunnels behind them. The
    // cells changed get copies of their tiles (shared when equal).
    // JJ1_NO_CEILING_FIX=1 leaves them as JJ1 has them (for comparisons).
    if std::env::var_os("JJ1_NO_CEILING_FIX").is_none() {
        // the hard minimum: clears JJ2's drawn player (Lori's ears about 47
        // pixels above the feet; the tallest hitbox, Reforged, is 30)
        const ROOM: usize = 56;
        let (w, h) = (MAP_W * 32, MAP_H * 32);
        let mut solid = vec![false; w * h];
        for cy in 0..MAP_H {
            for cx in 0..MAP_W {
                let m = &tiles[main[cy * MAP_W + cx] as usize].1;
                for i in 0..1024 {
                    solid[(cy * 32 + i / 32) * w + cx * 32 + i % 32] = m[i];
                }
            }
        }
        // shootable cells (behaviour 15h), open once shot
        let shootable: Vec<bool> = (0..MAP_W * MAP_H)
            .map(|k| {
                let e = ((l.cell(k / MAP_H, k % MAP_H) >> 8) & 0x7F) as usize;
                e != 0 && e < 0x7A && l.templates[e].kind() == 0x15
            })
            .collect();
        let mut changed = vec![false; MAP_W * MAP_H];
        let mut thin = Vec::new();
        let mut lowered = 0usize;
        for pass in 0..2 {
            // pass 1 sees shootable cells as open; it changes only pixels
            // solid in it, so never a shootable cell
            let mut view = solid.clone();
            if pass == 1 {
                for cy in 0..MAP_H {
                    for cx in 0..MAP_W {
                        if shootable[cx * MAP_H + cy] {
                            for i in 0..1024 {
                                view[(cy * 32 + i / 32) * w + cx * 32 + i % 32] = false;
                            }
                        }
                    }
                }
            }
            for x in 0..w {
                let mut y = 0;
                while y < h {
                    if view[y * w + x] {
                        y += 1;
                        continue;
                    }
                    let y0 = y;
                    while y < h && !view[y * w + x] {
                        y += 1;
                    }
                    let g = y - y0;
                    if y0 == 0 || y == h || !(24..ROOM).contains(&g) {
                        continue;
                    }
                    let need = ROOM - g;
                    let thick = (1..=y0).take_while(|&k| view[(y0 - k) * w + x]).count();
                    // a ceiling too thin gives what it can (4 pixels stay)
                    // and the floor the rest, if 4 of the floor stay too
                    let up = if thick < need + 4 { thick.saturating_sub(4) } else { need };
                    let down = need - up;
                    if down > 0 {
                        let fl = (y..h).take_while(|&yy| view[yy * w + x]).count();
                        if fl < down + 4 {
                            if pass == 0 {
                                thin.push((x / 32, y0 / 32));
                            }
                            continue;
                        }
                        for yy in y..y + down {
                            solid[yy * w + x] = false;
                            view[yy * w + x] = false;
                        }
                        for yy in y..y + down {
                            changed[yy / 32 * MAP_W + x / 32] = true;
                        }
                        lowered += 1;
                    }
                    for k in 1..=up {
                        solid[(y0 - k) * w + x] = false;
                        view[(y0 - k) * w + x] = false;
                    }
                    for k in 1..=up {
                        changed[(y0 - k) / 32 * MAP_W + x / 32] = true;
                    }
                }
            }
        }
        // Tunnel mouths. JJ1 enters a tunnel from a jump whenever the
        // points 8 and 18 pixels below the top of the player are in the
        // opening: the head may overlap the ceiling by 8 pixels and the feet
        // the floor by 13. JJ2's hitbox is solid all over, and in the air it
        // climbs onto an edge a little but never ducks under one, so a mouth
        // in a wall took a jump a few pixels exact. Each mouth (24..40 free
        // pixels with a ceiling, open space outside) gets its ceiling's edge
        // cut back 8 pixels and its floor's 13 (each only where that wall
        // ends outside the mouth), both sloping back to nothing
        // over 13 pixels into the tunnel, where 4 or more pixels of the wall
        // stay. Graphics unchanged; the actors keep JJ1's masks (JJ1_MASKS).
        if std::env::var_os("JJ1_NO_MOUTH_FIX").is_none() {
            const HEAD: usize = 8;
            const FEET: usize = 13;
            let open_col = |solid: &Vec<bool>, x: usize, y0: usize, y1: usize| (y0..y1).all(|y| !solid[y * w + x]);
            let mut mouths = Vec::new();
            for x in 1..w - 1 {
                let mut y = 0;
                while y < h {
                    if solid[y * w + x] {
                        y += 1;
                        continue;
                    }
                    let y0 = y;
                    while y < h && !solid[y * w + x] {
                        y += 1;
                    }
                    if y0 == 0 || y == h || !(24..=ROOM + 4).contains(&(y - y0)) {
                        continue;
                    }
                    for d in [-1i32, 1] {
                        let xo = (x as i32 - d) as usize;
                        // outside, an edge counts where its wall ends: the
                        // floor where the space below it is open for as
                        // deep as the cut (a lip of up to HEAD pixels may
                        // hang over the opening), the ceiling where the
                        // space above it is open as high as the cut (up to
                        // FEET pixels may stick up from below). A slope
                        // rising into a tunnel is no wall end.
                        let bottom = y + FEET <= h && open_col(&solid, xo, y0 + HEAD, y + FEET);
                        let top = y0 >= HEAD && open_col(&solid, xo, y0 - HEAD, y - FEET);
                        // and the tunnel goes on, the same height, for the
                        // whole cut (no notches in a single column)
                        let goes_on = (0..FEET as i32).all(|k| {
                            let xi = x as i32 + d * k;
                            xi >= 0 && (xi as usize) < w && {
                                let xi = xi as usize;
                                solid[(y0 - 1) * w + xi] && solid[y * w + xi] && open_col(&solid, xi, y0, y)
                            }
                        });
                        if goes_on && (top || bottom) {
                            mouths.push((x, y0, y, d, top, bottom));
                        }
                    }
                }
            }
            // the bevel per mouth: the fixed one (crate::geom::BEVELS[0])
            // or, where the geometry model says JJ2 still can't get in,
            // a bigger one; JJ1_BEVEL=k forces BEVELS[k] everywhere (the
            // geomodel tool labels mouths with it). Windows are taken
            // before any cut. JJ1_GEOM_OUT=FILE appends the mouths.
            let model = crate::geom::shipped();
            let forced: Option<usize> = std::env::var("JJ1_BEVEL").ok().and_then(|v| v.parse().ok()).filter(|&k| k < crate::geom::BEVELS.len());
            let wins: Vec<[u8; crate::geom::INPUTS / 8]> =
                mouths.iter().map(|&(x, y0, y1, d, _, _)| crate::geom::window(&solid, w, h, x, y0, y1, d)).collect();
            if let Some(path) = std::env::var_os("JJ1_GEOM_OUT") {
                use std::io::Write as _;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                    for (m, win) in mouths.iter().zip(&wins) {
                        let _ = writeln!(f, "{name} {} {} {} {} {} {} {}", m.0, m.1, m.2, m.3, m.4 as u8, m.5 as u8, crate::geom::hex(win));
                    }
                }
            }
            let mut n_mouths = 0;
            let mut n_bigger = 0;
            for ((x, y0, y1, d, top, bottom), win) in mouths.into_iter().zip(&wins) {
                let k = forced.unwrap_or_else(|| model.as_ref().map_or(0, |m| m.choose(win)));
                n_bigger += (k > 0) as usize;
                let (head, feet) = crate::geom::BEVELS[k];
                // a cut no deeper than the outside is open
                let xo = (x as i32 - d) as usize;
                let up = (0..y0).rev().take_while(|&yy| !solid[yy * w + xo]).count() + HEAD;
                let down = (y1..h).take_while(|&yy| !solid[yy * w + xo]).count();
                let (head, feet_depth) = (head.min(up.max(HEAD)), feet.min(down.max(FEET)));
                let mut cut = false;
                for k in 0..feet {
                    let xi = x as i32 + d * k as i32;
                    if xi < 0 || xi as usize >= w {
                        break;
                    }
                    let xi = xi as usize;
                    // the tunnel goes on here: same opening, walls both sides
                    if !solid[(y0 - 1) * w + xi] || !solid[y1 * w + xi] || !open_col(&solid, xi, y0, y1) {
                        break;
                    }
                    let ch = head - head * k / feet;
                    let fl = feet_depth.saturating_sub(feet_depth * k / feet);
                    let run = |solid: &Vec<bool>, ys: &mut dyn Iterator<Item = usize>| ys.take_while(|&yy| solid[yy * w + xi]).count();
                    if top && ch > 0 && run(&solid, &mut (0..y0).rev()) >= ch + 4 {
                        for yy in y0 - ch..y0 {
                            solid[yy * w + xi] = false;
                            changed[yy / 32 * MAP_W + xi / 32] = true;
                        }
                        cut = true;
                    }
                    if bottom && fl > 0 && run(&solid, &mut (y1..h)) >= fl + 4 {
                        for yy in y1..y1 + fl {
                            solid[yy * w + xi] = false;
                            changed[yy / 32 * MAP_W + xi / 32] = true;
                        }
                        cut = true;
                    }
                }
                n_mouths += cut as usize;
                if cut && std::env::var_os("JJ1_MOUTH_LOG").is_some() {
                    notes.push(format!("mouth at pixel x {x}, y {y0}..{y1}, inward {d}, ceiling {top}, floor {bottom}"));
                }
            }
            if n_mouths > 0 {
                notes.push(format!("tunnel mouths bevelled: {n_mouths} ({n_bigger} more than the fixed bevel)"));
            }
        }
        if lowered > 0 {
            notes.push(format!("low tunnels with thin ceilings: floor lowered in {lowered} pixel columns"));
        }
        // Steps. JJ1 tests walls only 8 and 18 pixels below the top of the
        // player (feet at 31), so it walks onto any step up to 13 pixels.
        // JJ2's ground movement climbs about |speed| + 2.5 pixels a move,
        // so a step of 5 or more stopped it. Where a floor (36 free pixels
        // above) steps up 4..13 pixels from one column to the next, the
        // lower side gets a ramp of mask from the step's top down to the
        // floor in front (45 degrees, or 2 in 3 over a 45-degree slope),
        // only where 36 pixels stay free above; where no ramp fits, the
        // step's top corner is cut back at 45 degrees (4 pixels of that
        // floor stay).
        // Graphics unchanged; actors keep JJ1's masks (JJ1_MASKS).
        // JJ1_NO_STEP_FIX=1 converts without.
        if std::env::var_os("JJ1_NO_STEP_FIX").is_none() {
            let free_above = |solid: &Vec<bool>, x: usize, t: usize| (0..t).rev().take_while(|&y| !solid[y * w + x]).count();
            let top_near = |solid: &Vec<bool>, x: usize, t: usize| -> Option<usize> {
                // the floor top in column x within 13 pixels above t (t
                // itself excluded), with 36 free pixels above it
                (t.saturating_sub(13)..t).find(|&y| solid[y * w + x] && (y == 0 || !solid[(y - 1) * w + x]) && free_above(solid, x, y) >= ROOM)
            };
            let mut wedges = Vec::new();
            for x in 1..w - 1 {
                for t in 1..h {
                    // a floor top at (x, t) with room above
                    if !solid[t * w + x] || solid[(t - 1) * w + x] || free_above(&solid, x, t) < ROOM {
                        continue;
                    }
                    for d in [-1i32, 1] {
                        let xn = (x as i32 + d) as usize;
                        if let Some(t2) = top_near(&solid, xn, t) {
                            let s = t - t2;
                            if s >= 4 {
                                wedges.push((x, t, s, d));
                            }
                        }
                    }
                }
            }
            let (mut n_wedges, mut n_cut) = (0, 0);
            for (x, t, s, d) in wedges {
                // a ramp from the step's top back down to the floor: mask
                // filled under a line falling 1 pixel a column (2 in 3 when
                // a slope runs up to the step at 45 degrees and the first
                // line never meets it) until the line meets the floor, in
                // 24 columns; the whole ramp or none (a part would only
                // move the step), headroom kept
                let col = |i: usize| x as i32 - d * i as i32;
                let t2 = t - s;
                let plan = |num: usize, den: usize| -> Option<Vec<(usize, usize, usize)>> {
                    let mut fill = Vec::new();
                    for i in 0..24 {
                        let xi = col(i);
                        if xi < 0 || xi as usize >= w {
                            return None;
                        }
                        let xi = xi as usize;
                        let line = t2 + (i + 1) * num / den;
                        // the floor top below the line (within 16 pixels)
                        let top = (line.min(h - 1)..(line + 16).min(h)).find(|&y| solid[y * w + xi])?;
                        if top <= line {
                            return Some(fill);
                        }
                        if line == 0 || solid[(line - 1) * w + xi] || free_above(&solid, xi, line) < ROOM {
                            return None;
                        }
                        fill.push((xi, line, top));
                    }
                    None
                };
                let mut any = false;
                if let Some(fill) = plan(1, 1).or_else(|| plan(3, 2)) {
                    for (xi, from, to) in fill {
                        for y in from..to {
                            solid[y * w + xi] = true;
                            changed[y / 32 * MAP_W + xi / 32] = true;
                        }
                    }
                    any = true;
                }
                // no flat floor in front (a slope runs up to the step):
                // the step's top corner is cut back at 45 degrees instead,
                // over the upper floor while it is flat and 4 pixels of it
                // stay
                if !any {
                    let col = |i: usize| x as i32 + d * (1 + i as i32);
                    let fits = (0..s).all(|i| {
                        let xi = col(i);
                        xi >= 0 && (xi as usize) < w && {
                            let xi = xi as usize;
                            let thick = (t2..h).take_while(|&y| solid[y * w + xi]).count();
                            solid[t2 * w + xi] && !solid[(t2 - 1) * w + xi] && thick >= s - i + 4
                        }
                    });
                    if fits {
                        for i in 0..s {
                            let xi = col(i) as usize;
                            for y in t2..t2 + (s - i) {
                                solid[y * w + xi] = false;
                                changed[y / 32 * MAP_W + xi / 32] = true;
                            }
                        }
                    }
                    n_cut += fits as usize;
                } else {
                    n_wedges += 1;
                }
            }
            if n_wedges + n_cut > 0 {
                notes.push(format!("steps of 4..13 pixels given a ramp: {n_wedges}, cut back: {n_cut}"));
            }
        }
        thin.sort();
        thin.dedup();
        if !thin.is_empty() {
            let show: Vec<String> = thin.iter().take(8).map(|(x, y)| format!("({x},{y})")).collect();
            notes.push(format!("low ceilings too thin to raise: {} cells, {}", thin.len(), show.join(" ")));
        }
        let mut copies: HashMap<(u16, Vec<bool>), u16> = HashMap::new();
        let mut n = 0;
        let mut first = None;
        for cy in 0..MAP_H {
            for cx in 0..MAP_W {
                if !changed[cy * MAP_W + cx] {
                    continue;
                }
                let t = main[cy * MAP_W + cx];
                let mut m = [false; 1024];
                for i in 0..1024 {
                    m[i] = solid[(cy * 32 + i / 32) * w + cx * 32 + i % 32];
                }
                if m == tiles[t as usize].1 {
                    continue;
                }
                let v = *copies.entry((t, m.to_vec())).or_insert_with(|| {
                    tiles.push((tiles[t as usize].0.clone(), m));
                    (tiles.len() - 1) as u16
                });
                main[cy * MAP_W + cx] = v;
                n += 1;
                first.get_or_insert((cx, cy));
                if std::env::var_os("JJ1_CEILING_LOG").is_some() {
                    notes.push(format!("low ceiling raised at ({cx},{cy})"));
                }
            }
        }
        if n > 0 {
            let (fx, fy) = first.unwrap();
            notes.push(format!(
                "low ceilings raised to {ROOM} pixels: {n} cells (first ({fx},{fy})), {} tile copies",
                copies.len()
            ));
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
    let mut map = [0u8; 769];
    let mut used = [0usize; 769];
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
            (0..769).filter(|&i| used[i] > 0).count()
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
            let mut order: Vec<usize> = (0..769).filter(|&i| used[i] > 0).collect();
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
            if std::env::var_os("JJ1_PALERR").is_some() {
                let (mut e0, mut n0, mut e1, mut n1) = (0f64, 0f64, 0f64, 0f64);
                for &i in &order {
                    let (c, p) = (colour(i), pal[map[i] as usize]);
                    let d = (0..3).map(|k| (c[k] as f64 - p[k] as f64).powi(2)).sum::<f64>().sqrt();
                    let w = used[i] as f64;
                    if i < 256 {
                        e0 += d * w;
                        n0 += w;
                    } else {
                        e1 += d * w;
                        n1 += w;
                    }
                }
                notes.push(format!(
                    "palerr art {:.2} sky {:.2}",
                    e0 / n0.max(1.0),
                    e1 / n1.max(1.0)
                ));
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
    // Shot tiles. A shootable cell (behaviour 15h) becomes its template's
    // tile [+16h] when hit. Some of those keep a strip along their top
    // (Diamondus: 4 pixels): JJ1's head goes 8 pixels into it and its
    // bullets fly under it, but JJ2's gun sits higher in a shorter player
    // (about 10 pixels above its centre), so the bullets stopped at the
    // first shot tile and the ones behind could not be hit; the head
    // stopped there too. The tile the shot cell becomes gets a copy
    // without that strip (columns whose solid top run is 8 pixels or
    // less with open space below it).
    let mut shot_tile: HashMap<u16, u16> = HashMap::new();
    for x in 0..MAP_W {
        for y in 0..MAP_H {
            let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
            if e == 0 || e >= 0x7A || l.templates[e].kind() != 0x15 || (l.templates[e].p16() as usize) >= ntiles {
                continue;
            }
            let res = l.templates[e].p16() as u16 + 1;
            if shot_tile.contains_key(&res) {
                continue;
            }
            let mut m = tiles[res as usize].1;
            let mut changed = false;
            for c in 0..32 {
                let run = (0..32).take_while(|&r| m[r * 32 + c]).count();
                if (1..=8).contains(&run) {
                    for r in 0..run {
                        m[r * 32 + c] = false;
                    }
                    changed = true;
                }
            }
            let v = if changed {
                tiles.push((tiles[res as usize].0.clone(), m));
                (tiles.len() - 1) as u16
            } else {
                res
            };
            shot_tile.insert(res, v);
        }
    }
    if shot_tile.iter().any(|(a, b)| a != b) {
        notes.push(format!("shot tiles without their top strip: {}", shot_tile.iter().filter(|(a, b)| a != b).count()));
    }
    // foreground cells: seg5:1499 redraws these tiles over the sprites
    // through a colour key: events 7Dh and kind 25h skip colour 7Fh
    // (seg5:1403; in a flagged cell too, so its 1Fh backdrop stays behind
    // the sprites), 7Ch and kind 26h skip FFh (seg5:12B7). JJ2 layer 3, in
    // front of the sprites at the main layer's speed, gets a copy of the
    // tile with that colour clear (no mask: layer 3 never collides). Kinds
    // 28h/2Dh only darken or tint what is behind (seg5:1252/134E), the
    // sprite stays seen: they stay out of the front layer.
    let mut front = vec![0u16; MAP_W * MAP_H];
    let mut nfront = 0;
    let mut keyed: HashMap<(u16, u16), u16> = HashMap::new();
    for x in 0..MAP_W {
        for y in 0..MAP_H {
            let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
            let kind = l.templates[e].kind();
            let key = if e == 0x7D || (e != 0 && e < 0x7A && kind == 0x25) {
                0x7F
            } else if e == 0x7C || (e != 0 && e < 0x7A && kind == 0x26) {
                0xFF
            } else {
                continue;
            };
            let t = main[y * MAP_W + x];
            if t == 0 {
                continue;
            }
            // a flagged cell's tile shows 7Fh as 1Fh (above); the key
            // still skips the pixels that are 7Fh in the JJ1 tile
            let raw = (l.cell(x, y) & 0xFF) as usize;
            let flagged = key == 0x7F && l.cell(x, y) & 0x8000 != 0 && raw < ntiles;
            let v = *keyed.entry((t, key)).or_insert_with(|| {
                let px: Vec<u16> = tiles[t as usize]
                    .0
                    .iter()
                    .enumerate()
                    .map(|(i, &c)| if c == key || (flagged && b.tiles[raw][i] == 0x7F) { CLEAR } else { c })
                    .collect();
                if px.iter().all(|&c| c == CLEAR) {
                    0
                } else {
                    tiles.push((px, [false; 1024]));
                    (tiles.len() - 1) as u16
                }
            });
            if v != 0 {
                front[y * MAP_W + x] = v;
                nfront += 1;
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
    let tileset_title = format!("JJ1 {}", name);
    let j2t = j2::tileset(&tileset_title, &pal, &jtiles[..jtiles.len().min(j2::MAX_TILES)]);

    // ---- layers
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
    // until hit, then tile [+16h]: a JJ2 animated tile [cur, res, cur]
    // (speed 0) under a Destruct Scenery event. The engine counts frame
    // len-2 as destroyed and uses len-1 for the debris, so [cur, res]
    // alone could never be shot.
    let mut anim_tiles: Vec<Vec<u16>> = Vec::new();
    let mut enemy_cells: Vec<(u32, u8)> = Vec::new();
    let mut water_cells: Vec<(u32, u8)> = Vec::new();
    let mut ripple_cells: Vec<(u32, u8)> = Vec::new();
    let mut anim_index: HashMap<(u16, u16), u16> = HashMap::new();
    // one-way cells made JJ2 one-way, and those left solid (x, y, free above)
    let mut one_way_cells: (usize, Vec<(usize, usize, usize)>) = (0, Vec::new());
    let mut checker_cells = 0usize;
    let mut stuck_tubes = 0usize;
    for x in 0..MAP_W {
        for y in 0..MAP_H {
            let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
            if e == 0 && checker_mask(&l.masks[(l.cell(x, y) & 0xFF) as usize * 8..][..8]) {
                // Extended: a checkerboard mask (ropes: Raneforus 2 (24,7), (25,7)) never blocks JJ1's player: its
                // head and foot probes (x+3, x+6 columns, seg5:8144) are 3 columns apart, so one is always free.
                // JJ2 has no such probes; the rope would be a wall from below. Made one way: through from below,
                // standing on it from above
                events[y * MAP_W + x] = j2::event(0x01, 0);
                checker_cells += 1;
                continue;
            }
            if e == 0x7A {
                // the player rises through it (seg5: 3618h / 3642h): JJ2's one way,
                // unless a wall is right above (less than 30 pixels of room): there a JJ2 player stops inside the
                // tile and is stuck (JJ1's point probes are not), and no one gets
                // through anyway. The cell above as converted: the low-ceiling
                // pass may have cleared it (jj1w00l1 (23,31): a 28 pixel
                // corridor over the plank, raised to 56; with JJ1's mask the
                // plank stayed solid over a spring shaft, a softlock)
                let above = if y > 0 { l.cell(x, y - 1) } else { 0 };
                // room over the cell's mask as converted: the least free run
                // up from its top over the middle 20 columns (the player's width)
                let own = layers[3].tiles[y * MAP_W + x];
                let free_at = |c: usize| {
                    let mut free = 0;
                    // from the top of the cell's own solid pixels in that column
                    let top = if own & j2::ANIM_TILE == 0 && (own as usize) < tiles.len() {
                        (0..32).find(|&r| tiles[own as usize].1[r * 32 + c]).unwrap_or(0)
                    } else {
                        0
                    };
                    let mut yy = y * 32 + top;
                    while yy > 0 && free < 64 {
                        yy -= 1;
                        let id = layers[3].tiles[(yy / 32) * MAP_W + x];
                        if id & j2::ANIM_TILE == 0 && (id as usize) < tiles.len() && tiles[id as usize].1[(yy % 32) * 32 + c] {
                            break;
                        }
                        free += 1;
                    }
                    free
                };
                let room = (6..26).map(free_at).min().unwrap_or(0);
                // 30: JJ2's tallest hitbox (Reforged)
                let open = y == 0 || (above >> 8) & 0x7F == 0x7A || room >= 30;
                if open {
                    events[y * MAP_W + x] = j2::event(0x01, 0);
                    one_way_cells.0 += 1;
                } else {
                    // left solid: the room over it, for the note
                    one_way_cells.1.push((x, y, room));
                }
                continue;
            }
            if e == 0 || e >= 0x7A {
                continue;
            }
            let t = l.templates[e];
            // JJ2 has easy-only and hard-only: the rest by the script
            // (jj1RulesInit), which takes out what JJ1 would not show
            let diff: u32 = match t.rule() {
                3 => 1,
                2 => 2,
                _ => 0,
            };
            let open = |dx: i32, dy: i32| {
                let (cx, cy) = (x as i32 + dx, y as i32 + dy);
                cx >= 0
                    && cy >= 0
                    && (cx as usize) < MAP_W
                    && (cy as usize) < MAP_H
                    && {
                        let c = l.cell(cx as usize, cy as usize);
                        let tile = (c & 0xFF) as usize;
                        // a free cell, a one-way platform (7Ah) from below, or more of a
                        // tube (its walls are part of its tiles' masks)
                        let ne = ((c >> 8) & 0x7F) as usize;
                        l.masks[tile * 8..tile * 8 + 8].iter().all(|&b| b == 0)
                            || (dy < 0 && ne == 0x7A)
                            || (ne != 0 && ne < 0x7A && ne < l.templates.len() && {
                                let n = &l.templates[ne];
                                matches!(n.kind(), 0x25 | 0x26) && n.raw[0x18] != 0
                            })
                    }
            };
            if let Some(v) = current_event(&t, open) {
                // a tube across holds the player at its row's top + 8 (EnterTube) and
                // carries him over the whole cell: solid in its middle (pixels 12..19
                // across, rows 8..23) stops him there for good (W05L1 (100,16), a
                // pipe's top with its ceiling's lip). Measured: a pipe's own walls
                // (rows 0..7, 24..31) and a slope at the side (W30L0 (109,20)) do not
                let m = &l.masks[(l.cell(x, y) & 0xFF) as usize * 8..][..8];
                if tube_speed(v).1 == 0 && tube_speed(v).0 != 0 && m[2..6].iter().any(|&b| b & 0x18 != 0) {
                    stuck_tubes += 1;
                    continue;
                }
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
                // +1 minute: the conversions have no time limit, so a JJ2
                // shield instead (fire, water, lightning, laser by place)
                (9, _) => Some(j2::event([0x4A, 0x4B, 0x4C, 0xE3][(x + y) % 4], 0)),
                (10, _) | (27, _) => {
                    // the checkpoint and exit signs: the script runs them
                    // (JJ1's own sprites; shot, they set the restart point
                    // or end the level, seg9:1442 then seg5:31B8)
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x80, 0))
                }
                (12, _) => Some(j2::event(0x3D, 0)), // faster fire
                (13, _) => {
                    let n = warps.len() as u32;
                    let id = *warps.entry((t.p16(), t.p17())).or_insert(n);
                    Some(j2::event(0xE6, id)) // warp origin
                }
                (15..=17, true) => {
                    // ammo crates: the script runs them. JJ1 walks through
                    // them (JJ2's crates are solid and shut the tunnels they
                    // stand in); shot, they give 15 rounds (seg5:31B8)
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x80, 0))
                }
                (15, false) | (18, _) => Some(j2::event(0x22, 0)), // ammo
                (16, false) | (19, _) => Some(j2::event(0x25, 0)),
                (17, false) | (20, _) => Some(j2::event(0x24, 0)),
                (26, _) => {
                    // the spinning carrot (JJ1 runs fast, E418h): the
                    // script gives JJ2's sugar rush, on a silver coin
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x2C, 0))
                }
                (0x1D, _) | (0x2B, _) => {
                    // springs (seg5 object collisions): the script runs them
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(spring_event(t.raw[8] as i8))
                }
                // with hit points not collected but shot (seg5:369D skips it, seg9:1442 hits it): the script
                // runs it (Raneforus' spinning owls, class 28 with 50)
                (28, true) | (32, true) => {
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x75, 0))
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
                // bird cage: the helper bird; the second param bit (Extended)
                // makes it not solid, as JJ1's is
                (34, _) => Some(j2::event(0x44, 2)),
                (37, _) => Some(j2::event(0x43, 0)), // bonus stage token
                (41, _) => {
                    // the level-warp sign: shot, it ends the level into its
                    // own (seg5:31B8, +16h/+17h; the script, JJ1_SECRET).
                    // JJ2's secret warp is an area to walk into, and the
                    // sign stands in a solid cell
                    enemy_cells.push(((x << 6 | y) as u32, e as u8));
                    Some(j2::event(0x80, 0))
                }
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
                    let res = shot_tile.get(&res).copied().unwrap_or(res);
                    let n = anim_tiles.len() as u16;
                    let k = *anim_index.entry((cur, res)).or_insert_with(|| {
                        anim_tiles.push(vec![cur, res, cur]);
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
    tube_funnels(&mut events, l);
    tube_corners(&mut events, l);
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
    if stuck_tubes > 0 {
        notes.push(format!("tubes across left out (solid where they would hold the player): {stuck_tubes}"));
    }
    if checker_cells > 0 {
        notes.push(format!("checkerboard (rope) cells made one way: {checker_cells}"));
    }
    if one_way_cells.0 + one_way_cells.1.len() > 0 {
        let show: Vec<String> = one_way_cells.1.iter().map(|(x, y, f)| format!("({x},{y}):{f}")).collect();
        notes.push(format!(
            "one-way cells: {} one way, {} left solid (free pixels above){}{}",
            one_way_cells.0,
            one_way_cells.1.len(),
            if show.is_empty() { "" } else { ": " },
            show.join(" ")
        ));
    }
    // the cells whose JJ2 mask is not JJ1's, for the actors (JJ1_MASKS)
    let mut jj1_masks: Vec<i32> = Vec::new();
    for x in 0..MAP_W {
        for y in 0..MAP_H {
            let id = layers[3].tiles[y * MAP_W + x];
            if id & j2::ANIM_TILE != 0 || id as usize >= tiles.len() {
                continue;
            }
            let m = &l.masks[(l.cell(x, y) & 0xFF) as usize * 8..][..8];
            let jj2 = &tiles[id as usize].1;
            // one-way cells (7Ah) too: JJ2's mask test (jjMaskedPixel) takes
            // them as empty, JJ1's actors walk on them (the branch turtles)
            let one_way = (l.cell(x, y) >> 8) & 0x7F == 0x7A;
            if one_way || (0..1024).any(|i| jj2[i] != (m[i / 32 >> 2] >> ((i % 32) >> 2) & 1 != 0)) {
                jj1_masks.push((x << 6 | y) as i32);
                jj1_masks.push(id as i32);
                jj1_masks.extend(m.iter().map(|&b| b as i32));
            }
        }
    }
    let lvl = j2::Level {
        tsf: false,
        title: title.to_string(),
        tileset: format!("{name}.j2t"),
        // no next level (the boss levels, an episode's last): JJ2's episode end, not the menu
        next: next.map(|(w, lv)| names(prefix, w, lv)).unwrap_or_else(|| "endepis".into()),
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
            &jj1_masks,
            (!lvl.secret.is_empty()).then_some(lvl.secret.as_str()),
        )
    });
    Out {
        j2l: j2::level(&lvl),
        j2t,
        notes,
        j2a,
        j2as,
        level: lvl,
        tiles: jtiles,
        palette: pal,
        tileset_title,
    }
}

/// The level's animation table (Level::anims) as JJ2 animations, same
/// numbers: frame j of animation k is sprite [+7+j] with its top-left at
/// the signed offsets [+1Ah+j] (4-pixel columns), [+2Dh+j] (pixels), to
/// which the loader (seg1:1F7F) adds the sprite file's per-sprite offsets
/// as bytes; frames naming no
/// loaded sprite (FFh, or past the file's count) are empty, FEh an empty
/// 32 x 32 box
fn anims(l: &Level, sp: &jj1::Sprites, map: &[u8; 769]) -> Vec<j2::Anim> {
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
fn raw_sprites(sp: &jj1::Sprites, map: &[u8; 769]) -> j2::Anim {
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

/// A JJ1 slope is a staircase of 4x4-pixel blocks. JJ1's walker takes
/// the 4-pixel steps, but JJ2's ground movement climbs at most
/// max(3, |speed| + 2.5) pixels a frame, so a player starting on a slope,
/// or slowed on it, pushes against every step (the wall-push animation).
/// For a tile whose column tops only rise (or only fall) to one side, the
/// surface becomes a pixel slope through the middle of each step (at most
/// 2 pixels off JJ1's; only the pixels above the column's old top or the
/// two below it change).
/// 1: a JJ1 slope tile rising to the right, -1: to the left, 0: neither
/// (column tops only rise or only fall, by at most one block a column)
fn slope_dir(m: &[u8]) -> i32 {
    let top: Vec<i32> = (0..8)
        .map(|c| (0..8).find(|&r| m[r] >> c & 1 != 0).unwrap_or(8) as i32)
        .collect();
    if top.iter().any(|&t| t == 8) {
        0
    } else if top.windows(2).all(|w| w[0] >= w[1] && w[0] - w[1] <= 1) && top[0] > top[7] {
        1
    } else if top.windows(2).all(|w| w[0] <= w[1] && w[1] - w[0] <= 1) && top[0] < top[7] {
        -1
    } else {
        0
    }
}

fn smooth_slope(m: &[u8], sm: &mut [bool; 1024]) {
    // the top of each 4-pixel column, in blocks (8: open)
    let top: Vec<i32> = (0..8)
        .map(|c| (0..8).find(|&r| m[r] >> c & 1 != 0).unwrap_or(8) as i32)
        .collect();
    let rises = match slope_dir(m) {
        0 => return,
        d => d > 0,
    };
    for x in 0..32usize {
        let (c, f) = ((x >> 2) as i32, (x & 3) as i32);
        let t = |c: i32| -> i32 {
            // past the tile's edge: the slope goes on as in its last column pair
            if c < 0 {
                2 * top[0] - top[1]
            } else if c > 7 {
                2 * top[7] - top[6]
            } else {
                top[c as usize]
            }
        };
        // the line through the middle of each step (rising to the right:
        // the step up is at the column's right edge). Through the step's
        // corners it would have to rise above the tile's top at one end
        // and leave a 4-pixel step there; this way a step is at most 2.
        let surface = if rises {
            4 * t(c) + 2 - f * (t(c) - t(c + 1))
        } else {
            4 * t(c) + 2 - (3 - f) * (t(c) - t(c - 1))
        }
        .clamp(0, 31);
        let old = 4 * t(c);
        for y in surface.min(old)..surface.max(old) {
            sm[y as usize * 32 + x] = y >= surface;
        }
    }
}

/// A JJ1 mask that is only a checkerboard band: each used row has at least 3 bits and no two side by side, the
/// rows next to each other (a rope or a net; JJ1's probes never find both solid)
fn checker_mask(m: &[u8]) -> bool {
    let rows: Vec<usize> = (0..8).filter(|&r| m[r] != 0).collect();
    !rows.is_empty()
        && rows.windows(2).all(|w| w[1] == w[0] + 1)
        && rows.iter().all(|&r| m[r] & (m[r] << 1) == 0 && m[r].count_ones() >= 3)
}
