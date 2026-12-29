//! The classic Jazz Jackrabbit 1 status panel, as a joke option (`--jj1-hud JJ1_DIR`): the panel from the
//! JJ1 game's own `PANEL.000` (the palette from its `BLOCKS.000`), filled in the way the JJ1 game does it
//! (seg4:329d `PanelUpdate`, seg4:35fa the redraw at level start, in the jazz14Sdl decompile):
//!
//! - the score rolls towards score / 10 in 7 digits (the last 0 is painted on the panel);
//! - the clock counts down from 9:59, with a tick digit (cosmetic only: nothing happens at 0:00);
//! - the energy bar has the three difficulty variants: a length and colour per health step, one pixel a
//!   frame towards it, flashing when low;
//! - lives in 2 digits, planet and level (`jj1wWWlL` conversions show their JJ1 numbers);
//! - the weapon's ammo steps by up to 2 a frame (999 at most; ∞ for the blaster), and its picture scrolls in
//!   a row a frame when the weapon changes. JJ2's weapons without a JJ1 picture get the blank card with their
//!   name in the panel's white font.
//!
//! The panel is 320x32; it is drawn at twice the size, centred at the bottom of the view.

use crate::render::View;
use jazz2_core::actors::player::Player;
use jazz2_core::level::Level;
use std::path::Path;

const W: usize = 320;
const H: usize = 32;
/// the panel's black, also the transparent colour of its fonts
const BLACK: u8 = 0x1F;
const CARD_W: usize = 64;
const CARD_H: usize = 26;
/// the weapon picture's place (A000:013A)
const CARD_X: usize = 248;
const CARD_Y: usize = 3;

/// One length-prefixed RLE block (seg6:225B)
pub(crate) fn rle_block(d: &[u8], p: &mut usize) -> Option<Vec<u8>> {
    let n = u16::from_le_bytes([*d.get(*p)?, *d.get(*p + 1)?]) as usize;
    let src = d.get(*p + 2..*p + 2 + n)?;
    *p += 2 + n;
    let mut out = Vec::new();
    let mut i = 0;
    let mut get = || {
        let v = src.get(i).copied().unwrap_or(0);
        i += 1;
        v
    };
    loop {
        let c = get();
        if c == 0 {
            break;
        }
        if c & 0x80 != 0 {
            let v = get();
            if c == 0x80 {
                break;
            }
            out.extend(std::iter::repeat_n(v, (c & 0x7F) as usize));
        } else {
            for _ in 0..c {
                out.push(get());
            }
        }
    }
    out.push(get());
    Some(out)
}

/// A file in `dir`, whatever the case of its name
fn read_any_case(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries.flatten() {
        if e.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            return std::fs::read(e.path()).map_err(|err| format!("{}: {err}", e.path().display()));
        }
    }
    Err(format!("no {name} in {}", dir.display()))
}

pub struct Jj1Panel {
    /// the panel as drawn so far (palette indices), the numbers and pictures painted into it
    panel: Vec<u8>,
    /// the font rows and the weapon pictures below the panel in `PANEL.000`
    data: Vec<u8>,
    palette: [u32; 256],
    /// `gE45C`: the score shown (/ 10)
    shown_score: i32,
    /// `768h`: the ammo shown
    shown_ammo: i32,
    /// `gE1C4`: the energy bar's length
    bar: i32,
    /// the weapon whose picture is up, and the scroll-in row (26: done)
    picture: Option<u8>,
    scroll: usize,
    frame: u32,
    planet: u32,
    level: u32,
    first: bool,
}

impl Jj1Panel {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let file = read_any_case(dir, "PANEL.000")?;
        let data = rle_block(&file, &mut 0)
            .filter(|d| d.len() >= 55 * W + 6 * 2048)
            .ok_or("PANEL.000: not a JJ1 panel")?;
        let blocks = read_any_case(dir, "BLOCKS.000")?;
        let pal = rle_block(&blocks, &mut 0)
            .filter(|p| p.len() >= 768)
            .ok_or("BLOCKS.000: no palette")?;
        let mut palette = [0u32; 256];
        for (i, c) in palette.iter_mut().enumerate() {
            let s = |k: usize| {
                let v = pal[i * 3 + k] as u32 & 0x3F;
                (v << 2) | (v >> 4)
            };
            *c = s(0) | s(1) << 8 | s(2) << 16 | 0xFF00_0000;
        }
        Ok(Jj1Panel {
            panel: data[..W * H].to_vec(),
            data,
            palette,
            shown_score: 0,
            shown_ammo: 0,
            bar: 0,
            picture: None,
            scroll: CARD_H,
            frame: 0,
            planet: 0,
            level: 0,
            first: true,
        })
    }

    /// A new level: the panel is drawn afresh; a JJ1 conversion (`…/<prefix>wWWlL`: jj1, jj1x, jj1boss...) shows
    /// its planet and level
    pub fn start_level(&mut self, name: &str) {
        self.panel.copy_from_slice(&self.data[..W * H]);
        let stem = name.rsplit('/').next().unwrap_or(name);
        let num = |s: &str| s.parse::<u32>().ok();
        let jj1 = stem
            .strip_prefix("jj1")
            .and_then(|r| r.rsplit_once('w'))
            .and_then(|(_, r)| r.split_once('l'))
            .and_then(|(w, l)| Some((num(w)?, num(l)?)));
        (self.planet, self.level) = jj1.map_or((0, 0), |(w, l)| (w, l + 1));
        self.first = true;
    }

    /// seg4:2bff `HudGlyph`: an 8x7 cell of the yellow digits (10, 11: the two halves of ∞) at `x`, row `y`
    fn glyph(&mut self, g: usize, x: usize, y: usize) {
        for j in 0..7 {
            for i in 0..8 {
                self.panel[(y + j) * W + x + i] = self.data[(48 + j) * W + 8 + g * 8 + i];
            }
        }
    }

    /// seg4:2c41 `HudNumber`: `Str(v:n)`, a digit cell per character (a space draws 0)
    fn number(&mut self, x: usize, y: usize, n: usize, v: i64) {
        let s = format!("{:>n$}", v.max(0));
        for (k, c) in s.bytes().take(n).enumerate() {
            let g = if c.is_ascii_digit() {
                (c - b'0') as usize
            } else {
                0
            };
            self.glyph(g, x + k * 8, y);
        }
    }

    /// A weapon's picture row: the JJ1 cards (64x32, the planes interleaved per row) for the blaster, the
    /// toaster, the RF missiles, the bouncer (Launcher) and TNT; the others, the blank card with their name
    fn picture_row(&self, weapon: u8, row: usize) -> [u8; CARD_W] {
        let card = match weapon {
            0 => 0,
            5 => 1,
            4 => 2,
            1 => 3,
            6 => 5,
            _ => 4,
        };
        let base = 55 * W + card * 2048;
        let mut out = [0u8; CARD_W];
        for (x, o) in out.iter_mut().enumerate() {
            *o = self.data[base + row * 64 + (x & 3) * 16 + (x >> 2)];
        }
        if card == 4 {
            let name = match weapon {
                2 => "FREEZER",
                3 => "SEEKER",
                7 => "PEPPER",
                8 => "ELECTRO",
                _ => "THUNDER",
            };
            const TEXT_Y: usize = 10;
            if (TEXT_Y..TEXT_Y + 8).contains(&row) {
                let x0 = (CARD_W - name.len() * 8) / 2;
                for (k, c) in name.bytes().enumerate() {
                    // the white font: space, 0-9, A-Z, '-', ':', '.' in 8x8 cells from row 40
                    let cell = match c {
                        b'0'..=b'9' => 1 + (c - b'0') as usize,
                        b'A'..=b'Z' => 11 + (c - b'A') as usize,
                        b'-' => 37,
                        _ => 0,
                    };
                    for i in 0..8 {
                        let v = self.data[(40 + row - TEXT_Y) * W + cell * 8 + i];
                        if v != BLACK {
                            out[x0 + k * 8 + i] = v;
                        }
                    }
                }
            }
        }
        out
    }

    fn put_card_row(&mut self, y: usize, row: &[u8; CARD_W]) {
        let o = (CARD_Y + y) * W + CARD_X;
        self.panel[o..o + CARD_W].copy_from_slice(row);
    }

    /// One game frame of `PanelUpdate`
    pub fn update(&mut self, lvl: &mut Level) {
        self.frame = self.frame.wrapping_add(1);
        let elapsed = lvl.elapsed_frames as i64;
        let difficulty = lvl.difficulty;
        let Some(p) = lvl
            .players
            .first()
            .copied()
            .and_then(|id| lvl.actor(id))
            .and_then(|a| a.as_any().downcast_ref::<Player>())
        else {
            return;
        };
        let (score, lives, health, max_health) =
            (p.score, p.lives, p.base.health, p.base.max_health);
        let weapon = p.current_weapon.min(9) as u8;
        let ammo = p.weapon_ammo[weapon as usize];
        let first = std::mem::take(&mut self.first);

        // the clock: 9:59 down, the tick digit tenths of a second (the JJ1 game's ticks / 7)
        let left = (599 * 60 - elapsed).max(0);
        let secs = left / 60;
        self.number(108, 6, 1, secs / 60);
        self.number(120, 6, 2, secs % 60);
        if secs > 0 || first {
            self.number(140, 6, 1, (left % 60) / 6);
        }

        self.number(
            108,
            20,
            2,
            if lives >= 255 {
                99
            } else {
                lives.clamp(0, 99) as i64
            },
        );
        self.number(168, 20, 2, self.planet as i64);
        self.number(188, 20, 1, self.level as i64);

        // the score rolls: down 10, up 50 (or 1 when close)
        let s = score.max(0) / 10;
        let d = self.shown_score;
        if first {
            self.shown_score = s;
        } else if d > s {
            self.shown_score = d - 10;
        } else if d < s {
            self.shown_score = if d + 50 < s { d + 50 } else { d + 1 };
        }
        self.number(20, 6, 7, self.shown_score.min(9_999_999) as i64);

        // the ammo: ∞ for the blaster (two glyph halves, the third cell cleared), else 2 a frame towards it
        if weapon == 0 || ammo == u32::MAX {
            self.glyph(10, 224, 20);
            self.glyph(11, 232, 20);
            for j in 0..7 {
                for i in 0..8 {
                    self.panel[(20 + j) * W + 240 + i] = BLACK;
                }
            }
            self.shown_ammo = 0;
        } else {
            let a = ((ammo / 256) as i32).min(999);
            if first {
                self.shown_ammo = a;
            } else {
                for _ in 0..2 {
                    self.shown_ammo += (a - self.shown_ammo).signum();
                }
            }
            self.number(224, 20, 3, self.shown_ammo as i64);
        }

        // the picture: a new weapon's scrolls in from the top, a row a frame
        if self.picture != Some(weapon) {
            self.picture = Some(weapon);
            self.scroll = if first { CARD_H } else { 0 };
            if first {
                for y in 0..CARD_H {
                    let r = self.picture_row(weapon, y);
                    self.put_card_row(y, &r);
                }
            }
        }
        if self.scroll < CARD_H {
            let n = self.scroll;
            for y in (1..=n).rev() {
                let (src, dst) = ((CARD_Y + y - 1) * W + CARD_X, (CARD_Y + y) * W + CARD_X);
                self.panel.copy_within(src..src + CARD_W, dst);
            }
            let r = self.picture_row(weapon, CARD_H - 1 - n);
            self.put_card_row(0, &r);
            self.scroll += 1;
        }

        // the energy bar for the difficulty: (health at least, colour, length), and the flashing low length
        let (steps, low): (&[(i32, u8, i32)], i32) = match difficulty {
            0 => (
                &[
                    (0x20, 0x18, 0x3F),
                    (0x18, 0x11, 0x32),
                    (0x10, 0x50, 0x25),
                    (8, 0x20, 0x14),
                ],
                0x0A,
            ),
            1 => (
                &[(0x18, 0x18, 0x3F), (0x10, 0x11, 0x2F), (8, 0x50, 0x1F)],
                0x0F,
            ),
            _ => (&[(0x10, 0x18, 0x3F), (8, 0x11, 0x2A)], 0x15),
        };
        // JJ2's health on the JJ1 scale: full health is the first step
        let hp = if health <= 0 {
            -1
        } else {
            (health * steps[0].0 + max_health.max(1) - 1) / max_health.max(1)
        };
        let (colour, target) = match steps.iter().find(|s| hp >= s.0) {
            Some(&(_, c, len)) => (c, len),
            None if hp >= 0 => (((self.frame & 0xF) + 0x20) as u8, low),
            None => (0, 0),
        };
        if first {
            self.bar = target;
        } else {
            self.bar += (target - self.bar).signum();
        }
        for j in 0..7 {
            for i in 0..64 {
                self.panel[(20 + j) * W + 20 + i] =
                    if (i as i32) < self.bar { colour } else { BLACK };
            }
        }
    }

    /// The panel at twice the size, centred at the bottom of the view
    pub fn draw(&self, view: &mut View) {
        const S: usize = 2;
        if view.w < W * S || view.h < H * S {
            return;
        }
        let (x0, y0) = ((view.w - W * S) / 2, view.h - H * S);
        for y in 0..H * S {
            let row = &self.panel[(y / S) * W..(y / S + 1) * W];
            let o = (y0 + y) * view.w + x0;
            for (x, px) in view.frame[o..o + W * S].iter_mut().enumerate() {
                *px = self.palette[row[x / S] as usize];
            }
        }
    }
}
