//! geomodel: makes the converter's tunnel mouth model (jj1to2/src/geom.rs).
//!
//!   geomodel label --jj1 DIR --jj2 DIR --base GAME --work WORK [--prefix P]
//!                  [--threads N] [--levels a,b] > labels.txt
//!     Converts the JJ1 levels once per bevel (JJ1_BEVEL=k), each into its
//!     own game dir under WORK (Content and the packed animations shared
//!     with GAME, read only), then tries every mouth in JJ2 with each: a
//!     walk in, two jumps into it from below, one under its ceiling, a
//!     jump from the floor outside, and the walk back out. One line per
//!     mouth and bevel: the mouth, its window, the tries made and passed.
//!
//!   geomodel label ... --model > eval.txt
//!     The same tries on the converter's own conversion (its shipped model)
//!     only, bevel column 4: compare with the labels' bevel 0 (the fixed one).
//!
//!   geomodel train labels.txt [--hidden N] [--epochs N] [--balanced]
//!                  [--threshold T] [--safe-threshold T] [--out FILE]
//!     Two passes: a detector (which bevel) and a safety model per bigger
//!     bevel (does it keep every try the fixed one passes); the converter
//!     takes the detector's bevel and steps it down while its safety model
//!     says no.
//!     Labels each mouth with the smallest bevel that gets the most tries
//!     through (0, the fixed bevel, unless a bigger one does better) and
//!     trains the model; prints a confusion table on held-out levels
//!     (every fifth) and writes the model trained on all of them.
//!
//!   geomodel survey --game GAME [--levels a,b] [--threads N] > survey.txt
//!     The converted levels as JJ2 has them: every slope or stair run (64
//!     pixels of floor with room above, not flat) walked and run across
//!     both ways, every destructible tile shot at from a floor beside it.
//!     One line per try that fails (with the run's steps), then totals.
//!
//! Probes are runs of the Rust port (the same as the C++, lockstep).

use jazz2_core::actors::player::Player;
use jazz2_core::game::{seeded_rng, LevelInit, LevelLoader};
use jazz2_core::level::{action, frame::TestInput, Level};
use jazz2_core::tiles::{Aabb, TileCollisionParams};
use jj1to2::geom::{self, Model, BEVELS};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};


fn arg(a: &[String], k: &str) -> Option<String> {
    a.iter().position(|v| v == k).and_then(|i| a.get(i + 1).cloned())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match a.get(1).map(|s| s.as_str()) {
        Some("label") => label(&a),
        Some("train") => train(&a),
        Some("survey") => survey(&a),
        Some("headroom") => headroom(&a),
        Some("actors") => actors(&a),
        Some("oneway") => oneway(&a),
        Some("predict") => {
            // predict MODEL LABELS: each mouth and the bevel the model picks
            let m = geom::Models::from_text(&std::fs::read_to_string(&a[2]).expect("model")).expect("model format");
            let mut seen = std::collections::HashSet::new();
            for l in std::fs::read_to_string(&a[3]).expect("labels").lines() {
                let v: Vec<&str> = l.split_whitespace().collect();
                if v.len() < 8 || !seen.insert(v[..5].join(" ")) {
                    continue;
                }
                if let Some(w) = geom::unhex(v[7]) {
                    println!("{} {}", v[..5].join(" "), m.choose(&w));
                }
            }
        }
        _ => {
            eprintln!("usage: geomodel label|train ... (see the source's header)");
            std::process::exit(2);
        }
    }
}

#[derive(Clone)]
struct Mouth {
    level: String,
    x: i32,
    y0: i32,
    y1: i32,
    d: i32,
    top: bool,
    bottom: bool,
    win: String,
}

fn link(from: &Path, to: &Path) {
    if !to.exists() {
        let _ = std::os::unix::fs::symlink(from, to);
    }
}

/// WORK/vK: Source = the conversion with JJ1_BEVEL=K (K = BEVELS.len():
/// WORK/vm, the converter's own choice, its shipped model), Cache = its import
/// (real Episodes and Tilesets; Source.pak/idx, Shaders, Content linked)
fn variant(a: &[String], k: usize, work: &Path, base: &Path) -> PathBuf {
    let jj1 = arg(a, "--jj1").expect("--jj1");
    let jj2 = arg(a, "--jj2").expect("--jj2");
    let prefix = arg(a, "--prefix").unwrap_or_else(|| "jj1".into());
    let dir = if k < BEVELS.len() { work.join(format!("v{k}")) } else { work.join("vm") };
    if dir.join("done").exists() {
        return dir;
    }
    let src = dir.join("Source");
    std::fs::create_dir_all(&src).unwrap();
    let conv = std::env::current_exe().unwrap().with_file_name("jj1to2");
    let mut c = std::process::Command::new(&conv);
    c.args(["convert", &jj1, src.to_str().unwrap(), "--jj2", &jj2, "--prefix", &prefix, "--overwrite"]);
    if k < BEVELS.len() {
        c.env("JJ1_BEVEL", k.to_string());
    }
    if k == 0 {
        let m = work.join("mouths.txt");
        let _ = std::fs::remove_file(&m);
        c.env("JJ1_GEOM_OUT", &m);
    }
    let st = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().expect("jj1to2");
    assert!(st.success(), "jj1to2 convert failed");
    let cache = dir.join("Cache");
    std::fs::create_dir_all(cache.join("Episodes")).unwrap();
    std::fs::create_dir_all(cache.join("Tilesets")).unwrap();
    for n in ["Source.pak", "Source.idx", "Shaders"] {
        link(&base.join("Cache").join(n), &cache.join(n));
    }
    link(&base.join("Content"), &dir.join("Content"));
    jazz2_core::content::import::convert::convert_levels(&src, &cache, false, &mut |_| {}).expect("import");
    std::fs::write(dir.join("done"), "").unwrap();
    dir
}

fn read_mouths(p: &Path) -> Vec<Mouth> {
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let v: Vec<&str> = l.split_whitespace().collect();
            if v.len() != 8 {
                return None;
            }
            Some(Mouth {
                level: v[0].into(),
                x: v[1].parse().ok()?,
                y0: v[2].parse().ok()?,
                y1: v[3].parse().ok()?,
                d: v[4].parse().ok()?,
                top: v[5] == "1",
                bottom: v[6] == "1",
                win: v[7].into(),
            })
        })
        .collect()
}

fn player_pos(lvl: &mut Level) -> Option<(f32, f32)> {
    let id = *lvl.players.first()?;
    let b = lvl.actor(id)?.base();
    Some((b.pos.x, b.pos.y))
}

/// the player stopped, at full health, at (x, y), and nothing else left
/// in the level (enemies would carry what one try did into the next: the
/// tries are about the geometry)
fn place(lvl: &mut Level, x: f32, y: f32) {
    let players = lvl.players.clone();
    for a in lvl.actors.clone() {
        if !players.contains(&a) {
            if let Some(act) = lvl.actor(a) {
                act.base_mut().state |= jazz2_core::actors::state::IS_DESTROYED;
            }
        }
    }
    let Some(&id) = lvl.players.first() else { return };
    if let Some(mut p) = lvl.take_actor(id) {
        if let Some(pl) = p.as_any().downcast_mut::<Player>() {
            pl.base.speed = Default::default();
            pl.base.external_force = Default::default();
            pl.base.internal_force_y = 0.0;
            pl.base.health = pl.base.health.max(3);
            pl.lives = 99;
            pl.warp_to_position_fast(lvl, jazz2_core::actors::Vec2::new(x, y));
            pl.base.speed = Default::default();
        }
        lvl.put_actor(id, p);
    }
}

/// room for the player's box (legacy: 20 wide, y-8..y+20) at (x, y)
fn fits(lvl: &Level, x: f32, y: f32) -> bool {
    let mut p = TileCollisionParams { downwards: true, ..Default::default() };
    lvl.tile_map.is_box_empty(&Aabb { l: x - 10.0, t: y - 8.0, r: x + 10.0, b: y + 20.0 }, &mut p)
}

/// first solid pixel row at column x from y down (to y + n), if any
fn floor_below(lvl: &Level, x: f32, y: f32, n: i32) -> Option<f32> {
    (0..n).map(|k| y + k as f32).find(|&yy| {
        let mut p = TileCollisionParams { downwards: true, ..Default::default() };
        !lvl.tile_map.is_box_empty(&Aabb { l: x - 1.0, t: yy, r: x + 1.0, b: yy + 1.0 }, &mut p)
    })
}

/// runs `frames` frames holding `bits` (`jump_for`: jump held the first so many)
fn run(lvl: &mut Level, frames: i32, bits: u64, jump_for: i32) -> Option<(f32, f32)> {
    let tf = lvl.test_frame;
    let mut input = TestInput::default();
    input.spans.push((tf, tf + frames + 1, bits));
    if jump_for > 0 {
        input.spans.push((tf, tf + jump_for, bits | 1 << action::JUMP));
    }
    for _ in 0..frames {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lvl.run_frame(&input, 1.0)));
        if r.is_err() {
            return None;
        }
        lvl.level_change = None;
        lvl.next_level_type = jazz2_core::level::exit_type::NONE;
    }
    player_pos(lvl)
}

/// the tries at one mouth: (made, passed) bit sets
fn probe(lvl: &mut Level, m: &Mouth) -> (u8, u8) {
    let (x, y0, y1, d) = (m.x as f32 + if m.d < 0 { 1.0 } else { 0.0 }, m.y0 as f32, m.y1 as f32, m.d as f32);
    let dir = if m.d > 0 { 1u64 << action::RIGHT } else { 1u64 << action::LEFT };
    let back = if m.d > 0 { 1u64 << action::LEFT } else { 1u64 << action::RIGHT };
    let inside = |p: Option<(f32, f32)>| p.is_some_and(|(px, py)| (px - x) * d >= 14.0 && py >= y0 - 10.0 && py <= y1);
    let mut tries: Vec<(f32, f32, u64, i32, bool)> = Vec::new(); // start x, y, bits, jump frames, inward
    // 0 walk in from a floor outside near the tunnel's floor
    let xo = x - d * 16.0;
    match floor_below(lvl, xo, y0, (y1 - y0) as i32 + 16) {
        Some(f) if f >= y1 - 4.0 => tries.push((xo, f - 21.0, dir, 0, true)),
        _ => tries.push((f32::NAN, 0.0, 0, 0, true)),
    }
    // 1, 2 from below the floor's edge, in the air
    for k in [10.0, 4.0] {
        if m.bottom {
            tries.push((x - d * 14.0, y1 - 20.0 + k, dir, 0, true));
        } else {
            tries.push((f32::NAN, 0.0, 0, 0, true));
        }
    }
    // 3 head above the ceiling's edge, in the air
    if m.top {
        tries.push((x - d * 14.0, y0 + 2.0, dir, 0, true));
    } else {
        tries.push((f32::NAN, 0.0, 0, 0, true));
    }
    // 4 a jump from a floor below outside
    let xj = x - d * 20.0;
    match floor_below(lvl, xj, y1, 100) {
        Some(f) if m.bottom && f > y1 + 8.0 => tries.push((xj, f - 21.0, dir, 20, true)),
        _ => tries.push((f32::NAN, 0.0, 0, 0, true)),
    }
    // 5 back out from inside
    tries.push((x + d * 24.0, y1 - 21.0, back, 0, false));
    let (mut made, mut passed) = (0u8, 0u8);
    for (i, &(sx, sy, bits, jump, inward)) in tries.iter().enumerate() {
        if !sx.is_finite() || !fits(lvl, sx, sy) {
            continue;
        }
        place(lvl, sx, sy);
        if run(lvl, 1, 0, 0).is_none() {
            continue;
        }
        place(lvl, sx, sy);
        let end = run(lvl, if jump > 0 { 60 } else { 45 }, bits, jump);
        made |= 1 << i;
        let ok = if inward { inside(end) } else { end.is_some_and(|(px, _)| (x - px) * d >= 14.0) };
        passed |= (ok as u8) << i;
    }
    (made, passed)
}

fn label(a: &[String]) {
    let work = PathBuf::from(arg(a, "--work").expect("--work"));
    let base = PathBuf::from(arg(a, "--base").expect("--base"));
    let threads: usize = arg(a, "--threads").and_then(|v| v.parse().ok()).unwrap_or(3);
    // --model: probe the shipped model's conversion only (lines say bevel 4)
    let ks: Vec<usize> = if a.iter().any(|v| v == "--model") { vec![BEVELS.len()] } else { (0..BEVELS.len()).collect() };
    if ks[0] == BEVELS.len() {
        variant(a, 0, &work, &base);
    }
    let dirs: Vec<(usize, PathBuf)> = ks.iter().map(|&k| (k, variant(a, k, &work, &base))).collect();
    let only: Option<Vec<String>> = arg(a, "--levels").map(|v| v.split(',').map(String::from).collect());
    let mut by_level: BTreeMap<String, Vec<Mouth>> = BTreeMap::new();
    for m in read_mouths(&work.join("mouths.txt")) {
        if only.as_ref().is_none_or(|o| o.contains(&m.level)) {
            by_level.entry(m.level.clone()).or_default().push(m);
        }
    }
    eprintln!("{} mouths in {} levels", by_level.values().map(|v| v.len()).sum::<usize>(), by_level.len());
    let queue = Arc::new(Mutex::new(by_level.into_iter().collect::<Vec<_>>()));
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let hs: Vec<_> = (0..threads)
        .map(|_| {
            let (queue, out, dirs) = (queue.clone(), out.clone(), dirs.clone());
            std::thread::spawn(move || {
                let loaders: Vec<(usize, LevelLoader)> = dirs.iter().map(|(k, d)| (*k, LevelLoader::new(d, false))).collect();
                loop {
                    let Some((name, mouths)) = queue.lock().unwrap().pop() else { break };
                    let t = std::time::Instant::now();
                    let mut lines = String::new();
                    for (k, loader) in loaders.iter().map(|(k, l)| (*k, l)) {
                        let init = LevelInit::new_game(&format!("unknown/{name}"), 0);
                        let mut lvl = match loader.start(&init, seeded_rng(), 0) {
                            Ok(l) => l,
                            Err(e) => {
                                eprintln!("{name} v{k}: {e}");
                                continue;
                            }
                        };
                        let _ = run(&mut lvl, 5, 0, 0);
                        for m in &mouths {
                            let (made, passed) = probe(&mut lvl, m);
                            lines += &format!("{} {} {} {} {} {} {} {} {k} {made} {passed}\n", m.level, m.x, m.y0, m.y1, m.d, m.top as u8, m.bottom as u8, m.win);
                        }
                    }
                    use std::io::Write as _;
                    let mut o = out.lock().unwrap();
                    let _ = o.write_all(lines.as_bytes());
                    let _ = o.flush();
                    eprintln!("{name}: {} mouths in {:.0?}", mouths.len(), t.elapsed());
                }
            })
        })
        .collect();
    for h in hs {
        let _ = h.join();
    }
}

struct Sample {
    level: String,
    x: Vec<f32>,
    /// the detector's label
    y: usize,
    /// per bigger bevel: 1 if it keeps every try the fixed one passes
    keeps: [usize; BEVELS.len() - 1],
}

type Label = fn(&Sample) -> usize;

fn train(a: &[String]) {
    let path = a.get(2).expect("labels file");
    let hidden: usize = arg(a, "--hidden").and_then(|v| v.parse().ok()).unwrap_or(32);
    let epochs: usize = arg(a, "--epochs").and_then(|v| v.parse().ok()).unwrap_or(60);
    let balanced = a.iter().any(|v| v == "--balanced");
    // per mouth: passed tries per bevel
    let mut per: BTreeMap<(String, i32, i32, i32, i32), (String, [u32; BEVELS.len()], [bool; BEVELS.len()])> = BTreeMap::new();
    for l in std::fs::read_to_string(path).expect("labels").lines() {
        let v: Vec<&str> = l.split_whitespace().collect();
        if v.len() != 11 {
            continue;
        }
        let key = (v[0].to_string(), v[1].parse().unwrap(), v[2].parse().unwrap(), v[3].parse().unwrap(), v[4].parse().unwrap());
        let k: usize = v[8].parse().unwrap();
        if k >= BEVELS.len() {
            continue;
        }
        let passed: u8 = v[10].parse().unwrap();
        let e = per.entry(key).or_insert_with(|| (v[7].to_string(), [0; BEVELS.len()], [false; BEVELS.len()]));
        e.1[k] = passed as u32;
        e.2[k] = true;
    }
    let mut samples = Vec::new();
    let mut counts = [0usize; BEVELS.len()];
    let mut stuck = 0;
    for ((level, ..), (win, passed, seen)) in &per {
        if !seen.iter().all(|&s| s) {
            continue;
        }
        // a bigger bevel counts only if it keeps every try the fixed one
        // passes and passes more; the label is the smallest of those with
        // the most passes (the fixed one if none)
        let n = |k: usize| passed[k].count_ones();
        let keeps = |k: usize| passed[k] & passed[0] == passed[0];
        let best = (0..BEVELS.len()).filter(|&k| keeps(k)).map(n).max().unwrap();
        let y = (0..BEVELS.len()).find(|&k| keeps(k) && n(k) == best).unwrap();
        stuck += ((0..BEVELS.len()).map(n).max().unwrap() == 0) as usize;
        counts[y] += 1;
        let Some(w) = geom::unhex(win) else { continue };
        let mut kp = [0usize; BEVELS.len() - 1];
        for (i, v) in kp.iter_mut().enumerate() {
            *v = keeps(i + 1) as usize;
        }
        samples.push(Sample { level: level.clone(), x: geom::inputs(&w), y, keeps: kp });
    }
    eprintln!("{} mouths; labels {:?}; none of the tries pass at {}", samples.len(), counts, stuck);
    let levels: Vec<String> = {
        let mut v: Vec<String> = samples.iter().map(|s| s.level.clone()).collect();
        v.dedup();
        v
    };
    let held = |s: &Sample| levels.iter().position(|l| *l == s.level).unwrap_or(0) % 5 == 4;
    let (tr, te): (Vec<&Sample>, Vec<&Sample>) = samples.iter().partition(|s| !held(s));
    let all: Vec<&Sample> = samples.iter().collect();
    // pass 1: the detector
    let det: Label = |s| s.y;
    let m = fit(&tr, hidden, epochs, BEVELS.len(), det, balanced);
    report("detector, held-out levels", &m, &te, det);
    let mut detect = fit(&all, hidden, epochs, BEVELS.len(), det, balanced);
    detect.threshold = arg(a, "--threshold").and_then(|v| v.parse().ok()).unwrap_or(0.5);
    report("detector, all (final)", &detect, &all, det);
    // pass 2: a safety model per bigger bevel (weighted: breaking is the
    // rare case it is there for)
    let labels: [Label; 3] = [|s| s.keeps[0], |s| s.keeps[1], |s| s.keeps[2]];
    let safe_t: f32 = arg(a, "--safe-threshold").and_then(|v| v.parse().ok()).unwrap_or(0.5);
    let mut safe = Vec::new();
    for (i, &lab) in labels.iter().enumerate().take(BEVELS.len() - 1) {
        let m = fit(&tr, hidden, epochs, 2, lab, true);
        report(&format!("safety of bevel {}, held-out levels (0 breaks, 1 keeps)", i + 1), &m, &te, lab);
        let mut m = fit(&all, hidden, epochs, 2, lab, true);
        m.threshold = safe_t;
        safe.push(m);
    }
    let ms = geom::Models { detect, safe };
    let out = arg(a, "--out").unwrap_or_else(|| "geom-model.txt".into());
    std::fs::write(&out, ms.to_text()).unwrap();
    eprintln!("wrote {out}");
}

/// plain SGD on cross-entropy (`balanced`: classes weighted by rarity)
fn fit(s: &[&Sample], hidden: usize, epochs: usize, outputs: usize, label: Label, balanced: bool) -> Model {
    let mut m = Model::new(hidden, outputs, 0x9E37_79B9_7F4A_7C15);
    let mut counts = vec![0usize; outputs];
    for x in s {
        counts[label(x)] += 1;
    }
    let total: usize = counts.iter().sum();
    let cw: Vec<f32> = counts
        .iter()
        .map(|&c| if !balanced { 1.0 } else if c == 0 { 0.0 } else { (total as f32 / (c as f32 * outputs as f32)).sqrt() })
        .collect();
    let n = geom::INPUTS + 1;
    let hm = hidden + 1;
    let mut order: Vec<usize> = (0..s.len()).collect();
    let mut seed = 12345u64;
    for ep in 0..epochs {
        let lr = 0.02 * (1.0 - ep as f32 / epochs as f32) + 0.002;
        for i in (1..order.len()).rev() {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            order.swap(i, (seed % (i as u64 + 1)) as usize);
        }
        for &i in &order {
            let (x, y) = (&s[i].x, label(s[i]));
            let (hid, p) = m.forward(x);
            let g: Vec<f32> = (0..outputs).map(|k| (p[k] - (k == y) as u8 as f32) * cw[y]).collect();
            let mut gh = vec![0f32; hidden];
            for k in 0..outputs {
                for j in 0..hidden {
                    gh[j] += g[k] * m.w2[k * hm + j];
                    m.w2[k * hm + j] -= lr * g[k] * hid[j];
                }
                m.w2[k * hm + hidden] -= lr * g[k];
            }
            for j in 0..hidden {
                let gj = gh[j] * (1.0 - hid[j] * hid[j]);
                if gj == 0.0 {
                    continue;
                }
                let r = &mut m.w1[j * n..j * n + n];
                for (w, xi) in r[..geom::INPUTS].iter_mut().zip(x) {
                    *w -= lr * gj * xi;
                }
                r[geom::INPUTS] -= lr * gj;
            }
        }
    }
    m
}

fn report(what: &str, m: &Model, s: &[&Sample], label: Label) {
    let k = m.outputs;
    let mut c = vec![0usize; k * k];
    for x in s {
        let (_, p) = m.forward(&x.x);
        let g = (0..k).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap();
        c[label(x) * k + g] += 1;
    }
    let ok: usize = (0..k).map(|i| c[i * k + i]).sum();
    eprintln!("{what}: {} of {} right ({:.1}%); rows = label, columns = model", ok, s.len(), 100.0 * ok as f32 / s.len().max(1) as f32);
    for i in 0..k {
        eprintln!("  {i}: {:?}", &c[i * k..i * k + k]);
    }
}

fn health(lvl: &mut Level) -> i32 {
    let Some(&id) = lvl.players.first() else { return 0 };
    lvl.actor(id).map_or(0, |a| a.base().health)
}

/// solid at pixel (x, y) for a player coming down (one-way floors count)
fn solid_px(lvl: &Level, x: i32, y: i32) -> bool {
    !lvl.tile_map.is_tile_point_empty(x, y, true)
}

/// floor tops with 36 free pixels above, per column
fn floor_tops(lvl: &Level) -> (i32, i32, Vec<Vec<i32>>) {
    let (tw, th) = lvl.tile_map.size();
    let (w, h) = (tw * 32, th * 32);
    let mut tops = vec![Vec::new(); w as usize];
    for x in 0..w {
        let mut free = 0;
        for y in 0..h {
            if solid_px(lvl, x, y) {
                if free >= 36 {
                    tops[x as usize].push(y);
                }
                free = 0;
            } else {
                free += 1;
            }
        }
    }
    (w, h, tops)
}

/// a walkable path from column x0 over n columns: each next top within
/// 12 pixels of the last
fn path(tops: &[Vec<i32>], x0: usize, t0: i32, n: usize) -> Option<Vec<i32>> {
    let mut p = vec![t0];
    for x in x0 + 1..x0 + n {
        let last = *p.last().unwrap();
        let t = tops.get(x)?.iter().copied().filter(|t| (t - last).abs() <= 12).min_by_key(|t| (t - last).abs())?;
        p.push(t);
    }
    Some(p)
}

/// `--opened`: every destructible tile broken first (as TNT would), so the
/// tries see the geometry behind the shootable walls
fn open_destructibles(lvl: &mut jazz2_core::level::Level) {
    let (tw, th) = lvl.tile_map.size();
    for ty in 0..th as i32 {
        for tx in 0..tw as i32 {
            for _ in 0..8 {
                if !lvl.tile_map.is_tile_destructible(tx, ty) {
                    break;
                }
                lvl.tile_map.advance_destructible_tile_animation(tx, ty, 1, &mut lvl.rng);
            }
        }
    }
}

/// `headroom --game DIR [--levels a,b] [--opened]`: every floor top with 24..55
/// free pixels above it (a JJ1 player fits, JJ2's drawn one does not clear), per level
fn headroom(a: &[String]) {
    let game = PathBuf::from(arg(a, "--game").expect("--game"));
    let opened = a.iter().any(|v| v == "--opened");
    let only: Option<Vec<String>> = arg(a, "--levels").map(|v| v.split(',').map(String::from).collect());
    let mut names: Vec<String> = std::fs::read_dir(game.join("Cache/Episodes/unknown"))
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    names.retain(|n| n.starts_with("jj1") && n.ends_with(".j2l"));
    let mut names: Vec<String> = names.into_iter().map(|n| n.trim_end_matches(".j2l").to_string()).collect();
    names.sort();
    if let Some(o) = &only {
        names.retain(|n| o.contains(n));
    }
    let loader = LevelLoader::new(&game, false);
    let mut total = 0;
    for name in names {
        let init = LevelInit::new_game(&format!("unknown/{name}"), 0);
        let Ok(mut lvl) = loader.start(&init, seeded_rng(), 0) else { continue };
        if opened {
            open_destructibles(&mut lvl);
        }
        let (tw, th) = lvl.tile_map.size();
        let (w, h) = (tw as i32 * 32, th as i32 * 32);
        let empty = |x: i32, y: i32| lvl.tile_map.is_tile_point_empty(x, y, true);
        let mut cells = std::collections::BTreeMap::new();
        for x in 0..w {
            for y in 1..h {
                if empty(x, y) || !empty(x, y - 1) {
                    continue;
                }
                let free = (1..=56).take_while(|&k| y - k >= 0 && empty(x, y - k)).count();
                if (24..56).contains(&free) && y - free as i32 > 0 {
                    let e = cells.entry((x / 32, (y - 1) / 32)).or_insert(56);
                    *e = (*e).min(free);
                }
            }
        }
        total += cells.len();
        let show: Vec<String> = cells.iter().take(12).map(|((x, y), f)| format!("({x},{y}):{f}")).collect();
        println!("{name}: {} cells under 56 ({})", cells.len(), show.join(" "));
    }
    println!("TOTAL {total} cells with 24..55 free above a floor");
}

/// `actors --game DIR --level NAME --at X,Y --area X0,Y0,X1,Y1 [--frames N]`:
/// the player kept at X,Y (health topped up), every 35 frames the positions
/// of the actors in the area (pixels), to watch enemies walk
fn actors(a: &[String]) {
    let game = PathBuf::from(arg(a, "--game").expect("--game"));
    let name = arg(a, "--level").expect("--level");
    let num = |k: &str| -> Vec<f32> { arg(a, k).unwrap_or_default().split(',').filter_map(|v| v.parse().ok()).collect() };
    let at = num("--at");
    let area = num("--area");
    let frames: i32 = arg(a, "--frames").and_then(|v| v.parse().ok()).unwrap_or(1400);
    let loader = LevelLoader::new(&game, false);
    let init = LevelInit::new_game(&format!("unknown/{name}"), 0);
    let mut lvl = loader.start(&init, seeded_rng(), 0).expect("load");
    let warp = |lvl: &mut Level| {
        let Some(&id) = lvl.players.first() else { return };
        if let Some(mut p) = lvl.take_actor(id) {
            if let Some(pl) = p.as_any().downcast_mut::<Player>() {
                pl.base.health = pl.base.health.max(3);
                pl.lives = 99;
                pl.warp_to_position_fast(lvl, jazz2_core::actors::Vec2::new(at[0], at[1]));
                pl.base.speed = Default::default();
            }
            lvl.put_actor(id, p);
        }
    };
    let _ = run(&mut lvl, 5, 0, 0);
    for f in 0..frames {
        if f % 35 == 0 {
            warp(&mut lvl);
            let players = lvl.players.clone();
            let mut v: Vec<(i32, i32)> = Vec::new();
            for id in lvl.actors.clone() {
                if players.contains(&id) {
                    continue;
                }
                if let Some(act) = lvl.actor(id) {
                    let p = act.base().pos;
                    if p.x >= area[0] && p.x <= area[2] && p.y >= area[1] && p.y <= area[3] {
                        v.push((p.x as i32, p.y as i32));
                    }
                }
            }
            v.sort_by_key(|&(x, y)| (y, x));
            println!("{f:5} {}", v.iter().map(|(x, y)| format!("{x},{y}")).collect::<Vec<_>>().join(" "));
        }
        let _ = run(&mut lvl, 1, 0, 0);
    }
}

/// `oneway --game DIR [--levels a,b] [--opened]`: every one-way tile tried
/// from below: the player put under it (where there is room) and thrown
/// up as a spring would; through (ends above the tile), back (fell back
/// down) or stuck (still inside the tile after 60 frames)
fn oneway(a: &[String]) {
    let game = PathBuf::from(arg(a, "--game").expect("--game"));
    let opened = a.iter().any(|v| v == "--opened");
    let only: Option<Vec<String>> = arg(a, "--levels").map(|v| v.split(',').map(String::from).collect());
    let mut names: Vec<String> = std::fs::read_dir(game.join("Cache/Episodes/unknown"))
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    names.retain(|n| n.starts_with("jj1") && n.ends_with(".j2l"));
    let mut names: Vec<String> = names.into_iter().map(|n| n.trim_end_matches(".j2l").to_string()).collect();
    names.sort();
    if let Some(o) = &only {
        names.retain(|n| o.contains(n));
    }
    let loader = LevelLoader::new(&game, false);
    let mut tot = [0usize; 4]; // tried, through, back, stuck
    for name in names {
        let init = LevelInit::new_game(&format!("unknown/{name}"), 0);
        let Ok(mut lvl) = loader.start(&init, seeded_rng(), 0) else { continue };
        if opened {
            open_destructibles(&mut lvl);
        }
        let _ = run(&mut lvl, 5, 0, 0);
        let (tw, th) = lvl.tile_map.size();
        let mut bad = Vec::new();
        let mut n = [0usize; 4];
        for ty in 1..th as i32 - 2 {
            for tx in 0..tw as i32 {
                if !lvl.tile_map.is_tile_one_way(tx, ty) {
                    continue;
                }
                let x = (tx * 32 + 16) as f32;
                // under it: the first spot below the tile with room
                let Some(y) = (0..64).map(|k| (ty * 32 + 32 + 9 + k) as f32).find(|&y| fits(&lvl, x, y)) else { continue };
                // reachable from below: open from the tile's bottom down to the spot
                if !(ty * 32 + 32..y as i32).all(|yy| lvl.tile_map.is_tile_point_empty(x as i32, yy, false)) {
                    continue;
                }
                place(&mut lvl, x, y);
                if let Some(&id) = lvl.players.first() {
                    if let Some(act) = lvl.actor(id) {
                        act.base_mut().speed.y = -14.0;
                    }
                }
                n[0] += 1;
                let top = (ty * 32) as f32;
                let mut through = false;
                let mut last = (0.0, 0.0);
                for _ in 0..60 {
                    let Some(p) = run(&mut lvl, 1, 0, 0) else { break };
                    if p.1 + 20.0 <= top + 1.0 {
                        through = true;
                    }
                    last = p;
                }
                // stuck: the box overlaps solid pixels where it ended
                let stuck = !fits(&lvl, last.0, last.1) && (last.0 - x).abs() < 48.0 && (last.1 + 6.0 - (top + 16.0)).abs() < 40.0;
                let k = if stuck { 3 } else if through || last.1 < y - 32.0 { 1 } else { 2 };
                n[k] += 1;
                if k == 3 {
                    bad.push(format!("({tx},{ty}) stuck at {:.0},{:.0}", last.0, last.1));
                } else if k == 2 {
                    bad.push(format!("({tx},{ty}) back"));
                }
            }
        }
        for i in 0..4 {
            tot[i] += n[i];
        }
        if n[0] > 0 {
            println!("{name}: tried {}, through {}, back {}, stuck {}{}{}", n[0], n[1], n[2], n[3], if bad.is_empty() { "" } else { ": " }, bad.join(" "));
        }
    }
    println!("TOTAL tried {}, through {}, back {}, stuck {}", tot[0], tot[1], tot[2], tot[3]);
}

fn survey(a: &[String]) {
    let game = PathBuf::from(arg(a, "--game").expect("--game"));
    let threads: usize = arg(a, "--threads").and_then(|v| v.parse().ok()).unwrap_or(2);
    let opened = a.iter().any(|v| v == "--opened");
    let only: Option<Vec<String>> = arg(a, "--levels").map(|v| v.split(',').map(String::from).collect());
    let mut names: Vec<String> = std::fs::read_dir(game.join("Cache/Episodes/unknown"))
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    names.retain(|n| n.starts_with("jj1") && n.ends_with(".j2l"));
    let mut names: Vec<String> = names.into_iter().map(|n| n.trim_end_matches(".j2l").to_string()).collect();
    names.sort();
    if let Some(o) = &only {
        names.retain(|n| o.contains(n));
    }
    let queue = Arc::new(Mutex::new(names));
    let out = Arc::new(Mutex::new((std::io::stdout(), [0usize; 7])));
    let hs: Vec<_> = (0..threads)
        .map(|_| {
            let (queue, out, game) = (queue.clone(), out.clone(), game.clone());
            std::thread::spawn(move || {
                let loader = LevelLoader::new(&game, false);
                loop {
                    let Some(name) = queue.lock().unwrap().pop() else { break };
                    let init = LevelInit::new_game(&format!("unknown/{name}"), 0);
                    let Ok(mut lvl) = loader.start(&init, seeded_rng(), 0) else {
                        eprintln!("{name}: load failed");
                        continue;
                    };
                    if opened {
                        open_destructibles(&mut lvl);
                    }
                    let _ = run(&mut lvl, 5, 0, 0);
                    let mut lines = String::new();
                    let mut tot = [0usize; 7]; // walks, walk fails, runs, run fails, shots, shot fails, hurt
                    let (w, _h, tops) = floor_tops(&lvl);
                    // JJ1's hurting cells (7Eh) from the level script: walking
                    // over them is about the hurt, not the geometry
                    let hurt: std::collections::HashSet<i32> = std::fs::read_to_string(game.join(format!("Cache/Episodes/unknown/{name}.j2as")))
                        .ok()
                        .and_then(|t| {
                            let i = t.find("JJ1_HURT = {")? + 12;
                            let j = t[i..].find('}')? + i;
                            Some(t[i..j].split(',').filter_map(|v| v.trim().parse().ok()).collect())
                        })
                        .unwrap_or_default();
                    let hurts = |x: usize, top: i32| [top, top - 8, top - 24].iter().any(|&y| y >= 0 && hurt.contains(&(((x as i32) >> 5) << 6 | y >> 5)));
                    let right = 1u64 << action::RIGHT;
                    let left = 1u64 << action::LEFT;
                    let run_bit = 1u64 << action::RUN;
                    let mut x0 = 0usize;
                    while x0 + 64 < w as usize {
                        for &t0 in &tops[x0].clone() {
                            let Some(p) = path(&tops, x0, t0, 64) else { continue };
                            let dh = p[63] - p[0];
                            let step = p.windows(2).map(|v| (v[1] - v[0]).abs()).max().unwrap_or(0);
                            if dh.abs() < 8 && step < 3 {
                                continue;
                            }
                            if p.iter().enumerate().any(|(i, &t)| hurts(x0 + i, t)) {
                                tot[6] += 1;
                                continue;
                            }
                            for (from, to, bits) in [(0usize, 63usize, right), (63, 0, left)] {
                                for running in [false, true] {
                                    let (sx, sy) = ((x0 + from) as f32, (p[from] - 21) as f32);
                                    if !fits(&lvl, sx, sy) {
                                        continue;
                                    }
                                    place(&mut lvl, sx, sy);
                                    let _ = run(&mut lvl, 2, 0, 0);
                                    place(&mut lvl, sx, sy);
                                    let b = bits | if running { run_bit } else { 0 };
                                    let hp = health(&mut lvl);
                                    let end = run(&mut lvl, 60, b, 0);
                                    // hurt on the way (JJ1's hurting floors, 7Eh): not the geometry
                                    if health(&mut lvl) < hp {
                                        tot[6] += 1;
                                        continue;
                                    }
                                    let tx = (x0 + to) as f32;
                                    // (a wall at the end stops the centre half a player short)
                                    let ok = end.is_some_and(|(ex, _)| if to > from { ex >= tx - 12.0 } else { ex <= tx + 12.0 });
                                    let i = if running { 2 } else { 0 };
                                    tot[i] += 1;
                                    if !ok {
                                        tot[i + 1] += 1;
                                        let up = if to > from { dh } else { -dh };
                                        lines += &format!(
                                            "{name} {} x {}..{} y {} rise {} max step {} {}: stopped at {:?}\n",
                                            if running { "run" } else { "walk" },
                                            x0 + from,
                                            x0 + to,
                                            p[from],
                                            -up,
                                            step,
                                            if to > from { "right" } else { "left" },
                                            end.map(|(ex, ey)| (ex as i32, ey as i32))
                                        );
                                        if std::env::var_os("SURVEY_PROFILE").is_some() {
                                            let pr: Vec<String> = p.iter().map(|t| (p[0] - t).to_string()).collect();
                                            lines += &format!("  profile (height above start per column): {}\n", pr.join(" "));
                                            let fr: Vec<String> = p
                                                .iter()
                                                .enumerate()
                                                .map(|(i, &t)| (1..200).take_while(|k| !solid_px(&lvl, (x0 + i) as i32, t - k)).count().to_string())
                                                .collect();
                                            lines += &format!("  free above: {}\n", fr.join(" "));
                                        }
                                    }
                                }
                            }
                        }
                        x0 += 32;
                    }
                    // destructible tiles, shot at from a floor beside them
                    let (tw, th) = lvl.tile_map.size();
                    let sl = lvl.tile_map.sprite_layer as usize;
                    let start: Vec<_> = lvl.tile_map.layers[sl].layout.iter().map(|t| t.destruct_frame_index).collect();
                    for ty in 0..th {
                        for tx in 0..tw {
                            if !lvl.tile_map.is_tile_destructible(tx, ty) {
                                continue;
                            }
                            let mut spot = None;
                            for d in [-1i32, 1] {
                                // beside the whole row of destructible tiles
                                let mut cx = tx;
                                while lvl.tile_map.is_tile_destructible(cx + d, ty) {
                                    cx += d;
                                }
                                let sx = cx * 32 + 16 + d * 40;
                                if sx < 0 || sx >= w {
                                    continue;
                                }
                                if let Some(&t) = tops[sx as usize].iter().find(|&&t| t >= ty * 32 + 8 && t <= ty * 32 + 56) {
                                    if fits(&lvl, sx as f32, (t - 21) as f32) {
                                        spot = Some((sx as f32, (t - 21) as f32, d));
                                        break;
                                    }
                                }
                            }
                            let Some((sx, sy, d)) = spot else { continue };
                            let _ = sl;
                            place(&mut lvl, sx, sy);
                            let face = if d < 0 { right } else { left };
                            let _ = run(&mut lvl, 2, face, 0);
                            place(&mut lvl, sx, sy);
                            // a hit advances the tile's destruct frame
                            let frame = |l: &Level| {
                                let sl = l.tile_map.sprite_layer as usize;
                                l.tile_map.layers[sl].layout[(ty * tw + tx) as usize].destruct_frame_index
                            };
                            let before = start[(ty * tw + tx) as usize];
                            // (already shot open by an earlier try at its row)
                            let mut ok = frame(&lvl) != before;
                            // (up to 30 shots: the nearer tiles of a row go first)
                            for _ in 0..30 {
                                let _ = run(&mut lvl, 3, face | 1 << action::FIRE, 0);
                                let _ = run(&mut lvl, 3, 0, 0);
                                if frame(&lvl) != before {
                                    ok = true;
                                    break;
                                }
                            }
                            // then jumping and firing (the tile may be above the bullets)
                            let mut jumped = false;
                            if !ok {
                                for _ in 0..4 {
                                    place(&mut lvl, sx, sy);
                                    let _ = run(&mut lvl, 6, face | 1 << action::JUMP, 6);
                                    let _ = run(&mut lvl, 2, face | 1 << action::FIRE, 0);
                                    let _ = run(&mut lvl, 6, 0, 0);
                                    if frame(&lvl) != before {
                                        ok = true;
                                        jumped = true;
                                        break;
                                    }
                                }
                            }
                            // then as a player would: step in towards it, firing
                            let mut walked = false;
                            if !ok {
                                place(&mut lvl, sx, sy);
                                let dbg = std::env::var("SURVEY_TILE").ok() == Some(format!("{tx},{ty}"));
                                for _ in 0..20 {
                                    let _ = run(&mut lvl, 4, face, 0);
                                    let _ = run(&mut lvl, 3, face | 1 << action::FIRE, 0);
                                    let _ = run(&mut lvl, 3, 0, 0);
                                    if dbg {
                                        let fr: Vec<u8> = (tx - 2..=tx + 2).map(|cx| lvl.tile_map.layers[sl].layout[(ty * tw + cx) as usize].destruct_frame_index as u8).collect();
                                        let empty: Vec<bool> = (tx - 2..=tx + 2).map(|cx| lvl.tile_map.is_tile_empty(cx, ty)).collect();
                                        let ids: Vec<u16> = (tx - 2..=tx + 2).map(|cx| lvl.tile_map.layers[sl].layout[(ty * tw + cx) as usize].tile_id).collect();
                                        eprintln!("  at {:?} frames {:?} empty {:?} ids {:?}", player_pos(&mut lvl), fr, empty, ids);
                                    }
                                    if frame(&lvl) != before {
                                        ok = true;
                                        walked = true;
                                        break;
                                    }
                                }
                            }
                            if walked {
                                lines += &format!("{name} shoot tile ({tx},{ty}) from x {}: only walking in\n", sx as i32);
                            }
                            if jumped {
                                lines += &format!("{name} shoot tile ({tx},{ty}) from x {}: only jumping\n", sx as i32);
                            }
                            tot[4] += 1;
                            if !ok {
                                tot[5] += 1;
                                // a shot tile on the way that keeps a mask stops the bullets
                                let stx = sx as i32 >> 5;
                                let solid_shot: Vec<String> = (tx.min(stx)..=tx.max(stx))
                                    .filter(|&cx| cx != tx && frame(&lvl) != 0 && {
                                        let i = (ty * tw + cx) as usize;
                                        lvl.tile_map.layers[sl].layout[i].destruct_frame_index != start[i] && !lvl.tile_map.is_tile_empty(cx, ty)
                                    })
                                    .map(|cx| format!("({cx},{ty})"))
                                    .collect();
                                let solid_on_way: Vec<String> = (tx.min(stx)..=tx.max(stx))
                                    .filter(|&cx| cx != tx && !lvl.tile_map.is_tile_destructible(cx, ty) && !lvl.tile_map.is_tile_empty(cx, ty))
                                    .map(|cx| format!("({cx},{ty})"))
                                    .collect();
                                lines += &format!(
                                    "{name} shoot tile ({tx},{ty}) from x {} side {}: not destroyed; shot tiles still solid on the way {:?}, other solid tiles on the way {:?}\n",
                                    sx as i32,
                                    if d < 0 { "left" } else { "right" },
                                    solid_shot,
                                    solid_on_way
                                );
                            }
                        }
                    }
                    use std::io::Write as _;
                    let mut o = out.lock().unwrap();
                    let _ = o.0.write_all(lines.as_bytes());
                    for i in 0..7 {
                        o.1[i] += tot[i];
                    }
                    eprintln!("{name}: walks {}/{} fail, runs {}/{} fail, shots {}/{} fail", tot[1], tot[0], tot[3], tot[2], tot[5], tot[4]);
                }
            })
        })
        .collect();
    for h in hs {
        let _ = h.join();
    }
    let o = out.lock().unwrap();
    let t = o.1;
    println!("TOTAL walks {} failed {}, runs {} failed {}, shots {} failed {}; {} tries hurt the player (left out)", t[0], t[1], t[2], t[3], t[4], t[5], t[6]);
}
