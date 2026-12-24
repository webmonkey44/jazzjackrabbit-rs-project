//! `BeginSection`: the main menu's first page (Continue when there is a resumable state, Play Story, Highscores,
//! Options, About, Quit). The port has no multiplayer, so that item is left out as a build without it does.

use super::{act, out_elastic, Ctx, Layer, NavRepeat, Req, Section, FONT_LAYER};
use crate::canvas::Align;
use crate::font::{Style, DEFAULT_COLOR, RANDOM_COLOR};
use crate::i18n::tr;

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Continue,
    PlaySingleplayer,
    Highscores,
    Options,
    About,
    Quit,
}

pub struct BeginSection {
    items: Vec<(Item, &'static str)>,
    selected: usize,
    animation: f32,
    nav: NavRepeat,
    should_start: bool,
    already_started: bool,
    transition_time: f32,
}

impl BeginSection {
    pub fn new() -> BeginSection {
        BeginSection {
            items: Vec::new(),
            selected: 0,
            animation: 0.0,
            nav: NavRepeat::default(),
            should_start: false,
            already_started: false,
            transition_time: 0.0,
        }
    }

    fn execute(&mut self, ctx: &mut Ctx) {
        match self.items[self.selected].0 {
            Item::Continue => {
                self.should_start = true;
                self.transition_time = 1.0;
            }
            Item::PlaySingleplayer => {
                ctx.sfx("MenuSelect", 0.6);
                ctx.switch_to(Box::new(super::episodes::EpisodeSelectSection::new(ctx)));
            }
            Item::Highscores => {
                ctx.sfx("MenuSelect", 0.6);
                ctx.switch_to(Box::new(super::highscores::HighscoresSection::new(ctx)));
            }
            Item::Options => {
                ctx.sfx("MenuSelect", 0.6);
                ctx.switch_to(Box::new(super::options::OptionsSection::new()));
            }
            Item::About => {
                ctx.sfx("MenuSelect", 0.6);
                ctx.switch_to(Box::new(super::about::AboutSection::new(ctx)));
            }
            Item::Quit => ctx.reqs.push(Req::Quit),
        }
    }
}

impl Default for BeginSection {
    fn default() -> Self {
        BeginSection::new()
    }
}

impl Section for BeginSection {
    fn on_show(&mut self, ctx: &mut Ctx) {
        self.animation = 0.0;
        self.items.clear();
        if ctx.prefs.has_resumable_state() {
            self.items.push((Item::Continue, tr("Continue")));
        }
        self.items.extend([(Item::PlaySingleplayer, tr("Play Story")), (Item::Highscores, tr("Highscores")), (Item::Options, tr("Options")), (Item::About, tr("About")), (Item::Quit, tr("Quit"))]);
        self.selected = self.selected.min(self.items.len() - 1);
    }

    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.animation < 1.0 {
            self.animation = (self.animation + time_mult * 0.016).min(1.0);
        }
        let (up, down, sound) = self.nav.update(ctx, time_mult);
        let n = self.items.len();
        if self.should_start {
            self.transition_time -= 0.025 * time_mult;
            if self.transition_time <= 0.0 && !self.already_started {
                // `OnAfterTransition()`: started only once, in case the state can't be read
                self.already_started = true;
                ctx.reqs.push(Req::ResumeSaved);
            }
        } else if ctx.hit(act::FIRE) {
            self.execute(ctx);
        } else if ctx.hit(act::MENU) {
            if self.selected != n - 1 && self.items[n - 1].0 == Item::Quit {
                ctx.sfx("MenuSelect", 0.6);
                self.animation = 0.0;
                self.selected = n - 1;
            }
        } else if up {
            if sound {
                ctx.sfx("MenuSelect", 0.5);
            }
            self.animation = 0.0;
            self.selected = if self.selected > 0 { self.selected - 1 } else { n - 1 };
        } else if down {
            if sound {
                ctx.sfx("MenuSelect", 0.5);
            }
            self.animation = 0.0;
            self.selected = if self.selected < n - 1 { self.selected + 1 } else { 0 };
        }
    }

    fn wants_hold(&self) -> bool {
        self.should_start
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        if layer == Layer::Overlay && self.should_start {
            ctx.canvas.draw_transition(999, self.transition_time);
        }
        if layer != Layer::Background {
            return;
        }
        let count = self.items.len() as f32;
        let vh = ctx.view.1 as f32;
        let base_reduction = ctx.blend(24.0, 10.0);
        let cx = ctx.content.x + ctx.content.w * 0.5;
        let mut cy = ctx.content.y + base_reduction + 0.2 * vh / count;
        let mut char_offset = 0;
        for i in 0..self.items.len() {
            let name = self.items[i].1;
            if i == self.selected {
                let size = 0.5 + out_elastic(self.animation) * 0.6;
                let st = Style::new(size).wobble(0.7, 1.1, 1.1, 0.4).spacing(0.9);
                ctx.draw_string_glow(name, &mut char_offset, cx, cy, FONT_LAYER + 10, Align::Center, RANDOM_COLOR, st);
            } else {
                ctx.draw_string_shadow(name, &mut char_offset, cx, cy, FONT_LAYER, Align::Center, DEFAULT_COLOR, Style::new(0.9));
            }
            cy += 6.0 + 0.54 * vh / count;
        }
    }
}
