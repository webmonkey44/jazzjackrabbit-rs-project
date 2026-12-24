//! `CustomLevelSelectSection`: the levels of `Episodes/unknown/` (in `Content/`, then `Cache/`), sorted by file
//! name, with their display names; the chosen one goes to the start options as `unknown/NAME`. Hidden levels
//! and multiplayer levels are left out (the port has no `/cheats-unlock` and no multiplayer).

use super::{act, out_elastic, res, Ctx, Layer, Rect, Section, FONT_LAYER, MAIN_LAYER};
use crate::canvas::{Align, Color};
use crate::font::{Style, DEFAULT_COLOR, RANDOM_COLOR};
use jazz2_core::content::level::{level_flags, read_level_header};
use std::path::Path;
use crate::i18n::tr;

const ITEM_HEIGHT: f32 = 20.0;
const TOP_LINE: f32 = 31.0;
const BOTTOM_LINE: f32 = 42.0;

struct Item {
    level_name: String,
    display_name: String,
    y: f32,
}

pub struct CustomLevelSelectSection {
    items: Vec<Item>,
    selected: usize,
    animation: f32,
    y: f32,
    height: f32,
    pressed_count: i32,
    noise_cooldown: f32,
}

/// `AddLevel()` for each `.j2l` of the directory
fn add_levels(dir: &Path, items: &mut Vec<Item>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_file() || p.extension().and_then(|x| x.to_str()) != Some("j2l") {
            continue;
        }
        let Ok(data) = std::fs::read(&p) else { continue };
        let Ok((flags, name)) = read_level_header(&data) else {
            eprintln!("level \"{}\" has invalid signature", p.display());
            continue;
        };
        if flags & (level_flags::IS_HIDDEN | level_flags::IS_MULTIPLAYER_LEVEL) != 0 {
            continue;
        }
        let level_name = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        items.push(Item { level_name, display_name: name, y: 0.0 });
    }
}

impl CustomLevelSelectSection {
    pub fn new(ctx: &Ctx) -> CustomLevelSelectSection {
        let paths = &ctx.loader.files.paths;
        let mut items = Vec::new();
        add_levels(&paths.content.join("Episodes").join("unknown"), &mut items);
        add_levels(&paths.cache.join("Episodes").join("unknown"), &mut items);
        items.sort_by(|a, b| a.level_name.cmp(&b.level_name));
        CustomLevelSelectSection { items, selected: 0, animation: 0.0, y: 0.0, height: 0.0, pressed_count: 0, noise_cooldown: 0.0 }
    }

    /// `EnsureVisibleSelected()`
    fn ensure_visible(&mut self, ctx: &Ctx, offset: f32) {
        let c = ctx.content;
        let top = c.y + TOP_LINE;
        let bottom = c.y + c.h - BOTTOM_LINE;
        let y = (self.items[self.selected].y + offset) as i32 as f32;
        if y < top + ITEM_HEIGHT * 0.5 {
            self.y += top + ITEM_HEIGHT * 0.5 - y;
        } else if y > bottom - ITEM_HEIGHT * 0.5 {
            self.y += bottom - ITEM_HEIGHT * 0.5 - y;
        }
    }

    /// `ExecuteSelected()`
    fn execute(&mut self, ctx: &mut Ctx) {
        let Some(item) = self.items.get(self.selected) else { return };
        ctx.sfx("MenuSelect", 0.6);
        let level = format!("unknown/{}", item.level_name);
        ctx.switch_to(Box::new(super::start_game::StartGameOptionsSection::new(level, String::new())));
    }

    fn step(&mut self, ctx: &mut Ctx, dir: i32, key: u32) {
        if self.animation >= 1.0 - (self.pressed_count as f32 * 0.096) || ctx.hit(key) {
            if self.noise_cooldown <= 0.0 {
                self.noise_cooldown = 10.0;
                ctx.sfx("MenuSelect", 0.5);
            }
            self.animation = 0.0;
            let n = self.items.len();
            let offset = if dir < 0 {
                if self.selected > 0 {
                    self.selected -= 1;
                    -ITEM_HEIGHT / 2.0
                } else {
                    self.selected = n - 1;
                    0.0
                }
            } else if self.selected < n - 1 {
                self.selected += 1;
                ITEM_HEIGHT / 2.0
            } else {
                self.selected = 0;
                0.0
            };
            self.ensure_visible(ctx, offset);
            self.pressed_count = (self.pressed_count + 6).min(10);
        }
    }
}

impl Section for CustomLevelSelectSection {
    fn on_show(&mut self, _ctx: &mut Ctx) {
        self.animation = 0.0;
    }

    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.animation < 1.0 {
            self.animation = (self.animation + time_mult * 0.016).min(1.0);
        }
        if self.noise_cooldown > 0.0 {
            self.noise_cooldown -= time_mult;
        }
        if ctx.hit(act::MENU) {
            ctx.sfx("MenuSelect", 0.5);
            ctx.leave();
        } else if !self.items.is_empty() {
            if ctx.hit(act::FIRE) {
                self.execute(ctx);
            } else if self.items.len() > 1 {
                if ctx.pressed(act::UP) {
                    self.step(ctx, -1, act::UP);
                } else if ctx.pressed(act::DOWN) {
                    self.step(ctx, 1, act::DOWN);
                } else {
                    self.pressed_count = 0;
                }
            }
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        let c = ctx.content;
        let cx = c.x + c.w * 0.5;
        let top = c.y + TOP_LINE;
        let bottom = c.y + c.h - BOTTOM_LINE;
        let mut co = 0;
        match layer {
            Layer::Background => {
                ctx.draw_menu_frame(cx, top, bottom);
                ctx.draw_menu_title(&mut co, tr("Play Custom Levels"), cx, top);
            }
            Layer::Clipped => {
                if self.items.is_empty() {
                    let st = Style::full(0.9, 0.4, 0.6, 0.6, 0.8, 0.88, 1.0);
                    ctx.draw_string_shadow(tr("No custom level found!"), &mut co, cx, c.y + c.h * 0.33, FONT_LAYER, Align::Center, Color::rgba(0.62, 0.44, 0.34, 0.5), st);
                    return;
                }
                let available = bottom - top;
                const SPACING: f32 = 20.0;
                self.y = if available < self.height { self.y.clamp(available - self.height, 0.0) } else { 0.0 };
                let mut y = top + 12.0 + self.y;
                let column1 = c.x + if c.w >= 460.0 { c.w * 0.25 } else { 20.0 };
                let column2 = c.x + if c.w >= 460.0 { c.w * 0.52 } else { c.w * 0.44 };
                for i in 0..self.items.len() {
                    self.items[i].y = y;
                    if y > top - ITEM_HEIGHT && y < bottom + ITEM_HEIGHT {
                        let it = &self.items[i];
                        if self.selected == i {
                            let easing = out_elastic(self.animation);
                            let size = 0.7 + easing * 0.12;
                            let xm = it.display_name.len() as f32 * 0.25;
                            let x = column1 + xm - easing * xm;
                            ctx.draw_element(res::MENU_GLOW, 0, cx, y, MAIN_LAYER - 200, Align::Center, Color::rgba(1.0, 1.0, 1.0, 0.2), 26.0, 3.0, true, true);
                            let st = Style::full(size, 0.7, 1.1, 1.1, 0.4, 0.9, 1.0);
                            ctx.draw_string_shadow(&it.level_name, &mut co, x, y, FONT_LAYER + 10, Align::Left, RANDOM_COLOR, st);
                        } else {
                            ctx.draw_string_shadow(&it.level_name, &mut co, column1, y, FONT_LAYER, Align::Left, DEFAULT_COLOR, Style::new(0.7));
                        }
                        ctx.draw_string_shadow(&it.display_name, &mut co, column2, y, FONT_LAYER + 8, Align::Left, DEFAULT_COLOR, Style::new(0.7));
                    }
                    y += SPACING;
                }
                self.height = y - (top + self.y);
                let shade = Color::rgba(0.0, 0.0, 0.0, 0.3);
                // (the C++ compares the first row with the top line without the content's offset)
                if self.items[0].y < TOP_LINE + ITEM_HEIGHT / 2.0 {
                    ctx.draw_element(res::MENU_GLOW, 0, cx, top, 900, Align::Center, shade, 30.0, 5.0, false, false);
                }
                if self.items[self.items.len() - 1].y > bottom - ITEM_HEIGHT / 2.0 {
                    ctx.draw_element(res::MENU_GLOW, 0, cx, bottom, 900, Align::Center, shade, 30.0, 5.0, false, false);
                }
            }
            Layer::Overlay => {}
        }
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(Rect { x: c.x, y: c.y + TOP_LINE - 1.0, w: c.w, h: c.h - TOP_LINE - BOTTOM_LINE + 2.0 })
    }
}
