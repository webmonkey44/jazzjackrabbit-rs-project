//! The run harness shared by both programs: options, replay input, frame and
//! logic hashes, pokes, test calls, the front ends. The game port plugs in
//! through `Integration`; `Integration::none()` runs the original alone.
#![allow(unused_imports)]
use crate::{config, cpu, debug, frontend, frontend_term, gus, hle, lockstep, logic, machine, pc, png, setup, term, vga, wide};

/// What a program adds to the emulator run (all no-ops for the baseline).
#[derive(Clone, Copy)]
pub struct Integration {
    /// JAZZ_PORT_LIST: print the replaced routines
    pub list: fn(),
    /// after the machine is built: extensions, options the port reads
    pub configure: fn(&mut machine::Machine, &config::Config),
    /// install the routine replacements (after the program is loaded)
    pub install: fn(&mut machine::Machine),
    /// end-of-run report
    pub report: fn(&mut machine::Machine),
    /// all sound driver code is ported: the program supplies the driver
    /// images itself (crate::drivers) when the whole port runs
    pub own_drivers: bool,
    /// JAZZ_CALLS: call original/replaced code from the harness
    pub call_near: Option<fn(&mut machine::Machine, usize, u16, &[u16]) -> Result<(), String>>,
    pub call_far: Option<fn(&mut machine::Machine, u16, u16) -> Result<(), String>>,
    /// a replaced routine is running original code nested (the feeder
    /// must deliver input and outputs then)
    pub nested: fn(&machine::Machine) -> bool,
}

impl Integration {
    pub fn none() -> Integration {
        Integration {
            list: || {},
            configure: |_, _| {},
            install: |_| {},
            report: |_| {},
            own_drivers: false,
            call_near: None,
            call_far: None,
            nested: |_| false,
        }
    }
}

use std::path::PathBuf;
use crate::drivers;

struct Opts {
    game: PathBuf,
    save: PathBuf,
    seconds: f64,
    dump: Option<PathBuf>,
    log: bool,
    trace: bool,
    args: String,
    keys: Vec<(f64, u8)>,
    step_us: u64,
    headless: bool,
    software: bool,
    /// config overrides from the command line (key, value)
    overrides: Vec<(&'static str, String)>,
    record: Option<PathBuf>,
    replay: Option<PathBuf>,
    mute: bool,
    frame_hashes: Option<PathBuf>,
    start_unix: Option<u64>,
    snaps: Vec<(u64, PathBuf)>,
    exe: String,
    /// --data: the extracted game data (jazz --extract) loaded in place of
    /// JAZZ.EXE
    data: Option<std::path::PathBuf>,
    wav: Option<PathBuf>,
    setup: bool,
    setup_term: bool,
    locksteps: Vec<(u64, u64)>,
    logic_hashes: Option<PathBuf>,
    logic_dump: Option<PathBuf>,
}

const HELP: &str = "jazz - Jazz Jackrabbit (v1.3) on an exact 386/DPMI/VGA/SB16 runtime

USAGE: jazz [options]
  --game DIR         game directory containing JAZZ.EXE (default jazz/hhp94)
  --save DIR         writable overlay for configs/saves/hiscores (default save)
  --args \"...\"       JAZZ.EXE command line
  --data FILE        game data extracted by `jazz --extract JAZZ.EXE FILE`,
                     loaded in place of JAZZ.EXE (default: SAVE/jazz.dat
                     when the game directory has no JAZZ.EXE)
 display:
  --scale N          initial window scale (default 3)
  --integer          integer scaling only
  --square-pixels    square pixels instead of 4:3 CRT aspect
  --aspect A         display aspect: 4:3 (default) | square | 16:9 | 16:10 | 21:9
  --wide-view V      with a widescreen aspect: stretch (default) | expanded
                     (an extra renderer shows more of the level at the sides)
                     | active (expanded, and enemies there are active too:
                     changes game logic)
  --zoom Z           viewport zoom: off (default) | fill | 1.25 | 1.5 | 2
  --special-moves C  optional Jazz 2 moves: off (default) | jazz | spaz | lori
  --keep-ammo        optional: keep the guns' ammunition when a life is lost
  --fix-bugs         optional: fixes for bugs of the original game (TNT-killed
                     bosses, the Dreempipes 2 drain softlock,
                     the Orbitus spring pit)
  --unlimited-lives  optional: a lost life is not taken off
  --unlimited-ammo   optional: the guns never run out
  --health-regen R   optional: energy comes back over time: off | slow | fast
  --kill-heal        optional: kills / shot-down bullets may give energy back
  --jump-height P    optional: jump height in percent (100 = original; 25..300)
  --level-mode M     optional: normal (default) | flying (airboard everywhere)
                     | underwater (swim everywhere)
  --projectile-combat  optional: your bullets shoot enemy bullets down; game
                     key 4 (Right Shift by default) dodges
  --start-at W,L     optional: New Game starts at world W, level L (the
                     game's LAMEPLAY start; ignored when --args is given)
  --cheat-entry C    the in-level cheat prompt (P): menu (default) | box
                     (type into a visible box) | original (typed blind)
  --see-through W    walk-behind walls see-through: off (default) | behind | always
  --show-coords      faint level / player position label (for bug screenshots)
  --linear           linear filtering (default nearest)
  --software         force SDL software renderer (no GPU/OpenGL needed)
  --fullscreen       start fullscreen (Alt+Enter toggles)
 input/test:
  --record FILE      record input log (virtual-time stamped scancodes)
  --replay FILE      replay an input log (headless)
  --headless         run without a window
  --seconds S        headless run length
  --frame-hashes F   write a hash of every displayed frame (headless)
  --dump DIR         dump a PNG every 35 frames (headless)
  --key T:SC         inject scancode SC (hex) at T seconds (headless)
  --date UNIX        fixed DOS clock start (default: fixed in headless, now in play)
  --mute             no audio
  --debug-log FILE   write a diagnostic log (startup steps, timing each second)
  --frame-rate R     original | smooth | a rate in Hz (setup: Frame Rate)
  --color-filter F   off | protanopia | deuteranopia | tritanopia | grayscale | bw
  --no-preload       read game files when asked (not all into memory at start)";

fn parse() -> Opts {
    let mut o = Opts {
        game: PathBuf::from("jazz/hhp94"),
        save: PathBuf::from("save"),
        seconds: 10.0,
        dump: None,
        log: false,
        trace: false,
        args: String::new(),
        keys: Vec::new(),
        step_us: 14286,
        headless: false,
        software: false,
        overrides: Vec::new(),
        record: None,
        replay: None,
        mute: false,
        frame_hashes: None,
        start_unix: None,
        snaps: Vec::new(),
        exe: "JAZZ.EXE".into(),
        data: None,
        wav: None,
        setup: false,
        setup_term: false,
        locksteps: Vec::new(),
        logic_hashes: None,
        logic_dump: None,
    };
    // a copy of the program named *-debug* (jazzsdl-debug.exe, an AppImage
    // named ...-debug.AppImage) writes the diagnostic log by itself, next to
    // the program: for testing by double-clicking
    {
        let me = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok());
        if let Some(me) = me.filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains("-debug"))) {
            let dir = me.parent().map(|d| d.to_path_buf()).unwrap_or_default();
            crate::dlog::open(&dir.join("jazzsdl-debug-log.txt"));
        }
    }
    let mut game_given = false;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--game" => {
                o.game = it.next().unwrap().into();
                game_given = true;
            }
            "--save" => o.save = it.next().unwrap().into(),
            "--seconds" => o.seconds = it.next().unwrap().parse().unwrap(),
            "--dump" => o.dump = Some(it.next().unwrap().into()),
            "--log" => o.log = true,
            "--trace-hle" => o.trace = true,
            "--args" => o.args = it.next().unwrap(),
            "--exe" => o.exe = it.next().unwrap(),
            "--data" => o.data = Some(it.next().unwrap().into()),
            "--wav" => o.wav = Some(it.next().unwrap().into()),
            "--setup" => o.setup = true,
            "--setup-terminal" => {
                o.setup = true;
                o.setup_term = true;
            }
            "--headless" => o.headless = true,
            "--software" => {
                o.software = true;
                o.overrides.push(("renderer", "software".into()))
            }
            "--renderer" => o.overrides.push(("renderer", it.next().unwrap())),
            "--frame-rate" => o.overrides.push(("frame_rate", it.next().unwrap())),
            "--color-filter" => o.overrides.push(("color_filter", it.next().unwrap_or_default())),
            "--no-preload" => o.overrides.push(("preload", "off".into())),
            "--integer" => o.overrides.push(("scale_type", "integer".into())),
            "--square-pixels" => o.overrides.push(("aspect", "square".into())),
            "--aspect" => o.overrides.push(("aspect", it.next().unwrap_or_default())),
            "--zoom" => o.overrides.push(("zoom", it.next().unwrap_or_default())),
            "--wide-view" => o.overrides.push(("wide_view", it.next().unwrap_or_default())),
            "--special-moves" => o.overrides.push(("special_moves", it.next().unwrap_or_default())),
            "--keep-ammo" => o.overrides.push(("keep_ammo", "on".into())),
            "--fix-bugs" => o.overrides.push(("fix_bugs", "on".into())),
            "--unlimited-lives" => o.overrides.push(("unlimited_lives", "on".into())),
            "--unlimited-ammo" => o.overrides.push(("unlimited_ammo", "on".into())),
            "--health-regen" => o.overrides.push(("health_regen", it.next().unwrap_or_default())),
            "--kill-heal" => o.overrides.push(("kill_heal", "on".into())),
            "--lagunicus-light" => o.overrides.push(("lagunicus_light", "on".into())),
            "--jump-height" => o.overrides.push(("jump_height", it.next().unwrap_or_default())),
            "--level-mode" => o.overrides.push(("level_mode", it.next().unwrap_or_default())),
            "--projectile-combat" => o.overrides.push(("projectile_combat", "on".into())),
            "--start-at" => o.overrides.push(("start_at", it.next().unwrap_or_default())),
            "--cheat-entry" => o.overrides.push(("cheat_entry", it.next().unwrap_or_default())),
            "--see-through" => o.overrides.push(("see_through", it.next().unwrap_or_default())),
            "--show-coords" => o.overrides.push(("show_coords", "on".into())),
            "--fullscreen" => o.overrides.push(("output", "desktop".into())),
            "--terminal" => o.overrides.push(("output", "terminal".into())),
            "--framebuffer" => o.overrides.push(("output", "framebuffer".into())),
            "--linear" => o.overrides.push(("scale_type", "linear".into())),
            "--scale" => o.overrides.push(("scale", it.next().unwrap())),
            "--card" => o.overrides.push(("card", it.next().unwrap())),
            "--record" => o.record = Some(it.next().unwrap().into()),
            "--replay" => o.replay = Some(it.next().unwrap().into()),
            "--mute" => o.mute = true,
            "--debug-log" => crate::dlog::open(std::path::Path::new(&it.next().unwrap())),
            "--frame-hashes" => o.frame_hashes = Some(it.next().unwrap().into()),
            "--lockstep" => {
                let v = it.next().unwrap();
                let (t, n) = v.split_once(':').unwrap();
                o.locksteps.push(((t.parse::<f64>().unwrap() * 1e9) as u64, n.parse().unwrap()));
            }
            "--logic-hashes" => o.logic_hashes = Some(it.next().unwrap().into()),
            "--logic-dump" => o.logic_dump = Some(it.next().unwrap().into()),
            "--snap" => {
                let v = it.next().unwrap();
                let (t, p) = v.split_once(':').unwrap();
                o.snaps.push(((t.parse::<f64>().unwrap() * 1e9) as u64, p.into()));
            }
            "--date" => o.start_unix = Some(it.next().unwrap().parse().unwrap()),
            "--help" | "-h" => {
                println!("{}", HELP);
                std::process::exit(0);
            }
            "--step-us" => o.step_us = it.next().unwrap().parse().unwrap(),
            // --key 2.5:1c  (time in seconds, scancode hex; release sent 100ms later)
            "--key" => {
                let v = it.next().unwrap();
                let (t, k) = v.split_once(':').unwrap();
                let sc = u8::from_str_radix(k, 16).unwrap();
                let t: f64 = t.parse().unwrap();
                o.keys.push((t, sc));
                o.keys.push((t + 0.1, sc | 0x80));
            }
            x => panic!("unknown option {x}"),
        }
    }
    o.keys.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    if !game_given {
        // without --game: the current folder or the program's own folder
        // when it holds the game (jazz.exe copied into the game folder)
        let has_game = |d: &std::path::Path| d.join(&o.exe).exists() || d.join("jazz.dat").exists() || d.join("LEVEL0.000").exists();
        let here = PathBuf::from(".");
        // (an AppImage runs from its mount: the folder of the .AppImage file)
        let own = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok())
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));
        if !has_game(&o.game) {
            if has_game(&here) {
                o.game = here;
            } else if let Some(d) = own.filter(|d| has_game(d)) {
                o.game = d;
            }
        }
    }
    o
}

/// Linux etc. without X or Wayland (a text console). Windows and macOS
/// always have a window system (and no DISPLAY variable).
fn no_x_display() -> bool {
    cfg!(all(unix, not(target_os = "macos"))) && std::env::var("DISPLAY").is_err() && std::env::var("WAYLAND_DISPLAY").is_err()
}

/// Stop with a plain message when JAZZ.EXE is not a known build
/// (src/baseline/relayout.rs). The decompile is the v1.3 Holiday Hare
/// build (239,616 bytes, 1995-09-28); others are moved into its layout at
/// load time.
/// JAZZ_ANY_EXE=1 skips the check (research on other builds).
fn check_exe_version(path: &std::path::Path) {
    let data = match std::fs::read(path) {
        Ok(d) => d,
        Err(_) => return, // the loader reports it
    };
    if let Some(b) = crate::relayout::identify(&data) {
        if !b.ported() {
            eprintln!("{}: {}. The Rust port does not fit this build: it runs as the original code, without the added features.", path.display(), b.name);
        }
        return;
    }
    let list: Vec<String> = crate::relayout::BUILDS.iter().map(|b| format!("  {}: {} bytes, CRC-32 {:08x}", b.name, b.size, b.crc)).collect();
    eprintln!(
        "{} is not a JAZZ.EXE this program knows.\n\n\
         Known builds:\n{}\n\
         Best: version 1.3, Holiday Hare build, 239,616 bytes, dated 1995-09-28,\n\
         SHA-256 0e6a51b590d99d3063d850b83dc114eb0bacf0382fdc65bbe33c1d39ad56e0d4.\n\
         This file: {} bytes, CRC-32 {:08x}.",
        path.display(),
        list.join("\n"),
        data.len(),
        crate::relayout::crc32(&data)
    );
    die(1);
}

/// Exit after an error. Started by double-clicking on Windows the console
/// window would close at once: wait for Enter so the message can be read.
pub fn die(code: i32) -> ! {
    crate::dlog::flush();
    pause_if_own_console();
    std::process::exit(code)
}

fn pause_if_own_console() {
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn GetConsoleProcessList(list: *mut u32, n: u32) -> u32;
        }
        let mut l = [0u32; 4];
        // only this process on the console: it was opened for us (Explorer)
        if unsafe { GetConsoleProcessList(l.as_mut_ptr(), 4) } == 1 {
            eprintln!("\nPress Enter to close this window.");
            let _ = std::io::stdin().read_line(&mut String::new());
        }
    }
}

/// Input event: absolute virtual time, or (logic frame, ns after that frame's checkpoint).
#[derive(Clone, Copy, Debug)]
pub enum When {
    T(u64),
    F(u64, u64),
}

/// Due time of a replay event (None = waiting for a future logic frame).
/// Headless per-slice outputs.
struct Outputs {
    fh: Option<std::io::BufWriter<std::fs::File>>,
    last_fc: u64,
    dump: Option<std::path::PathBuf>,
    dump_every: u64,
    snaps: Vec<(u64, std::path::PathBuf)>,
    wide_w: Option<usize>,
}

impl Outputs {
    /// after a slice: logged frame hashes, --dump frames
    fn after_slice(&mut self, m: &mut machine::Machine) {
        let fc = m.hw.vga.frame_count;
        if let Some(w) = self.fh.as_mut() {
            use std::io::Write;
            if let Some(l) = m.hw.vga.frame_log.as_mut().map(std::mem::take) {
                for (n, h) in l {
                    let _ = writeln!(w, "{} {:016x}", n, h);
                }
            }
        }
        if fc != self.last_fc {
            self.last_fc = fc;
            if std::env::var_os("JAZZ_SMOOTH_CHECK").is_some() {
                smooth_check(m);
            }
            if let Some(d) = &self.dump {
                if fc % self.dump_every == 0 && !m.hw.vga.front.text_mode {
                    std::fs::write(d.join(format!("f{:06}.png", fc)), png::frame_png(&shown(m, self.wide_w))).ok();
                }
            }
        }
        self.take_snaps(m, u64::MAX);
    }
    /// --snap t:path once virtual time reaches t (DGROUP dump + frame)
    fn take_snaps(&mut self, m: &machine::Machine, window: u64) {
        for (t, p) in &self.snaps {
            if *t <= m.hw.now && t.saturating_add(window) > m.hw.now && !p.exists() {
                let base = m.hle.seg_bases[10] as usize;
                std::fs::write(p, &m.hw.ram[base..base + 0x10000]).ok();
                std::fs::write(p.with_extension("png"), png::frame_png(&shown(m, self.wide_w))).ok();
            }
        }
    }
    fn next_snap(&self, now: u64) -> Option<u64> {
        self.snaps.iter().map(|s| s.0).filter(|&t| t > now).min()
    }
}

fn due(m: &machine::Machine, w: When) -> Option<u64> {
    match w {
        When::T(t) => Some(t),
        When::F(f, off) => {
            if m.probe_hits > f || (m.probe_hits == f && f > 0) {
                Some(m.last_probe_t + off)
            } else {
                None
            }
        }
    }
}

/// Push every replay event that is due now.
thread_local! {
    /// JAZZ_POKES entries `tSECONDS:off=val`: applied once emulated time
    /// passes SECONDS (sorted; also reaches nested runs inside port calls)
    static TIMED_POKES: std::cell::RefCell<Vec<(u64, u16, u16, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn next_timed_poke() -> Option<u64> {
    TIMED_POKES.with(|p| p.borrow().first().map(|x| x.0))
}

fn feed_due(m: &mut machine::Machine, q: &mut (Vec<(When, u8)>, usize)) {
    TIMED_POKES.with(|p| {
        let mut p = p.borrow_mut();
        while let Some(&(t, o, v, wide)) = p.first() {
            if t > m.hw.now {
                break;
            }
            let a = (m.hle.seg_bases[10] + o as u32) as usize;
            m.hw.ram[a] = v as u8;
            if wide {
                m.hw.ram[a + 1] = (v >> 8) as u8;
            }
            p.remove(0);
        }
    });
    while q.1 < q.0.len() {
        match due(m, q.0[q.1].0) {
            Some(t) if t <= m.hw.now => {
                m.hw.kbd.push(q.0[q.1].1);
                q.1 += 1;
            }
            _ => break,
        }
    }
}

fn load_replay(p: &std::path::Path) -> (Vec<(When, u8)>, Option<u64>, Option<u64>) {
    let txt = std::fs::read_to_string(p).expect("replay file");
    let mut ev = Vec::new();
    let mut start = None;
    let mut end = None;
    for line in txt.lines() {
        if let Some(r) = line.strip_prefix("# jazz input log v1 start_unix=") {
            start = r.trim().parse().ok();
            continue;
        }
        if let Some(r) = line.strip_prefix("end ") {
            end = r.trim().parse().ok();
            continue;
        }
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let first = it.next().unwrap();
        if first == "f" {
            let f: u64 = it.next().unwrap().parse().unwrap();
            let off: u64 = it.next().unwrap().parse().unwrap();
            let b = u8::from_str_radix(it.next().unwrap(), 16).unwrap();
            ev.push((When::F(f, off), b));
        } else {
            let t: u64 = first.parse().unwrap();
            let b = u8::from_str_radix(it.next().unwrap(), 16).unwrap();
            ev.push((When::T(t), b));
        }
    }
    (ev, start, end)
}

pub fn run(integ: Integration) {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        hook(i);
        crate::dlog::log(&format!("panic: {i}"));
        crate::dlog::flush();
        pause_if_own_console();
    }));
    if std::env::var("JAZZ_PORT_LIST").is_ok() {
        (integ.list)();
        return;
    }
    let mut o = parse();
    crate::dlog::log(&format!("game {} (JAZZ.EXE there: {}), save {}, cwd {:?}", o.game.display(), o.game.join(&o.exe).exists(), o.save.display(), std::env::current_dir().ok()));
    // first start (no settings saved yet): the setup screen first, as the
    // original wants SETUP run before the game (not for test runs)
    let first_run = !o.setup && !o.headless && o.replay.is_none() && !o.save.join("jazz.cfg").exists();
    if first_run {
        crate::dlog::log("no jazz.cfg: setup first");
        o.setup = true;
    }
    if o.setup {
        let mut cfg = config::Config::load(&o.save);
        let mods_dir = PathBuf::from("mods");
        let headless_display = no_x_display();
        let outcome = if let Ok(spec) = std::env::var("JAZZ_SETUP_KEYS") {
            let mut d = setup::Scripted::new(&spec, PathBuf::from(std::env::var("JAZZ_SETUP_PNG").unwrap_or("setup.png".into())));
            setup::run(&mut d, &mut cfg, &o.game, &o.save, &mods_dir)
        } else if o.setup_term || headless_display {
            let mut d = term::TermSetup::new(&cfg.term_colors);
            setup::run(&mut d, &mut cfg, &o.game, &o.save, &mods_dir)
        } else {
            match frontend::SdlSetup::new(o.software) {
                Ok(mut d) => setup::run(&mut d, &mut cfg, &o.game, &o.save, &mods_dir),
                Err(e) => {
                    eprintln!("SDL unavailable ({e}), using the terminal");
                    let mut d = term::TermSetup::new(&cfg.term_colors);
                    setup::run(&mut d, &mut cfg, &o.game, &o.save, &mods_dir)
                }
            }
        };
        match outcome {
            setup::Outcome::SavedLaunch => {}
            setup::Outcome::Saved if first_run => {}
            _ => return,
        }
    }
    if let Ok(v) = std::env::var("JAZZ_NS_PER_INSN") {
        unsafe { machine::NS_PER_INSN_V = v.parse().unwrap() };
    }
    std::fs::create_dir_all(&o.save).ok();
    let mut cfg = config::Config::load(&o.save);
    for (k, v) in &o.overrides {
        match *k {
            "renderer" => cfg.renderer = v.clone(),
            "scale_type" => cfg.scale_type = v.clone(),
            "aspect" => cfg.aspect = config::Config::norm_aspect(v),
            "zoom" => cfg.zoom = config::Config::norm_zoom(v),
            "wide_view" => cfg.wide_view = config::Config::norm_wide(v),
            "special_moves" => cfg.special_moves = config::Config::norm_moves(v),
            "keep_ammo" => cfg.keep_ammo = v == "on",
            "fix_bugs" => cfg.fix_bugs = v == "on",
            "unlimited_lives" => cfg.unlimited_lives = v == "on",
            "unlimited_ammo" => cfg.unlimited_ammo = v == "on",
            "health_regen" => cfg.health_regen = config::Config::norm_regen(v),
            "kill_heal" => cfg.kill_heal = v == "on",
            "lagunicus_light" => cfg.lagunicus_light = v == "on",
            "jump_height" => cfg.jump_height = config::Config::norm_jump(v),
            "level_mode" => cfg.level_mode = config::Config::norm_level_mode(v),
            "projectile_combat" => cfg.projectile_combat = v == "on",
            "start_at" => cfg.start_at = config::Config::norm_start(v),
            "cheat_entry" => cfg.cheat_entry = config::Config::norm_cheat(v),
            "see_through" => cfg.see_through = config::Config::norm_see(v),
            "show_coords" => cfg.show_coords = v == "on",
            "output" => cfg.output = v.clone(),
            "scale" => cfg.scale = v.parse().unwrap_or(3),
            "card" => cfg.card = v.clone(),
            "frame_rate" => cfg.frame_rate = config::Config::norm_rate(v),
            "color_filter" => cfg.color_filter = crate::filter::norm(v),
            "preload" => cfg.preload = v == "on",
            _ => {}
        }
    }
    // sound card: driver files as the original SETUP writes them (only JAZZ.EXE)
    if o.exe.eq_ignore_ascii_case("JAZZ.EXE") {
        let want = cfg.clone();
        let mut eff = want.clone();
        if eff.card == "pas" {
            eprintln!("note: Pro Audio Spectrum emulation is not available yet; using Sound Blaster 16");
            eff.card = "sb16".into();
        }
        let _ = eff.write_sound_setup(&o.game, &o.save);
        cfg.card = eff.card;
    }
    // game files into memory in the background (headless test runs read
    // files as asked, unless JAZZ_PRELOAD is set)
    if cfg.preload && (!o.headless || std::env::var_os("JAZZ_PRELOAD").is_some()) {
        hle::preload(o.game.clone());
    }
    let mut m = machine::Machine {
        cpu: cpu::Cpu::new(),
        hw: machine::Hw::new(),
        hle: hle::Hle::new(o.game.clone(), o.save.clone()),
        exited: None,
        slices: 0,
        skipped: 0,
        last_clean: false,
        irqs: 0,
        noskip: std::env::var("JAZZ_NOSKIP").is_ok(),
        probe_hits: 0,
        last_probe_t: 0,
        probe_stop: false,
        deadline: u64::MAX,
        on_probe: None,
        pump: None,
        next_pump: 0,
        pump_frame: 0,
        pump_ns: 4_000_000,
        feeder: None,
        next_input: u64::MAX,
        quit: false,
        port: None,
        trap: None,
        watch: None,
        exts: Vec::new(),
        evlog: std::env::var("JAZZ_EVLOG").ok().map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap())),
        profile: std::env::var("JAZZ_PROFILE").ok().map(|_| Default::default()),
    };
    m.hle.log = o.log;
    if cfg.card == "gus" {
        m.hw.gus = Some(gus::Gus::new());
        m.hw.sb.base = 0x2F0; // no SB at 220h when only a GUS is fitted
    }
    m.hw.sb.dsp_version = match cfg.card.as_str() {
        "sb" | "sbclone" => (2, 1),
        "sbpro" => (3, 2),
        _ => (4, 5),
    };
    (integ.configure)(&mut m, &cfg);
    let cov_path = std::env::var("JAZZ_COVERAGE").ok();
    if cov_path.is_some() {
        m.cpu.cov = Some(vec![0u8; 0x0100_0000 / 8 * 4]);
        m.cpu.icalls = Some(Default::default());
    }
    m.hle.trace_calls = o.trace;
    let mut replay_ev: Vec<(When, u8)> = Vec::new();
    if let Some(p) = &o.replay {
        let (ev, st, end) = load_replay(p);
        replay_ev = ev;
        if o.start_unix.is_none() {
            o.start_unix = st;
        }
        if let Some(e) = end {
            o.seconds = e as f64 / 1e9;
        }
        o.headless = true;
    }
    m.hle.start_unix = o.start_unix.unwrap_or(if o.headless {
        811_000_000 // fixed date for determinism (1995-09-13)
    } else {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
    });
    // GOG: JAZZ.EXE is a small launcher for FILE0001.EXE (the CD build)
    if o.data.is_none() && o.exe.eq_ignore_ascii_case("JAZZ.EXE") {
        let p = o.game.join(&o.exe);
        let f = o.game.join("FILE0001.EXE");
        if p.metadata().is_ok_and(|m| m.len() < 16 * 1024) && f.exists() {
            o.exe = "FILE0001.EXE".into();
        }
    }
    let exe_path = match &o.data {
        Some(d) => d.clone(),
        None => {
            let p = o.game.join(&o.exe);
            let dat = o.save.join("jazz.dat");
            if !p.exists() && o.exe.eq_ignore_ascii_case("JAZZ.EXE") && dat.exists() {
                dat
            } else {
                p
            }
        }
    };
    if exe_path != o.game.join(&o.exe) {
        m.hle.data_file = Some(exe_path.clone());
    }
    if !exe_path.exists() {
        eprintln!(
            "Cannot find the game: {} does not exist.\n\nPut this program in your Jazz Jackrabbit 1 folder (the one with JAZZ.EXE)\nor start it with --game FOLDER. --help lists every option.",
            exe_path.display()
        );
        die(1);
    }
    if exe_path == o.game.join(&o.exe) && (o.exe.eq_ignore_ascii_case("JAZZ.EXE") || o.exe.eq_ignore_ascii_case("FILE0001.EXE")) && std::env::var_os("JAZZ_ANY_EXE").is_none() {
        check_exe_version(&exe_path);
    }
    crate::dlog::step("loading the game");
    // setup "Start At": the game's own LAMEPLAY start, unless --args
    if o.args.is_empty() {
        if let Some(a) = cfg.start_args() {
            eprintln!("starting at: {a}");
            o.args = a;
        }
    }
    if let Err(e) = hle::setup(&mut m, &exe_path, &o.args) {
        crate::dlog::log(&format!("setup failed: {e}"));
        eprintln!("setup failed: {e}");
        die(1);
    }
    // a build the port does not fit (shareware): original code only, no
    // added features (they use Holiday Hare addresses)
    let fits = m.hle.build.map_or(true, |b| b.ported());
    if !fits {
        m.exts.clear();
    }
    // shareware data on the v1.3 engine: its files in v1.3's layout
    if fits && crate::swdata::is_shareware(&o.game) {
        for (f, d) in crate::swdata::files(&o.game) {
            m.hle.vfiles.insert(f, d);
        }
    }
    // the Rust game's own sound driver images: the game's MDRV*.MUS files
    // are only read by the emulator oracle (JAZZ_PORT=none), a partial port
    // (JAZZ_PORT=names) or with JAZZ_REAL_DRIVERS
    let whole_port = std::env::var("JAZZ_PORT").map_or(true, |v| v == "all");
    if integ.own_drivers && fits && whole_port && m.hle.seg_bases.len() > 10 && std::env::var_os("JAZZ_REAL_DRIVERS").is_none() {
        for f in [drivers::MLPR, drivers::card_file(&cfg.card)] {
            m.hle.vfiles.insert(f.to_string(), drivers::image(f, &cfg.card).unwrap());
        }
    }
    if m.hle.seg_bases.len() > 3 && fits {
        m.cpu.probe = m.hle.seg_bases[3] + 0x329d;
        m.cpu.probe_armed = true;
    }
    let wide_w = cfg.wide_width();
    if (wide_w.is_some() || cfg.smooth_rate().is_some() || std::env::var_os("JAZZ_SMOOTH_CHECK").is_some() || std::env::var_os("JAZZ_SMOOTH_SIM").is_some() || std::env::var_os("JAZZ_WIDE_LAG").is_some() || cfg.see_through == "always" || cfg.show_coords) && m.hle.seg_bases.len() > 10 && fits {
        m.hw.wide = Some(wide::Tap::new(m.hle.seg_bases[10]));
    }
    m.each_ext(|e, m| e.on_start(m));
    if !o.headless {
        (integ.install)(&mut m);
        let fo = frontend::FrontOpts { cfg: cfg.clone(), record: o.record.clone(), mute: o.mute };
        crate::dlog::log(&format!("output {}, renderer {}, card {}, vsync {}", cfg.output, cfg.renderer, cfg.card, cfg.vsync));
        let r = match cfg.output.as_str() {
            "terminal" => frontend_term::run(&mut m, &cfg),
            "framebuffer" => {
                // no X/Wayland: SDL's KMS/DRM driver, else raw /dev/fb0
                if no_x_display() {
                    unsafe { std::env::set_var("SDL_VIDEODRIVER", "kmsdrm") };
                }
                match frontend::run(&mut m, fo) {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        eprintln!("SDL KMS/DRM unavailable ({e}); using /dev/fb0");
                        frontend_term::run_fbdev(&mut m, &cfg)
                    }
                }
            }
            _ => frontend::run(&mut m, fo),
        };
        crate::dlog::log(&format!("game ended: {:?}", r.as_ref().err()));
        crate::dlog::flush();
        if let Err(e) = r {
            eprintln!("*** {e}\nat {}", m.hle.describe(m.cpu.sreg[cpu::CS], m.cpu.eip));
            die(1);
        }
        return;
    }
    // headless: convert --key events into the replay stream
    for (t, sc) in &o.keys {
        replay_ev.push((When::T((t * 1e9) as u64), *sc));
    }
    // per logic-frame checkpoint (seg4:329d) is always armed: frame-synchronous input
    if m.cpu.probe == 0 && m.hle.seg_bases.len() > 3 {
        m.cpu.probe = m.hle.seg_bases[3] + 0x329d;
        m.cpu.probe_armed = true;
    }
    if o.logic_hashes.is_some() || o.logic_dump.is_some() {
        // per game-frame checkpoint: seg4:329d (HUD/panel update, called once per logic frame)
        m.cpu.probe = m.hle.seg_bases[3] + 0x329d;
        m.cpu.probe_armed = true;
        let mask = logic::volatile_mask();
        let mut out = o.logic_hashes.as_ref().map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap()));
        let mut dump = o.logic_dump.as_ref().map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap()));
        let mut n = 0u64;
        // JAZZ_DUMP_SPANS="a-b,c-d" (hex DGROUP offsets, end exclusive):
        // dump only these bytes per frame instead of all 64K.
        let spans: Vec<(usize, usize)> = std::env::var("JAZZ_DUMP_SPANS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|r| r.split_once('-'))
            .map(|(a, b)| (usize::from_str_radix(a, 16).unwrap(), usize::from_str_radix(b, 16).unwrap()))
            .collect();
        m.on_probe = Some(Box::new(move |m: &mut machine::Machine| {
            use std::io::Write;
            let base = m.hle.seg_bases[10] as usize;
            let dg = &m.hw.ram[base..base + 0x10000];
            if let Some(w) = out.as_mut() {
                let _ = writeln!(w, "{} {:016x}", n, logic::hash_masked(dg, &mask));
            }
            if let Some(w) = dump.as_mut() {
                if spans.is_empty() {
                    let _ = w.write_all(dg);
                } else {
                    for &(a, b) in &spans {
                        let _ = w.write_all(&dg[a..b]);
                    }
                }
            }
            n += 1;
        }));
    }
    // Test pokes: JAZZ_POKES="frame:off=val[,frame:off=val...]" (hex DGROUP
    // offset and value; value > FFh writes a word) at the given logic frame
    // (probe hit), identically in original and port runs. Drives code paths
    // a bot rarely reaches (death: E1C8=0, level exit: E666=1). A frame
    // written `tSECONDS` pokes at that emulated time instead (also inside
    // long port calls, where no probe callback runs).
    if let Some(spec) = std::env::var("JAZZ_POKES").ok().filter(|s| !s.is_empty()) {
        let mut pokes: Vec<(u64, u16, u16, bool)> = Vec::new();
        for p in spec.split(',') {
            let (f, rest) = p.split_once(':').expect("JAZZ_POKES: frame:off=val");
            let (o, v) = rest.split_once('=').expect("JAZZ_POKES: frame:off=val");
            let wide = v.len() > 2;
            if let Some(secs) = f.strip_prefix('t') {
                let t = (secs.parse::<f64>().unwrap() * 1e9) as u64;
                TIMED_POKES.with(|p| {
                    let mut p = p.borrow_mut();
                    p.push((t, u16::from_str_radix(o, 16).unwrap(), u16::from_str_radix(v, 16).unwrap(), wide));
                    p.sort_by_key(|x| x.0);
                });
                continue;
            }
            pokes.push((f.parse().unwrap(), u16::from_str_radix(o, 16).unwrap(), u16::from_str_radix(v, 16).unwrap(), wide));
        }
        let prev = m.on_probe.take();
        let mut prev = prev;
        m.on_probe = Some(Box::new(move |m: &mut machine::Machine| {
            if let Some(cb) = prev.as_mut() {
                cb(m);
            }
            let f = m.probe_hits;
            for &(pf, o, v, wide) in &pokes {
                if pf == f {
                    let a = (m.hle.seg_bases[10] + o as u32) as usize;
                    m.hw.ram[a] = v as u8;
                    if wide {
                        m.hw.ram[a + 1] = (v >> 8) as u8;
                    }
                }
            }
        }));
    }
    // Study patches: JAZZ_CODE_PATCH="seg:off=hexbytes[,...]" writes code
    // bytes at the first logic frame (original code runs only; e.g.
    // 5:4682=c20400 makes SpawnFromCell return: no map actors).
    if let Some(spec) = std::env::var("JAZZ_CODE_PATCH").ok().filter(|s| !s.is_empty()) {
        let patches: Vec<(usize, u16, Vec<u8>)> = spec
            .split(',')
            .map(|p| {
                let (a, b) = p.split_once('=').expect("JAZZ_CODE_PATCH: seg:off=bytes");
                let (s, o) = a.split_once(':').expect("JAZZ_CODE_PATCH: seg:off=bytes");
                let bytes = (0..b.len() / 2).map(|i| u8::from_str_radix(&b[2 * i..2 * i + 2], 16).unwrap()).collect();
                (s.parse().unwrap(), u16::from_str_radix(o, 16).unwrap(), bytes)
            })
            .collect();
        let mut prev = m.on_probe.take();
        let mut done = false;
        m.on_probe = Some(Box::new(move |m: &mut machine::Machine| {
            if let Some(cb) = prev.as_mut() {
                cb(m);
            }
            if !done {
                done = true;
                for (s, o, b) in &patches {
                    let a = (m.hle.seg_bases[s - 1] + *o as u32) as usize;
                    m.hw.ram[a..a + b.len()].copy_from_slice(b);
                }
            }
        }));
    }
    // Test calls: JAZZ_CALLS="frame,S,O,n|f,arg,...;..." calls routine S:O
    // (near or far, args in push order, hex) at that logic frame, so a
    // hooked routine's rare cases get verified.  Arg "sb" passes a far
    // pointer (pushed SS, then offset) to a 128-byte buffer on the stack, and
    // "b+OFF=VAL" tokens fill that buffer first (VAL > FFh: a word); "sb+N"
    // passes a pointer N bytes into the buffer ("so+N": the offset only, a
    // nested routine's static link); "ax=V" (bx cx dx si di es) sets a
    // register for the call, V = HEX, "ds", "ss" or "sb+N" (the buffer's
    // offset); "ds" alone pushes DS.  A "|"
    // token: the args before it stay on the stack after the call (a near
    // string function's result pointer, which its `ret n` leaves).  The
    // registers are put back afterwards; memory effects stay.
    if let Some(spec) = std::env::var("JAZZ_CALLS").ok().filter(|s| !s.is_empty()) {
        let calls: Vec<Vec<String>> = spec.split(';').map(|c| c.split(',').map(|t| t.trim().to_string()).collect()).collect();
        let mut prev = m.on_probe.take();
        m.on_probe = Some(Box::new(move |m: &mut machine::Machine| {
            if let Some(cb) = prev.as_mut() {
                cb(m);
            }
            for c in &calls {
                if c[0].parse::<u64>().ok() != Some(m.probe_hits) {
                    continue;
                }
                let seg: usize = c[1].parse().unwrap();
                let off = u16::from_str_radix(&c[2], 16).unwrap();
                let saved = m.cpu.clone();
                let (t0, f0) = (m.hw.now, m.probe_hits);
                let sp = m.cpu.sp().wrapping_sub(0x200);
                m.cpu.set16(cpu::ESP, sp);
                let ss = m.cpu.sreg[cpu::SS];
                let sb = m.hw.sel_base(ss) + sp as u32;
                for i in 0..0x80 {
                    m.hw.ram[(sb + i) as usize] = 0;
                }
                let mut args = Vec::new();
                let mut kept = 0;
                for t in &c[4..] {
                    if t == "|" {
                        kept = args.len();
                        continue;
                    }
                    // register arguments: ax=V etc. (register-interface helpers)
                    if let Some((r, v)) = t.split_once('=').filter(|(r, _)| matches!(*r, "ax" | "bx" | "cx" | "dx" | "si" | "di" | "es")) {
                        let val = match v {
                            "ds" => m.cpu.sreg[cpu::DS],
                            "ss" => ss,
                            _ => match v.strip_prefix("sb+") {
                                Some(o) => sp.wrapping_add(u16::from_str_radix(o, 16).unwrap()),
                                None => u16::from_str_radix(v, 16).unwrap(),
                            },
                        };
                        if r == "es" {
                            m.cpu.load_seg(&mut m.hw, cpu::ES, val).unwrap();
                            continue;
                        }
                        let k = match r { "ax" => cpu::EAX, "bx" => cpu::EBX, "cx" => cpu::ECX, "dx" => cpu::EDX, "si" => cpu::ESI, _ => cpu::EDI };
                        m.cpu.set16(k, val);
                        continue;
                    }
                    if t == "ds" {
                        args.push(m.cpu.sreg[cpu::DS]);
                        continue;
                    }
                    // g:OFF pushes the DGROUP word at OFF (e.g. a buffer selector)
                    if let Some(o) = t.strip_prefix("g:") {
                        let a = m.hle.seg_bases[10] + u32::from_str_radix(o, 16).unwrap();
                        args.push(m.hw.ram[a as usize] as u16 | (m.hw.ram[a as usize + 1] as u16) << 8);
                        continue;
                    }
                    if let Some(p) = t.strip_prefix("b+") {
                        let (o, v) = p.split_once('=').unwrap();
                        let (o, wide) = (u32::from_str_radix(o, 16).unwrap(), v.len() > 2);
                        let v = u16::from_str_radix(v, 16).unwrap();
                        m.hw.ram[(sb + o) as usize] = v as u8;
                        if wide {
                            m.hw.ram[(sb + o + 1) as usize] = (v >> 8) as u8;
                        }
                    } else if t == "sb" {
                        args.extend([ss, sp]);
                    } else if let Some(o) = t.strip_prefix("sb+") {
                        // a far pointer into the buffer at offset o
                        args.extend([ss, sp.wrapping_add(u16::from_str_radix(o, 16).unwrap())]);
                    } else if let Some(o) = t.strip_prefix("so+") {
                        // only the SS offset into the buffer (a nested
                        // routine's static link)
                        args.push(sp.wrapping_add(u16::from_str_radix(o, 16).unwrap()));
                    } else {
                        args.push(u16::from_str_radix(t, 16).unwrap());
                    }
                }
                let r = if c[3] == "n" {
                    for &a in &args[..kept] {
                        m.cpu.push16(&mut m.hw, a);
                    }
                    match integ.call_near {
                        Some(f) => f(m, seg, off, &args[kept..]),
                        None => Err("test calls need the game port".into()),
                    }
                } else {
                    for &a in &args {
                        m.cpu.push16(&mut m.hw, a);
                    }
                    let sel = m.hle.seg_sels[seg - 1];
                    match integ.call_far {
                        Some(f) => f(m, sel, off),
                        None => Err("test calls need the game port".into()),
                    }
                };
                if let Err(e) = r {
                    eprintln!("[calls] {}: {}", c.join(","), e);
                }
                if std::env::var_os("JAZZ_CALLS_LOG").is_some() {
                    eprintln!("[calls] {} took {} ns, {} frames", c.join(","), m.hw.now - t0, m.probe_hits - f0);
                }
                m.cpu = saved;
            }
        }));
    }
    if let Some(spec) = std::env::var("JAZZ_PROBE").ok().filter(|s| !s.is_empty()) {
        // segN:off
        let (sg, off) = spec.trim_start_matches("seg").split_once(':').unwrap();
        let sg: usize = sg.parse().unwrap();
        m.cpu.probe = m.hle.seg_bases[sg - 1] + u32::from_str_radix(off, 16).unwrap();
        m.cpu.probe_armed = true;
        if std::env::var_os("JAZZ_PROBE_REGS").is_some() {
            // debug: print the registers at each probe arrival
            let mut prev = m.on_probe.take();
            m.on_probe = Some(Box::new(move |m: &mut machine::Machine| {
                if let Some(cb) = prev.as_mut() {
                    cb(m);
                }
                let c = &m.cpu;
                eprintln!("[probe {}] ax {:04x} bx {:04x} dx {:04x} ssbase {:x} ss:sp {:04x}:{:04x} bp {:04x} ds {:04x} es {:04x} di {:04x} si {:04x}", m.probe_hits, c.ax(), c.r[cpu::EBX] as u16, c.r[cpu::EDX] as u16, m.hw.sel_base(c.sreg[cpu::SS]), c.sreg[cpu::SS], c.sp(), c.bp(), c.sreg[cpu::DS], c.sreg[cpu::ES], c.r[cpu::EDI] as u16, c.r[cpu::ESI] as u16);
            }));
        }
    }
    if let Some(lin) = std::env::var("JAZZ_WATCHL").ok().and_then(|v| u32::from_str_radix(&v, 16).ok()) {
        // JAZZ_WATCHL=<linear hex>: write watchpoint at any address
        machine::WATCH_LIN.store(lin, std::sync::atomic::Ordering::Relaxed);
    }
    if let Some(off) = std::env::var("JAZZ_WATCHW").ok().and_then(|v| u32::from_str_radix(&v, 16).ok()) {
        machine::WATCH_LIN.store(m.hle.seg_bases[10] + off, std::sync::atomic::Ordering::Relaxed);
    }
    let fh = o.frame_hashes.as_ref().map(|p| std::io::BufWriter::new(std::fs::File::create(p).unwrap()));
    if fh.is_some() {
        m.hw.vga.frame_log = Some(Vec::new());
    }
    // --dump: every 35th frame (JAZZ_DUMP_EVERY=n to change)
    let dump_every: u64 = std::env::var("JAZZ_DUMP_EVERY").ok().and_then(|v| v.parse().ok()).filter(|&n| n > 0).unwrap_or(35);
    let mut lock_done: Vec<u64> = Vec::new();
    if let Some(d) = &o.dump {
        std::fs::create_dir_all(d).ok();
    }
    (integ.install)(&mut m);
    let step = o.step_us * 1000;
    let end = (o.seconds * 1e9) as u64;
    m.deadline = end;
    // JAZZ_TEST_PUMP: a front-end pump that only counts its calls (checks
    // that the window's pump runs while the program is all Rust)
    // (calls, last call's virtual time, longest gap, virtual time of that gap)
    let test_pump = std::rc::Rc::new(std::cell::Cell::new((0u64, 0u64, 0u64, 0u64)));
    if std::env::var_os("JAZZ_TEST_PUMP").is_some() {
        let tp = test_pump.clone();
        m.pump = Some(Box::new(move |m: &mut machine::Machine| {
            let (n, last, gap, at) = tp.get();
            let g = m.hw.now.saturating_sub(last);
            tp.set((n + 1, m.hw.now, gap.max(g), if g > gap { m.hw.now } else { at }));
            false
        }));
    }
    // JAZZ_PUMP_WALL=MS: print every wall-clock gap between pump calls
    // over MS (headless runs have no pacing: how long work between two
    // chances to show a frame really takes)
    if let Some(lim) = std::env::var("JAZZ_PUMP_WALL").ok().and_then(|v| v.parse::<f64>().ok()) {
        let mut last = std::time::Instant::now();
        m.pump = Some(Box::new(move |m: &mut machine::Machine| {
            let g = last.elapsed().as_secs_f64() * 1e3;
            if g > lim {
                eprintln!("[pump wall] {g:.1} ms before t {:.3}s", m.hw.now as f64 / 1e9);
            }
            last = std::time::Instant::now();
            false
        }));
    }
    // JAZZ_WIDE_LAG=1: how long after each level frame's retrace the
    // game's level picture (wide::Tap) matches it (the front end waits
    // up to 12 ms for it)
    if std::env::var_os("JAZZ_WIDE_LAG").is_some() {
        let mut seen = (u64::MAX, 0u64, false);
        let mut hist = [0u64; 8];
        let mut miss = 0u64;
        m.pump_ns = 500_000;
        m.pump = Some(Box::new(move |m: &mut machine::Machine| {
            let fc = m.hw.vga.frame_count;
            if fc != seen.0 {
                if seen.0 != u64::MAX && !seen.2 {
                    miss += 1;
                }
                seen = (fc, m.hw.now, false);
            }
            if let Some(t) = m.hw.wide.as_ref() {
                let level = t.valid && fc.saturating_sub(t.frame) < 8;
                if !level {
                    seen.2 = true;
                } else if !seen.2 && t.start == m.hw.vga.shown_start {
                    seen.2 = true;
                    hist[((m.hw.now - seen.1) / 2_000_000).min(7) as usize] += 1;
                }
            }
            if fc % 700 == 0 && fc != 0 && m.hw.now == seen.1 {
                eprintln!("[wide lag] per 2 ms: {hist:?}, never matched {miss}");
            }
            false
        }));
    }
    // JAZZ_SMOOTH_SIM=HZ:DIR:FROM:TO: the smooth view (setup Frame Rate)
    // simulated headless: a picture every 1/HZ s of virtual time, written
    // as PNGs to DIR between FROM and TO seconds
    if let Ok(spec) = std::env::var("JAZZ_SMOOTH_SIM") {
        let v: Vec<&str> = spec.split(':').collect();
        let hz: u64 = v[0].parse().unwrap();
        let dir = PathBuf::from(v[1]);
        let (from, to) = ((v[2].parse::<f64>().unwrap() * 1e9) as u64, (v[3].parse::<f64>().unwrap() * 1e9) as u64);
        let mut sm = crate::smooth::Smooth::new();
        let mut next = 0u64;
        let mut n = 0u64;
        m.pump_ns = 1_000_000;
        m.pump = Some(Box::new(move |m: &mut machine::Machine| {
            sm.observe(m);
            if m.hw.now >= next {
                next += 1_000_000_000 / hz;
                if (from..to).contains(&m.hw.now) {
                    let f = sm.picture(m, m.hw.now).unwrap_or_else(|| m.hw.vga.front.clone());
                    let _ = std::fs::write(dir.join(format!("p{n:05}.png")), png::frame_png(&f));
                    n += 1;
                }
            }
            false
        }));
    }
    // per-slice outputs (frame hashes, dumps, snapshots): written by the
    // top-level loop, and by the feeder while Rust routines run the original
    // code nested (up to the whole program under the ported entry point)
    let outs = std::rc::Rc::new(std::cell::RefCell::new(Outputs { fh, last_fc: 0, dump: o.dump.clone(), dump_every, snaps: o.snaps.clone(), wide_w }));
    // replay queue, shared with the nested-run feeder
    let rq = std::rc::Rc::new(std::cell::RefCell::new((replay_ev, 0usize)));
    {
        let rq = rq.clone();
        let outs = outs.clone();
        m.feeder = Some(Box::new(move |m: &mut machine::Machine| {
            if !(integ.nested)(m) {
                m.next_input = u64::MAX;
                return;
            }
            let mut q = rq.borrow_mut();
            feed_due(m, &mut q);
            m.next_input = if q.1 < q.0.len() { due(m, q.0[q.1].0).unwrap_or(u64::MAX) } else { u64::MAX };
            if let Some(t) = next_timed_poke() {
                m.next_input = m.next_input.min(t);
            }
            let mut o = outs.borrow_mut();
            o.after_slice(m);
            if let Some(t) = o.next_snap(m.hw.now) {
                m.next_input = m.next_input.min(t);
            }
        }));
    }
    let t0 = std::time::Instant::now();
    while m.hw.now < end && m.exited.is_none() {
        feed_due(&mut m, &mut rq.borrow_mut());
        let mut target = (m.hw.now + step).min(end);
        if let Some(t) = next_timed_poke() {
            target = target.min(t.max(m.hw.now + 1));
        }
        {
            let q = rq.borrow();
            if q.1 < q.0.len() {
                if let Some(t) = due(&m, q.0[q.1].0) {
                    target = target.min(t);
                }
            }
        }
        for (t, n) in &o.locksteps {
            if *t > m.hw.now {
                target = target.min(*t);
            } else if *t <= m.hw.now && *t + step > m.hw.now && m.hw.wlog.is_none() && !lock_done.contains(t) {
                lock_done.push(*t);
                let t0 = std::time::Instant::now();
                match lockstep::Lockstep::new(&mut m).and_then(|mut l| l.run(&mut m, *n)) {
                    Ok(r) => {
                        eprintln!("[lockstep @{:.2}s] compared {} synced {} in {:.1}s, mismatching opcodes: {}", *t as f64 / 1e9, r.compared, r.synced, t0.elapsed().as_secs_f64(), r.mismatches.len());
                        for (k, (cnt, ex)) in &r.mismatches {
                            eprintln!("  op {k}: {cnt}x  {ex}");
                        }
                    }
                    Err(e) => eprintln!("[lockstep] error: {e}"),
                }
            }
        }
        {
            let mut ou = outs.borrow_mut();
            ou.take_snaps(&m, step);
            if let Some(t) = ou.next_snap(m.hw.now) {
                target = target.min(t);
            }
        }
        let target = target.max(m.hw.now + 1);
        if let Err(e) = m.run_until(target) {
            // the run's end reached inside the (nested) ported program
            if !(m.exited.is_some() || m.hw.now >= end) {
                eprintln!("\n*** {e}");
                eprintln!("at {}", m.hle.describe(m.cpu.sreg[cpu::CS], m.cpu.eip));
            }
            break;
        }
        outs.borrow_mut().after_slice(&mut m);
    }
    // frames logged since the last slice (e.g. a program end inside a
    // nested Rust call, where the loop above didn't run again)
    outs.borrow_mut().after_slice(&mut m);
    if let Some(w) = outs.borrow_mut().fh.as_mut() {
        use std::io::Write;
        let _ = w.flush();
    }
    if let Some(p) = &cov_path {
        // per NE segment: list executed offsets as bitmap + indirect call targets
        use std::io::Write;
        let mut f = std::fs::File::create(p).unwrap();
        let cov = m.cpu.cov.as_ref().unwrap();
        for (i, &b) in m.hle.seg_bases.iter().enumerate() {
            let mut bits = Vec::with_capacity(8192);
            for k in 0..8192usize {
                bits.push(cov[(b as usize) / 8 + k]);
            }
            let hex: String = bits.iter().map(|x| format!("{:02x}", x)).collect();
            writeln!(f, "seg{} {}", i + 1, hex).ok();
        }
        // JAZZ_COVLIN=base,base: 64K of coverage from these linear addresses
        // (code loaded at run time, e.g. the sound drivers)
        for b in std::env::var("JAZZ_COVLIN").unwrap_or_default().split(',').filter_map(|x| u32::from_str_radix(x.trim(), 16).ok()) {
            let hex: String = (0..8192usize).map(|k| format!("{:02x}", cov.get(b as usize / 8 + k).copied().unwrap_or(0))).collect();
            writeln!(f, "lin{:x} {}", b, hex).ok();
        }
        for (cs, ip, ccs, cip) in m.cpu.icalls.as_ref().unwrap() {
            let d = m.hw.desc(*cs).unwrap_or_default();
            let owner = m.hle.globals.iter().find(|(_, g)| d.base >= g.0 && d.base < g.0 + g.1).map(|(h, g)| format!("global {:04x} base {:x} size {:x}", h, g.0, g.1)).unwrap_or_default();
            writeln!(f, "icall {} from {} base={:x} code={} {}", m.hle.describe(*cs, *ip), m.hle.describe(*ccs, *cip), d.base, d.code, owner).ok();
        }
    }
    if let Ok(spec) = std::env::var("JAZZ_DUMPSEL") {
        // JAZZ_DUMPSEL=sel:file  dumps 64K of a selector's segment
        let (sel, f) = spec.split_once(':').unwrap();
        let b = m.hw.sel_base(u16::from_str_radix(sel, 16).unwrap()) as usize;
        std::fs::write(f, &m.hw.ram[b..b + 0x10000]).ok();
    }
    if let Ok(spec) = std::env::var("JAZZ_DUMPLIN") {
        // JAZZ_DUMPLIN=hexaddr:len:file
        let v: Vec<&str> = spec.split(':').collect();
        let a = usize::from_str_radix(v[0], 16).unwrap();
        let n = usize::from_str_radix(v[1], 16).unwrap();
        std::fs::write(v[2], &m.hw.ram[a..a + n]).ok();
    }
    if m.pump.take().is_some() {
        let (n, last, gap, at) = test_pump.get();
        let gap = gap.max(m.hw.now.saturating_sub(last));
        eprintln!("[test pump] {n} calls over virtual {:.2}s, longest gap {:.1} ms (at {:.2}s)", m.hw.now as f64 / 1e9, gap as f64 / 1e6, at as f64 / 1e9);
    }
    eprintln!("\n--- console ---\n{}", String::from_utf8_lossy(&m.hle.console));
    eprintln!("--- virtual {:.2}s, host {:.2}s, {} insns, frames {} ---", m.hw.now as f64 / 1e9, t0.elapsed().as_secs_f64(), m.cpu.icount, m.hw.vga.frame_count);
    if let Some(p) = &o.wav {
        // all audio produced (SB stereo at its rate, else PC speaker at 44.1k), through the configured fx
        let (pcm, rate): (Vec<i16>, u32) = if m.hw.gus.as_ref().map_or(false, |g| !g.out.is_empty()) {
            let g = m.hw.gus.as_mut().unwrap();
            (std::mem::take(&mut g.out), g.out_rate)
        } else if !m.hw.sb.out.is_empty() {
            (std::mem::take(&mut m.hw.sb.out), m.hw.sb.out_rate)
        } else {
            (m.hw.speaker.out.iter().flat_map(|&v| [v, v]).collect(), pc::SPEAKER_RATE as u32)
        };
        let mut fx = frontend::AudioFx::new(&cfg, rate);
        let pcm: Vec<i16> = pcm.chunks(2).flat_map(|c| {
            let (l, r) = fx.process(c[0] as f64, c[1] as f64);
            [l, r]
        }).collect();
        let mut w = Vec::new();
        let data_len = (pcm.len() * 2) as u32;
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data_len).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 4).to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data_len.to_le_bytes());
        for v in &pcm {
            w.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(p, w).ok();
        eprintln!("wrote {} ({:.1}s at {} Hz)", p.display(), pcm.len() as f64 / 2.0 / rate as f64, rate);
    }
    (integ.report)(&mut m);
    eprintln!("state hash: {:016x}", m.state_hash());
    if std::env::var("JAZZ_DUMPSTATE").is_ok() {
        std::fs::write(std::env::var("JAZZ_DUMPSTATE").unwrap(), &m.hw.ram[..0x1000000]).ok();
        eprintln!("cpu: {}", debug::dump_regs(&m.cpu));
    }
    eprintln!("probe hits: {}  PIT ch0 reload {} ({:.2} Hz)", m.probe_hits, m.hw.pit.ch[0].reload, 1193182.0 / m.hw.pit.ch[0].reload as f64);
    eprintln!("exit: {:?} slices {} skipped insns {}", m.exited, m.slices, m.skipped);
    eprintln!("unhandled: {:?}", m.hle.unhandled);
    eprintln!("sb: dsp cmds {} rate {} samples {}", m.hw.sb.dsp_cmds, m.hw.sb.out_rate, m.hw.sb.out.len() / 2);
    eprintln!("unknown ports: {:x?}", m.hw.unknown_ports);
    if let Some(p) = &m.profile {
        let mut v: Vec<_> = p.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        for ((cs, ip), n) in v.iter().take(15) {
            eprintln!("  {:>8} {}", n, m.hle.describe(*cs, *ip));
        }
        if let Some(((cs, ip), _)) = v.first() {
            let a = m.hw.lin(*cs, ip.saturating_sub(32));
            let b = m.hw.read_bytes(a, 64);
            eprintln!("code @-32: {}", b.iter().map(|x| format!("{:02x}", x)).collect::<String>());
        }
    }
    eprintln!("at {} \n{}", m.hle.describe(m.cpu.sreg[cpu::CS], m.cpu.eip), debug::dump_regs(&m.cpu));
}

#[cfg(test)]
mod bench {
    #[test]
    fn loop_speed() {
        use crate::cpu::*;
        let mut hw = crate::machine::Hw::new();
        let s = hw.alloc_selectors(1).unwrap();
        hw.set_desc(s, Descriptor { base: 0x100000, limit: 0xFFFF, code: true, writable: true, big: false, present: true });
        // L: dec cx ; jnz L ; dec dx ; jnz L ; hlt
        let code = [0x49, 0x75, 0xFD, 0x4A, 0x75, 0xFA, 0xF4];
        hw.ram[0x100000..0x100000 + code.len()].copy_from_slice(&code);
        let mut c = Cpu::new();
        c.load_seg(&mut hw, CS, s).unwrap();
        c.load_seg(&mut hw, SS, s).unwrap();
        c.set_cx(0xFFFF);
        c.set_dx(1000);
        let t = std::time::Instant::now();
        while !c.halted {
            c.run(&mut hw, 100000);
        }
        let el = t.elapsed().as_secs_f64();
        eprintln!("{} insns in {:.3}s = {:.1} MIPS", c.icount, el, c.icount as f64 / el / 1e6);
    }
}

/// The picture shown for the current frame: the stock frame, or with the
/// expanded widescreen view, the wider picture built around it
/// JAZZ_SMOOTH_CHECK: the smooth view drawn at the shown frame's own camera
/// against the stock frame (level view rows): how many pixels differ
fn smooth_check(m: &machine::Machine) {
    thread_local!(static ST: std::cell::RefCell<(u64, u64, u64, u64, f64)> = Default::default());
    let Some(t) = m.hw.wide.as_ref() else { return };
    let f = &m.hw.vga.front;
    if f.text_mode || !t.valid || t.start != m.hw.vga.crtc_start() || m.hw.vga.frame_count.saturating_sub(t.frame) >= 8 {
        return;
    }
    let base = |s: u16| m.hw.sel_base(s);
    let mm = wide::Mem { ram: &m.hw.ram[..], dgroup: t.dgroup, vram: &m.hw.vga.planes[..], base: &base, map_copy: None };
    let mut out = f.clone();
    if !wide::render_view(&mut out, &mm, t.cam_x as i32, t.cam_y as i32, &t.list, t.count, &|_| (0, 0)) {
        return;
    }
    let n = 320 * wide::VIEW_LINES;
    let rgb = |p: u8| f.palette[p as usize] & 0xFF_FFFF;
    let diff = (0..n).filter(|&i| rgb(out.pixels[i]) != rgb(f.pixels[i])).count() as u64;
    if std::env::var_os("JAZZ_SMOOTH_PREV").is_some() {
        // the same frame drawn at the previous tap's camera
        thread_local!(static PREV: std::cell::RefCell<((i32, i32), (i32, i32), u64, [u64; 3])> = Default::default());
        PREV.with(|p| {
            let mut p = p.borrow_mut();
            let cur = (t.cam_x as i32, t.cam_y as i32);
            if cur != p.1 {
                p.0 = p.1;
                p.1 = cur;
            }
            let mut o2 = f.clone();
            wide::render_view(&mut o2, &mm, p.0 .0, p.0 .1, &t.list, t.count, &|_| (0, 0));
            let d2 = (0..n).filter(|&i| rgb(o2.pixels[i]) != rgb(f.pixels[i])).count() as u64;
            let k = if d2 < diff { 0 } else if d2 == diff { 1 } else { 2 };
            p.3[k] += 1;
            p.2 += 1;
            if p.2 % 1000 == 0 {
                eprintln!("[smooth prev] prev cam better {} / same {} / tap cam better {}", p.3[0], p.3[1], p.3[2]);
            }
        });
    }
    if std::env::var_os("JAZZ_SMOOTH_DX").is_some() {
        // best horizontal offset of the drawn view vs the stock one
        let d = |dx: i32| {
            let mut c = 0;
            for y in 0..wide::VIEW_LINES {
                for x in 8..312i32 {
                    if rgb(out.pixels[y * 320 + (x + dx) as usize]) != rgb(f.pixels[y * 320 + x as usize]) {
                        c += 1;
                    }
                }
            }
            c
        };
        let best = (-4..=4).min_by_key(|&dx| d(dx)).unwrap();
        let pitch = m.hw.vga.crtc[0x13] as u32 * 2;
        eprintln!("[smooth dx] cam {} {} start {} pan {} pitch {} startcol {} best {best} d0 {} dbest {}", t.cam_x, t.cam_y, t.start, m.hw.vga.attr[0x13], pitch, t.start as u32 % pitch.max(1), d(0), d(best));
    }
    ST.with(|st| {
        let mut st = st.borrow_mut();
        st.0 += 1;
        st.1 += diff;
        if diff == 0 {
            st.2 += 1;
        }
        if diff > st.3 {
            st.3 = diff;
            if let Ok(d) = std::env::var("JAZZ_SMOOTH_WORST") {
                let _ = std::fs::write(format!("{d}/worst_stock.png"), png::frame_png(f));
                let _ = std::fs::write(format!("{d}/worst_smooth.png"), png::frame_png(&out));
            }
            st.4 = m.hw.now as f64 / 1e9;
        }
        let at = std::env::var("JAZZ_SMOOTH_AT").ok().and_then(|v| v.parse::<f64>().ok()).map(|v| (v * 1e9) as u64);
        if let (Some(at), Ok(d)) = (at, std::env::var("JAZZ_SMOOTH_WORST")) {
            if m.hw.now >= at && !std::path::Path::new(&format!("{d}/at_stock.png")).exists() {
                let _ = std::fs::write(format!("{d}/at_stock.png"), png::frame_png(f));
                let _ = std::fs::write(format!("{d}/at_smooth.png"), png::frame_png(&out));
            }
        }
        if st.0 == 3000 {
            if let Ok(d) = std::env::var("JAZZ_SMOOTH_WORST") {
                let _ = std::fs::write(format!("{d}/typ_stock.png"), png::frame_png(f));
                let _ = std::fs::write(format!("{d}/typ_smooth.png"), png::frame_png(&out));
            }
        }
        if st.0 % 500 == 0 || std::env::var_os("JAZZ_SMOOTH_EACH").is_some() {
            eprintln!("[smooth check] {} level frames: {} identical, mean {:.1} px differ, worst {} px at {:.2}s", st.0, st.2, st.1 as f64 / st.0 as f64, st.3, st.4);
        }
    });
}

pub fn shown(m: &machine::Machine, wide_w: Option<usize>) -> vga::Frame {
    match (wide_w, m.hw.wide.as_ref()) {
        (Some(w), Some(t)) => {
            let base = |s: u16| m.hw.sel_base(s);
            let mm = wide::Mem { ram: &m.hw.ram[..], dgroup: t.dgroup, vram: &m.hw.vga.planes[..], base: &base, map_copy: None };
            wide::compose(&m.hw.vga.front, w, t, m.hw.vga.shown_start, m.hw.vga.frame_count, &mm)
        }
        (None, Some(t)) => {
            let base = |s: u16| m.hw.sel_base(s);
            let mm = wide::Mem { ram: &m.hw.ram[..], dgroup: t.dgroup, vram: &m.hw.vga.planes[..], base: &base, map_copy: None };
            wide::reveal_front(&m.hw.vga.front, t, m.hw.vga.shown_start, m.hw.vga.frame_count, &mm).unwrap_or_else(|| m.hw.vga.front.clone())
        }
        _ => m.hw.vga.front.clone(),
    }
}
