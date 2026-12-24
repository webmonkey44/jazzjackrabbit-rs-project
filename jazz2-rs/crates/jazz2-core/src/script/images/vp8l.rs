//! WebP lossless (VP8L, RFC 9649): the whole decoder, and a plain encoder (literals and copies of the pixel to the
//! left or above, one group of prefix codes)

use super::tables::CODE_TO_PLANE;

pub struct BitReader<'a> {
    d: &'a [u8],
    at: usize,
    bit: u32,
    /// read past the end
    pub eos: bool,
}

impl<'a> BitReader<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        BitReader { d, at: 0, bit: 0, eos: false }
    }

    pub fn bits(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for i in 0..n {
            let b = match self.d.get(self.at) {
                Some(&b) => (b >> self.bit) & 1,
                None => {
                    self.eos = true;
                    0
                }
            };
            v |= (b as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.at += 1;
            }
        }
        v
    }
}

/// A canonical prefix code; with one symbol it takes no bits
#[derive(Clone, Default)]
pub struct Code {
    single: Option<u16>,
    /// per length: its first code, how many codes, where its symbols start
    first: [i32; 16],
    count: [i32; 16],
    start: [i32; 16],
    symbols: Vec<u16>,
}

impl Code {
    pub fn from_lengths(lengths: &[u8]) -> Option<Code> {
        let used: Vec<usize> = (0..lengths.len()).filter(|&i| lengths[i] > 0).collect();
        if used.is_empty() {
            return None;
        }
        if used.len() == 1 {
            return Some(Code { single: Some(used[0] as u16), ..Default::default() });
        }
        let mut c = Code::default();
        let (mut code, mut space) = (0i32, 0i64);
        for l in 1..=15usize {
            let syms: Vec<u16> = (0..lengths.len()).filter(|&i| lengths[i] as usize == l).map(|i| i as u16).collect();
            space += (syms.len() as i64) << (15 - l);
            c.first[l] = code;
            c.count[l] = syms.len() as i32;
            c.start[l] = c.symbols.len() as i32;
            code = (code + syms.len() as i32) << 1;
            c.symbols.extend(syms);
        }
        // (a code that is not complete is not valid)
        (space == 1 << 15).then_some(c)
    }

    pub fn read(&self, r: &mut BitReader) -> u16 {
        if let Some(s) = self.single {
            return s;
        }
        let mut code = 0i32;
        for l in 1..=15 {
            code = code << 1 | r.bits(1) as i32;
            let k = code - self.first[l];
            if k >= 0 && k < self.count[l] {
                return self.symbols[(self.start[l] + k) as usize];
            }
        }
        r.eos = true;
        0
    }
}

const ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

fn read_code(r: &mut BitReader, alphabet: usize) -> Option<Code> {
    let mut lengths = vec![0u8; alphabet];
    if r.bits(1) == 1 {
        let n = r.bits(1) + 1;
        let first8 = r.bits(1);
        let s0 = r.bits(1 + 7 * first8) as usize;
        *lengths.get_mut(s0)? = 1;
        if n == 2 {
            let s1 = r.bits(8) as usize;
            *lengths.get_mut(s1)? = 1;
        }
        return Code::from_lengths(&lengths);
    }
    let mut cl = [0u8; 19];
    let n = 4 + r.bits(4) as usize;
    for &o in ORDER.iter().take(n) {
        cl[o] = r.bits(3) as u8;
    }
    let clc = Code::from_lengths(&cl)?;
    let mut max = alphabet;
    if r.bits(1) == 1 {
        let nbits = 2 + 2 * r.bits(3);
        max = 2 + r.bits(nbits) as usize;
        if max > alphabet {
            return None;
        }
    }
    let (mut s, mut prev) = (0usize, 8u8);
    while s < alphabet {
        if max == 0 {
            break;
        }
        max -= 1;
        let c = clc.read(r);
        if r.eos {
            return None;
        }
        match c {
            0..=15 => {
                lengths[s] = c as u8;
                s += 1;
                if c != 0 {
                    prev = c as u8;
                }
            }
            _ => {
                let (extra, base, v) = match c {
                    16 => (2, 3, prev),
                    17 => (3, 3, 0),
                    _ => (7, 11, 0),
                };
                let n = base + r.bits(extra) as usize;
                if s + n > alphabet {
                    return None;
                }
                lengths[s..s + n].fill(v);
                s += n;
            }
        }
    }
    Code::from_lengths(&lengths)
}

struct Group {
    codes: [Code; 5],
}

fn prefix_value(prefix: u32, r: &mut BitReader) -> u32 {
    if prefix < 4 {
        return prefix + 1;
    }
    let extra = (prefix - 2) >> 1;
    let offset = (2 + (prefix & 1)) << extra;
    offset + r.bits(extra) + 1
}

fn add(a: u32, b: u32) -> u32 {
    let ag = (a & 0xff00ff00).wrapping_add(b & 0xff00ff00) & 0xff00ff00;
    let rb = (a & 0x00ff00ff).wrapping_add(b & 0x00ff00ff) & 0x00ff00ff;
    ag | rb
}

fn avg(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xfefefefe) >> 1).wrapping_add(a & b)
}

fn ch(p: u32, s: u32) -> i32 {
    ((p >> s) & 255) as i32
}

fn predict(mode: u32, l: u32, t: u32, tr: u32, tl: u32) -> u32 {
    match mode {
        0 => 0xff000000,
        1 => l,
        2 => t,
        3 => tr,
        4 => tl,
        5 => avg(avg(l, tr), t),
        6 => avg(l, tl),
        7 => avg(l, t),
        8 => avg(tl, t),
        9 => avg(t, tr),
        10 => avg(avg(l, tl), avg(t, tr)),
        11 => {
            let (mut pl, mut pt) = (0, 0);
            for s in [24, 16, 8, 0] {
                let p = ch(l, s) + ch(t, s) - ch(tl, s);
                pl += (p - ch(l, s)).abs();
                pt += (p - ch(t, s)).abs();
            }
            if pl < pt {
                l
            } else {
                t
            }
        }
        12 => [24, 16, 8, 0].iter().fold(0, |v, &s| v | ((ch(l, s) + ch(t, s) - ch(tl, s)).clamp(0, 255) as u32) << s),
        13 => {
            let a = avg(l, t);
            [24, 16, 8, 0].iter().fold(0, |v, &s| v | ((ch(a, s) + (ch(a, s) - ch(tl, s)) / 2).clamp(0, 255) as u32) << s)
        }
        _ => 0xff000000,
    }
}

enum Transform {
    Predictor(u32, u32, Vec<u32>),
    Color(u32, u32, Vec<u32>),
    SubtractGreen,
    /// the colours, the bits of an index's packing and the width before it
    Indexing(Vec<u32>, u32, u32),
}

/// A VP8L picture (after the five header bytes, or an ALPH stream with its size given): ARGB pixels
pub fn decode_stream(d: &[u8], w: u32, h: u32) -> Option<Vec<u32>> {
    let mut r = BitReader::new(d);
    decode_image(&mut r, w, h, true)
}

/// A "VP8L" chunk: the size from its header, and the pixels
pub fn decode(d: &[u8]) -> Option<(u32, u32, bool, Vec<u32>)> {
    if d.len() < 5 || d[0] != 0x2f {
        return None;
    }
    let mut r = BitReader::new(&d[1..]);
    let w = r.bits(14) + 1;
    let h = r.bits(14) + 1;
    let alpha = r.bits(1) == 1;
    if r.bits(3) != 0 || !super::size_ok(w, h) {
        return None;
    }
    let px = decode_image(&mut r, w, h, true)?;
    Some((w, h, alpha, px))
}

fn decode_image(r: &mut BitReader, w: u32, h: u32, top: bool) -> Option<Vec<u32>> {
    let mut transforms = Vec::new();
    let mut xsize = w;
    if top {
        let mut seen = 0u32;
        while r.bits(1) == 1 {
            let ty = r.bits(2);
            if seen & 1 << ty != 0 {
                return None;
            }
            seen |= 1 << ty;
            match ty {
                0 | 1 => {
                    let bits = r.bits(3) + 2;
                    let sub = decode_image(r, xsize.div_ceil(1 << bits), h.div_ceil(1 << bits), false)?;
                    transforms.push(if ty == 0 { Transform::Predictor(bits, xsize, sub) } else { Transform::Color(bits, xsize, sub) });
                }
                2 => transforms.push(Transform::SubtractGreen),
                _ => {
                    let n = r.bits(8) + 1;
                    let mut table = decode_image(r, n, 1, false)?;
                    for i in 1..table.len() {
                        table[i] = add(table[i], table[i - 1]);
                    }
                    let bits = match n {
                        0..=2 => 3,
                        3..=4 => 2,
                        5..=16 => 1,
                        _ => 0,
                    };
                    transforms.push(Transform::Indexing(table, bits, xsize));
                    xsize = xsize.div_ceil(1 << bits);
                }
            }
            if r.eos {
                return None;
            }
        }
    }
    let cache_bits = if r.bits(1) == 1 {
        let b = r.bits(4);
        if !(1..=11).contains(&b) {
            return None;
        }
        b
    } else {
        0
    };
    let (mut meta_bits, mut meta) = (0, Vec::new());
    let mut groups = 1;
    if top && r.bits(1) == 1 {
        meta_bits = r.bits(3) + 2;
        meta = decode_image(r, xsize.div_ceil(1 << meta_bits), h.div_ceil(1 << meta_bits), false)?;
        for m in meta.iter_mut() {
            *m = (*m >> 8) & 0xffff;
            groups = groups.max(*m as usize + 1);
        }
    }
    let cache_size = if cache_bits > 0 { 1usize << cache_bits } else { 0 };
    let mut gs = Vec::with_capacity(groups);
    for _ in 0..groups {
        let g = read_code(r, 256 + 24 + cache_size)?;
        let red = read_code(r, 256)?;
        let blue = read_code(r, 256)?;
        let alpha = read_code(r, 256)?;
        let dist = read_code(r, 40)?;
        gs.push(Group { codes: [g, red, blue, alpha, dist] });
        if r.eos {
            return None;
        }
    }
    let total = xsize as usize * h as usize;
    let mut px = vec![0u32; total];
    let mut cache = vec![0u32; cache_size];
    let insert = |cache: &mut Vec<u32>, p: u32| {
        if cache_bits > 0 {
            cache[(0x1e35a7bdu32.wrapping_mul(p) >> (32 - cache_bits)) as usize] = p;
        }
    };
    let mut i = 0usize;
    let mw = xsize.div_ceil(1 << meta_bits.max(0));
    while i < total {
        let (x, y) = (i as u32 % xsize, i as u32 / xsize);
        let g = if meta.is_empty() { &gs[0] } else { &gs[meta[((y >> meta_bits) * mw + (x >> meta_bits)) as usize] as usize] };
        let s = g.codes[0].read(r) as u32;
        if r.eos {
            return None;
        }
        if s < 256 {
            let red = g.codes[1].read(r) as u32;
            let blue = g.codes[2].read(r) as u32;
            let alpha = g.codes[3].read(r) as u32;
            let p = alpha << 24 | red << 16 | s << 8 | blue;
            px[i] = p;
            insert(&mut cache, p);
            i += 1;
        } else if s < 256 + 24 {
            let len = prefix_value(s - 256, r) as usize;
            let dcode = g.codes[4].read(r) as u32;
            let dc = prefix_value(dcode, r);
            let dist = if dc > 120 {
                (dc - 120) as i64
            } else {
                let v = CODE_TO_PLANE[(dc - 1) as usize] as i64;
                let (yo, xo) = (v >> 4, 8 - (v & 15));
                (yo * xsize as i64 + xo).max(1)
            };
            if dist as usize > i || i + len > total {
                return None;
            }
            for k in 0..len {
                let p = px[i + k - dist as usize];
                px[i + k] = p;
                insert(&mut cache, p);
            }
            i += len;
        } else {
            let k = (s - 280) as usize;
            let p = *cache.get(k)?;
            px[i] = p;
            insert(&mut cache, p);
            i += 1;
        }
    }
    for t in transforms.iter().rev() {
        px = match t {
            Transform::SubtractGreen => {
                for p in px.iter_mut() {
                    let g = (*p >> 8) & 255;
                    *p = add(*p, g << 16 | g);
                }
                px
            }
            Transform::Predictor(bits, w, sub) => {
                let (w, bw) = (*w as usize, (*w).div_ceil(1 << bits) as usize);
                for y in 0..h as usize {
                    for x in 0..w {
                        let at = y * w + x;
                        let pred = if y == 0 {
                            if x == 0 { 0xff000000 } else { px[at - 1] }
                        } else if x == 0 {
                            px[at - w]
                        } else {
                            let mode = (sub[(y >> bits) * bw + (x >> bits)] >> 8) & 15;
                            predict(mode, px[at - 1], px[at - w], px[at - w + 1], px[at - w - 1])
                        };
                        px[at] = add(px[at], pred);
                    }
                }
                px
            }
            Transform::Color(bits, w, sub) => {
                let (w, bw) = (*w as usize, (*w).div_ceil(1 << bits) as usize);
                let delta = |t: u32, c: u32| ((t as u8 as i8 as i32) * (c as u8 as i8 as i32)) >> 5;
                for (at, p) in px.iter_mut().enumerate() {
                    let (x, y) = (at % w, at / w);
                    let e = sub[(y >> bits) * bw + (x >> bits)];
                    let (g2r, g2b, r2b) = (e & 255, (e >> 8) & 255, (e >> 16) & 255);
                    let g = (*p >> 8) & 255;
                    let red = (((*p >> 16) & 255) as i32 + delta(g2r, g)) & 255;
                    let mut blue = (*p & 255) as i32 + delta(g2b, g);
                    blue += delta(r2b, red as u32);
                    *p = (*p & 0xff00ff00) | (red as u32) << 16 | (blue & 255) as u32;
                }
                px
            }
            Transform::Indexing(table, bits, w) => {
                let (w, packed) = (*w as usize, xsize as usize);
                let per = 1usize << bits;
                let nb = 8 >> bits;
                let mut out = vec![0u32; w * h as usize];
                for y in 0..h as usize {
                    for x in 0..w {
                        let g = (px[y * packed + x / per] >> 8) & 255;
                        let idx = (g >> ((x % per) * nb)) & ((1 << nb) - 1);
                        out[y * w + x] = table.get(idx as usize).copied().unwrap_or(0);
                    }
                }
                out
            }
        };
    }
    Some(px)
}

struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    fn put(&mut self, v: u32, n: u32) {
        self.acc |= (v as u64 & ((1u64 << n) - 1)) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// A prefix code's bits, its first bit first
    fn code(&mut self, code: u32, len: u8) {
        for i in (0..len).rev() {
            self.put(code >> i & 1, 1);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// Prefix code lengths (at most `limit` bits) for symbol counts: Huffman's, the counts flattened until it fits
pub fn lengths_for(counts: &[u32], limit: u8) -> Vec<u8> {
    let mut c: Vec<u64> = counts.iter().map(|&v| v as u64).collect();
    loop {
        let used: Vec<usize> = (0..c.len()).filter(|&i| c[i] > 0).collect();
        let mut lengths = vec![0u8; c.len()];
        if used.len() == 1 {
            lengths[used[0]] = 1;
            return lengths;
        }
        if used.is_empty() {
            return lengths;
        }
        // nodes: (weight, order, symbols below); merge the two lightest, ties by order made
        let mut nodes: Vec<(u64, usize, Vec<usize>)> = used.iter().enumerate().map(|(k, &i)| (c[i], k, vec![i])).collect();
        let mut order = nodes.len();
        while nodes.len() > 1 {
            nodes.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
            let a = nodes.remove(0);
            let b = nodes.remove(0);
            for &s in a.2.iter().chain(b.2.iter()) {
                lengths[s] += 1;
            }
            let mut syms = a.2;
            syms.extend(b.2);
            nodes.push((a.0 + b.0, order, syms));
            order += 1;
        }
        if lengths.iter().all(|&l| l <= limit) {
            return lengths;
        }
        for v in c.iter_mut() {
            if *v > 0 {
                *v = (*v >> 1) | 1;
            }
        }
    }
}

/// Canonical codes for lengths
pub fn codes_for(lengths: &[u8]) -> Vec<u32> {
    let mut codes = vec![0u32; lengths.len()];
    let mut code = 0u32;
    for l in 1..=15u8 {
        for (i, &len) in lengths.iter().enumerate() {
            if len == l {
                codes[i] = code;
                code += 1;
            }
        }
        code <<= 1;
    }
    codes
}

/// The bits a symbol takes (none in a code of one symbol)
fn sym_len(lengths: &[u8], s: usize) -> u8 {
    if lengths.iter().filter(|&&l| l > 0).count() <= 1 {
        0
    } else {
        lengths[s]
    }
}

fn write_code(w: &mut BitWriter, counts: &[u32]) -> (Vec<u8>, Vec<u32>) {
    let lengths = lengths_for(counts, 15);
    if lengths.iter().all(|&l| l == 0) {
        // a simple code of one symbol, 0
        w.put(1, 1);
        w.put(0, 1);
        w.put(0, 1);
        w.put(0, 1);
        return (lengths, vec![0; counts.len()]);
    }
    w.put(0, 1);
    let mut hist = [0u32; 19];
    for &l in &lengths {
        hist[l as usize] += 1;
    }
    let cl = lengths_for(&hist, 7);
    let clc = codes_for(&cl);
    w.put(15, 4);
    for &o in ORDER.iter() {
        w.put(cl[o] as u32, 3);
    }
    w.put(0, 1);
    for &l in &lengths {
        w.code(clc[l as usize], sym_len(&cl, l as usize));
    }
    let codes = codes_for(&lengths);
    (lengths, codes)
}

fn prefix_of(v: u32) -> (u32, u32, u32) {
    let d = v - 1;
    if d < 4 {
        return (d, 0, 0);
    }
    let hb = 31 - d.leading_zeros();
    let second = (d >> (hb - 1)) & 1;
    let extra = hb - 1;
    (2 * hb + second, extra, d & ((1 << extra) - 1))
}

/// ARGB pixels to a "VP8L" chunk's bytes
pub fn encode(w: u32, h: u32, px: &[u32]) -> Vec<u8> {
    enum Sym {
        Lit(u32),
        Copy(u32, u32),
    }
    let n = px.len();
    let mut syms = Vec::new();
    let mut i = 0;
    while i < n {
        let run = |dist: usize| {
            if i < dist {
                return 0;
            }
            let mut k = 0;
            while i + k < n && k < 4096 && px[i + k] == px[i + k - dist] {
                k += 1;
            }
            k
        };
        let (left, up) = (run(1), run(w as usize));
        if left.max(up) >= 3 {
            let (len, code) = if left >= up { (left, 2) } else { (up, 1) };
            syms.push(Sym::Copy(len as u32, code));
            i += len;
        } else {
            syms.push(Sym::Lit(px[i]));
            i += 1;
        }
    }
    let mut counts = [vec![0u32; 280], vec![0u32; 256], vec![0u32; 256], vec![0u32; 256], vec![0u32; 40]];
    for s in &syms {
        match *s {
            Sym::Lit(p) => {
                counts[0][((p >> 8) & 255) as usize] += 1;
                counts[1][((p >> 16) & 255) as usize] += 1;
                counts[2][(p & 255) as usize] += 1;
                counts[3][(p >> 24) as usize] += 1;
            }
            Sym::Copy(len, code) => {
                counts[0][256 + prefix_of(len).0 as usize] += 1;
                counts[4][prefix_of(code).0 as usize] += 1;
            }
        }
    }
    let mut bw = BitWriter { out: Vec::new(), acc: 0, n: 0 };
    bw.put(0x2f, 8);
    bw.put(w - 1, 14);
    bw.put(h - 1, 14);
    bw.put(px.iter().any(|&p| p >> 24 != 255) as u32, 1);
    bw.put(0, 3);
    bw.put(0, 1); // no transforms
    bw.put(0, 1); // no colour cache
    bw.put(0, 1); // one group of codes
    let tables: Vec<(Vec<u8>, Vec<u32>)> = counts.iter().map(|c| write_code(&mut bw, c)).collect();
    let sym = |bw: &mut BitWriter, t: usize, s: usize| {
        let (l, c) = &tables[t];
        bw.code(c[s], sym_len(l, s));
    };
    for s in &syms {
        match *s {
            Sym::Lit(p) => {
                sym(&mut bw, 0, ((p >> 8) & 255) as usize);
                sym(&mut bw, 1, ((p >> 16) & 255) as usize);
                sym(&mut bw, 2, (p & 255) as usize);
                sym(&mut bw, 3, (p >> 24) as usize);
            }
            Sym::Copy(len, code) => {
                let (p, eb, ev) = prefix_of(len);
                sym(&mut bw, 0, 256 + p as usize);
                bw.put(ev, eb);
                let (p, eb, ev) = prefix_of(code);
                sym(&mut bw, 4, p as usize);
                bw.put(ev, eb);
            }
        }
    }
    bw.finish()
}
