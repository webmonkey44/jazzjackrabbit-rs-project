//! auracmp MINE.pak REF.pak PATH...: per frame pixel compare of tightly packed sprites
use jazz2_core::content::pak::Pak;
use std::path::Path;

fn qoi(d: &[u8], n: usize, ch: usize) -> Vec<u8> {
    let mut out = vec![0u8; n * ch];
    let mut idx = [[0u8; 4]; 64];
    let mut px = [0u8, 0, 0, 255];
    let (mut run, mut p) = (0, 0);
    let h = |c: [u8; 4]| (c[0] as usize * 3 + c[1] as usize * 5 + c[2] as usize * 7 + c[3] as usize * 11) & 63;
    for i in 0..n {
        if run > 0 {
            run -= 1;
        } else {
            let b = d[p];
            p += 1;
            if b == 0xFE {
                px[0] = d[p];
                p += 1;
                if ch >= 2 { px[1] = d[p]; p += 1; } else { px[1] = 0; }
                if ch >= 3 { px[2] = d[p]; p += 1; } else { px[2] = 0; }
            } else if b == 0xFF {
                px.copy_from_slice(&d[p..p + 4]);
                p += 4;
            } else if b & 0xC0 == 0 {
                px = idx[b as usize];
            } else if b & 0xC0 == 0x40 {
                px[0] = px[0].wrapping_add(((b >> 4) & 3).wrapping_sub(2));
                px[1] = px[1].wrapping_add(((b >> 2) & 3).wrapping_sub(2));
                px[2] = px[2].wrapping_add((b & 3).wrapping_sub(2));
            } else if b & 0xC0 == 0x80 {
                let b2 = d[p];
                p += 1;
                let vg = (b & 0x3f) as i32 - 32;
                px[0] = (px[0] as i32 + vg - 8 + ((b2 >> 4) & 15) as i32) as u8;
                px[1] = (px[1] as i32 + vg) as u8;
                px[2] = (px[2] as i32 + vg - 8 + (b2 & 15) as i32) as u8;
            } else {
                run = (b & 0x3f) as usize;
            }
            idx[h(px)] = px;
        }
        out[i * ch..i * ch + ch].copy_from_slice(&px[..ch]);
    }
    out
}

struct A { head: Vec<u8>, frames: Vec<[i32; 6]>, w: usize, ch: usize, px: Vec<u8> }

fn parse(d: &[u8]) -> A {
    let u16a = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]) as i32;
    let flags = d[11];
    let ch = d[12] as usize;
    let fc = u16a(23) as usize;
    let mut o = 39;
    let head = d[..o].to_vec();
    let mut frames = Vec::new();
    let (mut w, mut h) = (u32::from_le_bytes(d[13..17].try_into().unwrap()) as usize * d[21] as usize, u32::from_le_bytes(d[17..21].try_into().unwrap()) as usize * d[22] as usize);
    if flags & 4 != 0 {
        w = u16a(o) as usize;
        h = u16a(o + 2) as usize;
        o += 4;
        for _ in 0..fc {
            frames.push([u16a(o), u16a(o + 2), u16a(o + 4), u16a(o + 6), u16a(o + 8) as i16 as i32, u16a(o + 10) as i16 as i32]);
            o += 12;
        }
    }
    A { head, frames, w, ch, px: qoi(&d[o..], w * h, ch) }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (m, r) = (Pak::open(Path::new(&a[1])).unwrap(), Pak::open(Path::new(&a[2])).unwrap());
    for p in &a[3..] {
        let (x, y) = (parse(&m.read(p).unwrap().unwrap()), parse(&r.read(p).unwrap().unwrap()));
        let mut ok = x.head == y.head && x.frames.len() == y.frames.len() && x.ch == y.ch && !x.frames.is_empty();
        for (f, g) in x.frames.iter().zip(&y.frames) {
            ok &= f[2..] == g[2..];
            for yy in 0..f[3] as usize {
                for xx in 0..f[2] as usize {
                    let i = ((f[1] as usize + yy) * x.w + f[0] as usize + xx) * x.ch;
                    let j = ((g[1] as usize + yy) * y.w + g[0] as usize + xx) * y.ch;
                    ok &= x.px[i..i + x.ch] == y.px[j..j + y.ch];
                }
            }
        }
        let moved = x.frames.iter().zip(&y.frames).filter(|(f, g)| f[..2] != g[..2]).count();
        println!("{} {p} (frames moved {moved}, sheet {}x vs {}x)", if ok { "SAME-PIXELS" } else { "DIFFERENT" }, x.w, y.w);
    }
}
