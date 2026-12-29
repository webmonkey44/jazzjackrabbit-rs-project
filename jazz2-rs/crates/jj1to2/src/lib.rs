//! Converts Jazz Jackrabbit 1 levels to Jazz Jackrabbit 2 files (see README.md). The library behind the
//! `jj1to2` tool and the game's built-in converter.

pub mod convert;
pub mod geom;
pub mod j2;
pub mod jj1;
pub mod menu_palette;
pub mod scale;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What to convert, and where to
#[derive(Clone, Debug)]
pub struct Options {
    /// the JJ1 game folder (LEVEL*.*, BLOCKS.*, ...)
    pub jj1: PathBuf,
    /// where the JJ2 files go
    pub out: PathBuf,
    /// the output names' prefix (one per JJ1 release: `jj1` hhp94, `jj1x` the 1995 Holiday Hare)
    pub prefix: String,
    /// the JJ2 folder: its sprite colours are kept, and no output may take one of its file names
    pub jj2: Option<PathBuf>,
    /// write over files of the same names (a conversion done before)
    pub overwrite: bool,
    /// levels made num/den times bigger (JJ2 v1.24 files), see scale.rs
    pub scale: Option<(usize, usize)>,
}

/// What a conversion made
#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub levels: usize,
    pub episodes: Vec<String>,
}

/// Extended: a copy of a level for a dark episode (a type 0Bh level's dark version, `JJ1_DARK`, and the
/// levels before it): the links in `ren` (old name, copy's name) go to the copies
fn dark_copy(lv: &j2::Level, sc: &Option<String>, ren: &[(String, String)], dark: bool) -> (j2::Level, Option<String>) {
    let mut lv = lv.clone();
    let mut sc = sc.clone();
    for (from, to) in ren {
        if &lv.next == from {
            lv.next = to.clone();
        }
        if &lv.secret == from {
            lv.secret = to.clone();
        }
        if let Some(t) = sc.as_mut() {
            *t = t.replace(&format!("\"{from}\""), &format!("\"{to}\""));
        }
    }
    if dark {
        if let Some(t) = sc.as_mut() {
            *t = t.replace("const bool JJ1_DARK = false;", "const bool JJ1_DARK = true;");
        }
        lv.title = format!("{} (Dark)", lv.title).chars().take(31).collect();
    }
    (lv, sc)
}

fn write(p: &Path, d: impl AsRef<[u8]>) -> Result<(), String> {
    std::fs::write(p, d).map_err(|e| format!("{}: {e}", p.display()))
}

pub fn levels(dir: &Path, log: &mut dyn FnMut(&str)) -> Vec<jj1::Level> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<_> = rd
        .filter_map(|e| {
            let p = e.ok()?.path();
            let n = p.file_name()?.to_string_lossy().to_uppercase();
            if !n.starts_with("LEVEL") {
                return None;
            }
            match jj1::Level::load(&p) {
                Ok(l) => Some(l),
                Err(e) => {
                    log(&format!("skip: {e}"));
                    None
                }
            }
        })
        .collect();
    v.sort_by_key(|l| (l.world, l.level));
    v
}

/// case-insensitive file lookup
pub fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .map_or(false, |n| n.to_string_lossy().eq_ignore_ascii_case(name))
        })
}

/// (world, level) of the file LEVEL<level>.<world>; 99 = the episode's end
pub fn link(level: u8, world: u8) -> Option<(u16, u16)> {
    if level == 99 || world == 99 {
        None
    } else {
        Some((world as u16, level as u16))
    }
}

/// JJ2's sprite colours (palette entries) from the first readable .j2t in the JJ2 folder
fn ref_palette(jj2: &Path) -> Option<([[u8; 3]; 256], PathBuf)> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(jj2)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .map_or(false, |e| e.eq_ignore_ascii_case("j2t"))
        })
        .collect();
    v.sort();
    for p in v {
        let Ok(d) = std::fs::read(&p) else { continue };
        if d.len() < 262 {
            continue;
        }
        let n = u32::from_le_bytes(d[230..234].try_into().unwrap()) as usize;
        let mut z = flate2::read::ZlibDecoder::new(&d[262..(262 + n).min(d.len())]);
        let mut info = Vec::new();
        use std::io::Read;
        if z.read_to_end(&mut info).is_ok() && info.len() >= 1024 {
            let mut pal = [[0u8; 3]; 256];
            for i in 0..256 {
                pal[i] = [info[i * 4], info[i * 4 + 1], info[i * 4 + 2]];
            }
            return Some((pal, p));
        }
    }
    None
}

/// Episode picture `pic` of MENU.000, doubled (JJ1 shows it on a 320x200 screen, JJ2's episode
/// pictures are 304x354), in JJ2 menu colours and in its own
fn episode_picture(pics: &jj1::EpisodePictures, pic: usize) -> Option<j2::EpisodePicture> {
    let src = pics.pictures.get(pic)?;
    let (w, h) = (jj1::EPISODE_PIC_W, jj1::EPISODE_PIC_H);
    let near = |c: [u8; 3]| -> u8 {
        (1..256)
            .filter(|&j| menu_palette::MENU_PALETTE[j][3] == 255)
            .min_by_key(|&j| {
                let m = menu_palette::MENU_PALETTE[j];
                (0..3)
                    .map(|k| (c[k] as i32 - m[k] as i32).pow(2))
                    .sum::<i32>()
            })
            .unwrap() as u8
    };
    let map: Vec<u8> = pics.palette.iter().map(|&c| near(c)).collect();
    let (mut menu_indices, mut rgb) = (
        Vec::with_capacity(w * h * 4),
        Vec::with_capacity(w * h * 12),
    );
    for y in 0..h * 2 {
        for x in 0..w * 2 {
            let c = src[(y / 2) * w + x / 2] as usize;
            menu_indices.push(map[c]);
            rgb.extend(pics.palette[c]);
        }
    }
    Some(j2::EpisodePicture {
        width: (w * 2) as u32,
        height: (h * 2) as u32,
        menu_indices,
        rgb,
    })
}

/// Converts every level of the JJ1 game in `o.jj1` (with episodes, titles, pictures, songs, sounds and the
/// enemy scripts); `log` gets a line per level and episode
pub fn convert_dir(o: &Options, log: &mut dyn FnMut(&str)) -> Result<Summary, String> {
    let (out, prefix, jj2) = (o.out.as_path(), o.prefix.as_str(), o.jj2.as_deref());
    let o_scale = o.scale;
    let dir = o.jj1.as_path();
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    // a conversion done before (same prefix): refuse before writing anything, unless overwriting
    if !o.overwrite {
        let pre = prefix.to_lowercase();
        let earlier = std::fs::read_dir(out).ok().and_then(|r| {
            r.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_lowercase())
                .find(|n| {
                    (n.starts_with(&format!("{pre}w"))
                        && (n.ends_with(".j2l") || n.ends_with(".j2t")))
                        || *n == format!("{pre}engine.asc")
                })
        });
        if let Some(n) = earlier {
            return Err(format!("refusing: {} already has {n} (converted before with prefix {prefix}; overwrite to convert again)", out.display()));
        }
    }
    // names JJ2 already uses
    let taken: HashSet<String> = jj2
        .filter(|_| !o.overwrite)
        .and_then(|d| std::fs::read_dir(d).ok())
        .map(|r| {
            r.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    let check = |n: &str| -> Result<(), String> {
        if taken.contains(&n.to_lowercase()) {
            return Err(format!(
                "refusing: {n} is a file name the JJ2 folder already uses (choose another prefix)"
            ));
        }
        Ok(())
    };
    let pal = match jj2.and_then(ref_palette) {
        Some((p, from)) => {
            log(&format!("JJ2 sprite colours from {}", from.display()));
            Some(p)
        }
        None => None,
    };
    let ls = levels(dir, log);
    if ls.is_empty() {
        return Err(format!("{}: no JJ1 levels (LEVEL*.*) here", dir.display()));
    }
    let have: HashSet<(u16, u16)> = ls.iter().map(|l| (l.world, l.level)).collect();
    let types: HashMap<(u16, u16), u8> = ls.iter().map(|l| ((l.world, l.level), l.level_type)).collect();
    let mut nexts: HashMap<(u16, u16), (u16, u16)> = HashMap::new();
    let mut bosses: Vec<((u16, u16), String, j2::Level, Option<String>)> = Vec::new();
    // the other levels as written, for the planet episodes' copies
    let mut plain: HashMap<(u16, u16), (String, j2::Level, Option<String>)> = HashMap::new();
    // every level as written, bosses too, for the dark episodes' copies
    let mut written: HashMap<(u16, u16), (j2::Level, Option<String>)> = HashMap::new();
    // each level's episode (E1D8h, which picks SOUNDS.00e): the
    // episodes start at these worlds (seg2:67F5) and keep their
    // number along the next-level and secret-level links
    let mut links: HashMap<(u16, u16), Vec<(u16, u16)>> = HashMap::new();
    for l in &ls {
        let v = links.entry((l.world, l.level)).or_default();
        v.extend(link(l.next_world, l.next_level));
        v.extend(
            (1..0x7A)
                .map(|e| l.templates[e])
                .filter(|t| t.class() == 41)
                .filter_map(|t| link(t.p16(), t.p17())),
        );
    }
    let mut episode_of: HashMap<(u16, u16), u16> = HashMap::new();
    for (e, w) in [0u16, 3, 6, 9, 12, 15, 30, 33, 36, 50].iter().enumerate() {
        let mut todo = vec![(*w, 0u16)];
        while let Some(k) = todo.pop() {
            if !have.contains(&k) || episode_of.contains_key(&k) {
                continue;
            }
            episode_of.insert(k, e as u16);
            todo.extend(links.get(&k).into_iter().flatten().copied());
        }
    }
    // titles as JJ1 shows them: "<planet> level <n>" (show_loading_title, seg2:0DD5), "boss level"
    // for the Guardian worlds, "secret level" for a level only a warp leads to
    let ep_names: Vec<String> = jj1::episode_names(dir, find)
        .unwrap_or_default()
        .iter()
        .map(|n| jj1::title_case(n))
        .collect();
    // the Holiday Hare entry: the 1994 levels are planet Holidaius, the 1995 edition's are its own
    let holiday = match jj1::planet_name(dir, 50, find).as_deref() {
        Some("HOLIDAIUS") => " '94",
        Some(_) => " '95",
        None => "",
    };
    let ep_name = |e: usize| {
        ep_names.get(e).map(|n| {
            if e == 9 {
                format!("{n}{holiday}")
            } else {
                n.clone()
            }
        })
    };
    let next_targets: HashSet<(u16, u16)> = ls
        .iter()
        .filter_map(|l| link(l.next_world, l.next_level))
        .collect();
    let warp_targets: HashSet<(u16, u16)> = links
        .values()
        .flatten()
        .copied()
        .filter(|k| !next_targets.contains(k))
        .collect();
    let level_title = |l: &jj1::Level| -> String {
        let k = (l.world, l.level);
        let planet = jj1::planet_name(dir, l.world, find).map(|p| jj1::title_case(&p));
        let t = match planet {
            Some(p) if p.to_lowercase().starts_with("guard") => {
                match episode_of.get(&k).and_then(|&e| ep_name(e as usize)) {
                    Some(e) => format!("Boss Level: {e}"),
                    None => "Boss Level".to_string(),
                }
            }
            Some(p) if warp_targets.contains(&k) => format!("{p} Secret Level"),
            Some(p) => format!("{p} Level {}", l.level + 1),
            None => format!("JJ1 {} - {}", l.world, l.level),
        };
        t.chars().take(31).collect()
    };
    let mut summary = Summary::default();
    let mut wavs: HashSet<String> = HashSet::new();
    for l in &ls {
        let next = link(l.next_world, l.next_level).filter(|n| have.contains(n));
        // a level-warp object (class 41) names a secret level
        let secret = (1..0x7A)
            .map(|e| l.templates[e])
            .find(|t| t.class() == 41)
            .and_then(|t| link(t.p16(), t.p17()))
            .filter(|n| have.contains(n));
        let bname = if l.blocks.chars().all(|c| c.is_ascii_digit())
            && !l.blocks.is_empty()
            && l.blocks != "999"
        {
            format!("BLOCKS.{}", l.blocks)
        } else {
            format!("BLOCKS.{:03}", l.world)
        };
        let Some(bp) = find(dir, &bname) else {
            log(&format!("LEVEL{}.{:03}: no {bname}", l.level, l.world));
            continue;
        };
        let b = match jj1::Blocks::load(&bp) {
            Ok(b) => b,
            Err(e) => {
                log(&format!("{e}"));
                continue;
            }
        };
        // sprites: MAINCHAR.000 under SPRITES.<world>
        let spr = find(dir, &format!("SPRITES.{:03}", l.world)).and_then(|sp| {
            match jj1::Sprites::load(&sp, find(dir, "MAINCHAR.000").as_deref()) {
                Ok(s) => Some(s),
                Err(e) => {
                    log(&format!("{e}"));
                    None
                }
            }
        });
        let n = convert::names(&prefix, l.world, l.level);
        check(&format!("{n}.j2l"))?;
        check(&format!("{n}.j2t"))?;
        // the sound slots the level's templates name (obj[15h]),
        // and those of the weapons they fire (obj[0Ch]: the shot
        // +13h, the impact +11h)
        let ep = episode_of.get(&(l.world, l.level)).copied().unwrap_or(0);
        let mut sounds = vec![String::new(); 33];
        let mut want = Vec::new();
        for x in 0..256 {
            for y in 0..64 {
                let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
                if e == 0 || e >= 0x7A {
                    continue;
                }
                let t = &l.templates[e].raw;
                want.push(t[0x15] as usize);
                if t[0x0D] > 0 || t[4] == 8 {
                    let w = t[0x0C] as usize & 0x1F;
                    want.push(l.weapons[w * 0x14 + 0x13] as usize);
                    want.push(l.weapons[w * 0x14 + 0x11] as usize);
                }
            }
        }
        want.sort();
        want.dedup();
        for s in want {
            if s == 0 || s > 32 || !sounds[s].is_empty() {
                continue;
            }
            let (nm, rate) = &l.sounds[s - 1];
            if nm.trim().is_empty() || *rate == 0 {
                continue;
            }
            let f = format!("{prefix}s{ep}_{}_{rate}.wav", nm.trim()).to_lowercase();
            if !wavs.contains(&f) {
                match jj1::sound(dir, ep, nm.trim(), find) {
                    Some(pcm) => {
                        check(&f)?;
                        write(&out.join(&f), &jj1::wav(&pcm, *rate as u32))?;
                        wavs.insert(f.clone());
                    }
                    None => {
                        log(&format!(
                            "LEVEL{}.{:03}: sound {s} {nm:?} not in SOUNDS.00{ep}",
                            l.level, l.world
                        ));
                        continue;
                    }
                }
            }
            sounds[s] = f;
        }
        let title = level_title(l);
        // a boss level: a class 8 actor with 10 or more hit points and a
        // behaviour on the map (the boss rush; HARP has one with 1, and
        // Battleships' still class 8 objects, behaviour 0, are no boss)
        let boss = (0..jj1::MAP_W).any(|x| {
            (0..jj1::MAP_H).any(|y| {
                let e = ((l.cell(x, y) >> 8) & 0x7F) as usize;
                e != 0 && e < 0x7A && l.templates[e].class() == 8 && l.templates[e].hp() >= 10 && l.templates[e].kind() != 0
            })
        });
        let o = convert::convert(
            l,
            &b,
            spr.as_ref(),
            pal.as_ref(),
            &prefix,
            next,
            secret,
            &sounds,
            &title,
        );
        let mut scale_edits = Vec::new();
        let mut scale_shots = Vec::new();
        // what was written, for the boss rush's copies (a scaled set's are scaled too)
        let mut scaled_level = None;
        let mut final_script = None;
        if let Some((num, den)) = o_scale {
            let shots = scale::shot_edits(&o.level);
            let mut edits = scale::boss_edits(l);
            edits.extend(shots.iter().copied());
            let sc = scale::scale(&o.level, &o.tiles, num, den, &edits, &scale::sign_cells(l), &scale::button_rects(l, spr.as_ref())).map_err(|e| format!("{n}: {e}"))?;
            scale_edits = sc.edits.clone();
            // split levels have no edit table: their cells break one by one
            scale_shots = if sc.edits.is_empty() { Vec::new() } else { shots };
            let ts = j2::tileset_v(&o.tileset_title, &o.palette, &sc.tiles, true);
            write(&out.join(format!("{n}.j2l")), j2::level(&sc.level))?;
            write(&out.join(format!("{n}.j2t")), &ts)?;
            log(&format!("{n}: scaled {num}/{den}, {} tiles, {} animated", sc.tiles.len(), sc.level.anims.len()));
            scaled_level = Some(sc.level);
        } else {
            write(&out.join(format!("{n}.j2l")), &o.j2l)?;
            write(&out.join(format!("{n}.j2t")), &o.j2t)?;
        }
        if let Some(sc) = &o.j2as {
            check(&format!("{n}.j2as"))?;
            let sc = match o_scale {
                Some((num, den)) => scale::script(sc, l, num, den, &scale_edits, &scale_shots),
                None => scale::shot_script(sc, &scale::shot_edits(&o.level)),
            };
            write(&out.join(format!("{n}.j2as")), &sc)?;
            final_script = Some(sc);
            let en = format!("{prefix}engine.asc");
            check(&en)?;
            write(&out.join(&en), convert::ENGINE)?;
        }
        if let Some(a) = &o.j2a {
            check(&format!("{n}.j2a"))?;
            write(&out.join(format!("{n}.j2a")), a)?;
        }
        if let Some(mn) = convert::music_name(&prefix, &l.texts[0]) {
            check(&mn)?;
            match find(dir, l.texts[0].trim()) {
                Some(src) => {
                    if !out.join(&mn).exists() {
                        std::fs::copy(&src, out.join(&mn)).map_err(|e| format!("{mn}: {e}"))?;
                    }
                }
                None => log(&format!(
                    "LEVEL{}.{:03}: song {} not in {}",
                    l.level,
                    l.world,
                    l.texts[0],
                    dir.display()
                )),
            }
        }
        log(&format!(
            "{n} \"{title}\": LEVEL{}.{:03} + {bname} -> next {:?}{}",
            l.level,
            l.world,
            next.map(|(w, v)| convert::names(&prefix, w, v)),
            o.notes
                .iter()
                .map(|s| format!("\n    {s}"))
                .collect::<String>()
        ));
        summary.levels += 1;
        let lv = scaled_level.unwrap_or(o.level);
        written.insert((l.world, l.level), (lv.clone(), final_script.clone()));
        if boss {
            bosses.push(((l.world, l.level), title.clone(), lv, final_script));
        } else {
            plain.insert((l.world, l.level), (title.clone(), lv, final_script));
        }
        if let Some(nx) = next {
            nexts.insert((l.world, l.level), nx);
        }
    }
    // the boss rush: every boss level in the order they are met, each one's next the
    // following boss (copies <prefix>bossWWlL of the .j2l and .j2as; the
    // tile set, sprites and music stay the level's own)
    // (as they are met: by JJ1 episode, then by step along the level chain
    // from the episode's first level; others after, in world order)
    let mut met: HashMap<(u16, u16), (u16, usize)> = HashMap::new();
    {
        let targets: HashSet<(u16, u16)> = nexts.values().copied().collect();
        let mut starts: Vec<(u16, u16)> = nexts.keys().copied().filter(|k| k.1 == 0 && !targets.contains(k)).collect();
        starts.sort();
        for r in starts {
            let ep = episode_of.get(&r).copied().unwrap_or(u16::MAX - 1);
            let mut k = r;
            let mut step = 0;
            while !met.contains_key(&k) {
                met.insert(k, (ep, step));
                step += 1;
                match nexts.get(&k) {
                    Some(n) => k = *n,
                    None => break,
                }
            }
        }
    }
    bosses.sort_by_key(|b| (met.get(&b.0).copied().unwrap_or((u16::MAX, 0)), b.0));
    let rush = |k: (u16, u16)| convert::names(&format!("{prefix}boss"), k.0, k.1);
    for i in 0..bosses.len() {
        let next = bosses.get(i + 1).map_or("endepis".to_string(), |b| rush(b.0));
        let (k, title, lv, sc) = &mut bosses[i];
        let n = rush(*k);
        lv.next = next;
        lv.secret = String::new();
        lv.title = format!("Boss Rush {}: {title}", i + 1);
        check(&format!("{n}.j2l"))?;
        write(&out.join(format!("{n}.j2l")), &j2::level(lv))?;
        if let Some(sc) = sc {
            check(&format!("{n}.j2as"))?;
            write(&out.join(format!("{n}.j2as")), sc.as_bytes())?;
        }
    }
    // a scaled set's episodes: named "<name> x1.5" and listed after the unscaled ones
    let (tag, pos) = match o_scale {
        Some((n, d)) if n != d => {
            let t = format!("{:.2}", n as f64 / d as f64);
            (format!(" x{}", t.trim_end_matches('0').trim_end_matches('.')), 50)
        }
        _ => (String::new(), 0),
    };
    if let Some(b) = bosses.first() {
        let en = format!("{prefix}bossrush");
        let title = format!("Jazz 1: Boss Rush{tag}");
        log(&format!(
            "{en} \"{title}\": {}",
            bosses.iter().map(|b| rush(b.0)).collect::<Vec<_>>().join(" > ")
        ));
        check(&format!("{en}.j2e"))?;
        // after the episodes of its set (and Holiday Hare '95, converted on its own)
        write(&out.join(format!("{en}.j2e")), j2::episode(&title, 100 + 20 + pos, &rush(b.0), None))?;
    }
    // planet episodes: each planet's two levels on their own (copies
    // <prefix>planetWWlL; a secret level of the planet comes along and
    // leads back into it), in the order they are met, after the boss rush
    let mut planets: Vec<u16> = plain
        .keys()
        .filter(|k| k.1 == 0 && nexts.get(k) == Some(&(k.0, 1)) && plain.contains_key(&(k.0, 1)))
        .map(|k| k.0)
        .collect();
    planets.sort_by_key(|w| (met.get(&(*w, 0)).copied().unwrap_or((u16::MAX, 0)), *w));
    let pc = |k: (u16, u16)| convert::names(&format!("{prefix}planet"), k.0, k.1);
    for (i, w) in planets.iter().enumerate() {
        let w = *w;
        let mut keys: Vec<(u16, u16)> = plain.keys().copied().filter(|k| k.0 == w).collect();
        keys.sort();
        let mut copies: Vec<((u16, u16), j2::Level, Option<String>)> = Vec::new();
        for k in &keys {
            let (_, lv, sc) = &plain[k];
            let mut lv = lv.clone();
            let mut sc = sc.clone();
            lv.next = match nexts.get(k) {
                Some(n) if n.0 == w && keys.contains(n) => pc(*n),
                _ => "endepis".to_string(),
            };
            for s in keys.iter().filter(|s| s.1 >= 2) {
                let (from, to) = (convert::names(&prefix, s.0, s.1), pc(*s));
                if lv.secret == from {
                    lv.secret = to.clone();
                }
                if let Some(t) = sc.as_mut() {
                    *t = t.replace(&format!("\"{from}\""), &format!("\"{to}\""));
                }
            }
            // a secret elsewhere (another planet, a boss) would leave the
            // episode: its warp ends the level instead
            if !lv.secret.is_empty() && !lv.secret.starts_with(&format!("{prefix}planet")) {
                if let Some(t) = sc.as_mut() {
                    *t = t.replace(&format!("JJ1_SECRET = {{\"{}\"}}", lv.secret), "JJ1_SECRET = {}");
                }
                lv.secret = String::new();
            }
            let n = pc(*k);
            check(&format!("{n}.j2l"))?;
            write(&out.join(format!("{n}.j2l")), &j2::level(&lv))?;
            if let Some(sc) = &sc {
                check(&format!("{n}.j2as"))?;
                write(&out.join(format!("{n}.j2as")), sc.as_bytes())?;
            }
            copies.push((*k, lv, sc));
        }
        let planet = jj1::planet_name(dir, w, find).map(|p| jj1::title_case(&p)).unwrap_or_else(|| format!("World {w}"));
        let en = format!("{prefix}planet{w:02}");
        let title = format!("Jazz 1: {planet}{tag}");
        log(&format!("{en} \"{title}\": {}", keys.iter().map(|k| pc(*k)).collect::<Vec<_>>().join(", ")));
        check(&format!("{en}.j2e"))?;
        write(&out.join(format!("{en}.j2e")), j2::episode(&title, 100 + 21 + pos + i as u32, &pc((w, 0)), None))?;
        // Extended: a planet with a type 0Bh level (Lagunicus) gets a dark version too, its copies <name>d
        if keys.iter().any(|k| types.get(k) == Some(&0x0B)) {
            let ren: Vec<(String, String)> = keys.iter().map(|k| (pc(*k), format!("{}d", pc(*k)))).collect();
            for (k, lv, sc) in &copies {
                let (lv, sc) = dark_copy(lv, sc, &ren, types.get(k) == Some(&0x0B));
                let n = format!("{}d", pc(*k));
                check(&format!("{n}.j2l"))?;
                write(&out.join(format!("{n}.j2l")), &j2::level(&lv))?;
                if let Some(sc) = &sc {
                    check(&format!("{n}.j2as"))?;
                    write(&out.join(format!("{n}.j2as")), sc.as_bytes())?;
                }
            }
            let en = format!("{en}d");
            let title = format!("Jazz 1: {planet} (Dark){tag}");
            log(&format!("{en} \"{title}\": {}", keys.iter().map(|k| format!("{}d", pc(*k))).collect::<Vec<_>>().join(", ")));
            check(&format!("{en}.j2e"))?;
            write(&out.join(format!("{en}.j2e")), j2::episode(&title, 100 + 21 + pos + i as u32, &format!("{}d", pc((w, 0))), None))?;
        }
    }
    // episodes: chains from levels no other level leads to
    let targets: HashSet<(u16, u16)> = nexts.values().copied().collect();
    let mut roots: Vec<(u16, u16)> = ls
        .iter()
        .map(|l| (l.world, l.level))
        .filter(|k| k.1 == 0 && !targets.contains(k) && nexts.contains_key(k))
        .collect();
    roots.sort();
    let pics = match jj1::EpisodePictures::load(dir, find) {
        Ok(p) => Some(p),
        Err(e) => {
            log(&format!("episode pictures: {e}"));
            None
        }
    };
    for (i, r) in roots.iter().enumerate() {
        let mut chain = vec![*r];
        while let Some(n) = nexts.get(chain.last().unwrap()) {
            if chain.contains(n) {
                break;
            }
            chain.push(*n);
        }
        let en = format!("{prefix}ep{:02}", i + 1);
        let first = convert::names(&prefix, r.0, r.1);
        // the JJ1 episode the chain starts in: its name and its picture in the episode list
        let e = episode_of.get(r).map(|&e| e as usize);
        let base = e.and_then(ep_name).unwrap_or_else(|| format!("Jazz 1: worlds {}-{}", r.0, chain.last().unwrap().0));
        // the menu order: the episodes, Holiday Hare '94, then '95 (converted from another game, it
        // would share the first episode's place)
        let slot = if base.starts_with("Holiday Hare '95") {
            10
        } else if base.starts_with("Holiday Hare") {
            9
        } else {
            (i as u32).min(8)
        };
        let title = base + &tag;
        let picture = e
            .zip(pics.as_ref())
            .and_then(|(e, p)| episode_picture(p, e));
        summary.episodes.push(title.clone());
        log(&format!(
            "{en} \"{title}\": {}",
            chain
                .iter()
                .map(|(w, l)| convert::names(&prefix, *w, *l))
                .collect::<Vec<_>>()
                .join(" > ")
        ));
        check(&format!("{en}.j2e"))?;
        write(
            &out.join(format!("{en}.j2e")),
            j2::episode(&title, 100 + pos + slot, &first, picture.as_ref()),
        )?;
        // Extended: an episode with a type 0Bh level (Lagunicus) gets a dark version too: copies <name>d of
        // its levels up to the last such level (and their secret levels on those planets), the rest shared
        if let Some(j) = chain.iter().rposition(|k| types.get(k) == Some(&0x0B)) {
            let worlds: HashSet<u16> = chain[..=j].iter().map(|k| k.0).collect();
            let mut set: Vec<(u16, u16)> = chain[..=j].to_vec();
            let mut todo = set.clone();
            while let Some(k) = todo.pop() {
                for t in links.get(&k).into_iter().flatten() {
                    if worlds.contains(&t.0) && !set.contains(t) && have.contains(t) {
                        set.push(*t);
                        todo.push(*t);
                    }
                }
            }
            if let Some(k) = set.iter().find(|k| !written.contains_key(k)) {
                log(&format!("{en}: no dark version ({} was not written)", convert::names(&prefix, k.0, k.1)));
            } else {
                let name = |k: &(u16, u16)| convert::names(&prefix, k.0, k.1);
                let ren: Vec<(String, String)> = set.iter().map(|k| (name(k), format!("{}d", name(k)))).collect();
                for k in &set {
                    let (lv, sc) = &written[k];
                    let (lv, sc) = dark_copy(lv, sc, &ren, types.get(k) == Some(&0x0B));
                    let n = format!("{}d", name(k));
                    check(&format!("{n}.j2l"))?;
                    write(&out.join(format!("{n}.j2l")), &j2::level(&lv))?;
                    if let Some(sc) = &sc {
                        check(&format!("{n}.j2as"))?;
                        write(&out.join(format!("{n}.j2as")), sc.as_bytes())?;
                    }
                }
                let den = format!("{en}d");
                let dtitle = format!("{} (Dark){tag}", title.strip_suffix(tag.as_str()).unwrap_or(&title));
                log(&format!("{den} \"{dtitle}\": {}d > ...", first));
                check(&format!("{den}.j2e"))?;
                write(&out.join(format!("{den}.j2e")), j2::episode(&dtitle, 100 + pos + slot, &format!("{first}d"), picture.as_ref()))?;
            }
        }
    }
    Ok(summary)
}

/// The prefix a JJ1 release's files should get (see README.md): `jj1x` for the 1995 Holiday Hare (worlds 50+
/// on a planet other than Holidaius, without the main game), else `jj1`
pub fn suggested_prefix(dir: &Path) -> &'static str {
    if find(dir, "LEVEL0.000").is_some() {
        return "jj1";
    }
    match jj1::planet_name(dir, 50, find).as_deref() {
        Some(p) if p != "HOLIDAIUS" => "jj1x",
        _ => "jj1",
    }
}
