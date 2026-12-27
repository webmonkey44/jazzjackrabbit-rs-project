//! Reading the game's content (`ContentResolver`): the converted levels and tile sets in `Cache/`.

pub mod dump;
pub mod episode;
pub mod import;
pub mod level;
pub mod metadata;
pub mod pak;
pub mod rabbit_anims;
pub mod stream;
pub mod sprite_palette;
pub mod tileset;

use std::path::{Path, PathBuf};

/// Where the game keeps its content: `Content/` (shipped) and `Cache/` (imported), searched in that order
#[derive(Clone, Debug)]
pub struct ContentPaths {
    pub content: PathBuf,
    pub cache: PathBuf,
}

/// `ContentResolver`'s file access: the mounted `.pak` archives (`RemountPaks()`: those in `Content/`,
/// then those in `Cache/`), then `Content/`, then `Cache/`
#[derive(Debug)]
pub struct ContentFiles {
    pub paths: ContentPaths,
    pub paks: Vec<pak::Pak>,
}

impl ContentFiles {
    pub fn new(paths: ContentPaths) -> Self {
        let mut paks = Vec::new();
        for dir in [&paths.content, &paths.cache] {
            let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
                .map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "pak")).collect())
                .unwrap_or_default();
            v.sort();
            paks.extend(v.iter().filter_map(|p| pak::Pak::open(p).ok()));
        }
        ContentFiles { paths, paks }
    }

    /// Whether `read()` would find the file
    pub fn has(&self, path: &str) -> bool {
        self.paks.iter().any(|p| path.strip_prefix(p.mount_point()).is_some_and(|rest| p.contains(rest)))
            || self.paths.content.join(path).is_file()
            || self.paths.cache.join(path).is_file()
    }

    /// `OpenContentFile()`, read whole; `path` uses `/`
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        for pak in &self.paks {
            if let Some(rest) = path.strip_prefix(pak.mount_point()) {
                if let Some(Ok(d)) = pak.read(rest) {
                    return Some(d);
                }
            }
        }
        let c = self.paths.content.join(path);
        if c.is_file() {
            if let Ok(d) = std::fs::read(&c) {
                return Some(d);
            }
        }
        std::fs::read(self.paths.cache.join(path)).ok()
    }
}

impl ContentPaths {
    /// The portable layout: `Content/` and `Cache/` in `dir`
    pub fn portable(dir: &Path) -> Self {
        ContentPaths { content: dir.join("Content"), cache: dir.join("Cache") }
    }

    /// `TryLoadLevel()`'s search: `Content/Episodes/<path>.j2l`, then `Cache/Episodes/<path>.j2l`
    pub fn level_file_exact(&self, path: &str) -> PathBuf {
        let rel = format!("{path}.j2l");
        let c = self.content.join("Episodes").join(&rel);
        if c.is_file() { c } else { self.cache.join("Episodes").join(rel) }
    }

    /// The level file as `LevelHandler::Initialize()` finds it: in its episode's folder, else in "unknown" (an
    /// episode whose levels lie there keeps its name, so its end and continue are saved)
    pub fn level_file(&self, path: &str) -> PathBuf {
        let exact = self.level_file_exact(path);
        if !exact.is_file() {
            if let Some((_, level)) = path.split_once('/').filter(|(ep, _)| *ep != "unknown") {
                let u = self.level_file_exact(&format!("unknown/{level}"));
                if u.is_file() {
                    return u;
                }
            }
        }
        exact
    }

    /// `RequestTileSet()`'s search
    pub fn tileset_file(&self, name: &str) -> PathBuf {
        let rel = format!("{name}.j2t");
        let c = self.content.join("Tilesets").join(&rel);
        if c.is_file() { c } else { self.cache.join("Tilesets").join(rel) }
    }

    pub fn load_level(&self, path: &str, difficulty: level::GameDifficulty) -> Result<level::Level, stream::ReadError> {
        let p = self.level_file(path);
        let data = std::fs::read(&p).map_err(|e| stream::ReadError(format!("{}: {e}", p.display())))?;
        level::read_level(&data, difficulty)
    }

    pub fn load_tileset(&self, name: &str) -> Result<tileset::TileSet, stream::ReadError> {
        let p = self.tileset_file(name);
        let data = std::fs::read(&p).map_err(|e| stream::ReadError(format!("{}: {e}", p.display())))?;
        let mut t = tileset::read_tileset(name, &data)?;
        t.file = p;
        Ok(t)
    }
}
