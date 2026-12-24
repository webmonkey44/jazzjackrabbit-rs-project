//! `UI::FormattedTextBlock`: a block of tagged text laid out into parts (multiline, word wrapping, ellipsis,
//! horizontal alignment) and drawn part by part with a shadow. Tags: `\f[c:#RRGGBB]` / `\f[c:#AARRGGBB]`
//! colour, `\f[h:NN]` scale, `\f[w:NN]` character spacing, `\f[j]` wobble allowed, `\f[-]` the rest of the
//! line aligned right, `\f[^]` the rest of the line only when single-line, `\f[r:#..]` a highlight (its
//! rectangle is not drawn in the C++ either), each closed by `\f[/x]`. Underlines are accepted and ignored,
//! as the C++ never draws them.

use crate::canvas::{Canvas, Color};
use crate::font::{Font, Style, DEFAULT_COLOR};

const ELLIPSIS: usize = usize::MAX;

#[derive(Clone)]
struct Part {
    text: String,
    x: f32,
    y: f32,
    height: f32,
    color: Color,
    scale: f32,
    char_spacing: f32,
    variance: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Skip {
    None,
    EndOfLine,
    EndOfHighlight,
}

pub struct TextBlock {
    parts: Vec<Part>,
    text: Vec<char>,
    multiline: bool,
    wrapping: bool,
    ellipsized: bool,
    proposed_width: f32,
    cached_width: f32,
    default_color: Color,
    default_scale: f32,
    default_char_spacing: f32,
    default_line_spacing: f32,
    /// -1 left, 0 centre, 1 right
    align: i32,
}

/// `Uint32ToColorf()` of 0xAARRGGBB
fn argb(v: u32) -> Color {
    Color::rgba(
        ((v >> 16) & 0xff) as f32 / 255.0,
        ((v >> 8) & 0xff) as f32 / 255.0,
        (v & 0xff) as f32 / 255.0,
        ((v >> 24) & 0xff) as f32 / 255.0,
    )
}

/// The parameter of `h:NN` / `w:NN`, only when all of it is digits
fn tag_number(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

impl Default for TextBlock {
    fn default() -> Self {
        TextBlock::new()
    }
}

#[allow(dead_code)]
impl TextBlock {
    pub fn new() -> TextBlock {
        TextBlock {
            parts: Vec::new(),
            text: Vec::new(),
            multiline: false,
            wrapping: false,
            ellipsized: false,
            proposed_width: 4096.0,
            cached_width: 0.0,
            default_color: DEFAULT_COLOR,
            default_scale: 1.0,
            default_char_spacing: 1.0,
            default_line_spacing: 1.0,
            align: -1,
        }
    }

    pub fn set_text(&mut self, text: &str) {
        let t: Vec<char> = text.chars().collect();
        if t != self.text {
            self.text = t;
            self.parts.clear();
        }
    }

    pub fn set_align(&mut self, align: i32) {
        if self.align != align {
            self.align = align;
            self.parts.clear();
        }
    }

    pub fn set_scale(&mut self, v: f32) {
        if self.default_scale != v {
            self.default_scale = v;
            self.parts.clear();
        }
    }

    pub fn set_char_spacing(&mut self, v: f32) {
        if self.default_char_spacing != v {
            self.default_char_spacing = v;
            self.parts.clear();
        }
    }

    pub fn set_line_spacing(&mut self, v: f32) {
        if self.default_line_spacing != v {
            self.default_line_spacing = v;
            self.parts.clear();
        }
    }

    pub fn set_color(&mut self, c: Color) {
        if self.default_color != c {
            self.default_color = c;
            self.parts.clear();
        }
    }

    pub fn set_multiline(&mut self, v: bool) {
        if self.multiline != v {
            self.multiline = v;
            self.parts.clear();
        }
    }

    pub fn set_wrapping(&mut self, v: bool) {
        if self.wrapping != v {
            self.wrapping = v;
            self.parts.clear();
        }
    }

    pub fn is_ellipsized(&self) -> bool {
        self.ellipsized
    }

    pub fn cached_width(&self) -> f32 {
        self.cached_width
    }

    /// `GetCachedHeight()`: the bottom of the last part
    pub fn cached_height(&self) -> f32 {
        self.parts.last().map_or(0.0, |p| p.y + p.height)
    }

    /// `MeasureSize()` at this width
    pub fn measure(&mut self, font: &Font, width: f32) -> (f32, f32) {
        if self.parts.is_empty() || self.proposed_width != width {
            self.proposed_width = width;
            self.recreate(font);
        }
        let h = self.cached_height() as i32;
        if h <= 0 {
            return (0.0, 0.0);
        }
        (self.cached_width, h as f32)
    }

    /// `Draw()`: `bounds` is (x, y, w, h); the parts that end below `h` are left out
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        font: &Font,
        bounds: (f32, f32, f32, f32),
        depth: u16,
        char_offset: &mut i32,
        angle_offset: f32,
        variance_x: f32,
        variance_y: f32,
        speed: f32,
    ) {
        if self.parts.is_empty() || self.proposed_width != bounds.2 {
            self.proposed_width = bounds.2;
            self.recreate(font);
        }
        let st = |p: &Part| Style::full(p.scale, if p.variance { angle_offset } else { 0.0 }, variance_x, variance_y, speed, p.char_spacing, 1.0);
        let mut shadow_offset = *char_offset;
        for p in &self.parts {
            if p.y + p.height > bounds.3 {
                break;
            }
            font.draw(
                canvas,
                &p.text,
                &mut shadow_offset,
                p.x + bounds.0,
                p.y + bounds.1 + 2.8 * self.default_scale,
                depth.wrapping_sub(80),
                crate::canvas::Align::TopLeft,
                Color::rgba(0.0, 0.0, 0.0, 0.29),
                st(p),
            );
        }
        for p in &self.parts {
            if p.y + p.height > bounds.3 {
                break;
            }
            font.draw(canvas, &p.text, char_offset, p.x + bounds.0, p.y + bounds.1, depth, crate::canvas::Align::TopLeft, p.color, st(p));
        }
    }

    fn find_control(&self, from: usize) -> usize {
        let t = &self.text;
        for i in from..t.len() {
            let c = t[i];
            if c == '\0' || c == '\n' || c == '\t' || (c == '\x0c' && t.get(i + 1) == Some(&'[')) {
                return i;
            }
        }
        t.len()
    }

    #[allow(clippy::too_many_arguments)]
    fn push(&mut self, begin: usize, len: usize, x: f32, y: f32, height: f32, color: Color, scale: f32, cs: f32, variance: bool) {
        let text = if begin == ELLIPSIS { "...".to_string() } else { self.text[begin..begin + len].iter().collect() };
        self.parts.push(Part { text, x, y, height, color, scale, char_spacing: cs, variance });
    }

    /// `HandleEndOfLine()`: the line's horizontal alignment
    fn end_of_line(&mut self, cx: f32, line_begin: &mut usize, line_align: &mut Option<usize>, highlight: &mut bool) {
        *highlight = false;
        if let Some(ai) = line_align.take() {
            let offset = self.proposed_width - cx;
            for p in &mut self.parts[ai..] {
                p.x += offset;
            }
        } else if self.align >= 0 {
            let mut offset = self.proposed_width - cx;
            if self.align == 0 {
                offset *= 0.5;
            }
            for p in &mut self.parts[*line_begin..] {
                p.x += offset;
            }
        }
        *line_begin = self.parts.len();
    }

    /// `PerformVerticalAlignment()`: the line's height (-1 without parts)
    fn vertical_align(&mut self, first: usize) -> f32 {
        let max = self.parts[first..].iter().fold(-1.0f32, |m, p| m.max(p.height));
        for p in &mut self.parts[first..] {
            if p.height != max {
                let diff = ((max - p.height) * 0.2).floor();
                p.y += diff;
                p.height = max - diff;
            }
        }
        max
    }

    /// `InsertEllipsis()`
    #[allow(clippy::too_many_arguments)]
    fn ellipsis(&mut self, font: &Font, cx: &mut f32, cy: f32, color: Color, scale: f32, cs: f32, ls: f32, variance: bool, max_w: f32, widths: &mut Vec<f32>) {
        let (_, h, fit) = font.measure_ex(&['.', '.', '.'], scale, cs, max_w, widths);
        if fit > 0 {
            self.push(ELLIPSIS, fit, *cx, cy, h * ls, color, scale, cs, variance);
            *cx += widths[fit - 1];
        }
    }

    /// `RecreateCache()`
    fn recreate(&mut self, font: &Font) {
        self.ellipsized = false;
        self.cached_width = 0.0;
        if self.text.is_empty() {
            return;
        }
        self.parts.clear();
        let n = self.text.len();
        let multi_wrap = self.multiline && self.wrapping;
        let mut widths: Vec<f32> = Vec::with_capacity(n + 1);
        let mut color = self.default_color;
        let mut scale = self.default_scale;
        let mut cs = self.default_char_spacing;
        let ls = self.default_line_spacing;
        let (mut cx, mut cy) = (0.0f32, 0.0f32);
        let mut first_part_of_line = 0usize;
        let mut line_begin = 0usize;
        let mut line_align: Option<usize> = None;
        let mut highlight = false;
        let mut skip = Skip::None;
        let mut variance = 0i32;
        let mut pos = 0usize;

        'outer: while pos < n {
            let next = self.find_control(pos);
            if next == pos {
                match self.text[pos] {
                    '\x0c' => {
                        let desc = pos + 2;
                        let Some(end) = self.text[desc..].iter().position(|&c| c == ']').map(|i| desc + i) else {
                            break 'outer;
                        };
                        let tag: String = self.text[desc..end].iter().collect();
                        let tb = tag.as_bytes();
                        if !tb.is_empty() {
                            match tb[0] {
                                b'c' => {
                                    if (tb.len() == 9 || tb.len() == 11) && tag[1..].starts_with(":#") {
                                        if let Ok(mut v) = u32::from_str_radix(&tag[3..], 16) {
                                            if tb.len() == 9 {
                                                v |= 0xff00_0000;
                                            }
                                            color = argb(v);
                                        }
                                    }
                                }
                                b'r' => {
                                    if (tb.len() == 9 || tb.len() == 11) && tag[1..].starts_with(":#") && skip != Skip::EndOfLine && line_align.is_none() {
                                        highlight = true;
                                    }
                                }
                                b'-' => {
                                    if tb.len() == 1 && line_align.is_none() {
                                        line_align = Some(self.parts.len());
                                    }
                                }
                                b'^' => {
                                    if tb.len() == 1 && self.multiline {
                                        skip = Skip::EndOfLine;
                                    }
                                }
                                b'h' => {
                                    if tb.len() >= 3 && tb[1] == b':' {
                                        if let Some(v) = tag_number(&tag[2..]) {
                                            scale = self.default_scale * v as f32 * 0.01;
                                        }
                                    }
                                }
                                b'w' => {
                                    if tb.len() >= 3 && tb[1] == b':' {
                                        if let Some(v) = tag_number(&tag[2..]) {
                                            cs = self.default_char_spacing * v as f32 * 0.01;
                                        }
                                    }
                                }
                                b'j' => {
                                    if tb.len() == 1 {
                                        variance += 1;
                                    }
                                }
                                b'/' if tb.len() == 2 => match tb[1] {
                                    b'c' => color = self.default_color,
                                    b'r' => {
                                        if highlight {
                                            highlight = false;
                                            if skip == Skip::EndOfHighlight {
                                                skip = Skip::None;
                                            }
                                        }
                                    }
                                    b'h' => scale = self.default_scale,
                                    b'w' => cs = self.default_char_spacing,
                                    b'j' => {
                                        if variance > 0 {
                                            variance -= 1;
                                        }
                                    }
                                    _ => {}
                                },
                                _ => {}
                            }
                        }
                        pos = end + 1;
                        continue;
                    }
                    '\n' => {
                        self.end_of_line(cx, &mut line_begin, &mut line_align, &mut highlight);
                        let mut lh = self.vertical_align(first_part_of_line);
                        first_part_of_line = self.parts.len();
                        if lh == -1.0 {
                            lh = (font.size_in_pixels() as f32 * scale).ceil();
                        }
                        if !self.multiline {
                            break 'outer;
                        }
                        self.cached_width = self.cached_width.max(cx);
                        cx = 0.0;
                        cy += lh;
                        pos += 1;
                        skip = Skip::None;
                        continue;
                    }
                    '\t' => {
                        let mut tabs = 0;
                        while pos < n && self.text[pos] == '\t' {
                            pos += 1;
                            tabs += 1;
                        }
                        let tab_w = (scale * font.size_in_pixels() as f32 * 13.0 / 7.0) as i32 as f32;
                        let rem = cx % tab_w;
                        cx += tab_w * tabs as f32 - rem;
                        if cx >= self.proposed_width {
                            cx = self.proposed_width;
                            if !self.multiline {
                                break 'outer;
                            }
                            line_align = None;
                            if multi_wrap {
                                let lh = self.vertical_align(first_part_of_line);
                                first_part_of_line = self.parts.len();
                                self.cached_width = self.cached_width.max(cx);
                                cx = 0.0;
                                cy += lh;
                                skip = Skip::None;
                            } else {
                                skip = Skip::EndOfLine;
                            }
                        }
                        continue;
                    }
                    _ => {
                        // '\0'
                        pos += 1;
                        continue;
                    }
                }
            }

            if skip != Skip::None {
                pos = next;
                continue;
            }

            let len = next - pos;
            let max_w = self.proposed_width - cx;
            let seg: Vec<char> = self.text[pos..next].to_vec();
            let (_, h, fit) = font.measure_ex(&seg, scale, cs, max_w, &mut widths);
            let fit_w = if fit > 0 { widths[fit - 1] } else { 0.0 };
            let var = variance > 0;

            if fit >= len {
                let at_newline = next < n && self.text[next] == '\n';
                let to = if at_newline && next > 0 && self.text[next - 1] == '\r' { next - 1 } else { next };
                let part_len = to - pos;
                self.push(pos, part_len, cx, cy, h * ls, color, scale, cs, var);
                let mut next = next;
                if at_newline {
                    if part_len > 0 {
                        cx += widths[part_len - 1];
                    }
                    self.end_of_line(cx, &mut line_begin, &mut line_align, &mut highlight);
                    let lh = self.vertical_align(first_part_of_line);
                    first_part_of_line = self.parts.len();
                    if !self.multiline {
                        break 'outer;
                    }
                    self.cached_width = self.cached_width.max(cx);
                    cx = 0.0;
                    cy += lh;
                    next += 1;
                    while next < n && self.text[next] == ' ' {
                        next += 1;
                    }
                    skip = Skip::None;
                } else {
                    cx += fit_w;
                }
                pos = next;
                continue;
            }

            // Not everything fits
            if multi_wrap {
                if fit == 0 && first_part_of_line == self.parts.len() {
                    break 'outer;
                }
                if highlight {
                    let mut max_w = max_w;
                    if fit > 2 {
                        let f = fit - 2;
                        self.push(pos, f, cx, cy, h * ls, color, scale, cs, var);
                        cx += widths[f - 1];
                        max_w -= widths[f - 1];
                    }
                    self.ellipsis(font, &mut cx, cy, color, scale, cs, ls, var, max_w, &mut widths);
                    skip = Skip::EndOfHighlight;
                    continue;
                }
                let is_split = |c: char| c == ' ' || c == '\t' || c == '/' || c == '\\';
                let mut split: Option<usize> = None;
                let mut was_ws = true;
                if fit > 0 {
                    let mut l = (pos + fit) as isize;
                    let c = self.text[l as usize];
                    if c != ' ' && c != '\t' {
                        l -= 1;
                    }
                    while pos as isize <= l {
                        if is_split(self.text[l as usize]) {
                            break;
                        }
                        l -= 1;
                    }
                    if (pos as isize) < l {
                        let only_ws = self.text[pos..l as usize].iter().all(|&c| c == ' ' || c == '\t');
                        split = if only_ws { None } else { Some(l as usize) };
                    }
                    match split {
                        None if max_w > 40.0 || first_part_of_line == self.parts.len() => {
                            split = Some(pos + fit);
                            was_ws = false;
                        }
                        Some(s) if self.text[s] == '/' || self.text[s] == '\\' => {
                            split = Some(s + 1);
                            was_ws = false;
                        }
                        _ => {}
                    }
                }
                if let Some(s) = split {
                    let part_len = s - pos;
                    self.push(pos, part_len, cx, cy, h * ls, color, scale, cs, var);
                    cx += widths[part_len - 1];
                    pos = if was_ws { s + 1 } else { s };
                } else {
                    while pos < n && self.text[pos] == ' ' {
                        pos += 1;
                    }
                }
                line_align = None;
                self.end_of_line(cx, &mut line_begin, &mut line_align, &mut highlight);
                let lh = self.vertical_align(first_part_of_line);
                self.cached_width = self.cached_width.max(cx);
                cx = 0.0;
                cy += lh;
            } else {
                let mut max_w = max_w;
                if fit > 2 {
                    let f = fit - 2;
                    self.push(pos, f, cx, cy, h * ls, color, scale, cs, var);
                    cx += widths[f - 1];
                    max_w -= widths[f - 1];
                }
                self.ellipsis(font, &mut cx, cy, color, scale, cs, ls, var, max_w, &mut widths);
                self.ellipsized = true;
                if !self.multiline {
                    break 'outer;
                }
                if next < n && self.text[next] == '\n' {
                    pos = next + 1;
                    let lh = self.vertical_align(first_part_of_line);
                    self.cached_width = self.cached_width.max(cx);
                    cx = 0.0;
                    cy += lh;
                } else {
                    pos = next;
                    line_align = None;
                    skip = Skip::EndOfLine;
                    continue;
                }
            }
            line_align = None;
            first_part_of_line = self.parts.len();
            skip = Skip::None;
        }

        self.end_of_line(cx, &mut line_begin, &mut line_align, &mut highlight);
        self.vertical_align(first_part_of_line);
        self.cached_width = self.cached_width.max(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_numbers() {
        assert_eq!(tag_number("80"), Some(80));
        assert_eq!(tag_number("8a"), None);
        assert_eq!(tag_number(""), None);
        let c = argb(0xff9e7056);
        assert!((c.r - 0x9e as f32 / 255.0).abs() < 1e-6 && c.a == 1.0);
    }
}
