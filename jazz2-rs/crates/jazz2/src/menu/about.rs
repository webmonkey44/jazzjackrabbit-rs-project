//! `AboutSection`: the credits as an auto-scrolling formatted text block (Up / Down scroll by hand, Fire on the
//! header opens the website, Menu leaves). The footer lists what this Rust build is made of instead of the C++
//! build's libraries; the translators come from `Content/Translations` and `Cache/Translations` as in the C++.

use super::{act, res, Ctx, Layer, Rect, Section, FONT_LAYER, MAIN_LAYER};
use crate::canvas::{Align, Color};
use crate::text_block::TextBlock;
use std::path::Path;
use crate::i18n::tr;

const TOP_LINE: f32 = 2.0;
const BOTTOM_LINE: f32 = 42.0;
const AUTO_SCROLL_RATE: f32 = 0.4;
const MAX_SCROLL_RATE: f32 = 8.0;
const WEBSITE: &str = "https://de4th.dev/jazz2/";

const HEADER: &str = "Reimplementation of the game \x0c[c:#9e7056]Jazz Jackrabbit 2\x0c[/c] released in 1998. Supports various versions of the game (Shareware Demo, Holiday Hare '98, The Secret Files and Christmas Chronicles). Also, it partially supports some features of JJ2+ extension.";

const CONTRIBUTORS: &str = "\x0c[c:#707070]\x0c[w:80]JJ\x0c[h:86]2\x0c[/h]\x0c[/w]⁺\x0c[w:50] \x0c[/w]Team\x0c[/c]\n\x0c[c:#707070]arkamar\x0c[/c]  \x0c[h:86](Gentoo maintainer)\x0c[/h]\n\x0c[c:#707070]Bioxxdevil\x0c[/c]\n\x0c[c:#707070]Chewi\x0c[/c]  \x0c[h:86](Gentoo maintainer)\x0c[/h]\n\x0c[c:#707070]JWP\x0c[/c]  \x0c[h:86](xtradeb maintainer)\x0c[/h]\n\x0c[c:#707070]Kreeblah\x0c[/c]  \x0c[h:86](Homebrew maintainer)\x0c[/h]\n\x0c[c:#707070]Mwyann\x0c[/c]\n\x0c[c:#707070]nat\x0c[/c]  \x0c[h:86](NixOS maintainer)\x0c[/h]\n\x0c[c:#707070]roox\x0c[/c]  \x0c[h:86](OpenSUSE maintainer)\x0c[/h]\n\x0c[c:#707070]Schroedingers Cat\x0c[/c]\n\x0c[c:#707070]tunip3\x0c[/c]\n\x0c[c:#707070]x_Dub_CZ\x0c[/c]\n\x0c[c:#707070]Xandu\x0c[/c]\n\n\n";

/// The build information (`ADDITIONAL_INFO`), for this port
const BUILD_INFO: &str = "\nSoftware renderer\nSDL2 \x0c[c:#707070]· \x0c[h:80]https://www.libsdl.org/\x0c[/h]\x0c[/c]\nSDL audio (software mixer)\nlibopenmpt \x0c[h:80](playback engine ported to Rust)\x0c[/h] \x0c[c:#707070]· \x0c[h:80]https://lib.openmpt.org/libopenmpt/\x0c[/h]\x0c[/c]\nminiz_oxide \x0c[c:#707070]· \x0c[h:80]https://github.com/Frommi/miniz_oxide\x0c[/h]\x0c[/c]\nserde_json \x0c[c:#707070]· \x0c[h:80]https://github.com/serde-rs/json\x0c[/h]\x0c[/c]";

/// `GetTranslationDescription()` of a `.mo` file (not empty)
fn translation_description(data: &[u8]) -> Option<String> {
    let c = crate::i18n::Catalog::parse(data)?;
    let d = c.description()?;
    (!d.is_empty()).then(|| d.to_string())
}

/// `AddTranslator()` for every `.mo` file in the directory
fn add_translators(dir: &Path, out: &mut String) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    for p in files {
        if p.extension().and_then(|e| e.to_str()) != Some("mo") {
            continue;
        }
        let Some(lang) = p.file_stem().and_then(|s| s.to_str()) else { continue };
        if lang.is_empty() || lang.len() >= 6 {
            continue;
        }
        let Some(desc) = std::fs::read(&p).ok().and_then(|d| translation_description(&d)) else { continue };
        match crate::i18n::language_name(lang) {
            Some(n) => out.push_str(&format!("\x0c[c:#707070]{}\x0c[/c]  \x0c[h:86]({})\x0c[/h]\n", desc, n)),
            None => out.push_str(&format!("\x0c[c:#707070]{}\x0c[/c]\n", desc)),
        }
    }
}

/// `Application::OpenUrl()`
fn open_url(url: &str) -> bool {
    #[cfg(windows)]
    let r = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(not(windows))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    r.is_ok()
}

pub struct AboutSection {
    text: TextBlock,
    header: TextBlock,
    max_scroll: f32,
    scroll: f32,
    rate: f32,
    auto_scroll: bool,
    rewind: bool,
}

impl AboutSection {
    pub fn new(ctx: &Ctx) -> AboutSection {
        let paths = &ctx.loader.files.paths;
        let mut s = format!(
            "{}\n{}\n\x0c[w:80]\x0c[c:#707070]{}\x0c[/c]\x0c[/w]\n\n\n\
             \x0c[h:125]\x0c[j]{}\x0c[/j]\x0c[/h]\n\x0c[c:#d0705d]Dan R.\x0c[/c]\n\n\n\
             \x0c[h:125]\x0c[j]{}\x0c[/j]\x0c[/h]\n{}\
             \x0c[h:125]\x0c[j]{}\x0c[/j]\x0c[/h]\n",
            tr(HEADER), tr("For more information, visit the official website:"), WEBSITE, tr("Developers"), tr("Contributors"), CONTRIBUTORS, tr("Translators")
        );
        add_translators(&paths.content.join("Translations"), &mut s);
        add_translators(&paths.cache.join("Translations"), &mut s);
        s.push_str("\n\n");
        s.push_str(tr("This project uses modified \x0c[c:#9e7056]nCine\x0c[/c] game engine and following libraries:"));
        s.push_str(BUILD_INFO);

        let mut text = TextBlock::new();
        let mut header = TextBlock::new();
        for (b, t) in [(&mut text, s.as_str()), (&mut header, tr(HEADER))] {
            b.set_align(0);
            b.set_scale(0.8);
            b.set_multiline(true);
            b.set_wrapping(true);
            b.set_text(t);
        }
        AboutSection { text, header, max_scroll: 0.0, scroll: 0.0, rate: 0.0, auto_scroll: true, rewind: false }
    }
}

impl Section for AboutSection {
    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(Rect { x: c.x, y: c.y + TOP_LINE - 1.0, w: c.w, h: c.h - TOP_LINE - BOTTOM_LINE + 2.0 })
    }

    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if ctx.hit(act::FIRE) {
            // Approximation of scroll offsets, needs to be changed when header is changed
            if self.scroll > 40.0 && self.scroll < 400.0 && open_url(WEBSITE) {
                ctx.sfx("MenuSelect", 0.5);
            }
        } else if ctx.hit(act::MENU) {
            ctx.sfx("MenuSelect", 0.5);
            ctx.leave();
            return;
        } else if ctx.pressed(act::UP) || ctx.pressed(act::DOWN) {
            if self.rate < MAX_SCROLL_RATE {
                self.rate += 0.16 * time_mult;
            }
            if ctx.pressed(act::UP) {
                self.scroll -= self.rate * time_mult;
            } else {
                self.scroll += self.rate * time_mult;
            }
            self.auto_scroll = false;
        } else {
            self.rate = 0.0;
            if self.auto_scroll {
                self.scroll += if self.rewind { AUTO_SCROLL_RATE * -40.0 } else { AUTO_SCROLL_RATE } * time_mult;
            }
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        let c = ctx.content;
        let cx = c.x + c.w * 0.5;
        let top = c.y + TOP_LINE;
        let bottom = c.y + c.h - BOTTOM_LINE;
        match layer {
            Layer::Background => ctx.draw_menu_frame(cx, top, bottom),
            Layer::Clipped => {
                let Some(font) = ctx.res.small.as_ref() else { return };
                let view_h = bottom - top;
                let text_h = self.text.cached_height();
                self.max_scroll = text_h + view_h;
                if self.auto_scroll && self.rewind && self.scroll < view_h - 16.0 {
                    self.scroll = view_h - 16.0;
                    self.auto_scroll = false;
                } else if self.scroll < 0.0 || text_h <= 0.0 {
                    self.scroll = 0.0;
                } else if self.scroll > self.max_scroll {
                    self.scroll = self.max_scroll;
                    if self.auto_scroll {
                        self.rewind = true;
                    }
                }

                let compact = ctx.view.1 < 300;
                let padding = if compact { 24.0 } else if c.w > 450.0 { 60.0 } else { 20.0 };
                let scale = if compact { 0.7 } else { 0.8 };
                self.text.set_scale(scale);
                self.header.set_scale(scale);

                let header_h = self.header.measure(font, c.w - padding * 2.0).1;
                ctx.draw_element(
                    res::MENU_GLOW,
                    0,
                    cx,
                    top + view_h + header_h + 14.0 + 2.0 - self.scroll.round(),
                    MAIN_LAYER,
                    Align::Center,
                    Color::rgba(1.0, 1.0, 1.0, 0.4),
                    10.0,
                    5.0,
                    true,
                    true,
                );

                let mut char_offset = 0;
                let bounds = (c.x + padding, top + view_h - self.scroll.round(), c.w - padding * 2.0, 1_000_000.0);
                self.text.draw(ctx.canvas, font, bounds, FONT_LAYER, &mut char_offset, 0.7, 1.0, 1.0, 0.4);

                let shade = Color::rgba(0.0, 0.0, 0.0, 0.3);
                if self.scroll > view_h - 6.0 {
                    ctx.draw_element(res::MENU_GLOW, 0, cx, top, 900, Align::Center, shade, 30.0, 5.0, false, false);
                }
                if self.scroll < self.max_scroll - view_h {
                    ctx.draw_element(res::MENU_GLOW, 0, cx, bottom, 900, Align::Center, shade, 30.0, 5.0, false, false);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mo_reader() {
        // a little-endian catalogue with only the header entry
        let hdr = b"Language-Team: Someone <a@b>\nX: y\n";
        let mut d = Vec::new();
        for v in [0x9504_12deu32, 0, 1, 28, 36, 0, 0] {
            d.extend_from_slice(&v.to_le_bytes());
        }
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&44u32.to_le_bytes());
        d.extend_from_slice(&(hdr.len() as u32).to_le_bytes());
        d.extend_from_slice(&45u32.to_le_bytes());
        d.push(0);
        d.extend_from_slice(hdr);
        assert_eq!(translation_description(&d).as_deref(), Some("Someone <a@b>"));
    }
}
