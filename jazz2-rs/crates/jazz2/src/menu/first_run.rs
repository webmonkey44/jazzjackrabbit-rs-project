//! `FirstRunSection`: on the first run, the choice between the legacy and the reforged play style (selecting one
//! previews its main menu; activating it sets the gameplay options and saves)

use super::widgets::{Event, Input, List, Widget};
use super::{act, out_elastic, res, Ctx, Layer, NavRepeat, Rect, Req, Section, FONT_LAYER, MAIN_LAYER};
use crate::canvas::{Align, Color};
use crate::font::{Style, DEFAULT_COLOR, RANDOM_COLOR};
use crate::i18n::{tr, trf};
use crate::prefs::opt;

const TOP_LINE: f32 = 31.0;
const BOTTOM_LINE: f32 = 42.0;
const HEADER_OFFSET: f32 = 66.0;
const HEADER_OFFSET_COMPACT: f32 = 44.0;
const ITEM_HEIGHT: f32 = 68.0;
const ITEM_HEIGHT_COMPACT: f32 = 52.0;

const PRESETS: [(bool, &str, &str); 2] = [
    (false, "Legacy", "I want to play the game the way it used to be."),
    (true, "Reforged", "I want to play the game with something new."),
];

fn compact(ctx: &Ctx) -> bool {
    ctx.view.1 < 300
}

fn header_offset(view: (i32, i32)) -> f32 {
    if view.1 < 300 {
        HEADER_OFFSET_COMPACT
    } else {
        HEADER_OFFSET
    }
}

/// `GetAvailableTextWidth()`: the 680-pixel frame or the view, less the margins
fn available_width(ctx: &Ctx) -> f32 {
    ctx.content.w.min(680.0) - 32.0
}

/// `FitToWidth()`: the largest scale up to `scale` at which the text fits (not below 60%)
fn fit(ctx: &Ctx, text: &str, scale: f32, spacing: f32, width: f32) -> f32 {
    let w = ctx.measure(text, scale, spacing).0;
    if w > width && w > 0.0 && width > 0.0 {
        (scale * width / w).max(scale * 0.6)
    } else {
        scale
    }
}

pub struct FirstRunSection {
    list: List,
    nav: NavRepeat,
    view: (i32, i32),
}

impl FirstRunSection {
    pub fn new(ctx: &Ctx) -> FirstRunSection {
        let mut list = List::scroll_view();
        let h = if compact(ctx) { ITEM_HEIGHT_COMPACT } else { ITEM_HEIGHT };
        for i in 0..PRESETS.len() {
            list.add(Widget::custom(i as u32, h));
        }
        list.set_selected(if ctx.prefs.has(opt::ENABLE_REFORGED_GAMEPLAY) { 1 } else { 0 }, false);
        FirstRunSection { list, nav: NavRepeat::default(), view: ctx.view }
    }
}

fn draw_row(ctx: &mut Ctx, row: usize, b: Rect, selected: bool, animation: f32, co: &mut i32) {
    let (reforged, name, description) = PRESETS[row];
    let (name, description) = (tr(name), tr(description));
    let cx = b.x + b.w * 0.5;
    let y = b.y + b.h * 0.5;
    let compact = compact(ctx);
    let width = available_width(ctx);
    let text_scale = if compact { 0.85 } else { 1.0 };
    let description_offset = if compact { 17.0 } else { 22.0 };
    let name_scale = fit(ctx, name, text_scale, 1.0, width);
    if selected {
        let size = (0.7 + out_elastic(animation) * 0.6) * name_scale;
        let gy = y + if compact { 8.0 } else { 10.0 };
        ctx.draw_element(res::MENU_GLOW, 0, cx, gy, MAIN_LAYER, Align::Center, Color::rgba(1.0, 1.0, 1.0, 0.2), 22.0, 12.0 * text_scale, true, true);
        let st = Style::new(size).wobble(0.7, 1.1, 1.1, 0.4).spacing(0.9);
        ctx.draw_string_shadow(name, co, cx, y, FONT_LAYER + 10, Align::Center, RANDOM_COLOR, st);
    } else {
        let c = if reforged { Color::rgba(0.62, 0.44, 0.34, 0.5) } else { DEFAULT_COLOR };
        ctx.draw_string_shadow(name, co, cx, y, FONT_LAYER, Align::Center, c, Style::new(name_scale));
    }
    let ds = fit(ctx, description, 0.8 * text_scale, 0.94, width);
    let st = Style::new(ds).wobble(0.0, 0.0, 0.0, 0.0).spacing(0.94);
    ctx.draw_string_shadow(description, co, cx, y + description_offset, FONT_LAYER, Align::Center, DEFAULT_COLOR, st);
}

impl Section for FirstRunSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        self.view = ctx.view;
        // (`OnBackPressed()` does nothing: a style has to be chosen)
        self.list.update(time_mult);
        let before = self.list.selected;
        let (up, down, nav_sound) = self.nav.update(ctx, time_mult);
        let input = Input {
            up,
            down,
            left: ctx.hit(act::LEFT),
            right: ctx.hit(act::RIGHT),
            fire: ctx.hit(act::FIRE),
            left_held: ctx.pressed(act::LEFT),
            right_held: ctx.pressed(act::RIGHT),
            nav_sound,
        };
        let ev = self.list.navigate(&input, ctx);
        if self.list.selected != before && self.list.selected >= 0 {
            // `OnSelectedChanged`: the main menu of that style
            let reforged = PRESETS[self.list.selected as usize].0;
            if ctx.prefs.has(opt::ENABLE_REFORGED_MAIN_MENU) != reforged {
                ctx.prefs.set(opt::ENABLE_REFORGED_MAIN_MENU, reforged);
                ctx.reqs.push(Req::Apply);
            }
        }
        if let Some(Event::Activate(id)) = ev {
            let reforged = PRESETS[id as usize].0;
            for bit in [opt::ENABLE_REFORGED_GAMEPLAY, opt::ENABLE_REFORGED_HUD, opt::ENABLE_LEDGE_CLIMB] {
                ctx.prefs.set(bit, reforged);
            }
            ctx.reqs.push(Req::PrefsChanged);
            ctx.leave();
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        let c = ctx.content;
        let cx = c.x + c.w * 0.5;
        let compact = compact(ctx);
        let top = c.y + TOP_LINE + header_offset(ctx.view);
        match layer {
            Layer::Background => {
                let h = if compact { ITEM_HEIGHT_COMPACT } else { ITEM_HEIGHT };
                for w in &mut self.list.children {
                    w.height = h;
                }
                ctx.draw_menu_frame(cx, top, c.y + c.h - BOTTOM_LINE);
                let width = available_width(ctx);
                let mut co = 0;
                let header = tr("Welcome to \x0c[c:#9e7056]Jazz Jackrabbit 2\x0c[/c] reimplementation!");
                let hs = fit(ctx, header, if compact { 0.75 } else { 0.9 }, 0.9, width);
                let hy = c.y + TOP_LINE - 21.0;
                let st = Style::new(hs).wobble(0.7, 1.1, 1.1, 0.4).spacing(0.9);
                ctx.draw_string_shadow(header, &mut co, cx, hy, FONT_LAYER, Align::Center, DEFAULT_COLOR, st);
                let sub = trf(
                    "You can choose your preferred play style.\nThis option can be changed at any time in \x0c[c:#707070]{}\x0c[/c] > \x0c[c:#707070]{}\x0c[/c] > \x0c[c:#707070]{}\x0c[/c].\nFor more information, visit {} and \u{e000} Discord!",
                    &[tr("Options"), tr("Gameplay"), tr("Enhancements"), "\x0c[c:#707070]https://de4th.dev/jazz2/\x0c[/c]"],
                );
                let sub = sub.as_str();
                let band_top = hy + ctx.measure(header, hs, 0.9).1 * 0.5 + 4.0;
                let band_bottom = top - if compact { 10.0 } else { 14.0 };
                let mut ss = fit(ctx, sub, 0.86, 0.9, width);
                let mut size = ctx.measure(sub, ss, 0.9);
                if size.1 > band_bottom - band_top && size.1 > 0.0 {
                    ss *= (band_bottom - band_top) / size.1;
                    size = ctx.measure(sub, ss, 0.9);
                }
                let st = Style::new(ss).wobble(0.7, 0.0, 0.0, 0.4).spacing(0.9);
                ctx.draw_string_shadow(sub, &mut co, cx, band_bottom - size.1 * 0.5, FONT_LAYER - 2, Align::Center, DEFAULT_COLOR, st);
            }
            Layer::Clipped => {
                let Some(clip) = self.clip_rect(c) else { return };
                let mut co = 0;
                self.list.draw(ctx, clip, &mut co, &mut |ctx, w, b, co| draw_row(ctx, w.id as usize, b, w.selected, w.anim, co));
            }
            Layer::Overlay => {}
        }
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        let top = TOP_LINE + header_offset(self.view);
        Some(Rect { x: c.x, y: c.y + top - 1.0, w: c.w, h: c.h - top - BOTTOM_LINE + 2.0 })
    }
}
