//! The JJ1 level converter inside the game: `--convert-jj1 JJ1_DIR` on the command line, and a window for
//! those who would rather not use a terminal (`--converter`, or starting the game without a level). Both run
//! the `jj1to2` converter (crates/jj1to2) into the game's `Source/` folder, where JJ2 files go.
//!
//! The window finds JJ1 game folders on its own (a few usual places, a few levels deep), takes a folder
//! dropped on it, or a path typed in. Keys: Up/Down pick a folder, Enter converts, Tab moves between the
//! list, the path and the prefix, O switches overwriting, Esc quits. The mouse can pick and convert too.

use crate::hud::{Align, Font};
use crate::render::{Tint, View};
use sdl2::event::Event;
use sdl2::keyboard::{Mod, Scancode};
use sdl2::mouse::MouseButton;
use sdl2::pixels::PixelFormatEnum;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const W: usize = 720;
const H: usize = 405;
/// the folder list: top, row height, rows shown
const LIST_Y: i32 = 112;
const ROW_H: i32 = 20;
const ROWS: usize = 6;

/// Brings the game's `Cache/` up to date with `Source/` (as the game does at start-up), first forgetting what
/// was converted from the files named `prefix*` when given (they were just written again). `Ok(None)`: there
/// is no `Cache/` (the original game's assets have not been imported yet) so there is nothing to update.
pub fn import(
    game_dir: &Path,
    prefix: Option<&str>,
    log: &mut dyn FnMut(&str),
) -> Result<Option<jazz2_core::content::import::convert::Summary>, String> {
    use jazz2_core::content::import::convert;
    let (source, cache) = (game_dir.join("Source"), game_dir.join("Cache"));
    if !source.is_dir() {
        return Ok(None);
    }
    // Extended: the sprites and sounds are made here too, so an empty or broken Cache/ is rebuilt whole
    jazz2_core::content::import::anims::ensure_source_pak(&source, &cache, log)?;
    if !cache.join("Source.pak").is_file() {
        return Ok(None);
    }
    if let Some(p) = prefix {
        convert::forget(&source, &cache, p);
    }
    convert::convert_levels(&source, &cache, false, log).map(Some)
}

/// What [`import`] did, for a status line
pub fn import_note(r: &Result<Option<jazz2_core::content::import::convert::Summary>, String>) -> String {
    match r {
        Ok(Some(_)) => "Ready to play.".into(),
        Ok(None) => "No Jazz Jackrabbit 2 files (Anims.j2a) in Source/ yet.".into(),
        Err(e) => format!("Importing failed: {e}"),
    }
}

/// The game's `Source/` folder (JJ2 files) and the converter's options there
pub fn options(game_dir: &Path, jj1: &Path, prefix: &str, overwrite: bool) -> jj1to2::Options {
    let source = game_dir.join("Source");
    jj1to2::Options {
        jj1: jj1.to_path_buf(),
        out: source.clone(),
        prefix: prefix.to_string(),
        jj2: Some(source),
        overwrite,
        scale: None,
    }
}

/// `--convert-jj1`: converts, printing a line per level and episode
pub fn convert_cli(
    game_dir: &Path,
    jj1: &Path,
    prefix: &str,
    overwrite: bool,
) -> Result<(), String> {
    if !is_jj1_dir(jj1) {
        return Err(format!(
            "{}: not a Jazz Jackrabbit 1 folder (no LEVELn.nnn and BLOCKS.nnn files)",
            jj1.display()
        ));
    }
    let o = options(game_dir, jj1, prefix, overwrite);
    let s = jj1to2::convert_dir(&o, &mut |l| println!("{l}"))?;
    println!(
        "{} levels, {} episodes, in {}",
        s.levels,
        s.episodes.len(),
        o.out.display()
    );
    let r = import(game_dir, Some(prefix), &mut |l| println!("{l}"));
    println!("{}", import_note(&r));
    r.map(|_| ())
}

fn has_file(dir: &Path, name: &str) -> bool {
    std::fs::read_dir(dir).is_ok_and(|r| {
        r.filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
    })
}

/// A JJ1 game folder: it has a level (LEVELn.www) and a tile set (BLOCKS.www), any case. (The 1995 Holiday
/// Hare has only LEVELn.050..052.)
pub fn is_jj1_dir(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    let numbered = |n: &str, stem: &str| {
        n.strip_prefix(stem)
            .and_then(|r| r.split_once('.'))
            .is_some_and(|(a, b)| {
                a.len() <= 2
                    && a.bytes().all(|c| c.is_ascii_digit())
                    && b.len() == 3
                    && b.bytes().all(|c| c.is_ascii_digit())
            })
    };
    let (mut level, mut blocks) = (false, false);
    for e in rd.filter_map(|e| e.ok()) {
        let n = e.file_name().to_string_lossy().to_uppercase();
        level |= numbered(&n, "LEVEL");
        blocks |=
            n.starts_with("BLOCKS.") && n.len() == 10 && n[7..].bytes().all(|c| c.is_ascii_digit());
    }
    level && blocks
}

/// JJ1 folders in the usual places (the game's own folder and its parent, the home folder and its Games,
/// Downloads and Desktop, Wine's C: drive, and Windows' game folders), up to 3 levels deep
pub fn find_jj1_dirs(game_dir: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = vec![game_dir.to_path_buf()];
    if let Some(p) = std::fs::canonicalize(game_dir)
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
    {
        roots.push(p);
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    if let Some(h) = &home {
        for s in [
            "",
            "Games",
            "games",
            "Downloads",
            "Desktop",
            ".wine/drive_c/GOG Games",
            ".wine/drive_c/Program Files (x86)",
            ".wine/drive_c/Program Files",
            ".wine/drive_c/Games",
        ] {
            roots.push(h.join(s));
        }
    }
    if cfg!(windows) {
        for d in ["C:", "D:"] {
            for s in [
                "\\GOG Games",
                "\\Program Files (x86)\\GOG Galaxy\\Games",
                "\\Program Files (x86)",
                "\\Program Files",
                "\\Games",
            ] {
                roots.push(PathBuf::from(format!("{d}{s}")));
            }
        }
    }
    let mut found = Vec::new();
    let mut budget = 4000usize;
    for r in roots {
        walk(&r, 0, &mut found, &mut budget);
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())));
    // whole game folders (with JAZZ.EXE) first
    found.sort_by_key(|p| (!has_file(p, "JAZZ.EXE"), p.clone()));
    found
}

fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>, budget: &mut usize) {
    if *budget == 0 {
        return;
    }
    *budget -= 1;
    if is_jj1_dir(dir) {
        found.push(dir.to_path_buf());
        return;
    }
    if depth >= 3 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subs: Vec<PathBuf> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .filter(|p| {
            !p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.') && n != ".wine")
        })
        .collect();
    subs.sort();
    for s in subs {
        walk(&s, depth + 1, found, budget);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Focus {
    List,
    Path,
    Prefix,
}

enum Msg {
    Line(String),
    Done(Result<(jj1to2::Summary, String), String>),
}

struct Screen {
    game_dir: PathBuf,
    small: Option<Font>,
    medium: Option<Font>,
    folders: Vec<PathBuf>,
    sel: usize,
    top: usize,
    focus: Focus,
    path: String,
    prefix: String,
    overwrite: bool,
    job: Option<Receiver<Msg>>,
    log: Vec<String>,
    status: String,
    /// the prefix was typed (else it follows the folder: [`jj1to2::suggested_prefix`])
    prefix_typed: bool,
    palette: Vec<u32>,
    t0: Instant,
}

impl Screen {
    fn add_folder(&mut self, p: PathBuf) {
        let p = if p.is_file() {
            p.parent().map(|d| d.to_path_buf()).unwrap_or(p)
        } else {
            p
        };
        if !is_jj1_dir(&p) {
            self.status = format!(
                "{} is not a JJ1 game folder (no LEVELn.nnn and BLOCKS.nnn files)",
                p.display()
            );
            return;
        }
        match self.folders.iter().position(|f| *f == p) {
            Some(i) => self.sel = i,
            None => {
                self.folders.push(p);
                self.sel = self.folders.len() - 1;
            }
        }
        self.status = String::new();
        if !self.prefix_typed {
            self.prefix = jj1to2::suggested_prefix(&self.folders[self.sel]).to_string();
        }
    }

    fn start(&mut self) {
        if self.job.is_some() {
            return;
        }
        let Some(dir) = self.folders.get(self.sel).cloned() else {
            self.status = "Pick a JJ1 folder first (or drop one on this window)".into();
            return;
        };
        let prefix = self.prefix.trim().to_lowercase();
        if prefix.is_empty()
            || !prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.status = "The prefix must be letters and digits".into();
            return;
        }
        let o = options(&self.game_dir, &dir, &prefix, self.overwrite);
        let game_dir = self.game_dir.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut line = |l: &str| {
                let _ = tx.send(Msg::Line(l.to_string()));
            };
            let r = jj1to2::convert_dir(&o, &mut line).map(|s| {
                let note = import_note(&import(&game_dir, Some(&prefix), &mut line));
                (s, note)
            });
            let _ = tx.send(Msg::Done(r));
        });
        self.log.clear();
        self.status = format!("Converting {} ...", dir.display());
        self.job = Some(rx);
    }

    fn poll(&mut self) {
        let Some(rx) = &self.job else { return };
        let mut done = None;
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Line(l) => self.log.push(l.lines().next().unwrap_or("").to_string()),
                Msg::Done(r) => done = Some(r),
            }
        }
        if let Some(r) = done {
            self.job = None;
            self.status = match r {
                Ok((s, note)) => format!(
                    "Done: {} levels in {} episodes. {note}",
                    s.levels,
                    s.episodes.len()
                ),
                Err(e) if e.starts_with("refusing") => {
                    format!("{e}. Press O to overwrite.")
                }
                Err(e) => format!("Failed: {e}"),
            };
        }
    }

    fn text(&self, view: &mut View, s: &str, x: i32, y: i32, align: Align, alpha: u8) {
        if let Some(f) = &self.small {
            f.draw(
                view,
                s,
                x as f32,
                y as f32,
                align,
                Tint::Normal(alpha),
                1.0,
                1.0,
            );
        }
    }

    fn draw(&self, view: &mut View) {
        view.frame.fill(0xff30_1810);
        let rect = |view: &mut View, x: i32, y: i32, w: i32, h: i32, c: u32| {
            for yy in y.max(0)..(y + h).min(H as i32) {
                for xx in x.max(0)..(x + w).min(W as i32) {
                    view.frame[yy as usize * W + xx as usize] = c;
                }
            }
        };
        if let Some(f) = &self.medium {
            f.draw(
                view,
                "JJ1 Level Converter",
                W as f32 / 2.0,
                28.0,
                Align::Center,
                Tint::Normal(255),
                1.0,
                1.0,
            );
        }
        self.text(
            view,
            "Makes levels for this game out of your Jazz Jackrabbit 1 levels.",
            W as i32 / 2,
            58,
            Align::Center,
            200,
        );
        let head = if self.folders.is_empty() {
            "No JJ1 game folder found: drop yours on this window, or Tab to type its path"
        } else {
            "JJ1 game folders (drop another one on this window):"
        };
        self.text(view, head, 30, 92, Align::Left, 230);
        rect(
            view,
            24,
            LIST_Y - 4,
            W as i32 - 48,
            ROW_H * ROWS as i32 + 8,
            0xff40_2818,
        );
        for (k, f) in self.folders.iter().enumerate().skip(self.top).take(ROWS) {
            let y = LIST_Y + (k - self.top) as i32 * ROW_H;
            if k == self.sel {
                let c = if self.focus == Focus::List {
                    0xff90_5020
                } else {
                    0xff60_3818
                };
                rect(view, 26, y, W as i32 - 52, ROW_H - 2, c);
            }
            self.text(
                view,
                &f.display().to_string(),
                34,
                y + ROW_H / 2 - 1,
                Align::Left,
                255,
            );
        }
        let blink = (self.t0.elapsed().as_millis() / 500) % 2 == 0;
        let caret = |on: bool| if on && blink { "_" } else { "" };
        let y = LIST_Y + ROWS as i32 * ROW_H + 18;
        let field = |view: &mut View, s: &Screen, label: &str, value: &str, on: bool, y: i32| {
            rect(
                view,
                160,
                y - 9,
                W as i32 - 190,
                18,
                if on { 0xff90_5020 } else { 0xff40_2818 },
            );
            s.text(view, label, 30, y, Align::Left, 230);
            s.text(
                view,
                &format!("{value}{}", caret(on)),
                166,
                y,
                Align::Left,
                255,
            );
        };
        field(
            view,
            self,
            "Folder path:",
            &self.path,
            self.focus == Focus::Path,
            y,
        );
        field(
            view,
            self,
            "Name prefix:",
            &self.prefix,
            self.focus == Focus::Prefix,
            y + 22,
        );
        self.text(
            view,
            &format!(
                "Overwrite earlier conversions: {}   (O)",
                if self.overwrite { "yes" } else { "no" }
            ),
            30,
            y + 44,
            Align::Left,
            230,
        );
        // the button
        let busy = self.job.is_some();
        rect(
            view,
            W as i32 - 200,
            y + 34,
            170,
            22,
            if busy { 0xff50_5050 } else { 0xff20_8030 },
        );
        self.text(
            view,
            if busy {
                "Converting..."
            } else {
                "Convert (Enter)"
            },
            W as i32 - 115,
            y + 45,
            Align::Center,
            255,
        );
        // the log and the status
        let ly = y + 70;
        for (k, l) in self.log.iter().rev().take(3).rev().enumerate() {
            self.text(view, l, 30, ly + k as i32 * 14, Align::Left, 170);
        }
        self.text(view, &self.status, 30, H as i32 - 18, Align::Left, 255);
        self.text(
            view,
            "Up/Down: pick a folder   Tab: next field   O: overwrite   Esc: quit",
            W as i32 / 2,
            76,
            Align::Center,
            150,
        );
    }

    fn button_hit(&self, x: i32, y: i32) -> bool {
        let by = LIST_Y + ROWS as i32 * ROW_H + 18 + 34;
        x >= W as i32 - 200 && x < W as i32 - 30 && y >= by && y < by + 22
    }
}

fn screen(game_dir: &Path) -> Result<Screen, String> {
    let files = jazz2_core::content::ContentFiles::new(
        jazz2_core::content::ContentPaths::portable(game_dir),
    );
    let font = |n: &str| {
        files
            .read(&format!("Animations/UI/{n}.font"))
            .and_then(|d| Font::load(&d).ok())
    };
    let s = Screen {
        game_dir: game_dir.to_path_buf(),
        small: font("font_small"),
        medium: font("font_medium"),
        folders: find_jj1_dirs(game_dir),
        sel: 0,
        top: 0,
        focus: Focus::List,
        path: String::new(),
        prefix: "jj1".into(),
        overwrite: false,
        job: None,
        log: Vec::new(),
        status: String::new(),
        prefix_typed: false,
        palette: jazz2_core::content::sprite_palette::SPRITE_PALETTE.to_vec(),
        t0: Instant::now(),
    };
    if s.small.is_none() {
        return Err(format!(
            "{}: no Content/Animations/UI/font_small.font (is this the game's folder?)",
            game_dir.display()
        ));
    }
    Ok(s)
}

/// `JAZZ2_CONVERTER_SHOT=FILE.ppm`: the window's first frame, drawn without a window (a test)
pub fn shot(game_dir: &Path, out: &Path) -> Result<(), String> {
    let s = screen(game_dir)?;
    let mut view = View::scratch(W, H, s.palette.clone());
    s.draw(&mut view);
    let mut d = format!("P6\n{W} {H}\n255\n").into_bytes();
    for p in &view.frame {
        d.extend_from_slice(&p.to_le_bytes()[..3]);
    }
    std::fs::write(out, d).map_err(|e| format!("{}: {e}", out.display()))
}

/// The converter window
pub fn run_window(game_dir: &Path, scale: u32) -> Result<(), String> {
    let mut s = screen(game_dir)?;
    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    let window = video
        .window(
            "Jazz2 (Rust) - JJ1 level converter",
            W as u32 * scale,
            H as u32 * scale,
        )
        .position_centered()
        .resizable()
        .build()
        .map_err(|e| e.to_string())?;
    let mut canvas = window
        .into_canvas()
        .present_vsync()
        .build()
        .map_err(|e| e.to_string())?;
    canvas
        .set_logical_size(W as u32, H as u32)
        .map_err(|e| e.to_string())?;
    let creator = canvas.texture_creator();
    let mut texture = creator
        .create_texture_streaming(PixelFormatEnum::ABGR8888, W as u32, H as u32)
        .map_err(|e| e.to_string())?;
    let mut events = sdl.event_pump()?;
    video.text_input().start();
    let mut view = View::scratch(W, H, s.palette.clone());
    let mut last_click = (Instant::now() - Duration::from_secs(5), usize::MAX);
    // `JAZZ2_CONVERTER_TEST=DIR` (a test): convert DIR at once, save the last frame to
    // `JAZZ2_CONVERTER_TEST_SHOT` when done, and close
    let test = std::env::var_os("JAZZ2_CONVERTER_TEST").map(PathBuf::from);
    if let Some(d) = &test {
        s.overwrite = true;
        s.add_folder(d.clone());
        if !s.status.is_empty() {
            return Err(s.status);
        }
        s.start();
    }
    'main: loop {
        for e in events.poll_iter() {
            match e {
                Event::Quit { .. } => break 'main,
                Event::DropFile { filename, .. } => s.add_folder(PathBuf::from(filename)),
                Event::KeyDown {
                    scancode: Some(sc),
                    keymod,
                    ..
                } => match sc {
                    Scancode::Escape => break 'main,
                    Scancode::Tab => {
                        s.focus = match s.focus {
                            Focus::List => Focus::Path,
                            Focus::Path => Focus::Prefix,
                            Focus::Prefix => Focus::List,
                        }
                    }
                    Scancode::Up if s.focus == Focus::List => s.sel = s.sel.saturating_sub(1),
                    Scancode::Down if s.focus == Focus::List => {
                        s.sel = (s.sel + 1).min(s.folders.len().saturating_sub(1))
                    }
                    Scancode::Return | Scancode::KpEnter => match s.focus {
                        Focus::Path => {
                            let p = PathBuf::from(s.path.trim());
                            s.add_folder(p);
                            if s.status.is_empty() {
                                s.focus = Focus::List;
                            }
                        }
                        _ => s.start(),
                    },
                    Scancode::Backspace => match s.focus {
                        Focus::Path => {
                            s.path.pop();
                        }
                        Focus::Prefix => {
                            s.prefix.pop();
                            s.prefix_typed = true;
                        }
                        Focus::List => {}
                    },
                    Scancode::V
                        if s.focus == Focus::Path
                            && keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD) =>
                    {
                        if let Ok(t) = video.clipboard().clipboard_text() {
                            s.path.push_str(t.trim());
                        }
                    }
                    Scancode::O if s.focus == Focus::List => s.overwrite = !s.overwrite,
                    _ => {}
                },
                Event::TextInput { text, .. } => match s.focus {
                    Focus::Path => s.path.push_str(&text),
                    Focus::Prefix => {
                        s.prefix_typed = true;
                        s.prefix.extend(
                            text.chars()
                                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                                .take(8),
                        );
                    }
                    Focus::List => {}
                },
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } => {
                    // the canvas' logical size: SDL gives logical coordinates
                    let row_top = LIST_Y;
                    if y >= row_top
                        && y < row_top + ROW_H * ROWS as i32
                        && x >= 24
                        && x < W as i32 - 24
                    {
                        let k = s.top + ((y - row_top) / ROW_H) as usize;
                        if k < s.folders.len() {
                            s.sel = k;
                            s.focus = Focus::List;
                            if last_click.1 == k
                                && last_click.0.elapsed() < Duration::from_millis(400)
                            {
                                s.start();
                            }
                            last_click = (Instant::now(), k);
                        }
                    } else if s.button_hit(x, y) {
                        s.start();
                    } else {
                        let fy = LIST_Y + ROWS as i32 * ROW_H + 18;
                        if (fy - 9..fy + 9).contains(&y) && x >= 160 {
                            s.focus = Focus::Path;
                        } else if (fy + 13..fy + 31).contains(&y) && x >= 160 {
                            s.focus = Focus::Prefix;
                        }
                    }
                }
                _ => {}
            }
        }
        if s.sel < s.top {
            s.top = s.sel;
        } else if s.sel >= s.top + ROWS {
            s.top = s.sel + 1 - ROWS;
        }
        if !s.prefix_typed && s.job.is_none() {
            if let Some(f) = s.folders.get(s.sel) {
                s.prefix = jj1to2::suggested_prefix(f).to_string();
            }
        }
        s.poll();
        s.draw(&mut view);
        if test.is_some() && s.job.is_none() {
            if let Some(p) = std::env::var_os("JAZZ2_CONVERTER_TEST_SHOT") {
                let mut d = format!("P6\n{W} {H}\n255\n").into_bytes();
                for px in &view.frame {
                    d.extend_from_slice(&px.to_le_bytes()[..3]);
                }
                let _ = std::fs::write(p, d);
            }
            println!("{}", s.status);
            break 'main;
        }
        let frame = &view.frame;
        texture
            .with_lock(None, |buf, pitch| {
                for (y, row) in frame.chunks(W).enumerate() {
                    let dst = &mut buf[y * pitch..y * pitch + W * 4];
                    for (d, &p) in dst.chunks_exact_mut(4).zip(row) {
                        d.copy_from_slice(&p.to_le_bytes());
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        canvas.clear();
        canvas.copy(&texture, None, None)?;
        canvas.present();
        std::thread::sleep(Duration::from_millis(15));
    }
    Ok(())
}
