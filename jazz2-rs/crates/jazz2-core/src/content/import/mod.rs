//! Importing the original game's files (`Compatibility/`): the `.j2l` levels, `.j2t` tile sets and `.j2e`
//! episodes in `Source/` become the game's own files in `Cache/` (`AssetConverter::ConvertLevels()`).
//! [`convert::convert_levels`] does the levels; [`anims::convert_source_assets`] makes `Cache/Source.pak`
//! (the sprites and sounds of `Anims.j2a`, the menu images and sound lists of `Data.j2d`).

pub mod anim_map;
pub mod anims;
pub mod data;
pub mod episode;
mod menu_palette;
pub mod tileset;
pub mod convert;
pub mod events;
pub mod jj2_event;
pub mod level;

pub use menu_palette::MENU_PALETTE;

/// The signature every content file starts with
pub const SIGNATURE: u64 = 0x2095_A59F_F0BF_BBEF;

/// `ContentFileType`
pub mod file_type {
    pub const LEVEL: u8 = 1;
    pub const EPISODE: u8 = 2;
}

/// A little-endian writer (`Stream::WriteValueAsLE`)
#[derive(Default)]
pub struct Writer {
    pub data: Vec<u8>,
}

impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.data.push(v);
    }
    pub fn u16(&mut self, v: u16) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }
    pub fn i16(&mut self, v: i16) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }
    pub fn i32(&mut self, v: i32) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }
    pub fn u64(&mut self, v: u64) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }
    pub fn f32(&mut self, v: f32) {
        self.data.extend_from_slice(&v.to_le_bytes());
    }
    pub fn bytes(&mut self, b: &[u8]) {
        self.data.extend_from_slice(b);
    }
    /// a string with a byte length (`WriteValue<uint8_t>(size)` + bytes)
    pub fn string8(&mut self, s: &str) {
        self.u8(s.len() as u8);
        self.bytes(s.as_bytes());
    }
}

/// `JJ2Block`: a zlib block of an original file (its 2-byte header skipped, then raw deflate), read as
/// `uncompressed` bytes; `uncompressed` 0: the bytes as they are. Reads past the end give zeros.
pub struct Block {
    data: Vec<u8>,
    offset: usize,
}

impl Block {
    pub fn new(src: &[u8], uncompressed: usize) -> Block {
        if uncompressed > 0 {
            let raw = src.get(2..).unwrap_or(&[]);
            let mut out = miniz_oxide::inflate::decompress_to_vec_with_limit(raw, uncompressed)
                .or_else(|e| if e.output.is_empty() { Err(()) } else { Ok(e.output) })
                .unwrap_or_default();
            if out.len() < uncompressed {
                // `_length = 0` when the stream is bad
                out.clear();
            }
            Block { data: out, offset: 0 }
        } else {
            Block { data: src.to_vec(), offset: 0 }
        }
    }
    pub fn len(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    /// Bytes left to read
    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.offset)
    }
    /// Where the next byte is read (`None` once a read went past the end)
    pub fn offset(&self) -> Option<usize> {
        (self.offset <= self.data.len()).then_some(self.offset)
    }
    pub fn slice(&self, start: usize, end: usize) -> &[u8] {
        self.data.get(start..end).unwrap_or(&[])
    }
    pub fn seek(&mut self, offset: usize) {
        self.offset = offset;
    }
    pub fn skip(&mut self, n: usize) {
        self.offset = self.offset.saturating_add(n);
    }
    pub fn u8(&mut self) -> u8 {
        match self.data.get(self.offset) {
            Some(&b) => {
                self.offset += 1;
                b
            }
            None => {
                self.offset = usize::MAX;
                0
            }
        }
    }
    pub fn bool(&mut self) -> bool {
        self.u8() != 0
    }
    pub fn u16(&mut self) -> u16 {
        match self.data.get(self.offset..self.offset.saturating_add(2)) {
            Some(b) => {
                self.offset += 2;
                u16::from_le_bytes([b[0], b[1]])
            }
            None => {
                self.offset = usize::MAX;
                0
            }
        }
    }
    pub fn i16(&mut self) -> i16 {
        self.u16() as i16
    }
    pub fn u32(&mut self) -> u32 {
        match self.data.get(self.offset..self.offset.saturating_add(4)) {
            Some(b) => {
                self.offset += 4;
                u32::from_le_bytes([b[0], b[1], b[2], b[3]])
            }
            None => {
                self.offset = usize::MAX;
                0
            }
        }
    }
    pub fn i32(&mut self) -> i32 {
        self.u32() as i32
    }
    /// `ReadRawBytes()`: `n` bytes (zeros past the end)
    pub fn raw(&mut self, n: usize) -> Vec<u8> {
        let mut v = vec![0u8; n];
        if let Some(src) = self.data.get(self.offset..) {
            let k = src.len().min(n);
            v[..k].copy_from_slice(&src[..k]);
        }
        self.offset = self.offset.saturating_add(n);
        v
    }
    /// `ReadRawBytes()` into `dst`: only the bytes there are are copied, the rest of `dst` is left as it was
    pub fn raw_into(&mut self, dst: &mut [u8]) {
        let left = self.data.len().saturating_sub(self.offset);
        let n = dst.len();
        if n > left {
            if self.offset < self.data.len() {
                dst[..left].copy_from_slice(&self.data[self.offset..]);
            }
            self.offset = usize::MAX;
        } else {
            dst.copy_from_slice(&self.data[self.offset..self.offset + n]);
            self.offset += n;
        }
    }
    /// `ReadString(length, trimToNull)`: the raw bytes
    pub fn string(&mut self, length: usize, trim_to_null: bool) -> Vec<u8> {
        let left = self.data.len().saturating_sub(self.offset);
        let (len, end) = if length > left { (left, true) } else { (length, false) };
        let src = if len > 0 { &self.data[self.offset..self.offset + len] } else { &[][..] };
        let mut real = len;
        if trim_to_null {
            if let Some(i) = src.iter().position(|&b| b == 0) {
                real = i;
            }
        } else {
            while real > 0 && (src[real - 1] == 0 || src[real - 1] == b' ') {
                real -= 1;
            }
        }
        let out = src[..real].to_vec();
        self.offset = if end { usize::MAX } else { self.offset + len };
        out
    }
    pub fn is_valid(&self) -> bool {
        self.offset <= self.data.len()
    }
}

/// `JJ2Anims::WriteImageContent()`: the QOI-like image stream (the reader is [`super::metadata::read_image`])
pub fn write_image(w: &mut Writer, pixels: &[u8], width: usize, height: usize, channels: usize) {
    let mut index = [[0u8; 4]; 64];
    let mut prev = [0u8, 0, 0, 255];
    let mut run = 0u8;
    let len = width * height * channels;
    let end = len.saturating_sub(channels);
    let mut pos = 0;
    while pos < len {
        let px = if channels >= 4 {
            [pixels[pos], pixels[pos + 1], pixels[pos + 2], pixels[pos + 3]]
        } else {
            [pixels[pos], if channels >= 2 { pixels[pos + 1] } else { 0 }, if channels >= 3 { pixels[pos + 2] } else { 0 }, 255]
        };
        if px == prev {
            run += 1;
            if run == 62 || pos == end {
                w.u8(0xC0 | (run - 1));
                run = 0;
            }
        } else {
            if run > 0 {
                w.u8(0xC0 | (run - 1));
                run = 0;
            }
            let h = (px[0] as usize * 3 + px[1] as usize * 5 + px[2] as usize * 7 + px[3] as usize * 11) & 63;
            if index[h] == px {
                w.u8(h as u8);
            } else {
                index[h] = px;
                if px[3] == prev[3] {
                    let vr = px[0].wrapping_sub(prev[0]) as i8;
                    let vg = px[1].wrapping_sub(prev[1]) as i8;
                    let vb = px[2].wrapping_sub(prev[2]) as i8;
                    let vg_r = vr.wrapping_sub(vg);
                    let vg_b = vb.wrapping_sub(vg);
                    if (-2..2).contains(&vr) && (-2..2).contains(&vg) && (-2..2).contains(&vb) {
                        w.u8(0x40 | ((vr + 2) as u8) << 4 | ((vg + 2) as u8) << 2 | (vb + 2) as u8);
                    } else if (-8..8).contains(&vg_r) && (-32..32).contains(&vg) && (-8..8).contains(&vg_b) {
                        w.u8(0x80 | (vg + 32) as u8);
                        w.u8(((vg_r + 8) as u8) << 4 | (vg_b + 8) as u8);
                    } else {
                        w.u8(0xFE);
                        w.u8(px[0]);
                        if channels >= 2 {
                            w.u8(px[1]);
                        }
                        if channels >= 3 {
                            w.u8(px[2]);
                        }
                    }
                } else {
                    w.u8(0xFF);
                    w.bytes(&px);
                }
            }
        }
        prev = px;
        pos += channels;
    }
}

const WINDOWS1250: [u16; 256] = [
    0x0000, 0x0001, 0x0002, 0x0003, 0x0004, 0x0005, 0x0006, 0x0007, 0x0008, 0x0009, 0x000a, 0x000b, 0x000c, 0x000d, 0x000e, 0x000f,
    0x0010, 0x0011, 0x0012, 0x0013, 0x0014, 0x0015, 0x0016, 0x0017, 0x0018, 0x0019, 0x001a, 0x001b, 0x001c, 0x001d, 0x001e, 0x001f,
    0x0020, 0x0021, 0x0022, 0x0023, 0x0024, 0x0025, 0x0026, 0x0027, 0x0028, 0x0029, 0x002a, 0x002b, 0x002c, 0x002d, 0x002e, 0x002f,
    0x0030, 0x0031, 0x0032, 0x0033, 0x0034, 0x0035, 0x0036, 0x0037, 0x0038, 0x0039, 0x003a, 0x003b, 0x003c, 0x003d, 0x003e, 0x003f,
    0x0040, 0x0041, 0x0042, 0x0043, 0x0044, 0x0045, 0x0046, 0x0047, 0x0048, 0x0049, 0x004a, 0x004b, 0x004c, 0x004d, 0x004e, 0x004f,
    0x0050, 0x0051, 0x0052, 0x0053, 0x0054, 0x0055, 0x0056, 0x0057, 0x0058, 0x0059, 0x005a, 0x005b, 0x005c, 0x005d, 0x005e, 0x005f,
    0x0060, 0x0061, 0x0062, 0x0063, 0x0064, 0x0065, 0x0066, 0x0067, 0x0068, 0x0069, 0x006a, 0x006b, 0x006c, 0x006d, 0x006e, 0x006f,
    0x0070, 0x0071, 0x0072, 0x0073, 0x0074, 0x0075, 0x0076, 0x0077, 0x0078, 0x0079, 0x007a, 0x007b, 0x007c, 0x007d, 0x007e, 0x007f,
    0x20ac, 0xffff, 0x201a, 0xffff, 0x201e, 0x2026, 0x2020, 0x2021, 0xffff, 0x2030, 0x0160, 0x2039, 0x015a, 0x0164, 0x017d, 0x0179,
    0xffff, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0xffff, 0x2122, 0x0161, 0x203a, 0x015b, 0x0165, 0x017e, 0x017a,
    0x00a0, 0x02c7, 0x02d8, 0x0141, 0x00a4, 0x0104, 0x00a6, 0x00a7, 0x00a8, 0x00a9, 0x015e, 0x00ab, 0x00ac, 0x00ad, 0x00ae, 0x017b,
    0x00b0, 0x00b1, 0x02db, 0x0142, 0x00b4, 0x00b5, 0x00b6, 0x00b7, 0x00b8, 0x0105, 0x015f, 0x00bb, 0x013d, 0x02dd, 0x013e, 0x017c,
    0x0154, 0x00c1, 0x00c2, 0x0102, 0x00c4, 0x0139, 0x0106, 0x00c7, 0x010c, 0x00c9, 0x0118, 0x00cb, 0x011a, 0x00cd, 0x00ce, 0x010e,
    0x0110, 0x0143, 0x0147, 0x00d3, 0x00d4, 0x0150, 0x00d6, 0x00d7, 0x0158, 0x016e, 0x00da, 0x0170, 0x00dc, 0x00dd, 0x0162, 0x00df,
    0x0155, 0x00e1, 0x00e2, 0x0103, 0x00e4, 0x013a, 0x0107, 0x00e7, 0x010d, 0x00e9, 0x0119, 0x00eb, 0x011b, 0x00ed, 0x00ee, 0x010f,
    0x0111, 0x0144, 0x0148, 0x00f3, 0x00f4, 0x0151, 0x00f6, 0x00f7, 0x0159, 0x016f, 0x00fa, 0x0171, 0x00fc, 0x00fd, 0x0163, 0x02d9,
];

/// `DefaultFontColors`
const DEFAULT_FONT_COLORS: [u32; 7] = [0x707485, 0x409062, 0x629040, 0x804040, 0x6270d0, 0xc07050, 0xa05c6a];

/// `JJ2Strings::RecodeString()`: JJ2's formatted text (Windows-1250; `@` new line, `§n` spacing, `#` colours
/// letter by letter, `~` freezes them, `|` skips one) as UTF-8 with the game's own format codes
pub fn recode_string(text: &[u8], strip: bool, escaped: bool) -> String {
    recode_string_ex(text, strip, escaped, false)
}

/// [`recode_string`], with JJ2+'s absolute colours `\1` to `\9` when `backslash_colors` (`backslashColor`, the
/// help pages' text): they end the effect of `#`
pub fn recode_string_ex(text: &[u8], strip: bool, escaped: bool, backslash_colors: bool) -> String {
    let mut out: Vec<u8> = Vec::new();
    let (mut color, mut random, mut emitted, mut frozen) = (0i32, false, true, true);
    let at = |i: usize| text.get(i).copied().unwrap_or(0);
    let mut i = 0;
    while i < text.len() && out.len() < 1024 - 16 {
        let cur = text[i];
        let fmt = |out: &mut Vec<u8>, c: u8| {
            if escaped {
                out.extend_from_slice(&[b'\\', c]);
            } else {
                out.push(match c {
                    b'n' => b'\n',
                    _ => 0x0C,
                });
            }
        };
        if cur == b'@' {
            if !strip {
                fmt(&mut out, b'n');
            } else {
                out.push(b' ');
            }
        } else if cur == 0xA7 && (at(i + 1).is_ascii_digit() || at(i + 1) == b'/') {
            i += 1;
            if !strip {
                fmt(&mut out, b'f');
                if text[i] == b'/' {
                    out.extend_from_slice(b"[/w]");
                } else {
                    let spacing = (text[i] - b'0') as u32;
                    out.extend_from_slice(format!("[w:{}]", 100 - spacing * 10).as_bytes());
                    if random && !frozen {
                        color += 1;
                    }
                }
            }
        } else if backslash_colors && cur == b'\\' && (b'1'..=b'9').contains(&at(i + 1)) {
            i += 1;
            color = if text[i] == b'9' { DEFAULT_FONT_COLORS.len() as i32 } else { (text[i] - b'0') as i32 };
            random = false;
            frozen = false;
            emitted = false;
        } else if cur == b'#' {
            random = true;
            emitted = false;
            frozen = false;
        } else if cur == b'~' && random {
            if !frozen {
                frozen = true;
            } else {
                random = false;
                emitted = false;
                frozen = false;
                color = 0;
            }
        } else if cur == b'|' {
            if !frozen {
                color += 1;
                emitted = false;
            }
        } else {
            if !strip && !emitted {
                emitted = true;
                fmt(&mut out, b'f');
                let c2 = color % (DEFAULT_FONT_COLORS.len() as i32 + 1);
                if c2 == 0 {
                    out.extend_from_slice(b"[/c]");
                } else {
                    out.extend_from_slice(format!("[c:#{:08x}]", DEFAULT_FONT_COLORS[c2 as usize - 1]).as_bytes());
                }
            }
            let c = WINDOWS1250[cur as usize] as u32;
            if c < 0x80 {
                out.push(c as u8);
            } else if c < 0x800 {
                out.push(0xC0 | (c >> 6) as u8);
                out.push(0x80 | (c & 0x3F) as u8);
            } else if c < 0xFFFF {
                out.push(0xE0 | (c >> 12) as u8);
                out.push(0x80 | ((c >> 6) & 0x3F) as u8);
                out.push(0x80 | (c & 0x3F) as u8);
            }
            if random && !frozen && c != b' ' as u32 && at(i + 1) != b'~' {
                color += 1;
                emitted = false;
            }
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `JJ2Level::LevelToken`: where a level goes (its episode folder, empty: `unknown`) and its file name
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelToken {
    pub episode: String,
    pub level: String,
}

/// `knownLevels` in `ConvertLevels()`: the original levels' episodes and order
pub const KNOWN_LEVELS: &[(&str, &str, &str)] = &[
    ("trainer", "prince", ""),
    ("castle1", "prince", "01"),
    ("castle1n", "prince", "02"),
    ("carrot1", "prince", "03"),
    ("carrot1n", "prince", "04"),
    ("labrat1", "prince", "05"),
    ("labrat2", "prince", "06"),
    ("labrat3", "prince", "bonus"),
    ("colon1", "rescue", "01"),
    ("colon2", "rescue", "02"),
    ("psych1", "rescue", "03"),
    ("psych2", "rescue", "04"),
    ("beach", "rescue", "05"),
    ("beach2", "rescue", "06"),
    ("psych3", "rescue", "bonus"),
    ("diam1", "flash", "01"),
    ("diam3", "flash", "02"),
    ("tube1", "flash", "03"),
    ("tube2", "flash", "04"),
    ("medivo1", "flash", "05"),
    ("medivo2", "flash", "06"),
    ("garglair", "flash", "bonus"),
    ("tube3", "flash", "bonus"),
    ("jung1", "monk", "01"),
    ("jung2", "monk", "02"),
    ("hell", "monk", "03"),
    ("hell2", "monk", "04"),
    ("damn", "monk", "05"),
    ("damn2", "monk", "06"),
    ("share1", "share", "01"),
    ("share2", "share", "02"),
    ("share3", "share", "03"),
    ("xmas1", "xmas99", "01"),
    ("xmas2", "xmas99", "02"),
    ("xmas3", "xmas99", "03"),
    ("easter1", "secretf", "01"),
    ("easter2", "secretf", "02"),
    ("easter3", "secretf", "03"),
    ("haunted1", "secretf", "04"),
    ("haunted2", "secretf", "05"),
    ("haunted3", "secretf", "06"),
    ("town1", "secretf", "07"),
    ("town2", "secretf", "08"),
    ("town3", "secretf", "09"),
    ("hh17_level00", "hh17", ""),
    ("hh17_level01", "hh17", ""),
    ("hh17_level01_save", "hh17", ""),
    ("hh17_level02", "hh17", ""),
    ("hh17_level02_save", "hh17", ""),
    ("hh17_level03", "hh17", ""),
    ("hh17_level03_save", "hh17", ""),
    ("hh17_level04", "hh17", ""),
    ("hh17_level04_save", "hh17", ""),
    ("hh17_level05", "hh17", ""),
    ("hh17_level05_save", "hh17", ""),
    ("hh17_level06", "hh17", ""),
    ("hh17_level06_save", "hh17", ""),
    ("hh17_level07", "hh17", ""),
    ("hh17_level07_save", "hh17", ""),
    ("hh17_ending", "hh17", ""),
    ("hh17_guardian", "hh17", ""),
    ("hh18_level01", "hh18", ""),
    ("hh18_level02", "hh18", ""),
    ("hh18_level03", "hh18", ""),
    ("hh18_level04", "hh18", ""),
    ("hh18_level05", "hh18", ""),
    ("hh18_level06", "hh18", ""),
    ("hh18_level07", "hh18", ""),
    ("hh18_save01", "hh18", ""),
    ("hh18_save02", "hh18", ""),
    ("hh18_save03", "hh18", ""),
    ("hh18_save04", "hh18", ""),
    ("hh18_save05", "hh18", ""),
    ("hh18_save06", "hh18", ""),
    ("hh18_save07", "hh18", ""),
    ("hh18_ending", "hh18", ""),
    ("hh18_guardian", "hh18", ""),
    ("end", "", ":end"),
    ("endepis", "", ":end"),
    ("ending", "", ":credits"),
];

/// `LevelTokenConversion`
pub fn level_token(token: &str) -> LevelToken {
    match KNOWN_LEVELS.iter().find(|k| k.0 == token) {
        Some(&(_, ep, n)) if n.is_empty() => LevelToken { episode: ep.into(), level: token.into() },
        Some(&(_, ep, n)) => LevelToken { episode: ep.into(), level: if n.starts_with(':') { n.into() } else { format!("{n}_{token}") } },
        None => LevelToken { episode: String::new(), level: token.into() },
    }
}

/// Where `ConvertLevels()` writes the level `name` (lowercase, no extension), relative to `Cache/Episodes`
pub fn level_target(name: &str) -> std::path::PathBuf {
    match KNOWN_LEVELS.iter().find(|k| k.0 == name) {
        Some(&(_, ep, n)) if n.is_empty() => std::path::Path::new(ep).join(format!("{name}.j2l")),
        Some(&(_, ep, n)) => std::path::Path::new(ep).join(format!("{n}_{name}.j2l")),
        None => std::path::Path::new("unknown").join(format!("{name}.j2l")),
    }
}

/// `StringHasSuffixIgnoreCase()` and removing it
pub fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    if s.len() >= suffix.len() && s.is_char_boundary(s.len() - suffix.len()) && s[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix) {
        Some(&s[..s.len() - suffix.len()])
    } else {
        None
    }
}

/// `fs::FindPathCaseInsensitive()` within one folder
pub fn find_ci(dir: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)))
}
