//! `jazz --extract JAZZ.EXE OUT`: the game data the Rust game needs from the
//! user's JAZZ.EXE, written at install time as OUT (jazz.dat).
//!
//! OUT keeps the executable's layout (an NE file the loader reads as
//! before) with the original code removed: every byte of the code segments
//! is CCh except
//! - the bytes the Rust game reads as data (strings, tables; the offsets
//!   listed in tests/exe_keep.txt, gathered with JAZZ_READMAP over the
//!   test runs and tools/csrefs.py over the port's source),
//! - the first 9 bytes of each replaced routine (its stack frame is parsed
//!   from them when the hooks are installed),
//! - the link words of the relocation chains (the loader follows them).
//! Data segments (DGROUP's initial values), the headers, tables and
//! relocation records stay as they are. The original code is only needed
//! by the emulator oracle (JAZZ_PORT=none, verification), which keeps
//! reading JAZZ.EXE.

use crate::ne::NeImage;
use crate::port;

/// per segment (index 0 = segment 1): offset ranges of code bytes to keep
const KEEP: &str = include_str!("../../tests/exe_keep.txt");

fn keep_ranges() -> Vec<Vec<(usize, usize)>> {
    let mut v: Vec<Vec<(usize, usize)>> = Vec::new();
    for l in KEEP.lines() {
        let mut p = l.split_whitespace();
        let Some(n) = p.next().and_then(|s| s.strip_prefix("seg")).and_then(|s| s.parse::<usize>().ok()) else { continue };
        let _kind = p.next();
        if v.len() < n {
            v.resize(n, Vec::new());
        }
        for r in p {
            if let Some((a, b)) = r.split_once('-') {
                if let (Ok(a), Ok(b)) = (usize::from_str_radix(a, 16), usize::from_str_radix(b, 16)) {
                    v[n - 1].push((a, b));
                }
            }
        }
    }
    v
}

/// Per segment: for code segments, which bytes the extracted data keeps
/// (the same for the original and the extracted image: the kept bytes are
/// what decides); None for data segments and segments not in the file.
pub fn keep_masks(img: &NeImage) -> Vec<Option<Vec<bool>>> {
    let ranges = keep_ranges();
    let hooks = port::hooks();
    let mut v = Vec::new();
    for (si, s) in img.segs.iter().enumerate() {
        if s.flags & 1 != 0 || s.file_off == 0 {
            v.push(None);
            continue;
        }
        let len = s.file_len.min(img.data.len().saturating_sub(s.file_off));
        let mut keep = vec![false; len];
        let mut mark = |a: usize, b: usize| {
            for o in a..b.min(len) {
                keep[o] = true;
            }
        };
        for &(a, b) in ranges.get(si).map(|v| v.as_slice()).unwrap_or(&[]) {
            mark(a, b + 1);
        }
        for h in hooks.iter().filter(|h| h.seg as usize == si + 1) {
            mark(h.off as usize, h.off as usize + 9);
        }
        let d = &img.data[s.file_off..s.file_off + len];
        for &(atype, rtype, off, _, _) in &s.relocs {
            // the bytes the fixup writes (a far pointer: 4), at least the
            // chain's link word
            let size = if atype == 3 { 4 } else { 2 };
            if rtype & 4 != 0 {
                mark(off as usize, off as usize + 4); // additive: the value it adds to
                continue;
            }
            let mut o = off as usize;
            for _ in 0..0x10000 {
                if o + 2 > len {
                    break;
                }
                mark(o, o + size);
                let next = u16::from_le_bytes([d[o], d[o + 1]]);
                if next == 0xFFFF {
                    break;
                }
                o = next as usize;
            }
        }
        v.push(Some(keep));
    }
    v
}

/// The stripped image of `exe` (and how many code bytes were removed).
pub fn strip(exe: Vec<u8>) -> Result<(Vec<u8>, usize), String> {
    let img = NeImage::parse(exe)?;
    let mut out = img.data.clone();
    let mut removed = 0;
    for (s, keep) in img.segs.iter().zip(keep_masks(&img)) {
        let Some(keep) = keep else { continue };
        for (o, k) in keep.iter().enumerate() {
            if !k {
                out[s.file_off + o] = 0xCC;
                removed += 1;
            }
        }
    }
    Ok((out, removed))
}

/// Running from the extracted data: mark the removed bytes in memory, so
/// that reading or executing one stops with a message instead of using CCh
pub fn mark_removed(m: &mut crate::machine::Machine) {
    let Some(path) = m.hle.data_file.clone() else { return };
    let Ok(img) = std::fs::read(&path).map_err(|e| e.to_string()).and_then(NeImage::parse) else { return };
    let mut g = vec![0u8; crate::machine::RAM_SIZE / 8];
    for (si, keep) in keep_masks(&img).into_iter().enumerate() {
        let (Some(keep), Some(&base)) = (keep, m.hle.seg_bases.get(si)) else { continue };
        for (o, k) in keep.iter().enumerate() {
            if !k {
                let i = base as usize + o;
                g[i / 8] |= 1 << (i & 7);
            }
        }
    }
    m.hw.gone = Some(g);
}

pub fn run(args: &[String]) -> ! {
    let (Some(exe), Some(out)) = (args.first(), args.get(1)) else {
        eprintln!("usage: jazz --extract JAZZ.EXE OUT");
        std::process::exit(2);
    };
    let r = std::fs::read(exe).map_err(|e| format!("{exe}: {e}")).and_then(strip);
    match r {
        Ok((d, n)) => {
            if let Err(e) = std::fs::write(out, &d) {
                eprintln!("{out}: {e}");
                std::process::exit(1);
            }
            eprintln!("{out}: {} bytes, {n} bytes of original code removed", d.len());
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("extract: {e}");
            std::process::exit(1);
        }
    }
}
