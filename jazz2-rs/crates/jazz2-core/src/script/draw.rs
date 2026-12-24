//! What scripts draw (`jjDrawSprite()`..., `jjCANVAS`, `jjOBJ::draw()`): recorded here and painted by the
//! platform. The sprite modes, text spacing and text colours follow the real JJ2+ 6.6d, measured in 16-bit colour.
//! Nothing is recorded in a headless run, and nothing here feeds back into the game.

use std::rc::Rc;

/// `SPRITE::Mode`
pub mod mode {
    pub const NORMAL: u8 = 0;
    pub const TRANSLUCENT: u8 = 1;
    pub const TINTED: u8 = 2;
    pub const GEM: u8 = 5;
    pub const INVISIBLE: u8 = 10;
    pub const SINGLECOLOR: u8 = 11;
    pub const NEONGLOW: u8 = 15;
    pub const FROZEN: u8 = 16;
    pub const PLAYER: u8 = 17;
    pub const PALSHIFT: u8 = 18;
    pub const SHADOW: u8 = 20;
    pub const SINGLEHUE: u8 = 21;
    pub const BRIGHTNESS: u8 = 22;
    pub const TRANSLUCENTCOLOR: u8 = 23;
    pub const TRANSLUCENTPLAYER: u8 = 24;
    pub const TRANSLUCENTPALSHIFT: u8 = 25;
    pub const TRANSLUCENTSINGLEHUE: u8 = 26;
    pub const ALPHAMAP: u8 = 27;
    pub const MENUPLAYER: u8 = 28;
    pub const BLEND_NORMAL: u8 = 29;
    pub const BLEND_DARKEN: u8 = 30;
    pub const BLEND_LIGHTEN: u8 = 31;
    pub const BLEND_HUE: u8 = 32;
    pub const BLEND_SATURATION: u8 = 33;
    pub const BLEND_COLOR: u8 = 34;
    pub const BLEND_LUMINANCE: u8 = 35;
    pub const BLEND_MULTIPLY: u8 = 36;
    pub const BLEND_SCREEN: u8 = 37;
    pub const BLEND_DISSOLVE: u8 = 38;
    pub const BLEND_OVERLAY: u8 = 39;
    pub const BLEND_HARDLIGHT: u8 = 40;
    pub const BLEND_SOFTLIGHT: u8 = 41;
    pub const BLEND_DIFFERENCE: u8 = 42;
    pub const BLEND_DODGE: u8 = 43;
    pub const BLEND_BURN: u8 = 44;
    pub const BLEND_EXCLUSION: u8 = 45;
    pub const TRANSLUCENTTILE: u8 = 46;
    pub const CHROMAKEY: u8 = 47;
    pub const MAPPING: u8 = 48;
    pub const TRANSLUCENTMAPPING: u8 = 49;
}

/// A sprite's palette indices (0: nothing there)
#[derive(Clone, Debug)]
pub struct Picture {
    pub w: i32,
    pub h: i32,
    pub hot: (i32, i32),
    pub px: Rc<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub enum Shape {
    /// a negative scale flips; `angle`: 1024 a turn
    Sprite { pic: Picture, scale: (f32, f32), angle: i32 },
    Rect { w: i32, h: i32, color: u8 },
    /// a tile as `jjTileSet[]` numbers it (with its flips); quadrant 4 is the whole tile
    Tile { tile: u16, quadrant: u8 },
    /// `drawSwingingVineSpriteFromCurFrame()`
    Vine { pic: Picture, length: i32, curvature: i32 },
}

#[derive(Clone, Debug)]
pub struct Draw {
    pub x: f32,
    pub y: f32,
    pub shape: Shape,
    pub mode: u8,
    pub param: u8,
    /// the JJ2 layer it is drawn in front of, and the one it is placed on
    pub layer: i8,
    pub layer_xy: u8,
    /// the colours of a `jjSpriteModeSetMapping()` mapping
    pub map: Option<Rc<Vec<[u8; 3]>>>,
}

/// Which hook gets a canvas
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    Ammo,
    Health,
    Lives,
    PlayerTimer,
    Score,
    GameModeHud,
    /// `onDrawLayer1()` to `onDrawLayer8()`
    Layer(u8),
}

/// 13 `SPRITE::GEM` parameters and `SPRITE::FROZEN`, 256 colours each
static MEASURED: &[u8] = include_bytes!("sprite_modes.bin");

fn measured(table: usize, index: u8) -> [f32; 3] {
    let at = (table * 256 + index as usize) * 3;
    [MEASURED[at] as f32, MEASURED[at + 1] as f32, MEASURED[at + 2] as f32]
}

/// The palettes a sprite mode needs: `0xAABBGGRR` colours
pub struct Palettes<'a> {
    pub level: &'a [u32],
    pub player: Option<&'a [u32]>,
    pub map: Option<&'a [[u8; 3]]>,
}

fn split(c: u32) -> [f32; 3] {
    [(c & 0xff) as f32, ((c >> 8) & 0xff) as f32, ((c >> 16) & 0xff) as f32]
}

fn mix(s: [f32; 3], d: [f32; 3], a: f32) -> [f32; 3] {
    [s[0] * a + d[0] * (1.0 - a), s[1] * a + d[1] * (1.0 - a), s[2] * a + d[2] * (1.0 - a)]
}

/// Hue (0 to 6; blue for a grey, as JJ2+ has it), lightness and saturation (full for black)
fn hls(c: [f32; 3]) -> (f32, f32, f32) {
    let c = [c[0] / 255.0, c[1] / 255.0, c[2] / 255.0];
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let (l, d) = ((hi + lo) / 2.0, hi - lo);
    if d <= 0.0 {
        return (0.0, l, 0.0);
    }
    let s = if l <= 0.5 { d / (hi + lo) } else { d / (2.0 - hi - lo) };
    let h = if hi == c[0] {
        (c[1] - c[2]) / d
    } else if hi == c[1] {
        2.0 + (c[2] - c[0]) / d
    } else {
        4.0 + (c[0] - c[1]) / d
    };
    (h.rem_euclid(6.0), l, s)
}

fn from_hls(h: f32, l: f32, s: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [(r + m) * 255.0, (g + m) * 255.0, (b + m) * 255.0]
}

/// One channel (0 to 255) of a `BLEND_` mode
fn channel(mode: u8, s: f32, d: f32) -> f32 {
    let screen = |s: f32, d: f32| 255.0 - (255.0 - s) * (255.0 - d) / 255.0;
    match mode {
        mode::BLEND_DARKEN => s.min(d),
        mode::BLEND_LIGHTEN => s.max(d),
        mode::BLEND_MULTIPLY => s * d / 255.0,
        mode::BLEND_SCREEN => screen(s, d),
        mode::BLEND_OVERLAY => if d < 128.0 { 2.0 * s * d / 255.0 } else { 255.0 - 2.0 * (255.0 - s) * (255.0 - d) / 255.0 },
        mode::BLEND_HARDLIGHT => if s < 128.0 { 2.0 * s * d / 255.0 } else { 255.0 - 2.0 * (255.0 - s) * (255.0 - d) / 255.0 },
        mode::BLEND_SOFTLIGHT => {
            let (s, d) = (s / 255.0, d / 255.0);
            255.0 * ((1.0 - 2.0 * s) * d * d + 2.0 * s * d)
        }
        mode::BLEND_DIFFERENCE => (s - d).abs(),
        mode::BLEND_DODGE => (s + d).min(255.0),
        mode::BLEND_BURN => (s + d - 255.0).max(0.0),
        mode::BLEND_EXCLUSION => s + d - 2.0 * s * d / 255.0,
        _ => s,
    }
}

/// The colour palette index `index` (not 0) gives over `dst` in a sprite mode; `dice` is any number that differs
/// from pixel to pixel (`BLEND_DISSOLVE`)
pub fn pixel(mode: u8, param: u8, index: u8, dst: u32, p: &Palettes, dice: u8) -> u32 {
    let of = |pal: &[u32], i: u8| split(pal.get(i as usize).copied().unwrap_or(0));
    let own = of(p.level, index);
    let d = split(dst);
    let hue = |i: u8| of(p.level, param.wrapping_add(i % 8));
    let out = match mode {
        mode::NORMAL => own,
        mode::TRANSLUCENT => mix(own, d, 0.5),
        mode::TINTED => mix(own, of(p.level, param), 0.5),
        mode::GEM if param > 12 => return dst,
        mode::GEM => mix(measured(param as usize, index), d, 0.75),
        mode::INVISIBLE => return dst,
        mode::SINGLECOLOR => of(p.level, param),
        mode::NEONGLOW => {
            let light = (0.3 * own[0] + 0.59 * own[1] + 0.11 * own[2]) / 2.0;
            let on: [bool; 3] = match param {
                0 => [true, false, false],
                1 => [false, true, false],
                2 => [false, false, true],
                3 => [true, false, true],
                4 => [true, true, false],
                5 => [false, true, true],
                _ => [true; 3],
            };
            let ch = |i: usize| d[i] + if on[i] { light } else { 0.0 };
            [ch(0), ch(1), ch(2)]
        }
        mode::FROZEN => mix(measured(13, index), d, 0.5),
        mode::PLAYER | mode::MENUPLAYER => of(p.player.unwrap_or(p.level), index),
        mode::TRANSLUCENTPLAYER => mix(of(p.player.unwrap_or(p.level), index), d, 0.5),
        mode::PALSHIFT => of(p.level, index.wrapping_add(param)),
        mode::TRANSLUCENTPALSHIFT => mix(of(p.level, index.wrapping_add(param)), d, 0.5),
        mode::SHADOW => mix([0.0; 3], d, 0.5),
        mode::SINGLEHUE => hue(index),
        mode::TRANSLUCENTSINGLEHUE => mix(hue(index), d, 0.5),
        mode::BRIGHTNESS if param <= 128 => mix(own, [0.0; 3], param as f32 / 128.0),
        mode::BRIGHTNESS => {
            let t = (param - 128) as f32 / 127.0;
            own.map(|v| v * (1.0 + t) + 255.0 * t * t)
        }
        mode::TRANSLUCENTCOLOR => mix(of(p.level, param), d, 0.5),
        mode::ALPHAMAP => mix(of(p.level, param), d, index as f32 / 255.0),
        mode::BLEND_DISSOLVE => if dice < param || param == 255 { own } else { return dst },
        mode::BLEND_HUE | mode::BLEND_SATURATION | mode::BLEND_COLOR | mode::BLEND_LUMINANCE => {
            let (s, b) = (hls(own), hls(d));
            let c = match mode {
                mode::BLEND_HUE => from_hls(s.0, b.1, b.2),
                mode::BLEND_SATURATION => from_hls(b.0, b.1, s.2),
                mode::BLEND_COLOR => from_hls(s.0, b.1, s.2),
                _ => from_hls(b.0, s.1, b.2),
            };
            mix(c, d, param as f32 / 255.0)
        }
        mode::BLEND_NORMAL..=mode::BLEND_EXCLUSION => {
            let c = [channel(mode, own[0], d[0]), channel(mode, own[1], d[1]), channel(mode, own[2], d[2])];
            mix(c, d, param as f32 / 255.0)
        }
        mode::TRANSLUCENTTILE => mix(own, d, 0.75),
        mode::CHROMAKEY => {
            if p.level.get(param as usize).map_or(true, |k| (k ^ dst) & 0xff_ffff != 0) {
                return dst;
            }
            own
        }
        mode::MAPPING | mode::TRANSLUCENTMAPPING => {
            let c = p.map.and_then(|m| m.get(index as usize)).map_or(own, |c| [c[0] as f32, c[1] as f32, c[2] as f32]);
            if mode == mode::MAPPING { c } else { mix(c, d, 0.5) }
        }
        _ => return dst,
    };
    let b = |v: f32| (v.clamp(0.0, 255.0) + 0.5) as u32;
    b(out[0]) | b(out[1]) << 8 | b(out[2]) << 16 | 0xff00_0000
}

/// `STRING::SignTreatment`
pub const HIDE: i32 = 0;
pub const DISPLAY: i32 = 1;
pub const SPECIAL: i32 = 2;

/// `jjTEXTAPPEARANCE`, its fields in the order the class has them
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Appearance {
    pub x_amp: i32,
    pub y_amp: i32,
    pub spacing: i32,
    pub monospace: bool,
    pub skip_initial_hash: bool,
    pub at: i32,
    pub caret: i32,
    pub hash: i32,
    pub newline: i32,
    pub pipe: i32,
    pub section: i32,
    pub tilde: i32,
    /// `STRING::Alignment`: 0 by the position, 1 left, 2 centre, 3 right
    pub align: i32,
    /// what `\1` to `\9` do: shown as they are, change the colour, or (dark text) take 2 pixels. Not a field a
    /// script sees, only the mode sets it.
    pub escapes: i32,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance { x_amp: 0, y_amp: 0, spacing: 1, monospace: false, skip_initial_hash: false, at: 1, caret: 1, hash: 1, newline: 1, pipe: 1, section: 1, tilde: 1, align: 0, escapes: 0 }
    }
}

impl Appearance {
    /// `jjTEXTAPPEARANCE(STRING::Mode)`: normal, dark, right-aligned, bouncing, spinning, shifted, chat
    pub fn of(mode: i32) -> Self {
        let base = Appearance { escapes: if mode == 1 { 2 } else { 1 }, caret: SPECIAL, newline: HIDE, pipe: HIDE, section: HIDE, ..Appearance::default() };
        match mode {
            0 => Appearance { skip_initial_hash: true, pipe: SPECIAL, section: SPECIAL, ..base },
            1 => Appearance { skip_initial_hash: true, section: SPECIAL, ..base },
            2 => Appearance { tilde: HIDE, align: 3, ..base },
            3 => Appearance { y_amp: 1, spacing: 0, tilde: HIDE, ..base },
            4 => Appearance { x_amp: 1, y_amp: 1, at: SPECIAL, hash: SPECIAL, section: SPECIAL, tilde: SPECIAL, ..base },
            5 => base,
            6 => Appearance { pipe: SPECIAL, section: SPECIAL, ..base },
            _ => Appearance::default(),
        }
    }

    pub fn from_fields(f: &[i64]) -> Self {
        let v = |i: usize| f.get(i).copied().unwrap_or(0) as i32;
        Appearance {
            x_amp: v(0),
            y_amp: v(1),
            spacing: v(2),
            monospace: v(3) != 0,
            skip_initial_hash: v(4) != 0,
            at: v(5),
            caret: v(6),
            hash: v(7),
            newline: v(8),
            pipe: v(9),
            section: v(10),
            tilde: v(11),
            align: v(12),
            escapes: v(13),
        }
    }

    pub fn fields(&self) -> [i64; 14] {
        [
            self.x_amp,
            self.y_amp,
            self.spacing,
            self.monospace as i32,
            self.skip_initial_hash as i32,
            self.at,
            self.caret,
            self.hash,
            self.newline,
            self.pipe,
            self.section,
            self.tilde,
            self.align,
            self.escapes,
        ]
        .map(i64::from)
    }
}

/// A letter of a laid out text: the font's frame, where it is (from the text's start) and its colour shift
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letter {
    pub frame: u32,
    pub x: i32,
    pub y: i32,
    pub shift: u8,
    /// its place in the string
    pub at: usize,
}

/// The first colour of the `|` (and `\1` to `\9`) colours; the letters are drawn in 64 to 71
const PIPE_COLORS: [u8; 10] = [64, 16, 24, 32, 40, 48, 56, 72, 80, 88];
/// The `#` colours by a letter's place in the string
const HASH_SHIFT: [i8; 8] = [0, 8, 16, -48, -40, -32, -24, -16];
/// The frame of the infinity sign
const INFINITY: u32 = 127 - 32;
const SPACE: i32 = 7;

/// Lays a text (cp1252) out in lines with their widths; `width` gives the width of a font's frame
pub fn layout(text: &[u8], a: &Appearance, line_height: i32, width: &dyn Fn(u32) -> i32) -> Vec<(i32, Vec<Letter>)> {
    let mut lines = vec![(0, Vec::new())];
    // the spaces of text that moves are wider (the font says how much, as its frame 0)
    let space = if a.x_amp != 0 { width(0) } else if a.y_amp != 0 { 16 } else { SPACE };
    let (mut x, mut y, mut spacing) = (0i32, 0i32, a.spacing);
    let (mut pipes, mut hash, mut color) = (0usize, false, None);
    let mut i = 0;
    if a.skip_initial_hash && text.first() == Some(&b'#') {
        i = 1;
    }
    while let Some(&c) = text.get(i) {
        let at = i;
        i += 1;
        // the treatments: what a sign does, or the frame it is drawn with (none: a gap of one pixel)
        let next = text.get(i).copied();
        let treat = match c {
            0 => break,
            b'@' => a.at,
            b'^' => a.caret,
            b'#' => a.hash,
            b'\n' => a.newline,
            b'|' => a.pipe,
            0xa7 => a.section,
            b'~' => a.tilde,
            _ => DISPLAY,
        };
        let mut frame = (c as u32).checked_sub(32);
        match (c, treat) {
            (b'\\', _) if a.escapes != 0 && next.is_some_and(|n| (b'1'..=b'9').contains(&n)) => {
                x += if a.escapes == 2 { 2 } else { 0 };
                lines.last_mut().expect("a line").0 = x;
                color = next.map(|n| PIPE_COLORS[(n - b'0') as usize]);
                hash = false;
                i += 1;
                continue;
            }
            (b'@', SPECIAL) | (b'\n', DISPLAY | SPECIAL) => {
                y += if c == b'@' { 20 } else { line_height };
                x = 0;
                lines.push((0, Vec::new()));
                continue;
            }
            (_, HIDE) => frame = None,
            (b'^', SPECIAL) => frame = Some(INFINITY),
            (b'#', SPECIAL) => {
                hash = true;
                continue;
            }
            (b'|', SPECIAL) => {
                pipes += 1;
                color = None;
                continue;
            }
            (0xa7, SPECIAL) => {
                if let Some(n) = next {
                    spacing = b'0' as i32 - n as i32;
                    i += 1;
                }
                continue;
            }
            (b'~', SPECIAL) => continue,
            _ => {}
        }
        let shift = match color {
            Some(c) => c.wrapping_sub(64),
            None if hash => HASH_SHIFT[at % 8] as u8,
            None => PIPE_COLORS[pipes % 9].wrapping_sub(64),
        };
        let line = lines.last_mut().expect("a line");
        if let Some(f) = frame.filter(|_| c != b' ') {
            line.1.push(Letter { frame: f, x, y, shift, at });
        }
        x += spacing + if a.monospace { 0 } else if c == b' ' { space } else { frame.map_or(1, width) };
        line.0 = x;
    }
    lines
}

/// `jjGetStringWidth()`: the widest line
pub fn text_width(text: &[u8], a: &Appearance, width: &dyn Fn(u32) -> i32) -> i32 {
    layout(text, a, 0, width).iter().map(|l| l.0).max().unwrap_or(0)
}

/// Where a line starts for its alignment, on a view `view` wide (`STRING::DEFAULT` packs it into the position)
pub fn align(a: i32, x: i32, width: i32, view: i32) -> i32 {
    match a {
        0 if x >= 0x10000 => view - (x - 0x10000) - width,
        0 if x >= 0x4000 => view / 2 + (x - 0x8000) - width / 2,
        2 => x - width / 2,
        3 => x - width,
        _ => x,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Widths the real JJ2+ gives for the small font
    #[test]
    fn widths_as_jj2plus() {
        let w = |f: u32| match (f + 32) as u8 {
            b'a' | b'0' => 10,
            b'b' => 9,
            b'c' | b'd' => 9,
            b'@' => 14,
            b'#' => 15,
            127 => 13,
            _ => 1,
        };
        let all = |s: &[u8]| (0..7).map(|m| text_width(s, &Appearance::of(m), &w)).collect::<Vec<_>>();
        assert_eq!(all(b"a\xa70bcd"), [38, 38, 54, 48, 38, 54, 38]);
        assert_eq!(all(b"a\xa7:bcd")[0], 8);
        assert_eq!(all(b"a\xa7/bcd")[0], 41);
        assert_eq!(all(b"@"), [15, 15, 15, 14, 0, 15, 15]);
        assert_eq!(all(b"||"), [0, 4, 4, 2, 4, 4, 0]);
        assert_eq!(all(b"#"), [0, 0, 16, 15, 0, 16, 16]);
        assert_eq!(all(b"##ab"), [37, 37, 53, 49, 21, 53, 53]);
        assert_eq!(all(b"bb@a@")[4], 20);
        let mono = Appearance { monospace: true, spacing: 10, ..Appearance::default() };
        assert_eq!(text_width(b"ab c", &mono, &w), 40);
        assert_eq!(text_width(b"ab\ncdefg", &mono, &w), 50);
    }

    #[test]
    fn modes() {
        let pal: Vec<u32> = (0..256u32).map(|i| i | i << 8 | i << 16 | 0xff00_0000).collect();
        let p = Palettes { level: &pal, player: None, map: None };
        let at = |m, param, i, d: u32| pixel(m, param, i, d * 0x10101 | 0xff00_0000, &p, 0) & 0xff;
        assert_eq!(at(mode::NORMAL, 0, 100, 40), 100);
        assert_eq!(at(mode::TRANSLUCENT, 0, 100, 40), 70);
        assert_eq!(at(mode::PALSHIFT, 200, 100, 0), 44);
        assert_eq!(at(mode::SINGLEHUE, 64, 21, 0), 69);
        assert_eq!(at(mode::BRIGHTNESS, 255, 0, 0), 255);
        assert_eq!(at(mode::BLEND_DODGE, 255, 100, 200), 255);
        assert_eq!(at(mode::BLEND_LUMINANCE, 255, 100, 200), 100);
        assert_eq!(at(mode::INVISIBLE, 0, 100, 7), 7);
    }
}
