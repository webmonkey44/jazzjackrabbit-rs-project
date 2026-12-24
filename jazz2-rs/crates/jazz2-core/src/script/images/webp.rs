//! WebP files: lossy, lossless, with alpha, animated; saved lossless (animated with more frames than one)

use super::{blit, clear, rgba_of, size_ok, vp8, vp8l, Animation, Frames, Image, MAX_TOTAL_PIXELS};

fn le24(d: &[u8], at: usize) -> u32 {
    d[at] as u32 | (d[at + 1] as u32) << 8 | (d[at + 2] as u32) << 16
}

/// The chunks of some bytes: (name, body)
fn chunks(d: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= d.len() {
        let n = u32::from_le_bytes([d[at + 4], d[at + 5], d[at + 6], d[at + 7]]) as usize;
        let end = (at + 8).saturating_add(n).min(d.len());
        out.push((&d[at..at + 4], &d[at + 8..end]));
        at = end + (n & 1);
    }
    out
}

/// ARGB (as VP8L has it) to ours
fn from_argb(p: u32) -> u32 {
    (p >> 16) & 255 | (p & 0xff00) | (p & 255) << 16 | (p & 0xff00_0000)
}

/// One picture of the file: an ALPH and a VP8, or a VP8L
fn frame(list: &[(&[u8], &[u8])]) -> Option<Image> {
    let mut alpha = None;
    for &(name, body) in list {
        match name {
            b"ALPH" => alpha = Some(body),
            b"VP8L" => {
                let (w, h, _, px) = vp8l::decode(body)?;
                return Some(Image { w, h, indexed: false, px: px.into_iter().map(from_argb).collect() });
            }
            b"VP8 " => {
                let (w, h, mut px) = vp8::decode(body)?;
                if let Some(a) = alpha {
                    let a = alpha_plane(a, w, h)?;
                    for (p, &v) in px.iter_mut().zip(a.iter()) {
                        *p = (*p & 0x00ff_ffff) | (v as u32) << 24;
                    }
                }
                return Some(Image { w, h, indexed: false, px });
            }
            _ => {}
        }
    }
    None
}

/// An ALPH chunk's alpha values
fn alpha_plane(d: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let head = *d.first()?;
    let (w, h) = (w as usize, h as usize);
    let mut a: Vec<u8> = match head & 3 {
        0 => d.get(1..1 + w * h)?.to_vec(),
        1 => vp8l::decode_stream(&d[1..], w as u32, h as u32)?.into_iter().map(|p| (p >> 8) as u8).collect(),
        _ => return None,
    };
    let filter = (head >> 2) & 3;
    if filter != 0 {
        for y in 0..h {
            for x in 0..w {
                if x == 0 && y == 0 {
                    continue;
                }
                let at = y * w + x;
                let left = if x > 0 { a[at - 1] as i32 } else { 0 };
                let up = if y > 0 { a[at - w] as i32 } else { 0 };
                let pred = match (filter, y == 0, x == 0) {
                    (_, true, _) => left,
                    (_, _, true) => up,
                    (1, _, _) => left,
                    (2, _, _) => up,
                    _ => (left + up - a[at - w - 1] as i32).clamp(0, 255),
                };
                a[at] = (a[at] as i32 + pred) as u8;
            }
        }
    }
    Some(a)
}

pub fn decode(d: &[u8]) -> Option<Animation> {
    let list = chunks(d.get(12..)?);
    let (first, body) = *list.first()?;
    if first != b"VP8X" {
        let i = frame(&list)?;
        return Some(Animation { frames: vec![i], delays_ms: vec![100], gif_delay: None });
    }
    if body.len() < 10 {
        return None;
    }
    let (cw, ch) = (le24(body, 4) + 1, le24(body, 7) + 1);
    if body[0] & 2 == 0 {
        let i = frame(&list)?;
        return Some(Animation { frames: vec![i], delays_ms: vec![100], gif_delay: None });
    }
    if !size_ok(cw, ch) {
        return None;
    }
    let mut canvas = Image::new(cw, ch, false);
    let mut out = Animation::default();
    let mut total = 0u64;
    for &(name, f) in &list {
        if name != b"ANMF" || f.len() < 16 {
            continue;
        }
        let (x, y, w, h) = (le24(f, 0) * 2, le24(f, 3) * 2, le24(f, 6) + 1, le24(f, 9) + 1);
        let (duration, flags) = (le24(f, 12), f[15]);
        let img = frame(&chunks(&f[16..]))?;
        if img.w != w || img.h != h {
            return None;
        }
        blit(&mut canvas, &img, x, y, flags & 2 == 0);
        total += canvas.px.len() as u64;
        if total > MAX_TOTAL_PIXELS {
            return None;
        }
        out.frames.push(canvas.clone());
        out.delays_ms.push(duration);
        if flags & 1 != 0 {
            clear(&mut canvas, x, y, w, h);
        }
    }
    (!out.frames.is_empty()).then_some(out)
}

fn chunk(out: &mut Vec<u8>, name: &[u8], body: &[u8]) {
    out.extend_from_slice(name);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    if body.len() & 1 != 0 {
        out.push(0);
    }
}

fn argb_of(px: &[u8], f: &Frames) -> Vec<u32> {
    rgba_of(px, f.palette).into_iter().map(from_argb).collect()
}

/// Lossless; with more frames than one animated (looping, each frame the whole picture, not blended)
pub fn encode(f: &Frames) -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    if f.frames.len() <= 1 {
        let px = f.frames.first().map(|p| argb_of(p, f)).unwrap_or_default();
        chunk(&mut body, b"VP8L", &vp8l::encode(f.w, f.h, &px));
    } else {
        let mut vp8x = vec![0x12, 0, 0, 0];
        vp8x.extend_from_slice(&(f.w - 1).to_le_bytes()[..3]);
        vp8x.extend_from_slice(&(f.h - 1).to_le_bytes()[..3]);
        chunk(&mut body, b"VP8X", &vp8x);
        chunk(&mut body, b"ANIM", &[0, 0, 0, 0, 0, 0]);
        let ms = if f.fps > 0 { (1000 / f.fps as u32).max(1) } else { 100 };
        for px in f.frames {
            let mut anmf = vec![0u8; 6];
            anmf.extend_from_slice(&(f.w - 1).to_le_bytes()[..3]);
            anmf.extend_from_slice(&(f.h - 1).to_le_bytes()[..3]);
            anmf.extend_from_slice(&ms.to_le_bytes()[..3]);
            anmf.push(2);
            chunk(&mut anmf, b"VP8L", &vp8l::encode(f.w, f.h, &argb_of(px, f)));
            chunk(&mut body, b"ANMF", &anmf);
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}
