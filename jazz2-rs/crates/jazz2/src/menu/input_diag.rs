//! `InputDiagnosticsSection`: each connected gamepad's mapped state (`JoyMappedState`) and its own device's
//! axes, buttons and hats. Left/Right pick the gamepad; Back + Start on any gamepad, or Escape, leave. The port
//! opens SDL game controllers only, so every gamepad shown has a mapping (nCine's own GUID kinds don't apply).

use super::{act, out_elastic, res, Ctx, Layer, Section, BACKGROUND_LAYER, FONT_LAYER, MAIN_LAYER, SHADOW_LAYER};
use crate::canvas::{Align, Color};
use crate::controls::{self, button, RawPad};
use crate::font::{Style, DEFAULT_COLOR, RANDOM_COLOR};
use crate::i18n::tr;

/// The mapped buttons in the order they are listed, by `ButtonName`
const BUTTON_NAMES: [(usize, &str); 21] = [
    (0, "A"),
    (1, "B"),
    (2, "X"),
    (3, "Y"),
    (9, "LB"),
    (10, "RB"),
    (7, "LS"),
    (8, "RS"),
    (4, "Back"),
    (5, "Guide"),
    (6, "Start"),
    (11, "Up"),
    (12, "Down"),
    (13, "Left"),
    (14, "Right"),
    (15, "Misc1"),
    (16, "Paddle1"),
    (17, "Paddle2"),
    (18, "Paddle3"),
    (19, "Paddle4"),
    (20, "Touchpad"),
];
const BACK: u32 = 4;

pub struct InputDiagnosticsSection {
    item_count: usize,
    selected: usize,
    animation: f32,
}

impl InputDiagnosticsSection {
    pub fn new() -> InputDiagnosticsSection {
        InputDiagnosticsSection { item_count: 0, selected: 0, animation: 0.0 }
    }
}

/// `x` / `y` with the small text the page uses (`0.8f, 0.0f, 4.0f, 4.0f, 0.4f, 0.88f`)
fn small() -> Style {
    Style::full(0.8, 0.0, 4.0, 4.0, 0.4, 0.88, 1.0)
}

/// `PrintAxisValue()`
fn print_axis(ctx: &mut Ctx, name: &str, value: f32, x: f32, y: f32) {
    let mut co = 0;
    ctx.draw_string_shadow(&format!("{name}: {value:.2}"), &mut co, x, y, FONT_LAYER, Align::Left, DEFAULT_COLOR, small());
}

impl Section for InputDiagnosticsSection {
    fn on_show(&mut self, _ctx: &mut Ctx) {
        self.animation = 0.0;
    }

    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.animation < 1.0 {
            self.animation = (self.animation + time_mult * 0.016).min(1.0);
        }
        let (count, exit) = controls::with_input(|i| {
            let exit = i.pads.iter().any(|p| p.buttons[button::START as usize] && p.buttons[BACK as usize]);
            (i.pads.len(), exit)
        });
        self.item_count = count;
        if count > 0 && self.selected >= count {
            self.selected = count - 1;
        }
        if exit {
            ctx.sfx("MenuSelect", 0.5);
            ctx.leave();
            return;
        }
        // `OnHandleInput()`
        if ctx.hit(act::MENU) {
            ctx.sfx("MenuSelect", 0.5);
            ctx.leave();
        } else if self.item_count > 1 {
            if ctx.hit(act::LEFT) {
                ctx.sfx("MenuSelect", 0.5);
                self.animation = 0.0;
                self.selected = if self.selected > 0 { self.selected - 1 } else { self.item_count - 1 };
            } else if ctx.hit(act::RIGHT) {
                ctx.sfx("MenuSelect", 0.5);
                self.animation = 0.0;
                self.selected = if self.selected < self.item_count - 1 { self.selected + 1 } else { 0 };
            }
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        if layer != Layer::Background {
            return;
        }
        let c = ctx.content;
        let (cx, cy) = (c.x + c.w * 0.5, (c.y + c.h) * 0.5);
        let top = c.y + 31.0;
        ctx.draw_element_rect(res::MENU_DIM, cx, top - 2.0, BACKGROUND_LAYER, Align::Top, Color::BLACK, (680.0, 200.0), [1.0, 0.0, -0.7, 0.7]);
        ctx.draw_element(res::MENU_LINE, 0, cx, top, MAIN_LAYER, Align::Center, Color::WHITE, 1.6, 1.0, false, false);
        let mut co = 0;
        ctx.draw_menu_title(&mut co, tr("Input Diagnostics"), cx, top);
        if self.item_count == 0 {
            let st = Style::full(0.9, 0.4, 0.6, 0.6, 0.6, 0.9, 1.2);
            ctx.draw_string_shadow(tr("No gamepads are detected!"), &mut co, cx, top + 40.0, FONT_LAYER, Align::Top, Color::rgba(0.62, 0.44, 0.34, 0.5), st);
            return;
        }
        let sel = self.selected.min(self.item_count - 1);
        let arrows = Color::rgba(0.46, 0.46, 0.46, if self.item_count > 1 { 0.5 } else { 0.36 });
        ctx.draw_string_shadow("<", &mut co, cx * 0.2, cy * 1.2, FONT_LAYER, Align::Center, arrows, small());
        ctx.draw_string_shadow(">", &mut co, cx * 1.8, cy * 1.2, FONT_LAYER, Align::Center, arrows, small());

        let (mapped, raw) = controls::with_input(|i| (i.pads.get(sel).copied().unwrap_or_default(), i.raw.get(sel).cloned().unwrap_or_default()));
        let RawPad { name, guid, axes, buttons, hats } = raw;
        let title = format!("{name} ({} axes, {} buttons, {} hats)", axes.len(), buttons.len(), hats.len());
        // (`std::size_t` of `MeasureString().X * 0.05f`)
        let name_len = (ctx.measure(&title, 1.0, 1.0).0 * 0.05) as usize as f32;
        let x_mul = name_len * 0.5;
        let easing = out_elastic(self.animation);
        let x = cx * 0.4 + (1.0 - easing) * x_mul;
        let size = 0.85 + easing * 0.12;
        ctx.draw_element(res::MENU_GLOW, 0, cx * 0.4 + (name_len + 3.0) * 3.8, top + 20.0, MAIN_LAYER, Align::Center, Color::rgba(1.0, 1.0, 1.0, 0.36 * size), 0.6 * (name_len + 3.0), 6.0, true, true);
        ctx.draw_string_shadow(&title, &mut co, x, top + 20.0, FONT_LAYER, Align::Left, RANDOM_COLOR, Style::full(size, 0.4, 0.6, 0.6, 0.6, 0.88, 1.0));

        let grey = Color::rgba(0.46, 0.46, 0.46, 0.5);
        let brown = Color::rgba(0.62, 0.44, 0.34, 0.5);
        let x0 = cx * 0.4;
        ctx.draw_string_shadow(&format!("GUID: {guid}"), &mut co, x0, top + 40.0, FONT_LAYER, Align::Left, grey, small());
        ctx.draw_string_shadow("Mapped State", &mut co, x0, top + 60.0, FONT_LAYER, Align::Left, brown, small());
        let a = mapped.axes;
        print_axis(ctx, "LX", a[0], x0, top + 75.0);
        print_axis(ctx, "LY", a[1], x0 + 110.0, top + 75.0);
        print_axis(ctx, "RX", a[2], x0 + 220.0, top + 75.0);
        print_axis(ctx, "RY", a[3], x0 + 330.0, top + 75.0);
        print_axis(ctx, "LT", a[4], x0, top + 90.0);
        print_axis(ctx, "RT", a[5], x0 + 110.0, top + 90.0);
        let pressed: Vec<&str> = BUTTON_NAMES.iter().filter(|(b, _)| mapped.buttons[*b]).map(|(_, n)| *n).collect();
        ctx.draw_string_shadow(&pressed.join(" "), &mut co, x0, top + 105.0, FONT_LAYER, Align::Left, DEFAULT_COLOR, small());

        co = 0;
        ctx.draw_string_shadow("Raw State", &mut co, x0, top + 125.0, FONT_LAYER, Align::Left, brown, small());
        let (mut sx, mut sy) = (0.0f32, 0.0f32);
        for (i, v) in axes.iter().enumerate() {
            print_axis(ctx, &format!("a{i}"), *v, x0 + sx, top + 140.0 + sy);
            sx += 110.0;
            if sx >= 340.0 {
                sx = 0.0;
                sy += 15.0;
            }
        }
        // (the C++ tests the name's `x`, always over 0 here)
        if x > 0.0 {
            sx = 0.0;
            sy += 15.0;
        }
        for (i, b) in buttons.iter().enumerate() {
            ctx.draw_string_shadow(&format!("b{i}: {}", *b as u8), &mut co, x0 + sx, top + 140.0 + sy, FONT_LAYER, Align::Left, DEFAULT_COLOR, small());
            sx += 55.0;
            if sx >= 340.0 {
                sx = 0.0;
                sy += 15.0;
            }
        }
        if x > 0.0 {
            sx = 0.0;
            sy += 15.0;
        }
        for (i, h) in hats.iter().enumerate() {
            ctx.draw_string_shadow(&format!("h{i}: {h}"), &mut co, x0 + sx, top + 140.0 + sy, FONT_LAYER, Align::Left, DEFAULT_COLOR, small());
            sx += 55.0;
            if sx >= 340.0 {
                sx = 0.0;
                sy += 15.0;
            }
        }

        let mut hint_y = c.y + c.h - 18.0;
        if ctx.view.1 < 300 {
            hint_y -= 9.0;
        }
        let labels = ctx.prefs.gamepad_button_labels;
        for (b, x) in [(BACK, cx - 37.0), (button::START, cx - 11.0)] {
            let g = controls::button_glyph(labels, b);
            ctx.draw_element(g, 0, x, hint_y + 3.0, SHADOW_LAYER, Align::Center, Color::rgba(0.0, 0.0, 0.0, 0.16), 0.9, 0.9, false, false);
            ctx.draw_element(g, 0, x, hint_y + 1.0, MAIN_LAYER, Align::Center, Color::WHITE, 0.9, 0.9, false, false);
        }
        ctx.draw_string_shadow("+", &mut co, cx - 28.0, hint_y, FONT_LAYER, Align::Left, DEFAULT_COLOR, Style::full(0.6, 0.4, 0.0, 0.0, 0.46, 0.88, 1.0));
        ctx.draw_string_shadow("to exit", &mut co, cx, hint_y + 1.0, FONT_LAYER, Align::Left, DEFAULT_COLOR, Style::full(0.8, 0.4, 0.0, 0.0, 0.46, 0.8, 1.0));
    }

    fn nav_flags(&self) -> u8 {
        controls::NAV_KEYBOARD
    }
}
