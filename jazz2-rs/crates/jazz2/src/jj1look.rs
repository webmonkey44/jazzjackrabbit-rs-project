//! Extended: Jazz and the JJ1 ammo mode's bullets drawn with the JJ1 game's own sprites, from the JJ1
//! folder ([`crate::jj1files`]): MAINCHAR.000 and SPRITES.000 hold the sprites, LEVEL0.000 the
//! animations and Jazz's poses (E2ACh), BLOCKS.000 the palette. Drawing only: the JJ2 player and its
//! hitbox stay as they are.

use jazz2_core::actors::player::{anim_state as s, Player};
use jj1to2::jj1;
use std::path::{Path, PathBuf};

const CARD_H: usize = 26;

fn mix(a: u32, b: u32, t: u8) -> u32 {
    let t = t as u32;
    let ch = |s: u32| (((a >> s) & 0xFF) * (255 - t) + ((b >> s) & 0xFF) * t) / 255;
    ch(0) | ch(8) << 8 | ch(16) << 16 | 0xFF00_0000
}

pub struct Jj1Look {
    sprites: jj1::Sprites,
    anims: Vec<u8>,
    poses: Vec<u8>,
    palette: [u32; 256],
    /// PANEL.000's weapon cards (blaster, toaster, RF, launcher, blank, TNT; 64x26), the JJ1 versions' icons
    cards: Vec<Vec<u8>>,
    /// half the width of Jazz standing: the poses' origin is that far left of the JJ2 player
    half: i32,
}

fn find(dir: &Path, name: &str) -> Result<PathBuf, String> {
    std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|e| e.ok())
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
        .map(|e| e.path())
        .ok_or_else(|| format!("no {name} in {}", dir.display()))
}

/// `name`, else the first (by name) `prefix`*.0ww file there: not every version has world 0 (Holiday Hare
/// 1995 alone has only worlds 50 and 51)
fn find_any(dir: &Path, name: &str, prefix: &str) -> Result<PathBuf, String> {
    find(dir, name).or_else(|e| {
        let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(|e| e.ok())
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_ascii_uppercase();
                n.starts_with(prefix) && n.len() == prefix.len() + 4 && n[prefix.len()..].starts_with(".0") && n[prefix.len() + 2..].bytes().all(|b| b.is_ascii_digit())
            })
            .map(|e| e.path())
            .collect();
        all.sort();
        all.into_iter().next().ok_or(e)
    })
}

impl Jj1Look {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let level_file = find_any(dir, "LEVEL0.000", "LEVEL0").or_else(|_| find_any(dir, "LEVEL0.000", "LEVEL1"))?;
        let level = jj1::Level::load(&level_file)?;
        // the sprites and palette of the level's world (Jazz and the bullets are the same in every world; Holiday
        // Hare 1995's SPRITES.000 has no Jazz, its worlds' files do)
        let world = level_file.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let sprites = jj1::Sprites::load(&find_any(dir, &format!("SPRITES.{world}"), "SPRITES")?, Some(&find(dir, "MAINCHAR.000")?))?;
        let blocks = jj1::Blocks::load(&find_any(dir, &format!("BLOCKS.{world}"), "BLOCKS")?)?;
        let mut palette = [0u32; 256];
        for (i, c) in palette.iter_mut().enumerate() {
            let v = |k: usize| {
                let v = blocks.palette.get(i * 3 + k).copied().unwrap_or(0) as u32 & 0x3F;
                (v << 2) | (v >> 4)
            };
            *c = v(0) | v(1) << 8 | v(2) << 16 | 0xFF00_0000;
        }
        // the cards below the panel (320x55), 2048 bytes each, the 4 planes interleaved per row (jj1hud.rs)
        let mut cards = Vec::new();
        if let Some(d) = find(dir, "PANEL.000").ok().and_then(|p| std::fs::read(p).ok()).and_then(|f| crate::jj1hud::rle_block(&f, &mut 0)) {
            for card in 0..6 {
                let base = 55 * 320 + card * 2048;
                let px: Option<Vec<u8>> = (0..CARD_H * 64).map(|i| d.get(base + (i / 64) * 64 + (i % 64 & 3) * 16 + (i % 64 >> 2)).copied()).collect();
                cards.extend(px);
            }
        }
        let mut look = Jj1Look { sprites, anims: level.anims, poses: level.players, palette, cards, half: 12 };
        if let Some((n, _, _)) = look.frame(0x13, 0) {
            if let Some(Some(sp)) = look.sprites.sprites.get(n as usize) {
                look.half = sp.w as i32 / 2;
            }
        }
        Ok(look)
    }

    /// Pose `pose`'s frame `tick` (counted round): its sprite and the sprite's top-left from the origin
    /// (the feet line)
    fn frame(&self, pose: u8, tick: u32) -> Option<(u8, i32, i32)> {
        let n = *self.poses.get(pose as usize * 2)? as usize;
        let r = self.anims.get(n * 64..n * 64 + 64)?;
        let count = (r[6] as usize).max(1);
        let f = tick as usize % count;
        let sp = r[7 + f];
        let dx = r[0x1A + f].wrapping_add(self.sprites.dx.get(sp as usize).copied().unwrap_or(0)) as i8 as i32 * 4;
        let dy = r[0x2D + f].wrapping_add(self.sprites.dy.get(sp as usize).copied().unwrap_or(0)) as i8 as i32;
        Some((sp, dx, dy - r[5] as i32))
    }

    /// Sprite `n` with its top-left at (`x`, `y`) on the view
    fn blit(&self, frame: &mut [u32], w: usize, h: usize, n: u8, x: i32, y: i32) {
        let Some(Some(sp)) = self.sprites.sprites.get(n as usize) else { return };
        for sy in 0..sp.h as i32 {
            let py = y + sy;
            if py < 0 || py >= h as i32 {
                continue;
            }
            for sx in 0..sp.w as i32 {
                let px = x + sx;
                if px < 0 || px >= w as i32 {
                    continue;
                }
                if let Some(c) = sp.px[(sy * sp.w as i32 + sx) as usize] {
                    frame[py as usize * w + px as usize] = self.palette[c as usize];
                }
            }
        }
    }

    /// Whether there is a card for the JJ1 version of `weapon`
    pub fn has_card(&self, weapon: usize) -> bool {
        Self::card_of(weapon).is_some_and(|c| c < self.cards.len())
    }

    fn card_of(weapon: usize) -> Option<usize> {
        match weapon {
            0 => Some(0),
            5 => Some(1),
            4 => Some(2),
            1 => Some(3),
            6 => Some(5),
            _ => None,
        }
    }

    /// The JJ1 version of `weapon`'s icon: its PANEL.000 card at half size (32x13) with its middle at (`x`, `y`),
    /// the panel's black left out; `alpha` 0..255
    pub fn draw_card(&self, frame: &mut [u32], w: usize, h: usize, weapon: usize, x: f32, y: f32, alpha: u8) {
        let Some(card) = Self::card_of(weapon).and_then(|c| self.cards.get(c)) else { return };
        let (x0, y0) = (x as i32 - 16, y as i32 - 6);
        for cy in 0..(CARD_H as i32 / 2) {
            let py = y0 + cy;
            if py < 0 || py >= h as i32 {
                continue;
            }
            for cx in 0..32 {
                let px = x0 + cx;
                if px < 0 || px >= w as i32 {
                    continue;
                }
                let v = card[(cy as usize * 2) * 64 + cx as usize * 2];
                if v == 0x1F {
                    continue;
                }
                let c = self.palette[v as usize];
                let o = &mut frame[py as usize * w + px as usize];
                *o = if alpha == 255 { c } else { mix(*o, c, alpha) };
            }
        }
    }

    /// A JJ1 bullet's sprite `n` centred on (`x`, `y`) on the view
    pub fn draw_sprite(&self, frame: &mut [u32], w: usize, h: usize, n: u8, x: f32, y: f32) {
        let Some(Some(sp)) = self.sprites.sprites.get(n as usize) else { return };
        self.blit(frame, w, h, n, x as i32 - sp.w as i32 / 2, y as i32 - sp.h as i32 / 2);
    }

    /// Jazz in the JJ1 pose closest to what player `p` does (seg5's PlayLevel picks the same ones), at
    /// (`x`, `y`) on the view (the JJ2 player's position); `frames` the level's frame count
    pub fn draw_player(&self, frame: &mut [u32], w: usize, h: usize, p: &Player, state: i32, x: f32, y: f32, frames: f32) {
        let right = !p.base.has(jazz2_core::actors::state::IS_FACING_LEFT);
        let pick = |r: u8, l: u8| if right { r } else { l };
        let vx = p.base.speed.x;
        let (pose, every) = if state & s::HURT != 0 || p.base.health <= 0 {
            (pick(0x0D, 0x0C), 8.0)
        } else if state & s::SWIM != 0 || p.in_water {
            (pick(0x1B, 0x1A), 5.0)
        } else if state & s::LOOKUP != 0 {
            (0x18, 6.0)
        } else if state & s::CROUCH != 0 {
            (0x19, 6.0)
        } else if state & (s::JUMP | s::FALL | s::COPTER | s::BUTTSTOMP | s::SPRING | s::FREEFALL | s::UPPERCUT) != 0
            && state & 0x4000_0000 == 0
        {
            (if p.base.speed.y < 0.0 { pick(3, 2) } else { pick(0x0B, 0x0A) }, 6.0)
        } else if state & s::SHOOT != 0 {
            (pick(7, 6), 3.0)
        } else if state & s::PUSH != 0 {
            (pick(0x0F, 0x0E), 6.0)
        } else if vx.abs() > 0.5 {
            if (vx < 0.0) == right {
                (pick(0x20, 0x21), 4.0)
            } else if vx.abs() >= 4.0 {
                (pick(0x1D, 0x1C), 3.0)
            } else {
                (pick(1, 0), 5.0)
            }
        } else {
            (pick(0x13, 0x12), 8.0)
        };
        let Some((n, dx, dy)) = self.frame(pose, (frames / every) as u32) else { return };
        self.blit(frame, w, h, n, x as i32 - self.half + dx, y as i32 + 20 + dy);
    }
}
