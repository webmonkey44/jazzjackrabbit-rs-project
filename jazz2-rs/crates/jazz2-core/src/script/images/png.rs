//! PNG and animated PNG: 8 bits a sample (as JJ2+ asks), every colour type, interlaced or not

use super::{blit, clear, crc32, size_ok, Animation, Frames, Image, MAX_TOTAL_PIXELS};

struct Header {
    w: u32,
    h: u32,
    ct: u8,
    interlaced: bool,
}

struct Control {
    w: u32,
    h: u32,
    x: u32,
    y: u32,
    delay_ms: u32,
    dispose: u8,
    blend: bool,
}

fn be32(d: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

pub fn decode(d: &[u8]) -> Option<Animation> {
    let mut at = 8;
    let mut head = None;
    let (mut plte, mut trns) = (Vec::new(), Vec::new());
    let mut animated = false;
    // the default image, and the frames: each its control and data
    let mut idat = Vec::new();
    let mut idat_is_frame = false;
    let mut frames: Vec<(Control, Vec<u8>)> = Vec::new();
    let mut seen_idat = false;
    while at + 12 <= d.len() {
        let n = be32(d, at) as usize;
        let ty = &d[at + 4..at + 8];
        let body = d.get(at + 8..at + 8 + n)?;
        match ty {
            b"IHDR" if n >= 13 => {
                let (w, h) = (be32(body, 0), be32(body, 4));
                if body[8] != 8 || !matches!(body[9], 0 | 2 | 3 | 4 | 6) || body[10] != 0 || body[11] != 0 || !size_ok(w, h) {
                    return None;
                }
                head = Some(Header { w, h, ct: body[9], interlaced: body[12] != 0 });
            }
            b"PLTE" => plte = body.to_vec(),
            b"tRNS" => trns = body.to_vec(),
            b"acTL" => animated = true,
            b"fcTL" if n >= 26 && animated => {
                let (dn, dd) = (u16::from_be_bytes([body[20], body[21]]) as u32, u16::from_be_bytes([body[22], body[23]]) as u32);
                let c = Control {
                    w: be32(body, 4),
                    h: be32(body, 8),
                    x: be32(body, 12),
                    y: be32(body, 16),
                    delay_ms: dn * 1000 / if dd == 0 { 100 } else { dd },
                    dispose: body[24],
                    blend: body[25] == 1,
                };
                if !seen_idat {
                    idat_is_frame = true;
                }
                frames.push((c, Vec::new()));
            }
            b"IDAT" => {
                seen_idat = true;
                idat.extend_from_slice(body);
            }
            b"fdAT" if n >= 4 => {
                if let Some(f) = frames.last_mut() {
                    f.1.extend_from_slice(&body[4..]);
                }
            }
            b"IEND" => break,
            _ => {}
        }
        at += 12 + n;
    }
    let head = head?;
    let still = |data: &[u8], w: u32, h: u32| unpack(&head, &plte, &trns, data, w, h);
    if !animated || frames.is_empty() {
        let i = still(&idat, head.w, head.h)?;
        return Some(Animation { frames: vec![i], delays_ms: vec![100], gif_delay: None });
    }
    if idat_is_frame {
        frames[0].1 = idat;
    }
    let mut canvas = Image::new(head.w, head.h, matches!(head.ct, 0 | 3 | 4));
    let mut out = Animation::default();
    let mut total = 0u64;
    for (i, (c, data)) in frames.iter().enumerate() {
        if c.w == 0 || c.h == 0 || c.x as u64 + c.w as u64 > head.w as u64 || c.y as u64 + c.h as u64 > head.h as u64 {
            return None;
        }
        let img = still(data, c.w, c.h)?;
        let before = (c.dispose == 2).then(|| canvas.clone());
        blit(&mut canvas, &img, c.x, c.y, c.blend);
        total += canvas.px.len() as u64;
        if total > MAX_TOTAL_PIXELS {
            return None;
        }
        out.frames.push(canvas.clone());
        out.delays_ms.push(c.delay_ms);
        match (c.dispose, before) {
            (1, _) => clear(&mut canvas, c.x, c.y, c.w, c.h),
            // (the first frame's "previous" is nothing)
            (2, Some(b)) if i > 0 => canvas = b,
            (2, _) => clear(&mut canvas, c.x, c.y, c.w, c.h),
            _ => {}
        }
    }
    Some(out)
}

/// The pixels of one image's data (zlib, filtered rows, perhaps interlaced)
fn unpack(head: &Header, plte: &[u8], trns: &[u8], data: &[u8], w: u32, h: u32) -> Option<Image> {
    let bpp = match head.ct {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        _ => 4,
    };
    let passes: &[(u32, u32, u32, u32)] = if head.interlaced {
        &[(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
    } else {
        &[(0, 0, 1, 1)]
    };
    let mut need = 0usize;
    for &(x0, y0, dx, dy) in passes {
        if x0 < w && y0 < h {
            let (pw, ph) = ((w - x0 + dx - 1) / dx, (h - y0 + dy - 1) / dy);
            need += ph as usize * (1 + pw as usize * bpp);
        }
    }
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, need).ok()?;
    if raw.len() < need {
        return None;
    }
    let mut img = Image::new(w, h, matches!(head.ct, 0 | 3 | 4));
    let mut at = 0;
    for &(x0, y0, dx, dy) in passes {
        if x0 >= w || y0 >= h {
            continue;
        }
        let (pw, ph) = ((w - x0 + dx - 1) / dx, (h - y0 + dy - 1) / dy);
        let stride = pw as usize * bpp;
        let mut prev = vec![0u8; stride];
        for r in 0..ph {
            let filter = raw[at];
            let mut row = raw[at + 1..at + 1 + stride].to_vec();
            at += 1 + stride;
            unfilter(filter, &mut row, &prev, bpp)?;
            for c in 0..pw {
                let s = &row[c as usize * bpp..c as usize * bpp + bpp];
                let p = match head.ct {
                    0 => {
                        let clear = trns.len() >= 2 && u16::from_be_bytes([trns[0], trns[1]]) == s[0] as u16;
                        s[0] as u32 | if clear { 0 } else { 0xff00_0000 }
                    }
                    3 => {
                        let _ = plte;
                        s[0] as u32 | (trns.get(s[0] as usize).copied().unwrap_or(255) as u32) << 24
                    }
                    4 => s[0] as u32 | (s[1] as u32) << 24,
                    2 => {
                        let key = |i: usize| u16::from_be_bytes([trns[i * 2], trns[i * 2 + 1]]);
                        let clear = trns.len() >= 6 && key(0) == s[0] as u16 && key(1) == s[1] as u16 && key(2) == s[2] as u16;
                        s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16 | if clear { 0 } else { 0xff00_0000 }
                    }
                    _ => s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16 | (s[3] as u32) << 24,
                };
                img.px[((y0 + r * dy) * w + x0 + c * dx) as usize] = p;
            }
            prev = row;
        }
    }
    Some(img)
}

fn unfilter(filter: u8, row: &mut [u8], prev: &[u8], bpp: usize) -> Option<()> {
    for i in 0..row.len() {
        let a = if i >= bpp { row[i - bpp] as i32 } else { 0 };
        let b = prev[i] as i32;
        let c = if i >= bpp { prev[i - bpp] as i32 } else { 0 };
        let add = match filter {
            0 => 0,
            1 => a,
            2 => b,
            3 => (a + b) / 2,
            4 => {
                let p = a + b - c;
                let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                if pa <= pb && pa <= pc {
                    a
                } else if pb <= pc {
                    b
                } else {
                    c
                }
            }
            _ => return None,
        };
        row[i] = (row[i] as i32 + add) as u8;
    }
    Some(())
}

fn chunk(out: &mut Vec<u8>, ty: &[u8], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(ty);
    out.extend_from_slice(body);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn rows(px: &[u8], w: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity(px.len() + px.len() / w.max(1) as usize);
    for r in px.chunks(w.max(1) as usize) {
        raw.push(0);
        raw.extend_from_slice(r);
    }
    miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6)
}

/// An 8-bit paletted PNG of the first frame as JJ2+ writes it (`plain`: all 256 colours, no transparency), else
/// with index 0 as nothing and, with more frames than one, animated (each frame the whole picture)
pub fn encode(f: &Frames, plain: bool) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&f.w.to_be_bytes());
    ihdr.extend_from_slice(&f.h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 3, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let animated = !plain && f.frames.len() > 1;
    if animated {
        let mut actl = (f.frames.len() as u32).to_be_bytes().to_vec();
        actl.extend_from_slice(&0u32.to_be_bytes());
        chunk(&mut out, b"acTL", &actl);
    }
    let plte: Vec<u8> = f.palette.iter().flatten().copied().collect();
    chunk(&mut out, b"PLTE", &plte);
    if !plain {
        chunk(&mut out, b"tRNS", &[0]);
    }
    let fps = if f.fps > 0 { f.fps.min(65535) as u16 } else { 10 };
    let mut seq = 0u32;
    for (i, px) in f.frames.iter().enumerate() {
        if animated {
            let mut fctl = seq.to_be_bytes().to_vec();
            seq += 1;
            for v in [f.w, f.h, 0, 0] {
                fctl.extend_from_slice(&v.to_be_bytes());
            }
            fctl.extend_from_slice(&1u16.to_be_bytes());
            fctl.extend_from_slice(&fps.to_be_bytes());
            fctl.extend_from_slice(&[1, 0]);
            chunk(&mut out, b"fcTL", &fctl);
        }
        let data = rows(px, f.w);
        if i == 0 {
            chunk(&mut out, b"IDAT", &data);
        } else {
            let mut fdat = seq.to_be_bytes().to_vec();
            seq += 1;
            fdat.extend_from_slice(&data);
            chunk(&mut out, b"fdAT", &fdat);
        }
        if !animated {
            break;
        }
    }
    chunk(&mut out, b"IEND", &[]);
    out
}
