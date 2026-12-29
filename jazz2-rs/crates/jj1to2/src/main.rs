use jj1to2::*;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const USAGE: &str = "jj1to2 (work in progress: the converted levels do not yet play exactly like Jazz 1)
usage:
  jj1to2 convert JJ1_DIR OUT_DIR [--jj2 JJ2_DIR] [--prefix jj1] [--overwrite] [--scale 3/2]
      every LEVELn.www and its BLOCKS set -> <prefix>wWWlN.j2l / .j2t, and one
      <prefix>epNN.j2e per episode (the next-level chains), <prefix>bossrush.j2e
      (every boss level in a row). With --jj2, JJ2's
      own sprite colours are kept (palette 0-95, 246-255 from a JJ2 tileset),
      and no output may share a name with a file in that folder. Level titles
      come from PLANET.www, episode names from JAZZ.EXE and their pictures
      from MENU.000, as JJ1's own menus show them.
  jj1to2 census JJ1_DIR      object classes / behaviours used by the levels
  jj1to2 info JJ1_DIR        level headers
  jj1to2 grid JJ1_DIR WORLD LEVEL [X0 Y0 X1 Y1]
      one row per map row: per cell its mask (# solid, . open, / or \\ a
      slope rising to the right or left, ~ partly solid otherwise) and
      the event number in hex (-- none; --ids: the tile number instead).
      Rows/columns are tiles (32 px).
      --pixels: the masks, one character per 4x4-pixel block.
debugging, on one LEVELn.www (or sprites) file:
  map LEVEL_FILE                 one character a cell, events by class
  cells LEVEL_FILE X0 Y0 W H     event/kind of each cell
  mask LEVEL_FILE TILE...        a tile's collision mask
  sprites SPRITES_FILE [MAINCHAR] N...   sprite sizes
  anims LEVEL_FILE N...          animation records
  templates LEVEL_FILE           raw bytes of each event template in use";

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let dir = Path::new(&a[2]);
    let opt = |k: &str| {
        a.iter()
            .position(|x| x == k)
            .and_then(|i| a.get(i + 1))
            .cloned()
    };
    match a[1].as_str() {
        "grid" => {
            let n = |i: usize, d: usize| a.get(i).and_then(|v| v.parse::<usize>().ok()).unwrap_or(d);
            let (w, lv) = (n(3, 0), n(4, 0));
            let Some(l) = levels(dir, &mut |l| eprintln!("{l}")).into_iter().find(|l| l.world as usize == w && l.level as usize == lv) else {
                eprintln!("no LEVEL{lv}.{w:03} in {}", dir.display());
                std::process::exit(1);
            };
            let (x0, y0) = (n(5, 0), n(6, 0));
            let (x1, y1) = (n(7, jj1::MAP_W - 1).min(jj1::MAP_W - 1), n(8, jj1::MAP_H - 1).min(jj1::MAP_H - 1));
            // --pixels: the masks themselves, one character per 4x4 block
            if a.iter().any(|v| v == "--pixels") {
                for y in y0..=y1 {
                    for r in 0..8 {
                        print!("{:>4} ", if r == 0 { y.to_string() } else { String::new() });
                        for x in x0..=x1 {
                            let c = l.cell(x, y);
                            let t = (c & 0xFF) as usize;
                            for b in 0..8 {
                                print!("{}", if l.masks[t * 8 + r] >> b & 1 != 0 { '#' } else { '.' });
                            }
                            print!("|");
                        }
                        println!();
                    }
                }
                return;
            }
            print!("    ");
            for x in x0..=x1 {
                print!("{x:>4}");
            }
            println!();
            for y in y0..=y1 {
                print!("{y:>4}");
                for x in x0..=x1 {
                    let c = l.cell(x, y);
                    let t = (c & 0xFF) as usize;
                    let m = &l.masks[t * 8..t * 8 + 8];
                    // the top of each 4-px column (8 = open), as a JJ1 mask is 8 rows of 8 bits
                    let top: Vec<usize> = (0..8).map(|c| (0..8).find(|&r| m[r] >> c & 1 != 0).unwrap_or(8)).collect();
                    let k = if m.iter().all(|&b| b == 0) {
                        '.'
                    } else if m.iter().all(|&b| b == 0xFF) {
                        '#'
                    } else if top.windows(2).all(|w| w[0] >= w[1]) && top[0] > top[7] {
                        '/'
                    } else if top.windows(2).all(|w| w[0] <= w[1]) && top[0] < top[7] {
                        '\\'
                    } else {
                        '~'
                    };
                    let e = (c >> 8) & 0x7F;
                    // --ids: the tile number instead of the event
                    if a.iter().any(|v| v == "--ids") {
                        print!(" {k}{t:03}");
                    } else if e == 0 {
                        print!("  {k}--")
                    } else {
                        print!("  {k}{e:02x}")
                    }
                }
                println!();
            }
        }
        "info" => {
            for l in levels(dir, &mut |l| eprintln!("{l}")) {
                println!(
                    "LEVEL{}.{:03}: start {},{} next {:?} type {} water {} blocks {:?} texts {:?}",
                    l.level,
                    l.world,
                    l.start_x,
                    l.start_y,
                    link(l.next_world, l.next_level),
                    l.level_type,
                    l.water_level,
                    l.blocks,
                    l.texts
                );
            }
        }
        "cells" => {
            // cells LEVEL_FILE X0 Y0 W H: event/kind of each map cell (debugging)
            let l = jj1::Level::load(dir).unwrap_or_else(|e| panic!("{e}"));
            let n = |i: usize| a.get(i).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            let (x0, y0, w, h) = (n(3), n(4), n(5).max(1), n(6).max(1));
            for y in y0..(y0 + h).min(jj1::MAP_H) {
                let mut row = format!("{y:3}:");
                for x in x0..(x0 + w).min(jj1::MAP_W) {
                    let c = l.cell(x, y);
                    row += if c & 0x8000 != 0 { "*" } else { "" };
                    let e = ((c >> 8) & 0x7F) as usize;
                    if e == 0 || e >= 0x7A {
                        row += &format!(" {:02x}/{:02x}----", c & 0xFF, e);
                    } else {
                        let t = l.templates[e];
                        row += &format!(
                            " {:02x}/{:02x}{:02x}{:02x}",
                            c & 0xFF,
                            e,
                            t.class(),
                            t.kind()
                        );
                    }
                }
                println!("{row}");
            }
        }
        "map" => {
            // map LEVEL_FILE: one character a cell (debugging). # solid, + partly solid, . open,
            // ~ open below the start water line, letters = event classes (legend at the end)
            let l = jj1::Level::load(dir).unwrap_or_else(|e| panic!("{e}"));
            let mut legend: Vec<(u8, u8, char)> = Vec::new();
            let water = l.water_level as usize / 32;
            for y in 0..jj1::MAP_H {
                let mut row = format!("{y:2} ");
                for x in 0..jj1::MAP_W {
                    let c = l.cell(x, y);
                    let t = (c & 0xFF) as usize;
                    let m = &l.masks[t * 8..t * 8 + 8];
                    let e = ((c >> 8) & 0x7F) as usize;
                    let ch = if e != 0 && e < 0x7A {
                        let tp = l.templates[e];
                        let k = (tp.class(), tp.kind());
                        match legend.iter().find(|(a, b, _)| (*a, *b) == k) {
                            Some(&(_, _, ch)) => ch,
                            None => {
                                let ch = (b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".get(legend.len()).copied().unwrap_or(b'?')) as char;
                                legend.push((k.0, k.1, ch));
                                ch
                            }
                        }
                    } else if e == 0x7A {
                        '^'
                    } else if m.iter().all(|&b| b == 0xFF) {
                        '#'
                    } else if m.iter().any(|&b| b != 0) {
                        '+'
                    } else if y >= water {
                        '~'
                    } else {
                        '.'
                    };
                    row.push(ch);
                }
                println!("{row}");
            }
            for (c, k, ch) in legend {
                println!("{ch} = class {c:02x} kind {k:02x}");
            }
        }
        "mask" => {
            // mask LEVEL_FILE TILE...: a tile's collision mask, # solid (debugging)
            let l = jj1::Level::load(dir).unwrap_or_else(|e| panic!("{e}"));
            for t in a[3..].iter().filter_map(|v| usize::from_str_radix(v, 16).ok()) {
                println!("tile {t:02x}");
                for y in 0..8 {
                    let row: String = (0..8)
                        .map(|x| if l.masks[t * 8 + y] >> x & 1 != 0 { "##" } else { ".." })
                        .collect();
                    println!("  {row}");
                }
            }
        }
        "sprites" => {
            // sprites SPRITES_FILE [MAINCHAR] N...: size of sprites N (hex, debugging)
            let common = a.get(3).filter(|v| v.contains('.')).map(Path::new);
            let s = jj1::Sprites::load(dir, common).unwrap_or_else(|e| panic!("{e}"));
            println!("{} sprites, {} offsets", s.sprites.len(), s.dx.len());
            for v in &a[3..] {
                if let Ok(n) = usize::from_str_radix(v, 16) {
                    match s.sprites.get(n).and_then(|x| x.as_ref()) {
                        Some(im) => println!("{n:02x}: {}x{}", im.w, im.h),
                        None => println!("{n:02x}: none"),
                    }
                }
            }
        }
        "anims" => {
            // anims LEVEL_FILE N...: animation records (hex numbers, debugging)
            let l = jj1::Level::load(dir).unwrap_or_else(|e| panic!("{e}"));
            for v in &a[3..] {
                if let Ok(k) = usize::from_str_radix(v, 16) {
                    let r = &l.anims[k * 64..k * 64 + 64];
                    let hex: Vec<String> = r.iter().map(|b| format!("{b:02x}")).collect();
                    println!("{k:02x}: {}", hex.join(" "));
                }
            }
        }
        "templates" => {
            // templates LEVEL_FILE: raw bytes of each event template in use (debugging)
            let l = jj1::Level::load(dir).unwrap_or_else(|e| panic!("{e}"));
            let mut used = BTreeMap::new();
            for x in 0..jj1::MAP_W {
                for y in 0..jj1::MAP_H {
                    let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
                    if e != 0 && e < 0x7A {
                        *used.entry(e).or_insert(0usize) += 1;
                    }
                }
            }
            for (e, n) in used {
                let t = l.templates[e];
                let hex: Vec<String> = t.raw.iter().map(|b| format!("{b:02x}")).collect();
                println!("{e:02x} x{n:<4} {}", hex.join(" "));
            }
        }
        "weapons" => {
            // weapons LEVEL_FILE: the weapon records (DE4Ch, 20 bytes each; debugging)
            let l = jj1::Level::load(dir).unwrap_or_else(|e| panic!("{e}"));
            for (i, r) in l.weapons.chunks(20).enumerate() {
                let hex: Vec<String> = r.iter().map(|b| format!("{b:02x}")).collect();
                println!("{i:02} {}", hex.join(" "));
            }
        }
        "poses" => {
            // poses LEVEL_FILE: the player's poses (E2ACh) and their animations (debugging)
            let l = jj1::Level::load(dir).unwrap_or_else(|e| panic!("{e}"));
            for a in 0..0x2C {
                let n = l.players[a * 2] as usize;
                let r = &l.anims[n * 64..n * 64 + 64];
                let f = r[6] as usize;
                println!("{a:02x} anim {n:02x} base {:02x} frames {f} sprites {:02x?} dx {:?} dy {:?}", r[5], &r[7..7 + f],
                    r[0x1A..0x1A + f].iter().map(|&v| v as i8).collect::<Vec<_>>(), r[0x2D..0x2D + f].iter().map(|&v| v as i8).collect::<Vec<_>>());
            }
        }
        "census" => {
            let mut c: BTreeMap<(u8, u8, bool), (usize, usize, String)> = BTreeMap::new();
            // cells of the special values 7Ah..7Fh (7Eh: hurts, seg5:4AF6): levels, cells
            let mut special: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
            for l in levels(dir, &mut |l| eprintln!("{l}")) {
                let mut seen = HashSet::new();
                let mut seen_sp = HashSet::new();
                for x in 0..jj1::MAP_W {
                    for y in 0..jj1::MAP_H {
                        let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
                        if e >= 0x7A {
                            let ent = special.entry(e).or_default();
                            ent.1 += 1;
                            if seen_sp.insert(e) {
                                ent.0 += 1;
                            }
                        }
                        if e == 0 || e >= 0x7A {
                            continue;
                        }
                        let t = l.templates[e];
                        let k = (t.class(), t.kind(), t.hp() > 0);
                        let ent = c.entry(k).or_insert((0, 0, String::new()));
                        ent.1 += 1;
                        if seen.insert(k) {
                            ent.0 += 1;
                            if ent.2.len() < 40 {
                                ent.2 += &format!("{}.{:03}@{},{} ", l.level, l.world, x, y);
                            }
                        }
                    }
                }
            }
            for (e, (nl, nc)) in special {
                println!("cell value {e:02X}h : {nl:3} levels {nc:5} cells");
            }
            for ((cl, k, h), (nl, nc, ex)) in c {
                println!(
                    "class {cl:3} kind {k:3} hp {} : {nl:3} levels {nc:5} cells  {ex}",
                    h as u8
                );
            }
        }
        "convert" => {
            let o = Options {
                jj1: dir.to_path_buf(),
                out: PathBuf::from(a.get(3).expect(USAGE)),
                prefix: opt("--prefix").unwrap_or_else(|| suggested_prefix(dir).into()),
                jj2: opt("--jj2").map(PathBuf::from),
                overwrite: a.iter().any(|x| x == "--overwrite"),
                scale: opt("--scale").map(|v| {
                    let (n, d) = v.split_once('/').unwrap_or((&v, "1"));
                    (n.parse().expect("--scale N/D"), d.parse().expect("--scale N/D"))
                }),
            };
            if let Err(e) = convert_dir(&o, &mut |l| println!("{l}")) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        _ => eprintln!("{USAGE}"),
    }
}
