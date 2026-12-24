//! `ControlsOptionsSection` (remapping, toggle run, the gamepad labels, reset) and `RemapControlsSection` (each
//! action's keys and gamepad buttons, up to six, captured from the next key or button). The port has one local
//! player, so there is one remapping page, as in a C++ build without multiplayer.

use super::options::{clip_rect, ListSection};
use super::widgets::{Event, List, Widget};
use super::{act, out_cubic, out_elastic, res, Ctx, Layer, Rect, Req, Section, FONT_LAYER, MAIN_LAYER, SHADOW_LAYER};
use crate::canvas::{Align, Color};
use crate::controls::{self, pa, MAX_TARGET_COUNT};
use crate::font::{Style, DEFAULT_COLOR, RANDOM_COLOR, TRANSPARENT_RANDOM_COLOR};
use crate::prefs::opt;
use crate::i18n::tr;

mod it {
    pub const REMAP: u32 = 0;
    pub const TOGGLE_RUN: u32 = 1;
    pub const LABELS: u32 = 2;
    pub const PS_EXTENDED: u32 = 3;
    pub const RESET: u32 = 4;
    pub const DIAGNOSTICS: u32 = 5;
}

/// `40 * 8 / 7`
const ACTION_HEIGHT: f32 = 45.0;

fn enabled(on: bool) -> &'static str {
    if on {
        tr("Enabled")
    } else {
        tr("Disabled")
    }
}

/// `ControlsOptionsSection`
pub struct ControlsOptionsSection {
    s: ListSection,
}

impl ControlsOptionsSection {
    pub fn new(ctx: &Ctx) -> ControlsOptionsSection {
        let mut list = List::scroll_view();
        list.add(Widget::item(it::REMAP, tr("Remap Controls"))).height = ACTION_HEIGHT;
        list.add(Widget::choice(it::TOGGLE_RUN, tr("Toggle Run"), ""));
        list.add(Widget::choice(it::LABELS, tr("Gamepad Button Labels"), ""));
        list.add(Widget::choice(it::PS_EXTENDED, tr("Extended PlayStation™ Support"), ""));
        list.add(Widget::item(it::DIAGNOSTICS, tr("Input Diagnostics"))).height = ACTION_HEIGHT;
        list.add(Widget::item(it::RESET, tr("Reset To Default"))).height = ACTION_HEIGHT;
        let mut s = ControlsOptionsSection { s: ListSection::new(tr("Controls"), list) };
        s.refresh(ctx);
        s
    }

    fn refresh(&mut self, ctx: &Ctx) {
        let p = &*ctx.prefs;
        let labels = match p.gamepad_button_labels {
            1 => "PlayStation™",
            2 => "PlayStation™ (Legacy)",
            3 => "Steam Deck",
            4 => "Switch",
            _ => "Xbox",
        };
        let values = [
            (it::TOGGLE_RUN, enabled(p.has(opt::TOGGLE_RUN_ACTION))),
            (it::LABELS, labels),
            (it::PS_EXTENDED, enabled(p.has(opt::PLAYSTATION_EXTENDED_SUPPORT))),
        ];
        for (id, v) in values {
            if let Some(w) = self.s.list.by_id(id) {
                w.set_value(v);
            }
        }
    }
}

impl Section for ControlsOptionsSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        match self.s.update(ctx, time_mult) {
            Some(Event::Activate(it::REMAP)) => ctx.switch_to(Box::new(RemapControlsSection::new())),
            Some(Event::Activate(it::DIAGNOSTICS)) => ctx.switch_to(Box::new(super::input_diag::InputDiagnosticsSection::new())),
            Some(Event::Activate(it::RESET)) => {
                // `ControlScheme::Reset()`
                ctx.prefs.controls = controls::defaults();
                ctx.reqs.push(Req::PrefsChanged);
            }
            Some(Event::Change(id, dir)) => {
                let p = &mut *ctx.prefs;
                match id {
                    it::TOGGLE_RUN => {
                        let on = p.has(opt::TOGGLE_RUN_ACTION);
                        p.set(opt::TOGGLE_RUN_ACTION, !on);
                    }
                    it::LABELS => p.gamepad_button_labels = ((p.gamepad_button_labels as i32 + dir + 5) % 5) as u8,
                    it::PS_EXTENDED => {
                        let on = p.has(opt::PLAYSTATION_EXTENDED_SUPPORT);
                        p.set(opt::PLAYSTATION_EXTENDED_SUPPORT, !on);
                    }
                    _ => return,
                }
                ctx.reqs.push(Req::PrefsChanged);
                self.refresh(ctx);
            }
            _ => {}
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        self.s.draw(ctx, layer);
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(clip_rect(c))
    }
}

/// `40 * 5 / 8`
const ROW_HEIGHT: f32 = 25.0;

const ACTIONS: [&str; 21] = [
    "Left",
    "Right",
    "Up",
    "Down",
    "Buttstomp",
    "Fire",
    "Jump",
    "Run",
    "Change Weapon",
    "Back",
    "Toggle Console",
    "Weapon 1",
    "Weapon 2",
    "Weapon 3",
    "Weapon 4",
    "Weapon 5",
    "Weapon 6",
    "Weapon 7",
    "Weapon 8",
    "Weapon 9",
    "Weapon 10",
];

/// `RemapControlsSection`
pub struct RemapControlsSection {
    s: ListSection,
    player: usize,
    column: usize,
    timeout: f32,
    hint_animation: f32,
    animation: f32,
    waiting: bool,
    /// after a capture, the list waits until everything is let go (the assigned key may be one of its own)
    hold: bool,
}

impl RemapControlsSection {
    pub fn new() -> RemapControlsSection {
        let mut list = List::scroll_view();
        for i in 0..ACTIONS.len() {
            list.add(Widget::custom(i as u32, ROW_HEIGHT));
        }
        RemapControlsSection {
            s: ListSection::new("", list),
            player: 0,
            column: 0,
            timeout: 0.0,
            hint_animation: 0.0,
            animation: 0.0,
            waiting: false,
            hold: false,
        }
    }

    fn row(&self) -> Option<usize> {
        (self.s.list.selected >= 0).then_some(self.s.list.selected as usize).filter(|&r| r < ACTIONS.len())
    }

    /// `ClampColumn()`
    fn clamp_column(&mut self, ctx: &Ctx, row: usize) {
        let n = ctx.prefs.controls[self.player][row].len();
        self.column = self.column.min(n).min(MAX_TARGET_COUNT - 1);
    }

    /// `StartCapture()`
    fn start_capture(&mut self) {
        self.animation = 0.0;
        self.hint_animation = 0.0;
        self.timeout = 20.0 * 60.0;
        self.waiting = true;
        controls::with_input(|i| i.fresh.clear());
    }

    fn end_capture(&mut self, ctx: &mut Ctx) {
        ctx.sfx("MenuSelect", 0.5);
        self.waiting = false;
        self.hold = true;
    }

    /// `HasCollision()`: the action and the slot that have the target already (Down and Buttstomp may share)
    fn collision(&self, ctx: &Ctx, action: usize, target: u32) -> Option<(usize, usize)> {
        for (i, m) in ctx.prefs.controls[self.player].iter().enumerate() {
            if (action == pa::DOWN && i == pa::BUTTSTOMP) || (action == pa::BUTTSTOMP && i == pa::DOWN) {
                continue;
            }
            if let Some(j) = m.iter().position(|&t| t == target) {
                return Some((i, j));
            }
        }
        None
    }

    fn capture(&mut self, ctx: &mut Ctx, time_mult: f32) {
        let Some(action) = self.row() else {
            self.waiting = false;
            return;
        };
        if self.timeout <= 0.0 {
            self.end_capture(ctx);
            return;
        }
        self.timeout -= time_mult;
        let fresh = controls::with_input(|i| std::mem::take(&mut i.fresh));
        for target in fresh {
            if target == controls::K_ESCAPE {
                self.end_capture(ctx);
                return;
            }
            match self.collision(ctx, action, target) {
                None => {
                    let m = &mut ctx.prefs.controls[self.player][action];
                    if self.column < m.len() {
                        m[self.column] = target;
                    } else {
                        m.push(target);
                    }
                    self.end_capture(ctx);
                    ctx.reqs.push(Req::PrefsChanged);
                    return;
                }
                Some((a, j)) if a == action && j == self.column => {
                    self.end_capture(ctx);
                    return;
                }
                Some(_) => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row(&self, ctx: &mut Ctx, row: usize, bounds: Rect, selected: bool, co: &mut i32) {
        let cx = ctx.view.0 as f32 * 0.5;
        let y = bounds.y + bounds.h * 0.5;
        let weapon;
        let name = if row >= 11 && row < 21 {
            // `_f("Weapon {}", i + 1)`
            weapon = crate::i18n::trf("Weapon {}", &[&(row - 10).to_string()]);
            weapon.as_str()
        } else {
            tr(ACTIONS[row])
        };
        let labels = ctx.prefs.gamepad_button_labels;
        let targets = ctx.prefs.controls[self.player][row].clone();
        if selected {
            ctx.draw_element(res::MENU_GLOW, 0, cx, y, MAIN_LAYER - 200, Align::Center, Color::rgba(1.0, 1.0, 1.0, 0.1), 26.0, 5.0, true, true);
        }
        let w = ctx.measure(name, 0.8, 1.0).0;
        let color = if selected && self.waiting {
            Color::rgba(0.62, 0.44, 0.34, 0.5)
        } else if selected {
            Color::rgba(0.48, 0.48, 0.48, 0.5)
        } else {
            DEFAULT_COLOR
        };
        let scale = if w > 120.0 {
            if w > 150.0 {
                0.68
            } else {
                0.72
            }
        } else {
            0.8
        };
        ctx.draw_string_shadow(name, co, cx * 0.3, y, MAIN_LAYER - 100, Align::Left, color, Style::new(scale));

        let small = Style::full(0.75, 0.0, 0.0, 0.0, 0.4, 0.6, 1.0);
        for (j, &data) in targets.iter().enumerate() {
            let x = cx * (0.81 + j as f32 * 0.2);
            let mut value = String::new();
            if data & controls::GAMEPAD_MASK != 0 {
                let pad = ((data & controls::GAMEPAD_INDEX_MASK) >> 16) as usize;
                if selected && self.column == j {
                    value = "<    >".to_string();
                }
                let ones: String = "1".repeat(pad + 1);
                if data & controls::GAMEPAD_ANALOG_MASK != 0 {
                    let (glyph, axis_name) = controls::axis_glyph(labels, data & controls::BUTTON_MASK);
                    if glyph >= 0 {
                        ctx.draw_element(glyph, 0, x + 2.0, y + 2.0, SHADOW_LAYER, Align::Center, Color::rgba(0.0, 0.0, 0.0, 0.16), 1.0, 1.0, false, false);
                        ctx.draw_element(glyph, 0, x + 2.0, y, MAIN_LAYER, Align::Center, Color::rgba(1.0, 1.0, 1.0, 1.0), 1.0, 1.0, false, false);
                        ctx.draw_string_shadow(&ones, co, x + 4.0, y - 5.0, FONT_LAYER, Align::Left, DEFAULT_COLOR, small);
                        let sign = if data & controls::GAMEPAD_NEGATIVE_MASK != 0 { '-' } else { '+' };
                        let st = Style::full(0.75, 0.0, 0.0, 0.0, 0.4, 0.9, 1.0);
                        ctx.draw_string_shadow(&format!("{sign} {axis_name}"), co, x - 10.0, y + 6.0, FONT_LAYER, Align::Left, DEFAULT_COLOR, st);
                    }
                } else {
                    let glyph = controls::button_glyph(labels, data & controls::BUTTON_MASK);
                    if glyph >= 0 {
                        ctx.draw_element(glyph, 0, x + 2.0, y + 2.0, SHADOW_LAYER, Align::Center, Color::rgba(0.0, 0.0, 0.0, 0.16), 1.0, 1.0, false, false);
                        ctx.draw_element(glyph, 0, x + 2.0, y, MAIN_LAYER, Align::Center, Color::rgba(1.0, 1.0, 1.0, 1.0), 1.0, 1.0, false, false);
                        ctx.draw_string_shadow(&ones, co, x + 4.0, y - 5.0, FONT_LAYER, Align::Left, DEFAULT_COLOR, small);
                    }
                }
            } else {
                value = controls::key_name(data & controls::BUTTON_MASK);
            }
            if !value.is_empty() {
                if selected && self.column == j {
                    let size = 0.5 + out_elastic(self.animation) * 0.5;
                    let color = if self.waiting {
                        Color::rgba(0.62, 0.44, 0.34, 0.5)
                    } else if row == pa::MENU && self.column == 0 {
                        TRANSPARENT_RANDOM_COLOR
                    } else {
                        RANDOM_COLOR
                    };
                    let st = Style::full(size, 0.7, 1.1, 1.1, 0.4, 0.9, 1.0);
                    ctx.draw_string_shadow(&value, co, x, y, MAIN_LAYER - 10, Align::Center, color, st);
                } else {
                    ctx.draw_string_shadow(&value, co, x, y, MAIN_LAYER - 20, Align::Center, DEFAULT_COLOR, Style::new(0.8));
                }
            }
        }
        let n = targets.len();
        let x = cx * (0.81 + n as f32 * 0.2) + 2.0;
        if selected && self.column == n {
            let size = 0.5 + out_elastic(self.animation) * 0.5;
            let color = if self.waiting { Color::rgba(0.62, 0.44, 0.34, 0.5) } else { Color::rgba(0.44, 0.62, 0.34, 0.5) };
            let st = Style::full(size, 0.7, 1.1, 1.1, 0.4, 0.9, 1.0);
            ctx.draw_string_shadow("+", co, x, y, MAIN_LAYER - 10, Align::Center, color, st);
        } else {
            ctx.draw_string_shadow("+", co, x, y, MAIN_LAYER - 20, Align::Center, Color::rgba(0.42, 0.42, 0.42, 0.42), Style::new(0.8));
        }
    }
}

impl Default for RemapControlsSection {
    fn default() -> Self {
        RemapControlsSection::new()
    }
}

impl Section for RemapControlsSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.animation < 1.0 {
            self.animation = (self.animation + time_mult * 0.016).min(1.0);
        }
        if self.hint_animation < 1.0 {
            self.hint_animation = (self.hint_animation + time_mult * 0.1).min(1.0);
        }
        if self.waiting {
            self.capture(ctx, time_mult);
            return;
        }
        if self.hold {
            if ctx.pressed & 0xffff != 0 {
                return;
            }
            self.hold = false;
        }

        let before = self.s.list.selected;
        let ev = self.s.update(ctx, time_mult);
        if self.s.list.selected != before {
            if let Some(r) = self.row() {
                self.clamp_column(ctx, r);
            }
            self.animation = 0.0;
        }
        let Some(row) = self.row() else { return };
        if let Some(Event::Activate(_)) = ev {
            if !(row == pa::MENU && self.column == 0) {
                self.start_capture();
            }
            return;
        }
        let n = ctx.prefs.controls[self.player][row].len();
        if ctx.hit(act::CHANGE_WEAPON) {
            if !(row == pa::MENU && self.column == 0) && self.column < n {
                ctx.prefs.controls[self.player][row].remove(self.column);
                ctx.sfx("MenuSelect", 0.5);
                ctx.reqs.push(Req::PrefsChanged);
            }
        } else if ctx.hit(act::LEFT) {
            ctx.sfx("MenuSelect", 0.5);
            self.animation = 0.0;
            if self.column > 0 {
                self.column -= 1;
            } else {
                self.column = n.min(MAX_TARGET_COUNT - 1);
            }
        } else if ctx.hit(act::RIGHT) {
            ctx.sfx("MenuSelect", 0.5);
            self.animation = 0.0;
            if self.column < n.min(MAX_TARGET_COUNT - 1) {
                self.column += 1;
            } else {
                self.column = 0;
            }
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        let c = ctx.content;
        let cx = c.x + c.w * 0.5;
        let top = c.y + 31.0;
        match layer {
            Layer::Background => {
                ctx.draw_menu_frame(cx, top, c.y + c.h - 42.0);
                let mut co = 0;
                let st = Style::full(0.9, 0.7, 1.1, 1.1, 0.4, 0.9, 1.0);
                ctx.draw_string_shadow(tr("Remap Controls"), &mut co, cx, top - 21.0, FONT_LAYER, Align::Center, Color::rgba(0.46, 0.46, 0.46, 0.5), st);

                let mut hint_y = c.y + c.h;
                if ctx.view.1 < 300 {
                    hint_y -= 9.0;
                }
                let hint = Style::full(0.7, 0.4, 0.0, 0.0, 0.0, 0.9, 1.0);
                if self.waiting {
                    let mut color = DEFAULT_COLOR;
                    color.a = self.hint_animation;
                    let y = hint_y - 18.0 * out_cubic(self.hint_animation);
                    ctx.draw_string_shadow(tr("Press any key or button to assign"), &mut co, cx, y, FONT_LAYER, Align::Center, color, hint);
                } else if let Some(row) = self.row() {
                    let n = ctx.prefs.controls[self.player][row].len();
                    if (self.column < n || self.column == MAX_TARGET_COUNT - 1) && !(row == pa::MENU && self.column == 0) {
                        let y = hint_y - 18.0;
                        ctx.draw_string_shadow(&format!("\x0c[c:#d0705d]{}\x0c[/c] │", tr("Change Weapon")), &mut co, cx - 15.0, y, FONT_LAYER, Align::Right, DEFAULT_COLOR, hint);
                        let glyph = controls::button_glyph(ctx.prefs.gamepad_button_labels, controls::button::Y);
                        ctx.draw_element(glyph, 0, cx - 2.0, y + 2.0, SHADOW_LAYER, Align::Center, Color::rgba(0.0, 0.0, 0.0, 0.16), 0.8, 0.8, false, false);
                        ctx.draw_element(glyph, 0, cx - 2.0, y, MAIN_LAYER, Align::Center, Color::rgba(1.0, 1.0, 1.0, 1.0), 0.8, 0.8, false, false);
                        ctx.draw_string_shadow(tr("to remove assignment"), &mut co, cx + 8.0, y, FONT_LAYER, Align::Left, DEFAULT_COLOR, hint);
                    }
                }
            }
            Layer::Clipped => {
                let mut co = 0;
                let mut list = std::mem::replace(&mut self.s.list, List::scroll_view());
                list.draw(ctx, clip_rect(c), &mut co, &mut |ctx, w, b, co| self.draw_row(ctx, w.id as usize, b, w.selected, co));
                self.s.list = list;
            }
            Layer::Overlay => {}
        }
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(clip_rect(c))
    }
}
