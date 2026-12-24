//! Picture files for the scripts (`jjPIXELMAP`, `jjANIMATION`, `jjPAL`), without any library: what JJ2+ reads and
//! writes (8-bit PNG, GIF) and, Extended, the other formats of the web but AVIF: animated PNG, WebP (lossless,
//! lossy, animated), JPEG and BMP. Decoding is all integer arithmetic, so both ports give the same pixels (the C++
//! twin is `Scripting/Images/`).

pub mod bmp;
pub mod gif;
pub mod jpeg;
pub mod png;
pub mod tables;
pub mod vp8;
pub mod vp8l;
pub mod webp;

/// The most pixels a picture (each frame) may have, and the longest side
pub const MAX_PIXELS: u64 = 16 * 1024 * 1024;
pub const MAX_SIDE: u32 = 16384;
/// The most pixels all frames of an animation may have together
pub const MAX_TOTAL_PIXELS: u64 = 64 * 1024 * 1024;

/// A picture: each pixel's value and alpha. Indexed: the palette index (or grey level) | alpha << 24;
/// otherwise r | g << 8 | b << 16 | alpha << 24
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub indexed: bool,
    pub px: Vec<u32>,
}

impl Image {
    pub fn new(w: u32, h: u32, indexed: bool) -> Image {
        Image { w, h, indexed, px: vec![0; w as usize * h as usize] }
    }
}

/// The frames of a file, each as it shows
#[derive(Clone, Debug, Default)]
pub struct Animation {
    pub frames: Vec<Image>,
    /// how long each frame shows, in milliseconds
    pub delays_ms: Vec<u32>,
    /// a GIF's first delay field as it is (JJ2+ makes it the animation's fps)
    pub gif_delay: Option<u16>,
}

impl Animation {
    /// The frames per second a script sees: a GIF's first delay field (JJ2+), else from the first frame's time
    pub fn fps(&self) -> i16 {
        if let Some(d) = self.gif_delay {
            return d as i16;
        }
        match self.delays_ms.first() {
            Some(&ms) if ms > 0 => ((1000 + ms / 2) / ms).clamp(1, 1000) as i16,
            _ => 10,
        }
    }
}

/// Whether a size is one a picture may have
pub fn size_ok(w: u32, h: u32) -> bool {
    w > 0 && h > 0 && w <= MAX_SIDE && h <= MAX_SIDE && w as u64 * h as u64 <= MAX_PIXELS
}

/// What kind of file the bytes are
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Png,
    Gif,
    WebP,
    Jpeg,
    Bmp,
}

pub fn sniff(d: &[u8]) -> Option<Kind> {
    if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(Kind::Png)
    } else if d.starts_with(b"GIF87a") || d.starts_with(b"GIF89a") {
        Some(Kind::Gif)
    } else if d.len() >= 12 && &d[0..4] == b"RIFF" && &d[8..12] == b"WEBP" {
        Some(Kind::WebP)
    } else if d.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(Kind::Jpeg)
    } else if d.starts_with(b"BM") {
        Some(Kind::Bmp)
    } else {
        None
    }
}

/// Every frame of any of the files; a GIF's frames are each image of the file as it is (JJ2+), the other
/// animations' frames are what shows at each step
pub fn decode(d: &[u8]) -> Option<Animation> {
    let a = match sniff(d)? {
        Kind::Png => png::decode(d)?,
        Kind::Gif => gif::decode(d)?,
        Kind::WebP => webp::decode(d)?,
        Kind::Jpeg => still(jpeg::decode(d)?),
        Kind::Bmp => still(bmp::decode(d)?),
    };
    (!a.frames.is_empty()).then_some(a)
}

fn still(i: Image) -> Animation {
    Animation { frames: vec![i], delays_ms: vec![100], gif_delay: None }
}

/// A picture as palette indices: an indexed pixel's own index, a coloured one's nearest colour; alpha below
/// `threshold` gives 0 (JJ2+'s `jjPIXELMAP(filename, palette, threshold)`)
pub fn to_indices(i: &Image, threshold: u8, nearest: &mut dyn FnMut(u8, u8, u8) -> u8) -> Vec<u8> {
    i.px.iter()
        .map(|&p| {
            if ((p >> 24) as u8) < threshold {
                0
            } else if i.indexed {
                p as u8
            } else {
                nearest(p as u8, (p >> 8) as u8, (p >> 16) as u8)
            }
        })
        .collect()
}

/// `over` a frame onto a canvas at x, y: replaced, or (blending) laid over with its alpha
pub fn blit(canvas: &mut Image, src: &Image, x: u32, y: u32, blend: bool) {
    for v in 0..src.h {
        let cy = y as u64 + v as u64;
        if cy >= canvas.h as u64 {
            break;
        }
        for u in 0..src.w {
            let cx = x as u64 + u as u64;
            if cx >= canvas.w as u64 {
                break;
            }
            let s = src.px[(v * src.w + u) as usize];
            let at = (cy * canvas.w as u64 + cx) as usize;
            canvas.px[at] = if blend { over(canvas.px[at], s, canvas.indexed) } else { s };
        }
    }
}

/// One pixel laid over another
pub fn over(d: u32, s: u32, indexed: bool) -> u32 {
    let sa = s >> 24;
    if sa == 255 {
        return s;
    }
    if sa == 0 {
        return d;
    }
    if indexed {
        return if sa >= 128 { s | 0xff00_0000 } else { d };
    }
    let da = d >> 24;
    let dw = da * (255 - sa) / 255;
    let a = sa + dw;
    let mix = |sh: u32| ((((s >> sh) & 255) * sa + ((d >> sh) & 255) * dw + a / 2) / a).min(255);
    mix(0) | mix(8) << 8 | mix(16) << 16 | a << 24
}

/// Clears a rectangle of a canvas to nothing
pub fn clear(canvas: &mut Image, x: u32, y: u32, w: u32, h: u32) {
    for cy in y..(y.saturating_add(h)).min(canvas.h) {
        for cx in x..(x.saturating_add(w)).min(canvas.w) {
            canvas.px[(cy * canvas.w + cx) as usize] = 0;
        }
    }
}

/// CRC-32 (PNG chunks)
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// Frames of palette indices (0: nothing there) to save, all of one size
pub struct Frames<'a> {
    pub w: u32,
    pub h: u32,
    pub frames: &'a [Vec<u8>],
    pub palette: &'a [[u8; 3]; 256],
    pub fps: i32,
}

/// The formats a script may save to (Extended's `IMAGE::Format`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Gif,
    Png,
    WebP,
}

/// A frame's colours with index 0 as nothing, for the formats that are not indexed
pub fn rgba_of(px: &[u8], palette: &[[u8; 3]; 256]) -> Vec<u32> {
    px.iter()
        .map(|&i| if i == 0 { 0 } else { let c = palette[i as usize]; c[0] as u32 | (c[1] as u32) << 8 | (c[2] as u32) << 16 | 0xff00_0000 })
        .collect()
}

/// Saves frames in a format (the file's bytes)
pub fn encode(f: &Frames, format: Format) -> Vec<u8> {
    match format {
        Format::Gif => gif::encode(f),
        Format::Png => png::encode(f, false),
        Format::WebP => webp::encode(f),
    }
}

#[cfg(test)]
mod tests {
    /// With IMG_DIR set: every file there decoded to `<file>.dec` (per frame: w, h as u32 LE, then RGBA bytes;
    /// an indexed pixel's index as grey), for tools/images-check.py to compare with PIL
    /// With IMG_OUT set: frames saved in every format there (enc_*), for tools/images-check.py
    #[test]
    fn encode_dir() {
        let Ok(dir) = std::env::var("IMG_OUT") else { return };
        let mut palette = [[0u8; 3]; 256];
        for (i, c) in palette.iter_mut().enumerate() {
            *c = [i as u8, 255 - i as u8, (i * 7) as u8];
        }
        let (w, h) = (37u32, 23u32);
        let frames: Vec<Vec<u8>> = (0..3u32)
            .map(|k| (0..w * h).map(|i| { let (x, y) = (i % w, i / w); if (x + k * 5) % 11 < 3 { 0 } else { ((x * 3 + y * 5 + k * 40) % 256) as u8 } }).collect())
            .collect();
        let f = super::Frames { w, h, frames: &frames, palette: &palette, fps: 9 };
        let one = super::Frames { frames: &frames[..1], ..f };
        let mut raw = Vec::new();
        for fr in &frames {
            raw.extend_from_slice(fr);
        }
        let out = |n: &str, d: Vec<u8>| std::fs::write(format!("{dir}/{n}"), d).unwrap();
        out("enc.expect", raw);
        out("enc_anim.gif", super::gif::encode(&f));
        out("enc_plain.png", super::png::encode(&one, true));
        out("enc_trns.png", super::png::encode(&one, false));
        out("enc_anim.png", super::png::encode(&f, false));
        out("enc_still.webp", super::webp::encode(&one));
        out("enc_anim.webp", super::webp::encode(&f));
        // and read back by our own decoder
        for (n, fmt, count) in [("gif", super::Format::Gif, 3), ("png", super::Format::Png, 3), ("webp", super::Format::WebP, 3)] {
            let a = super::decode(&super::encode(&f, fmt)).unwrap();
            assert_eq!(a.frames.len(), count, "{n}");
            for (k, fr) in a.frames.iter().enumerate() {
                let want = super::rgba_of(&frames[k], &palette);
                let got: Vec<u32> = if fr.indexed { fr.px.iter().map(|&p| { let i = p as u8; if p >> 24 == 0 || (fmt == super::Format::Gif && i == 0) { 0 } else { super::rgba_of(&[i], &palette)[0] } }).collect() } else { fr.px.clone() };
                assert!(want == got, "{n} frame {k}");
            }
            assert_eq!(a.fps(), 9, "{n}");
        }
    }

    #[test]
    fn decode_dir() {
        let Ok(dir) = std::env::var("IMG_DIR") else { return };
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "dec") {
                continue;
            }
            let d = std::fs::read(&p).unwrap();
            let mut out = Vec::new();
            if let Some(a) = super::decode(&d) {
                for f in &a.frames {
                    out.extend_from_slice(&f.w.to_le_bytes());
                    out.extend_from_slice(&f.h.to_le_bytes());
                    for &px in &f.px {
                        let v = if f.indexed { let g = px & 255; g | g << 8 | g << 16 | (px & 0xff00_0000) } else { px };
                        out.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
            std::fs::write(p.with_extension(format!("{}.dec", p.extension().unwrap().to_string_lossy())), out).unwrap();
        }
    }
}

/// `jjPAL::load()` as JJ2+ 6.6d does it (st162-st164), by the file's extension: ".png" an 8-bit PNG's palette (a grey
/// ramp for grey ones, what PLTE lacks black), ".gif" a GIF's global table of 256 colours, ".j2t" a tileset's palette,
/// anything else 256 entries of four bytes (red, green, blue, unused) when the file has as many
pub fn script_palette(d: &[u8], name: &str) -> Option<[[u8; 3]; 256]> {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let mut out = [[0u8; 3]; 256];
    let be32 = |at: usize| -> Option<usize> { Some(u32::from_be_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize) };
    let le32 = |at: usize| -> Option<usize> { Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?) as usize) };
    match ext.as_str() {
        "png" => {
            if !d.starts_with(b"\x89PNG\r\n\x1a\n") || d.get(12..16)? != b"IHDR" || *d.get(24)? != 8 {
                return None;
            }
            match d[25] {
                0 | 4 => {
                    for (i, c) in out.iter_mut().enumerate() {
                        *c = [i as u8; 3];
                    }
                }
                3 => {
                    let mut at = 8;
                    loop {
                        let n = be32(at)?;
                        if d.get(at + 4..at + 8)? == b"PLTE" {
                            for (c, t) in out.iter_mut().zip(d.get(at + 8..at + 8 + n)?.chunks_exact(3)) {
                                *c = [t[0], t[1], t[2]];
                            }
                            break;
                        }
                        at += 12 + n;
                    }
                }
                _ => return None,
            }
        }
        "gif" => {
            if !(d.starts_with(b"GIF87a") || d.starts_with(b"GIF89a")) || *d.get(10)? & 0x87 != 0x87 {
                return None;
            }
            for (c, t) in out.iter_mut().zip(d.get(13..13 + 768)?.chunks_exact(3)) {
                *c = [t[0], t[1], t[2]];
            }
        }
        "j2t" => {
            // the first block (packed, unpacked size at 230 and 234, its data at 262) starts with the palette
            if d.get(180..184)? != b"TILE" {
                return None;
            }
            let (packed, unpacked) = (le32(230)?, le32(234)?);
            let info = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(d.get(262..262 + packed)?, unpacked.max(1024)).ok()?;
            for (c, t) in out.iter_mut().zip(info.get(..1024)?.chunks_exact(4)) {
                *c = [t[0], t[1], t[2]];
            }
        }
        _ => {
            for (c, t) in out.iter_mut().zip(d.get(..1024)?.chunks_exact(4)) {
                *c = [t[0], t[1], t[2]];
            }
        }
    }
    Some(out)
}
