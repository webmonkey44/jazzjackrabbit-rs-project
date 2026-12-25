//! Other JAZZ.EXE builds laid out like v1.3 Holiday Hare.
//!
//! The port names routines and code constants by their Holiday Hare
//! offsets. A build with the same routines at other offsets is moved into
//! that layout here, before the loader runs, using a table of positions
//! (layout/*.txt, made by tools/relayout.py; it holds no code):
//!
//!   seg S LEN        segment S is rebuilt, LEN bytes
//!   b S OFF LEN NEW  bytes OFF..OFF+LEN of the build go to NEW
//!   j S NEW TARGET   a near jmp to TARGET at NEW (a moved routine's slot)
//!   r S OFF          rel16 field at OFF (build offset): recompute
//!   a S OFF          abs16 code offset at OFF: translate
//!   keep S OFF       the routine at S:OFF stays original code
//!   hole S FROM TO   Holiday Hare bytes no shared code lands on
//!   ds 0 HH OFF      a DGROUP variable the build keeps at OFF
//!
//! Relocations move with their sites; their targets inside a rebuilt
//! segment are translated. tools/relayout.py checks that every shared
//! routine comes out equal to the Holiday Hare bytes.

use crate::ne::NeImage;

pub struct Build {
    pub name: &'static str,
    pub size: usize,
    pub crc: u32,
    /// the Rust port runs on it (else original code only)
    pub port: bool,
    table: &'static str,
}

pub const BUILDS: &[Build] = &[
    Build { name: "v1.3 full game, Holiday Hare '94 levels (1995-09-28)", size: 239_616, crc: 0xf4e3_8b31, port: true, table: "" },
    // Holiday Hare 1995 (jj95; also GOG's HH95): the CRT delay calibration (seg9:37c5..37f1) differs, code
    // the port leaves original
    Build { name: "Holiday Hare 1995 (1995-09-28)", size: 239_616, crc: 0xac6e_a9b5, port: true, table: "" },
    // GOG FILE0001.EXE (the CD-ROM build); the same file is JAZZ.EXE of the
    // 1994 Christmas Edition (1994-12-03)
    Build { name: "CD-ROM / Christmas Edition 1994 (1994-12-03)", size: 239_872, crc: 0x6c91_a6ec, port: true, table: include_str!("layout/cd.txt") },
    // v1.0 shareware (1994-08-10): its code is too different to move, but
    // the v1.3 engine (all Rust) only needs its data: rebuilt in v1.3
    // layout from layout/sw.txt (`rebuild`). JAZZ_RELAYOUT=0 runs it as the
    // original v1.0 code.
    Build { name: "shareware (1994-08-10)", size: 227_328, crc: 0x9ca9_53e4, port: true, table: include_str!("layout/sw.txt") },
];

impl Build {
    /// the build is moved into v1.3 layout before the port runs on it
    pub fn moved(&self) -> bool {
        !self.table.is_empty()
    }

    /// the Rust port runs on this build (JAZZ_RELAYOUT=0 loads a moved
    /// build unmoved: original code only)
    pub fn ported(&self) -> bool {
        self.port && !(self.moved() && std::env::var("JAZZ_RELAYOUT").map_or(false, |v| v == "0"))
    }
}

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

pub fn identify(data: &[u8]) -> Option<&'static Build> {
    if !BUILDS.iter().any(|b| b.size == data.len()) {
        return None;
    }
    let c = crc32(data);
    BUILDS.iter().find(|b| b.size == data.len() && b.crc == c)
}

/// What the port needs to know about a rebuilt image.
#[derive(Default, Clone)]
pub struct Layout {
    /// routines (seg, Holiday Hare offset) that stay original code
    pub keep: Vec<(u8, u16)>,
    /// (seg, from, to): Holiday Hare bytes no shared code lands on
    pub holes: Vec<(u8, u16, u16)>,
    /// DGROUP variables at other offsets (Holiday Hare, this build)
    pub ds: Vec<(u16, u16)>,
}

impl Layout {
    /// this build's offset of the Holiday Hare DGROUP variable `o`
    pub fn ds(&self, o: u16) -> u16 {
        self.ds.iter().find(|&&(h, _)| h == o).map_or(o, |&(_, b)| b)
    }
    /// a Rust hook at seg:off cannot be installed
    pub fn blocked(&self, seg: u8, off: u16) -> bool {
        self.keep.contains(&(seg, off)) || self.holes.iter().any(|&(s, a, b)| s == seg && off >= a && off < b)
    }
}

struct SegMap {
    len: usize,
    blocks: Vec<(usize, usize, usize)>,
    jumps: Vec<(usize, usize)>,
    rel: Vec<usize>,
    abs: Vec<usize>,
}

impl SegMap {
    fn newpos(&self, o: usize, old_len: usize) -> Option<usize> {
        for &(b, l, n) in &self.blocks {
            if o >= b && o < b + l {
                return Some(n + o - b);
            }
        }
        // one past the end (an empty string constant at the very end)
        if o == old_len { self.blocks.iter().map(|&(_, l, n)| n + l).max() } else { None }
    }
    /// where a call or pointer to build offset `o` goes: a moved routine's
    /// entry is reached through the jump in its Holiday Hare slot
    fn target(&self, o: usize, old_len: usize) -> Option<usize> {
        let n = self.newpos(o, old_len)?;
        Some(self.jumps.iter().find(|&&(_, t)| t == n).map_or(n, |&(j, _)| j))
    }
}

fn hex(s: &str) -> Result<usize, String> {
    usize::from_str_radix(s, 16).map_err(|e| format!("layout table: {s}: {e}"))
}

/// Rebuild `img` in the Holiday Hare layout when its build has a table.
pub fn apply(img: &mut NeImage, build: &Build) -> Result<Layout, String> {
    let mut lay = Layout::default();
    if build.table.is_empty() {
        return Ok(lay);
    }
    if build.table.starts_with("# made by tools/swlayout.py") {
        rebuild(img, build.table)?;
        return Ok(lay);
    }
    let nseg = img.segs.len();
    let mut maps: Vec<Option<SegMap>> = (0..nseg).map(|_| None).collect();
    for l in build.table.lines() {
        let p: Vec<&str> = l.split_whitespace().collect();
        if p.len() < 3 {
            continue;
        }
        let s: usize = p[1].parse().map_err(|_| format!("layout table: {l}"))?;
        if p[0] == "ds" {
            lay.ds.push((hex(p[2])? as u16, hex(p[3])? as u16));
            continue;
        }
        if s == 0 || s > nseg {
            return Err(format!("layout table: segment {s}"));
        }
        let m = &mut maps[s - 1];
        match p[0] {
            "seg" => *m = Some(SegMap { len: hex(p[2])?, blocks: Vec::new(), jumps: Vec::new(), rel: Vec::new(), abs: Vec::new() }),
            "keep" => lay.keep.push((s as u8, hex(p[2])? as u16)),
            "hole" => lay.holes.push((s as u8, hex(p[2])? as u16, hex(p[3])? as u16)),
            k => {
                let m = m.as_mut().ok_or_else(|| format!("layout table: {l} before seg"))?;
                match k {
                    "b" => m.blocks.push((hex(p[2])?, hex(p[3])?, hex(p[4])?)),
                    "j" => m.jumps.push((hex(p[2])?, hex(p[3])?)),
                    "r" => m.rel.push(hex(p[2])?),
                    "a" => m.abs.push(hex(p[2])?),
                    _ => return Err(format!("layout table: {l}")),
                }
            }
        }
    }
    let old_len: Vec<usize> = img.segs.iter().map(|s| s.file_len.min(img.data.len().saturating_sub(s.file_off))).collect();
    let tr = |maps: &Vec<Option<SegMap>>, seg: usize, off: u16| -> Result<u16, String> {
        match &maps[seg - 1] {
            Some(m) => m.target(off as usize, old_len[seg - 1]).map(|v| v as u16).ok_or_else(|| format!("layout: no place for {seg}:{off:04x}")),
            None => Ok(off),
        }
    };
    // relocation records: resolve entry ordinals, translate internal
    // targets, one record per site (the chains are rebuilt below)
    let mut new_relocs = Vec::with_capacity(nseg);
    for si in 0..nseg {
        let s = &img.segs[si];
        let code = &img.data[s.file_off..s.file_off + old_len[si]];
        let mut v = Vec::new();
        for &(atype, rtype, off, a, b) in &s.relocs {
            let (mut rt, mut a, mut b) = (rtype, a, b);
            if rtype & 3 == 0 {
                if a == 0xFF {
                    let (sn, so) = img.entry(b).ok_or("bad entry ordinal")?;
                    a = sn;
                    b = so;
                }
                if maps[a as usize - 1].is_some() {
                    if rtype & 4 != 0 && atype != 2 {
                        return Err(format!("layout: additive offset fixup into segment {a}"));
                    }
                    b = tr(&maps, a as usize, b)?;
                }
                rt = rtype & 4;
            }
            if rtype & 4 != 0 {
                v.push((atype, rt, off, a, b));
                continue;
            }
            let mut o = off as usize;
            for _ in 0..0x10000 {
                v.push((atype, rt, o as u16, a, b));
                let next = u16::from_le_bytes([code[o], code[o + 1]]);
                if next == 0xFFFF {
                    break;
                }
                o = next as usize;
            }
        }
        new_relocs.push(v);
    }
    // rebuild the segments
    for si in 0..nseg {
        let Some(m) = &maps[si] else {
            img.segs[si].relocs = std::mem::take(&mut new_relocs[si]);
            continue;
        };
        let ol = old_len[si];
        let s = &img.segs[si];
        let code = img.data[s.file_off..s.file_off + ol].to_vec();
        let mut out = vec![0xCCu8; m.len];
        for &(b, l, n) in &m.blocks {
            out[n..n + l].copy_from_slice(&code[b..b + l]);
        }
        for &(j, t) in &m.jumps {
            out[j] = 0xE9;
            out[j + 1..j + 3].copy_from_slice(&((t as i64 - (j as i64 + 3)) as u16).to_le_bytes());
        }
        let bad = |o: usize| format!("layout: segment {} offset {o:04x} has no place", si + 1);
        for &o in &m.rel {
            let v = u16::from_le_bytes([code[o], code[o + 1]]) as i16 as i64;
            let t = (o as i64 + 2 + v) as usize & 0xFFFF;
            let nt = m.target(t, ol).ok_or_else(|| bad(t))?;
            let nn = m.newpos(o + 2, ol).ok_or_else(|| bad(o))?;
            let w = m.newpos(o, ol).ok_or_else(|| bad(o))?;
            out[w..w + 2].copy_from_slice(&((nt as i64 - nn as i64) as u16).to_le_bytes());
        }
        for &o in &m.abs {
            let v = u16::from_le_bytes([code[o], code[o + 1]]) as usize;
            let nt = m.target(v, ol).ok_or_else(|| bad(v))?;
            let w = m.newpos(o, ol).ok_or_else(|| bad(o))?;
            out[w..w + 2].copy_from_slice(&(nt as u16).to_le_bytes());
        }
        let mut rel = std::mem::take(&mut new_relocs[si]);
        for r in rel.iter_mut() {
            let w = m.newpos(r.2 as usize, ol).ok_or_else(|| bad(r.2 as usize))?;
            r.2 = w as u16;
            if r.1 & 4 == 0 {
                out[w..w + 2].copy_from_slice(&[0xFF, 0xFF]); // end of chain
            }
        }
        let off = img.data.len();
        img.data.extend_from_slice(&out);
        let s = &mut img.segs[si];
        s.file_off = off;
        s.file_len = out.len();
        s.relocs = rel;
    }
    let (cs, ip) = img.cs_ip;
    if cs >= 1 && (cs as usize) <= nseg {
        img.cs_ip.1 = tr(&maps, cs as usize, ip)?;
    }
    Ok(lay)
}

/// The v1.3 engine's JAZZ.EXE from another build's data (layout/sw.txt,
/// tools/swlayout.py): every segment rebuilt at its v1.3 size. Code
/// segments are CCh apart from the data copied from the build (b), our
/// bytes (t) and an `enter N,0` at each replaced routine with a frame (f:
/// the hooks read the frame size from it); DGROUP is zero apart from b/t
/// and the cheat codes (shareware "DD" records converted). Relocation
/// records: those of the table (r) only.
fn rebuild(img: &mut NeImage, table: &str) -> Result<(), String> {
    let nseg = img.segs.len();
    let src: Vec<Vec<u8>> = img.segs.iter().map(|s| img.data[s.file_off..(s.file_off + s.file_len).min(img.data.len())].to_vec()).collect();
    let mut out: Vec<Option<Vec<u8>>> = vec![None; nseg];
    let mut rel: Vec<Vec<(u8, u8, u16, u16, u16)>> = vec![Vec::new(); nseg];
    let mut cheats = None;
    let bad = |l: &str| format!("layout table: {l}");
    for l in table.lines() {
        let p: Vec<&str> = l.split_whitespace().collect();
        if p.is_empty() || p[0].starts_with('#') {
            continue;
        }
        let h = |i: usize| p.get(i).ok_or_else(|| bad(l)).and_then(|v| hex(v));
        let seg = |i: usize| -> Result<usize, String> { p.get(i).and_then(|v| v.parse::<usize>().ok()).filter(|&s| s >= 1 && s <= nseg).map(|s| s - 1).ok_or_else(|| bad(l)) };
        match p[0] {
            "seg" => {
                let s = seg(1)?;
                let (len, min, flags) = (h(2)?, h(3)?, h(4)? as u16);
                let data = flags & 1 != 0;
                let n = if len == 0 { if img.segs[s].file_off == 0 && data { 0 } else { 0x10000 } } else { len };
                out[s] = Some(vec![if data { 0 } else { 0xCC }; n]);
                let sg = &mut img.segs[s];
                sg.flags = flags;
                sg.min_alloc = if min == 0 { 0x10000 } else { min as u32 };
            }
            "sssp" => img.ss_sp = (h(1)? as u16, h(2)? as u16),
            "b" => {
                let (s, o, n, ws, wo) = (seg(1)?, h(2)?, h(3)?, seg(4)?, h(5)?);
                let from = src[ws].get(wo..wo + n).ok_or_else(|| bad(l))?.to_vec();
                out[s].as_mut().and_then(|d| d.get_mut(o..o + n)).ok_or_else(|| bad(l))?.copy_from_slice(&from);
            }
            "t" => {
                let (s, o) = (seg(1)?, h(2)?);
                let v = p.get(3).ok_or_else(|| bad(l))?;
                let b: Vec<u8> = (0..v.len() / 2).map(|i| u8::from_str_radix(&v[2 * i..2 * i + 2], 16)).collect::<Result<_, _>>().map_err(|_| bad(l))?;
                out[s].as_mut().and_then(|d| d.get_mut(o..o + b.len())).ok_or_else(|| bad(l))?.copy_from_slice(&b);
            }
            "f" => {
                let (s, o, n) = (seg(1)?, h(2)?, h(3)? as u16);
                let e = [0xC8, n as u8, (n >> 8) as u8, 0];
                out[s].as_mut().and_then(|d| d.get_mut(o..o + 4)).ok_or_else(|| bad(l))?.copy_from_slice(&e);
            }
            "r" => {
                let s = seg(1)?;
                rel[s].push((h(3)? as u8, h(4)? as u8, h(2)? as u16, h(5)? as u16, h(6)? as u16));
            }
            "cheats" => cheats = Some((h(1)?, h(2)?, h(3)?)),
            _ => return Err(bad(l)),
        }
    }
    // the cheat codes: the shareware's 10-byte records (length, "DD", the
    // rest) as v1.3's 8-byte ones without the "DD" (a code of at most 7)
    if let Some((o, n, wo)) = cheats {
        let dg = img.segs.iter().position(|s| s.flags & 1 != 0).ok_or("no DGROUP")?;
        let d = out[dg].as_mut().ok_or("DGROUP not rebuilt")?;
        for k in 0..n {
            let r = src[dg].get(wo + 10 * k..wo + 10 * k + 10).ok_or("cheat codes past the shareware's DGROUP")?;
            let (len, body) = (r[0] as usize, &r[1..]);
            let (len, body) = if len >= 2 && body[0] == 0x20 && body[1] == 0x20 { (len - 2, &body[2..]) } else { (len, body) };
            let len = len.min(7);
            let rec = &mut d[o + 8 * k..o + 8 * k + 8];
            rec.fill(0);
            rec[0] = len as u8;
            rec[1..1 + len].copy_from_slice(&body[..len]);
        }
    }
    for si in 0..nseg {
        let Some(d) = out[si].take() else { continue };
        let s = &mut img.segs[si];
        s.relocs = std::mem::take(&mut rel[si]);
        let mut d = d;
        for r in &s.relocs {
            let w = r.2 as usize;
            if r.1 & 4 == 0 && w + 2 <= d.len() {
                d[w..w + 2].copy_from_slice(&[0xFF, 0xFF]); // end of chain
            }
        }
        if d.is_empty() {
            s.file_off = 0;
            s.file_len = 0;
            continue;
        }
        s.file_off = img.data.len();
        s.file_len = d.len();
        img.data.extend_from_slice(&d);
    }
    Ok(())
}
