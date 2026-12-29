//! Extended: the JJ1 game files the JJ1 options draw with (the panel, Jazz and the weapons' sprites), from
//! a `JJ1` folder in the game folder (any case) holding a JJ1 game's files. Without it those options
//! fall back to the JJ2 look.

use std::path::{Path, PathBuf};

/// The JJ1 folder of the game folder `game`, when it has a JJ1 game's files in it
pub fn dir(game: &Path) -> Option<PathBuf> {
    let has = |d: &Path, name: &str| {
        std::fs::read_dir(d).is_ok_and(|r| r.filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name)))
    };
    let d = std::fs::read_dir(game)
        .ok()?
        .filter_map(|e| e.ok())
        .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("JJ1") && e.path().is_dir())?
        .path();
    (has(&d, "PANEL.000") || has(&d, "MAINCHAR.000")).then_some(d)
}
