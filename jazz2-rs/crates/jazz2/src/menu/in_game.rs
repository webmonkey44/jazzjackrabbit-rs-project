//! `InGameMenu`: the pause menu over the frozen level (darkened), with the logo and its own section stack

use super::main_menu::draw_logo;
use super::{act, content_bounds, Ctx, Layer, Rect, Req, Res, Stack};
use crate::canvas::{Canvas, Color};
use crate::prefs::Prefs;
use jazz2_core::game::LevelLoader;

pub struct InGameMenu {
    pub res: Res,
    stack: Stack,
    bg: Canvas,
    clipped: Canvas,
    overlay: Canvas,
    view: (i32, i32),
    content: Rect,
    pressed: u32,
    /// the level has a script, and so JJ2+'s Help
    help: bool,
}

impl InGameMenu {
    pub fn new(loader: &LevelLoader, prefs: &mut Prefs, view: (i32, i32), help: bool) -> InGameMenu {
        let res = Res::load(loader, jazz2_core::content::sprite_palette::SPRITE_PALETTE.to_vec());
        let mut m = InGameMenu {
            res,
            stack: Stack::new(),
            bg: Canvas::new(view.0, view.1),
            clipped: Canvas::new(view.0, view.1),
            overlay: Canvas::new(view.0, view.1),
            view,
            content: content_bounds(view),
            // Menu counts as held, so the key that opened the menu does nothing
            pressed: (1 << act::MENU) | (1 << (act::MENU + 16)),
            help,
        };
        let mut reqs = Vec::new();
        m.with_ctx(prefs, loader, &mut reqs, |st, ctx| {
            st.switch_to(Box::new(super::pause::PauseSection::new(help)), ctx);
        });
        m
    }

    /// `ShowHelp()`: the level's help pages
    pub fn show_help(&mut self, pages: Vec<super::help::HelpPage>, prefs: &mut Prefs, loader: &LevelLoader) {
        let mut reqs = Vec::new();
        self.with_ctx(prefs, loader, &mut reqs, |st, ctx| st.switch_to(Box::new(super::help::HelpSection::new(pages)), ctx));
    }

    fn with_ctx<R>(&mut self, prefs: &mut Prefs, loader: &LevelLoader, reqs: &mut Vec<Req>, f: impl FnOnce(&mut Stack, &mut Ctx) -> R) -> R {
        let mut ctx = Ctx {
            res: &self.res,
            canvas: &mut self.bg,
            anim_time: 0.0,
            view: self.view,
            content: self.content,
            pressed: self.pressed,
            prefs,
            loader,
            text_transition: 1.0,
            reqs,
            in_game: true,
        };
        ctx.anim_time = ctx.canvas.anim_time;
        f(&mut self.stack, &mut ctx)
    }

    pub fn nav_flags(&self) -> u8 {
        self.stack.nav_flags()
    }

    /// Input and the sections; returns what the game must do (resume, go to the main menu, sounds, prefs)
    pub fn update(&mut self, nav: u32, prefs: &mut Prefs, loader: &LevelLoader, time_mult: f32) -> Vec<Req> {
        self.pressed = ((self.pressed & 0xffff) << 16) | nav;
        for c in [&mut self.bg, &mut self.clipped, &mut self.overlay] {
            c.update(time_mult);
        }
        let mut reqs = Vec::new();
        self.with_ctx(prefs, loader, &mut reqs, |st, ctx| st.update(ctx, time_mult));
        let mut out = Vec::new();
        let help = self.help;
        while !reqs.is_empty() {
            let mut more = Vec::new();
            for r in reqs {
                match r {
                    Req::Switch(s) => self.with_ctx(prefs, loader, &mut more, |st, ctx| st.switch_to(s, ctx)),
                    // leaving the last section resumes the game
                    Req::Leave if self.stack.sections.len() <= 1 => out.push(Req::Resume),
                    Req::Leave => self.with_ctx(prefs, loader, &mut more, |st, ctx| st.leave(ctx)),
                    Req::Recreate => self.with_ctx(prefs, loader, &mut more, |st, ctx| st.recreate(Box::new(super::pause::PauseSection::new(help)), ctx)),
                    other => out.push(other),
                }
            }
            reqs = more;
        }
        out
    }

    /// Draws the menu over the game's frame
    pub fn render(&mut self, frame: &mut [u32], prefs: &mut Prefs, loader: &LevelLoader) {
        let (w, h) = (self.view.0 as usize, self.view.1 as usize);
        let a = (self.bg.anim_time * 8.0).min(0.7);
        self.bg.draw_solid((0.0, 0.0), 500, (w as f32, h as f32), Color::rgba(0.0, 0.0, 0.0, a), false);
        draw_logo(&self.res, &mut self.bg, prefs, loader, self.view, self.content, 1.0, self.stack.sections.len());
        let mut reqs = Vec::new();
        for layer in [Layer::Background, Layer::Clipped, Layer::Overlay] {
            let mut ctx = Ctx {
                res: &self.res,
                canvas: match layer {
                    Layer::Background => &mut self.bg,
                    Layer::Clipped => &mut self.clipped,
                    Layer::Overlay => &mut self.overlay,
                },
                anim_time: 0.0,
                view: self.view,
                content: self.content,
                pressed: self.pressed,
                prefs,
                loader,
                text_transition: 1.0,
                reqs: &mut reqs,
                in_game: true,
            };
            ctx.anim_time = ctx.canvas.anim_time;
            self.stack.draw(&mut ctx, layer);
        }
        self.bg.flush(frame, w, h, None);
        let clip = self.stack.clip(self.content, self.view);
        self.clipped.flush(frame, w, h, clip);
        self.overlay.flush(frame, w, h, None);
    }
}
