//! WebP lossy (a VP8 key frame, RFC 6386), decoded as libwebp does (its mode order, which its tables follow):
//! integer only, with libwebp's "fancy" chroma upsampling, so the pixels are libwebp's

use super::tables::{AC_TABLE, BMODE_PROBS, COEFF_PROBS, COEFF_UPDATE_PROBS, DC_TABLE};

const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
const BANDS: [usize; 17] = [0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0];
const CAT3: &[u32] = &[173, 148, 140];
const CAT4: &[u32] = &[176, 155, 140, 135];
const CAT5: &[u32] = &[180, 157, 141, 134, 130];
const CAT6: &[u32] = &[254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129];

// the 4x4 modes in libwebp's order, and the 16x16 ones as their 4x4 equals
const B_DC: u8 = 0;
const B_TM: u8 = 1;
const B_VE: u8 = 2;
const B_HE: u8 = 3;
const B_RD: u8 = 4;
const B_VR: u8 = 5;
const B_LD: u8 = 6;
const B_VL: u8 = 7;
const B_HD: u8 = 8;
const B_HU: u8 = 9;

struct Bool<'a> {
    d: &'a [u8],
    at: usize,
    value: u32,
    range: u32,
    count: u32,
}

impl<'a> Bool<'a> {
    fn new(d: &'a [u8]) -> Self {
        let b = |i: usize| d.get(i).copied().unwrap_or(0) as u32;
        Bool { d, at: 2, value: b(0) << 8 | b(1), range: 255, count: 0 }
    }

    fn get(&mut self, prob: u32) -> u32 {
        let split = 1 + (((self.range - 1) * prob) >> 8);
        let big = split << 8;
        let bit = if self.value >= big {
            self.range -= split;
            self.value -= big;
            1
        } else {
            self.range = split;
            0
        };
        while self.range < 128 {
            self.value <<= 1;
            self.range <<= 1;
            self.count += 1;
            if self.count == 8 {
                self.count = 0;
                self.value |= self.d.get(self.at).copied().unwrap_or(0) as u32;
                self.at += 1;
            }
        }
        bit
    }

    fn literal(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.get(128))
    }

    fn signed(&mut self, n: u32) -> i32 {
        let v = self.literal(n) as i32;
        if self.get(128) == 1 {
            -v
        } else {
            v
        }
    }

    fn maybe_signed(&mut self, n: u32) -> i32 {
        if self.get(128) == 1 {
            self.signed(n)
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Quant {
    y1: [i32; 2],
    y2: [i32; 2],
    uv: [i32; 2],
}

#[derive(Clone, Copy, Default)]
struct Filter {
    limit: i32,
    ilevel: i32,
    hev: i32,
    inner: bool,
}

/// A "VP8 " chunk to its size and RGB pixels (r | g << 8 | b << 16, opaque)
pub fn decode(d: &[u8]) -> Option<(u32, u32, Vec<u32>)> {
    if d.len() < 10 {
        return None;
    }
    let tag = d[0] as u32 | (d[1] as u32) << 8 | (d[2] as u32) << 16;
    if tag & 1 != 0 || d[3..6] != [0x9d, 0x01, 0x2a] {
        return None;
    }
    let first_size = (tag >> 5) as usize;
    let w = (u16::from_le_bytes([d[6], d[7]]) & 0x3fff) as u32;
    let h = (u16::from_le_bytes([d[8], d[9]]) & 0x3fff) as u32;
    if !super::size_ok(w, h) || 10 + first_size > d.len() {
        return None;
    }
    let mut br = Bool::new(&d[10..10 + first_size]);
    br.get(128); // colour space
    br.get(128); // clamping
    // segments
    let (mut seg_on, mut seg_map, mut seg_abs) = (false, false, false);
    let (mut seg_q, mut seg_lf, mut seg_probs) = ([0i32; 4], [0i32; 4], [255u32; 3]);
    if br.get(128) == 1 {
        seg_on = true;
        seg_map = br.get(128) == 1;
        if br.get(128) == 1 {
            seg_abs = br.get(128) == 1;
            for q in seg_q.iter_mut() {
                *q = br.maybe_signed(7);
            }
            for l in seg_lf.iter_mut() {
                *l = br.maybe_signed(6);
            }
        }
        if seg_map {
            for p in seg_probs.iter_mut() {
                *p = if br.get(128) == 1 { br.literal(8) } else { 255 };
            }
        }
    }
    let simple = br.get(128) == 1;
    let level = br.literal(6) as i32;
    let sharpness = br.literal(3) as i32;
    let (mut use_lf_delta, mut ref_delta, mut mode_delta) = (false, 0i32, 0i32);
    if br.get(128) == 1 {
        use_lf_delta = true;
        if br.get(128) == 1 {
            for i in 0..4 {
                if br.get(128) == 1 {
                    let v = br.signed(6);
                    if i == 0 {
                        ref_delta = v;
                    }
                }
            }
            for i in 0..4 {
                if br.get(128) == 1 {
                    let v = br.signed(6);
                    if i == 0 {
                        mode_delta = v;
                    }
                }
            }
        }
    }
    let parts_n = 1usize << br.literal(2);
    // quantizers
    let base_q = br.literal(7) as i32;
    let dq = [br.maybe_signed(4), br.maybe_signed(4), br.maybe_signed(4), br.maybe_signed(4), br.maybe_signed(4)];
    let clip = |v: i32, m: i32| v.clamp(0, m) as usize;
    let mut quant = [Quant::default(); 4];
    for (s, q) in quant.iter_mut().enumerate() {
        let qi = if seg_on { seg_q[s] + if seg_abs { 0 } else { base_q } } else { base_q };
        q.y1 = [DC_TABLE[clip(qi + dq[0], 127)] as i32, AC_TABLE[clip(qi, 127)] as i32];
        q.y2 = [DC_TABLE[clip(qi + dq[1], 127)] as i32 * 2, ((AC_TABLE[clip(qi + dq[2], 127)] as i32 * 101581) >> 16).max(8)];
        q.uv = [DC_TABLE[clip(qi + dq[3], 117)] as i32, AC_TABLE[clip(qi + dq[4], 127)] as i32];
    }
    br.get(128); // refresh entropy probabilities
    let mut probs = COEFF_PROBS;
    for i in 0..probs.len() {
        if br.get(COEFF_UPDATE_PROBS[i] as u32) == 1 {
            probs[i] = br.literal(8) as u8;
        }
    }
    let skip_prob = if br.get(128) == 1 { Some(br.literal(8)) } else { None };
    // the filter of each segment and kind of block
    let mut filters = [[Filter::default(); 2]; 4];
    for s in 0..4 {
        for i4 in 0..2 {
            let mut l = if seg_on { seg_lf[s] + if seg_abs { 0 } else { level } } else { level };
            if use_lf_delta {
                l += ref_delta;
                if i4 == 1 {
                    l += mode_delta;
                }
            }
            let l = l.clamp(0, 63);
            let f = &mut filters[s][i4];
            f.inner = i4 == 1;
            if l > 0 {
                let mut il = l;
                if sharpness > 0 {
                    il >>= if sharpness > 4 { 2 } else { 1 };
                    il = il.min(9 - sharpness);
                }
                f.ilevel = il.max(1);
                f.limit = 2 * l + f.ilevel;
                f.hev = if l >= 40 { 2 } else if l >= 15 { 1 } else { 0 };
            }
        }
    }
    // the token partitions
    let mut at = 10 + first_size;
    let sizes_at = at;
    at += 3 * (parts_n - 1);
    let mut parts = Vec::new();
    for p in 0..parts_n {
        let size = if p + 1 < parts_n {
            let s = d.get(sizes_at + p * 3..sizes_at + p * 3 + 3)?;
            s[0] as usize | (s[1] as usize) << 8 | (s[2] as usize) << 16
        } else {
            d.len().saturating_sub(at)
        };
        let end = (at + size).min(d.len());
        parts.push(Bool::new(d.get(at.min(d.len())..end).unwrap_or(&[])));
        at = end;
    }
    let (mbw, mbh) = (w.div_ceil(16) as usize, h.div_ceil(16) as usize);
    let (yw, cw) = (mbw * 16, mbw * 8);
    let mut yp = vec![0u8; yw * mbh * 16];
    let mut up = vec![0u8; cw * mbh * 8];
    let mut vp = vec![0u8; cw * mbh * 8];
    let mut mb_filter = vec![Filter::default(); mbw * mbh];
    // contexts: the modes of the 4x4 blocks above (per column of blocks), non-zero flags above and to the left
    let mut top_modes = vec![B_DC; mbw * 4];
    let mut top_nz = vec![[0u8; 9]; mbw];
    for my in 0..mbh {
        let mut left_modes = [B_DC; 4];
        let mut left_nz = [0u8; 9];
        for mx in 0..mbw {
            let seg = if seg_map {
                if br.get(seg_probs[0]) == 1 { 2 + br.get(seg_probs[2]) } else { br.get(seg_probs[1]) }
            } else {
                0
            } as usize;
            let skip = skip_prob.is_some_and(|p| br.get(p) == 1);
            let i4 = br.get(145) == 0;
            let mut modes = [B_DC; 16];
            let mut ymode = B_DC;
            if !i4 {
                ymode = if br.get(156) == 1 { if br.get(128) == 1 { B_TM } else { B_HE } } else if br.get(163) == 1 { B_VE } else { B_DC };
                modes = [ymode; 16];
                top_modes[mx * 4..mx * 4 + 4].fill(ymode);
                left_modes = [ymode; 4];
            } else {
                for by in 0..4 {
                    for bx in 0..4 {
                        let (t, l) = (top_modes[mx * 4 + bx] as usize, left_modes[by] as usize);
                        let p = &BMODE_PROBS[(t * 10 + l) * 9..(t * 10 + l) * 9 + 9];
                        let g = |br: &mut Bool, i: usize| br.get(p[i] as u32) == 1;
                        let m = if !g(&mut br, 0) {
                            B_DC
                        } else if !g(&mut br, 1) {
                            B_TM
                        } else if !g(&mut br, 2) {
                            B_VE
                        } else if !g(&mut br, 3) {
                            if !g(&mut br, 4) { B_HE } else if !g(&mut br, 5) { B_RD } else { B_VR }
                        } else if !g(&mut br, 6) {
                            B_LD
                        } else if !g(&mut br, 7) {
                            B_VL
                        } else if !g(&mut br, 8) {
                            B_HD
                        } else {
                            B_HU
                        };
                        modes[by * 4 + bx] = m;
                        top_modes[mx * 4 + bx] = m;
                        left_modes[by] = m;
                    }
                }
            }
            let uvmode = if br.get(142) == 0 { B_DC } else if br.get(114) == 0 { B_VE } else if br.get(183) == 0 { B_HE } else { B_TM };
            // the coefficients
            let mut coeffs = [[0i32; 16]; 25];
            let q = quant[seg];
            let mut any = false;
            if !skip {
                let tb = &mut parts[my & (parts_n - 1)];
                let first;
                let ytype;
                if !i4 {
                    let ctx = (top_nz[mx][8] + left_nz[8]) as usize;
                    let mut dc = [0i32; 16];
                    let nz = coeffs_of(tb, &probs, 1, ctx, q.y2, 0, &mut dc);
                    let f = (nz > 0) as u8;
                    top_nz[mx][8] = f;
                    left_nz[8] = f;
                    let out = wht(&dc);
                    for (i, c) in coeffs.iter_mut().take(16).enumerate() {
                        c[0] = out[i];
                    }
                    first = 1;
                    ytype = 0;
                } else {
                    first = 0;
                    ytype = 3;
                }
                for by in 0..4 {
                    for bx in 0..4 {
                        let ctx = (top_nz[mx][bx] + left_nz[by]) as usize;
                        let nz = coeffs_of(tb, &probs, ytype, ctx, q.y1, first, &mut coeffs[by * 4 + bx]);
                        let f = (nz > first) as u8;
                        top_nz[mx][bx] = f;
                        left_nz[by] = f;
                    }
                }
                for c in 0..2 {
                    for by in 0..2 {
                        for bx in 0..2 {
                            let (ti, li) = (4 + c * 2 + bx, 4 + c * 2 + by);
                            let ctx = (top_nz[mx][ti] + left_nz[li]) as usize;
                            let nz = coeffs_of(tb, &probs, 2, ctx, q.uv, 0, &mut coeffs[16 + c * 4 + by * 2 + bx]);
                            let f = (nz > 0) as u8;
                            top_nz[mx][ti] = f;
                            left_nz[li] = f;
                        }
                    }
                }
                any = coeffs.iter().any(|b| b.iter().any(|&v| v != 0));
            } else {
                top_nz[mx][..8].fill(0);
                left_nz[..8].fill(0);
                if !i4 {
                    top_nz[mx][8] = 0;
                    left_nz[8] = 0;
                }
            }
            let mut f = filters[seg][i4 as usize];
            f.inner |= any;
            mb_filter[my * mbw + mx] = f;
            // prediction and the residuals
            let (x0, y0) = (mx * 16, my * 16);
            if i4 {
                for by in 0..4 {
                    for bx in 0..4 {
                        let (px, py) = (x0 + bx * 4, y0 + by * 4);
                        let mut top = [127u8; 8];
                        let mut left = [129u8; 4];
                        let mut tl = if py == 0 { 127 } else if px == 0 { 129 } else { yp[(py - 1) * yw + px - 1] };
                        if py > 0 {
                            for i in 0..4 {
                                top[i] = yp[(py - 1) * yw + px + i];
                            }
                            // above right: within the block row, or from the block above to the right
                            for i in 0..4 {
                                top[4 + i] = if bx < 3 {
                                    yp[(py - 1) * yw + px + 4 + i]
                                } else if my == 0 {
                                    127
                                } else if mx + 1 < mbw {
                                    yp[(y0 - 1) * yw + x0 + 16 + i]
                                } else {
                                    yp[(y0 - 1) * yw + x0 + 15]
                                };
                            }
                        }
                        if px > 0 {
                            for i in 0..4 {
                                left[i] = yp[(py + i) * yw + px - 1];
                            }
                        }
                        if py == 0 && px > 0 {
                            tl = 127;
                        }
                        let mut blk = [0u8; 16];
                        predict4(modes[by * 4 + bx], &top, &left, tl, &mut blk);
                        idct_add(&coeffs[by * 4 + bx], &mut blk);
                        for r in 0..4 {
                            yp[(py + r) * yw + px..(py + r) * yw + px + 4].copy_from_slice(&blk[r * 4..r * 4 + 4]);
                        }
                    }
                }
            } else {
                predict_big(&mut yp, yw, x0, y0, 16, ymode);
                for b in 0..16 {
                    add_block(&mut yp, yw, x0 + (b % 4) * 4, y0 + (b / 4) * 4, &coeffs[b]);
                }
            }
            for (c, plane) in [&mut up, &mut vp].into_iter().enumerate() {
                predict_big(plane, cw, mx * 8, my * 8, 8, uvmode);
                for b in 0..4 {
                    add_block(plane, cw, mx * 8 + (b % 2) * 4, my * 8 + (b / 2) * 4, &coeffs[16 + c * 4 + b]);
                }
            }
        }
    }
    if level > 0 {
        for my in 0..mbh {
            for mx in 0..mbw {
                let f = mb_filter[my * mbw + mx];
                if f.limit == 0 {
                    continue;
                }
                filter_mb(&mut yp, &mut up, &mut vp, yw, cw, mx, my, f, simple);
            }
        }
    }
    let (uf, vf) = (fancy(&up, cw, w as usize, h as usize), fancy(&vp, cw, w as usize, h as usize));
    let mut out = vec![0u32; (w * h) as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let at = y * w as usize + x;
            let (yy, u, v) = (yp[y * yw + x] as i32, uf[at] as i32, vf[at] as i32);
            let hi = |a: i32, c: i32| (a * c) >> 8;
            let c8 = |v: i32| if v & !16383 == 0 { (v >> 6) as u32 } else if v < 0 { 0 } else { 255 };
            let r = c8(hi(yy, 19077) + hi(v, 26149) - 14234);
            let g = c8(hi(yy, 19077) - hi(u, 6419) - hi(v, 13320) + 8708);
            let b = c8(hi(yy, 19077) + hi(u, 33050) - 17685);
            out[at] = r | g << 8 | b << 16 | 0xff00_0000;
        }
    }
    Some((w, h, out))
}

/// A chroma plane at full size, as libwebp's "fancy" upsampler makes it (UpsampleRgbLinePair): each pixel from its
/// four nearest samples, 9:3:3:1 in two roundings; the first and (even width) last column 3:1 down only
fn fancy(plane: &[u8], stride: usize, w: usize, h: usize) -> Vec<u8> {
    let (uvw, uvh) = (w.div_ceil(2), h.div_ceil(2));
    let mut out = vec![0u8; w * h];
    for r in 0..h {
        // the sample rows above and below, and whether this row is nearer the upper one
        let (top, cur, upper) = if r == 0 { (0, 0, true) } else if r % 2 == 1 { ((r - 1) / 2, ((r + 1) / 2).min(uvh - 1), true) } else { (r / 2 - 1, r / 2, false) };
        let s = |row: usize, x: usize| plane[row * stride + x.min(uvw - 1)] as u32;
        let o = &mut out[r * w..r * w + w];
        let (tl, l) = (s(top, 0), s(cur, 0));
        o[0] = (if upper { (3 * tl + l + 2) >> 2 } else { (3 * l + tl + 2) >> 2 }) as u8;
        let last_pair = (w - 1) >> 1;
        for x in 1..=last_pair {
            let (tl, l, t, u) = (s(top, x - 1), s(cur, x - 1), s(top, x), s(cur, x));
            let avg = tl + t + l + u + 8;
            let d12 = (avg + 2 * (t + l)) >> 3;
            let d03 = (avg + 2 * (tl + u)) >> 3;
            let (a, b) = if upper { ((d12 + tl) >> 1, (d03 + t) >> 1) } else { ((d03 + l) >> 1, (d12 + u) >> 1) };
            o[2 * x - 1] = a as u8;
            o[2 * x] = b as u8;
        }
        if w % 2 == 0 {
            let (tl, l) = (s(top, last_pair), s(cur, last_pair));
            o[w - 1] = (if upper { (3 * tl + l + 2) >> 2 } else { (3 * l + tl + 2) >> 2 }) as u8;
        }
    }
    out
}

/// One block's coefficients (libwebp's GetCoeffs): where its last one was (16: all)
fn coeffs_of(br: &mut Bool, probs: &[u8], ty: usize, ctx: usize, dq: [i32; 2], first: usize, out: &mut [i32; 16]) -> usize {
    let p_at = |n: usize, c: usize| ((ty * 8 + BANDS[n]) * 3 + c) * 11;
    let mut n = first;
    let mut p = p_at(n, ctx);
    while n < 16 {
        if br.get(probs[p] as u32) == 0 {
            return n;
        }
        while br.get(probs[p + 1] as u32) == 0 {
            n += 1;
            if n == 16 {
                return 16;
            }
            p = p_at(n, 0);
        }
        let v;
        if br.get(probs[p + 2] as u32) == 0 {
            v = 1;
            p = p_at(n + 1, 1);
        } else {
            v = large_value(br, &probs[p..p + 11]);
            p = p_at(n + 1, 2);
        }
        let s = if br.get(128) == 1 { -(v as i32) } else { v as i32 };
        out[ZIGZAG[n]] = s * dq[(n > 0) as usize];
        n += 1;
    }
    16
}

fn large_value(br: &mut Bool, p: &[u8]) -> u32 {
    if br.get(p[3] as u32) == 0 {
        if br.get(p[4] as u32) == 0 {
            2
        } else {
            3 + br.get(p[5] as u32)
        }
    } else if br.get(p[6] as u32) == 0 {
        if br.get(p[7] as u32) == 0 {
            5 + br.get(159)
        } else {
            let v = 7 + 2 * br.get(165);
            v + br.get(145)
        }
    } else {
        let bit1 = br.get(p[8] as u32);
        let bit0 = br.get(p[9 + bit1 as usize] as u32);
        let cat = 2 * bit1 + bit0;
        let tab = [CAT3, CAT4, CAT5, CAT6][cat as usize];
        let mut v = 0;
        for &t in tab {
            v += v + br.get(t);
        }
        v + 3 + (8 << cat)
    }
}

fn wht(input: &[i32; 16]) -> [i32; 16] {
    let mut tmp = [0i32; 16];
    for i in 0..4 {
        let a0 = input[i] + input[12 + i];
        let a1 = input[4 + i] + input[8 + i];
        let a2 = input[4 + i] - input[8 + i];
        let a3 = input[i] - input[12 + i];
        tmp[i] = a0 + a1;
        tmp[8 + i] = a0 - a1;
        tmp[4 + i] = a3 + a2;
        tmp[12 + i] = a3 - a2;
    }
    let mut out = [0i32; 16];
    for i in 0..4 {
        let dc = tmp[i * 4] + 3;
        let a0 = dc + tmp[3 + i * 4];
        let a1 = tmp[1 + i * 4] + tmp[2 + i * 4];
        let a2 = tmp[1 + i * 4] - tmp[2 + i * 4];
        let a3 = dc - tmp[3 + i * 4];
        out[i * 4] = (a0 + a1) >> 3;
        out[i * 4 + 1] = (a3 + a2) >> 3;
        out[i * 4 + 2] = (a0 - a1) >> 3;
        out[i * 4 + 3] = (a3 - a2) >> 3;
    }
    out
}

/// The inverse DCT of a block added to its 4x4 prediction
fn idct_add(c: &[i32; 16], blk: &mut [u8; 16]) {
    let mul1 = |a: i32| ((a * 20091) >> 16) + a;
    let mul2 = |a: i32| (a * 35468) >> 16;
    let mut t = [0i32; 16];
    for i in 0..4 {
        let a = c[i] + c[8 + i];
        let b = c[i] - c[8 + i];
        let cc = mul2(c[4 + i]) - mul1(c[12 + i]);
        let d = mul1(c[4 + i]) + mul2(c[12 + i]);
        t[i * 4] = a + d;
        t[i * 4 + 1] = b + cc;
        t[i * 4 + 2] = b - cc;
        t[i * 4 + 3] = a - d;
    }
    for i in 0..4 {
        let dc = t[i] + 4;
        let a = dc + t[8 + i];
        let b = dc - t[8 + i];
        let cc = mul2(t[4 + i]) - mul1(t[12 + i]);
        let d = mul1(t[4 + i]) + mul2(t[12 + i]);
        for (x, v) in [a + d, b + cc, b - cc, a - d].into_iter().enumerate() {
            let at = i * 4 + x;
            blk[at] = (blk[at] as i32 + (v >> 3)).clamp(0, 255) as u8;
        }
    }
}

fn add_block(plane: &mut [u8], stride: usize, x: usize, y: usize, c: &[i32; 16]) {
    let mut blk = [0u8; 16];
    for r in 0..4 {
        blk[r * 4..r * 4 + 4].copy_from_slice(&plane[(y + r) * stride + x..(y + r) * stride + x + 4]);
    }
    idct_add(c, &mut blk);
    for r in 0..4 {
        plane[(y + r) * stride + x..(y + r) * stride + x + 4].copy_from_slice(&blk[r * 4..r * 4 + 4]);
    }
}

/// A 16x16 (luma) or 8x8 (chroma) prediction in place: DC, V, H or TM, with 127 above the picture and 129 left of it
fn predict_big(plane: &mut [u8], stride: usize, x0: usize, y0: usize, n: usize, mode: u8) {
    let top: Vec<i32> = (0..n).map(|i| if y0 == 0 { 127 } else { plane[(y0 - 1) * stride + x0 + i] as i32 }).collect();
    let left: Vec<i32> = (0..n).map(|i| if x0 == 0 { 129 } else { plane[(y0 + i) * stride + x0 - 1] as i32 }).collect();
    let tl = if y0 == 0 { 127 } else if x0 == 0 { 129 } else { plane[(y0 - 1) * stride + x0 - 1] as i32 };
    let shift = if n == 16 { 4 } else { 3 };
    for r in 0..n {
        for c in 0..n {
            let v = match mode {
                B_VE => top[c],
                B_HE => left[r],
                B_TM => (left[r] + top[c] - tl).clamp(0, 255),
                _ => match (y0 > 0, x0 > 0) {
                    (true, true) => (top.iter().sum::<i32>() + left.iter().sum::<i32>() + n as i32) >> (shift + 1),
                    (true, false) => (top.iter().sum::<i32>() + (n as i32 >> 1)) >> shift,
                    (false, true) => (left.iter().sum::<i32>() + (n as i32 >> 1)) >> shift,
                    _ => 128,
                },
            };
            plane[(y0 + r) * stride + x0 + c] = v as u8;
        }
    }
}

fn predict4(mode: u8, top: &[u8; 8], left: &[u8; 4], tl: u8, out: &mut [u8; 16]) {
    let t = |i: usize| top[i] as i32;
    let l = |i: usize| left[i] as i32;
    let x = tl as i32;
    let avg3 = |a: i32, b: i32, c: i32| ((a + 2 * b + c + 2) >> 2) as u8;
    let avg2 = |a: i32, b: i32| ((a + b + 1) >> 1) as u8;
    let mut set = |xx: usize, yy: usize, v: u8| out[yy * 4 + xx] = v;
    match mode {
        B_VE => {
            let v = [avg3(x, t(0), t(1)), avg3(t(0), t(1), t(2)), avg3(t(1), t(2), t(3)), avg3(t(2), t(3), t(4))];
            for yy in 0..4 {
                for xx in 0..4 {
                    set(xx, yy, v[xx]);
                }
            }
        }
        B_HE => {
            let v = [avg3(x, l(0), l(1)), avg3(l(0), l(1), l(2)), avg3(l(1), l(2), l(3)), avg3(l(2), l(3), l(3))];
            for yy in 0..4 {
                for xx in 0..4 {
                    set(xx, yy, v[yy]);
                }
            }
        }
        B_DC => {
            let dc = ((4 + (0..4).map(|i| t(i) + l(i)).sum::<i32>()) >> 3) as u8;
            for i in 0..16 {
                out[i] = dc;
            }
        }
        B_TM => {
            for yy in 0..4 {
                for xx in 0..4 {
                    set(xx, yy, (l(yy) + t(xx) - x).clamp(0, 255) as u8);
                }
            }
        }
        B_RD => {
            let (i, j, k, ll, a, b, c, d) = (l(0), l(1), l(2), l(3), t(0), t(1), t(2), t(3));
            set(0, 3, avg3(j, k, ll));
            let v = avg3(i, j, k);
            set(1, 3, v);
            set(0, 2, v);
            let v = avg3(x, i, j);
            set(2, 3, v);
            set(1, 2, v);
            set(0, 1, v);
            let v = avg3(a, x, i);
            set(3, 3, v);
            set(2, 2, v);
            set(1, 1, v);
            set(0, 0, v);
            let v = avg3(b, a, x);
            set(3, 2, v);
            set(2, 1, v);
            set(1, 0, v);
            let v = avg3(c, b, a);
            set(3, 1, v);
            set(2, 0, v);
            set(3, 0, avg3(d, c, b));
        }
        B_LD => {
            let (a, b, c, d, e, f, g, h) = (t(0), t(1), t(2), t(3), t(4), t(5), t(6), t(7));
            set(0, 0, avg3(a, b, c));
            let v = avg3(b, c, d);
            set(1, 0, v);
            set(0, 1, v);
            let v = avg3(c, d, e);
            set(2, 0, v);
            set(1, 1, v);
            set(0, 2, v);
            let v = avg3(d, e, f);
            set(3, 0, v);
            set(2, 1, v);
            set(1, 2, v);
            set(0, 3, v);
            let v = avg3(e, f, g);
            set(3, 1, v);
            set(2, 2, v);
            set(1, 3, v);
            let v = avg3(f, g, h);
            set(3, 2, v);
            set(2, 3, v);
            set(3, 3, avg3(g, h, h));
        }
        B_VR => {
            let (i, j, k, a, b, c, d) = (l(0), l(1), l(2), t(0), t(1), t(2), t(3));
            let v = avg2(x, a);
            set(0, 0, v);
            set(1, 2, v);
            let v = avg2(a, b);
            set(1, 0, v);
            set(2, 2, v);
            let v = avg2(b, c);
            set(2, 0, v);
            set(3, 2, v);
            set(3, 0, avg2(c, d));
            set(0, 3, avg3(k, j, i));
            set(0, 2, avg3(j, i, x));
            let v = avg3(i, x, a);
            set(0, 1, v);
            set(1, 3, v);
            let v = avg3(x, a, b);
            set(1, 1, v);
            set(2, 3, v);
            let v = avg3(a, b, c);
            set(2, 1, v);
            set(3, 3, v);
            set(3, 1, avg3(b, c, d));
        }
        B_VL => {
            let (a, b, c, d, e, f, g, h) = (t(0), t(1), t(2), t(3), t(4), t(5), t(6), t(7));
            set(0, 0, avg2(a, b));
            let v = avg2(b, c);
            set(1, 0, v);
            set(0, 2, v);
            let v = avg2(c, d);
            set(2, 0, v);
            set(1, 2, v);
            let v = avg2(d, e);
            set(3, 0, v);
            set(2, 2, v);
            set(0, 1, avg3(a, b, c));
            let v = avg3(b, c, d);
            set(1, 1, v);
            set(0, 3, v);
            let v = avg3(c, d, e);
            set(2, 1, v);
            set(1, 3, v);
            let v = avg3(d, e, f);
            set(3, 1, v);
            set(2, 3, v);
            set(3, 2, avg3(e, f, g));
            set(3, 3, avg3(f, g, h));
        }
        B_HU => {
            let (i, j, k, ll) = (l(0), l(1), l(2), l(3));
            set(0, 0, avg2(i, j));
            let v = avg2(j, k);
            set(2, 0, v);
            set(0, 1, v);
            let v = avg2(k, ll);
            set(2, 1, v);
            set(0, 2, v);
            set(1, 0, avg3(i, j, k));
            let v = avg3(j, k, ll);
            set(3, 0, v);
            set(1, 1, v);
            let v = avg3(k, ll, ll);
            set(3, 1, v);
            set(1, 2, v);
            for (xx, yy) in [(3, 2), (2, 2), (0, 3), (1, 3), (2, 3), (3, 3)] {
                set(xx, yy, ll as u8);
            }
        }
        _ => {
            // HD
            let (i, j, k, ll, a, b, c) = (l(0), l(1), l(2), l(3), t(0), t(1), t(2));
            let v = avg2(i, x);
            set(0, 0, v);
            set(2, 1, v);
            let v = avg2(j, i);
            set(0, 1, v);
            set(2, 2, v);
            let v = avg2(k, j);
            set(0, 2, v);
            set(2, 3, v);
            set(0, 3, avg2(ll, k));
            set(3, 0, avg3(a, b, c));
            set(2, 0, avg3(x, a, b));
            let v = avg3(i, x, a);
            set(1, 0, v);
            set(3, 1, v);
            let v = avg3(j, i, x);
            set(1, 1, v);
            set(3, 2, v);
            let v = avg3(k, j, i);
            set(1, 2, v);
            set(3, 3, v);
            set(1, 3, avg3(ll, k, j));
        }
    }
}

// the loop filter (libwebp's dsp/dec.c), on a plane at a pixel, `step` across the edge

fn sclip1(v: i32) -> i32 {
    v.clamp(-128, 127)
}

fn sclip2(v: i32) -> i32 {
    v.clamp(-16, 15)
}

fn clip1(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

fn px(p: &[u8], at: isize) -> i32 {
    p[at as usize] as i32
}

fn filter2(p: &mut [u8], at: isize, s: isize) {
    let (p1, p0, q0, q1) = (px(p, at - 2 * s), px(p, at - s), px(p, at), px(p, at + s));
    let a = 3 * (q0 - p0) + sclip1(p1 - q1);
    let a1 = sclip2((a + 4) >> 3);
    let a2 = sclip2((a + 3) >> 3);
    p[(at - s) as usize] = clip1(p0 + a2);
    p[at as usize] = clip1(q0 - a1);
}

fn filter4(p: &mut [u8], at: isize, s: isize) {
    let (p1, p0, q0, q1) = (px(p, at - 2 * s), px(p, at - s), px(p, at), px(p, at + s));
    let a = 3 * (q0 - p0);
    let a1 = sclip2((a + 4) >> 3);
    let a2 = sclip2((a + 3) >> 3);
    let a3 = (a1 + 1) >> 1;
    p[(at - 2 * s) as usize] = clip1(p1 + a3);
    p[(at - s) as usize] = clip1(p0 + a2);
    p[at as usize] = clip1(q0 - a1);
    p[(at + s) as usize] = clip1(q1 - a3);
}

fn filter6(p: &mut [u8], at: isize, s: isize) {
    let (p2, p1, p0, q0, q1, q2) = (px(p, at - 3 * s), px(p, at - 2 * s), px(p, at - s), px(p, at), px(p, at + s), px(p, at + 2 * s));
    let a = sclip1(3 * (q0 - p0) + sclip1(p1 - q1));
    let a1 = (27 * a + 63) >> 7;
    let a2 = (18 * a + 63) >> 7;
    let a3 = (9 * a + 63) >> 7;
    p[(at - 3 * s) as usize] = clip1(p2 + a3);
    p[(at - 2 * s) as usize] = clip1(p1 + a2);
    p[(at - s) as usize] = clip1(p0 + a1);
    p[at as usize] = clip1(q0 - a1);
    p[(at + s) as usize] = clip1(q1 - a2);
    p[(at + 2 * s) as usize] = clip1(q2 - a3);
}

fn hev(p: &[u8], at: isize, s: isize, t: i32) -> bool {
    (px(p, at - 2 * s) - px(p, at - s)).abs() > t || (px(p, at + s) - px(p, at)).abs() > t
}

fn needs(p: &[u8], at: isize, s: isize, t: i32) -> bool {
    4 * (px(p, at - s) - px(p, at)).abs() + (px(p, at - 2 * s) - px(p, at + s)).abs() <= t
}

fn needs2(p: &[u8], at: isize, s: isize, t: i32, it: i32) -> bool {
    if !needs(p, at, s, t) {
        return false;
    }
    let v = |k: isize| px(p, at + k * s);
    (v(-4) - v(-3)).abs() <= it && (v(-3) - v(-2)).abs() <= it && (v(-2) - v(-1)).abs() <= it && (v(3) - v(2)).abs() <= it && (v(2) - v(1)).abs() <= it && (v(1) - v(0)).abs() <= it
}

/// Along an edge: `n` pixels from `at`, `along` apart, filtered across with `step`
fn simple_edge(p: &mut [u8], at: isize, step: isize, along: isize, n: isize, thresh: i32) {
    let t2 = 2 * thresh + 1;
    for i in 0..n {
        let a = at + i * along;
        if needs(p, a, step, t2) {
            filter2(p, a, step);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn complex_edge(p: &mut [u8], at: isize, step: isize, along: isize, n: isize, thresh: i32, ithresh: i32, hev_t: i32, mb_edge: bool) {
    let t2 = 2 * thresh + 1;
    for i in 0..n {
        let a = at + i * along;
        if needs2(p, a, step, t2, ithresh) {
            if hev(p, a, step, hev_t) {
                filter2(p, a, step);
            } else if mb_edge {
                filter6(p, a, step);
            } else {
                filter4(p, a, step);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn filter_mb(yp: &mut [u8], up: &mut [u8], vp: &mut [u8], yw: usize, cw: usize, mx: usize, my: usize, f: Filter, simple: bool) {
    let (ys, cs) = (yw as isize, cw as isize);
    let y0 = (my * 16 * yw + mx * 16) as isize;
    let c0 = (my * 8 * cw + mx * 8) as isize;
    let (limit, il, hv) = (f.limit, f.ilevel, f.hev);
    if simple {
        if mx > 0 {
            simple_edge(yp, y0, 1, ys, 16, limit + 4);
        }
        if f.inner {
            for k in 1..4 {
                simple_edge(yp, y0 + 4 * k, 1, ys, 16, limit);
            }
        }
        if my > 0 {
            simple_edge(yp, y0, ys, 1, 16, limit + 4);
        }
        if f.inner {
            for k in 1..4 {
                simple_edge(yp, y0 + 4 * k * ys, ys, 1, 16, limit);
            }
        }
        return;
    }
    if mx > 0 {
        complex_edge(yp, y0, 1, ys, 16, limit + 4, il, hv, true);
        complex_edge(up, c0, 1, cs, 8, limit + 4, il, hv, true);
        complex_edge(vp, c0, 1, cs, 8, limit + 4, il, hv, true);
    }
    if f.inner {
        for k in 1..4 {
            complex_edge(yp, y0 + 4 * k, 1, ys, 16, limit, il, hv, false);
        }
        complex_edge(up, c0 + 4, 1, cs, 8, limit, il, hv, false);
        complex_edge(vp, c0 + 4, 1, cs, 8, limit, il, hv, false);
    }
    if my > 0 {
        complex_edge(yp, y0, ys, 1, 16, limit + 4, il, hv, true);
        complex_edge(up, c0, cs, 1, 8, limit + 4, il, hv, true);
        complex_edge(vp, c0, cs, 1, 8, limit + 4, il, hv, true);
    }
    if f.inner {
        for k in 1..4 {
            complex_edge(yp, y0 + 4 * k * ys, ys, 1, 16, limit, il, hv, false);
        }
        complex_edge(up, c0 + 4 * cs, cs, 1, 8, limit, il, hv, false);
        complex_edge(vp, c0 + 4 * cs, cs, 1, 8, limit, il, hv, false);
    }
}
