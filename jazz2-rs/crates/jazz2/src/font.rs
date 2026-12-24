//! `UI::Font` as the menus use it: the `.font` atlas (palette indices, expanded through the palette current at
//! load), `MeasureString()` and `DrawString()` with its formatting tags (`\f[c:#RRGGBB]`, `\f[/c]`,
//! `\f[w:NN]`, `\f[/w]`), the per-glyph wobble and the default / random / shadow colours.

use crate::canvas::{Affine, Align, Blend, Canvas, Color, Image, Quad, Shader};
use jazz2_core::content::metadata::read_image;
use jazz2_core::content::stream::Reader;
use std::collections::HashMap;
use std::rc::Rc;

/// `Font::DefaultColor`: the font's own colours
pub const DEFAULT_COLOR: Color = Color::rgba(333.0, 333.0, 333.0, 1.0);
pub const TRANSPARENT_DEFAULT_COLOR: Color = Color::rgba(333.0, 333.0, 333.0, 0.6);
/// `Font::RandomColor`: each glyph tinted from `RANDOM_COLORS`
pub const RANDOM_COLOR: Color = Color::rgba(444.0, 444.0, 444.0, 0.5);
pub const TRANSPARENT_RANDOM_COLOR: Color = Color::rgba(444.0, 444.0, 444.0, 0.36);

const RANDOM_COLORS: [Color; 9] = [
    Color::rgba(0.4, 0.55, 0.85, 0.5),
    Color::rgba(0.7, 0.45, 0.42, 0.5),
    Color::rgba(0.58, 0.48, 0.38, 0.5),
    Color::rgba(0.25, 0.45, 0.3, 0.5),
    Color::rgba(0.7, 0.42, 0.7, 0.5),
    Color::rgba(0.44, 0.44, 0.8, 0.5),
    Color::rgba(0.54, 0.54, 0.54, 0.5),
    Color::rgba(0.62, 0.44, 0.34, 0.5),
    Color::rgba(0.56, 0.50, 0.42, 0.5),
];

/// `FontFormat::Glyph`
#[derive(Clone, Copy, Default)]
struct Glyph {
    x: u16,
    y: u16,
    w: u8,
    h: u8,
    bearing_x: i8,
    bearing_y: i8,
    advance: u8,
}

/// The wobble's sine (`WobbleSineTable`: a full turn in 256 steps), at step `i & 255`
fn wobble_sine(i: i64) -> f32 {
    ((i & 255) as f32 * (std::f32::consts::TAU / 256.0)).sin()
}

pub struct Font {
    ascii: [Glyph; 128],
    unicode: HashMap<u32, Glyph>,
    line_height: i32,
    base_spacing: i32,
    atlas: Rc<Image>,
}

/// The parts of one `DrawString()` call
#[derive(Clone, Copy)]
pub struct Style {
    pub scale: f32,
    pub angle_offset: f32,
    pub variance_x: f32,
    pub variance_y: f32,
    pub speed: f32,
    pub char_spacing: f32,
    pub line_spacing: f32,
}

impl Style {
    /// `DrawString()`'s defaults after the colour
    pub fn new(scale: f32) -> Style {
        Style {
            scale,
            angle_offset: 0.0,
            variance_x: 4.0,
            variance_y: 4.0,
            speed: 0.4,
            char_spacing: 1.0,
            line_spacing: 1.0,
        }
    }

    pub fn wobble(mut self, angle_offset: f32, vx: f32, vy: f32, speed: f32) -> Style {
        self.angle_offset = angle_offset;
        self.variance_x = vx;
        self.variance_y = vy;
        self.speed = speed;
        self
    }

    pub fn spacing(mut self, char_spacing: f32) -> Style {
        self.char_spacing = char_spacing;
        self
    }

    #[allow(dead_code)]
    pub fn lines(mut self, line_spacing: f32) -> Style {
        self.line_spacing = line_spacing;
        self
    }

    /// All eight parameters as the C++ call lists them after the colour
    pub fn full(scale: f32, angle_offset: f32, vx: f32, vy: f32, speed: f32, cs: f32, ls: f32) -> Style {
        Style {
            scale,
            angle_offset,
            variance_x: vx,
            variance_y: vy,
            speed,
            char_spacing: cs,
            line_spacing: ls,
        }
    }
}

/// A `\f[...]` tag at `chars[i] == '\f'`: (the tag's text, the index after its `]`)
fn read_tag(chars: &[char], i: usize) -> (String, usize) {
    let mut j = i + 1;
    if chars.get(j) != Some(&'[') {
        return (String::new(), j.min(chars.len()));
    }
    j += 1;
    let mut s = String::new();
    while j < chars.len() && chars[j] != ']' {
        s.push(chars[j]);
        j += 1;
    }
    (s, (j + 1).min(chars.len()))
}

/// `strtoul()` of the tag's parameter: the leading digits only
fn parse_prefix(s: &str, radix: u32) -> Option<u32> {
    let digits: String = s.chars().take(8).take_while(|c| c.is_digit(radix)).collect();
    if digits.is_empty() {
        None
    } else {
        u32::from_str_radix(&digits, radix).ok()
    }
}

impl Font {
    /// A `.font` file, its atlas expanded through `palette` (index 0 transparent)
    pub fn load(file: &[u8], palette: &[u32]) -> Result<Font, String> {
        let mut f = Reader::new(file);
        let rd = |e: jazz2_core::content::stream::ReadError| e.to_string();
        let _signature = f.u64().map_err(rd)?;
        let (_ty, _version, _flags) = (f.u8().map_err(rd)?, f.u8().map_err(rd)?, f.u8().map_err(rd)?);
        let size = f.i32().map_err(rd)?;
        let data = f.inflate(size.max(0) as usize).map_err(rd)?;
        let mut r = Reader::new(&data);
        let w = r.u16().map_err(rd)? as usize;
        let h = r.u16().map_err(rd)? as usize;
        let line_height = r.u16().map_err(rd)? as i32;
        let base_spacing = r.i16().map_err(rd)? as i32;
        let ascii_first = r.u8().map_err(rd)? as usize;
        let ascii_count = r.u8().map_err(rd)? as usize;
        let unicode_count = r.u16().map_err(rd)? as usize;
        let glyph = |r: &mut Reader| -> Result<Glyph, String> {
            Ok(Glyph {
                x: r.u16().map_err(rd)?,
                y: r.u16().map_err(rd)?,
                w: r.u8().map_err(rd)?,
                h: r.u8().map_err(rd)?,
                bearing_x: r.u8().map_err(rd)? as i8,
                bearing_y: r.u8().map_err(rd)? as i8,
                advance: r.u8().map_err(rd)?,
            })
        };
        let mut ascii = [Glyph::default(); 128];
        for i in 0..ascii_count {
            let g = glyph(&mut r)?;
            if ascii_first + i < 128 {
                ascii[ascii_first + i] = g;
            }
        }
        let mut unicode = HashMap::new();
        for _ in 0..unicode_count {
            let c = r.u32().map_err(rd)?;
            let g = glyph(&mut r)?;
            if c == 0xFFFD {
                ascii[0] = g;
            } else {
                unicode.insert(c, g);
            }
        }
        if w == 0 || h == 0 || line_height <= 0 {
            return Err("corrupted font".into());
        }
        let mut pos = r.position();
        let idx = read_image(&data, &mut pos, w, h, 1).map_err(rd)?;
        let px = idx
            .iter()
            .map(|&i| {
                let c = palette.get(i as usize).copied().unwrap_or(0);
                if i == 0 {
                    c & 0x00ff_ffff
                } else {
                    c
                }
            })
            .collect();
        Ok(Font { ascii, unicode, line_height, base_spacing, atlas: Image::new(w, h, px) })
    }

    fn glyph(&self, c: char) -> Glyph {
        let c = c as u32;
        if c < 128 {
            self.ascii[c as usize]
        } else {
            self.unicode.get(&c).copied().unwrap_or(self.ascii[0])
        }
    }

    #[allow(dead_code)]
    pub fn line_height(&self) -> i32 {
        self.line_height
    }

    /// `GetSizeInPixels()` (the line height)
    pub fn size_in_pixels(&self) -> i32 {
        self.line_height
    }

    /// `MeasureStringEx()` of untagged text: (width, height, the characters that fit in `max_width`).
    /// `widths[i]` is the pen position after character `i` (filled for every character it reached, the
    /// one that no longer fits included).
    pub fn measure_ex(&self, text: &[char], scale: f32, char_spacing: f32, max_width: f32, widths: &mut Vec<f32>) -> (f32, f32, usize) {
        widths.clear();
        if text.is_empty() || self.line_height <= 0 {
            return (0.0, 0.0, 0);
        }
        let mut total = 0.0f32;
        let mut i = 0;
        while i < text.len() {
            let g = self.glyph(text[i]);
            if g.advance > 0 && self.line_height > 0 {
                let new = total + (g.advance as i32 + self.base_spacing) as f32 * char_spacing * scale;
                widths.push(new);
                if new > max_width {
                    break;
                }
                total = new;
            } else {
                widths.push(total);
            }
            i += 1;
        }
        (total.ceil(), (self.line_height as f32 * scale).ceil(), i)
    }

    /// `MeasureString()`
    pub fn measure(&self, text: &str, scale: f32, char_spacing: f32, line_spacing: f32) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, 0.0);
        }
        let chars: Vec<char> = text.chars().collect();
        let (mut total_w, mut last_w, mut total_h) = (0.0f32, 0.0f32, 0.0f32);
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\n' {
                total_w = total_w.max(last_w);
                last_w = 0.0;
                total_h += self.line_height as f32 * scale * line_spacing;
                i += 1;
            } else if c == '\x0c' {
                i = read_tag(&chars, i).1;
            } else {
                let g = self.glyph(c);
                if g.advance > 0 {
                    last_w += (g.advance as i32 + self.base_spacing) as f32 * char_spacing * scale;
                }
                i += 1;
            }
        }
        total_w = total_w.max(last_w);
        total_h += self.line_height as f32 * scale * line_spacing;
        (total_w.ceil(), total_h.ceil())
    }

    /// `DrawString()`
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        text: &str,
        char_offset: &mut i32,
        x: f32,
        y: f32,
        z: u16,
        align: Align,
        color: Color,
        st: Style,
    ) {
        if text.is_empty() || self.line_height <= 0 {
            return;
        }
        let scale = st.scale;
        let phase = canvas.anim_time * st.speed * 16.0;
        let chars: Vec<char> = text.chars().collect();
        let measure = align.horizontal() >= 0 || align.vertical() >= 0;
        let (mut total_w, mut last_w, mut total_h) = (0.0f32, 0.0f32, 0.0f32);
        let mut line_widths = [0.0f32; 16];
        let mut line = 0usize;
        let mut char_spacing = st.char_spacing;
        if measure {
            let mut i = 0;
            while i < chars.len() {
                let c = chars[i];
                if c == '\n' {
                    total_w = total_w.max(last_w);
                    line_widths[line & 15] = last_w;
                    line += 1;
                    last_w = 0.0;
                    total_h += self.line_height as f32 * scale * st.line_spacing;
                    i += 1;
                } else if c == '\x0c' {
                    let (tag, next) = read_tag(&chars, i);
                    if let Some(p) = tag.strip_prefix("w:") {
                        if let Some(v) = parse_prefix(p, 10) {
                            char_spacing = v as f32 * 0.01;
                        }
                    } else if tag == "w" {
                        char_spacing = st.char_spacing;
                    }
                    i = next;
                } else {
                    let g = self.glyph(c);
                    if g.advance > 0 {
                        last_w += (g.advance as i32 + self.base_spacing) as f32 * char_spacing * scale;
                    }
                    i += 1;
                }
            }
            total_w = total_w.max(last_w);
            line_widths[line & 15] = last_w;
            total_h += self.line_height as f32 * scale * st.line_spacing;
            char_spacing = st.char_spacing;
        }

        let (mut ox, mut oy) = (x, y);
        match align.horizontal() {
            0 => ox -= total_w * 0.5,
            1 => ox -= total_w,
            _ => {}
        }
        match align.vertical() {
            0 => oy -= total_h * 0.5,
            1 => oy -= total_h,
            _ => {}
        }
        let line_start = ox;
        match align.horizontal() {
            0 => ox += (total_w - line_widths[0]) * 0.5,
            1 => ox += total_w - line_widths[0],
            _ => {}
        }

        let mut color = color;
        let (mut colorize, random, shadow, alpha);
        if color.r == DEFAULT_COLOR.r && color.g == DEFAULT_COLOR.g && color.b == DEFAULT_COLOR.b {
            colorize = false;
            random = false;
            shadow = false;
            alpha = color.a;
            color = Color::rgba(1.0, 1.0, 1.0, alpha);
        } else {
            colorize = true;
            random = color.r == RANDOM_COLOR.r && color.g == RANDOM_COLOR.g && color.b == RANDOM_COLOR.b;
            shadow = color.r == 0.0 && color.g == 0.0 && color.b == 0.0;
            alpha = (color.a * 2.0).min(1.0);
        }

        let mut line = 0usize;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\n' {
                line += 1;
                ox = line_start;
                match align.horizontal() {
                    0 => ox += (total_w - line_widths[line & 15]) * 0.5,
                    1 => ox += total_w - line_widths[line & 15],
                    _ => {}
                }
                oy += self.line_height as f32 * scale * st.line_spacing;
                i += 1;
                continue;
            }
            if c == '\x0c' {
                let (tag, next) = read_tag(&chars, i);
                if let Some(p) = tag.strip_prefix("c:#") {
                    if !random && !shadow {
                        if let Some(v) = parse_prefix(p, 16) {
                            color = Color::from_rgb_hex(v);
                            color.a = 0.5 * alpha;
                            colorize = true;
                        }
                    }
                } else if let Some(p) = tag.strip_prefix("w:") {
                    if let Some(v) = parse_prefix(p, 10) {
                        char_spacing = v as f32 * 0.01;
                    }
                } else if tag == "/c" {
                    if !random && !shadow {
                        color = Color::rgba(1.0, 1.0, 1.0, alpha);
                        colorize = false;
                    }
                } else if tag == "/w" {
                    char_spacing = st.char_spacing;
                }
                i = next;
                continue;
            }
            let g = self.glyph(c);
            if g.advance > 0 {
                if g.w > 0 && g.h > 0 {
                    if random {
                        let n = RANDOM_COLORS[(*char_offset).rem_euclid(9) as usize];
                        color = Color::rgba(n.r, n.g, n.b, color.a);
                    }
                    let mut px = ox + g.bearing_x as f32 * scale;
                    let mut py = oy + g.bearing_y as f32 * scale;
                    if st.angle_offset > 0.0 {
                        let mut cur = (phase + *char_offset as f32) * st.angle_offset * std::f32::consts::PI;
                        if st.speed > 0.0 && *char_offset % 2 == 1 {
                            cur = -cur;
                        }
                        let idx = (cur * (256.0 / std::f32::consts::TAU)) as i64;
                        px += wobble_sine(idx + 64) * st.variance_x * scale;
                        py += wobble_sine(idx) * st.variance_y * scale;
                    }
                    let ls = canvas.layer_scale;
                    px = (px * ls + canvas.layer_offset.0).round();
                    py = (py * ls + canvas.layer_offset.1).round();
                    let gs = scale * ls;
                    let glyph_color = color.mul(canvas.layer_color);
                    canvas.quad(
                        z.wrapping_sub((*char_offset & 1) as u16),
                        Quad {
                            img: self.atlas.clone(),
                            src: [g.x as f32, g.y as f32, g.w as f32, g.h as f32],
                            size: (g.w as f32 * gs, g.h as f32 * gs),
                            xf: Affine::translation(px, py),
                            color: glyph_color,
                            shader: if colorize { Shader::Colorize } else { Shader::Sprite },
                            blend: Blend::Alpha,
                            linear: true,
                            wrap: false,
                        },
                    );
                }
                ox += (g.advance as i32 + self.base_spacing) as f32 * scale * char_spacing;
                *char_offset += 1;
            }
            i += 1;
        }
        *char_offset += 1;
    }
}
