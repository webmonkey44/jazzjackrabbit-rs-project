//! Optional gameplay settings that act once per logic frame (setup:
//! Gameplay Options). Nothing here is created unless one of them is on, so
//! the default plays the original exactly. Runs at the HUD probe
//! (seg4:329D), after the player has moved, like the Jazz 2 moves.
//!
//! - Level Mode "flying": the airboard (E20Ah = 457h) is put back whenever
//!   the player has none (not over the spaceship, 8AEh).
//! - Level Mode "underwater": the player's own movement already treats
//!   every row as under water (game::player_water); on levels with water
//!   (palette effect E428h 3..7 or 0Bh) the water itself is raised above
//!   the level (E182h and its target 363Ch), so the shading and the fish
//!   follow.
//! - Dodge (with Projectile Combat): game key 4 (setup's Game Key 4, else the
//!   scan code at 3DDDh, unused
//!   by the original) dashes the player 5 pixels a frame for 10 frames the
//!   way they face (E1F1h), through nothing solid, with 16 frames of the
//!   game's own after-hit invulnerability (E204h: no hits, the sparkle
//!   trail). Then 40 frames before the next one.
//! - Unlimited ammo: every frame the guns the game's own all-weapons cheat
//!   (gunhed) fills are kept full (ammo words E234h + 2 * gun: guns 1..3
//!   and TNT, gun 5, at 99); gun 4 (E23Ch, given by items 39/40 only on
//!   some levels) is kept full once the level has given it.
//! - Health regeneration (slow / fast): after a while without losing
//!   energy (E1C8h; a hit costs 8, a carrot gives 8, the maximum is E1C2h),
//!   it comes back one point at a time: slow waits 6 s, then a point a
//!   second (a hit in 8 s); fast waits 3 s, then a point every 1/3 s.
//! - Kill heal: each enemy killed (the level's kill count E178h goes up)
//!   or enemy bullet shot down (Projectile Combat, game::SHOT_DOWNS) has a
//!   1 in 4 chance to give back one hit's worth (8, up to the maximum).
//! - Fix Original Bugs, Dreempipes 2 (LEVEL1.014): the drain pickup at cell
//!   (37,53) sets the water to row 53. Taken from below, out of the hidden
//!   bottom pipe, after the shaft at column 95 has been climbed (its pickups
//!   are used up), it leaves the shaft dry and the level cannot be finished.
//!   So the bottom pipe's top (row 57) is closed to a player rising into
//!   column 37; going down that column and the rest of the pipe are as in
//!   the original.
//! - Fix Original Bugs, Orbitus (LEVEL1.005): the springs at (117..120, 12)
//!   sit over a pit on tiles that are mostly not solid. They are moved up a
//!   row onto a solid floor, as the Orbitus 2 patch has them (orbitus_floor).

use super::{g16, g8, s16};
use crate::machine::Machine;

pub struct Gameplay {
    mode: u8,
    dodge: bool,
    ammo: bool,
    /// game key 4 from setup (0: the game's own, 3DDDh)
    key4: u8,
    prev_key: bool,
    dash: u32,
    cooldown: u32,
    /// health regeneration: 0 off, 1 slow, 2 fast
    regen: u8,
    heal: bool,
    last_energy: i16,
    calm: u32,
    kills: u16,
    shots: u32,
    rng: u32,
    /// Fix Original Bugs: the Dreempipes 2 drain gate
    fix: bool,
    prev_top: i16,
}

const DASH_FRAMES: u32 = 10;
const DASH_PX: i16 = 5;
const SAFE_FRAMES: u16 = 16;
const COOLDOWN: u32 = 40;

impl Gameplay {
    #[allow(clippy::too_many_arguments)]
    pub fn new(mode: u8, dodge: bool, ammo: bool, key4: u8, regen: u8, heal: bool, fix: bool) -> Option<Gameplay> {
        if mode == 0 && !dodge && !ammo && regen == 0 && !heal && !fix {
            return None;
        }
        Some(Gameplay { mode, dodge, ammo, key4, prev_key: false, dash: 0, cooldown: 0, regen, heal, last_energy: 0, calm: 0, kills: 0, shots: 0, rng: 0x2545_F491, fix, prev_top: 0 })
    }

    /// energy + n, up to the level's maximum
    fn give(m: &mut Machine, n: i16) {
        let (e, mx) = (g16(m, 0xE1C8) as i16, g8(m, 0xE1C2) as i16);
        if e >= 0 && e < mx {
            s16(m, 0xE1C8, (e + n).min(mx) as u16);
        }
    }

    fn health_tick(&mut self, m: &mut Machine, busy: bool) {
        let e = g16(m, 0xE1C8) as i16;
        if e < self.last_energy || busy {
            self.calm = 0;
        }
        self.last_energy = e;
        if self.regen != 0 && !busy {
            let (wait, every) = if self.regen == 1 { (360, 60) } else { (180, 20) };
            self.calm += 1;
            if self.calm >= wait && (self.calm - wait) % every == every - 1 {
                Self::give(m, 1);
            }
        }
        // kills and shot-down bullets since the last frame (the kill count
        // starts again at each level)
        let kills = g16(m, 0xE178);
        let shots = super::game::SHOT_DOWNS.load(std::sync::atomic::Ordering::Relaxed);
        let mut events = kills.wrapping_sub(self.kills) as u32 * (kills > self.kills) as u32 + shots.wrapping_sub(self.shots);
        self.kills = kills;
        self.shots = shots;
        if self.heal && !busy {
            while events > 0 {
                events -= 1;
                // xorshift32
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 17;
                self.rng ^= self.rng << 5;
                if self.rng % 4 == 0 {
                    Self::give(m, 8);
                }
            }
        }
        self.last_energy = g16(m, 0xE1C8) as i16;
    }

    pub fn tick(&mut self, m: &mut Machine) {
        // not while dying, respawning or leaving the level
        let busy = (g16(m, 0xE212) as i16) >= 2 || (g16(m, 0xE1DC) as i16) > 0 || g8(m, 0xE666) != 0;
        match self.mode {
            1 if !busy && g16(m, 0xE20A) == 0 => s16(m, 0xE20A, 0x457),
            2 => {
                let w = g8(m, 0xE428);
                if (3..8).contains(&w) || w == 0x0B {
                    s16(m, 0xE182, 0xFFC0);
                    s16(m, 0x363C, 0xFFC0);
                }
            }
            _ => {}
        }
        if self.dodge {
            self.dodge_tick(m, busy);
        }
        if self.fix {
            self.drain_gate(m, busy);
            orbitus_floor(m);
        }
        if self.regen != 0 || self.heal {
            self.health_tick(m, busy);
        }
        if self.ammo {
            for a in [0xE236u16, 0xE238, 0xE23A, 0xE23E] {
                s16(m, a, 99);
            }
            if g16(m, 0xE23C) != 0 {
                s16(m, 0xE23C, 99);
            }
        }
    }

    /// Dreempipes 2: no rising from the bottom pipe (top at row 57) into
    /// column 37, the way up to the drain pickup (see the module notes)
    fn drain_gate(&mut self, m: &mut Machine, busy: bool) {
        const GATE: i16 = 57 * 32;
        const COL: i16 = 37 * 32;
        let (x, y) = (g16(m, 0xE184) as i16, g16(m, 0xE188) as i16);
        let prev = std::mem::replace(&mut self.prev_top, y);
        if busy || g8(m, 0xE1D4) != 14 || g8(m, 0xE1D6) != 1 {
            return;
        }
        // E1D4h world, E1D6h level; the player's box: 24 pixels from x + 4, 34 pixels from y (g3DCCh)
        if x + 4 < COL + 32 && x + 28 > COL && prev >= GATE && y < GATE {
            s16(m, 0xE188, GATE as u16);
            if (g16(m, 0xE46E) as i16) < 0 {
                s16(m, 0xE46E, 0);
            }
            self.prev_top = GATE;
        }
    }

    fn dodge_tick(&mut self, m: &mut Machine, busy: bool) {
        let sc = if self.key4 != 0 { self.key4 as u16 } else { g8(m, 0x3DDD) as u16 };
        let key = sc != 0 && g8(m, 0x3DDE + sc) != 0;
        let press = key && !self.prev_key;
        self.prev_key = key;
        if busy {
            self.dash = 0;
            return;
        }
        if self.cooldown > 0 {
            self.cooldown -= 1;
        }
        if press && self.cooldown == 0 && self.dash == 0 {
            self.dash = DASH_FRAMES;
            self.cooldown = COOLDOWN;
            if g16(m, 0xE204) < SAFE_FRAMES {
                s16(m, 0xE204, SAFE_FRAMES);
            }
            let s = g8(m, 0xE43C) as u16;
            super::game::jj2_sound(m, s);
        }
        if self.dash > 0 {
            self.dash -= 1;
            let dir: i16 = if g8(m, 0xE1F1) != 0 { 1 } else { -1 };
            for _ in 0..DASH_PX {
                if !step_x(m, dir) {
                    self.dash = 0;
                    break;
                }
            }
        }
    }
}

/// Orbitus (LEVEL1.005, world 5 level 1): the springs at cells (117..120,
/// 12) sit on tiles that are mostly not solid. Rewrite them the way the
/// Orbitus 2 patch does (springs one row up, a solid floor under them), on
/// the original layout only: other versions of the level are left alone.
/// The map (far DS:78D8h) is column-major, 2 bytes a cell, 64 cells a column.
fn orbitus_floor(m: &mut Machine) {
    const OLD: [[u16; 2]; 4] = [[0x0065, 0x1680], [0x0065, 0x167E], [0x0065, 0x167E], [0x0065, 0x167F]];
    const NEW: [[u16; 2]; 4] = [[0x167A, 0x0012], [0x1678, 0x0012], [0x1678, 0x0012], [0x1679, 0x0012]];
    if g8(m, 0xE1D4) != 5 || g8(m, 0xE1D6) != 1 {
        return;
    }
    let (mo, ms) = (g16(m, 0x78D8), g16(m, 0x78DA));
    let base = m.hw.sel_base(ms);
    let cell = |x: u16, y: u16| base + mo.wrapping_add(x << 7).wrapping_add(y << 1) as u32;
    use crate::cpu::Bus;
    for (i, x) in (117u16..=120).enumerate() {
        for (j, y) in [11u16, 12].into_iter().enumerate() {
            if Bus::rd16(&mut m.hw, cell(x, y)) != OLD[i][j] {
                return;
            }
        }
    }
    for (i, x) in (117u16..=120).enumerate() {
        for (j, y) in [11u16, 12].into_iter().enumerate() {
            Bus::wr16(&mut m.hw, cell(x, y), NEW[i][j]);
        }
    }
}

/// move the player one pixel sideways unless a wall is there (the probes
/// level_move_x uses; the map probes take x in 4-pixel columns)
fn step_x(m: &mut Machine, dir: i16) -> bool {
    let nx = (g16(m, 0xE184) as i16).wrapping_add(dir);
    if !(0..=0x1FE0).contains(&nx) {
        return false;
    }
    let edge: u16 = if dir < 0 { 0 } else { 8 };
    let x = ((nx as u16) >> 2).wrapping_add(edge);
    let y = g16(m, 0xE188);
    let open = super::game::jj2_map_free(m, x, y.wrapping_add(6)) && super::game::jj2_map_free(m, x, y.wrapping_add(0x12));
    if open {
        s16(m, 0xE184, nx as u16);
        s16(m, 0xE186, (nx as u16) >> 2);
    }
    open
}
