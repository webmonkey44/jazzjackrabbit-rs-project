//! GIF: as JJ2+ 6.6d reads one (each image of the file by itself: its place on the screen and its declared
//! transparent colour play no part, st159) and writes one (st158/st159)

use super::{size_ok, Animation, Frames, Image, MAX_TOTAL_PIXELS};

pub fn decode(d: &[u8]) -> Option<Animation> {
    if d.len() < 13 {
        return None;
    }
    let flags = d[10];
    let mut at = 13;
    if flags & 0x80 != 0 {
        at += 3 * (2 << (flags & 7));
    }
    let mut out = Animation::default();
    let mut delay = None;
    let mut total = 0u64;
    while at < d.len() {
        match d[at] {
            0x21 => {
                let label = *d.get(at + 1)?;
                at += 2;
                let mut first = true;
                loop {
                    let n = *d.get(at)? as usize;
                    at += 1;
                    if n == 0 {
                        break;
                    }
                    let b = d.get(at..at + n)?;
                    if label == 0xf9 && first && n >= 4 {
                        delay = Some(u16::from_le_bytes([b[1], b[2]]));
                    }
                    first = false;
                    at += n;
                }
            }
            0x2c => {
                let h = d.get(at + 1..at + 10)?;
                let (w, ht, f) = (u16::from_le_bytes([h[4], h[5]]) as u32, u16::from_le_bytes([h[6], h[7]]) as u32, h[8]);
                at += 10;
                if f & 0x80 != 0 {
                    at += 3 * (2 << (f & 7));
                }
                let min = *d.get(at)?;
                at += 1;
                let mut data = Vec::new();
                loop {
                    let n = *d.get(at)? as usize;
                    at += 1;
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(d.get(at..at + n)?);
                    at += n;
                }
                if !size_ok(w, ht) || !(1..=11).contains(&min) {
                    return None;
                }
                total += w as u64 * ht as u64;
                if total > MAX_TOTAL_PIXELS {
                    return None;
                }
                let px = lzw_decode(&data, min, (w * ht) as usize);
                let mut img = Image::new(w, ht, true);
                let rows: Vec<u32> = if f & 0x40 != 0 {
                    // interlaced: rows 0, 8.. then 4, 12.. then 2, 6.. then 1, 3..
                    [(0, 8), (4, 8), (2, 4), (1, 2)].iter().flat_map(|&(s, step)| (s..ht).step_by(step)).collect()
                } else {
                    (0..ht).collect()
                };
                for (i, &r) in rows.iter().enumerate() {
                    for x in 0..w {
                        let v = px.get(i * w as usize + x as usize).copied().unwrap_or(0);
                        img.px[(r * w + x) as usize] = v as u32 | 0xff00_0000;
                    }
                }
                out.frames.push(img);
                out.delays_ms.push(delay.unwrap_or(10) as u32 * 10);
                if out.gif_delay.is_none() {
                    out.gif_delay = Some(delay.unwrap_or(10));
                }
                delay = None;
            }
            _ => break,
        }
    }
    (!out.frames.is_empty()).then_some(out)
}

/// LZW codes to pixels (as many as there are, up to `count`)
fn lzw_decode(data: &[u8], min: u8, count: usize) -> Vec<u8> {
    let clear = 1usize << min;
    let end = clear + 1;
    let mut size = min as u32 + 1;
    // each code: the code before its last pixel, its last pixel, its length
    let mut prefix = vec![0u16; 4096];
    let mut suffix = vec![0u8; 4096];
    let mut len = vec![0u16; 4096];
    for i in 0..clear {
        suffix[i] = i as u8;
        len[i] = 1;
    }
    let mut next = clear + 2;
    let mut prev: Option<usize> = None;
    let mut out = Vec::with_capacity(count);
    let (mut acc, mut bits, mut at) = (0u32, 0u32, 0usize);
    let first_of = |mut c: usize, prefix: &[u16], len: &[u16], suffix: &[u8]| {
        while len[c] > 1 {
            c = prefix[c] as usize;
        }
        suffix[c]
    };
    let mut stack = Vec::new();
    while out.len() < count {
        while bits < size && at < data.len() {
            acc |= (data[at] as u32) << bits;
            bits += 8;
            at += 1;
        }
        if bits < size {
            break;
        }
        let code = (acc & ((1 << size) - 1)) as usize;
        acc >>= size;
        bits -= size;
        if code == clear {
            size = min as u32 + 1;
            next = clear + 2;
            prev = None;
            continue;
        }
        if code == end {
            break;
        }
        let exists = code < clear || (code > end && code < next);
        match prev {
            None if code >= clear => break,
            None => {}
            Some(p) => {
                let first = if exists {
                    first_of(code, &prefix, &len, &suffix)
                } else if code == next && next < 4096 {
                    first_of(p, &prefix, &len, &suffix)
                } else {
                    break;
                };
                if next < 4096 {
                    prefix[next] = p as u16;
                    suffix[next] = first;
                    len[next] = len[p] + 1;
                    next += 1;
                }
            }
        }
        let mut c = code;
        stack.clear();
        loop {
            stack.push(suffix[c]);
            if len[c] <= 1 {
                break;
            }
            c = prefix[c] as usize;
        }
        out.extend(stack.iter().rev());
        prev = Some(code);
        if next == (1 << size) && size < 12 {
            size += 1;
        }
    }
    out.truncate(count);
    out
}

/// Pixels to LZW codes, sub-blocked (minimum code size 8)
fn lzw_encode(px: &[u8], out: &mut Vec<u8>) {
    const MIN: u32 = 8;
    let clear = 1u32 << MIN;
    let end = clear + 1;
    let mut size = MIN + 1;
    let mut table = vec![0u16; 4096 * 256];
    let mut next = clear + 2;
    let mut bytes = Vec::new();
    let (mut acc, mut bits) = (0u64, 0u32);
    let mut emit = |code: u32, size: u32, bytes: &mut Vec<u8>| {
        acc |= (code as u64) << bits;
        bits += size;
        while bits >= 8 {
            bytes.push(acc as u8);
            acc >>= 8;
            bits -= 8;
        }
    };
    emit(clear, size, &mut bytes);
    let mut cur: Option<u32> = None;
    for &p in px {
        let Some(c) = cur else {
            cur = Some(p as u32);
            continue;
        };
        let key = c as usize * 256 + p as usize;
        let found = table[key];
        if found != 0 {
            cur = Some(found as u32);
            continue;
        }
        emit(c, size, &mut bytes);
        if next < 4096 {
            table[key] = next as u16;
            if next == 1 << size && size < 12 {
                size += 1;
            }
            next += 1;
        } else {
            emit(clear, size, &mut bytes);
            table.iter_mut().for_each(|t| *t = 0);
            next = clear + 2;
            size = MIN + 1;
        }
        cur = Some(p as u32);
    }
    if let Some(c) = cur {
        emit(c, size, &mut bytes);
        // the decoder makes one code more on reading the last one
        if next < 4096 && next == 1 << size && size < 12 {
            size += 1;
        }
    }
    emit(end, size, &mut bytes);
    if bits > 0 {
        bytes.push(acc as u8);
    }
    out.push(MIN as u8);
    for b in bytes.chunks(255) {
        out.push(b.len() as u8);
        out.extend_from_slice(b);
    }
    out.push(0);
}

/// As JJ2+ 6.6d writes an animation: a global palette of 256, looping, each frame the whole picture with
/// delay = fps (as it is), "restore to background" and colour 0 transparent
pub fn encode(f: &Frames) -> Vec<u8> {
    let mut out = b"GIF89a".to_vec();
    out.extend_from_slice(&(f.w as u16).to_le_bytes());
    out.extend_from_slice(&(f.h as u16).to_le_bytes());
    out.extend_from_slice(&[0xf7, 0, 0]);
    out.extend(f.palette.iter().flatten());
    out.extend_from_slice(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
    for px in f.frames {
        out.extend_from_slice(&[0x21, 0xf9, 4, 0x09]);
        out.extend_from_slice(&(f.fps as u16).to_le_bytes());
        out.extend_from_slice(&[0, 0, 0x2c, 0, 0, 0, 0]);
        out.extend_from_slice(&(f.w as u16).to_le_bytes());
        out.extend_from_slice(&(f.h as u16).to_le_bytes());
        out.push(0);
        lzw_encode(px, &mut out);
    }
    out.push(0x3b);
    out
}
