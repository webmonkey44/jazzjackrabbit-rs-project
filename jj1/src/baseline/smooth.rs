//! Smooth frame rate (setup: Frame Rate = Smooth / a rate in Hz): an
//! optional, presentation-only view that shows in-between pictures during
//! levels, so scrolling and sprites move at the monitor's refresh (or any
//! rate) instead of in the game's own steps (a new level picture every
//! second 70 Hz VGA frame).
//!
//! The game runs exactly as always; this only decides what the window
//! shows. For every level frame the game shows (a level page flip, taken by
//! `wide::Tap`), the camera, the sprite draw list and the stock picture are
//! kept. A picture at time t is drawn one game step behind (so the next
//! step is known): between steps A and B the level view is drawn from the
//! level data (`wide::render_view`) at the camera interpolated between A
//! and B, and each sprite of B at its position interpolated from the same
//! object in A (`wide::match_lists`). What the renderer does not draw
//! itself (overlays such as the "DEMO" text, the sky's sun, see-through
//! effects) is taken from B's stock picture where the redraw of B differs
//! from it, at the same screen position. At the step times the picture is
//! the stock frame exactly. Menus, cut scenes, bonus stages and anything
//! not shown by a level page flip are shown as stock frames.

use crate::machine::Machine;
use crate::vga::Frame;
use crate::wide;
use std::collections::VecDeque;

/// One level picture the game showed
struct Step {
    /// virtual time it was shown (ns)
    t: u64,
    cam: (i32, i32),
    list: Vec<u8>,
    count: u16,
    stock: Frame,
    /// the tile map as it was (animated tiles change it)
    map: Vec<u8>,
    /// pixels (view rows) where the redraw differs from the stock picture
    resid: Vec<bool>,
    /// its number (counts every step of the level)
    serial: u32,
}

pub struct Smooth {
    steps: VecDeque<Step>,
    /// (frame count, tap frame, tap start) last looked at
    last_key: (u64, u64, u16),
    /// the shown frame is not a level picture (menus etc.): stock frames
    off_level: bool,
    serial: u32,
    /// what stays put on the screen over the level (the sky's sun, the
    /// "DEMO" text): per view pixel its colour and the step it was last
    /// seen (0: none), remembered while sprites or tiles pass in front
    fixed_val: Vec<u8>,
    fixed_at: Vec<u32>,
    /// ... and whether it is drawn over the sprites and tiles (text) or
    /// behind them (the sun, drawn in the sky)
    front: Vec<bool>,
}

impl Default for Smooth {
    fn default() -> Self {
        Self::new()
    }
}

impl Smooth {
    pub fn new() -> Smooth {
        let n = 320 * wide::VIEW_LINES;
        Smooth { steps: VecDeque::new(), last_key: (u64::MAX, 0, 0), off_level: true, serial: 0, fixed_val: vec![0; n], fixed_at: vec![0; n], front: vec![false; n] }
    }

    /// Not in a level (any more): forget the level's steps and overlay
    fn leave(&mut self) {
        self.off_level = true;
        self.steps.clear();
        self.fixed_at.iter_mut().for_each(|a| *a = 0);
        self.front.iter_mut().for_each(|a| *a = false);
    }

    /// Called from the front end's pump: note a newly shown frame
    pub fn observe(&mut self, m: &Machine) {
        let fc = m.hw.vga.frame_count;
        let f = &m.hw.vga.front;
        let Some(t) = m.hw.wide.as_ref() else {
            self.off_level = true;
            return;
        };
        // the frame is rendered at the retrace and the game takes its level
        // picture (pel panning write, `wide::capture`) just after: look
        // again when either changes
        let key = (fc, t.frame, t.start);
        if key == self.last_key {
            return;
        }
        self.last_key = key;
        // (the in-game menu over the level: stock frames, as off the level)
        let level = !f.text_mode && f.width == 320 && t.valid && !t.hold && fc.saturating_sub(t.frame) < 8;
        if !level {
            self.leave();
            return;
        }
        if t.start != m.hw.vga.shown_start {
            return; // this frame's capture not taken yet
        }
        self.off_level = false;
        let cam = (t.cam_x as i32, t.cam_y as i32);
        // the same level picture shown again (the game shows each step for
        // two VGA frames): only the newest stock copy matters
        if let Some(b) = self.steps.back_mut() {
            if b.cam == cam && b.list == t.list && b.count == t.count {
                if std::env::var_os("JAZZ_SMOOTH_LOG").is_some() {
                    eprintln!("[smooth same] fc {fc} cam {cam:?}");
                }
                b.stock = f.clone();
                return;
            }
        }
        let base = |s: u16| m.hw.sel_base(s);
        let mm = wide::Mem { ram: &m.hw.ram[..], dgroup: t.dgroup, vram: &m.hw.vga.planes[..], base: &base, map_copy: None };
        let mut redraw = f.clone();
        let mut mask = Vec::new();
        if !wide::render_view_mask(&mut redraw, &mm, cam.0, cam.1, &t.list, t.count, &|_| (0, 0), Some(&mut mask)) {
            self.leave();
            return;
        }
        let n = 320 * wide::VIEW_LINES;
        let resid: Vec<bool> = (0..n).map(|i| redraw.pixels[i] != f.pixels[i]).collect();
        self.serial += 1;
        let serial = self.serial;
        // the screen-fixed overlay: a residual pixel the same as in the
        // step before; gone where the sky shows plainly
        if let Some(p) = self.steps.back() {
            for i in 0..n {
                if resid[i] {
                    if p.resid[i] && p.stock.pixels[i] == f.pixels[i] {
                        self.fixed_val[i] = f.pixels[i];
                        self.fixed_at[i] = serial;
                        if mask[i] != wide::MASK_SKY {
                            self.front[i] = true;
                        }
                    }
                } else if mask[i] == wide::MASK_SKY {
                    self.fixed_at[i] = 0;
                    self.front[i] = false;
                }
            }
        }
        if std::env::var_os("JAZZ_SMOOTH_LOG").is_some() {
            eprintln!("[smooth step] t {:.4} fc {fc} tapframe {} cam {:?} count {}", m.hw.now as f64 / 1e9, t.frame, cam, t.count);
            if std::env::var_os("JAZZ_SMOOTH_LIST").is_some() {
                for k in 0..t.count as usize {
                    let d = k * 8;
                    let w = |o: usize| u16::from_le_bytes([t.list[d + o], t.list[d + o + 1]]);
                    eprintln!("    [{k}] x {} y {} s {:#x} mode {:#x} b7 {:#x}", w(0) as i16 as i32 * 4 - cam.0, w(2) as i16 as i32 - cam.1, w(4), t.list[d + 6], t.list[d + 7]);
                }
            }
        }
        let map = mm.map_bytes().unwrap_or_default();
        self.steps.push_back(Step { t: m.hw.now, cam, list: t.list.clone(), count: t.count, stock: f.clone(), map, resid, serial });
        while self.steps.len() > 4 {
            self.steps.pop_front();
        }
    }

    /// The picture for virtual time `now`, or None to show the stock frame
    pub fn picture(&self, m: &Machine, now: u64) -> Option<Frame> {
        if self.off_level || self.steps.len() < 2 {
            return None;
        }
        let n = self.steps.len();
        // one step behind: the newest interval sets the delay
        let delay = (self.steps[n - 1].t - self.steps[n - 2].t).clamp(10_000_000, 60_000_000);
        let r = now.saturating_sub(delay);
        let (a, b) = match (1..n).rev().find(|&i| self.steps[i - 1].t <= r) {
            Some(i) => (&self.steps[i - 1], &self.steps[i]),
            None => return Some(self.steps[0].stock.clone()),
        };
        if r >= b.t {
            return Some(b.stock.clone());
        }
        let span = (b.t - a.t).max(1) as f64;
        let al = ((r - a.t) as f64 / span).clamp(0.0, 1.0);
        // a camera jump (level start, warp): no in-between pictures
        if (b.cam.0 - a.cam.0).abs() > 64 || (b.cam.1 - a.cam.1).abs() > 64 {
            return Some(if al < 0.5 { a.stock.clone() } else { b.stock.clone() });
        }
        let lerp = |p: i32, q: i32| p + ((q - p) as f64 * al).round() as i32;
        let cam = (lerp(a.cam.0, b.cam.0), lerp(a.cam.1, b.cam.1));
        let moves = wide::match_lists(&a.list, a.count, &b.list, b.count);
        let shift = |k: usize| match moves.get(k).copied().flatten() {
            Some((dx, dy)) => (((dx as f64) * (1.0 - al)).round() as i32, ((dy as f64) * (1.0 - al)).round() as i32),
            None => (0, 0),
        };
        let t = m.hw.wide.as_ref()?;
        let base = |s: u16| m.hw.sel_base(s);
        let map_copy = if b.map.len() == 0x8000 { Some(&b.map[..]) } else { None };
        let mm = wide::Mem { ram: &m.hw.ram[..], dgroup: t.dgroup, vram: &m.hw.vga.planes[..], base: &base, map_copy };
        let mut out = b.stock.clone();
        let mut mask = Vec::new();
        if !wide::render_view_mask(&mut out, &mm, cam.0, cam.1, &b.list, b.count, &shift, Some(&mut mask)) {
            return Some(b.stock.clone());
        }
        let h = wide::VIEW_LINES as i32;
        let n = 320 * wide::VIEW_LINES;
        let fixed = |i: usize| self.fixed_at[i] != 0 && b.serial.saturating_sub(self.fixed_at[i]) <= 16;
        // what the redraw lacks that moves with the level (see-through
        // effects, anything the renderer misses), from B's stock picture
        let (ox, oy) = (b.cam.0 - cam.0, b.cam.1 - cam.1);
        let mut put = vec![false; n];
        for (i, &d) in b.resid.iter().enumerate() {
            let v = b.stock.pixels[i];
            if !d || (fixed(i) && self.fixed_val[i] == v) {
                continue;
            }
            let (x, y) = ((i % 320) as i32 + ox, (i / 320) as i32 + oy);
            if (0..320).contains(&x) && (0..h).contains(&y) {
                let j = (y * 320 + x) as usize;
                out.pixels[j] = v;
                put[j] = true;
            }
        }
        // what stays put on the screen: over everything (text), or in the
        // sky behind the tiles and sprites (the sun)
        for i in 0..n {
            if fixed(i) && !put[i] && (self.front[i] || mask[i] == wide::MASK_SKY) {
                out.pixels[i] = self.fixed_val[i];
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_follows_moved_objects() {
        // two entries; both moved a little, listed in swapped order
        let mut a = vec![0u8; 0x80 * 8];
        let mut b = vec![0u8; 0x80 * 8];
        let put = |l: &mut Vec<u8>, k: usize, col: i16, y: i16| {
            l[k * 8..k * 8 + 2].copy_from_slice(&col.to_le_bytes());
            l[k * 8 + 2..k * 8 + 4].copy_from_slice(&y.to_le_bytes());
        };
        put(&mut a, 0, 10, 100);
        put(&mut a, 1, 50, 20);
        put(&mut b, 0, 51, 22);
        put(&mut b, 1, 11, 101);
        let m = wide::match_lists(&a, 2, &b, 2);
        assert_eq!(m, vec![Some((-4, -2)), Some((-4, -1))]);
    }
}
