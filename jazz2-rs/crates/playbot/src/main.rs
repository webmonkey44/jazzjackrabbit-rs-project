//! playbot: a bot that learns how levels are played and reports what is broken in them.
//!
//! It plays levels in the headless deterministic core ([`Level::run_frame`] with [`TestInput`]), many at once on
//! worker threads. Exploration is Go-Explore style: an archive keeps, for every place reached (a 48 px cell), the
//! shortest input that got there; each round restarts the level, replays one archived input to get back to its
//! cell, then tries new moves from there. Which moves to try comes from a learned model: per local situation
//! (the solid tiles around the player, on ground or not), a preference for each move, raised when the move found
//! new places and lowered when it got the player killed or stuck. The model is kept on disk and carries over
//! between levels and runs, so it is trained on the original campaign levels and then used on the conversions.
//!
//! Reports (one JSON object per line, `reports.jsonl` in the output folder) say what went wrong, where, and give
//! an input script that reproduces it with `jazz2-rs --headless --input FILE EPISODE/LEVEL`:
//! - `engine_panic`: the game stopped (an unported path or a bug)
//! - `out_of_bounds`: the player left the level without dying
//! - `stuck_in_wall`: the player stayed inside solid tiles
//! - `nan_position`: the player's position is not a number
//! - `exit_reached`: the level was finished (with the input that does it)
//! - `level_summary`: per level, the places reached, the exit, deaths, and the largest open areas never reached
//!
//! Usage: `playbot --dir GAME_DIR --out DIR [--model FILE] [--threads N] [--rounds N] [--seconds N]
//! [--character 1..3] LEVEL...` where LEVEL is `EPISODE/LEVEL` or `@FILE` (one per line). No learning crates
//! or GPU code: the model is a small table, trained with a policy-gradient rule (see [`Model`]).

mod extras;
mod jj1;

use jazz2_core::actors::player::Player;
use jazz2_core::game::{seeded_rng, LevelInit, LevelLoader};
use jazz2_core::level::{action, frame::TestInput, Level};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A place: the player's position in 48 px cells
type Cell = (i32, i32);
const CELL: f32 = 48.0;

/// One move: the actions held and for how many frames
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    bits: u64,
    frames: u16,
}

/// The moves the bot chooses from (their actions; the length is chosen separately)
const MOVES: &[(&str, &[u32])] = &[
    ("right", &[action::RIGHT]),
    ("left", &[action::LEFT]),
    ("run_right", &[action::RIGHT, action::RUN]),
    ("run_left", &[action::LEFT, action::RUN]),
    ("jump", &[action::JUMP]),
    ("jump_right", &[action::RIGHT, action::JUMP]),
    ("jump_left", &[action::LEFT, action::JUMP]),
    ("run_jump_right", &[action::RIGHT, action::RUN, action::JUMP]),
    ("run_jump_left", &[action::LEFT, action::RUN, action::JUMP]),
    ("down", &[action::DOWN]),
    ("up", &[action::UP]),
    ("fire_right", &[action::RIGHT, action::FIRE]),
    ("fire_left", &[action::LEFT, action::FIRE]),
    ("buttstomp", &[action::DOWN, action::BUTTSTOMP]),
    ("wait", &[]),
];
const LENGTHS: &[u16] = &[6, 14, 30, 60];

fn bits_of(m: usize) -> u64 {
    MOVES[m].1.iter().fold(0u64, |b, &a| b | 1 << a)
}

/// The input script words for these action bits (`TestInput::parse`'s names)
fn names_of(bits: u64) -> String {
    let names = [
        (action::LEFT, "left"),
        (action::RIGHT, "right"),
        (action::UP, "up"),
        (action::DOWN, "down"),
        (action::BUTTSTOMP, "buttstomp"),
        (action::FIRE, "fire"),
        (action::JUMP, "jump"),
        (action::RUN, "run"),
    ];
    let v: Vec<&str> = names.iter().filter(|(a, _)| bits & (1 << a) != 0).map(|n| n.1).collect();
    v.join(",")
}

/// The steps as an input script (frames counted from 1, as `TestInput`)
fn script_of(steps: &[Step]) -> String {
    let mut s = String::from("# playbot input: jazz2-rs --headless --input THIS_FILE --frames N EPISODE/LEVEL\n");
    let mut f = 1i32;
    for st in steps {
        let to = f + st.frames as i32 - 1;
        if st.bits != 0 {
            let _ = writeln!(s, "{f} {to} {}", names_of(st.bits));
        }
        f = to + 1;
    }
    s
}

fn input_of(steps: &[Step]) -> TestInput {
    let mut t = TestInput::default();
    let mut f = 1i32;
    for st in steps {
        let to = f + st.frames as i32 - 1;
        if st.bits != 0 {
            t.spans.push((f, to, st.bits));
        }
        f = to + 1;
    }
    t
}

/// The learned part: for each situation, a preference for each move and each length (softmax policy), trained
/// with REINFORCE against a running baseline of the reward
struct Model {
    moves: HashMap<u32, Vec<f32>>,
    lengths: HashMap<u32, Vec<f32>>,
    baseline: f32,
    updates: u64,
}

impl Model {
    fn new() -> Self {
        Model { moves: HashMap::new(), lengths: HashMap::new(), baseline: 0.0, updates: 0 }
    }

    fn load(path: &Path) -> Self {
        let mut m = Model::new();
        let Ok(text) = std::fs::read_to_string(path) else { return m };
        for line in text.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            match w.first() {
                Some(&"baseline") => m.baseline = w.get(1).and_then(|v| v.parse().ok()).unwrap_or(0.0),
                Some(&"updates") => m.updates = w.get(1).and_then(|v| v.parse().ok()).unwrap_or(0),
                Some(&"m") | Some(&"l") => {
                    let Some(ctx) = w.get(1).and_then(|v| v.parse::<u32>().ok()) else { continue };
                    let vals: Vec<f32> = w[2..].iter().filter_map(|v| v.parse().ok()).collect();
                    let (table, n) = if w[0] == "m" { (&mut m.moves, MOVES.len()) } else { (&mut m.lengths, LENGTHS.len()) };
                    if vals.len() == n {
                        table.insert(ctx, vals);
                    }
                }
                _ => {}
            }
        }
        m
    }

    fn save(&self, path: &Path) {
        let mut s = format!("# playbot model: per situation, move and length preferences\nbaseline {}\nupdates {}\n", self.baseline, self.updates);
        let mut keys: Vec<_> = self.moves.keys().copied().collect();
        keys.sort_unstable();
        for k in keys {
            let _ = writeln!(s, "m {k} {}", self.moves[&k].iter().map(|v| format!("{v:.4}")).collect::<Vec<_>>().join(" "));
        }
        let mut keys: Vec<_> = self.lengths.keys().copied().collect();
        keys.sort_unstable();
        for k in keys {
            let _ = writeln!(s, "l {k} {}", self.lengths[&k].iter().map(|v| format!("{v:.4}")).collect::<Vec<_>>().join(" "));
        }
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }

    fn probs(w: Option<&Vec<f32>>, n: usize, temperature: f32) -> Vec<f32> {
        let w: Vec<f32> = w.cloned().unwrap_or_else(|| vec![0.0; n]);
        let max = w.iter().cloned().fold(f32::MIN, f32::max);
        let e: Vec<f32> = w.iter().map(|v| ((v - max) / temperature).exp()).collect();
        let sum: f32 = e.iter().sum();
        e.iter().map(|v| v / sum).collect()
    }

    /// One update: `chosen` (situation, move, length) earned `reward`
    fn learn(&mut self, chosen: &[(u32, usize, usize)], reward: f32) {
        const RATE: f32 = 0.05;
        let adv = reward - self.baseline;
        self.baseline += 0.01 * (reward - self.baseline);
        self.updates += 1;
        for &(ctx, mv, len) in chosen {
            for (table, n, pick) in [(&mut self.moves, MOVES.len(), mv), (&mut self.lengths, LENGTHS.len(), len)] {
                let p = Model::probs(table.get(&ctx), n, 1.0);
                let w = table.entry(ctx).or_insert_with(|| vec![0.0; n]);
                for i in 0..n {
                    let g = if i == pick { 1.0 - p[i] } else { -p[i] };
                    w[i] = (w[i] + RATE * adv * g).clamp(-8.0, 8.0);
                }
            }
        }
    }
}

/// A small generator of the bot's own (the game's random generator is not touched)
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn pick(&mut self, p: &[f32]) -> usize {
        let r = self.unit();
        let mut acc = 0.0;
        for (i, v) in p.iter().enumerate() {
            acc += v;
            if r < acc {
                return i;
            }
        }
        p.len() - 1
    }
}

/// What the player looks like this frame
#[derive(Clone, Copy, Debug)]
struct Seen {
    x: f32,
    y: f32,
    health: i32,
    lives: i32,
}

fn player_state(lvl: &mut Level) -> Option<Seen> {
    let id = *lvl.players.first()?;
    let a = lvl.actor(id)?;
    let (x, y) = (a.base().pos.x, a.base().pos.y);
    let health = a.base().health;
    let lives = a.as_any().downcast_mut::<Player>().map_or(0, |p| p.lives);
    Some(Seen { x, y, health, lives })
}

/// Keeps the player in the game: the bot looks for broken places, not for a game over
fn refill_lives(lvl: &mut Level) {
    if let Some(&id) = lvl.players.first() {
        if let Some(a) = lvl.actor(id) {
            if let Some(p) = a.as_any().downcast_mut::<Player>() {
                if p.lives < 50 {
                    p.lives = 99;
                }
            }
        }
    }
}

/// The situation the model learns about: solid tiles around the player and whether it stands on something
fn situation(lvl: &Level, x: f32, y: f32) -> u32 {
    let tm = &lvl.tile_map;
    let (tx, ty) = ((x / 32.0).floor() as i32, (y / 32.0).floor() as i32);
    let probes = [(1, 0), (-1, 0), (0, 1), (1, 1), (-1, 1), (0, -2), (2, 1), (-2, 1), (1, -1), (-1, -1)];
    let mut c = 0u32;
    for (i, (dx, dy)) in probes.iter().enumerate() {
        if !tm.is_tile_empty(tx + dx, ty + dy) {
            c |= 1 << i;
        }
    }
    c
}

/// Something wrong the bot found
#[derive(Clone)]
struct Report {
    kind: &'static str,
    level: String,
    frame: i32,
    x: f32,
    y: f32,
    detail: String,
    steps: Vec<Step>,
}

/// What happened while playing some steps
#[derive(Default)]
struct Played {
    /// cells entered, with the frame each was entered at (counted from the level's start)
    cells: Vec<(Cell, i32)>,
    died: bool,
    stuck: bool,
    exit: bool,
    reports: Vec<Report>,
    frames: i32,
}

impl Played {
    fn new() -> Self {
        Played::default()
    }
}

/// Runs `steps` from the current state; `record_from` is the step index from which the places count as new
fn play(lvl: &mut Level, name: &str, all: &[Step], from_step: usize, start_frame: i32) -> Played {
    let input = input_of(all);
    let mut out = Played { cells: Vec::new(), died: false, stuck: false, exit: false, reports: Vec::new(), frames: 0 };
    let total: i32 = all.iter().map(|s| s.frames as i32).sum();
    let record_from: i32 = all[..from_step].iter().map(|s| s.frames as i32).sum();
    let mut last_cell = None;
    let mut in_wall = 0;
    let mut out_of_level = 0;
    let mut last_lives = None;
    let mut last_health = None;
    let (bx, by, bw, bh) = lvl.level_bounds;
    let mut f = start_frame;
    while f < total {
        refill_lives(lvl);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lvl.run_frame(&input, 1.0)));
        f += 1;
        if let Err(e) = r {
            let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            let at = player_state(lvl).unwrap_or(Seen { x: 0.0, y: 0.0, health: 0, lives: 0 });
            out.reports.push(Report { kind: "engine_panic", level: name.into(), frame: f, x: at.x, y: at.y, detail: msg, steps: all.to_vec() });
            out.died = true;
            break;
        }
        if lvl.level_change.is_some() || lvl.next_level_type != jazz2_core::level::exit_type::NONE {
            out.exit = true;
            out.frames = f;
            break;
        }
        let Some(p) = player_state(lvl) else { continue };
        if !p.x.is_finite() || !p.y.is_finite() {
            out.reports.push(Report { kind: "nan_position", level: name.into(), frame: f, x: 0.0, y: 0.0, detail: format!("{:?}", (p.x, p.y)), steps: all.to_vec() });
            out.died = true;
            break;
        }
        if let (Some(l), Some(h)) = (last_lives, last_health) {
            if p.lives < l || (p.health <= 0 && h > 0) {
                out.died = true;
            }
        }
        last_lives = Some(p.lives);
        last_health = Some(p.health);
        if out.died {
            break;
        }
        // left the level without dying (a fall through the floor, a wall that isn't there)
        let outside = p.x < bx as f32 - 64.0 || p.x > (bx + bw) as f32 + 64.0 || p.y > (by + bh) as f32 + 160.0;
        out_of_level = if outside { out_of_level + 1 } else { 0 };
        if out_of_level == 90 {
            out.reports.push(Report {
                kind: "out_of_bounds",
                level: name.into(),
                frame: f,
                x: p.x,
                y: p.y,
                detail: format!("player outside the level bounds {:?} for 90 frames without dying", lvl.level_bounds),
                steps: all.to_vec(),
            });
            out.stuck = true;
            break;
        }
        // inside solid tiles (both feet and head), for a second and a half
        let tm = &lvl.tile_map;
        let (tx, ty) = ((p.x / 32.0).floor() as i32, (p.y / 32.0).floor() as i32);
        let solid = !tm.is_tile_empty(tx, ty) && !tm.is_tile_empty(tx, ty - 1) && !outside;
        in_wall = if solid { in_wall + 1 } else { 0 };
        if in_wall == 90 {
            out.reports.push(Report {
                kind: "stuck_in_wall",
                level: name.into(),
                frame: f,
                x: p.x,
                y: p.y,
                detail: format!("player inside solid tiles at tile {tx},{ty} for 90 frames"),
                steps: all.to_vec(),
            });
            out.stuck = true;
            break;
        }
        if f > record_from {
            let c = ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
            if last_cell != Some(c) {
                out.cells.push((c, f));
                last_cell = Some(c);
            }
        }
    }
    if out.frames == 0 {
        out.frames = f;
    }
    out
}

/// One archived place
struct Entry {
    steps: Vec<Step>,
    frames: i32,
    visits: u32,
    found: u32,
    /// not in a pocket (see `way_back()`)
    back: bool,
}

/// A game the bot plays: Jazz2 Resurrection's core in this process, or the JJ1 game as a program
trait Env {
    /// Plays `steps` from the level's start (the first `from` are the way back to an archived place, already
    /// known); the places and problems counted are those from step `from` on
    fn rollout(&mut self, steps: &[Step], from: usize) -> Played;
    /// Whether moves can be chosen one at a time, seeing where each one ended (otherwise they are chosen ahead)
    fn interactive(&self) -> bool;
    /// The player's position after the last rollout, in the converted level's pixels
    fn position(&mut self) -> Option<(f32, f32)>;
    /// The level's map (the converted level for JJ1): for the situations and the open areas
    fn map(&mut self) -> &mut Level;
    fn game(&self) -> &'static str;
}

/// The frames of the steps before step `n`
fn frames_before(steps: &[Step], n: usize) -> i32 {
    steps[..n].iter().map(|s| s.frames as i32).sum()
}

/// The steps up to the one that is running at frame `f` (frames counted from 1)
fn steps_to_frame(steps: &[Step], f: i32) -> Vec<Step> {
    let mut acc = 0;
    for (i, s) in steps.iter().enumerate() {
        acc += s.frames as i32;
        if f <= acc {
            return steps[..=i].to_vec();
        }
    }
    steps.to_vec()
}

/// Jazz2 Resurrection (the Rust port's core): plays on from the last rollout when it is a continuation
struct Jj2Env {
    loader: LevelLoader,
    init: LevelInit,
    name: String,
    lvl: Level,
    played: Vec<Step>,
    frame: i32,
    alive: bool,
}

impl Jj2Env {
    fn new(loader: LevelLoader, name: &str, character: u8) -> Result<Self, String> {
        let init = LevelInit::new_game(name, character);
        let lvl = loader.start(&init, seeded_rng(), 0)?;
        Ok(Jj2Env { loader, init, name: name.to_string(), lvl, played: Vec::new(), frame: 0, alive: true })
    }
}

impl Env for Jj2Env {
    fn rollout(&mut self, steps: &[Step], from: usize) -> Played {
        let continues = self.alive && steps.len() >= self.played.len() && steps[..self.played.len()] == self.played[..];
        if !continues {
            match self.loader.start(&self.init, seeded_rng(), 0) {
                Ok(l) => self.lvl = l,
                Err(e) => {
                    let mut p = Played::new();
                    p.died = true;
                    p.reports.push(Report { kind: "load_failed", level: self.name.clone(), frame: 0, x: 0.0, y: 0.0, detail: e, steps: Vec::new() });
                    return p;
                }
            }
            self.frame = 0;
        }
        let r = play(&mut self.lvl, &self.name, steps, from, self.frame);
        self.frame = r.frames;
        self.played = steps.to_vec();
        self.alive = !(r.died || r.stuck || r.exit);
        r
    }
    fn interactive(&self) -> bool {
        true
    }
    fn position(&mut self) -> Option<(f32, f32)> {
        player_state(&mut self.lvl).map(|p| (p.x, p.y))
    }
    fn map(&mut self) -> &mut Level {
        &mut self.lvl
    }
    fn game(&self) -> &'static str {
        "jj2"
    }
}

/// `--net-input FILE --frames N`: the level played with the learned moves (no random moves, no learning), as
/// an input script for a networked client (tools/netmatrix.sh drives game clients with it). A move that kills
/// or traps the player is tried again with another; online the player would respawn, here the play goes on.
fn net_input(env: &mut dyn Env, model: &Mutex<Model>, frames: i32, seed: u64) -> Vec<Step> {
    let mut rng = Rng(seed | 1);
    // a short wait first: the player is there once the level has run a frame
    let mut steps: Vec<Step> = vec![Step { bits: 0, frames: 6 }];
    let mut total = 6i32;
    env.rollout(&steps, 0);
    let mut pos = env.position();
    while total < frames {
        let Some((x, y)) = pos else { break };
        let under = env.map().water_level < y;
        let ctx = situation(env.map(), x, y) | if under { 1 << 12 } else { 0 };
        let (pm, pl) = {
            let m = model.lock().unwrap();
            (Model::probs(m.moves.get(&ctx), MOVES.len(), 1.0), Model::probs(m.lengths.get(&ctx), LENGTHS.len(), 1.0))
        };
        let mut ok = false;
        for _ in 0..6 {
            let (mv, ln) = (rng.pick(&pm), rng.pick(&pl));
            steps.push(Step { bits: bits_of(mv), frames: LENGTHS[ln] });
            let r = env.rollout(&steps, steps.len() - 1);
            if !(r.died || r.stuck) {
                total += LENGTHS[ln] as i32;
                ok = true;
                break;
            }
            steps.pop();
            // back to where the kept steps end
            env.rollout(&steps, steps.len().saturating_sub(1));
        }
        if !ok {
            // nothing safe from here: wait a moment (a network player stands still)
            steps.push(Step { bits: 0, frames: 30 });
            total += 30;
            env.rollout(&steps, steps.len() - 1);
        }
        pos = env.position();
    }
    steps
}

/// Plays one level for a while; returns its reports and the places reached (with the way to each)
fn explore(env: &mut dyn Env, name: &str, model: &Mutex<Model>, rounds: usize, deadline: Instant, seed: u64, stop: &AtomicBool) -> (Vec<Report>, HashMap<Cell, Entry>, HashMap<Cell, HashSet<Cell>>) {
    let mut rng = Rng(seed | 1);
    let mut archive: HashMap<Cell, Entry> = HashMap::new();
    let mut reports: Vec<Report> = Vec::new();
    let mut seen_kinds: HashSet<(&'static str, Cell)> = HashSet::new();
    let mut exit: Option<Vec<Step>> = None;
    let mut deaths = 0u32;
    let mut local: Vec<((u32, usize, usize), f32)> = Vec::new();
    // the moves seen between places (for the places with no way back)
    let mut edges: HashMap<Cell, HashSet<Cell>> = HashMap::new();
    let mut exit_cells: HashSet<Cell> = HashSet::new();
    let first = env.rollout(&[], 0);
    reports.extend(first.reports);
    let start = env.position().map(|(x, y)| ((x / CELL).floor() as i32, (y / CELL).floor() as i32)).unwrap_or((0, 0));
    archive.insert(start, Entry { steps: Vec::new(), frames: 0, visits: 0, found: 1, back: true });
    let interactive = env.interactive();
    for round in 0..rounds {
        if Instant::now() > deadline || stop.load(Ordering::Relaxed) {
            break;
        }
        // pick a place: rarely visited and productive ones first
        // (the level's geometry is known: places next to open space not reached yet weigh more)
        let keys: Vec<Cell> = archive.keys().copied().collect();
        let map = env.map();
        let weights: Vec<f32> = keys
            .iter()
            .map(|k| {
                let frontier = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, -1), (-1, -1)]
                    .iter()
                    .filter(|(dx, dy)| {
                        let c = (k.0 + dx, k.1 + dy);
                        !archive.contains_key(&c) && map.tile_map.is_tile_empty((c.0 * 48 + 24) / 32, (c.1 * 48 + 24) / 32)
                    })
                    .count() as f32;
                (1.0 + frontier) * (1.0 + archive[k].found as f32).sqrt() / (1.0 + archive[k].visits as f32).sqrt()
            })
            .collect();
        let sum: f32 = weights.iter().sum();
        let probs: Vec<f32> = weights.iter().map(|w| w / sum).collect();
        let target = keys[rng.pick(&probs)];
        let prefix = archive[&target].steps.clone();
        if let Some(e) = archive.get_mut(&target) {
            e.visits += 1;
        }
        let n_new = 8 + (round % 3) * 4;
        let mut steps = prefix.clone();
        let mut pos;
        if interactive || prefix.is_empty() {
            let r = env.rollout(&prefix, prefix.len());
            if r.died || r.stuck || r.exit {
                continue;
            }
            pos = env.position();
        } else {
            // where the archived way ends (as recorded) stands for the place the moves start from
            pos = Some((target.0 as f32 * CELL + CELL / 2.0, target.1 as f32 * CELL + CELL / 2.0));
        }
        // the moves, each with the situation it was chosen in
        let mut chosen: Vec<(u32, usize, usize)> = Vec::new();
        let mut results: Vec<Played> = Vec::new();
        for _ in 0..n_new {
            let Some((x, y)) = pos else { break };
            let under = env.map().water_level < y;
            let ctx = situation(env.map(), x, y) | if under { 1 << 12 } else { 0 };
            let (pm, pl) = {
                let m = model.lock().unwrap();
                (Model::probs(m.moves.get(&ctx), MOVES.len(), 1.0), Model::probs(m.lengths.get(&ctx), LENGTHS.len(), 1.0))
            };
            // some plain random moves, so a wrong habit can still be unlearned
            let mv = if rng.unit() < 0.15 { (rng.next() % MOVES.len() as u64) as usize } else { rng.pick(&pm) };
            let ln = if rng.unit() < 0.15 { (rng.next() % LENGTHS.len() as u64) as usize } else { rng.pick(&pl) };
            steps.push(Step { bits: bits_of(mv), frames: LENGTHS[ln] });
            chosen.push((ctx, mv, ln));
            if interactive {
                let r = env.rollout(&steps, steps.len() - 1);
                let end = r.died || r.stuck || r.exit;
                results.push(r);
                pos = env.position();
                if end {
                    break;
                }
            }
        }
        if !interactive && !chosen.is_empty() {
            // all the moves in one run; each move's share is what was found while it ran
            let r = env.rollout(&steps, prefix.len());
            let mut parts: Vec<Played> = (0..chosen.len()).map(|_| Played::new()).collect();
            for &(c, f) in &r.cells {
                let k = steps_to_frame(&steps, f).len().saturating_sub(prefix.len() + 1).min(chosen.len() - 1);
                parts[k].cells.push((c, f));
            }
            let last = parts.len() - 1;
            parts[last].died = r.died;
            parts[last].stuck = r.stuck;
            parts[last].exit = r.exit;
            parts[last].reports = r.reports;
            parts[last].frames = r.frames;
            results = parts;
        }
        let mut prev_cell = target;
        for (k, r) in results.into_iter().enumerate() {
            for &(c, _) in &r.cells {
                if c != prev_cell {
                    edges.entry(prev_cell).or_default().insert(c);
                    prev_cell = c;
                }
            }
            if r.exit {
                exit_cells.insert(prev_cell);
            }
            let mut new_cells = 0;
            for &(c, f) in &r.cells {
                let way = steps_to_frame(&steps, f);
                match archive.get_mut(&c) {
                    None => {
                        archive.insert(c, Entry { steps: way, frames: f, visits: 0, found: 0, back: false });
                        new_cells += 1;
                    }
                    Some(e) if f < e.frames => {
                        e.steps = way;
                        e.frames = f;
                    }
                    _ => {}
                }
            }
            if let Some(e) = archive.get_mut(&target) {
                e.found += new_cells;
            }
            let mut reward = new_cells as f32;
            if r.died {
                reward -= 2.0;
                deaths += 1;
            }
            if r.stuck {
                reward -= 1.0;
            }
            if r.exit {
                reward += 20.0;
                let way = steps[..(prefix.len() + k + 1).min(steps.len())].to_vec();
                if exit.as_ref().map_or(true, |e| frames_before(&way, way.len()) < frames_before(e, e.len())) {
                    exit = Some(way);
                }
            }
            if let Some(&c) = chosen.get(k) {
                local.push((c, reward));
            }
            for rep in r.reports {
                let cell = ((rep.x / CELL) as i32, (rep.y / CELL) as i32);
                if seen_kinds.insert((rep.kind, cell)) {
                    reports.push(rep);
                }
            }
        }
        // hand the experience to the shared model now and then
        if local.len() >= 64 {
            let mut m = model.lock().unwrap();
            for (c, r) in local.drain(..) {
                m.learn(&[c], r);
            }
        }
    }
    if !local.is_empty() {
        let mut m = model.lock().unwrap();
        for (c, r) in local.drain(..) {
            m.learn(&[c], r);
        }
    }
    if let Some(steps) = &exit {
        reports.push(Report { kind: "exit_reached", level: name.into(), frame: frames_before(steps, steps.len()), x: 0.0, y: 0.0, detail: env.game().into(), steps: steps.clone() });
    }
    // the open areas never reached: empty tiles joined together, less the cells reached, largest first
    let back = way_back(&archive, &edges, start, &exit_cells);
    for (entry, cells, tries) in trapped_areas(&archive, &back) {
        let e = &archive[&entry];
        reports.push(Report {
            kind: "no_way_back",
            level: name.into(),
            frame: e.frames,
            x: entry.0 as f32 * CELL + CELL / 2.0,
            y: entry.1 as f32 * CELL + CELL / 2.0,
            detail: format!("{{\"game\":\"{}\",\"cells\":{cells},\"tries_from_inside\":{tries},\"note\":\"a pocket: reached, but every move tried from inside stayed inside (no exit, at most 60 cells); input = the way in\"}}", env.game()),
            steps: e.steps.clone(),
        });
    }
    let unreached = unreached_areas(env.map(), &archive);
    let detail = format!(
        "{{\"game\":\"{}\",\"cells_reached\":{},\"exit\":{},\"deaths\":{deaths},\"unreached_areas\":[{}]}}",
        env.game(),
        archive.len(),
        exit.is_some(),
        unreached.iter().take(8).map(|(x, y, n)| format!("{{\"x\":{x},\"y\":{y},\"cells\":{n}}}")).collect::<Vec<_>>().join(",")
    );
    reports.push(Report { kind: "level_summary", level: name.into(), frame: 0, x: 0.0, y: 0.0, detail, steps: Vec::new() });
    for (c, e) in archive.iter_mut() {
        e.back = back.contains(c);
    }
    (reports, archive, edges)
}

/// The cells that are not in a pocket: a pocket is a place from which the moves seen reach at most `POCKET` cells
/// and no exit (levels run one way, so "back to the start" would not do: a drop you can't climb is normal)
fn way_back(archive: &HashMap<Cell, Entry>, edges: &HashMap<Cell, HashSet<Cell>>, _start: Cell, exits: &HashSet<Cell>) -> HashSet<Cell> {
    const POCKET: usize = 60;
    let mut free: HashSet<Cell> = HashSet::new();
    for &c in archive.keys() {
        let mut seen: HashSet<Cell> = HashSet::from([c]);
        let mut stack = vec![c];
        let mut open = false;
        while let Some(q) = stack.pop() {
            if exits.contains(&q) || seen.len() > POCKET || free.contains(&q) && q != c {
                open = true;
                break;
            }
            for n in edges.get(&q).into_iter().flatten() {
                if seen.insert(*n) {
                    stack.push(*n);
                }
            }
        }
        if open {
            free.insert(c);
        }
    }
    free
}

/// Joined areas of reached cells with no way back, tried enough from inside to trust it: (entry cell, size, tries)
fn trapped_areas(archive: &HashMap<Cell, Entry>, back: &HashSet<Cell>) -> Vec<(Cell, usize, u32)> {
    let trapped: HashSet<Cell> = archive.keys().filter(|c| !back.contains(c)).copied().collect();
    let mut seen: HashSet<Cell> = HashSet::new();
    let mut out = Vec::new();
    for &c in &trapped {
        if !seen.insert(c) {
            continue;
        }
        let mut stack = vec![c];
        let mut area = Vec::new();
        while let Some(q) = stack.pop() {
            area.push(q);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let r = (q.0 + dx, q.1 + dy);
                if trapped.contains(&r) && seen.insert(r) {
                    stack.push(r);
                }
            }
        }
        let tries: u32 = area.iter().map(|q| archive[q].visits).sum();
        if tries >= 20 {
            let entry = *area.iter().min_by_key(|q| archive[q].frames).unwrap();
            out.push((entry, area.len(), tries));
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out.truncate(10);
    out
}

/// Open areas (joined empty 48 px cells) with no reached cell in them: (x, y in pixels of one cell, size)
fn unreached_areas(lvl: &Level, archive: &HashMap<Cell, Entry>) -> Vec<(i32, i32, usize)> {
    let (bx, by, bw, bh) = lvl.level_bounds;
    let (cx0, cy0, cx1, cy1) = (bx / 48, by / 48, (bx + bw) / 48, (by + bh) / 48);
    if cx1 <= cx0 || cy1 <= cy0 || (cx1 - cx0) as i64 * (cy1 - cy0) as i64 > 4_000_000 {
        return Vec::new();
    }
    let open = |c: Cell| {
        let (x, y) = (c.0 * 48 + 24, c.1 * 48 + 24);
        lvl.tile_map.is_tile_empty(x / 32, y / 32)
    };
    let mut seen: HashSet<Cell> = HashSet::new();
    let mut areas = Vec::new();
    for cy in cy0..cy1 {
        for cx in cx0..cx1 {
            let c = (cx, cy);
            if seen.contains(&c) || !open(c) {
                continue;
            }
            let mut stack = vec![c];
            seen.insert(c);
            let mut cells = Vec::new();
            let mut reached = false;
            while let Some(p) = stack.pop() {
                cells.push(p);
                reached |= archive.contains_key(&p);
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let q = (p.0 + dx, p.1 + dy);
                    if q.0 < cx0 || q.0 >= cx1 || q.1 < cy0 || q.1 >= cy1 || seen.contains(&q) || !open(q) {
                        continue;
                    }
                    seen.insert(q);
                    stack.push(q);
                }
            }
            if !reached && cells.len() >= 6 {
                areas.push((cells[0].0 * 48, cells[0].1 * 48, cells.len()));
            }
        }
    }
    areas.sort_by(|a, b| b.2.cmp(&a.2));
    areas
}

fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// Writes a report line, and its input script next to it
fn write_report(out: &Path, rep: &Report, n: usize) {
    let script = if rep.steps.is_empty() {
        String::new()
    } else {
        let file = format!("repro/{:05}-{}-{}.txt", n, rep.kind, rep.level.replace('/', "_"));
        let _ = std::fs::write(out.join(&file), script_of(&rep.steps));
        file
    };
    let detail = if rep.detail.starts_with('{') { rep.detail.clone() } else { json_str(&rep.detail) };
    let line = format!(
        "{{\"kind\":{},\"level\":{},\"frame\":{},\"x\":{:.1},\"y\":{:.1},\"detail\":{},\"input\":{}}}\n",
        json_str(rep.kind),
        json_str(&rep.level),
        rep.frame,
        rep.x,
        rep.y,
        detail,
        json_str(&script)
    );
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(out.join("reports.jsonl")) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Writes the places reached: `cells/GAME/LEVEL.txt`, one line a cell: `cx cy frame back visits way`; `LEVEL.edges`: `ax ay bx by` a move seen (back: 1 when it is
/// not in a pocket, see `way_back()`; way: bits:frames,...)
fn write_cells(out: &Path, game: &str, level: &str, archive: &HashMap<Cell, Entry>, edges: &HashMap<Cell, HashSet<Cell>>) {
    let d = out.join("cells").join(game);
    let _ = std::fs::create_dir_all(&d);
    let mut s = String::new();
    let mut keys: Vec<&Cell> = archive.keys().collect();
    keys.sort();
    for c in keys {
        let e = &archive[c];
        let way: Vec<String> = e.steps.iter().map(|st| format!("{:x}:{}", st.bits, st.frames)).collect();
        let _ = writeln!(s, "{} {} {} {} {} {}", c.0, c.1, e.frames, e.back as u8, e.visits, way.join(","));
    }
    let _ = std::fs::write(d.join(format!("{}.txt", level.replace('/', "_"))), s);
    let mut t = String::new();
    for (a, bs) in edges {
        for b in bs {
            let _ = writeln!(t, "{} {} {} {}", a.0, a.1, b.0, b.1);
        }
    }
    let _ = std::fs::write(d.join(format!("{}.edges", level.replace('/', "_"))), t);
}

fn read_cells(path: &Path) -> HashMap<Cell, (i32, Vec<Step>, bool, u32)> {
    let mut m = HashMap::new();
    let Ok(t) = std::fs::read_to_string(path) else { return m };
    for line in t.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        let (Some(x), Some(y), Some(f)) = (w.first().and_then(|v| v.parse().ok()), w.get(1).and_then(|v| v.parse().ok()), w.get(2).and_then(|v| v.parse().ok())) else { continue };
        let way = w
            .get(5)
            .map(|v| {
                v.split(',')
                    .filter_map(|p| {
                        let (b, f) = p.split_once(':')?;
                        Some(Step { bits: u64::from_str_radix(b, 16).ok()?, frames: f.parse().ok()? })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let back = w.get(3).map_or(true, |v| *v == "1");
        let visits = w.get(4).and_then(|v| v.parse().ok()).unwrap_or(0);
        m.insert((x, y), (f, way, back, visits));
    }
    m
}

/// How much room the JJ2 player has at the way in (the two cells, a little around): whether its box (22 x 30, the
/// player's `aabb_inner`) fits anywhere there, the tallest 22 px wide box that fits and the widest 30 px high one
fn passage_room(map: &mut Level, a: Cell, b: Cell) -> (bool, i32, i32) {
    use jazz2_core::tiles::{Aabb, TileCollisionParams};
    let (x0, y0) = (a.0.min(b.0) * 48 - 16, a.1.min(b.1) * 48 - 16);
    let (x1, y1) = ((a.0.max(b.0) + 1) * 48 + 16, (a.1.max(b.1) + 1) * 48 + 16);
    let fits = |m: &Level, w: i32, h: i32| {
        let mut y = y0;
        while y + h <= y1 {
            let mut x = x0;
            while x + w <= x1 {
                let mut p = TileCollisionParams { downwards: true, ..Default::default() };
                if m.tile_map.is_box_empty(&Aabb { l: x as f32, t: y as f32, r: (x + w) as f32, b: (y + h) as f32 }, &mut p) {
                    return true;
                }
                x += 2;
            }
            y += 2;
        }
        false
    };
    let ok = fits(map, 22, 30);
    let h = (4..=64).step_by(2).take_while(|&h| fits(map, 22, h)).last().unwrap_or(0);
    let w = (4..=64).step_by(2).take_while(|&w| fits(map, w, 30)).last().unwrap_or(0);
    (ok, h, w)
}

/// `--compare CELLS_DIR`: places the original JJ1 reaches that the conversion (played in JJ2) doesn't, joined
/// into areas; each area is a report with the JJ1 input that gets there
fn compare(cells: &Path, out: &Path, loader: &LevelLoader) {
    let Ok(rd) = std::fs::read_dir(cells.join("jj1")) else {
        eprintln!("no {}", cells.join("jj1").display());
        return;
    };
    let mut n = 0usize;
    let mut names: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().map_or(false, |x| x == "txt")).collect();
    names.sort();
    for p in names {
        let Some(file) = p.file_name().map(|f| f.to_owned()) else { continue };
        let j2p = cells.join("jj2").join(&file);
        if !j2p.exists() {
            continue;
        }
        let level = file.to_string_lossy().trim_end_matches(".txt").replacen('_', "/", 1);
        let a = read_cells(&p);
        let b = read_cells(&j2p);
        // a JJ1 cell counts as reached in the conversion when a JJ2 cell is next to it (the bodies differ a bit)
        let near = |c: &Cell| (-1..=1).any(|dx| (-1..=1).any(|dy| b.contains_key(&(c.0 + dx, c.1 + dy))));
        let missing: HashSet<Cell> = a.keys().filter(|c| !near(c)).copied().collect();
        let mut seen: HashSet<Cell> = HashSet::new();
        let mut areas: Vec<Vec<Cell>> = Vec::new();
        for &c in &missing {
            if !seen.insert(c) {
                continue;
            }
            let mut stack = vec![c];
            let mut area = Vec::new();
            while let Some(q) = stack.pop() {
                area.push(q);
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let r = (q.0 + dx, q.1 + dy);
                    if missing.contains(&r) && seen.insert(r) {
                        stack.push(r);
                    }
                }
            }
            areas.push(area);
        }
        areas.retain(|a| a.len() >= 4);
        areas.sort_by(|x, y| y.len().cmp(&x.len()));
        let summary = format!(
            "{{\"jj1_cells\":{},\"jj2_cells\":{},\"jj1_only_cells\":{},\"areas\":{}}}",
            a.len(),
            b.len(),
            missing.len(),
            areas.len()
        );
        n += 1;
        write_report(out, &Report { kind: "compare_summary", level: level.clone(), frame: 0, x: 0.0, y: 0.0, detail: summary, steps: Vec::new() }, n);
        // places the conversion can enter and not leave, where the original JJ1 gets back out
        let jj1_back = |c: &Cell| (-1..=1).any(|dx| (-1..=1).any(|dy| a.get(&(c.0 + dx, c.1 + dy)).map_or(false, |v| v.2)));
        let stuck: HashSet<Cell> = b.iter().filter(|(c, v)| !v.2 && jj1_back(c)).map(|(c, _)| *c).collect();
        let mut seen_t: HashSet<Cell> = HashSet::new();
        let mut traps: Vec<Vec<Cell>> = Vec::new();
        for &c in &stuck {
            if !seen_t.insert(c) {
                continue;
            }
            let mut stack = vec![c];
            let mut area = Vec::new();
            while let Some(q) = stack.pop() {
                area.push(q);
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let r = (q.0 + dx, q.1 + dy);
                    if stuck.contains(&r) && seen_t.insert(r) {
                        stack.push(r);
                    }
                }
            }
            traps.push(area);
        }
        traps.retain(|t| t.len() >= 2);
        traps.sort_by(|x, y| y.len().cmp(&x.len()));
        for t in traps.iter().take(10) {
            let c = *t.iter().min_by_key(|c| b[c].0).unwrap();
            let (f, way, _, _) = &b[&c];
            n += 1;
            write_report(
                out,
                &Report {
                    kind: "trap_conversion",
                    level: level.clone(),
                    frame: *f,
                    x: c.0 as f32 * CELL + CELL / 2.0,
                    y: c.1 as f32 * CELL + CELL / 2.0,
                    detail: format!("{{\"cells\":{},\"entry\":[{},{}],\"note\":\"the conversion can enter these cells and never got back out; the original JJ1 does get out of them; input = the conversion's (JJ2) way in\"}}", t.len(), c.0 * 48, c.1 * 48),
                    steps: way.clone(),
                },
                n,
            );
        }
        // ways back the original JJ1 has that the conversion lost (new ways back in the conversion are fine)
        let read_edges = |p: &Path| -> HashMap<Cell, Vec<Cell>> {
            let mut m: HashMap<Cell, Vec<Cell>> = HashMap::new();
            for line in std::fs::read_to_string(p).unwrap_or_default().lines() {
                let v: Vec<i32> = line.split_whitespace().filter_map(|x| x.parse().ok()).collect();
                if v.len() == 4 {
                    m.entry((v[0], v[1])).or_default().push((v[2], v[3]));
                }
            }
            m
        };
        let e1 = read_edges(&p.with_extension("edges"));
        let e2 = read_edges(&j2p.with_extension("edges"));
        let near2 = |c: &Cell| -> Vec<Cell> { (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (c.0 + dx, c.1 + dy))).filter(|q| b.contains_key(q)).collect() };
        let mut lost: Vec<(Cell, Cell)> = Vec::new();
        let mut checked: HashSet<Cell> = HashSet::new();
        for (from, tos) in &e1 {
            for to in tos {
                // backwards: to a place JJ1 reached earlier than this one
                let (Some(fa), Some(fb)) = (a.get(from), a.get(to)) else { continue };
                if fb.0 >= fa.0 {
                    continue;
                }
                let starts = near2(from);
                let goals: HashSet<Cell> = near2(to).into_iter().collect();
                if starts.is_empty() || goals.is_empty() || !checked.insert(*from) && lost.iter().any(|l| l.0 == *from) {
                    continue;
                }
                // tried enough from there in the conversion
                if starts.iter().map(|c| b[c].3).sum::<u32>() < 10 {
                    continue;
                }
                let mut seen: HashSet<Cell> = starts.iter().copied().collect();
                let mut stack = starts.clone();
                let mut found = false;
                while let Some(q) = stack.pop() {
                    if goals.contains(&q) {
                        found = true;
                        break;
                    }
                    for n in e2.get(&q).into_iter().flatten() {
                        if seen.len() < 20000 && seen.insert(*n) {
                            stack.push(*n);
                        }
                    }
                }
                if !found {
                    lost.push((*from, *to));
                }
            }
        }
        for (from, to) in lost.iter().take(10) {
            let (f, way, _, _) = &b[&near2(from)[0]];
            n += 1;
            write_report(
                out,
                &Report {
                    kind: "lost_backtrack",
                    level: level.clone(),
                    frame: *f,
                    x: from.0 as f32 * CELL + CELL / 2.0,
                    y: from.1 as f32 * CELL + CELL / 2.0,
                    detail: format!("{{\"from\":[{},{}],\"to\":[{},{}],\"note\":\"the original JJ1 goes back from here to there; the conversion reached both but never found a way back; input = the conversion's way to the first\"}}", from.0 * 48, from.1 * 48, to.0 * 48, to.1 * 48),
                    steps: way.clone(),
                },
                n,
            );
        }
        // the converted level, to measure the way in
        let mut map = loader.start(&LevelInit::new_game(&level, 1), seeded_rng(), 0).ok();
        for area in areas.iter().take(10) {
            // the earliest-reached cell of the area, and the JJ1 way there
            let c = *area.iter().min_by_key(|c| a[c].0).unwrap();
            let (f, way, _, _) = &a[&c];
            // the JJ1 cell just before it (the way in), and how much room the JJ2 player has there
            let before = a.iter().filter(|(_, v)| v.0 < *f).max_by_key(|(_, v)| v.0).map(|(k, _)| *k).unwrap_or(c);
            let room = map.as_mut().map(|m| passage_room(m, c, before));
            let (kind, detail) = match room {
                Some((fits, h, w)) => (
                    if fits { "conversion_unreached" } else { "narrow_entry" },
                    format!(
                        "{{\"cells\":{},\"from_frame\":{f},\"entry\":[{},{}],\"before\":[{},{}],\"jj2_player_fits\":{fits},\"max_height_at_22_wide\":{h},\"max_width_at_30_high\":{w},\"jj2_player_box\":[22,30],\"note\":\"the original JJ1 reaches these cells, the conversion did not; input = JJ1's way there\"}}",
                        area.len(),
                        c.0 * 48,
                        c.1 * 48,
                        before.0 * 48,
                        before.1 * 48
                    ),
                ),
                None => ("conversion_unreached", format!("{} cells the original JJ1 reaches (from frame {f}) that the conversion did not; the input is JJ1's way there", area.len())),
            };
            n += 1;
            write_report(
                out,
                &Report { kind, level: level.clone(), frame: *f, x: c.0 as f32 * CELL + CELL / 2.0, y: c.1 as f32 * CELL + CELL / 2.0, detail, steps: way.clone() },
                n,
            );
        }
    }
    eprintln!("compared: {n} report(s) in {}", out.join("reports.jsonl").display());
}

/// `--trace MOVE:FRAMES,...`: plays the moves (MOVES names, or hex action bits as in the cells files) from the level's start and prints the player's
/// position each frame (`frame x y`, converted level pixels), in either game: for measuring the two games'
/// moves against each other (jump heights and lengths, speeds) on the same map
fn trace(moves: &str, name: &str, game: &str, dir: &Path, character: u8, jj1: (&PathBuf, &PathBuf, &PathBuf), out: &Path) {
    let mut steps = Vec::new();
    for m in moves.split(',') {
        let (mv, n) = m.split_once(':').unwrap_or((m, "1"));
        // a MOVES name, or raw action bits in hex as the cells files have them
        let bits = match MOVES.iter().position(|x| x.0 == mv) {
            Some(i) => bits_of(i),
            None => u64::from_str_radix(mv, 16).unwrap_or_else(|_| {
                eprintln!("unknown move {mv}");
                std::process::exit(2)
            }),
        };
        steps.push(Step { bits, frames: n.parse().unwrap_or(1) });
    }
    let loader = LevelLoader::new(dir, false);
    if game == "jj1" {
        let map = loader.start(&LevelInit::new_game(name, character), seeded_rng(), 0).unwrap_or_else(|e| {
            eprintln!("{name}: {e}");
            std::process::exit(1)
        });
        let Some(mut env) = jj1::Jj1Env::new(jj1.0.clone(), jj1.1.clone(), name, map, out.join("work").join("trace"), jj1.2.clone()) else {
            eprintln!("{name}: not a jj1wWWlL level");
            std::process::exit(1)
        };
        env.rollout(&steps, 0);
        for (f, x, y) in &env.trace {
            println!("{f} {x:.0} {y:.0}");
        }
        return;
    }
    let mut env = Jj2Env::new(loader, name, character).unwrap_or_else(|e| {
        eprintln!("{name}: {e}");
        std::process::exit(1)
    });
    // PLAYBOT_TRACE_AT=X,Y (JJ2 only): the player is put there after the first frame
    let at = std::env::var("PLAYBOT_TRACE_AT").ok().and_then(|v| {
        let (x, y) = v.split_once(',')?;
        Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))
    });
    // one frame at a time (each rollout continues the last)
    let mut one = Vec::new();
    for st in &steps {
        for _ in 0..st.frames {
            one.push(Step { bits: st.bits, frames: 1 });
            env.rollout(&one, one.len() - 1);
            if let (1, Some((x, y))) = (one.len(), at) {
                if let Some(a) = env.lvl.players.first().copied().and_then(|id| env.lvl.actor(id)) {
                    a.base_mut().pos.x = x;
                    a.base_mut().pos.y = y;
                }
            }
            if let Some((x, y)) = env.position() {
                println!("{} {x:.0} {y:.0}", one.len());
            }
        }
    }
}

/// --extras on one JJ1 level: explore it as it is, then per enhancement replay the deepest inputs with it on
/// (compared with the same input without it) and explore a while with it (a private copy of the model, so an
/// enhancement's moves do not train the shared one). Reports of one kind repeat per level and enhancement only
/// once (the count goes into the summary).
fn extras_level(
    env: &mut jj1::Jj1Env,
    name: &str,
    model: &Mutex<Model>,
    model_path: &Path,
    list: &[&'static extras::Extra],
    (rounds, deadline, extra_seconds, replays): (usize, Instant, u64, usize),
    seed: u64,
    stop: &AtomicBool,
) -> Vec<Report> {
    let mut out = Vec::new();
    let (base_reps, archive, _) = explore(env, name, model, rounds, deadline, seed, stop);
    out.extend(base_reps.into_iter().filter(|r| r.kind != "level_summary" && r.kind != "exit_reached"));
    // the deepest inputs, none the start of another chosen one
    let mut all: Vec<&Entry> = archive.values().collect();
    all.sort_by(|a, b| b.frames.cmp(&a.frames));
    let mut inputs: Vec<Vec<Step>> = Vec::new();
    for e in all {
        if inputs.len() >= replays {
            break;
        }
        if !inputs.iter().any(|i| i.starts_with(&e.steps)) {
            inputs.push(e.steps.clone());
        }
    }
    let base_cells: HashSet<Cell> = archive.keys().copied().collect();
    let work = env.work.clone();
    let lh = |n: &str| work.join(format!("{n}.lh"));
    let mut base_runs = Vec::new();
    for steps in &inputs {
        env.extra = None;
        env.hashes = Some(lh("base"));
        env.rollout(steps, 0);
        let h = std::fs::read_to_string(lh("base")).unwrap_or_default();
        base_runs.push((env.rows.clone(), h));
    }
    for &x in list {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let mut found: Vec<Report> = Vec::new();
        let mut cells: HashSet<Cell> = HashSet::new();
        let mut frames = 0i64;
        let mut runs = 0usize;
        env.extra = Some(x);
        for (steps, (brows, bh)) in inputs.iter().zip(&base_runs) {
            env.hashes = Some(lh(x.name));
            let p = env.rollout(steps, 0);
            runs += 1;
            frames += p.frames as i64;
            cells.extend(p.cells.iter().map(|c| c.0));
            found.extend(p.reports);
            let h = std::fs::read_to_string(lh(x.name)).unwrap_or_default();
            found.extend(extras::compare(x, name, (brows, bh), (&env.rows, &h), steps));
        }
        env.hashes = None;
        let own = Mutex::new(Model::load(model_path));
        let dl = Instant::now() + Duration::from_secs(extra_seconds);
        let (reps, arch, _) = explore(env, name, &own, rounds, dl, seed ^ 0x5eed, stop);
        cells.extend(arch.keys().copied());
        found.extend(reps.into_iter().filter(|r| r.kind.starts_with("extra_") || r.kind == "jj1_run_failed" || r.kind == "engine_panic"));
        env.extra = None;
        // one report per kind; the rest counted
        let mut kinds: HashMap<&'static str, usize> = HashMap::new();
        for r in found {
            let n = kinds.entry(r.kind).or_insert(0);
            *n += 1;
            if *n == 1 {
                out.push(r);
            }
        }
        let mut counts: Vec<String> = kinds.iter().map(|(k, n)| format!("{k} x{n}")).collect();
        counts.sort();
        let new = cells.difference(&base_cells).count();
        let lost = base_cells.difference(&cells).count();
        out.push(Report {
            kind: "extra_summary",
            level: name.to_string(),
            frame: 0,
            x: 0.0,
            y: 0.0,
            detail: format!("{}: {runs} replays ({frames} frames) + {} places explored; places {} (without: {}, new {new}, not reached {lost}); {}", x.name, arch.len(), cells.len(), base_cells.len(), if counts.is_empty() { "no problems".to_string() } else { counts.join(", ") }),
            steps: Vec::new(),
        });
    }
    out
}

fn main() {
    let mut dir = PathBuf::from(".");
    let mut out = PathBuf::from("playbot-out");
    let mut model_path: Option<PathBuf> = None;
    let mut threads = 2usize;
    let mut rounds = 400usize;
    let mut seconds = 300u64;
    let mut character = 1u8;
    let mut game = String::from("jj2");
    let mut jj1_bin = PathBuf::from("jazz");
    let mut jj1_save = PathBuf::from("save");
    let mut jj1_dir = PathBuf::from(".");
    let mut compare_dir: Option<PathBuf> = None;
    let mut net_input_path: Option<PathBuf> = None;
    let mut net_frames = 2400i32;
    let mut net_seed = 1u64;
    let mut trace_moves: Option<String> = None;
    let mut extras_list: Option<String> = None;
    let mut jj1_mode: Option<String> = None;
    let mut extra_seconds = 30u64;
    let mut extra_replays = 4usize;
    let mut levels: Vec<String> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dir" => dir = args.next().map(PathBuf::from).unwrap_or(dir),
            "--out" => out = args.next().map(PathBuf::from).unwrap_or(out),
            "--model" => model_path = args.next().map(PathBuf::from),
            "--threads" => threads = args.next().and_then(|v| v.parse().ok()).unwrap_or(threads).max(1),
            "--rounds" => rounds = args.next().and_then(|v| v.parse().ok()).unwrap_or(rounds),
            "--seconds" => seconds = args.next().and_then(|v| v.parse().ok()).unwrap_or(seconds),
            "--character" => character = args.next().and_then(|v| v.parse().ok()).unwrap_or(1),
            "--game" => game = args.next().unwrap_or(game),
            "--jj1-bin" => jj1_bin = args.next().map(PathBuf::from).unwrap_or(jj1_bin),
            "--jj1-save" => jj1_save = args.next().map(PathBuf::from).unwrap_or(jj1_save),
            "--jj1-dir" => jj1_dir = args.next().map(PathBuf::from).unwrap_or(jj1_dir),
            "--compare" => compare_dir = args.next().map(PathBuf::from),
            "--net-input" => net_input_path = args.next().map(PathBuf::from),
            "--frames" => net_frames = args.next().and_then(|v| v.parse().ok()).unwrap_or(net_frames),
            "--trace" => trace_moves = args.next(),
            "--extras" => extras_list = args.next(),
            "--jj1-mode" => jj1_mode = args.next(),
            "--extra-seconds" => extra_seconds = args.next().and_then(|v| v.parse().ok()).unwrap_or(extra_seconds),
            "--extra-replays" => extra_replays = args.next().and_then(|v| v.parse().ok()).unwrap_or(extra_replays),
            "--seed" => net_seed = args.next().and_then(|v| v.parse().ok()).unwrap_or(net_seed),
            l if l.starts_with('@') => {
                if let Ok(t) = std::fs::read_to_string(&l[1..]) {
                    levels.extend(t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from));
                }
            }
            l => levels.push(l.to_string()),
        }
    }
    if let Some(c) = compare_dir {
        let _ = std::fs::create_dir_all(out.join("repro"));
        compare(&c, &out, &LevelLoader::new(&dir, false));
        return;
    }
    if let Some(moves) = trace_moves {
        let Some(name) = levels.first() else {
            eprintln!("--trace needs a level");
            std::process::exit(2);
        };
        trace(&moves, name, &game, &dir, character, (&jj1_bin, &jj1_save, &jj1_dir), &out);
        return;
    }
    if let Some(path) = net_input_path {
        let Some(name) = levels.first() else {
            eprintln!("--net-input needs a level");
            std::process::exit(2);
        };
        let model = Mutex::new(Model::load(&model_path.clone().unwrap_or_else(|| out.join("model.txt"))));
        std::panic::set_hook(Box::new(|_| {}));
        // as a networked client: battle levels have only multiplayer start points
        jazz2_core::level::set_multiplayer_spawns(true);
        let mut env = match Jj2Env::new(LevelLoader::new(&dir, false), name, character) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("{name}: {e}");
                std::process::exit(1);
            }
        };
        let steps = net_input(&mut env, &model, net_frames, net_seed);
        if let Err(e) = std::fs::write(&path, script_of(&steps)) {
            eprintln!("{}: {e}", path.display());
            std::process::exit(1);
        }
        eprintln!("{}: {} moves, {} frames", path.display(), steps.len(), steps.iter().map(|s| s.frames as i32).sum::<i32>());
        return;
    }
    if levels.is_empty() {
        eprintln!("usage: playbot --dir GAME_DIR --out DIR [--model FILE] [--threads N] [--rounds N] [--seconds N per level] [--character 1..3] [--game jj2|jj1 --jj1-bin JAZZ --jj1-save DIR --jj1-dir JJ1_ROOT [--extras all|NAME,...] [--jj1-mode NAME]] EPISODE/LEVEL... | @LIST\n       playbot --compare CELLS_DIR --out DIR\n       playbot --dir GAME_DIR --model FILE --net-input OUT.txt [--frames N] [--seed N] [--character 1..3] EPISODE/LEVEL");
        std::process::exit(2);
    }
    let _ = std::fs::create_dir_all(out.join("repro"));
    let model_path = model_path.unwrap_or_else(|| out.join("model.txt"));
    let model = Arc::new(Mutex::new(Model::load(&model_path)));
    let next = Arc::new(AtomicUsize::new(0));
    let written = Arc::new(Mutex::new(0usize));
    let stop = Arc::new(AtomicBool::new(false));
    let levels = Arc::new(levels);
    let extras: Arc<Vec<&'static extras::Extra>> = Arc::new(extras_list.as_deref().map(extras::select).unwrap_or_default());
    if !extras.is_empty() && game != "jj1" {
        eprintln!("--extras needs --game jj1");
        std::process::exit(2);
    }
    // --jj1-mode NAME: every run with that enhancement on (to train a model for
    // flying / underwater play); the model file should be the mode's own
    let jj1_mode: Option<&'static extras::Extra> = jj1_mode.as_deref().map(|n| {
        let v = extras::select(n);
        if v.len() != 1 || game != "jj1" {
            eprintln!("--jj1-mode takes one enhancement name and needs --game jj1");
            std::process::exit(2);
        }
        v[0]
    });
    // quiet the game's own panic messages: the bot reports them
    std::panic::set_hook(Box::new(|_| {}));
    let started = Instant::now();
    let mut handles = Vec::new();
    for t in 0..threads {
        let (dir, out, model, next, written, stop, levels, model_path, game, jj1_bin, jj1_save, jj1_dir) = (
            dir.clone(),
            out.clone(),
            model.clone(),
            next.clone(),
            written.clone(),
            stop.clone(),
            levels.clone(),
            model_path.clone(),
            game.clone(),
            jj1_bin.clone(),
            jj1_save.clone(),
            jj1_dir.clone(),
        );
        let extras = extras.clone();
        handles.push(std::thread::spawn(move || {
            // each thread its own loader (its resource cache is not shared between threads)
            let loader = LevelLoader::new(&dir, false);
            loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= levels.len() || stop.load(Ordering::Relaxed) {
                    break;
                }
                let name = &levels[i];
                let t0 = Instant::now();
                let deadline = t0 + Duration::from_secs(seconds);
                let seed = 0x9e37_79b9_7f4a_7c15u64 ^ (i as u64).wrapping_mul(0x1000_0001) ^ t as u64;
                if !extras.is_empty() {
                    let map = match loader.start(&LevelInit::new_game(name, character), seeded_rng(), 0) {
                        Ok(l) => l,
                        Err(e) => {
                            eprintln!("{name}: the converted level does not load: {e}");
                            continue;
                        }
                    };
                    let Some(mut env) = jj1::Jj1Env::new(jj1_bin.clone(), jj1_save.clone(), name, map, out.join("work").join(format!("t{t}")), jj1_dir.clone()) else {
                        eprintln!("{name}: not a jj1wWWlL level");
                        continue;
                    };
                    let reps = extras_level(&mut env, name, &model, &model_path, &extras, (rounds, deadline, extra_seconds, extra_replays), seed, &stop);
                    let mut w = written.lock().unwrap();
                    for r in &reps {
                        *w += 1;
                        write_report(&out, r, *w);
                    }
                    let bad = reps.iter().filter(|r| r.kind != "extra_summary").count();
                    eprintln!("[{:>6.0}s] {} extras done in {:.0}s: {} problem(s)", started.elapsed().as_secs_f32(), name, t0.elapsed().as_secs_f32(), bad);
                    model.lock().unwrap().save(&model_path);
                    continue;
                }
                let mut env: Box<dyn Env> = if game == "jj1" {
                    let map = match loader.start(&LevelInit::new_game(name, character), seeded_rng(), 0) {
                        Ok(l) => l,
                        Err(e) => {
                            eprintln!("{name}: the converted level does not load: {e}");
                            continue;
                        }
                    };
                    match jj1::Jj1Env::new(jj1_bin.clone(), jj1_save.clone(), name, map, out.join("work").join(format!("t{t}")), jj1_dir.clone()) {
                        Some(mut e) => {
                            e.extra = jj1_mode;
                            Box::new(e)
                        }
                        None => {
                            eprintln!("{name}: not a jj1wWWlL level");
                            continue;
                        }
                    }
                } else {
                    match Jj2Env::new(loader.clone(), name, character) {
                        Ok(e) => Box::new(e),
                        Err(e) => {
                            let mut w = written.lock().unwrap();
                            *w += 1;
                            write_report(&out, &Report { kind: "load_failed", level: name.clone(), frame: 0, x: 0.0, y: 0.0, detail: e, steps: Vec::new() }, *w);
                            continue;
                        }
                    }
                };
                let (reps, archive, edges) = explore(env.as_mut(), name, &model, rounds, deadline, seed, &stop);
                write_cells(&out, env.game(), name, &archive, &edges);
                let mut w = written.lock().unwrap();
                for r in &reps {
                    *w += 1;
                    write_report(&out, r, *w);
                }
                let summary = reps.iter().find(|r| r.kind == "level_summary").map(|r| r.detail.clone()).unwrap_or_default();
                let bad = reps.iter().filter(|r| !matches!(r.kind, "level_summary" | "exit_reached")).count();
                eprintln!("[{:>6.0}s] {} done in {:.0}s: {} problem(s) {}", started.elapsed().as_secs_f32(), name, t0.elapsed().as_secs_f32(), bad, summary);
                model.lock().unwrap().save(&model_path);
            }
        }));
    }
    for h in handles {
        let _ = h.join();
    }
    model.lock().unwrap().save(&model_path);
}
