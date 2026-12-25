//! `--extras LIST`: the JJ1 game's enhancements under the bot.
//!
//! Per JJ1 level the bot first explores the game as it is. Then, for each enhancement, it replays its deepest
//! inputs with the enhancement on and explores a little more with it (so moves only the enhancement gives get
//! tried), and reports what looks wrong:
//! - `extra_run_failed`: no level frames at all (the program did not start the level)
//! - `extra_engine_error`: a panic, "not implemented", or the game asking for the original code
//! - `extra_original_code`: x86 instructions ran (a path the port does not cover with this enhancement)
//! - `extra_aborted`: the program stopped without its end-of-run lines
//! - `extra_out_of_level`: the player left the level area
//! - `extra_logic_changed`: a presentation-only enhancement changed the game logic (hashes differ from the run
//!   without it)
//! - `extra_invariant`: the enhancement's own promise broken (lives lost with unlimited lives, ammo used with
//!   unlimited ammo, ammo lost on death with keep ammo, health above the start value)
//! - `extra_frozen`: the player did not move for 10 s where the run without the enhancement did
//!   (not for flying / underwater: the same inputs do not steer the same way)
//! - `extra_summary`: per level and enhancement, the runs, frames and places reached, with and without it

use super::{Report, Step};

/// One level frame of the JJ1 trace (JAZZ_PTRACE)
#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    /// counted from the first step's frame
    pub frame: i32,
    pub x: i32,
    pub y: i32,
    pub vx: i32,
    pub vy: i32,
    pub gun: i32,
    pub ammo: i32,
    pub health: i32,
    pub lives: i32,
}

pub struct Extra {
    pub name: &'static str,
    pub args: &'static [&'static str],
    /// presentation only: the logic must stay as without it
    pub logic_same: bool,
    /// the same inputs steer the player as without it (not so when flying
    /// or swimming: a ground run's inputs hold the player against a
    /// ceiling), so a stall the run without it did not have is a problem
    pub same_steering: bool,
}

pub const ALL: &[Extra] = &[
    Extra { name: "wide_expanded", args: &["--aspect", "16:9", "--wide-view", "expanded"], logic_same: true, same_steering: true },
    Extra { name: "see_through", args: &["--see-through", "always"], logic_same: true, same_steering: true },
    Extra { name: "see_behind", args: &["--see-through", "behind"], logic_same: true, same_steering: true },
    Extra { name: "show_coords", args: &["--show-coords"], logic_same: true, same_steering: true },
    Extra { name: "smooth", args: &["--frame-rate", "smooth"], logic_same: true, same_steering: true },
    Extra { name: "zoom", args: &["--zoom", "1.5"], logic_same: true, same_steering: true },
    Extra { name: "wide_active", args: &["--aspect", "16:9", "--wide-view", "active"], logic_same: false, same_steering: true },
    Extra { name: "special_jazz", args: &["--special-moves", "jazz"], logic_same: false, same_steering: true },
    Extra { name: "special_spaz", args: &["--special-moves", "spaz"], logic_same: false, same_steering: true },
    Extra { name: "special_lori", args: &["--special-moves", "lori"], logic_same: false, same_steering: true },
    Extra { name: "keep_ammo", args: &["--keep-ammo"], logic_same: false, same_steering: true },
    Extra { name: "fix_bugs", args: &["--fix-bugs"], logic_same: false, same_steering: true },
    Extra { name: "unlimited_lives", args: &["--unlimited-lives"], logic_same: false, same_steering: true },
    Extra { name: "unlimited_ammo", args: &["--unlimited-ammo"], logic_same: false, same_steering: true },
    Extra { name: "jump_low", args: &["--jump-height", "50"], logic_same: false, same_steering: true },
    Extra { name: "jump_high", args: &["--jump-height", "250"], logic_same: false, same_steering: true },
    Extra { name: "flying", args: &["--level-mode", "flying"], logic_same: false, same_steering: false },
    Extra { name: "underwater", args: &["--level-mode", "underwater"], logic_same: false, same_steering: false },
    Extra { name: "projectile_combat", args: &["--projectile-combat"], logic_same: false, same_steering: true },
    Extra { name: "regen_slow", args: &["--health-regen", "slow"], logic_same: false, same_steering: true },
    Extra { name: "regen_fast", args: &["--health-regen", "fast"], logic_same: false, same_steering: true },
    Extra { name: "kill_heal", args: &["--kill-heal"], logic_same: false, same_steering: true },
];

/// "all" or names separated by commas
pub fn select(list: &str) -> Vec<&'static Extra> {
    if list == "all" {
        return ALL.iter().collect();
    }
    let v: Vec<&'static Extra> = list.split(',').filter_map(|n| ALL.iter().find(|e| e.name == n.trim())).collect();
    if v.is_empty() {
        eprintln!("--extras: none of {list} known; names: all, {}", ALL.iter().map(|e| e.name).collect::<Vec<_>>().join(", "));
        std::process::exit(2);
    }
    v
}

/// JJ1 levels are at most 256 x 64 tiles of 32 pixels
const LEVEL_W: i32 = 256 * 32;
const LEVEL_H: i32 = 64 * 32;
/// 10 s of level frames (70 a second)
const FROZEN: usize = 700;

fn report(kind: &'static str, level: &str, x: &Extra, r: Option<&Row>, detail: String, steps: &[Step]) -> Report {
    let r = r.copied().unwrap_or_default();
    Report { kind, level: level.to_string(), frame: r.frame, x: r.x as f32, y: r.y as f32, detail: format!("{}: {detail}", x.name), steps: steps.to_vec() }
}

/// The checks one run allows on its own (no run without the enhancement needed)
pub fn check(x: &Extra, level: &str, rows: &[Row], text: &str, steps: &[Step]) -> Vec<Report> {
    let mut out = Vec::new();
    let tail = || text.lines().rev().filter(|l| !l.starts_with("PT ")).take(4).collect::<Vec<_>>().join(" | ");
    if rows.is_empty() {
        out.push(report("extra_run_failed", level, x, None, tail(), steps));
        return out;
    }
    let last = rows.last();
    for pat in ["panicked", "not implemented", "still needs the original", "MISMATCH", "*** "] {
        if let Some(l) = text.lines().find(|l| l.contains(pat)) {
            out.push(report("extra_engine_error", level, x, last, l.chars().take(300).collect(), steps));
            break;
        }
    }
    if let Some(n) = text.lines().find_map(|l| l.split("x86 instructions executed: ").nth(1)).and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse::<u64>().ok()) {
        if n > 0 {
            out.push(report("extra_original_code", level, x, last, format!("{n} x86 instructions"), steps));
        }
    }
    if !text.contains("--- virtual") {
        out.push(report("extra_aborted", level, x, last, tail(), steps));
    }
    if let Some(r) = rows.iter().find(|r| r.x < -64 || r.y < -256 || r.x > LEVEL_W + 64 || r.y > LEVEL_H + 256) {
        out.push(report("extra_out_of_level", level, x, Some(r), format!("x {} y {}", r.x, r.y), steps));
    }
    let start_health = rows[0].health;
    for w in rows.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let bad = match x.name {
            "unlimited_lives" if b.lives < a.lives => Some(format!("lives {} -> {}", a.lives, b.lives)),
            "unlimited_ammo" if b.gun == a.gun && b.gun != 0 && b.ammo < a.ammo => Some(format!("gun {} ammo {} -> {}", b.gun, a.ammo, b.ammo)),
            _ => None,
        };
        if let Some(d) = bad {
            out.push(report("extra_invariant", level, x, Some(b), d, steps));
            break;
        }
    }
    if matches!(x.name, "regen_slow" | "regen_fast" | "kill_heal") {
        if let Some(r) = rows.iter().find(|r| r.health > start_health && r.health < 0x100) {
            out.push(report("extra_invariant", level, x, Some(r), format!("health {} above the start's {start_health}", r.health), steps));
        }
    }
    if x.name == "keep_ammo" {
        // after a death (lives down), the same gun must come back with no less ammo
        for (i, w) in rows.windows(2).enumerate() {
            if w[1].lives < w[0].lives && w[0].gun != 0 {
                let (g, am) = (w[0].gun, w[0].ammo);
                if let Some(r) = rows[i + 1..].iter().take(400).find(|r| r.gun == g && r.health > 0) {
                    if r.ammo < am {
                        out.push(report("extra_invariant", level, x, Some(r), format!("gun {g} ammo {am} before the death, {} after", r.ammo), steps));
                        break;
                    }
                }
            }
        }
    }
    out
}

/// The longest stretch of frames with the player not moving at all
pub fn longest_still(rows: &[Row]) -> (usize, Option<Row>) {
    let (mut best, mut at, mut run) = (0usize, None, 0usize);
    for w in rows.windows(2) {
        if w[0].x == w[1].x && w[0].y == w[1].y && w[1].vx == 0 && w[1].vy == 0 && w[1].lives == w[0].lives {
            run += 1;
            if run > best {
                best = run;
                at = Some(w[1]);
            }
        } else {
            run = 0;
        }
    }
    (best, at)
}

/// Compares a run with the enhancement against the same input without it
pub fn compare(x: &Extra, level: &str, base: (&[Row], &str), with: (&[Row], &str), steps: &[Step]) -> Vec<Report> {
    let mut out = Vec::new();
    if x.logic_same {
        let (a, b): (Vec<&str>, Vec<&str>) = (base.1.lines().collect(), with.1.lines().collect());
        let n = a.len().min(b.len());
        if let Some(i) = (0..n).find(|&i| a[i] != b[i]) {
            let r = with.0.iter().find(|r| r.frame >= i as i32 - super::jj1::FIRST_FRAME).or(with.0.last());
            out.push(report("extra_logic_changed", level, x, r, format!("logic frame {i} differs (of {n})"), steps));
        } else if a.len().abs_diff(b.len()) > 2 {
            out.push(report("extra_logic_changed", level, x, with.0.last(), format!("{} logic frames without, {} with", a.len(), b.len()), steps));
        }
    }
    let (sb, _) = longest_still(base.0);
    let (sw, at) = longest_still(with.0);
    if x.same_steering && sw > FROZEN && sw > sb + 300 {
        out.push(report("extra_frozen", level, x, at.as_ref(), format!("{} frames without moving (without the enhancement: {sb})", sw), steps));
    }
    out
}
