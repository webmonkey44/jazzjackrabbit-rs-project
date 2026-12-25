//! The original JJ1 game as the bot's other playground: each rollout runs the JJ1 program (`jazz`, the
//! jazz14Sdl build) headless on the level (`LAMEPLAY W L`) with an input log made from the steps, and reads the
//! player back from its `JAZZ_PTRACE=1` lines (one per level frame: `PT n ... x X y Y ... lv LIVES ...`).
//!
//! JJ1 positions are the converted level's less a small offset (JJ1 gives the player's corner, the conversion its
//! middle; measured on jj1w00l0: JJ1 (0, 289) at the start, the conversion (12, 299)), so the converted level's
//! tile map stands for JJ1's: the bot sees the same situations in both games, and the places reached in each can be
//! compared cell by cell (a place JJ1 reaches and the conversion doesn't is a conversion bug).

use super::{Cell, Env, Played, Report, Step, CELL};
use jazz2_core::level::{action, Level};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;

/// The JJ1 player's position in the converted level: add this
pub const OFFSET: (f32, f32) = (12.0, 10.0);
/// The level frame the first step starts on (the mkbot convention: ~1 s of GET READY first)
pub const FIRST_FRAME: i32 = 60;

pub struct Jj1Env {
    pub bin: PathBuf,
    /// a save folder with SOUNDCRD.INF and a CONFIG.000 with the joystick off (byte 0 = 0)
    pub save: PathBuf,
    /// "LAMEPLAY W L" (odd worlds "/LAMEPLAY W L", as tools/levels.sh)
    pub args: String,
    pub name: String,
    /// the converted level, for the map
    pub map: Level,
    pub work: PathBuf,
    /// the folder the JJ1 program runs in (it finds JAZZ.EXE's folder from there)
    pub cwd: PathBuf,
    last_pos: Option<(f32, f32)>,
    /// every frame of the last rollout: (step frame from 1, x, y) in the converted level's pixels
    pub trace: Vec<(i32, f32, f32)>,
    /// --extras: the enhancement switched on for the rollouts (None: the game as it is)
    pub extra: Option<&'static super::extras::Extra>,
    /// write the logic hashes of the next rollouts here (--logic-hashes)
    pub hashes: Option<PathBuf>,
    /// every frame of the last rollout as the trace gives it
    pub rows: Vec<super::extras::Row>,
    /// the program's output of the last rollout
    pub text: String,
}

impl Jj1Env {
    pub fn new(bin: PathBuf, save: PathBuf, name: &str, map: Level, work: PathBuf, cwd: PathBuf) -> Option<Self> {
        // "EPISODE/jj1wWWlL" -> world WW, level L
        let base = name.rsplit('/').next()?;
        let rest = base.strip_prefix("jj1w")?;
        let (w, l) = rest.split_once('l')?;
        let (w, l): (u32, u32) = (w.parse().ok()?, l.parse().ok()?);
        let args = format!("{}LAMEPLAY {w} {l}", if w % 2 == 1 { "/" } else { "" });
        let _ = std::fs::create_dir_all(&work);
        // a save folder of its own: the game reads and writes CONFIG.000 there, and the workers run at once
        // (a shared one sent some runs out at the start, "jj1_run_failed" with no frames)
        let own = work.join("save");
        let _ = std::fs::create_dir_all(&own);
        if let Ok(rd) = std::fs::read_dir(&save) {
            for e in rd.flatten() {
                if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    let _ = std::fs::copy(e.path(), own.join(e.file_name()));
                }
            }
        }
        Some(Jj1Env { bin, save: own, args, name: name.to_string(), map, work, cwd, last_pos: None, trace: Vec::new(), extra: None, hashes: None, rows: Vec::new(), text: String::new() })
    }

    /// The input log for the steps (key down at the step's first frame, up after it)
    fn log_of(steps: &[Step]) -> (String, i32) {
        let keys = [
            (action::LEFT, 0x4bu8),
            (action::RIGHT, 0x4d),
            (action::UP, 0x48),
            (action::DOWN, 0x50),
            (action::JUMP, 0x2d),
            (action::FIRE, 0x2e),
        ];
        let mut s = String::from("# jazz input log v1 start_unix=811000000\n2000000000 1c\n2080000000 9c\n4000000000 1c\n4080000000 9c\n");
        // a key held over several steps stays down (no release and press again at the step's edge)
        let mut f = FIRST_FRAME;
        let mut held = 0u64;
        for st in steps {
            for &(a, sc) in &keys {
                let bit = 1u64 << a;
                if held & bit != 0 && st.bits & bit == 0 {
                    let _ = writeln!(s, "f {f} 0 {:02x}", sc | 0x80);
                }
            }
            for &(a, sc) in &keys {
                let bit = 1u64 << a;
                if held & bit == 0 && st.bits & bit != 0 {
                    let _ = writeln!(s, "f {f} 0 {sc:02x}");
                }
            }
            held = st.bits;
            f += st.frames as i32;
        }
        for &(a, sc) in &keys {
            if held & (1u64 << a) != 0 {
                let _ = writeln!(s, "f {f} 0 {:02x}", sc | 0x80);
            }
        }
        // the end: past the last step, in the log's virtual nanoseconds (6.5 s to frame 60, then 60 frames a second)
        let secs = 6.5 + (f - FIRST_FRAME) as f64 / 60.0 + 0.5;
        let _ = writeln!(s, "end {}", (secs * 1e9) as u64);
        (s, f)
    }
}

impl Env for Jj1Env {
    fn rollout(&mut self, steps: &[Step], from: usize) -> Played {
        let mut out = Played::new();
        let (log, end_frame) = Jj1Env::log_of(steps);
        let log_path = self.work.join("in.log");
        if std::fs::write(&log_path, log).is_err() {
            out.died = true;
            return out;
        }
        let mut cmd = Command::new(&self.bin);
        cmd.current_dir(&self.cwd)
            .env("JAZZ_PTRACE", "1")
            .env("JAZZ_PORT", "all")
            .args(["--save"])
            .arg(&self.save)
            .args(["--card", "sb16", "--args", &self.args, "--replay"])
            .arg(&log_path);
        if let Some(x) = self.extra {
            cmd.env("JAZZ_PORT_REPORT", "1").args(x.args);
        }
        if let Some(h) = &self.hashes {
            cmd.arg("--logic-hashes").arg(h);
        }
        let res = cmd.output();
        let Ok(res) = res else {
            out.died = true;
            return out;
        };
        let text = String::from_utf8_lossy(&res.stdout).into_owned() + &String::from_utf8_lossy(&res.stderr);
        // step frames are counted from 1 at FIRST_FRAME (the steps' own count)
        let record_from = FIRST_FRAME + super::frames_before(steps, from);
        let mut last_cell = None;
        let mut last_lives = None;
        let mut last_frame = 0;
        let mut pos = None;
        self.trace.clear();
        self.rows.clear();
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("PT ") else { continue };
            let w: Vec<&str> = rest.split_whitespace().collect();
            let field = |name: &str| w.iter().position(|v| *v == name).and_then(|i| w.get(i + 1)).and_then(|v| v.parse::<i32>().ok());
            let (Some(n), Some(x), Some(y)) = (w.first().and_then(|v| v.parse::<i32>().ok()), field("x"), field("y")) else { continue };
            let lives = field("lv").unwrap_or(0);
            let get = |k: &str| field(k).unwrap_or(0);
            self.rows.push(super::extras::Row { frame: n - FIRST_FRAME, x, y, vx: get("vx"), vy: get("vy"), gun: get("g"), ammo: get("am"), health: get("e1c8"), lives });
            last_frame = n;
            if let Some(l) = last_lives {
                // with an enhancement on, play on past a death (unlimited lives keeps the count)
                if lives < l && self.extra.is_none() {
                    out.died = true;
                    break;
                }
            }
            last_lives = Some(lives);
            let (px, py) = (x as f32 + OFFSET.0, y as f32 + OFFSET.1);
            pos = Some((px, py));
            self.trace.push((n - FIRST_FRAME, px, py));
            if n > record_from {
                let c: Cell = ((px / CELL).floor() as i32, (py / CELL).floor() as i32);
                if last_cell != Some(c) {
                    // as a step frame (from 1), the way the archive counts
                    out.cells.push((c, n - FIRST_FRAME));
                    last_cell = Some(c);
                }
            }
        }
        // LAMEPLAY ends the program at the level's exit: the trace stops well before the input does
        if !out.died && last_frame > 0 && last_frame + 20 < end_frame && text.contains("--- virtual") {
            out.exit = true;
        }
        if last_frame == 0 {
            out.reports.push(Report {
                kind: "jj1_run_failed",
                level: self.name.clone(),
                frame: 0,
                x: 0.0,
                y: 0.0,
                detail: text.lines().rev().take(3).collect::<Vec<_>>().join(" | "),
                steps: steps.to_vec(),
            });
            out.died = true;
        }
        out.frames = last_frame - FIRST_FRAME;
        self.last_pos = pos;
        if let Some(x) = self.extra {
            for r in super::extras::check(x, &self.name, &self.rows, &text, steps) {
                out.reports.push(r);
            }
            // a death ends the rollout for the archive as before
            if self.rows.windows(2).any(|w| w[1].lives < w[0].lives) {
                out.died = true;
            }
        }
        self.text = text;
        out
    }
    fn interactive(&self) -> bool {
        false
    }
    fn position(&mut self) -> Option<(f32, f32)> {
        self.last_pos
    }
    fn map(&mut self) -> &mut Level {
        &mut self.map
    }
    fn game(&self) -> &'static str {
        "jj1"
    }
}
