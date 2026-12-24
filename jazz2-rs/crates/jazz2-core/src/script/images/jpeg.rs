//! JPEG: baseline and progressive (Huffman coded, 8 bits), any sampling, grey, YCbCr, RGB, CMYK and YCCK; all
//! integer arithmetic (the IDCT of stb_image, after libjpeg's jidctint) and libjpeg's "fancy" upsampling

use super::{size_ok, Image};

const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29,
    22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Default)]
struct Huffman {
    /// per length 1..16: the largest code (-1: none), and where its values start
    maxcode: [i32; 18],
    valptr: [i32; 17],
    mincode: [i32; 17],
    values: Vec<u8>,
}

impl Huffman {
    fn new(counts: &[u8], values: &[u8]) -> Huffman {
        let mut h = Huffman { values: values.to_vec(), ..Default::default() };
        let (mut code, mut k) = (0i32, 0i32);
        for l in 1..=16 {
            let n = counts[l - 1] as i32;
            h.valptr[l] = k;
            h.mincode[l] = code;
            code += n;
            k += n;
            h.maxcode[l] = if n > 0 { code - 1 } else { -1 };
            code <<= 1;
        }
        h.maxcode[17] = i32::MAX;
        h
    }
}

#[derive(Clone, Default)]
struct Component {
    id: u8,
    h: u32,
    v: u32,
    tq: usize,
    /// blocks across and down (whole MCUs), and the coefficients of each (natural order)
    bw: u32,
    bh: u32,
    coef: Vec<i32>,
    pred: i32,
    dc: usize,
    ac: usize,
}

struct Bits<'a> {
    d: &'a [u8],
    at: usize,
    acc: u32,
    n: u32,
}

impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        if self.n == 0 {
            let mut b = 0;
            if self.at < self.d.len() {
                b = self.d[self.at];
                if b == 0xff {
                    match self.d.get(self.at + 1) {
                        Some(0) => self.at += 2,
                        // a marker: zeros from here on
                        _ => b = 0,
                    }
                } else {
                    self.at += 1;
                }
            }
            self.acc = b as u32;
            self.n = 8;
        }
        self.n -= 1;
        (self.acc >> self.n) & 1
    }

    fn bits(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.bit())
    }

    fn extend(&mut self, s: u32) -> i32 {
        if s == 0 {
            return 0;
        }
        let v = self.bits(s) as i32;
        if v < 1 << (s - 1) {
            v - (1 << s) + 1
        } else {
            v
        }
    }

    fn decode(&mut self, h: &Huffman) -> Option<u8> {
        let mut code = 0i32;
        for l in 1..=16 {
            code = code << 1 | self.bit() as i32;
            if code <= h.maxcode[l] {
                return h.values.get((h.valptr[l] + code - h.mincode[l]) as usize).copied();
            }
        }
        None
    }

    /// At a restart: the next byte boundary, past the RSTn marker
    fn restart(&mut self) {
        self.n = 0;
        while self.at + 1 < self.d.len() && !(self.d[self.at] == 0xff && (0xd0..=0xd7).contains(&self.d[self.at + 1])) {
            if self.d[self.at] == 0xff && self.d[self.at + 1] != 0 && self.d[self.at + 1] != 0xff {
                return;
            }
            self.at += 1;
        }
        if self.at + 1 < self.d.len() {
            self.at += 2;
        }
    }
}

fn be16(d: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes([*d.get(at)?, *d.get(at + 1)?]) as usize)
}

pub fn decode(d: &[u8]) -> Option<Image> {
    let mut q = [[1i32; 64]; 4];
    let mut dc_tables: [Huffman; 4] = Default::default();
    let mut ac_tables: [Huffman; 4] = Default::default();
    let mut comps: Vec<Component> = Vec::new();
    let (mut w, mut h, mut progressive) = (0u32, 0u32, false);
    let (mut hmax, mut vmax, mut mcus_x, mut mcus_y) = (1u32, 1u32, 0u32, 0u32);
    let mut restart = 0usize;
    let mut adobe: Option<u8> = None;
    let mut eobrun;
    let mut at = 2;
    loop {
        // the next marker
        while at < d.len() && d[at] != 0xff {
            at += 1;
        }
        while at < d.len() && d[at] == 0xff {
            at += 1;
        }
        let m = *d.get(at)?;
        at += 1;
        if m == 0xd9 {
            break;
        }
        if (0xd0..=0xd7).contains(&m) || m == 0x01 || m == 0 {
            continue;
        }
        let len = be16(d, at)?;
        let seg = d.get(at + 2..at + len)?;
        let next = at + len;
        match m {
            0xdb => {
                let mut p = 0;
                while p < seg.len() {
                    let (pq, tq) = (seg[p] >> 4, (seg[p] & 3) as usize);
                    p += 1;
                    for k in 0..64 {
                        let v = if pq == 0 { *seg.get(p + k)? as i32 } else { be16(seg, p + k * 2)? as i32 };
                        q[tq][ZIGZAG[k] as usize] = v;
                    }
                    p += if pq == 0 { 64 } else { 128 };
                }
            }
            0xc4 => {
                let mut p = 0;
                while p + 17 <= seg.len() {
                    let (class, th) = (seg[p] >> 4, (seg[p] & 3) as usize);
                    let counts = &seg[p + 1..p + 17];
                    let n: usize = counts.iter().map(|&c| c as usize).sum();
                    let values = seg.get(p + 17..p + 17 + n)?;
                    let t = Huffman::new(counts, values);
                    if class == 0 {
                        dc_tables[th] = t;
                    } else {
                        ac_tables[th] = t;
                    }
                    p += 17 + n;
                }
            }
            0xdd => restart = be16(seg, 0)?,
            0xee if seg.len() >= 12 && seg.starts_with(b"Adobe") => adobe = Some(seg[11]),
            0xc0 | 0xc1 | 0xc2 => {
                progressive = m == 0xc2;
                if seg[0] != 8 {
                    return None;
                }
                h = be16(seg, 1)? as u32;
                w = be16(seg, 3)? as u32;
                let n = *seg.get(5)? as usize;
                if !size_ok(w, h) || !matches!(n, 1 | 3 | 4) {
                    return None;
                }
                for i in 0..n {
                    let c = seg.get(6 + i * 3..9 + i * 3)?;
                    let (ch, cv) = ((c[1] >> 4) as u32, (c[1] & 15) as u32);
                    if !(1..=4).contains(&ch) || !(1..=4).contains(&cv) {
                        return None;
                    }
                    comps.push(Component { id: c[0], h: ch, v: cv, tq: (c[2] & 3) as usize, ..Default::default() });
                }
                hmax = comps.iter().map(|c| c.h).max()?;
                vmax = comps.iter().map(|c| c.v).max()?;
                mcus_x = w.div_ceil(8 * hmax);
                mcus_y = h.div_ceil(8 * vmax);
                for c in &mut comps {
                    c.bw = mcus_x * c.h;
                    c.bh = mcus_y * c.v;
                    c.coef = vec![0; (c.bw * c.bh) as usize * 64];
                }
            }
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return None,
            0xda => {
                if comps.is_empty() {
                    return None;
                }
                let n = *seg.first()? as usize;
                let mut sc = Vec::new();
                for i in 0..n {
                    let (id, t) = (*seg.get(1 + i * 2)?, *seg.get(2 + i * 2)?);
                    let ci = comps.iter().position(|c| c.id == id)?;
                    comps[ci].dc = (t >> 4 & 3) as usize;
                    comps[ci].ac = (t & 3) as usize;
                    sc.push(ci);
                }
                let p = 1 + n * 2;
                let (ss, se, ah, al) = (*seg.get(p)? as usize, (*seg.get(p + 1)? as usize).min(63), seg.get(p + 2)? >> 4, seg.get(p + 2)? & 15);
                let mut bits = Bits { d, at: next, acc: 0, n: 0 };
                for c in &mut comps {
                    c.pred = 0;
                }
                eobrun = 0;
                // the blocks of the scan in order: whole MCUs, or one component's own blocks
                let units: Vec<Vec<(usize, u32, u32)>> = if sc.len() == 1 {
                    let c = &comps[sc[0]];
                    let (cw, chh) = ((w * c.h).div_ceil(hmax).div_ceil(8), (h * c.v).div_ceil(vmax).div_ceil(8));
                    let c0 = sc[0];
                    (0..chh).flat_map(|y| (0..cw).map(move |x| vec![(c0, x, y)])).collect()
                } else {
                    (0..mcus_y)
                        .flat_map(|my| (0..mcus_x).map(move |mx| (mx, my)))
                        .map(|(mx, my)| {
                            sc.iter().flat_map(|&ci| {
                                let c = &comps[ci];
                                (0..c.v).flat_map(move |v| (0..c.h).map(move |u| (ci, mx * c.h + u, my * c.v + v)))
                            })
                            .collect()
                        })
                        .collect()
                };
                for (i, unit) in units.iter().enumerate() {
                    if restart > 0 && i > 0 && i % restart == 0 {
                        bits.restart();
                        for c in &mut comps {
                            c.pred = 0;
                        }
                        eobrun = 0;
                    }
                    for &(ci, bx, by) in unit {
                        let c = &mut comps[ci];
                        let base = ((by * c.bw + bx) * 64) as usize;
                        let blk = &mut c.coef[base..base + 64];
                        if !progressive {
                            let s = bits.decode(&dc_tables[c.dc])? as u32;
                            c.pred += bits.extend(s);
                            blk[0] = c.pred;
                            let mut k = 1;
                            while k < 64 {
                                let rs = bits.decode(&ac_tables[c.ac])?;
                                let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
                                if s == 0 {
                                    if r != 15 {
                                        break;
                                    }
                                    k += 16;
                                    continue;
                                }
                                k += r;
                                if k > 63 {
                                    break;
                                }
                                blk[ZIGZAG[k] as usize] = bits.extend(s);
                                k += 1;
                            }
                        } else if ss == 0 {
                            if ah == 0 {
                                let s = bits.decode(&dc_tables[c.dc])? as u32;
                                c.pred += bits.extend(s);
                                blk[0] = c.pred << al;
                            } else if bits.bit() != 0 {
                                blk[0] |= 1 << al;
                            }
                        } else if ah == 0 {
                            if eobrun > 0 {
                                eobrun -= 1;
                                continue;
                            }
                            let mut k = ss;
                            while k <= se {
                                let rs = bits.decode(&ac_tables[c.ac])?;
                                let (r, s) = ((rs >> 4) as u32, (rs & 15) as u32);
                                if s == 0 {
                                    if r < 15 {
                                        eobrun = (1 << r) - 1;
                                        if r > 0 {
                                            eobrun += bits.bits(r);
                                        }
                                        break;
                                    }
                                    k += 16;
                                    continue;
                                }
                                k += r as usize;
                                if k > 63 {
                                    break;
                                }
                                blk[ZIGZAG[k] as usize] = bits.extend(s) << al;
                                k += 1;
                            }
                        } else {
                            refine_ac(&mut bits, &ac_tables[c.ac], blk, ss, se, al, &mut eobrun)?;
                        }
                    }
                }
                at = bits.at;
                continue;
            }
            _ => {}
        }
        at = next;
    }
    if comps.is_empty() {
        return None;
    }
    // to pixels, each component a plane
    let planes: Vec<Vec<u8>> = comps
        .iter()
        .map(|c| {
            let pw = (c.bw * 8) as usize;
            let mut plane = vec![0u8; pw * (c.bh * 8) as usize];
            for by in 0..c.bh {
                for bx in 0..c.bw {
                    let base = ((by * c.bw + bx) * 64) as usize;
                    let mut blk = [0i64; 64];
                    for k in 0..64 {
                        blk[k] = (c.coef[base + k] * q[c.tq][k]).clamp(-32768, 32767) as i64;
                    }
                    idct(&blk, &mut plane[(by * 8) as usize * pw + (bx * 8) as usize..], pw);
                }
            }
            plane
        })
        .collect();
    // each component at full size: libjpeg's "fancy" upsampling for 2:1 across (h2v1) and 2:1 both ways (h2v2),
    // else the nearest sample
    let full: Vec<Vec<u8>> = comps
        .iter()
        .zip(planes.iter())
        .map(|(c, plane)| upsample(plane, (c.bw * 8) as usize, (w * c.h).div_ceil(hmax) as usize, (h * c.v).div_ceil(vmax) as usize, hmax / c.h, vmax / c.v, w as usize, h as usize))
        .collect();
    let rgb = comps.len() == 3 && (adobe == Some(0) || (adobe.is_none() && comps[0].id == b'R' && comps[1].id == b'G' && comps[2].id == b'B'));
    let mut img = Image::new(w, h, comps.len() == 1);
    for y in 0..h {
        for x in 0..w {
            let s = |i: usize| full[i][(y * w + x) as usize] as i32;
            img.px[(y * w + x) as usize] = match comps.len() {
                1 => s(0) as u32 | 0xff00_0000,
                3 if rgb => pack(s(0), s(1), s(2)),
                3 => {
                    let (r, g, b) = ycc(s(0), s(1), s(2));
                    pack(r, g, b)
                }
                _ => {
                    let (c, m, yy) = if adobe == Some(2) { ycc(s(0), s(1), s(2)) } else { (s(0), s(1), s(2)) };
                    let k = s(3);
                    pack(c * k / 255, m * k / 255, yy * k / 255)
                }
            };
        }
    }
    Some(img)
}

fn pack(r: i32, g: i32, b: i32) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16 | 0xff00_0000
}

/// A plane (`dw` x `dh` samples that count, `stride` apart) to `w` x `h`, `fx` x `fy` pixels a sample
#[allow(clippy::too_many_arguments)]
fn upsample(plane: &[u8], stride: usize, dw: usize, dh: usize, fx: u32, fy: u32, w: usize, h: usize) -> Vec<u8> {
    let s = |x: usize, y: usize| plane[y.min(dh - 1) * stride + x.min(dw - 1)] as i32;
    let mut out = vec![0u8; w * h];
    match (fx, fy) {
        (2, 1) if dw >= 2 => {
            for y in 0..h {
                for x in 0..w {
                    let i = x / 2;
                    out[y * w + x] = if x % 2 == 0 {
                        if i == 0 { s(0, y) } else { (s(i, y) * 3 + s(i - 1, y) + 1) >> 2 }
                    } else if i + 1 >= dw {
                        s(i, y)
                    } else {
                        (s(i, y) * 3 + s(i + 1, y) + 2) >> 2
                    } as u8;
                }
            }
        }
        (2, 2) if dw >= 2 => {
            for y in 0..h {
                let (i, far) = (y / 2, if y % 2 == 0 { (y / 2).saturating_sub(1) } else { y / 2 + 1 });
                let col = |x: usize| s(x, i) * 3 + s(x, far);
                for x in 0..w {
                    let j = x / 2;
                    out[y * w + x] = if x % 2 == 0 {
                        if j == 0 { (col(0) * 4 + 8) >> 4 } else { (col(j) * 3 + col(j - 1) + 8) >> 4 }
                    } else if j + 1 >= dw {
                        (col(j) * 4 + 7) >> 4
                    } else {
                        (col(j) * 3 + col(j + 1) + 7) >> 4
                    } as u8;
                }
            }
        }
        _ => {
            for y in 0..h {
                for x in 0..w {
                    out[y * w + x] = s(x / fx as usize, y / fy as usize) as u8;
                }
            }
        }
    }
    out
}

/// YCbCr to RGB (16.16)
fn ycc(y: i32, cb: i32, cr: i32) -> (i32, i32, i32) {
    let (cb, cr) = (cb - 128, cr - 128);
    let r = y + ((91881 * cr + 32768) >> 16);
    let g = y - ((22554 * cb + 46802 * cr - 32768) >> 16);
    let b = y + ((116130 * cb + 32768) >> 16);
    (r.clamp(0, 255), g.clamp(0, 255), b.clamp(0, 255))
}

/// A progressive scan's later bits of AC coefficients (libjpeg's decode_mcu_AC_refine)
fn refine_ac(bits: &mut Bits, t: &Huffman, blk: &mut [i32], ss: usize, se: usize, al: u8, eobrun: &mut u32) -> Option<()> {
    let (p1, m1) = (1i32 << al, -1i32 << al);
    let mut k = ss;
    let refine = |bits: &mut Bits, c: &mut i32| {
        if bits.bit() != 0 && *c & p1 == 0 {
            *c += if *c >= 0 { p1 } else { m1 };
        }
    };
    if *eobrun == 0 {
        while k <= se {
            let rs = bits.decode(t)?;
            let (mut r, s) = ((rs >> 4) as i32, rs & 15);
            let mut val = 0;
            if s != 0 {
                val = if bits.bit() != 0 { p1 } else { m1 };
            } else if r != 15 {
                *eobrun = 1 << r;
                if r > 0 {
                    *eobrun += bits.bits(r as u32);
                }
                break;
            }
            while k <= se {
                let c = &mut blk[ZIGZAG[k] as usize];
                if *c != 0 {
                    refine(bits, c);
                } else {
                    r -= 1;
                    if r < 0 {
                        break;
                    }
                }
                k += 1;
            }
            if val != 0 && k <= 63 {
                blk[ZIGZAG[k] as usize] = val;
            }
            k += 1;
        }
    }
    if *eobrun > 0 {
        while k <= se {
            let c = &mut blk[ZIGZAG[k] as usize];
            if *c != 0 {
                refine(bits, c);
            }
            k += 1;
        }
        *eobrun -= 1;
    }
    Some(())
}

/// stb_image's integer IDCT (after jidctint): 8x8 coefficients to 8x8 samples
fn idct(blk: &[i64; 64], out: &mut [u8], stride: usize) {
    const fn f(x: f64) -> i64 {
        (x * 4096.0 + 0.5) as i64
    }
    fn pass(s: [i64; 8]) -> (i64, i64, i64, i64, i64, i64, i64, i64) {
        let p1 = (s[2] + s[6]) * f(0.5411961);
        let t2 = p1 + s[6] * f(-1.847759065);
        let t3 = p1 + s[2] * f(0.765366865);
        let t0 = (s[0] + s[4]) * 4096;
        let t1 = (s[0] - s[4]) * 4096;
        let (x0, x3, x1, x2) = (t0 + t3, t0 - t3, t1 + t2, t1 - t2);
        let (mut t0, mut t1, mut t2, mut t3) = (s[7], s[5], s[3], s[1]);
        let p3 = t0 + t2;
        let p4 = t1 + t3;
        let p1 = t0 + t3;
        let p2 = t1 + t2;
        let p5 = (p3 + p4) * f(1.175875602);
        t0 *= f(0.298631336);
        t1 *= f(2.053119869);
        t2 *= f(3.072711026);
        t3 *= f(1.501321110);
        let p1 = p5 + p1 * f(-0.899976223);
        let p2 = p5 + p2 * f(-2.562915447);
        let p3 = p3 * f(-1.961570560);
        let p4 = p4 * f(-0.390180644);
        t3 += p1 + p4;
        t2 += p2 + p3;
        t1 += p2 + p4;
        t0 += p1 + p3;
        (x0, x1, x2, x3, t0, t1, t2, t3)
    }
    let mut v = [0i64; 64];
    for i in 0..8 {
        let col = [blk[i], blk[8 + i], blk[16 + i], blk[24 + i], blk[32 + i], blk[40 + i], blk[48 + i], blk[56 + i]];
        if col[1..].iter().all(|&c| c == 0) {
            for r in 0..8 {
                v[r * 8 + i] = col[0] * 4;
            }
            continue;
        }
        let (x0, x1, x2, x3, t0, t1, t2, t3) = pass(col);
        let (x0, x1, x2, x3) = (x0 + 512, x1 + 512, x2 + 512, x3 + 512);
        let o = [(x0 + t3) >> 10, (x1 + t2) >> 10, (x2 + t1) >> 10, (x3 + t0) >> 10, (x3 - t0) >> 10, (x2 - t1) >> 10, (x1 - t2) >> 10, (x0 - t3) >> 10];
        for r in 0..8 {
            v[r * 8 + i] = o[r];
        }
    }
    for r in 0..8 {
        let row = [v[r * 8], v[r * 8 + 1], v[r * 8 + 2], v[r * 8 + 3], v[r * 8 + 4], v[r * 8 + 5], v[r * 8 + 6], v[r * 8 + 7]];
        let (x0, x1, x2, x3, t0, t1, t2, t3) = pass(row);
        let add = 65536 + (128 << 17);
        let (x0, x1, x2, x3) = (x0 + add, x1 + add, x2 + add, x3 + add);
        let o = [(x0 + t3) >> 17, (x1 + t2) >> 17, (x2 + t1) >> 17, (x3 + t0) >> 17, (x3 - t0) >> 17, (x2 - t1) >> 17, (x1 - t2) >> 17, (x0 - t3) >> 17];
        for c in 0..8 {
            out[r * stride + c] = o[c].clamp(0, 255) as u8;
        }
    }
}
