//! `AssetConverter::ConvertLevels()` without the filters (what the game runs at start-up,
//! `RefreshCacheLevels()`): every `.j2e`/`.j2pe` episode and `.j2l` level in `Source/` that is not in
//! `Cache/Episodes/` yet is converted, with the level scripts beside them, then the tile sets those levels use.

use super::{episode, find_ci, level, level_target, tileset};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Default, Debug)]
pub struct Summary {
    pub episodes: usize,
    pub levels: usize,
    pub tilesets: usize,
}

fn ext_lower(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// `target` is there and not older than `source` (Extended: a changed Source file is converted again, so
/// levels copied in while the game runs are picked up without clearing `Cache/`)
fn fresh(source: &Path, target: &Path) -> bool {
    let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    match (time(source), time(target)) {
        (Some(s), Some(t)) => t >= s,
        (None, Some(_)) => true,
        _ => false,
    }
}

/// Converts what is missing from `cache` or older than its Source file (or everything, `recreate_all`); `log`
/// gets a line per file
pub fn convert_levels(source: &Path, cache: &Path, recreate_all: bool, log: &mut dyn FnMut(&str)) -> Result<Summary, String> {
    let mut items: Vec<_> = std::fs::read_dir(source)
        .map_err(|e| format!("{}: {e}", source.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| !t.is_dir()).unwrap_or(false))
        .map(|e| e.path())
        .collect();
    items.sort();
    let episodes_dir = cache.join("Episodes");
    if recreate_all {
        let _ = std::fs::remove_dir_all(&episodes_dir);
    }
    std::fs::create_dir_all(&episodes_dir).map_err(|e| format!("{}: {e}", episodes_dir.display()))?;
    let has_xmas99 = find_ci(source, "xmas99.j2e").is_some_and(|p| p.is_file());

    let mut sum = Summary::default();
    let mut used_tilesets = BTreeSet::new();
    for item in &items {
        let ext = ext_lower(item);
        let stem = item.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if ext == "j2e" || ext == "j2pe" {
            if !recreate_all && fresh(item, &episodes_dir.join(episode::target_name(&stem.to_ascii_lowercase()))) {
                continue;
            }
            let Some(mut ep) = episode::Episode::open(item) else { continue };
            if has_xmas99 && ep.name == "xmas98" {
                continue;
            }
            episode::prepare(&mut ep);
            let out = episodes_dir.join(episode::target_name(&ep.name));
            std::fs::write(&out, ep.convert()).map_err(|e| format!("{}: {e}", out.display()))?;
            log(&format!("episode {}", out.display()));
            sum.episodes += 1;
        } else if ext == "j2l" {
            if stem.contains("-MLLE-Data-") {
                continue;
            }
            if !recreate_all && fresh(item, &episodes_dir.join(level_target(&stem.to_ascii_lowercase()))) {
                continue;
            }
            let Some(mut l) = level::Level::open(item) else {
                log(&format!("cannot read {}", item.display()));
                continue;
            };
            let out = episodes_dir.join(level_target(&l.level_name));
            if let Some(dir) = out.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            }
            std::fs::write(&out, l.convert()).map_err(|e| format!("{}: {e}", out.display()))?;
            log(&format!("level {}", out.display()));
            sum.levels += 1;
            used_tilesets.extend(l.used_tilesets());

            // The level's script beside it
            if let Some(script) = item.parent().and_then(|dir| find_ci(dir, &format!("{stem}.j2as"))).filter(|p| p.is_file()) {
                let _ = std::fs::copy(&script, out.with_extension("j2as"));
            }
        }
    }

    if recreate_all || !used_tilesets.is_empty() {
        let dir = cache.join("Tilesets");
        if recreate_all {
            let _ = std::fs::remove_dir_all(&dir);
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for name in used_tilesets {
            let file = format!("{name}.j2t");
            let Some(src) = find_ci(source, &file).filter(|p| p.is_file()) else {
                log(&format!("tile set {file} not found"));
                continue;
            };
            match tileset::convert_file(&src, &dir.join(&file)) {
                Ok(()) => {
                    log(&format!("tile set {file}"));
                    sum.tilesets += 1;
                }
                Err(e) => log(&e),
            }
        }
    }
    Ok(sum)
}

/// Removes from `cache` what was converted from the files in `source` whose names start with `prefix`
/// (case ignored), so that [`convert_levels`] converts them again after they changed
pub fn forget(source: &Path, cache: &Path, prefix: &str) {
    let prefix = prefix.to_ascii_lowercase();
    let Ok(rd) = std::fs::read_dir(source) else { return };
    let episodes_dir = cache.join("Episodes");
    for p in rd.filter_map(|e| e.ok()).map(|e| e.path()) {
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if !stem.starts_with(&prefix) {
            continue;
        }
        match ext_lower(&p).as_str() {
            "j2l" => {
                let t = episodes_dir.join(level_target(&stem));
                let _ = std::fs::remove_file(&t);
                let _ = std::fs::remove_file(t.with_extension("j2as"));
            }
            "j2e" | "j2pe" => {
                if let Some(ep) = episode::Episode::open(&p) {
                    let _ = std::fs::remove_file(episodes_dir.join(episode::target_name(&ep.name)));
                }
            }
            _ => {}
        }
    }
}
