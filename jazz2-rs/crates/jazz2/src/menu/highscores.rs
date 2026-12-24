//! `HighscoresSection`: the three highscore tables (base game, shareware demo, The Secret Files), kept in
//! `Highscores.list` next to the config, and the name entry when a finished run gets a place in one. No
//! on-screen keyboard (the desktop builds have none) and no Discord user id.

use super::widgets::{List, Widget};
use super::{act, res, Ctx, Layer, NavRepeat, Rect, Section, FONT_LAYER, MAIN_LAYER};
use crate::canvas::{Align, Color};
use crate::controls::{self, K_BACKSPACE, K_DELETE, K_ESCAPE, K_LEFT, K_RETURN, K_RIGHT};
use crate::font::{Style, DEFAULT_COLOR};
use crate::i18n::{tr, trf};
use jazz2_core::actors::player::PlayerCarryOver;
use std::path::PathBuf;

const TOP_LINE: f32 = 31.0;
const BOTTOM_LINE: f32 = 42.0;
const MAX_ITEMS: usize = 10;
const MAX_PLAYER_NAME_LENGTH: usize = 24;
const FILE_NAME: &str = "Highscores.list";
const FILE_VERSION: u16 = 1;
/// `ContentFileType::Highscores`
const FILE_TYPE: u8 = 7;
const SIGNATURE: u64 = 0x2095_A59F_F0BF_BBEF;
/// `ItemHeight * 5 / 8`
const ROW_HEIGHT: f32 = 25.0;

/// `SeriesName`
const SERIES_BASE_GAME: usize = 0;
const SERIES_SHAREWARE_DEMO: usize = 1;
const SERIES_THE_SECRET_FILES: usize = 2;
const SERIES_COUNT: usize = 3;

/// `HighscoreFlags`
const FLAG_IS_DEFAULT: u32 = 0x01;
const FLAG_IS_REFORGED: u32 = 0x02;
const FLAG_CHEATS_USED: u32 = 0x04;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub player_id: u64,
    pub flags: u32,
    pub ty: u8,
    /// `GameDifficulty` (1 easy, 2 normal, 3 hard)
    pub difficulty: u8,
    pub lives: i32,
    pub score: i32,
    pub gems: [i32; 4],
    /// Unix milliseconds
    pub created: i64,
    pub elapsed_ms: u64,
}

/// A finished run for the table (`HighscoresSection(seriesIndex, ...)`)
pub struct NewEntry {
    pub series: usize,
    pub difficulty: u8,
    pub is_reforged: bool,
    pub cheats_used: bool,
    pub elapsed_ms: u64,
    pub player: PlayerCarryOver,
}

/// `TryGetSeriesIndex()`: the table of an episode's finished run (the base game counts only from its last
/// episode, or from a game over)
pub fn series_index(episode: &str, player_died: bool) -> Option<usize> {
    let is = |n: &str| episode.eq_ignore_ascii_case(n);
    if is("monk") || (player_died && (is("prince") || is("rescue") || is("flash"))) {
        Some(SERIES_BASE_GAME)
    } else if is("share") {
        Some(SERIES_SHAREWARE_DEMO)
    } else if is("secretf") {
        Some(SERIES_THE_SECRET_FILES)
    } else {
        None
    }
}

fn default_item(name: &str, ty: u8, lives: i32, score: i32, gems: [i32; 4]) -> Item {
    Item { name: name.into(), player_id: u64::MAX, flags: FLAG_IS_DEFAULT, ty, difficulty: 2, lives, score, gems, created: 0, elapsed_ms: 0 }
}

/// `FillDefaultsIfEmpty()`
fn fill_defaults_if_empty(series: &mut [Vec<Item>; SERIES_COUNT]) {
    const J: u8 = 1;
    const S: u8 = 2;
    const L: u8 = 3;
    let tables: [&[(&str, u8, i32, i32, [i32; 4])]; SERIES_COUNT] = [
        &[
            ("Dan", J, 16, 600000, [400, 40, 10, 0]),
            ("Tina", J, 12, 500000, [300, 35, 8, 0]),
            ("Paul", S, 10, 400000, [260, 30, 8, 0]),
            ("Monica", L, 4, 300000, [200, 25, 6, 0]),
            ("Eve", J, 1, 200000, [120, 20, 5, 0]),
            ("William", S, 1, 100000, [80, 16, 5, 0]),
            ("Scarlett", L, 1, 50000, [40, 10, 4, 0]),
            ("Thomas", L, 1, 40000, [20, 8, 4, 0]),
            ("James", S, 1, 30000, [12, 4, 2, 0]),
            ("Oliver", L, 1, 14000, [6, 2, 0, 0]),
        ],
        &[
            ("Monica", S, 4, 50000, [50, 1, 1, 0]),
            ("Dan", J, 4, 45000, [45, 1, 1, 0]),
            ("Eve", S, 3, 40000, [40, 1, 1, 0]),
            ("Paul", J, 2, 35000, [35, 1, 1, 0]),
            ("Tina", S, 1, 30000, [30, 1, 0, 0]),
            ("Scarlett", S, 1, 25000, [25, 1, 0, 0]),
            ("Matthew", L, 1, 20000, [20, 1, 0, 0]),
            ("Andrew", L, 1, 15000, [12, 1, 0, 0]),
            ("Violet", J, 1, 10000, [6, 0, 0, 0]),
            ("Patrick", S, 1, 5000, [2, 0, 0, 0]),
        ],
        &[
            ("Dan", S, 10, 400000, [350, 80, 15, 1]),
            ("Tina", L, 6, 350000, [300, 50, 15, 0]),
            ("Eve", J, 4, 300000, [240, 40, 12, 0]),
            ("Monica", J, 2, 250000, [180, 35, 10, 0]),
            ("Paul", L, 1, 200000, [140, 30, 8, 0]),
            ("Christopher", S, 1, 150000, [100, 25, 6, 0]),
            ("Andrew", J, 1, 100000, [60, 18, 4, 0]),
            ("Victoria", L, 1, 50000, [30, 12, 2, 0]),
            ("Thomas", S, 1, 25000, [16, 6, 0, 0]),
            ("Alexander", J, 1, 10000, [8, 2, 0, 0]),
        ],
    ];
    for (items, table) in series.iter_mut().zip(tables) {
        if items.is_empty() {
            items.extend(table.iter().map(|&(n, ty, lives, score, gems)| default_item(n, ty, lives, score, gems)));
        }
    }
}

// The `Stream` variable-length integers (7 bits a byte; the signed ones zigzag)

fn put_var(o: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        o.push((v as u8) | 0x80);
        v >>= 7;
    }
    o.push(v as u8);
}

fn put_var_i32(o: &mut Vec<u8>, v: i32) {
    put_var(o, ((v << 1) ^ (v >> 31)) as u32 as u64);
}

fn put_var_i64(o: &mut Vec<u8>, v: i64) {
    put_var(o, ((v << 1) ^ (v >> 63)) as u64);
}

struct Rd<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Rd<'_> {
    fn u8(&mut self) -> Option<u8> {
        let b = *self.d.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    /// `ReadVariableUint32/64()` (`bits`: the width; the bits past it are dropped)
    fn var(&mut self, bits: u32) -> Option<u64> {
        let (mut result, mut shift) = (0u64, 0u32);
        loop {
            let b = self.u8()?;
            if shift < bits {
                result |= ((b & 0x7f) as u64) << shift;
            }
            shift += 7;
            if b & 0x80 == 0 {
                break;
            }
        }
        Some(if bits < 64 { result & ((1u64 << bits) - 1) } else { result })
    }

    fn var_i32(&mut self) -> Option<i32> {
        let n = self.var(32)? as u32;
        Some((n >> 1) as i32 ^ -((n & 1) as i32))
    }

    fn var_i64(&mut self) -> Option<i64> {
        let n = self.var(64)?;
        Some((n >> 1) as i64 ^ -((n & 1) as i64))
    }
}

/// `DeserializeFromFile()`: what the file holds (a damaged end keeps the items before it)
pub fn read_file(data: &[u8]) -> [Vec<Item>; SERIES_COUNT] {
    let mut series: [Vec<Item>; SERIES_COUNT] = Default::default();
    if data.len() < 11 {
        return series;
    }
    let signature = u64::from_le_bytes(data[0..8].try_into().unwrap());
    let version = u16::from_le_bytes([data[9], data[10]]);
    if signature != SIGNATURE || data[8] != FILE_TYPE || version > FILE_VERSION {
        return series;
    }
    let Ok(body) = miniz_oxide::inflate::decompress_to_vec(&data[11..]) else { return series };
    let mut r = Rd { d: &body, pos: 0 };
    let mut read = || -> Option<()> {
        let count = (r.var(32)? as usize).min(SERIES_COUNT);
        for items in series.iter_mut().take(count) {
            let n = r.var(32)?;
            for _ in 0..n {
                let len = r.u8()? as usize;
                let name = String::from_utf8_lossy(r.d.get(r.pos..r.pos + len)?).into_owned();
                r.pos += len;
                let item = Item {
                    name,
                    player_id: r.var(64)?,
                    flags: r.var(32)? as u32,
                    ty: r.u8()?,
                    difficulty: r.u8()?,
                    lives: r.var_i32()?,
                    score: r.var_i32()?,
                    gems: [r.var_i32()?, r.var_i32()?, r.var_i32()?, r.var_i32()?],
                    created: r.var_i64()?,
                    elapsed_ms: r.var(64)?,
                };
                items.push(item);
            }
        }
        Some(())
    };
    let _ = read();
    series
}

/// `SerializeToFile()`'s bytes
pub fn write_file(series: &[Vec<Item>; SERIES_COUNT]) -> Vec<u8> {
    let mut o = Vec::new();
    put_var(&mut o, SERIES_COUNT as u64);
    for items in series {
        let n = items.len().min(MAX_ITEMS);
        put_var(&mut o, n as u64);
        for it in &items[..n] {
            let name = it.name.as_bytes();
            let len = name.len().min(255);
            o.push(len as u8);
            o.extend_from_slice(&name[..len]);
            put_var(&mut o, it.player_id);
            // (`(std::uint8_t)item.Flags`)
            put_var(&mut o, (it.flags as u8) as u64);
            o.push(it.ty);
            o.push(it.difficulty);
            put_var_i32(&mut o, it.lives);
            put_var_i32(&mut o, it.score);
            for g in it.gems {
                put_var_i32(&mut o, g);
            }
            put_var_i64(&mut o, it.created);
            put_var(&mut o, it.elapsed_ms);
        }
    }
    let mut file = Vec::new();
    file.extend_from_slice(&SIGNATURE.to_le_bytes());
    file.push(FILE_TYPE);
    file.extend_from_slice(&FILE_VERSION.to_le_bytes());
    file.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&o, 6));
    file
}

/// The name a new entry starts with: the player's, "Me" without one, cut as `prefix(Utf8::PrevChar(name, 24))`
/// does when too long (to the start of the character before byte 24)
fn entry_name(player_name: &str) -> String {
    let mut name = if player_name.is_empty() { "Me".to_string() } else { player_name.to_string() };
    if name.len() > MAX_PLAYER_NAME_LENGTH {
        let cut = if name.is_char_boundary(MAX_PLAYER_NAME_LENGTH) {
            prev_char(&name, MAX_PLAYER_NAME_LENGTH)
        } else {
            (0..MAX_PLAYER_NAME_LENGTH).rev().find(|&i| name.is_char_boundary(i)).unwrap_or(0)
        };
        name.truncate(cut);
    }
    name
}

/// The byte index of the character before `i`
fn prev_char(s: &str, i: usize) -> usize {
    s[..i].char_indices().next_back().map_or(0, |(p, _)| p)
}

/// The byte index after the character at `i`
fn next_char(s: &str, i: usize) -> usize {
    s[i..].chars().next().map_or(i, |c| i + c.len_utf8())
}

pub struct HighscoresSection {
    series: [Vec<Item>; SERIES_COUNT],
    path: PathBuf,
    selected_series: usize,
    /// the place of an entry that can't be kept (cheats), 1-based; 0 none
    not_valid_pos: usize,
    not_valid_series: usize,
    pending_focus: i32,
    text_cursor: usize,
    caret_anim: f32,
    animation: f32,
    wait_for_input: bool,
    list: List,
    nav: NavRepeat,
}

impl HighscoresSection {
    pub fn new(ctx: &Ctx) -> HighscoresSection {
        let path = ctx.prefs.sibling(FILE_NAME);
        let series = std::fs::read(&path).map(|d| read_file(&d)).unwrap_or_default();
        HighscoresSection::from_series(series, path)
    }

    fn from_series(mut series: [Vec<Item>; SERIES_COUNT], path: PathBuf) -> HighscoresSection {
        fill_defaults_if_empty(&mut series);
        HighscoresSection {
            series,
            path,
            selected_series: 0,
            not_valid_pos: 0,
            not_valid_series: usize::MAX,
            pending_focus: 0,
            text_cursor: 0,
            caret_anim: 0.0,
            animation: 0.0,
            wait_for_input: false,
            list: List::scroll_view(),
            nav: NavRepeat::default(),
        }
    }

    /// With a finished run added (and its name to enter, when it may be kept)
    pub fn with_entry(ctx: &Ctx, e: NewEntry) -> HighscoresSection {
        let mut s = HighscoresSection::new(ctx);
        if e.series < SERIES_COUNT {
            s.selected_series = e.series;
            let name = entry_name(&ctx.prefs.player_name);
            let mut flags = 0;
            if e.is_reforged {
                flags |= FLAG_IS_REFORGED;
            }
            if e.cheats_used {
                flags |= FLAG_CHEATS_USED;
            }
            let created = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            let p = &e.player;
            let item = Item { name, player_id: 0, flags, ty: p.ty, difficulty: e.difficulty, lives: p.lives as i32, score: p.score, gems: p.gems, created, elapsed_ms: e.elapsed_ms };
            s.add_item_and_focus(item, ctx.prefs.overwrite_episode_end);
        }
        s
    }

    /// `AddItemAndFocus()`
    fn add_item_and_focus(&mut self, item: Item, overwrite_episode_end: u8) {
        let items = &mut self.series[self.selected_series];
        // `std::lower_bound` by descending score: after the items that score more
        let index = items.partition_point(|a| a.score > item.score);
        let cheats = item.flags & FLAG_CHEATS_USED != 0;
        items.insert(index, item);
        // `EpisodeEndOverwriteMode::Always` is 0
        if cheats && overwrite_episode_end != 0 {
            self.not_valid_pos = index + 1;
            self.not_valid_series = self.selected_series;
        } else {
            while items.len() > MAX_ITEMS && index != items.len() - 1 {
                items.pop();
            }
            self.text_cursor = items[index].name.len();
            self.wait_for_input = true;
        }
        self.pending_focus = index as i32;
    }

    fn selected_row(&self) -> i32 {
        self.list.selected
    }

    /// `RebuildList()`
    fn rebuild_list(&mut self) {
        let mut list = List::scroll_view();
        for i in 0..self.series[self.selected_series].len() {
            list.add(Widget::custom(i as u32, ROW_HEIGHT));
        }
        self.list = list;
    }

    fn switch_series(&mut self, ctx: &mut Ctx, direction: i32) {
        ctx.sfx("MenuSelect", 0.5);
        self.animation = 0.0;
        self.selected_series = (self.selected_series as i32 + direction).rem_euclid(SERIES_COUNT as i32) as usize;
        self.rebuild_list();
    }

    /// `SerializeToFile()`
    fn save(&self) {
        if self.not_valid_pos > 0 {
            // a list with an entry that can't be kept isn't saved
            return;
        }
        if let Err(e) = std::fs::write(&self.path, write_file(&self.series)) {
            eprintln!("{}: {e}", self.path.display());
        }
    }

    /// `FinishNameEntry()`
    fn finish_name_entry(&mut self) {
        self.wait_for_input = false;
        let row = self.selected_row();
        if row >= 0 && !self.series[self.selected_series][row as usize].name.is_empty() {
            self.save();
        }
    }

    /// `OnKeyPressed()` and `OnTextInput()` while the name is entered
    fn text_entry(&mut self, ctx: &mut Ctx) {
        let (keys, text) = controls::with_input(|i| (i.key_events.clone(), i.text.clone()));
        let row = self.selected_row();
        if row < 0 {
            return;
        }
        for k in keys {
            if !self.wait_for_input {
                return;
            }
            let name = &mut self.series[self.selected_series][row as usize].name;
            match k {
                K_ESCAPE => {
                    ctx.sfx("MenuSelect", 0.5);
                    self.finish_name_entry();
                }
                K_RETURN => {
                    if !name.is_empty() {
                        ctx.sfx("MenuSelect", 0.5);
                        self.finish_name_entry();
                    }
                }
                K_BACKSPACE => {
                    if self.text_cursor > 0 {
                        let prev = prev_char(name, self.text_cursor);
                        name.replace_range(prev..self.text_cursor, "");
                        self.text_cursor = prev;
                        self.caret_anim = 0.0;
                    }
                }
                K_DELETE => {
                    if self.text_cursor < name.len() {
                        let next = next_char(name, self.text_cursor);
                        name.replace_range(self.text_cursor..next, "");
                        self.caret_anim = 0.0;
                    }
                }
                K_LEFT => {
                    if self.text_cursor > 0 {
                        self.text_cursor = prev_char(name, self.text_cursor);
                        self.caret_anim = 0.0;
                    }
                }
                K_RIGHT => {
                    if self.text_cursor < name.len() {
                        self.text_cursor = next_char(name, self.text_cursor);
                        self.caret_anim = 0.0;
                    }
                }
                _ => {}
            }
        }
        if self.wait_for_input && !text.is_empty() {
            let name = &mut self.series[self.selected_series][row as usize].name;
            if name.len() + text.len() <= MAX_PLAYER_NAME_LENGTH {
                name.insert_str(self.text_cursor, &text);
                self.text_cursor += text.len();
                self.caret_anim = 0.0;
            }
        }
    }

    /// `DrawScoreRow()`
    fn draw_score_row(&self, ctx: &mut Ctx, bounds: Rect, co: &mut i32, selected: bool, row: usize) {
        let entry = &self.series[self.selected_series][row];
        let cx = ctx.view.0 as f32 * 0.5;
        let name_x = cx * 0.36;
        let y = bounds.y + bounds.h * 0.5;
        let grey = Color::rgba(0.48, 0.48, 0.48, 0.5);
        let text_color = if selected { grey } else { DEFAULT_COLOR };
        let plain = |scale: f32, cs: f32| Style::full(scale, 0.0, 0.0, 0.0, 0.0, cs, 1.0);
        if selected {
            ctx.draw_element(res::MENU_GLOW, 0, cx, y, MAIN_LAYER - 200, Align::Center, Color::rgba(1.0, 1.0, 1.0, 0.1), 26.0, 5.0, true, true);
        }
        let mut pos = row + 1;
        let this_series = self.not_valid_series == self.selected_series;
        let is_not_valid = self.not_valid_pos == pos && this_series;
        if self.not_valid_pos > 0 && self.not_valid_pos < pos && this_series {
            pos -= 1;
        }
        if !is_not_valid && pos <= MAX_ITEMS {
            ctx.draw_string_shadow(&format!("{pos}."), co, name_x - 16.0, y, MAIN_LAYER - 100, Align::Right, text_color, plain(0.8, 0.8));
        }
        let cheats = entry.flags & FLAG_CHEATS_USED != 0;
        let name_color = if selected && self.wait_for_input {
            Color::rgba(0.62, 0.44, 0.34, 0.5)
        } else if selected {
            if cheats { Color::rgba(0.6, 0.43, 0.43, 0.5) } else { grey }
        } else if cheats {
            Color::rgba(0.48, 0.38, 0.34, 0.5)
        } else {
            DEFAULT_COLOR
        };
        ctx.draw_string_shadow(&entry.name, co, name_x, y, MAIN_LAYER - 100, Align::Left, name_color, Style::new(0.8));
        if entry.lives <= 0 {
            let (w, _) = ctx.measure(&entry.name, 0.8, 1.0);
            ctx.draw_element(res::REST_IN_PEACE, -1, name_x + w + 12.0, y - 2.0, MAIN_LAYER - 100, Align::Left, Color::WHITE, 1.0, 1.0, false, false);
        }
        ctx.draw_string_shadow(&(entry.score as u32).to_string(), co, cx * 1.06, y, MAIN_LAYER - 100, Align::Right, text_color, plain(0.9, 0.92));
        ctx.draw_element(res::PICKUP_GEM_RED, -1, cx * 1.18 - 6.0, y, MAIN_LAYER - 100, Align::Right, Color::rgba(1.0, 1.0, 1.0, 0.8), 0.46, 0.46, false, false);
        let g = entry.gems;
        let gems = format!("{} · {} · {} · {}", g[0], g[1], g[2], g[3]);
        ctx.draw_string_shadow(&gems, co, cx * 1.18, y, MAIN_LAYER - 100, Align::Left, text_color, plain(0.8, 0.8));
        // the play time gives way on a view too narrow for it next to the gems
        let gems_right = cx * 1.18 + ctx.measure(&gems, 0.8, 1.0).0;
        let elapsed_fits = gems_right + 12.0 < cx * 1.58 - 12.0;
        let mut secs = (entry.elapsed_ms / 1000) as i64;
        if secs > 0 && elapsed_fits {
            ctx.draw_element(res::PICKUP_STOPWATCH, -1, cx * 1.58 - 6.0, y, MAIN_LAYER - 100, Align::Right, Color::WHITE, 0.55, 0.55, false, false);
            let hours = (secs / 3600) as i32;
            let mut minutes = (secs / 60) as i32;
            secs -= minutes as i64 * 60;
            minutes -= hours * 60;
            let t = format!("{hours}:{minutes:02}:{secs:02}");
            ctx.draw_string_shadow(&t, co, cx * 1.72, y, MAIN_LAYER - 100, Align::Right, text_color, plain(0.8, 0.9));
        }
        if selected && self.wait_for_input {
            let (w, _) = ctx.measure(&entry.name[..self.text_cursor], 0.8, 1.0);
            let a = ((self.caret_anim * 0.1).sin() * 1.4).clamp(0.0, 0.8);
            ctx.draw_solid(name_x + w + 1.0, y - 1.0, MAIN_LAYER - 80, Align::Center, (1.0, 12.0), Color::rgba(1.0, 1.0, 1.0, a), true);
        }
    }
}

impl Section for HighscoresSection {
    fn on_show(&mut self, _ctx: &mut Ctx) {
        // (`_content` is built once)
        if !self.list.children.is_empty() {
            return;
        }
        self.rebuild_list();
        if self.pending_focus > 0 {
            self.list.set_selected(self.pending_focus, true);
        }
    }

    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.wait_for_input {
            self.text_entry(ctx);
        }
        if self.animation < 1.0 {
            self.animation = (self.animation + time_mult * 0.016).min(1.0);
        }
        self.list.update(time_mult);
        if self.wait_for_input {
            let row = self.selected_row();
            if ctx.hit(act::MENU) || ctx.hit(act::RUN) {
                ctx.sfx("MenuSelect", 0.5);
                self.finish_name_entry();
            } else if ctx.hit(act::FIRE) && row >= 0 && !self.series[self.selected_series][row as usize].name.is_empty() {
                ctx.sfx("MenuSelect", 0.5);
                self.finish_name_entry();
            }
            self.caret_anim += time_mult;
            return;
        }
        if ctx.hit(act::MENU) {
            ctx.sfx("MenuSelect", 0.5);
            ctx.leave();
            return;
        }
        let (up, down, sound) = self.nav.update(ctx, time_mult);
        let row = self.selected_row();
        let count = self.series[self.selected_series].len() as i32;
        if up || down {
            if count > 0 {
                if sound {
                    ctx.sfx("MenuSelect", 0.5);
                }
                self.animation = 0.0;
                let new_row = if up {
                    if row > 0 { row - 1 } else { count - 1 }
                } else if row < count - 1 {
                    row + 1
                } else {
                    0
                };
                self.list.set_selected(new_row, false);
            }
        } else if ctx.hit(act::LEFT) {
            self.switch_series(ctx, -1);
        } else if ctx.hit(act::RIGHT) {
            self.switch_series(ctx, 1);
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
                let name = match self.selected_series {
                    SERIES_BASE_GAME => "Base game",
                    SERIES_SHAREWARE_DEMO => "Shareware Demo",
                    SERIES_THE_SECRET_FILES => "The Secret Files",
                    _ => "Unknown",
                };
                let title = if self.selected_series == SERIES_BASE_GAME {
                    tr("Highscores for \x0c[c:#d0705d]Base game\x0c[/c]").to_string()
                } else {
                    trf("Highscores for \x0c[c:#d0705d]{}\x0c[/c]", &[name])
                };
                let grey = Color::rgba(0.46, 0.46, 0.46, 0.5);
                ctx.draw_string_shadow(&title, &mut co, cx, top - 21.0, FONT_LAYER, Align::Center, grey, Style::full(0.9, 0.7, 1.1, 1.1, 0.4, 0.9, 1.0));
                ctx.draw_string_shadow("<", &mut co, cx - 70.0 - 100.0, top - 21.0, FONT_LAYER, Align::Right, grey, Style::full(0.8, 1.1, -1.1, 0.4, 0.4, 1.0, 1.0));
                ctx.draw_string_shadow(">", &mut co, cx + 80.0 + 100.0, top - 21.0, FONT_LAYER, Align::Right, grey, Style::full(0.8, 1.1, 1.1, 0.4, 0.4, 1.0, 1.0));
            }
            Layer::Clipped => {
                let Some(clip) = self.clip_rect(c) else { return };
                let mut list = std::mem::replace(&mut self.list, List::scroll_view());
                list.draw(ctx, clip, &mut co, &mut |ctx, w, b, co| self.draw_score_row(ctx, b, co, w.selected, w.id as usize));
                self.list = list;
            }
            Layer::Overlay => {}
        }
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(Rect { x: c.x, y: c.y + TOP_LINE - 1.0, w: c.w, h: c.h - TOP_LINE - BOTTOM_LINE + 2.0 })
    }

    fn nav_flags(&self) -> u8 {
        if self.wait_for_input { controls::NAV_GAMEPADS } else { controls::NAV_ALL }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_round_trip() {
        let mut s: [Vec<Item>; SERIES_COUNT] = Default::default();
        fill_defaults_if_empty(&mut s);
        s[1][0].name = "Žluťoučký".into();
        s[1][0].lives = -3;
        s[1][0].created = 1_766_000_000_000;
        s[1][0].elapsed_ms = 3_725_000;
        let back = read_file(&write_file(&s));
        assert_eq!(back, s);
        assert_eq!(series_index("Monk", false), Some(SERIES_BASE_GAME));
        assert_eq!(series_index("prince", false), None);
        assert_eq!(series_index("prince", true), Some(SERIES_BASE_GAME));
        assert_eq!(series_index("secretf", false), Some(SERIES_THE_SECRET_FILES));
    }

    #[test]
    fn adding_entries() {
        let item = |score, flags| Item { name: "Me".into(), player_id: 0, flags, ty: 1, difficulty: 2, lives: 2, score, gems: [0; 4], created: 0, elapsed_ms: 0 };
        // between Monica (300000) and Eve (200000): 5th, the last default drops off
        let mut s = HighscoresSection::from_series(Default::default(), PathBuf::new());
        s.add_item_and_focus(item(250000, 0), 0);
        assert_eq!((s.pending_focus, s.wait_for_input, s.text_cursor), (4, true, 2));
        assert_eq!(s.series[0].len(), MAX_ITEMS);
        assert_eq!(s.series[0][4].name, "Me");
        assert_eq!(s.series[0][9].name, "James");
        // a tie goes before the equal score (`std::lower_bound`); below the table it stays as the 11th
        let mut s = HighscoresSection::from_series(Default::default(), PathBuf::new());
        s.add_item_and_focus(item(300000, 0), 0);
        assert_eq!(s.pending_focus, 3);
        let mut s = HighscoresSection::from_series(Default::default(), PathBuf::new());
        s.add_item_and_focus(item(10, 0), 0);
        assert_eq!((s.pending_focus, s.series[0].len()), (10, 11));
        // cheats: shown without a place, never saved, unless episode ends are always overwritten
        let mut s = HighscoresSection::from_series(Default::default(), PathBuf::new());
        s.add_item_and_focus(item(250000, FLAG_CHEATS_USED), 1);
        assert_eq!((s.not_valid_pos, s.wait_for_input, s.series[0].len()), (5, false, 11));
        let mut s = HighscoresSection::from_series(Default::default(), PathBuf::new());
        s.add_item_and_focus(item(250000, FLAG_CHEATS_USED), 0);
        assert_eq!((s.not_valid_pos, s.wait_for_input), (0, true));
        // names
        assert_eq!(entry_name(""), "Me");
        assert_eq!(entry_name("abcdefghijklmnopqrstuvwxyz"), "abcdefghijklmnopqrstuvw");
        assert_eq!(entry_name("abcdefghijklmnopqrstuvwž"), "abcdefghijklmnopqrstuvw");
    }
}
