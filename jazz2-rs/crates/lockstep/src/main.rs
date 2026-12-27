//! Lockstep checking of the Rust port against the C++ oracle.
//!
//!   lockstep diff ORACLE.trace PORT.trace
//!       the first frame and field where the two traces part
//!   lockstep oracle GAME_DIR LEVEL FRAMES INPUT OUT.trace
//!       runs the C++ build in GAME_DIR (`./jazz2`, libraries in GAME_DIR/lib) headless with seed 1 and a
//!       fixed step and writes its trace (what the port has to reproduce)
//!
//!   lockstep level GAME_DIR LEVEL
//!       the Rust side's dump of a level (as `JAZZ2_DUMP_LEVEL` writes it), read from GAME_DIR/Cache
//!   lockstep levels GAME_DIR [PREFIX]
//!       compares the C++ and the Rust dump of every level in GAME_DIR/Cache/Episodes/unknown whose
//!       name starts with PREFIX (default jj1; EPISODE/PREFIX for another Cache/Episodes folder)
//!   lockstep collisions GAME_DIR [PREFIX]
//!       the same for the collision queries (`JAZZ2_DUMP_COLLISION`, jazz2_core::tiles)
//!   lockstep movement GAME_DIR [PREFIX]
//!       the same for actor movement (`JAZZ2_DUMP_MOVEMENT`, jazz2_core::actors::movement)
//!   lockstep destruction GAME_DIR [PREFIX]
//!       the same for destroying tile queries and collapsing tiles (`JAZZ2_DUMP_DESTRUCTION`)
//!   lockstep metadata GAME_DIR [OUT]
//!       the C++ metadata dump (`JAZZ2_DUMP_METADATA`) against the Rust one
//!   lockstep animation GAME_DIR [OUT]
//!       the same for actor animation, hitboxes and per-pixel collisions (`JAZZ2_DUMP_ANIMATION`)
//!   lockstep tree GAME_DIR
//!       the same for the actor collision tree (`JAZZ2_DUMP_TREE`, jazz2_core::collisions)
//!
//!   lockstep player GAME_DIR LEVEL FRAMES INPUT [CHARACTER]
//!       runs the C++ build with `JAZZ2_NO_EVENTS` (the player alone) and the Rust frame loop with the same
//!       scripted input, and compares the traces with `JAZZ2_TRACE_BITS` (the player's state bit for bit)
//!   lockstep players GAME_DIR [PREFIX] INPUT FRAMES
//!       the same for every level matching PREFIX
//!
//! The port's own runner will write the same trace format (jazz2_core::trace) for `diff`.

use jazz2_core::content::{dump, level::GameDifficulty, ContentPaths};
use std::path::Path;

fn rust_dump(dir: &Path, level: &str) -> Result<String, String> {
    let paths = ContentPaths::portable(dir);
    let l = paths.load_level(level, GameDifficulty::Normal).map_err(|e| e.to_string())?;
    let t = paths.load_tileset(&l.default_tileset).map_err(|e| e.to_string())?;
    Ok(dump::dump(&l, &t))
}

/// The Rust side's movement dump (`JAZZ2_DUMP_MOVEMENT`)
fn rust_movement(dir: &Path, level: &str) -> Result<String, String> {
    let paths = ContentPaths::portable(dir);
    let l = paths.load_level(level, GameDifficulty::Normal).map_err(|e| e.to_string())?;
    let t = paths.load_tileset(&l.default_tileset).map_err(|e| e.to_string())?;
    let extra = l.extra_tilesets.iter().map(|e| paths.load_tileset(&e.name).ok()).collect();
    let mut tm = jazz2_core::tiles::TileMap::new(&l, t, extra);
    jazz2_core::content::dump::apply_mask_overrides(&l, &mut tm);
    // Reforged gravity (LevelHandler::GetGravity())
    Ok(dump::movement(&tm, 0.3, l.water_level as f32))
}

/// A fresh run-time level as the C++ test hooks see it (right after the level descriptor is applied), the
/// game's generator seeded as the hook seeds it
fn rust_runtime_level(dir: &Path, level: &str, seed_xor: u64) -> Result<jazz2_core::level::Level, String> {
    let paths = ContentPaths::portable(dir);
    let l = paths.load_level(level, GameDifficulty::Normal).map_err(|e| e.to_string())?;
    let t = paths.load_tileset(&l.default_tileset).map_err(|e| e.to_string())?;
    let extra = l.extra_tilesets.iter().map(|e| paths.load_tileset(&e.name).ok()).collect();
    let mut tm = jazz2_core::tiles::TileMap::new(&l, t, extra);
    jazz2_core::content::dump::apply_mask_overrides(&l, &mut tm);
    let rng = jazz2_core::random::RandomGenerator::new(0x853c49e6748fea9b ^ seed_xor, 0xda3e39cb94b95bdb);
    let mut lvl = jazz2_core::level::Level::new(tm, l.events.clone(), rng, 0.3, l.water_level as f32);
    lvl.level_name = level.to_string();
    lvl.default_next_level = l.next_level.clone();
    lvl.default_secret_level = l.secret_level.clone();
    Ok(lvl)
}

/// The Rust side's scene dump (`JAZZ2_DUMP_SCENE`)
fn rust_scene(dir: &Path, level: &str) -> Result<String, String> {
    let mut lvl = rust_runtime_level(dir, level, 17)?;
    let files = jazz2_core::content::ContentFiles::new(ContentPaths::portable(dir));
    let mut res = jazz2_core::content::metadata::Resources::new(&files);
    let mpaths = dump::metadata_paths(&files.paths.content);
    Ok(dump::scene(&mut lvl, &mut res, &mpaths))
}

/// The Rust side's event dump (`JAZZ2_DUMP_EVENTS`)
fn rust_events(dir: &Path, level: &str) -> Result<String, String> {
    let mut lvl = rust_runtime_level(dir, level, 19)?;
    Ok(dump::events(&mut lvl))
}

/// The Rust side's destruction dump (`JAZZ2_DUMP_DESTRUCTION`)
fn rust_destruction(dir: &Path, level: &str) -> Result<String, String> {
    let paths = ContentPaths::portable(dir);
    let l = paths.load_level(level, GameDifficulty::Normal).map_err(|e| e.to_string())?;
    let t = paths.load_tileset(&l.default_tileset).map_err(|e| e.to_string())?;
    let extra = l.extra_tilesets.iter().map(|e| paths.load_tileset(&e.name).ok()).collect();
    let mut tm = jazz2_core::tiles::TileMap::new(&l, t, extra);
    jazz2_core::content::dump::apply_mask_overrides(&l, &mut tm);
    Ok(dump::destruction(&mut tm))
}

/// The Rust side's collision dump (`JAZZ2_DUMP_COLLISION`)
fn rust_collision(dir: &Path, level: &str) -> Result<String, String> {
    let paths = ContentPaths::portable(dir);
    let l = paths.load_level(level, GameDifficulty::Normal).map_err(|e| e.to_string())?;
    let t = paths.load_tileset(&l.default_tileset).map_err(|e| e.to_string())?;
    let extra = l.extra_tilesets.iter().map(|e| paths.load_tileset(&e.name).ok()).collect();
    let mut tm = jazz2_core::tiles::TileMap::new(&l, t, extra);
    jazz2_core::content::dump::apply_mask_overrides(&l, &mut tm);
    Ok(dump::collision(&mut tm))
}

fn oracle_dump(dir: &Path, level: &str, out: &Path) -> Result<String, String> {
    oracle_dump_env(dir, level, out, "JAZZ2_DUMP_LEVEL")
}

fn oracle_dump_env(dir: &Path, level: &str, out: &Path, var: &str) -> Result<String, String> {
    let _ = std::fs::remove_file(out);
    Command::new(dir.join("jazz2"))
        .current_dir(dir)
        .env("LD_LIBRARY_PATH", dir.join("lib"))
        .env(var, out)
        .env("JAZZ2_FRAMES", "1")
        .args(["/headless", "/level", level])
        .output()
        .map_err(|e| format!("cannot run the oracle: {e}"))?;
    std::fs::read_to_string(out).map_err(|e| format!("no dump from the oracle: {e}"))
}

/// The C++ trace of a player-only run (`JAZZ2_NO_EVENTS`, `JAZZ2_TRACE_BITS`, default settings)
fn oracle_player(dir: &Path, level: &str, frames: u32, input: &Path, out: &Path) -> Result<String, String> {
    let _ = std::fs::remove_file(out);
    let cfg = std::env::temp_dir().join(format!("lockstep-defaults-{}.config", std::process::id()));
    let _ = std::fs::remove_file(&cfg);
    let input = std::fs::canonicalize(input).map_err(|e| format!("{}: {e}", input.display()))?;
    let mut cmd = Command::new(dir.join("jazz2"));
    // LOCKSTEP_EVENTS=N,N,...: only those event types spawn (JAZZ2_EVENTS); all: every one; unset: none
    // (JAZZ2_NO_EVENTS)
    match std::env::var("LOCKSTEP_EVENTS").as_deref() {
        Ok("all") => &mut cmd,
        Ok(list) => cmd.env("JAZZ2_EVENTS", list),
        Err(_) => cmd.env("JAZZ2_NO_EVENTS", "1"),
    };
    let o = cmd.current_dir(dir)
        .env("LD_LIBRARY_PATH", dir.join("lib"))
        .env("JAZZ2_TRACE_BITS", "1")
        .env("JAZZ2_SEED", "1")
        .env("JAZZ2_FIXED_STEP", "1")
        .env("JAZZ2_FRAMES", frames.to_string())
        .env("JAZZ2_LEVELS", std::env::var("LOCKSTEP_LEVELS").unwrap_or_else(|_| "0".into()))
        .env("JAZZ2_INPUT", &input)
        .env("JAZZ2_TRACE", out)
        .arg("/headless")
        .arg("/config")
        .arg(&cfg)
        .args(["/level", level])
        .output()
        .map_err(|e| format!("cannot run the oracle: {e}"))?;
    let trace = std::fs::read_to_string(out).map_err(|e| format!("no trace from the oracle: {e}"))?;
    // a crash (a signal) cuts the trace short: say so rather than compare
    if !o.status.success() && o.status.code().is_none() {
        return Err(format!("the oracle crashed ({}) after {} lines", o.status, trace.lines().count()));
    }
    Ok(trace)
}

/// The Rust side of `player`: the level, one player, the frames; a panic (an unported path) ends the trace
/// with a line saying so
fn rust_player(dir: &Path, level: &str, frames: u32, input: &str, character: u8) -> Result<String, String> {
    use jazz2_core::game::{self, LevelInit, LevelLoader};
    let mut loader = LevelLoader::new(dir, false);
    // the event types that spawn (see oracle_player): unset, none
    // (a list without numbers spawns everything in the oracle and nothing here: refuse it)
    loader.only_events = match std::env::var("LOCKSTEP_EVENTS").as_deref() {
        Ok("all") => None,
        Ok(list) => {
            let v: Vec<_> = list.split(',').filter_map(|t| t.trim().parse().ok()).collect();
            if v.is_empty() {
                return Err(format!("LOCKSTEP_EVENTS={list:?}: no event numbers (use \"all\" for every event)"));
            }
            Some(v)
        }
        Err(_) => Some(Vec::new()),
    };
    // LOCKSTEP_LEVELS=N (the oracle's JAZZ2_LEVELS): follow up to N level changes
    let mut follow: u32 = std::env::var("LOCKSTEP_LEVELS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut input = jazz2_core::level::frame::TestInput::parse(input);
    input.god = std::env::var_os("JAZZ2_GOD").is_some();
    let mut lines = Vec::new();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), String> {
        let mut lvl = loader.start(&LevelInit::new_game(level, character), game::seeded_rng(), 0)?;
        for _ in 0..frames {
            lines.push(lvl.run_frame(&input, 1.0));
            if lvl.level_change.is_none() {
                continue;
            }
            // the level change ends the run (the oracle quits there too), unless followed
            let next = if follow > 0 { game::next_level_init(&mut lvl) } else { None };
            let Some(init) = next else { break };
            follow -= 1;
            let (rng, frame) = (lvl.rng.clone(), lvl.test_frame);
            drop(lvl);
            lvl = loader.start(&init, rng, frame)?;
        }
        Ok(())
    }));
    let mut out = lines.join("\n");
    out.push('\n');
    match r {
        Ok(Ok(())) => {}
        Ok(Err(e)) => out.push_str(&format!("PANIC {e}\n")),
        Err(e) => {
            let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            out.push_str(&format!("PANIC {msg}\n"));
        }
    }
    Ok(out)
}

/// Where two player traces part: `None` when the same
fn player_diff(o: &str, r: &str) -> Option<String> {
    for (a, b) in o.lines().zip(r.lines()) {
        if a != b {
            return Some(format!("oracle `{a}`\n  port `{b}`"));
        }
    }
    let (n, m) = (o.lines().count(), r.lines().count());
    if n != m {
        return Some(format!("{n} lines vs {m}: {}", r.lines().last().unwrap_or("")));
    }
    None
}

use std::process::{Command, ExitCode};
use std::path::PathBuf;

fn usage() -> ExitCode {
    eprintln!("usage:\n  lockstep diff ORACLE.trace PORT.trace\n  lockstep oracle GAME_DIR LEVEL FRAMES INPUT OUT.trace\n  lockstep level GAME_DIR LEVEL\n  lockstep levels GAME_DIR [PREFIX]\n  lockstep collisions GAME_DIR [PREFIX]\n  lockstep movement GAME_DIR [PREFIX]\n  lockstep destruction GAME_DIR [PREFIX]\n  lockstep scene GAME_DIR [PREFIX]\n  lockstep events GAME_DIR [PREFIX]\n  lockstep metadata GAME_DIR [OUT]\n  lockstep animation GAME_DIR [OUT]\n  lockstep tree GAME_DIR\n  lockstep import-episodes GAME_DIR OUT\n  lockstep import-tilesets GAME_DIR OUT\n  lockstep import-levels GAME_DIR OUT [NAME]\n  lockstep import GAME_DIR OUT");
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("diff") if args.len() == 3 => {
            let read = |p: &str| std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"));
            let (a, b) = match (read(&args[1]), read(&args[2])) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(e), _) | (_, Err(e)) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            };
            match jazz2_core::trace::first_divergence(&a, &b) {
                None => {
                    println!("same ({} frames)", a.lines().count());
                    ExitCode::SUCCESS
                }
                Some(d) => {
                    println!("{d}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("oracle") if args.len() == 6 => {
            let dir = std::path::Path::new(&args[1]);
            let lib = dir.join("lib");
            let status = Command::new(dir.join("jazz2"))
                .current_dir(dir)
                .env("LD_LIBRARY_PATH", &lib)
                .env("JAZZ2_SEED", "1")
                .env("JAZZ2_FIXED_STEP", "1")
                .env("JAZZ2_FRAMES", &args[3])
                .env("JAZZ2_INPUT", &args[4])
                .env("JAZZ2_TRACE", &args[5])
                .args(["/headless", "/level", &args[2]])
                .output();
            match status {
                Ok(o) if o.status.success() => ExitCode::SUCCESS,
                Ok(o) => {
                    eprintln!("oracle exited with {}", o.status);
                    ExitCode::FAILURE
                }
                Err(e) => {
                    eprintln!("cannot run the oracle: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("level") if args.len() == 3 => match rust_dump(Path::new(&args[1]), &args[2]) {
            Ok(d) => {
                print!("{d}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        // rplayer DIR LEVEL FRAMES INPUT: the Rust player trace only, to stdout (for studies)
        Some("rplayer") if args.len() == 5 => {
            let text = std::fs::read_to_string(&args[4]).unwrap_or_default();
            match rust_player(Path::new(&args[1]), &args[2], args[3].parse().unwrap_or(300), &text, 1) {
                Ok(t) => {
                    print!("{t}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(2)
                }
            }
        }
        Some("player") if args.len() == 5 || args.len() == 6 => {
            let dir = Path::new(&args[1]);
            let frames: u32 = args[3].parse().unwrap_or(300);
            let character: u8 = args.get(5).and_then(|c| c.parse().ok()).unwrap_or(1);
            let tmp = std::env::temp_dir().join(format!("lockstep-player-{}.trace", std::process::id()));
            let text = std::fs::read_to_string(&args[4]).unwrap_or_default();
            let o = oracle_player(dir, &args[2], frames, Path::new(&args[4]), &tmp);
            let r = rust_player(dir, &args[2], frames, &text, character);
            let _ = std::fs::remove_file(&tmp);
            // LOCKSTEP_DUMP=PREFIX keeps both traces as PREFIX.oracle and PREFIX.port
            if let (Ok(d), Ok(o), Ok(r)) = (std::env::var("LOCKSTEP_DUMP"), &o, &r) {
                let _ = std::fs::write(format!("{d}.oracle"), o);
                let _ = std::fs::write(format!("{d}.port"), r);
            }
            match (o, r) {
                (Ok(o), Ok(r)) => match player_diff(&o, &r) {
                    None => {
                        println!("same ({} frames)", o.lines().count());
                        ExitCode::SUCCESS
                    }
                    Some(d) => {
                        println!("{d}");
                        ExitCode::FAILURE
                    }
                },
                (Err(e), _) | (_, Err(e)) => {
                    eprintln!("{e}");
                    ExitCode::from(2)
                }
            }
        }
        Some("players") if args.len() == 5 => {
            let dir = Path::new(&args[1]);
            let (episode, prefix) = args[2].rsplit_once('/').unwrap_or(("unknown", &args[2]));
            let frames: u32 = args[4].parse().unwrap_or(300);
            let text = std::fs::read_to_string(&args[3]).unwrap_or_default();
            let mut names: Vec<String> = std::fs::read_dir(dir.join("Cache/Episodes").join(episode))
                .map(|r| r.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
                .unwrap_or_default();
            names.retain(|n| n.starts_with(prefix) && n.ends_with(".j2l"));
            names.sort();
            let tmp = std::env::temp_dir().join(format!("lockstep-player-{}.trace", std::process::id()));
            let (mut same, mut bad) = (0, 0);
            // LOCKSTEP_WARP_TO=EVENT: each level's input gets "@ 30 X Y", a warp to the first tile with that
            // event (its centre, 8 px up), so a test reaches what the scripted walk never does
            let warp_to: Option<u16> = std::env::var("LOCKSTEP_WARP_TO").ok().and_then(|v| v.parse().ok());
            let input_tmp = std::env::temp_dir().join(format!("lockstep-input-{}.txt", std::process::id()));
            let paths = ContentPaths::portable(dir);
            for n in &names {
                let level = format!("{episode}/{}", n.trim_end_matches(".j2l"));
                let mut text = text.clone();
                let mut input_path = PathBuf::from(&args[3]);
                if let Some(ev) = warp_to {
                    let Ok(l) = paths.load_level(&level, GameDifficulty::Normal) else { continue };
                    let w = l.events.width;
                    let Some(i) = l.events.layout.iter().position(|t| t.event.0 == ev) else { continue };
                    let (x, y) = (i as i32 % w, i as i32 / w);
                    text.push_str(&format!("\n@ 30 {} {}\n", x * 32 + 16, y * 32 + 8));
                    let _ = std::fs::write(&input_tmp, &text);
                    input_path = input_tmp.clone();
                }
                let o = oracle_player(dir, &level, frames, &input_path, &tmp);
                let r = rust_player(dir, &level, frames, &text, 1);
                // LOCKSTEP_KEEP=DIR: each level's input and both traces go there
                if let Some(keep) = std::env::var_os("LOCKSTEP_KEEP") {
                    let base = PathBuf::from(keep).join(level.replace('/', "_"));
                    let _ = std::fs::write(base.with_extension("input"), &text);
                    if let Ok(t) = &o {
                        let _ = std::fs::write(base.with_extension("oracle"), t);
                    }
                    if let Ok(t) = &r {
                        let _ = std::fs::write(base.with_extension("port"), t);
                    }
                }
                match (o, r) {
                    (Ok(o), Ok(r)) => match player_diff(&o, &r) {
                        None => {
                            same += 1;
                            // LOCKSTEP_VERBOSE: each level's last oracle line (what the run reached)
                            if std::env::var_os("LOCKSTEP_VERBOSE").is_some() {
                                println!("{level}: {}", o.lines().last().unwrap_or(""));
                            }
                        }
                        Some(d) => {
                            bad += 1;
                            println!("{level}: {d}");
                        }
                    },
                    (Err(e), _) | (_, Err(e)) => {
                        bad += 1;
                        println!("{level}: {e}");
                    }
                }
            }
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::remove_file(&input_tmp);
            println!("{same} same, {bad} differ");
            if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Some(cmd @ ("levels" | "collisions" | "movement" | "destruction" | "scene" | "events")) if args.len() == 2 || args.len() == 3 => {
            let coll = cmd == "collisions";
            let dir = Path::new(&args[1]);
            // PREFIX or EPISODE/PREFIX (episode default "unknown")
            let arg = args.get(2).map_or("jj1", String::as_str);
            let (episode, prefix) = arg.rsplit_once('/').unwrap_or(("unknown", arg));
            let mut names: Vec<String> = std::fs::read_dir(dir.join("Cache/Episodes").join(episode))
                .map(|r| r.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
                .unwrap_or_default();
            names.retain(|n| n.starts_with(prefix) && n.ends_with(".j2l"));
            names.sort();
            let tmp = std::env::temp_dir().join(format!("lockstep-dump-{}.txt", std::process::id()));
            let (mut same, mut bad) = (0, 0);
            for n in &names {
                let level = format!("{episode}/{}", n.trim_end_matches(".j2l"));
                let (o, r) = if cmd == "events" {
                    (oracle_dump_env(dir, &level, &tmp, "JAZZ2_DUMP_EVENTS"), rust_events(dir, &level))
                } else if cmd == "scene" {
                    (oracle_dump_env(dir, &level, &tmp, "JAZZ2_DUMP_SCENE"), rust_scene(dir, &level))
                } else if cmd == "destruction" {
                    (oracle_dump_env(dir, &level, &tmp, "JAZZ2_DUMP_DESTRUCTION"), rust_destruction(dir, &level))
                } else if cmd == "movement" {
                    (oracle_dump_env(dir, &level, &tmp, "JAZZ2_DUMP_MOVEMENT"), rust_movement(dir, &level))
                } else if coll {
                    (oracle_dump_env(dir, &level, &tmp, "JAZZ2_DUMP_COLLISION"), rust_collision(dir, &level))
                } else {
                    (oracle_dump(dir, &level, &tmp), rust_dump(dir, &level))
                };
                match (o, r) {
                    (Ok(o), Ok(r)) if o == r => same += 1,
                    (Ok(o), Ok(r)) => {
                        bad += 1;
                        let line = o.lines().zip(r.lines()).find(|(a, b)| a != b);
                        match line {
                            Some((a, b)) => println!("{level}: oracle `{a}`, port `{b}`"),
                            None => println!("{level}: {} lines vs {}", o.lines().count(), r.lines().count()),
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => {
                        bad += 1;
                        println!("{level}: {e}");
                    }
                }
            }
            let _ = std::fs::remove_file(&tmp);
            println!("{same} same, {bad} differ");
            if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Some("read") if args.len() == 3 => {
            // a content file as `OpenContentFile()` finds it (the .pak archives first), to stdout
            let files = jazz2_core::content::ContentFiles::new(ContentPaths::portable(Path::new(&args[1])));
            match files.read(&args[2]) {
                Some(d) => {
                    use std::io::Write;
                    let _ = std::io::stdout().write_all(&d);
                    ExitCode::SUCCESS
                }
                None => {
                    eprintln!("{}: not found", args[2]);
                    ExitCode::FAILURE
                }
            }
        }
        Some("metadata") if args.len() == 2 || args.len() == 3 => {
            // the C++ metadata dump (JAZZ2_DUMP_METADATA) against the Rust one; with a file, also write the Rust dump there
            let dir = Path::new(&args[1]);
            let tmp = std::env::temp_dir().join(format!("lockstep-meta-{}.txt", std::process::id()));
            let o = oracle_dump_env(dir, "unknown/jj1w11l0", &tmp, "JAZZ2_DUMP_METADATA");
            let _ = std::fs::remove_file(&tmp);
            let files = jazz2_core::content::ContentFiles::new(ContentPaths::portable(dir));
            let mut res = jazz2_core::content::metadata::Resources::new(&files);
            let paths = dump::metadata_paths(&files.paths.content);
            let r = dump::metadata(&mut res, &paths);
            if let Some(out) = args.get(2) {
                let _ = std::fs::write(out, &r);
            }
            match o {
                Ok(o) if o == r => {
                    println!("same ({} metadata, {} lines)", paths.len(), r.lines().count());
                    ExitCode::SUCCESS
                }
                Ok(o) => {
                    let n = o.lines().zip(r.lines()).filter(|(a, b)| a != b).count();
                    if let Some((a, b)) = o.lines().zip(r.lines()).find(|(a, b)| a != b) {
                        println!("oracle `{a}`\nport   `{b}`");
                    }
                    println!("{n} lines differ ({} vs {} lines)", o.lines().count(), r.lines().count());
                    ExitCode::FAILURE
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("animation") if args.len() == 2 || args.len() == 3 => {
            // the C++ animation dump (JAZZ2_DUMP_ANIMATION) against the Rust one; with a file, also write the Rust dump there
            let dir = Path::new(&args[1]);
            let tmp = std::env::temp_dir().join(format!("lockstep-anim-{}.txt", std::process::id()));
            let o = oracle_dump_env(dir, "unknown/jj1w11l0", &tmp, "JAZZ2_DUMP_ANIMATION");
            let _ = std::fs::remove_file(&tmp);
            let files = jazz2_core::content::ContentFiles::new(ContentPaths::portable(dir));
            let mut res = jazz2_core::content::metadata::Resources::new(&files);
            let paths = dump::metadata_paths(&files.paths.content);
            let r = dump::animation(&mut res, &paths);
            if let Some(out) = args.get(2) {
                let _ = std::fs::write(out, &r);
            }
            match o {
                Ok(o) if o == r => {
                    println!("same ({} metadata)", r.lines().count());
                    ExitCode::SUCCESS
                }
                Ok(o) => {
                    let bad: Vec<_> = o.lines().zip(r.lines()).filter(|(a, b)| a != b).collect();
                    for (a, b) in bad.iter().take(5) {
                        println!("oracle `{a}`\nport   `{b}`");
                    }
                    println!("{} lines differ ({} vs {} lines)", bad.len(), o.lines().count(), r.lines().count());
                    ExitCode::FAILURE
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(cmd @ ("scenedump" | "eventsdump")) if args.len() == 3 => {
            // the Rust scene or event dump of one level, to stdout (JAZZ2_SCENE_VERBOSE adds every frame)
            let r = if cmd == "scenedump" { rust_scene(Path::new(&args[1]), &args[2]) } else { rust_events(Path::new(&args[1]), &args[2]) };
            match r {
                Ok(r) => {
                    print!("{r}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("import-levels") if args.len() == 3 || args.len() == 4 => {
            // every Source/*.j2l converted into OUT, compared with the C++'s Cache/Episodes (inflated)
            use jazz2_core::content::import::{level, level_target};
            let game = std::path::Path::new(&args[1]);
            let out = std::path::Path::new(&args[2]);
            let (mut same, mut differ, mut missing, mut garbage) = (0, 0, 0, 0);
            let mut v: Vec<_> = std::fs::read_dir(game.join("Source")).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
            v.sort();
            for p in v {
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
                if ext != "j2l" || stem.contains("-MLLE-Data-") {
                    continue;
                }
                if args.len() == 4 && !stem.eq_ignore_ascii_case(&args[3]) {
                    continue;
                }
                let Some(mut l) = level::Level::open(&p) else {
                    println!("{stem}: cannot read");
                    differ += 1;
                    continue;
                };
                let rel = level_target(&l.level_name);
                let d = l.convert();
                let target = out.join(&rel);
                let _ = std::fs::create_dir_all(target.parent().unwrap());
                let _ = std::fs::write(&target, &d);
                let Ok(c) = std::fs::read(game.join("Cache/Episodes").join(&rel)) else {
                    missing += 1;
                    continue;
                };
                match (level::split_converted(&d), level::split_converted(&c)) {
                    (Some(a), Some(b)) if a == b => same += 1,
                    (Some(a), Some(b))
                        if a.0 == b.0
                            && b.1.len() >= l.events_offset
                            && a.1[..l.events_offset] == b.1[..l.events_offset]
                            && level::read_events(&a.1, l.events_offset, l.grid_events()).is_some()
                            && level::read_events(&a.1, l.events_offset, l.grid_events()) == level::read_events(&b.1, l.events_offset, l.grid_events()) =>
                    {
                        // the same but for the original's undefined parameter bytes
                        same += 1;
                        garbage += 1;
                    }
                    (Some(a), Some(b)) => {
                        differ += 1;
                        let at = a.1.iter().zip(b.1.iter()).position(|(x, y)| x != y).unwrap_or(a.1.len().min(b.1.len()));
                        println!("{}: header {} body differs at {at} ({} vs {} bytes)", rel.display(), a.0 == b.0, a.1.len(), b.1.len());
                        if args.len() == 4 {
                            let _ = std::fs::write(out.join("rust.bin"), &a.1);
                            let _ = std::fs::write(out.join("cpp.bin"), &b.1);
                        }
                    }
                    _ => {
                        differ += 1;
                        println!("{}: unreadable", rel.display());
                    }
                }
            }
            println!("{same} same ({garbage} of them but for the original's undefined parameter bytes), {differ} differ, {missing} not in the cache");
            if differ == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Some("import") if args.len() == 3 => {
            // the whole importer (everything recreated) into OUT
            let game = std::path::Path::new(&args[1]);
            let out = std::path::Path::new(&args[2]);
            let t = std::time::Instant::now();
            match jazz2_core::content::import::convert::convert_levels(&game.join("Source"), out, true, &mut |_| {}) {
                Ok(s) => {
                    println!("{s:?} in {:.1?}", t.elapsed());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("import-tilesets") if args.len() == 3 => {
            // the C++'s Cache/Tilesets converted again from Source/, compared (the deflated part inflated)
            use jazz2_core::content::import::{find_ci, tileset};
            let game = std::path::Path::new(&args[1]);
            let out = std::path::Path::new(&args[2]);
            let _ = std::fs::create_dir_all(out);
            let (mut same, mut differ) = (0, 0);
            let mut v: Vec<_> = std::fs::read_dir(game.join("Cache/Tilesets")).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
            v.sort();
            for cached in v {
                let name = cached.file_name().unwrap().to_string_lossy().to_string();
                let Some(src) = find_ci(&game.join("Source"), &name) else {
                    println!("{name}: no source");
                    continue;
                };
                let Some(t) = tileset::Tileset::open(&src) else {
                    println!("{name}: cannot read");
                    differ += 1;
                    continue;
                };
                let d = t.convert();
                let _ = std::fs::write(out.join(&name), &d);
                let c = std::fs::read(&cached).unwrap_or_default();
                match (tileset::split_converted(&d), tileset::split_converted(&c)) {
                    (Some(a), Some(b)) if a == b => same += 1,
                    (Some(a), Some(b)) => {
                        differ += 1;
                        println!("{name}: header {} section {} image {} ({} vs {} bytes)", a.0 == b.0, a.1 == b.1, a.2 == b.2, a.2.len(), b.2.len());
                    }
                    _ => {
                        differ += 1;
                        println!("{name}: unreadable");
                    }
                }
            }
            println!("{same} same, {differ} differ");
            if differ == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Some("import-episodes") if args.len() == 3 => {
            // every Source/*.j2e converted into OUT, compared with the C++'s Cache/Episodes
            let game = std::path::Path::new(&args[1]);
            let out = std::path::Path::new(&args[2]);
            let _ = std::fs::create_dir_all(out);
            let (mut same, mut differ) = (0, 0);
            let mut v: Vec<_> = std::fs::read_dir(game.join("Source")).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
            v.sort();
            for p in v {
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if ext != "j2e" && ext != "j2pe" {
                    continue;
                }
                let Some(mut ep) = jazz2_core::content::import::episode::Episode::open(&p) else { continue };
                jazz2_core::content::import::episode::prepare(&mut ep);
                let name = jazz2_core::content::import::episode::target_name(&ep.name);
                let d = ep.convert();
                let _ = std::fs::write(out.join(&name), &d);
                match std::fs::read(game.join("Cache/Episodes").join(&name)) {
                    Ok(o) if o == d => same += 1,
                    Ok(o) => {
                        differ += 1;
                        let at = o.iter().zip(&d).position(|(a, b)| a != b).unwrap_or(o.len().min(d.len()));
                        println!("{name}: differs at byte {at} (C++ {} bytes, Rust {})", o.len(), d.len());
                    }
                    Err(_) => println!("{name}: no C++ file"),
                }
            }
            println!("{same} same, {differ} differ");
            if differ == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Some("tree") if args.len() == 2 => {
            // the C++ collision tree dump (JAZZ2_DUMP_TREE) against the Rust one
            let dir = Path::new(&args[1]);
            let tmp = std::env::temp_dir().join(format!("lockstep-tree-{}.txt", std::process::id()));
            let o = oracle_dump_env(dir, "unknown/jj1w11l0", &tmp, "JAZZ2_DUMP_TREE");
            let _ = std::fs::remove_file(&tmp);
            let r = dump::collision_tree();
            match o {
                Ok(o) if o == r => {
                    println!("same ({} checkpoints)", r.lines().count());
                    ExitCode::SUCCESS
                }
                Ok(o) => {
                    if let Some((a, b)) = o.lines().zip(r.lines()).find(|(a, b)| a != b) {
                        println!("oracle `{a}`\nport   `{b}`");
                    }
                    ExitCode::FAILURE
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("eventstats") if args.len() == 3 => {
            // how often each event type occurs in the levels (EPISODE/PREFIX), and in how many levels
            let dir = Path::new(&args[1]);
            let paths = ContentPaths::portable(dir);
            let (episode, prefix) = args[2].rsplit_once('/').unwrap_or(("unknown", &args[2]));
            let mut names: Vec<String> = std::fs::read_dir(dir.join("Cache/Episodes").join(episode))
                .map(|r| r.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
                .unwrap_or_default();
            names.retain(|n| n.starts_with(prefix) && n.ends_with(".j2l"));
            let mut c = std::collections::BTreeMap::<u16, (usize, usize)>::new();
            // LOCKSTEP_PARAMS_OF=EVENT: also how often each first parameter of that event occurs
            let params_of: Option<u16> = std::env::var("LOCKSTEP_PARAMS_OF").ok().and_then(|v| v.parse().ok());
            // LOCKSTEP_PARAM_INDEX=N: that parameter instead of the first
            let param_index: usize = std::env::var("LOCKSTEP_PARAM_INDEX").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            let mut params = std::collections::BTreeMap::<u8, usize>::new();
            for n in &names {
                let Ok(l) = paths.load_level(&format!("{episode}/{}", n.trim_end_matches(".j2l")), GameDifficulty::Normal) else { continue };
                let mut seen = std::collections::BTreeSet::new();
                // LOCKSTEP_TILES_OF=EVENT: also print each tile (x y, in tiles) that has that event
                if let Some(ev) = std::env::var("LOCKSTEP_TILES_OF").ok().and_then(|v| v.parse::<u16>().ok()) {
                    for (i, t) in l.events.layout.iter().enumerate() {
                        if t.event.0 == ev {
                            println!("tile {} {}", i as i32 % l.events.width, i as i32 / l.events.width);
                        }
                    }
                }
                for t in &l.events.layout {
                    if t.event != jazz2_core::event_type::EventType::EMPTY {
                        if Some(t.event.0) == params_of {
                            *params.entry(t.event_params[param_index]).or_default() += 1;
                        }
                        c.entry(t.event.0).or_default().0 += 1;
                        seen.insert(t.event.0);
                    }
                }
                // LOCKSTEP_LEVELS_OF=EVENT: also name each level that has that event
                if let Some(ev) = std::env::var("LOCKSTEP_LEVELS_OF").ok().and_then(|v| v.parse::<u16>().ok()) {
                    if seen.contains(&ev) {
                        println!("level {episode}/{}", n.trim_end_matches(".j2l"));
                    }
                }
                for e in seen {
                    c.entry(e).or_default().1 += 1;
                }
            }
            let mut v: Vec<_> = c.into_iter().collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.1 .1));
            for (e, (n, lv)) in v {
                println!("{e:4} {:28} {n:6} tiles {lv:3} levels", jazz2_core::event_type::EventType(e).name().unwrap_or("?"));
            }
            for (p, n) in params {
                println!("param {p:3}: {n} tiles");
            }
            ExitCode::SUCCESS
        }
        Some("tilestats") if args.len() == 3 => {
            // how many sprite-layer tiles of each kind a level has (whether a check can see a case at all)
            let paths = ContentPaths::portable(Path::new(&args[1]));
            let l = match paths.load_level(&args[2], GameDifficulty::Normal) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            };
            let t = paths.load_tileset(&l.default_tileset).expect("tileset");
            let tm = jazz2_core::tiles::TileMap::new(&l, t, Vec::new());
            let (w, h) = l.size();
            let mut c = std::collections::BTreeMap::<&str, usize>::new();
            for y in 0..h {
                for x in 0..w {
                    let tile = &tm.layers[tm.sprite_layer as usize].layout[(y * w + x) as usize];
                    let partial = tm.is_tile_partially_solid(x, y);
                    let mut add = |k| *c.entry(k).or_default() += 1;
                    if tile.suspend != jazz2_core::content::level::SuspendType::None { add("suspend") }
                    if tile.flags & 1 != 0 { add("flipx") }
                    if tile.flags & 2 != 0 { add("flipy") }
                    if tile.flags & 2 != 0 && partial { add("flipy+partial") }
                    if tile.flags & 1 != 0 && partial { add("flipx+partial") }
                    if tile.flags & 0x10 != 0 { add("oneway") }
                    if tile.destruct_type != 0 { add("destruct") }
                    if tile.destruct_type == 4 { add("collapse") }
                    if tile.destruct_type == 2 { add("speed") }
                    if partial { add("partial") }
                    if tile.tile_id as i32 >= tm.animated_tiles_offset { add("animated") }
                }
            }
            println!("{c:?}");
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}
