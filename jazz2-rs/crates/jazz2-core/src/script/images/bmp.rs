//! BMP: 1, 4 and 8 bits a pixel (palette indices, as a paletted PNG), 16, 24 and 32 (colours), plain, bit
//! fields or run-length coded, rows either way up

use super::{size_ok, Image};

fn le16(d: &[u8], at: usize) -> Option<u32> {
    Some(u16::from_le_bytes([*d.get(at)?, *d.get(at + 1)?]) as u32)
}

fn le32(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*d.get(at)?, *d.get(at + 1)?, *d.get(at + 2)?, *d.get(at + 3)?]))
}

/// A mask's shift and width, to read a field out of a pixel
fn field(mask: u32) -> (u32, u32) {
    if mask == 0 {
        return (0, 0);
    }
    let shift = mask.trailing_zeros();
    (shift, (mask >> shift).trailing_ones())
}

/// A field of some bits to 8: v * 255 / (2^bits - 1), rounded down (as PIL reads it)
fn scale(v: u32, bits: u32) -> u32 {
    match bits {
        0 => 0,
        8.. => v >> (bits - 8),
        _ => v * 255 / ((1 << bits) - 1),
    }
}

pub fn decode(d: &[u8]) -> Option<Image> {
    let offset = le32(d, 10)? as usize;
    let hsize = le32(d, 14)?;
    if hsize < 40 {
        return None;
    }
    let w = le32(d, 18)? as i32;
    let h = le32(d, 22)? as i32;
    let bpp = le16(d, 28)?;
    let compression = le32(d, 30)?;
    let top_down = h < 0;
    let (w, h) = (w.unsigned_abs(), h.unsigned_abs());
    if w as i32 <= 0 || !size_ok(w, h) {
        return None;
    }
    let mut masks = match bpp {
        16 => [0x7c00, 0x3e0, 0x1f, 0],
        32 => [0xff0000, 0xff00, 0xff, 0],
        _ => [0; 4],
    };
    if compression == 3 || compression == 6 {
        let at = if hsize >= 52 { 14 + 40 } else { 14 + hsize as usize };
        masks = [le32(d, at)?, le32(d, at + 4)?, le32(d, at + 8)?, if hsize >= 56 || compression == 6 { le32(d, at + 12).unwrap_or(0) } else { 0 }];
    } else if bpp == 32 && hsize >= 56 {
        // (a v3+ header's alpha mask with plain pixels)
        masks[3] = le32(d, 14 + 52).unwrap_or(0);
    }
    let indexed = bpp <= 8;
    let mut img = Image::new(w, h, indexed);
    let row_of = |r: u32| if top_down { r } else { h - 1 - r };
    match (compression, bpp) {
        (1, 8) | (2, 4) => {
            // run-length coded: (count, index) or escapes
            let (mut x, mut y, mut at) = (0u32, 0u32, offset);
            let put = |img: &mut Image, x: u32, y: u32, v: u8| {
                if x < w && y < h {
                    img.px[(row_of(y) * w + x) as usize] = v as u32 | 0xff00_0000;
                }
            };
            while at + 1 < d.len() && y < h {
                let (n, v) = (d[at], d[at + 1]);
                at += 2;
                if n > 0 {
                    for i in 0..n as u32 {
                        let p = if bpp == 8 { v } else if i % 2 == 0 { v >> 4 } else { v & 15 };
                        put(&mut img, x, y, p);
                        x += 1;
                    }
                    continue;
                }
                match v {
                    0 => {
                        x = 0;
                        y += 1;
                    }
                    1 => break,
                    2 => {
                        x += *d.get(at)? as u32;
                        y += *d.get(at + 1)? as u32;
                        at += 2;
                    }
                    n => {
                        let bytes = if bpp == 8 { n as usize } else { (n as usize).div_ceil(2) };
                        for i in 0..n as usize {
                            let b = *d.get(at + if bpp == 8 { i } else { i / 2 })?;
                            let p = if bpp == 8 { b } else if i % 2 == 0 { b >> 4 } else { b & 15 };
                            put(&mut img, x, y, p);
                            x += 1;
                        }
                        at += (bytes + 1) & !1;
                    }
                }
            }
            // (pixels never reached are index 0, as in a fresh picture)
        }
        (0 | 3 | 6, 1 | 4 | 8 | 16 | 24 | 32) => {
            let stride = (w as usize * bpp as usize).div_ceil(32) * 4;
            let f = masks.map(field);
            for r in 0..h {
                let at = offset + r as usize * stride;
                let row = d.get(at..at + stride)?;
                for x in 0..w as usize {
                    let p = match bpp {
                        1 => (row[x / 8] >> (7 - x % 8) & 1) as u32 | 0xff00_0000,
                        4 => (row[x / 2] >> if x % 2 == 0 { 4 } else { 0 } & 15) as u32 | 0xff00_0000,
                        8 => row[x] as u32 | 0xff00_0000,
                        24 => row[x * 3 + 2] as u32 | (row[x * 3 + 1] as u32) << 8 | (row[x * 3] as u32) << 16 | 0xff00_0000,
                        _ => {
                            let v = if bpp == 16 { le16(row, x * 2)? } else { le32(row, x * 4)? };
                            let c = |i: usize| scale((v >> f[i].0) & ((1u64 << f[i].1) - 1) as u32, f[i].1);
                            let a = if f[3].1 == 0 { 255 } else { c(3) };
                            c(0) | c(1) << 8 | c(2) << 16 | a << 24
                        }
                    };
                    img.px[(row_of(r) * w + x as u32) as usize] = p;
                }
            }
        }
        _ => return None,
    }
    Some(img)
}
