//! `EpisodeSelectSection`: the episodes of `Content/Episodes/` and `Cache/Episodes/` in their order, each with
//! its title logo and backdrop; locked until the one before it is completed; an episode with saved progress
//! continues, or restarts with Right then Fire.

use super::widgets::{List, Widget};
use super::{act, lerp_by_time, out_elastic, res, Ctx, Layer, NavRepeat, Rect, Req, Section, BACKGROUND_LAYER, FONT_LAYER, MAIN_LAYER};
use crate::canvas::{Align, Color, Image};
use crate::font::{Style, DEFAULT_COLOR, RANDOM_COLOR, TRANSPARENT_RANDOM_COLOR};
use crate::prefs::{EPISODE_CHEATS_USED, EPISODE_COMPLETED};
use jazz2_core::content::episode::{list_episodes, Episode, EpisodeImage};
use jazz2_core::content::level::GameDifficulty;
use jazz2_core::game::LevelInit;
use jazz2_core::actors::player::PlayerCarryOver;
use std::rc::Rc;
use crate::i18n::{tr, trf};

/// `RowHeight` (`ItemHeight * 4 / 5`)
const ROW_HEIGHT: f32 = 32.0;
const TOP_LINE: f32 = 31.0;
const BOTTOM_LINE: f32 = 42.0;
/// `UpscaleRenderPass::ReferenceViewHeight`
const REFERENCE_VIEW_HEIGHT: i32 = 405;

/// `EpisodeDataFlags`
mod flag {
    pub const IS_AVAILABLE: u8 = 0x01;
    pub const IS_COMPLETED: u8 = 0x02;
    pub const CAN_CONTINUE: u8 = 0x04;
    pub const CHEATS_USED: u8 = 0x08;
    pub const IS_MISSING: u8 = 0x10;
    pub const LEVELS_IN_UNKNOWN_DIRECTORY: u8 = 0x20;
    pub const REDIRECT_TO_CUSTOM_LEVELS: u8 = 0x40;
}

struct EpisodeData {
    desc: Episode,
    flags: u8,
    title: Option<Rc<Image>>,
    background: Option<Rc<Image>>,
}

fn to_image(i: &Option<EpisodeImage>) -> Option<Rc<Image>> {
    i.as_ref().map(|i| Image::new(i.width, i.height, i.pixels.clone()))
}

/// What the rows draw from
struct RowState {
    animation: f32,
    expanded: bool,
    expanded_animation: f32,
}

pub struct EpisodeSelectSection {
    episodes: Vec<EpisodeData>,
    list: List,
    st: RowState,
    transition_time: f32,
    transition_from: i32,
    transition_from_time: f32,
    should_start: bool,
    nav: NavRepeat,
    /// saved spots to drop (their episode's level order changed), on the first update
    stale: Vec<String>,
}

impl EpisodeSelectSection {
    pub fn new(ctx: &Ctx) -> EpisodeSelectSection {
        let paths = &ctx.loader.files.paths;
        // Extended: what changed in Source/ since the start is imported first
        if let Some(game) = paths.cache.parent() {
            if let Ok(Some(s)) = crate::converter::import(game, None, &mut |_| {}) {
                if s.levels + s.episodes + s.tilesets > 0 {
                    eprintln!("imported {} levels, {} episodes, {} tile sets from Source/ (changed since the start)", s.levels, s.episodes, s.tilesets);
                }
            }
        }
        let mut episodes: Vec<EpisodeData> = Vec::new();
        // Extended: a saved spot in an episode whose level order changed since it was last listed (an update)
        // is dropped, so the episode starts from its first level again (episode-order.txt beside the config)
        let order_file = ctx.prefs.path.with_file_name("episode-order.txt");
        let old_order: std::collections::HashMap<String, String> = std::fs::read_to_string(&order_file)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.split_once('\t').map(|(a, b)| (a.to_string(), b.to_string())))
            .collect();
        let mut new_order = old_order.clone();
        let mut stale = Vec::new();
        for mut desc in list_episodes(paths, true) {
            let mut flags = 0;
            if desc.first_level == ":custom-levels" {
                flags |= flag::REDIRECT_TO_CUSTOM_LEVELS | flag::IS_AVAILABLE;
                desc.display_name = tr("Play Custom Levels").into();
            } else if !paths.level_exists(&format!("{}/{}", desc.name, desc.first_level)) {
                if paths.level_exists(&format!("unknown/{}", desc.first_level)) {
                    flags |= flag::LEVELS_IN_UNKNOWN_DIRECTORY;
                } else {
                    flags |= flag::IS_MISSING;
                }
            }
            if flags & (flag::IS_MISSING | flag::REDIRECT_TO_CUSTOM_LEVELS) == 0 {
                if desc.previous_episode.is_empty() {
                    flags |= flag::IS_AVAILABLE;
                } else if ctx.prefs.episode_end(&desc.previous_episode).is_some_and(|e| e.flags & EPISODE_COMPLETED != 0) {
                    flags |= flag::IS_AVAILABLE;
                }
                if flags & flag::IS_AVAILABLE != 0 {
                    if let Some(end) = ctx.prefs.episode_end(&desc.name) {
                        if end.flags & EPISODE_COMPLETED != 0 {
                            flags |= flag::IS_COMPLETED;
                            if end.flags & EPISODE_CHEATS_USED != 0 {
                                flags |= flag::CHEATS_USED;
                            }
                        }
                    }
                    let chain = paths.level_chain(&desc.name, &desc.first_level);
                    let changed = old_order.get(&desc.name).is_some_and(|o| *o != chain);
                    new_order.insert(desc.name.clone(), chain);
                    if let Some(c) = ctx.prefs.episode_continue(&desc.name) {
                        // also drop a spot whose level is gone (no order recorded yet)
                        let (ep, name) = c.level_name.split_once('/').unwrap_or((&desc.name, &c.level_name));
                        let gone = !paths.level_exists(&format!("{ep}/{name}")) && !paths.level_exists(&format!("unknown/{name}"));
                        if changed || gone {
                            eprintln!("episode {}: its level order changed, the saved spot is dropped", desc.name);
                            stale.push(desc.name.clone());
                        } else {
                            flags |= flag::CAN_CONTINUE;
                        }
                    }
                }
            }
            let title = to_image(&desc.title_image);
            let background = to_image(&desc.background_image);
            episodes.push(EpisodeData { desc, flags, title, background });
        }
        if new_order != old_order {
            let mut keys: Vec<&String> = new_order.keys().collect();
            keys.sort();
            let text: String = keys.iter().map(|k| format!("{k}\t{}\n", new_order[*k])).collect();
            let _ = std::fs::write(&order_file, text);
        }
        let mut max_position = 0i32;
        for e in &episodes {
            let p = e.desc.position as i32;
            if max_position < p && p < u16::MAX as i32 - 2 {
                max_position = p;
            }
        }
        for e in &mut episodes {
            if e.desc.position == 0 {
                max_position += 1;
                e.desc.position = max_position as u16;
            }
        }
        episodes.sort_by_key(|e| e.desc.position);
        let mut list = List::scroll_view();
        list.content_padding = 6.0;
        for i in 0..episodes.len() {
            list.add(Widget::custom(i as u32, ROW_HEIGHT));
        }
        EpisodeSelectSection {
            episodes,
            list,
            st: RowState { animation: 0.0, expanded: false, expanded_animation: 0.0 },
            transition_time: 0.0,
            transition_from: -1,
            transition_from_time: 0.0,
            should_start: false,
            nav: NavRepeat::default(),
            stale,
        }
    }

    fn selected_row(&self) -> i32 {
        self.list.selected
    }

    /// (as the C++: the episode's name stays, the level is also looked for in "unknown", `level_file()`)
    fn level_path(e: &EpisodeData, level: &str) -> String {
        format!("{}/{}", e.desc.name, level)
    }

    fn execute(&mut self, ctx: &mut Ctx) {
        let row = self.selected_row();
        if row < 0 {
            return;
        }
        let e = &mut self.episodes[row as usize];
        if e.flags & flag::IS_MISSING != 0 || e.flags & flag::IS_AVAILABLE == 0 {
            return;
        }
        ctx.sfx("MenuSelect", 0.6);
        if e.flags & flag::REDIRECT_TO_CUSTOM_LEVELS != 0 {
            let s = super::custom_levels::CustomLevelSelectSection::new(ctx);
            ctx.switch_to(Box::new(s));
            return;
        }
        if e.flags & flag::CAN_CONTINUE != 0 {
            if self.st.expanded {
                // the saved progress is removed and the episode starts again
                ctx.prefs.remove_episode_continue(&e.desc.name);
                e.flags &= !flag::CAN_CONTINUE;
                self.st.expanded_animation = 0.0;
                self.st.expanded = false;
            } else {
                self.should_start = true;
                self.transition_time = 1.0;
                return;
            }
        }
        let level = Self::level_path(e, &e.desc.first_level);
        ctx.switch_to(Box::new(super::start_game::StartGameOptionsSection::new(level, e.desc.previous_episode.clone())));
    }

    /// `OnAfterTransition()`: continues the saved episode
    fn after_transition(&mut self, ctx: &mut Ctx) {
        let row = self.selected_row();
        if row < 0 {
            return;
        }
        let e = &self.episodes[row as usize];
        let Some(c) = ctx.prefs.episode_continue(&e.desc.name) else { return };
        let s = &c.state;
        let mut p = PlayerCarryOver::new_game((s.difficulty_and_player_type >> 4) & 0x0f);
        p.lives = s.lives;
        p.score = s.score;
        p.gems = s.gems;
        p.ammo = s.ammo;
        p.weapon_upgrades = s.weapon_upgrades;
        let init = LevelInit {
            level_name: Self::level_path(e, &c.level_name),
            last_exit_type: 0,
            players: vec![p],
            difficulty: difficulty_from(s.difficulty_and_player_type & 0x0f),
            is_reforged: ctx.prefs.has(crate::prefs::opt::ENABLE_REFORGED_GAMEPLAY),
            cheats_used: s.flags & EPISODE_CHEATS_USED != 0,
            elapsed_ms: s.elapsed_ms,
        };
        ctx.reqs.push(Req::ChangeLevel(init));
        self.should_start = false;
    }

    fn draw_backgrounds(&mut self, ctx: &mut Ctx) {
        let (vw, vh) = (ctx.view.0 as f32, ctx.view.1 as f32);
        let extra = (ctx.view.1 - REFERENCE_VIEW_HEIGHT).max(0) as f32;
        let e2 = (self.st.expanded_animation * 6.0).min(1.0);
        let e3 = e2 * e2 * (3.0 - 2.0 * e2);
        let (cx, cy) = (vw * 0.5, vh * 0.7);
        let row = self.selected_row();
        let size_of = |img: &Image| {
            let (mut w, mut h) = (img.w as f32, img.h as f32 + extra);
            if e3 > 0.0 {
                w += e3 * 100.0;
                h += e3 * 100.0;
            }
            (w, h)
        };
        let alpha = 0.4 - e3 * 0.1;
        let mut in_transition = false;
        if self.transition_from != -1 && self.transition_from != row {
            if let Some(img) = self.episodes[self.transition_from as usize].background.clone() {
                let (w, h) = size_of(&img);
                in_transition = true;
                ctx.draw_solid(cx, cy, BACKGROUND_LAYER - 10, Align::Center, (w + 2.0, h + 2.0), Color::rgba(1.0, 1.0, 1.0, 0.26), false);
                ctx.draw_image(&img, cx, cy, BACKGROUND_LAYER - 1, Align::Center, (w, h), Color::rgba(alpha, alpha, alpha, 1.0), false, false);
            }
        }
        if row >= 0 {
            if let Some(img) = self.episodes[row as usize].background.clone() {
                let (w, h) = size_of(&img);
                let (mut off, mut ta) = (0.0, 1.0);
                if !in_transition {
                    ctx.draw_solid(cx, cy, BACKGROUND_LAYER - 10, Align::Center, (w + 2.0, h + 2.0), Color::rgba(1.0, 1.0, 1.0, 0.26), false);
                } else {
                    off = 50.0 * self.transition_from_time;
                    ta = 1.0 - 0.5 * self.transition_from_time.abs();
                }
                ctx.draw_image(&img, cx, cy + off, BACKGROUND_LAYER, Align::Center, (w, h), Color::rgba(alpha, alpha, alpha, ta), false, false);
            }
        }
    }
}

fn difficulty_from(v: u8) -> GameDifficulty {
    match v {
        1 => GameDifficulty::Easy,
        3 => GameDifficulty::Hard,
        _ => GameDifficulty::Normal,
    }
}

fn with_alpha(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

/// `DrawEpisodeRow()`
fn draw_row(ctx: &mut Ctx, episodes: &[EpisodeData], st: &RowState, row: usize, bounds: Rect, selected: bool, char_offset: &mut i32) {
    let e = &episodes[row];
    let cx = ctx.view.0 as f32 * 0.5;
    let y = bounds.y + bounds.h * 0.5;
    let name = e.desc.display_name.as_str();
    let wobble = |s: f32| Style::new(s).wobble(0.7, 1.1, 1.1, 0.4).spacing(0.9);
    if e.flags & flag::IS_MISSING != 0 {
        let c = Color::rgba(0.51, 0.51, 0.51, 0.35);
        if selected {
            ctx.draw_string_glow(name, char_offset, cx, y, FONT_LAYER, Align::Center, c, Style::new(0.9));
        } else {
            ctx.draw_string_shadow(name, char_offset, cx, y, FONT_LAYER, Align::Center, c, Style::new(0.9));
        }
    } else if selected {
        let size = 0.5 + out_elastic(st.animation) * 0.6;
        if e.flags & flag::IS_AVAILABLE != 0 {
            let e2 = (st.expanded_animation * 6.0).min(1.0);
            let e3 = e2 * e2 * (3.0 - 2.0 * e2);
            if let Some(img) = &e.title {
                let s = size * (1.0 - e3 * 0.2);
                let (tw, th) = ((img.w / 2) as f32 * s, (img.h / 2) as f32 * s);
                ctx.draw_image(img, cx, y + 2.2, FONT_LAYER + 8, Align::Center, (tw * 1.02, th * 1.02), Color::rgba(0.0, 0.0, 0.0, 0.26 - e3 * 0.1), true, false);
                let a = 1.0 - e3 * 0.4;
                ctx.draw_image(img, cx, y, FONT_LAYER + 10, Align::Center, (tw, th), Color::rgba(a, a, a, 1.0), true, false);
            } else {
                let c = with_alpha(RANDOM_COLOR, 0.5 - e3 * 0.15);
                ctx.draw_string_glow(name, char_offset, cx, y, FONT_LAYER + 10, Align::Center, c, wobble(size));
            }
            if e.flags & flag::CAN_CONTINUE != 0 {
                let expand_x = cx + (name.len() + 3) as f32 * 2.8 * size + if ctx.view.0 >= 400 { 40.0 } else { 0.0 };
                let move_x = e3 * -12.0;
                let c = Color::rgba(0.5, 0.5, 0.5, 0.5 * (0.6 + st.animation).min(1.0));
                ctx.draw_string_shadow(">", char_offset, expand_x + move_x, y, FONT_LAYER + 20, Align::Right, c, Style::new(0.8).wobble(1.1, 1.1, 0.4, 0.4));
                if st.expanded {
                    let e4 = out_elastic(st.expanded_animation) * 0.8;
                    let text = tr("Restart episode");
                    let tw = ctx.measure(text, 0.8, 0.8).0;
                    let c = Color::rgba(0.62, 0.44, 0.34, 0.5 * (0.4 + e3).min(1.0));
                    ctx.draw_string_shadow(text, char_offset, expand_x + tw * 0.5 - 2.0, y, FONT_LAYER + 22, Align::Center, c, Style::new(e4).wobble(0.4, 0.6, 0.6, 0.6).spacing(0.8));
                }
            }
        } else {
            let prev = if e.desc.previous_episode.is_empty() {
                None
            } else {
                episodes.iter().find(|o| o.desc.name.eq_ignore_ascii_case(&e.desc.previous_episode))
            };
            ctx.draw_string_glow(name, char_offset, cx, y, FONT_LAYER + 10, Align::Center, TRANSPARENT_RANDOM_COLOR, wobble(size));
            let msg = match prev {
                Some(p) => trf("You must complete \"{}\" first!", &[p.desc.display_name.as_str()]),
                None => tr("Episode is locked!").to_string(),
            };
            let c = Color::rgba(0.66, 0.42, 0.32, (0.2 + 2.0 * st.animation).min(0.5));
            ctx.draw_string_shadow(&msg, char_offset, cx, y, FONT_LAYER + 20, Align::Center, c, wobble(0.7 * size));
        }
    } else {
        ctx.draw_string_shadow(name, char_offset, cx, y, FONT_LAYER, Align::Center, DEFAULT_COLOR, Style::new(0.9));
    }
    if e.flags & (flag::IS_COMPLETED | flag::IS_AVAILABLE) == flag::IS_COMPLETED | flag::IS_AVAILABLE {
        let size = if selected { 0.5 + out_elastic(st.animation) * 0.6 } else { 0.7 };
        let mut text_width = (name.len() + 3) as f32;
        if selected {
            let n = e.desc.name.as_str();
            if n.eq_ignore_ascii_case("prince") || n.eq_ignore_ascii_case("share") {
                text_width *= 0.8;
            } else if n.eq_ignore_ascii_case("flash") {
                text_width *= 1.5;
            }
        }
        let e2 = (st.expanded_animation * 6.0).min(1.0);
        let x = cx - text_width * 4.0 * if selected { size - e2 * 0.12 } else { 1.1 } + 10.0;
        let c = if e.flags & flag::CHEATS_USED != 0 { Color::BLACK } else { Color::WHITE };
        ctx.draw_element(res::EPISODE_COMPLETE, 0, x, y - 2.0, MAIN_LAYER + if selected { 20 } else { 10 }, Align::Right, c, size, size, false, false);
    }
}

impl Section for EpisodeSelectSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        for name in std::mem::take(&mut self.stale) {
            ctx.prefs.remove_episode_continue(&name);
        }
        if self.st.animation < 1.0 {
            self.st.animation = (self.st.animation + time_mult * 0.016).min(1.0);
        }
        self.list.update(time_mult);
        if self.st.expanded && self.st.expanded_animation < 1.0 {
            self.st.expanded_animation = (self.st.expanded_animation + time_mult * 0.016).min(1.0);
        }
        if self.transition_from != -1 {
            self.transition_from_time = lerp_by_time(self.transition_from_time, 0.0, 0.07, time_mult);
            if self.transition_from_time.abs() < 0.01 {
                self.transition_from = -1;
            }
        }
        let (up, down, sound) = self.nav.update(ctx, time_mult);
        if self.should_start {
            self.transition_time -= 0.025 * time_mult;
            if self.transition_time <= 0.0 {
                self.after_transition(ctx);
            }
            return;
        }
        if ctx.hit(act::MENU) {
            ctx.sfx("MenuSelect", 0.5);
            ctx.leave();
            return;
        }
        if self.episodes.is_empty() {
            return;
        }
        let row = self.selected_row();
        let n = self.episodes.len() as i32;
        if ctx.hit(act::FIRE) {
            self.execute(ctx);
        } else if ctx.hit(act::LEFT) {
            if self.st.expanded {
                ctx.sfx("MenuSelect", 0.5);
                self.st.expanded = false;
                self.st.expanded_animation = 0.0;
            }
        } else if ctx.hit(act::RIGHT) {
            if !self.st.expanded && row >= 0 && self.episodes[row as usize].flags & flag::CAN_CONTINUE != 0 {
                ctx.sfx("MenuSelect", 0.5);
                self.st.expanded = true;
            }
        } else if n > 1 && (up || down) {
            if sound {
                ctx.sfx("MenuSelect", 0.5);
            }
            self.st.animation = 0.0;
            self.transition_from = row;
            self.transition_from_time = if up { -1.0 } else { 1.0 };
            self.st.expanded = false;
            self.st.expanded_animation = 0.0;
            let new_row = if up {
                if row > 0 { row - 1 } else { n - 1 }
            } else if row < n - 1 {
                row + 1
            } else {
                0
            };
            self.list.set_selected(new_row, false);
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        match layer {
            Layer::Background => {
                let c = ctx.content;
                let cx = c.x + c.w * 0.5;
                let (top, bottom) = (c.y + TOP_LINE, c.y + c.h - BOTTOM_LINE);
                ctx.draw_menu_frame(cx, top, bottom);
                let mut co = 0;
                ctx.draw_menu_title(&mut co, tr("Play Story"), cx, top);
            }
            Layer::Clipped => {
                if self.episodes.is_empty() {
                    let mut co = 0;
                    let (x, y) = (ctx.view.0 as f32 * 0.5, ctx.view.1 as f32 * 0.55);
                    let st = Style::new(0.9).wobble(0.4, 0.6, 0.6, 0.8).spacing(0.88);
                    ctx.draw_string_shadow(tr("No episode found!"), &mut co, x, y, FONT_LAYER, Align::Center, Color::rgba(0.62, 0.44, 0.34, 0.5), st);
                    return;
                }
                self.draw_backgrounds(ctx);
                let Some(clip) = self.clip_rect(ctx.content) else { return };
                let mut co = 0;
                let Self { list, episodes, st, .. } = self;
                list.draw(ctx, clip, &mut co, &mut |ctx, w, b, co| draw_row(ctx, episodes, st, w.id as usize, b, w.selected, co));
            }
            Layer::Overlay => {
                if self.should_start {
                    ctx.canvas.draw_transition(999, self.transition_time);
                }
            }
        }
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(Rect { x: c.x, y: c.y + TOP_LINE - 1.0, w: c.w, h: c.h - TOP_LINE - BOTTOM_LINE + 2.0 })
    }

    fn wants_hold(&self) -> bool {
        self.should_start
    }
}
