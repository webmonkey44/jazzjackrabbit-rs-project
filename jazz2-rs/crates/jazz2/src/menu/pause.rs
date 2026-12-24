//! `PauseSection`: the in-game menu's page (Resume, Help in a level with a script, Options, Save & Exit)

use super::{act, out_elastic, Ctx, Layer, NavRepeat, Req, Section, FONT_LAYER};
use crate::canvas::Align;
use crate::font::{Style, DEFAULT_COLOR, RANDOM_COLOR};
use crate::i18n::tr;

#[derive(Clone, Copy)]
enum Item {
    Resume,
    /// Extended: JJ2+'s Help, the pages the level's script fills in
    Help,
    Options,
    Exit,
}

#[derive(Default)]
pub struct PauseSection {
    items: Vec<(Item, &'static str)>,
    selected: usize,
    animation: f32,
    nav: NavRepeat,
}

impl PauseSection {
    pub fn new(help: bool) -> PauseSection {
        let mut items = vec![(Item::Resume, "Resume")];
        if help {
            items.push((Item::Help, "Help"));
        }
        items.extend([(Item::Options, "Options"), (Item::Exit, "Save & Exit")]);
        PauseSection { items, ..PauseSection::default() }
    }

    fn execute(&mut self, ctx: &mut Ctx) {
        ctx.sfx("MenuSelect", 0.6);
        match self.items[self.selected].0 {
            Item::Resume => ctx.reqs.push(Req::Resume),
            Item::Help => ctx.reqs.push(Req::Help),
            Item::Options => ctx.switch_to(Box::new(super::options::OptionsSection::new())),
            Item::Exit => ctx.reqs.push(Req::GoToMainMenu),
        }
    }
}

impl Section for PauseSection {
    fn on_show(&mut self, _ctx: &mut Ctx) {
        self.animation = 0.0;
    }

    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.animation < 1.0 {
            self.animation = (self.animation + time_mult * 0.02).min(1.0);
        }
        let (up, down, sound) = self.nav.update(ctx, time_mult);
        let n = self.items.len();
        if ctx.hit(act::FIRE) {
            self.execute(ctx);
        } else if ctx.hit(act::MENU) {
            ctx.reqs.push(Req::Resume);
        } else if up || down {
            if sound {
                ctx.sfx("MenuSelect", 0.5);
            }
            self.animation = 0.0;
            self.selected = if up {
                if self.selected > 0 { self.selected - 1 } else { n - 1 }
            } else if self.selected < n - 1 {
                self.selected + 1
            } else {
                0
            };
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        if layer != Layer::Background {
            return;
        }
        let c = ctx.content;
        let n = self.items.len() as f32;
        let cx = c.x + c.w * 0.5;
        let mut cy = c.y + c.h * 0.36 * (1.0 - 0.1 * n);
        let mut co = 0;
        for (i, name) in self.items.iter().map(|(_, n)| tr(n)).enumerate() {
            if i == self.selected {
                let size = 0.5 + out_elastic(self.animation) * 0.6;
                let st = Style::new(size).wobble(0.7, 1.1, 1.1, 0.4).spacing(0.9);
                ctx.draw_string_glow(name, &mut co, cx, cy, FONT_LAYER + 10, Align::Center, RANDOM_COLOR, st);
            } else {
                ctx.draw_string_shadow(name, &mut co, cx, cy, FONT_LAYER, Align::Center, DEFAULT_COLOR, Style::new(0.9));
            }
            cy += if c.h >= 250.0 { 34.0 } else { 26.0 } + 36.0 * (1.0 - 0.18 * n);
        }
    }
}
