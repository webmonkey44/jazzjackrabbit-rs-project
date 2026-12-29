//! `AssetConverter::ConvertLevels()` without the filters (what the game runs at start-up,
//! `RefreshCacheLevels()`): the `.j2e`/`.j2pe` episodes and `.j2l` levels of `Source/` with the level scripts
//! beside them, then the tile sets those levels and the menu use. Extended: what is up to date is told by
//! `Cache/import.list` (see [`convert_levels`]), not by whether a file is there.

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

/// The converter's own code: a cache made by another version of it is converted again
fn converter_stamp() -> u64 {
    let code = [
        include_str!("convert.rs"),
        include_str!("level.rs"),
        include_str!("events.rs"),
        include_str!("jj2_event.rs"),
        include_str!("episode.rs"),
        include_str!("tileset.rs"),
        include_str!("mod.rs"),
    ];
    crate::xxhash::xxh3_64(code.concat().as_bytes())
}

/// What identifies a Source file: its size and modification time in whole seconds (Dropbox and FAT keep
/// no more), compared for equality, so a file put back to an older copy counts as changed too
fn source_sig(p: &Path) -> Option<(u64, i64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?;
    let secs = match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    Some((m.len(), secs))
}

/// One line of `Cache/import.list`: a Source file (by its lowercase name), what it was when converted, what
/// came of it (paths in `Cache/`) and, for a level, the tile sets it needs
#[derive(Clone, Debug, PartialEq)]
struct Record {
    sig: String,
    outputs: Vec<String>,
    tilesets: Vec<String>,
}

const LIST: &str = "import.list";

/// `stamp` None: whatever converter wrote it (what it made, for the cleanup)
fn load_list(cache: &Path, stamp: Option<u64>) -> std::collections::HashMap<String, Record> {
    let mut m = std::collections::HashMap::new();
    let Ok(text) = std::fs::read_to_string(cache.join(LIST)) else { return m };
    let mut lines = text.lines();
    let head = lines.next().unwrap_or("");
    if !head.starts_with("jazz2-rs import list ") || stamp.is_some_and(|stamp| head != format!("jazz2-rs import list {stamp:016x}")) {
        return m;
    }
    for l in lines {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() != 4 {
            continue;
        }
        let list = |s: &str| if s.is_empty() { Vec::new() } else { s.split('|').map(str::to_string).collect() };
        m.insert(f[0].to_string(), Record { sig: f[1].to_string(), outputs: list(f[2]), tilesets: list(f[3]) });
    }
    m
}

fn save_list(cache: &Path, stamp: u64, m: &std::collections::HashMap<String, Record>) {
    let mut keys: Vec<&String> = m.keys().collect();
    keys.sort();
    let mut s = format!("jazz2-rs import list {stamp:016x}\n");
    for k in keys {
        let r = &m[k];
        s += &format!("{k}\t{}\t{}\t{}\n", r.sig, r.outputs.join("|"), r.tilesets.join("|"));
    }
    // unchanged: not written again (Windows, Dropbox: fewer chances to find it locked)
    if std::fs::read(cache.join(LIST)).is_ok_and(|o| o == s.as_bytes()) {
        return;
    }
    let _ = write_atomic(&cache.join(LIST), s.as_bytes());
}

/// Written beside the target first, then renamed over it: a cut-short write never leaves half a file
fn write_atomic(target: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut tmp = target.as_os_str().to_owned();
    tmp.push(".part");
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, data).map_err(|e| format!("{}: {e}", tmp.display()))?;
    // Windows: the rename fails while another program (Dropbox, a virus scanner) has the target open; tried
    // again for a second
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, target) {
            Ok(()) => return Ok(()),
            Err(_) if tries < 20 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(format!("{}: {e}", target.display()));
            }
        }
    }
}

fn sig_text(files: &[&Path]) -> String {
    files
        .iter()
        .map(|p| source_sig(p).map_or("-".to_string(), |(n, t)| format!("{n}:{t}")))
        .collect::<Vec<_>>()
        .join(",")
}

/// The tile sets the menu draws its background with (`TryLoadBackgroundPreset()`)
const MENU_TILESETS: [&str; 4] = ["xmas2", "easter99", "carrot1", "diam2"];

/// Brings `cache` in line with `source` (or converts everything, `recreate_all`); `log` gets a line per
/// file. Extended: `Cache/import.list` records, per Source file, its size and time and what was made of it,
/// with the converter's own version. A file is converted again when it changed in any way (older copies
/// too), when anything made of it is gone, or when the converter changed; a tile set when it is missing,
/// changed or its Source file changed. What was made of a Source file that is gone is removed (levels and
/// episodes; not tile sets). Every file is written whole or not at all, and the list last, so an
/// import cut short is finished the next time.
pub fn convert_levels(source: &Path, cache: &Path, recreate_all: bool, log: &mut dyn FnMut(&str)) -> Result<Summary, String> {
    let mut items: Vec<_> = std::fs::read_dir(source)
        .map_err(|e| format!("{}: {e}", source.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| !t.is_dir()).unwrap_or(false))
        .map(|e| e.path())
        .collect();
    items.sort();
    let episodes_dir = cache.join("Episodes");
    let tilesets_dir = cache.join("Tilesets");
    if recreate_all {
        let _ = std::fs::remove_dir_all(&episodes_dir);
        let _ = std::fs::remove_dir_all(&tilesets_dir);
    }
    std::fs::create_dir_all(&episodes_dir).map_err(|e| format!("{}: {e}", episodes_dir.display()))?;
    let has_xmas99 = find_ci(source, "xmas99.j2e").is_some_and(|p| p.is_file());

    let stamp = converter_stamp();
    let made = load_list(cache, None);
    let old = if recreate_all { Default::default() } else { load_list(cache, Some(stamp)) };
    let mut list: std::collections::HashMap<String, Record> = std::collections::HashMap::new();
    let up_to_date = |key: &str, sig: &str| -> Option<Record> {
        let r = old.get(key)?;
        (r.sig == sig && r.outputs.iter().all(|o| cache.join(o).is_file())).then(|| r.clone())
    };
    let rel = |p: &Path| p.strip_prefix(cache).unwrap_or(p).to_string_lossy().replace('\\', "/");

    let mut sum = Summary::default();
    for item in &items {
        let ext = ext_lower(item);
        let name = item.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let stem = item.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if ext == "j2e" || ext == "j2pe" {
            let sig = sig_text(&[item]);
            if let Some(r) = up_to_date(&name, &sig) {
                list.insert(name, r);
                continue;
            }
            let Some(mut ep) = episode::Episode::open(item) else { continue };
            if has_xmas99 && ep.name == "xmas98" {
                continue;
            }
            episode::prepare(&mut ep);
            let out = episodes_dir.join(episode::target_name(&ep.name));
            write_atomic(&out, &ep.convert())?;
            log(&format!("episode {}", out.display()));
            sum.episodes += 1;
            list.insert(name, Record { sig, outputs: vec![rel(&out)], tilesets: Vec::new() });
        } else if ext == "j2l" {
            if stem.contains("-MLLE-Data-") {
                continue;
            }
            // the level's script beside it is part of it
            let script = item.parent().and_then(|dir| find_ci(dir, &format!("{stem}.j2as"))).filter(|p| p.is_file());
            let sig = match &script {
                Some(s) => sig_text(&[item, s]),
                None => sig_text(&[item]),
            };
            if let Some(r) = up_to_date(&name, &sig) {
                list.insert(name, r);
                continue;
            }
            let Some(mut l) = level::Level::open(item) else {
                log(&format!("cannot read {}", item.display()));
                continue;
            };
            let out = episodes_dir.join(level_target(&l.level_name));
            write_atomic(&out, &l.convert())?;
            log(&format!("level {}", out.display()));
            sum.levels += 1;
            let mut outputs = vec![rel(&out)];
            if let Some(script) = &script {
                if let Ok(b) = std::fs::read(script) {
                    let t = out.with_extension("j2as");
                    write_atomic(&t, &b)?;
                    outputs.push(rel(&t));
                }
            }
            list.insert(name, Record { sig, outputs, tilesets: l.used_tilesets() });
        }
    }
    // the levels so far, with the tile sets as they were (should the rest not get done, they are not
    // converted again for nothing)
    let mut so_far = list.clone();
    so_far.extend(old.iter().filter(|(k, _)| k.ends_with(".j2t")).map(|(k, r)| (k.clone(), r.clone())));
    save_list(cache, stamp, &so_far);

    // the tile sets the levels and the menu need
    let mut needed: BTreeSet<String> = list.values().flat_map(|r| r.tilesets.iter().cloned()).collect();
    needed.extend(MENU_TILESETS.iter().map(|s| s.to_string()));
    for name in needed {
        let file = format!("{name}.j2t");
        let Some(src) = find_ci(source, &file).filter(|p| p.is_file()) else {
            if !MENU_TILESETS.contains(&name.as_str()) {
                log(&format!("tile set {file} not found"));
            }
            continue;
        };
        let key = file.to_ascii_lowercase();
        let sig = sig_text(&[&src]);
        if let Some(r) = up_to_date(&key, &sig) {
            list.insert(key, r);
            continue;
        }
        let out = tilesets_dir.join(&file);
        match tileset::Tileset::open(&src) {
            Some(t) => {
                write_atomic(&out, &t.convert())?;
                log(&format!("tile set {file}"));
                sum.tilesets += 1;
                list.insert(key, Record { sig, outputs: vec![rel(&out)], tilesets: Vec::new() });
            }
            None => log(&format!("cannot read tile set {}", src.display())),
        }
    }
    // what the last import made of Source files that are gone (or now go elsewhere): the levels and
    // episodes go too, so a removed or renamed level does not linger; tile sets stay (shared, harmless)
    let current: BTreeSet<&String> = list.values().flat_map(|r| r.outputs.iter()).collect();
    for o in made.values().flat_map(|r| r.outputs.iter()) {
        if o.starts_with("Episodes/") && !o.contains("..") && !current.contains(o) && cache.join(o).is_file() {
            let _ = std::fs::remove_file(cache.join(o));
            log(&format!("removed {o}"));
        }
    }
    save_list(cache, stamp, &list);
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
