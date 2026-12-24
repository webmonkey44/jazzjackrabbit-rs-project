//! The cheat prompt's optional faces (setup: Gameplay Options -> Cheat
//! Entry). The original prompt (P in a level, then Backspace and the
//! letters, typed blind) is `original`. `menu` lists the 16 codes (read
//! from the game's own table at DS:0682h) to pick with the arrows and
//! Enter; `box` shows what is typed in a box (Backspace deletes, Enter
//! tries it). Either way the chosen code goes through the game's own
//! effect switch (cheat_entry), so the cheats act exactly as typed ones.
//!
//! Drawn straight into the shown VGA page (the level is paused while the
//! prompt is up, as in the original), 8x8 letters from the VGA font; every
//! pixel drawn over is put back before the game goes on.

use super::{g8, s8};
use crate::machine::Machine;
use std::collections::HashMap;

/// 0 original, 1 menu, 2 box
pub static CHEAT_UI: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn mode() -> u8 {
    CHEAT_UI.load(std::sync::atomic::Ordering::Relaxed)
}

/// what each code does (the order of the table at DS:0682h)
const WHAT: [&str; 16] = [
    "all guns, full ammo",
    "full energy, invincible",
    "sneakers on/off",
    "airboard on/off",
    "shield on/off",
    "enemies +10 hits",
    "quit to DOS",
    "flash and sound",
    "extra life",
    "helper bird on/off",
    "finish the level",
    "warp somewhere",
    "memory and position",
    "+100000 points",
    "greetings screen",
    "jump higher",
];

const LETTERS: &[(u8, char)] = &[
    (0x10, 'q'), (0x11, 'w'), (0x12, 'e'), (0x13, 'r'), (0x14, 't'), (0x15, 'y'), (0x16, 'u'), (0x17, 'i'), (0x18, 'o'), (0x19, 'p'),
    (0x1E, 'a'), (0x1F, 's'), (0x20, 'd'), (0x21, 'f'), (0x22, 'g'), (0x23, 'h'), (0x24, 'j'), (0x25, 'k'), (0x26, 'l'),
    (0x2C, 'z'), (0x2D, 'x'), (0x2E, 'c'), (0x2F, 'v'), (0x30, 'b'), (0x31, 'n'), (0x32, 'm'),
    (0x02, '1'), (0x03, '2'), (0x04, '3'), (0x05, '4'), (0x06, '5'), (0x07, '6'), (0x08, '7'), (0x09, '8'), (0x0A, '9'), (0x0B, '0'),
];

fn letter(sc: u8) -> Option<char> {
    LETTERS.iter().find(|l| l.0 == sc).map(|l| l.1)
}

/// the 16 codes as text (Pascal strings of scan codes, 8 bytes each)
fn codes(m: &mut Machine) -> Vec<String> {
    (0..16u16)
        .map(|k| {
            let a = 0x0682 + k * 8;
            let n = g8(m, a).min(7);
            (1..=n as u16).map(|i| letter(g8(m, a + i)).unwrap_or('?')).collect()
        })
        .collect()
}

/// the next key pressed (scan code; the keyboard handler leaves make codes
/// in 3DD4h, which the prompt clears)
fn key(m: &mut Machine) -> Result<u8, String> {
    s8(m, 0x3DD4, 0);
    super::wait_until(m, 3, |_| u64::MAX, |m| g8(m, 0x3DD4) != 0)?;
    let k = g8(m, 0x3DD4);
    s8(m, 0x3DD4, 0);
    Ok(k)
}

struct Canvas {
    saved: HashMap<(usize, usize), u8>,
    fg: u8,
    bg: u8,
    hi: u8,
    dim: u8,
}

impl Canvas {
    fn new(m: &mut Machine) -> Canvas {
        let v = &m.hw.vga;
        Canvas { saved: HashMap::new(), fg: v.nearest(63, 63, 63), bg: v.nearest(0, 0, 24), hi: v.nearest(50, 40, 0), dim: v.nearest(40, 40, 48) }
    }

    fn px(&mut self, m: &mut Machine, x: u32, y: u32, c: u8) {
        if let Some((a, p)) = m.hw.vga.px_slot(x, y) {
            let old = m.hw.vga.planes[a][p];
            self.saved.entry((a, p)).or_insert(old);
            m.hw.vga.planes[a][p] = c;
        }
    }

    fn rect(&mut self, m: &mut Machine, x: u32, y: u32, w: u32, h: u32, c: u8) {
        for j in y..y + h {
            for i in x..x + w {
                self.px(m, i, j, c);
            }
        }
    }

    /// a line of 8x8 letters (the VGA 8x16 font, row pairs OR-ed)
    fn text(&mut self, m: &mut Machine, x: u32, y: u32, s: &str, fg: u8, bg: u8) {
        for (i, ch) in s.chars().enumerate() {
            let g = m.hw.vga.font.get(ch as usize & 0xFF).copied().unwrap_or([0; 16]);
            for r in 0..8u32 {
                let bits = g[2 * r as usize] | g[2 * r as usize + 1];
                for b in 0..8u32 {
                    let on = bits & (0x80 >> b) != 0;
                    self.px(m, x + i as u32 * 8 + b, y + r, if on { fg } else { bg });
                }
            }
        }
    }

    fn restore(self, m: &mut Machine) {
        for ((a, p), v) in self.saved {
            m.hw.vga.planes[a][p] = v;
        }
    }
}

const X0: u32 = 20;
const Y0: u32 = 4;
const COLS: usize = 35;

fn frame(c: &mut Canvas, m: &mut Machine, lines: usize, title: &str, foot: &str) {
    let w = COLS as u32 * 8 + 8;
    let h = (lines as u32 + 2) * 8 + 10;
    c.rect(m, X0 - 2, Y0 - 2, w + 4, h + 4, c.fg);
    c.rect(m, X0, Y0, w, h, c.bg);
    let (fg, bg) = (c.fg, c.bg);
    c.text(m, X0 + 4, Y0 + 2, &format!("{title:^COLS$}"), fg, bg);
    let dim = c.dim;
    c.text(m, X0 + 4, Y0 + 6 + (lines as u32 + 1) * 8, &format!("{foot:^COLS$}"), dim, bg);
}

/// Run the chosen face of the prompt: Some(code number) or None
pub fn run(m: &mut Machine) -> Result<Option<u16>, String> {
    let names = codes(m);
    let mut c = Canvas::new(m);
    let r = if mode() == 2 { typed(m, &mut c, &names) } else { menu(m, &mut c, &names) };
    c.restore(m);
    r
}

fn menu(m: &mut Machine, c: &mut Canvas, names: &[String]) -> Result<Option<u16>, String> {
    let mut sel = 0usize;
    loop {
        frame(c, m, names.len(), "CHEATS", "Up/Down  Enter: use  Esc: cancel");
        for (i, n) in names.iter().enumerate() {
            let (fg, bg) = if i == sel { (c.bg, c.hi) } else { (c.fg, c.bg) };
            let s = format!(" {:<8} {}", n, WHAT[i]);
            c.text(m, X0 + 4, Y0 + 4 + (i as u32 + 1) * 8, &format!("{s:<COLS$}"), fg, bg);
        }
        match key(m)? {
            0x48 => sel = (sel + names.len() - 1) % names.len(),
            0x50 => sel = (sel + 1) % names.len(),
            0x47 => sel = 0,
            0x4F => sel = names.len() - 1,
            0x1C | 0x39 => return Ok(Some(sel as u16)),
            0x01 => return Ok(None),
            sc => {
                // a letter jumps to the next code starting with it
                if let Some(ch) = letter(sc) {
                    if let Some(j) = (1..=names.len()).map(|d| (sel + d) % names.len()).find(|&j| names[j].starts_with(ch)) {
                        sel = j;
                    }
                }
            }
        }
    }
}

fn typed(m: &mut Machine, c: &mut Canvas, names: &[String]) -> Result<Option<u16>, String> {
    let mut s = String::new();
    let mut note = String::new();
    loop {
        frame(c, m, 3, "TYPE A CHEAT", "Enter: use  Backspace: delete  Esc");
        let (fg, bg, dim) = (c.fg, c.bg, c.dim);
        c.text(m, X0 + 4, Y0 + 12, &format!("{:<COLS$}", format!(" > {s}_")), fg, bg);
        c.text(m, X0 + 4, Y0 + 28, &format!("{note:^COLS$}"), dim, bg);
        match key(m)? {
            0x01 => return Ok(None),
            0x0E => {
                s.pop();
                note.clear();
            }
            0x1C => match names.iter().position(|n| *n == s) {
                Some(k) => return Ok(Some(k as u16)),
                None => note = "no such cheat".into(),
            },
            sc => {
                if let Some(ch) = letter(sc) {
                    if s.len() < 10 {
                        s.push(ch);
                    }
                    note.clear();
                }
            }
        }
    }
}
