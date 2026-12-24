//! `LanguageSelectSection`: English, then the `.mo` files of `Cache/Translations/` (marked ⁺) and
//! `Content/Translations/`, each language once. Choosing one loads it, saves it in the config and recreates the
//! menu (`ChangedPreferencesType::Language`); a file that doesn't load leaves the page.

use super::options::{clip_rect, ListSection};
use super::widgets::{Event, List, Widget};
use super::{Ctx, Layer, Rect, Req, Section};
use crate::i18n::{self, tr};
use std::path::PathBuf;

pub struct LanguageSelectSection {
    s: ListSection,
    /// by the item id: the file, `None` for English
    files: Vec<Option<PathBuf>>,
}

impl LanguageSelectSection {
    pub fn new(ctx: &Ctx) -> LanguageSelectSection {
        let mut list = List::scroll_view();
        let mut files = vec![None];
        list.add(Widget::item(0, "English \x0c[c:#707070]· en"));
        let current = ctx.prefs.language_id();
        let mut selected = 0;
        let mut found: Vec<String> = Vec::new();
        let paths = &ctx.loader.files.paths;
        for (dir, from_cache) in [(paths.cache.join("Translations"), true), (paths.content.join("Translations"), false)] {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            // (`fs::Directory` order: the file system's, sorted here so it's the same everywhere)
            let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
            entries.sort();
            for p in entries {
                if p.extension().and_then(|e| e.to_str()) != Some("mo") {
                    continue;
                }
                let Some(lang) = p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_lowercase()) else { continue };
                if lang.is_empty() || lang.len() >= 6 || found.contains(&lang) {
                    continue;
                }
                found.push(lang.clone());
                let name = i18n::language_name(&lang).unwrap_or("");
                let label = format!("{name} \x0c[c:#707070]· {lang}{}", if from_cache { "⁺" } else { "" });
                if lang == current {
                    selected = files.len() as i32;
                }
                list.add(Widget::item(files.len() as u32, &label));
                files.push(Some(p));
            }
        }
        list.set_selected(selected, true);
        LanguageSelectSection { s: ListSection::new(tr("Language"), list), files }
    }
}

impl Section for LanguageSelectSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        let Some(Event::Activate(id)) = self.s.update(ctx, time_mult) else { return };
        // `ApplyLanguage()`
        let ok = match self.files.get(id as usize) {
            Some(Some(p)) => {
                let ok = i18n::load(p);
                if ok {
                    let lang = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                    ctx.prefs.set_language(lang);
                }
                ok
            }
            Some(None) => {
                i18n::unload();
                ctx.prefs.set_language("");
                true
            }
            None => return,
        };
        if ok {
            ctx.reqs.push(Req::PrefsChanged);
            ctx.reqs.push(Req::Recreate);
        } else {
            ctx.leave();
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        self.s.draw(ctx, layer);
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(clip_rect(c))
    }
}
