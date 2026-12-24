//! `StartGameOptionsSection`: the character and the difficulty, then Start (the first level of the episode, or the
//! tutorial before "Formerly a Prince" until it's completed).

use super::{act, out_elastic, res, Ctx, Layer, Req, Section, FONT_LAYER, MAIN_LAYER, SHADOW_LAYER};
use crate::canvas::{Align, Color};
use crate::font::{Style, DEFAULT_COLOR, RANDOM_COLOR};
use crate::i18n::tr;
use crate::prefs::{opt, EPISODE_CHEATS_USED, EPISODE_COMPLETED};
use jazz2_core::actors::player::{player_type, PlayerCarryOver};
use jazz2_core::content::level::GameDifficulty;
use jazz2_core::game::LevelInit;

const CHARACTER: usize = 0;
const DIFFICULTY: usize = 1;
const START: usize = 2;
const NAMES: [&str; 3] = ["Character", "Difficulty", "Start"];

pub struct StartGameOptionsSection {
    level_name: String,
    previous_episode: String,
    selected: usize,
    available_characters: i32,
    player_type: i32,
    difficulty: i32,
    last_player_type: i32,
    last_difficulty: i32,
    image_transition: f32,
    animation: f32,
    transition_time: f32,
    should_start: bool,
}

impl StartGameOptionsSection {
    pub fn new(level_name: String, previous_episode: String) -> StartGameOptionsSection {
        StartGameOptionsSection {
            level_name,
            previous_episode,
            selected: START,
            available_characters: 3,
            player_type: 0,
            difficulty: 1,
            last_player_type: 0,
            last_difficulty: 0,
            image_transition: 1.0,
            animation: 0.0,
            transition_time: 0.0,
            should_start: false,
        }
    }

    fn start_image_transition(&mut self) {
        self.last_player_type = self.player_type;
        self.last_difficulty = self.difficulty;
        self.image_transition = 0.0;
    }

    fn after_transition(&mut self, ctx: &mut Ctx) {
        self.should_start = false;
        let paths = &ctx.loader.files.paths;
        let mut play_tutorial = !ctx.prefs.has(opt::TUTORIAL_COMPLETED) && self.level_name == "prince/01_castle1";
        if play_tutorial && !paths.level_exists("prince/trainer") {
            eprintln!("Tutorial level \"prince/trainer.j2l\" not found, skipping tutorial");
            play_tutorial = false;
        }
        let name = if play_tutorial { "prince/trainer".to_string() } else { self.level_name.clone() };
        let difficulty = match self.difficulty {
            0 => GameDifficulty::Easy,
            2 => GameDifficulty::Hard,
            _ => GameDifficulty::Normal,
        };
        let mut player = PlayerCarryOver::new_game(player_type::JAZZ + self.player_type as u8);
        let (mut cheats_used, mut elapsed_ms) = (false, 0);
        if !self.previous_episode.is_empty() {
            if let Some(end) = ctx.prefs.episode_end(&self.previous_episode) {
                // cheats used, or the previous episode not completed
                cheats_used = end.flags & EPISODE_CHEATS_USED != 0 || end.flags & EPISODE_COMPLETED == 0;
                elapsed_ms = end.elapsed_ms;
                if end.lives > 0 {
                    player.lives = end.lives;
                }
                player.score = end.score;
                player.gems = end.gems;
                player.ammo = end.ammo;
                player.weapon_upgrades = end.weapon_upgrades;
            } else {
                // the previous episode not completed
                cheats_used = true;
            }
        }
        // `ExitType::Warp | ExitType::Frozen` for the reforged Christmas start
        let last_exit_type = if ctx.prefs.has(opt::ENABLE_REFORGED_GAMEPLAY) && self.level_name.ends_with("/01_xmas1") { 2 | 0x40 } else { 0 };
        let is_reforged = ctx.prefs.has(opt::ENABLE_REFORGED_GAMEPLAY);
        ctx.reqs.push(Req::ChangeLevel(LevelInit { level_name: name, last_exit_type, players: vec![player], difficulty, is_reforged, cheats_used, elapsed_ms }));
    }
}

impl Section for StartGameOptionsSection {
    fn on_show(&mut self, ctx: &mut Ctx) {
        self.animation = 0.0;
        self.available_characters = if ctx.res.has(res::LORI_EXISTS_CHECK) { 3 } else { 2 };
    }

    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.animation < 1.0 {
            self.animation = (self.animation + time_mult * 0.016).min(1.0);
        }
        if self.image_transition < 1.0 {
            self.image_transition = (self.image_transition + time_mult * 0.1).min(1.0);
        }
        if self.should_start {
            self.transition_time -= 0.025 * time_mult;
            if self.transition_time <= 0.0 {
                self.after_transition(ctx);
            }
            return;
        }
        let n = NAMES.len();
        if ctx.hit(act::FIRE) {
            if self.selected == START {
                ctx.sfx("MenuSelect", 0.6);
                self.should_start = true;
                self.transition_time = 1.0;
            }
        } else if ctx.hit(act::LEFT) {
            if self.selected == CHARACTER {
                self.start_image_transition();
                self.player_type = if self.player_type > 0 { self.player_type - 1 } else { self.available_characters - 1 };
                ctx.sfx("MenuSelect", 0.5);
            } else if self.selected == DIFFICULTY && self.difficulty > 0 {
                self.start_image_transition();
                self.difficulty -= 1;
                ctx.sfx("MenuSelect", 0.5);
            }
        } else if ctx.hit(act::RIGHT) {
            if self.selected == CHARACTER {
                self.start_image_transition();
                self.player_type = if self.player_type < self.available_characters - 1 { self.player_type + 1 } else { 0 };
                ctx.sfx("MenuSelect", 0.5);
            } else if self.selected == DIFFICULTY && self.difficulty < 2 {
                self.start_image_transition();
                self.difficulty += 1;
                ctx.sfx("MenuSelect", 0.4);
            }
        } else if ctx.hit(act::UP) {
            ctx.sfx("MenuSelect", 0.5);
            self.animation = 0.0;
            self.selected = if self.selected > 0 { self.selected - 1 } else { n - 1 };
        } else if ctx.hit(act::DOWN) {
            ctx.sfx("MenuSelect", 0.5);
            self.animation = 0.0;
            self.selected = if self.selected < n - 1 { self.selected + 1 } else { 0 };
        } else if ctx.hit(act::MENU) {
            ctx.sfx("MenuSelect", 0.6);
            ctx.leave();
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        if layer == Layer::Overlay {
            if self.should_start {
                ctx.canvas.draw_transition(999, self.transition_time);
            }
            return;
        }
        if layer != Layer::Background {
            return;
        }
        let (vw, vh) = (ctx.view.0 as f32, ctx.view.1 as f32);
        let mut center = (vw * 0.5, vh * 0.5 * 0.86);
        let compact = ctx.view.1 < 300;
        let art_zoom = if compact { 0.6 } else { 1.0 };
        let item_spacing = if compact { 52.0 } else { 60.0 };
        let sub_item_offset = if compact { 22.0 } else { 28.0 };
        let column_scale = if compact { 0.7 } else { 1.0 };
        if compact {
            center.1 = vh * 0.33;
        }
        let art_y = if compact { center.1 + item_spacing + 3.0 } else { center.1 * 1.4 };
        let image_of = |t: i32| match t {
            1 => res::MENU_DIFFICULTY_SPAZ,
            2 => res::MENU_DIFFICULTY_LORI,
            _ => res::MENU_DIFFICULTY_JAZZ,
        };
        let sel_img = image_of(self.player_type);
        let art_x = center.0 * 0.36;
        ctx.draw_element(res::MENU_DIM, 0, art_x, art_y, SHADOW_LAYER - 2, Align::Center, Color::WHITE, 24.0 * art_zoom, 36.0 * art_zoom, false, false);
        let z = 0.88 * art_zoom;
        ctx.draw_element(sel_img, self.difficulty, art_x, art_y + 3.0, SHADOW_LAYER, Align::Center, Color::rgba(0.0, 0.0, 0.0, 0.2 * self.image_transition), z, z, false, false);
        if self.image_transition < 1.0 {
            let last = image_of(self.last_player_type);
            ctx.draw_element(last, self.last_difficulty, art_x, art_y, MAIN_LAYER, Align::Center, Color::rgba(1.0, 1.0, 1.0, 1.0 - self.image_transition), z, z, false, false);
        }
        ctx.draw_element(sel_img, self.difficulty, art_x, art_y, MAIN_LAYER, Align::Center, Color::rgba(1.0, 1.0, 1.0, self.image_transition), z, z, false, false);

        let mut co = 0;
        for (i, name) in NAMES.iter().map(|n| tr(n)).enumerate() {
            if self.selected == i {
                let size = 0.5 + out_elastic(self.animation) * 0.6;
                let st = Style::new(size).wobble(0.7, 1.1, 1.1, 0.4).spacing(0.9);
                ctx.draw_string_glow(name, &mut co, center.0, center.1, FONT_LAYER + 10, Align::Center, RANDOM_COLOR, st);
            } else {
                ctx.draw_string_shadow(name, &mut co, center.0, center.1, FONT_LAYER, Align::Center, DEFAULT_COLOR, Style::new(0.9));
            }
            let sy = center.1 + sub_item_offset;
            if i == CHARACTER {
                const TYPES: [&str; 3] = ["Jazz", "Spaz", "Lori"];
                let colors = [Color::rgba(0.2, 0.45, 0.2, 0.5), Color::rgba(0.45, 0.27, 0.22, 0.5), Color::rgba(0.5, 0.45, 0.22, 0.5)];
                let n = self.available_characters;
                let (offset, spacing) = match n {
                    1 => (0.0, 0.0),
                    2 => (50.0 * column_scale, 100.0 * column_scale),
                    _ => (100.0 * column_scale, (300.0 / n as f32) * column_scale),
                };
                for j in 0..n {
                    let x = center.0 - offset + j as f32 * spacing;
                    if self.player_type == j {
                        let st = Style::new(1.0).wobble(0.4, 0.9, 0.9, 0.8).spacing(0.9);
                        ctx.draw_string_glow(tr(TYPES[j as usize]), &mut co, x, sy, FONT_LAYER, Align::Center, colors[j as usize], st);
                    } else {
                        let st = Style::new(0.8).wobble(0.0, 4.0, 4.0, 0.4).spacing(0.9);
                        ctx.draw_string_shadow(tr(TYPES[j as usize]), &mut co, x, sy, FONT_LAYER, Align::Center, DEFAULT_COLOR, st);
                    }
                }
                if self.selected == i {
                    ctx.draw_menu_arrows(&mut co, center.0, sy, self.animation, 50.0 * column_scale);
                }
            } else if i == DIFFICULTY {
                const TYPES: [&str; 3] = ["Easy", "Medium", "Hard"];
                let spacing = 100.0 * column_scale;
                for (j, t) in TYPES.iter().enumerate() {
                    let x = center.0 + (j as f32 - 1.0) * spacing;
                    if self.difficulty == j as i32 {
                        let st = Style::new(1.0).wobble(0.4, 0.9, 0.9, 0.8).spacing(0.9);
                        ctx.draw_string_glow(t, &mut co, x, sy, FONT_LAYER, Align::Center, Color::rgba(0.45, 0.45, 0.45, 0.5), st);
                    } else {
                        // `(0.8f, 0.0f, 4.0f, 4.0f, 0.9f)`: the 0.9 lands on the speed
                        let st = Style::new(0.8).wobble(0.0, 4.0, 4.0, 0.9);
                        ctx.draw_string_shadow(t, &mut co, x, sy, FONT_LAYER, Align::Center, DEFAULT_COLOR, st);
                    }
                }
                if self.selected == i {
                    ctx.draw_menu_arrows(&mut co, center.0, sy, self.animation, 50.0 * column_scale);
                }
                center.1 += 6.0;
            }
            center.1 += item_spacing;
        }
    }

    fn wants_hold(&self) -> bool {
        self.should_start
    }
}
