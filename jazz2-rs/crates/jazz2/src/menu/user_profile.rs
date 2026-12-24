//! `UserProfileOptionsSection`: the player's name, fur colours (with a recoloured preview of the characters) and
//! where they apply, the Discord switch and the unique player ID (copied with fire). Changes are saved at once
//! ([`Req::PrefsChanged`]) where the C++ saves when the page closes.

use super::options::ListSection;
use super::widgets::{Event, Kind, List, Widget};
use super::{act, Ctx, Layer, Rect, Req, Section, FONT_LAYER, MAIN_LAYER};
use crate::canvas::{Align, Color};
use crate::font::{Style, DEFAULT_COLOR, TRANSPARENT_DEFAULT_COLOR};
use crate::i18n::tr;
use crate::prefs::opt;
use jazz2_core::content::sprite_palette::{
    build_player_color_palette, fur_scheme_index, hue_shift_degrees_for_gradient, shift_hue, FUR_HUE_SHIFT_FLAG,
    FUR_SECTION_SIZE,
};
use std::rc::Rc;

/// `MaxPlayerNameLength`
const MAX_PLAYER_NAME_LENGTH: usize = 24;
/// `FurGradientStarts` (0: the original colours; 0x38 has no proper gradient)
const FUR_GRADIENT_STARTS: [u8; 10] = [0x00, 0x10, 0x18, 0x20, 0x28, 0x30, 0x40, 0x48, 0x50, 0x58];
/// `CharacterPreviewJazz` / `Spaz` / `Lori` and their `PlayerType`s
const PREVIEWS: [(i32, u8); 3] = [(14, 1), (15, 2), (16, 4)];

mod id {
    pub const DISCORD: u32 = 0;
    pub const NAME: u32 = 1;
    pub const FUR: u32 = 2; // ..= 5
    pub const COLOR_MODE: u32 = 6;
    pub const UNIQUE_ID: u32 = 7;
}

pub struct UserProfileOptionsSection {
    s: ListSection,
    fur_color: u32,
    /// the previews baked for this fur colour
    preview_color: Option<u32>,
    previews: [Option<Rc<crate::canvas::Image>>; 3],
}

/// The ID as the C++ shows it: 16 bytes in upper-case hex pairs, 2 bytes a group
fn unique_id_text(uuid: &[u8; 16]) -> String {
    uuid.chunks(2).map(|c| format!("{:02X}{:02X}", c[0], c[1])).collect::<Vec<_>>().join(":")
}

fn color_mode_text(mode: u8) -> &'static str {
    match mode {
        1 => tr("Online and first local player"),
        2 => tr("Online and all local players"),
        _ => tr("Online only"),
    }
}

impl UserProfileOptionsSection {
    pub fn new(ctx: &Ctx) -> UserProfileOptionsSection {
        let in_game = ctx.in_game;
        let p = &*ctx.prefs;
        let mut name = p.player_name.clone();
        if name.is_empty() {
            name = std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default();
            if name.is_empty() {
                name = "Unknown".to_string();
            }
        }
        let mut list = List::scroll_view();
        let discord = list.add(Widget::choice(id::DISCORD, tr("Discord Integration"), "").read_only(in_game));
        discord.height = 64.0;
        let mut name_input = Widget::text(id::NAME, tr("Player Name"), &name, MAX_PLAYER_NAME_LENGTH).read_only(in_game);
        name_input.height = 56.0;
        list.add(name_input);
        let fur_labels = [tr("Primary Fur"), tr("Secondary Fur"), tr("Weapon"), tr("Miscellaneous")];
        for (i, label) in fur_labels.iter().enumerate() {
            list.add(Widget::value(id::FUR + i as u32, label, 52.0, true, false).read_only(in_game));
        }
        list.add(Widget::choice(id::COLOR_MODE, tr("Apply Custom Colors"), "").read_only(in_game));
        list.add(Widget::value(id::UNIQUE_ID, tr("Unique Player ID"), 64.0, false, true));
        let mut s = UserProfileOptionsSection {
            s: ListSection::new(tr("User Profile"), list),
            fur_color: p.player_fur_color,
            preview_color: None,
            previews: [None, None, None],
        };
        s.refresh(ctx);
        s
    }

    fn refresh(&mut self, ctx: &Ctx) {
        let p = &*ctx.prefs;
        let discord = if p.has(opt::ENABLE_DISCORD_INTEGRATION) { tr("Enabled") } else { tr("Disabled") };
        if let Some(w) = self.s.list.by_id(id::DISCORD) {
            w.set_value(discord);
        }
        if let Some(w) = self.s.list.by_id(id::COLOR_MODE) {
            w.set_value(color_mode_text(p.player_colors));
        }
    }

    /// `CycleFurSection()`: Default and the gradients, then their hue-shifted twins
    fn cycle_fur_section(&mut self, section: u32, direction: i32) {
        let mut variants: Vec<u8> = FUR_GRADIENT_STARTS.to_vec();
        for &g in &FUR_GRADIENT_STARTS {
            if g != 0 && hue_shift_degrees_for_gradient(g as i32) != 0.0 {
                variants.push(g | FUR_HUE_SHIFT_FLAG);
            }
        }
        let shift = section * 8;
        let current = ((self.fur_color >> shift) & 0xFF) as u8;
        let index = variants.iter().position(|&v| v == current).unwrap_or(0) as i32;
        let count = variants.len() as i32;
        let value = variants[((index + direction + count) % count) as usize];
        self.fur_color = (self.fur_color & !(0xFF << shift)) | ((value as u32) << shift);
    }

    /// `DrawValue` of a fur row: "Default", or the gradient's colours as a strip
    fn draw_fur_value(&self, ctx: &mut Ctx, section: u32, cx: f32, y: f32, co: &mut i32, selected: bool, read_only: bool) {
        let packed = (self.fur_color >> (section * 8)) & 0xFF;
        let base = packed & !(FUR_HUE_SHIFT_FLAG as u32);
        let hue_shift = packed & FUR_HUE_SHIFT_FLAG as u32 != 0;
        if base == 0 {
            let c = if selected {
                Color::rgba(0.46, 0.46, 0.46, if read_only { 0.36 } else { 0.5 })
            } else if read_only {
                TRANSPARENT_DEFAULT_COLOR
            } else {
                DEFAULT_COLOR
            };
            ctx.draw_string_shadow(tr("Default"), co, cx, y, FONT_LAYER - 10, Align::Center, c, Style::new(0.8));
            return;
        }
        const SWATCH_W: f32 = 10.0;
        let start_x = cx - (FUR_SECTION_SIZE as f32 * SWATCH_W) * 0.5;
        let alpha = if read_only { 0.6 } else { 1.0 };
        for i in 0..FUR_SECTION_SIZE {
            let mut c = ctx.res.palette.get((base as usize + i) & 0xFF).copied().unwrap_or(0);
            if hue_shift {
                c = shift_hue(c, hue_shift_degrees_for_gradient(base as i32));
            }
            let color = Color::rgba(
                (c & 0xFF) as f32 / 255.0,
                ((c >> 8) & 0xFF) as f32 / 255.0,
                ((c >> 16) & 0xFF) as f32 / 255.0,
                alpha,
            );
            ctx.draw_solid(start_x + i as f32 * SWATCH_W, y, FONT_LAYER - 10, Align::Left, (SWATCH_W, 14.0), color, false);
        }
    }

    /// The characters in the chosen colours, in a row right of the options (`OnDraw()`)
    fn draw_previews(&mut self, ctx: &mut Ctx) {
        if self.preview_color != Some(self.fur_color) {
            self.preview_color = Some(self.fur_color);
            let base: Vec<u32> = ctx.res.palette.iter().take(256).copied().collect();
            for (slot, &(state, ty)) in self.previews.iter_mut().zip(&PREVIEWS) {
                let pal = build_player_color_palette(&base, self.fur_color, fur_scheme_index(ty));
                *slot = ctx.res.image_with_palette(state, &pal);
            }
        }
        let c = ctx.content;
        let cx = c.x + c.w * 0.5;
        let top = c.y + 31.0;
        let bottom = c.y + c.h - 42.0;
        let available: Vec<(usize, i32, f32)> = PREVIEWS
            .iter()
            .enumerate()
            .filter(|(i, _)| self.previews[*i].is_some())
            .filter_map(|(i, &(state, _))| ctx.res.element(state).map(|(_, g)| (i, state, g.frame_dimensions.0 as f32)))
            .collect();
        if available.is_empty() {
            return;
        }
        const STEP_AT_FULL_SIZE: f32 = 32.0;
        let widest = available.iter().map(|a| a.2).fold(0.0, f32::max);
        let n = available.len() as f32;
        let left_edge = cx + 130.0;
        let right_edge = (cx + 340.0).min(c.x + c.w - 8.0);
        let row_width = STEP_AT_FULL_SIZE * (n - 1.0) + widest;
        let scale = ((right_edge - left_edge) / row_width).min(1.0);
        if scale < 0.5 {
            return;
        }
        let step = STEP_AT_FULL_SIZE * scale;
        let row_cx = (cx + 200.0).min(right_edge - row_width * scale * 0.5);
        let row_y = (top + bottom) * 0.5;
        let mut slot_x = row_cx - step * (n - 1.0) * 0.5;
        for &(i, state, _) in &available {
            let Some(img) = self.previews[i].clone() else { continue };
            let Some((a, _)) = ctx.res.element(state) else { continue };
            let frame_count = a.frame_count.max(1);
            let duration = if a.anim_duration > 0.0 { a.anim_duration } else { 1.0 };
            let frame = a.frame_offset + ((ctx.anim_time * frame_count as f32 / duration) as i32) % frame_count;
            ctx.draw_frame_of(&img, state, frame, slot_x, row_y, MAIN_LAYER, scale);
            slot_x += step;
        }
    }

    fn save(&self, ctx: &mut Ctx) {
        ctx.prefs.player_fur_color = self.fur_color;
        ctx.reqs.push(Req::PrefsChanged);
    }
}

impl Section for UserProfileOptionsSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        let was_editing = self.s.list.is_capturing();
        if let Some(Event::Commit(id::NAME, name)) = self.s.text_events(ctx) {
            ctx.prefs.player_name = name;
            ctx.reqs.push(Req::PrefsChanged);
        }
        // `OnBackPressed()`: the back action ends the editing first
        if self.s.list.is_capturing() && ctx.hit(act::MENU) {
            self.s.list.cancel_edit(ctx);
            return;
        }
        let event = self.s.update(ctx, time_mult);
        if was_editing && self.s.list.is_capturing() && ctx.hit(act::RUN) {
            self.s.list.cancel_edit(ctx);
        }
        match event {
            Some(Event::Commit(id::NAME, name)) => {
                ctx.prefs.player_name = name;
                ctx.reqs.push(Req::PrefsChanged);
            }
            Some(Event::Change(id::DISCORD, _)) => {
                let on = ctx.prefs.has(opt::ENABLE_DISCORD_INTEGRATION);
                ctx.prefs.set(opt::ENABLE_DISCORD_INTEGRATION, !on);
                ctx.reqs.push(Req::PrefsChanged);
            }
            Some(Event::Change(i, dir)) if (id::FUR..id::FUR + 4).contains(&i) => {
                self.cycle_fur_section(i - id::FUR, dir);
                self.save(ctx);
            }
            Some(Event::Change(id::COLOR_MODE, dir)) => {
                ctx.prefs.player_colors = ((ctx.prefs.player_colors.min(2) as i32 + dir).rem_euclid(3)) as u8;
                ctx.reqs.push(Req::PrefsChanged);
            }
            Some(Event::Activate(id::UNIQUE_ID)) => {
                // (the sound plays when the text reaches the clipboard)
                ctx.reqs.push(Req::Clipboard(unique_id_text(&ctx.prefs.unique_player_id)));
            }
            _ => return,
        }
        self.refresh(ctx);
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        let uuid = unique_id_text(&ctx.prefs.unique_player_id);
        let mut s = std::mem::replace(&mut self.s, ListSection::new("", List::scroll_view()));
        let this = &*self;
        let mut custom = |ctx: &mut Ctx, w: &Widget, b: Rect, co: &mut i32| {
            let Kind::Value { read_only, .. } = w.kind else { return };
            let cx = b.x + b.w * 0.5;
            let y = b.y + b.h * 0.5 + 22.0;
            if (id::FUR..id::FUR + 4).contains(&w.id) {
                this.draw_fur_value(ctx, w.id - id::FUR, cx, y, co, w.selected, read_only);
            } else if w.id == id::UNIQUE_ID {
                let c = if w.selected { Color::rgba(0.46, 0.46, 0.46, 0.5) } else { DEFAULT_COLOR };
                ctx.draw_string_shadow(&uuid, co, cx, y, FONT_LAYER - 10, Align::Center, c, Style::new(0.8));
            }
        };
        s.draw_with(ctx, layer, &mut custom);
        self.s = s;
        if layer == Layer::Background {
            self.draw_previews(ctx);
        }
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(super::options::clip_rect(c))
    }

    /// `GetNavigationFlags()`: only gamepads navigate while the name is typed
    fn nav_flags(&self) -> u8 {
        if self.s.list.is_capturing() {
            crate::controls::NAV_GAMEPADS
        } else {
            crate::controls::NAV_ALL
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_and_cycling() {
        let mut u = [0u8; 16];
        u[0] = 0xAB;
        u[15] = 0x01;
        assert_eq!(unique_id_text(&u), "AB00:0000:0000:0000:0000:0000:0000:0001");
        let mut s = UserProfileOptionsSection {
            s: ListSection::new("", List::scroll_view()),
            fur_color: 0,
            preview_color: None,
            previews: [None, None, None],
        };
        // 10 bases + 9 twins; backwards from Default lands on the last twin
        s.cycle_fur_section(1, -1);
        assert_eq!(s.fur_color, (0x58 | 0x80) << 8);
        s.cycle_fur_section(1, 1);
        assert_eq!(s.fur_color, 0);
        s.cycle_fur_section(0, 1);
        assert_eq!(s.fur_color, 0x10);
    }
}
