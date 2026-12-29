//! Episode descriptions (`.j2e`, `ContentResolver::GetEpisodeByPath()`): the name shown in the menu, its order,
//! the first level, the episodes before and after it, and the title and backdrop images.

use super::metadata::read_image;
use super::ContentPaths;
use std::path::Path;

const SIGNATURE: u64 = 0x2095_A59F_F0BF_BBEF;
/// `ContentFileType::Episode`
const FILE_TYPE: u8 = super::import::file_type::EPISODE;

/// An RGBA image as stored (R in the low byte of each pixel)
#[derive(Clone, Debug)]
pub struct EpisodeImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

/// `Episode`
#[derive(Clone, Debug, Default)]
pub struct Episode {
    /// the file name without its extension
    pub name: String,
    pub display_name: String,
    pub position: u16,
    pub first_level: String,
    pub previous_episode: String,
    pub next_episode: String,
    pub title_image: Option<EpisodeImage>,
    pub background_image: Option<EpisodeImage>,
}

fn image(d: &[u8], p: &mut usize) -> Option<Option<EpisodeImage>> {
    let w = u16::from_le_bytes(d.get(*p..*p + 2)?.try_into().ok()?) as usize;
    let h = u16::from_le_bytes(d.get(*p + 2..*p + 4)?.try_into().ok()?) as usize;
    *p += 4;
    if w == 0 || h == 0 {
        return Some(None);
    }
    let px = read_image(d, p, w, h, 4).ok()?;
    let pixels = px.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    Some(Some(EpisodeImage { width: w, height: h, pixels }))
}

/// Reads an episode file; `None` if it isn't one
pub fn read_episode(name: &str, d: &[u8], with_images: bool) -> Option<Episode> {
    if d.len() < 16 || u64::from_le_bytes(d[0..8].try_into().ok()?) != SIGNATURE || d[8] != FILE_TYPE {
        return None;
    }
    // the flags (unused)
    let mut p = 11;
    let string = |p: &mut usize| -> Option<String> {
        let n = *d.get(*p)? as usize;
        let s = String::from_utf8_lossy(d.get(*p + 1..*p + 1 + n)?).into_owned();
        *p += 1 + n;
        Some(s)
    };
    let display_name = string(&mut p)?;
    let position = u16::from_le_bytes(d.get(p..p + 2)?.try_into().ok()?);
    p += 2;
    let first_level = string(&mut p)?;
    let previous_episode = string(&mut p)?;
    let next_episode = string(&mut p)?;
    let mut e = Episode { name: name.to_string(), display_name, position, first_level, previous_episode, next_episode, ..Default::default() };
    if with_images {
        // a damaged image leaves the episode without it, as a failed texture would
        if let Some(t) = image(d, &mut p) {
            e.title_image = t;
            e.background_image = image(d, &mut p).flatten();
        }
    }
    Some(e)
}

pub fn read_episode_file(path: &Path, with_images: bool) -> Option<Episode> {
    if !path.extension().is_some_and(|x| x == "j2e") {
        return None;
    }
    let name = path.file_stem()?.to_string_lossy().into_owned();
    read_episode(&name, &std::fs::read(path).ok()?, with_images)
}

/// The episodes in `Content/Episodes/` and then `Cache/Episodes/`, unsorted (`EpisodeSelectSection`'s search)
pub fn list_episodes(paths: &ContentPaths, with_images: bool) -> Vec<Episode> {
    let mut out = Vec::new();
    for dir in [&paths.content, &paths.cache] {
        let Ok(rd) = std::fs::read_dir(dir.join("Episodes")) else { continue };
        let mut files: Vec<_> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file()).collect();
        files.sort();
        out.extend(files.iter().filter_map(|f| read_episode_file(f, with_images)));
    }
    out
}

impl ContentPaths {
    /// Extended: an episode's levels in play order (`a>b>c`), following each level's next level from
    /// `first` (at most 100; a level that is missing ends it)
    pub fn level_chain(&self, episode: &str, first: &str) -> String {
        let mut out: Vec<String> = Vec::new();
        let mut cur = first.to_string();
        while out.len() < 100 && !cur.is_empty() && !cur.starts_with(':') && !out.contains(&cur) {
            let (ep, name) = match cur.split_once('/') {
                Some((e, n)) => (e.to_string(), n.to_string()),
                None => (episode.to_string(), cur.clone()),
            };
            let mut file = self.level_file_exact(&format!("{ep}/{name}"));
            if !file.is_file() {
                file = self.level_file_exact(&format!("unknown/{name}"));
            }
            out.push(cur.clone());
            let Ok(data) = std::fs::read(&file) else { break };
            match super::level::read_level_next(&data) {
                Ok(n) => cur = n,
                Err(_) => break,
            }
        }
        out.join(">")
    }

    /// `LevelExists()`
    pub fn level_exists(&self, path: &str) -> bool {
        self.level_file_exact(path).is_file()
    }
}

#[cfg(test)]
mod tests {
    /// The converted episodes of the dev game folder, when it's there
    #[test]
    fn dev_episodes() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/linux-dev");
        if !dir.is_dir() {
            return;
        }
        let eps = super::list_episodes(&super::ContentPaths::portable(&dir), true);
        for e in &eps {
            eprintln!(
                "{} {:?} pos {} first {} prev {:?} next {:?} title {:?} bg {:?}",
                e.name,
                e.display_name,
                e.position,
                e.first_level,
                e.previous_episode,
                e.next_episode,
                e.title_image.as_ref().map(|i| (i.width, i.height)),
                e.background_image.as_ref().map(|i| (i.width, i.height))
            );
        }
        assert!(eps.iter().any(|e| e.name == "prince" && e.title_image.is_some()));
    }

    /// The dev folder's JJ1 boss rush, followed level by level
    #[test]
    fn dev_level_chain() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/linux-dev");
        let paths = super::ContentPaths::portable(&dir);
        if !paths.level_exists("unknown/jj1bossw18l0") {
            return;
        }
        let c = paths.level_chain("jj1bossrush", "jj1bossw18l0");
        eprintln!("{c}");
        assert!(c.starts_with("jj1bossw18l0>jj1bossw19l0>"));
        assert_eq!(c.split('>').count(), 12); // the 12 bosses
    }
}
