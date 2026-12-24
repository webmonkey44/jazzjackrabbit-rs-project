//! Terminal output/input: ANSI text-mode cells, half-block pixel art for the
//! game, raw keyboard input (with key-release support via the kitty keyboard
//! protocol where the terminal offers it, timed releases otherwise).

use std::io::{Read, Write};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub struct Term {
    rx: Receiver<u8>,
    pub colors: String,
    last: String,
    pending: Vec<u8>,
}

fn stty(args: &[&str]) {
    let _ = std::process::Command::new("stty").args(args).stdin(std::fs::File::open("/dev/tty").map(std::process::Stdio::from).unwrap_or(std::process::Stdio::inherit())).status();
}

pub fn size() -> (usize, usize) {
    let out = std::process::Command::new("stty").arg("size").stdin(std::fs::File::open("/dev/tty").map(std::process::Stdio::from).unwrap_or(std::process::Stdio::inherit())).output();
    if let Ok(o) = out {
        let s = String::from_utf8_lossy(&o.stdout);
        let v: Vec<usize> = s.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if v.len() == 2 && v[0] > 0 && v[1] > 0 {
            return (v[1], v[0]);
        }
    }
    (80, 25)
}

impl Term {
    pub fn new(colors: &str) -> Term {
        stty(&["raw", "-echo"]);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut b = [0u8; 64];
            let mut inp = std::io::stdin();
            loop {
                match inp.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        for &c in &b[..n] {
                            if tx.send(c).is_err() {
                                return;
                            }
                        }
                    }
                }
            }
        });
        // alt screen, hide cursor, request kitty keyboard protocol (report event types)
        print!("\x1b[?1049h\x1b[?25l\x1b[>11u\x1b[2J");
        let _ = std::io::stdout().flush();
        Term { rx, colors: colors.to_string(), last: String::new(), pending: Vec::new() }
    }

    fn bytes(&mut self) -> Vec<u8> {
        let mut v = std::mem::take(&mut self.pending);
        while let Ok(c) = self.rx.try_recv() {
            v.push(c);
        }
        v
    }

    fn sgr(&self, fg: u32, bg: u32, out: &mut String) {
        use std::fmt::Write;
        match self.colors.as_str() {
            "truecolor" => {
                let _ = write!(out, "\x1b[38;2;{};{};{};48;2;{};{};{}m", fg >> 16, (fg >> 8) & 255, fg & 255, bg >> 16, (bg >> 8) & 255, bg & 255);
            }
            "256" => {
                let q = |c: u32| -> u32 {
                    let (r, g, b) = (c >> 16, (c >> 8) & 255, c & 255);
                    16 + 36 * (r * 5 / 255) + 6 * (g * 5 / 255) + b * 5 / 255
                };
                let _ = write!(out, "\x1b[38;5;{};48;5;{}m", q(fg), q(bg));
            }
            _ => {
                let q = |c: u32| -> u32 {
                    let (r, g, b) = (c >> 16, (c >> 8) & 255, c & 255);
                    let bright = (r + g + b) > 384;
                    let i = ((r > 96) as u32) | (((g > 96) as u32) << 1) | (((b > 96) as u32) << 2);
                    if bright { 90 + i } else { 30 + i }
                };
                let _ = write!(out, "\x1b[{};{}m", q(fg), q(bg) + 10);
            }
        }
    }

    /// Draw text-mode cells (attribute colours from the VGA palette).
    pub fn cells(&mut self, cells: &[(u8, u8)], w: usize, h: usize, pal: &dyn Fn(u8) -> u32) {
        let mut out = String::with_capacity(w * h * 24);
        out.push_str("\x1b[H");
        for y in 0..h {
            let mut last = (u32::MAX, u32::MAX);
            for x in 0..w {
                let (c, a) = cells[y * w + x];
                let (fg, bg) = (pal(a & 15), pal((a >> 4) & 7));
                if self.colors == "ascii" {
                    let ch = crate::font::cp437_to_unicode(c);
                    out.push(if ch.is_ascii() && !ch.is_control() { ch } else { match c { 0xB0..=0xB2 => ':', 0xDB..=0xDF => '#', 0xB3 | 0xBA => '|', 0xC4 | 0xCD => '-', 0xDA | 0xBF | 0xC0 | 0xD9 | 0xC3 | 0xB4 => '+', _ => ' ' } });
                    continue;
                }
                if (fg, bg) != last {
                    self.sgr(fg, bg, &mut out);
                    last = (fg, bg);
                }
                let ch = crate::font::cp437_to_unicode(c);
                out.push(if c == 0 { ' ' } else { ch });
            }
            out.push_str("\x1b[0m");
            if y + 1 < h {
                out.push_str("\r\n");
            }
        }
        if out != self.last {
            print!("{}", out);
            let _ = std::io::stdout().flush();
            self.last = out;
        }
    }

    /// Draw a palette-indexed frame with upper-half-block characters
    /// (two pixel rows per character), scaled to the terminal size.
    /// `ratio`: display width / height of the picture (4:3, square, wide)
    pub fn frame(&mut self, f: &crate::vga::Frame, ratio: f64) {
        let (tw, th) = size();
        let th = th.saturating_sub(1).max(1);
        // target pixel grid: tw x (2*th); keep 4:3 (or source) aspect
        let src_aspect = ratio;
        let mut w = tw;
        let mut h = (w as f64 / src_aspect) as usize; // in pixel rows (2 per char), char cells ~1:2
        if h > th * 2 {
            h = th * 2;
            w = (h as f64 * src_aspect) as usize;
        }
        let h = h & !1;
        let mut out = String::with_capacity(w * h * 20);
        out.push_str("\x1b[H");
        let ascii = self.colors == "ascii";
        const RAMP: &[u8] = b" .:-=+*#%@";
        for cy in 0..h / 2 {
            let mut last = (u32::MAX, u32::MAX);
            for cx in 0..w {
                let sx = cx * f.width / w;
                let sy0 = (cy * 2) * f.height / h;
                let sy1 = (cy * 2 + 1) * f.height / h;
                let top = f.palette[f.pixels[sy0 * f.width + sx] as usize];
                let bot = f.palette[f.pixels[sy1 * f.width + sx] as usize];
                if ascii {
                    let l = |c: u32| ((c >> 16) * 30 + ((c >> 8) & 255) * 59 + (c & 255) * 11) / 100;
                    let v = (l(top) + l(bot)) / 2;
                    out.push(RAMP[(v as usize * (RAMP.len() - 1)) / 255] as char);
                    continue;
                }
                if (top, bot) != last {
                    self.sgr(top, bot, &mut out);
                    last = (top, bot);
                }
                out.push('▀');
            }
            out.push_str("\x1b[0m\x1b[K\r\n");
        }
        print!("{}", out);
        let _ = std::io::stdout().flush();
    }

    /// Decode pending input. Returns (pc scancode, extended, pressed).
    pub fn poll(&mut self) -> Vec<(u8, bool, bool)> {
        let mut v = Vec::new();
        for (c, e, d, legacy) in self.poll_ex() {
            v.push((c, e, d));
            if legacy && d {
                v.push((c, e, false));
            }
        }
        v
    }

    /// Decode pending input: (scancode, extended, pressed, legacy). `legacy`
    /// events come from terminals without key-release reporting (press only).
    /// Kitty protocol `CSI code ; mods : event u` gives real releases.
    /// Ctrl+C is reported as scancode 0xFF.
    pub fn poll_ex(&mut self) -> Vec<(u8, bool, bool, bool)> {
        let b = self.bytes();
        let mut ev: Vec<(u8, bool, bool, bool)> = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == 0x1b && i + 1 < b.len() && b[i + 1] == b'[' {
                // CSI sequence
                let mut j = i + 2;
                while j < b.len() && !(0x40..=0x7E).contains(&b[j]) {
                    j += 1;
                }
                if j >= b.len() {
                    self.pending = b[i..].to_vec();
                    break;
                }
                let params = String::from_utf8_lossy(&b[i + 2..j]).to_string();
                let fin = b[j];
                let mut parts = params.split(';');
                let p0 = parts.next().unwrap_or("");
                let p1 = parts.next().unwrap_or("1");
                let event = p1.split(':').nth(1).and_then(|x| x.parse::<u32>().ok()).unwrap_or(1);
                let pressed = event != 3;
                let code: Option<(u8, bool)> = match fin {
                    b'A' => Some((0x48, true)),
                    b'B' => Some((0x50, true)),
                    b'C' => Some((0x4D, true)),
                    b'D' => Some((0x4B, true)),
                    b'H' => Some((0x47, true)),
                    b'F' => Some((0x4F, true)),
                    b'~' => match p0 {
                        "2" => Some((0x52, true)),
                        "3" => Some((0x53, true)),
                        "5" => Some((0x49, true)),
                        "6" => Some((0x51, true)),
                        "15" => Some((0x3F, false)),
                        "17" => Some((0x40, false)),
                        "18" => Some((0x41, false)),
                        "19" => Some((0x42, false)),
                        "20" => Some((0x43, false)),
                        "21" => Some((0x44, false)),
                        _ => None,
                    },
                    b'P' => Some((0x3B, false)),
                    b'Q' => Some((0x3C, false)),
                    b'R' => Some((0x3D, false)),
                    b'S' => Some((0x3E, false)),
                    b'u' => p0.parse::<u32>().ok().and_then(|cp| unicode_scan(cp)),
                    _ => None,
                };
                if fin == b'u' && p0 == "99" && p1.starts_with('5') {
                    ev.push((0xFF, false, true, false)); // ctrl+c in kitty mode
                } else if let Some((c, e)) = code {
                    ev.push((c, e, pressed, !params.contains(':')));
                }
                i = j + 1;
                continue;
            }
            if b[i] == 0x1b {
                // lone Esc
                ev.push((0x01, false, true, true));
                i += 1;
                continue;
            }
            if b[i] == 3 {
                ev.push((0xFF, false, true, false));
            } else if let Some((c, e)) = unicode_scan(b[i] as u32) {
                ev.push((c, e, true, true));
            }
            i += 1;
        }
        ev
    }
}

impl Drop for Term {
    fn drop(&mut self) {
        print!("\x1b[<u\x1b[0m\x1b[?25h\x1b[?1049l");
        let _ = std::io::stdout().flush();
        stty(&["sane"]);
    }
}

/// ASCII / kitty unicode codepoint -> PC scancode.
fn unicode_scan(cp: u32) -> Option<(u8, bool)> {
    let c = char::from_u32(cp)?.to_ascii_lowercase();
    let s = match c {
        '\r' | '\n' => 0x1C,
        '\t' => 0x0F,
        ' ' => 0x39,
        '\x7f' | '\x08' => 0x0E,
        '\x1b' => 0x01,
        '1'..='9' => 0x02 + (c as u8 - b'1'),
        '0' => 0x0B,
        '-' => 0x0C,
        '=' => 0x0D,
        ',' => 0x33,
        '.' => 0x34,
        '/' => 0x35,
        ';' => 0x27,
        '\'' => 0x28,
        '[' => 0x1A,
        ']' => 0x1B,
        c if c.is_ascii_lowercase() => {
            const L: &[u8; 26] = b"\x1e\x30\x2e\x20\x12\x21\x22\x23\x17\x24\x25\x26\x32\x31\x18\x19\x10\x13\x1f\x14\x16\x2f\x11\x2d\x15\x2c";
            L[(c as u8 - b'a') as usize]
        }
        _ => {
            // kitty functional keys (private use area)
            return match cp {
                57441 => Some((0x2A, false)), // left shift
                57447 => Some((0x36, false)), // right shift
                57442 => Some((0x1D, false)), // left ctrl
                57443 => Some((0x38, false)), // left alt
                _ => None,
            };
        }
    };
    Some((s, false))
}

/// For the setup UI: map scancode presses to setup keys.
pub fn to_setup_key(sc: u8, ext: bool) -> Option<crate::setup::Key> {
    use crate::setup::Key;
    Some(match (sc, ext) {
        (0x48, _) => Key::Up,
        (0x50, _) => Key::Down,
        (0x4B, _) => Key::Left,
        (0x4D, _) => Key::Right,
        (0x1C, _) => Key::Enter,
        (0x01, _) => Key::Esc,
        (0x47, _) => Key::Home,
        (0x4F, _) => Key::End,
        (0x49, _) => Key::PgUp,
        (0x51, _) => Key::PgDn,
        _ => return None,
    })
}

pub struct TermSetup {
    pub t: Term,
    pal: [u32; 16],
}

impl TermSetup {
    pub fn new(colors: &str) -> Self {
        let mut pal = [0u32; 16];
        const MAP: [u8; 16] = [0, 1, 2, 3, 4, 5, 20, 7, 56, 57, 58, 59, 60, 61, 62, 63];
        for i in 0..16 {
            let e = MAP[i];
            let c = |hi: u8, lo: u8| (42 * ((e >> hi) & 1) + 21 * ((e >> lo) & 1)) as u32 * 255 / 63;
            pal[i] = c(2, 5) << 16 | c(1, 4) << 8 | c(0, 3);
        }
        TermSetup { t: Term::new(colors), pal }
    }
}

impl crate::setup::Display for TermSetup {
    fn show(&mut self, s: &crate::setup::Screen) {
        let pal = self.pal;
        self.t.cells(&s.cells, crate::setup::W, crate::setup::H, &|i| pal[i as usize & 15]);
    }
    fn key(&mut self) -> Option<crate::setup::Key> {
        let deadline = Instant::now() + Duration::from_millis(1);
        let _ = deadline;
        for (sc, e, down) in self.t.poll() {
            if down {
                if let Some(k) = to_setup_key(sc, e) {
                    return Some(k);
                }
            }
        }
        None
    }
}
