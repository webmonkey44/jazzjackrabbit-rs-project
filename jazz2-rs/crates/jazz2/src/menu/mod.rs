//! The menus (`UI::Menu`): the main menu with its animated background, logo and section stack, and the
//! sections. `MenuContainerBase`'s drawing primitives and `IMenuContainer`'s painters are [`Ctx`]'s methods;
//! a section asks the container for things (switch, leave, start a level, play a sound) through [`Req`].
//!
//! Drawing goes through three [`Canvas`]es as in the C++ `UpscaleRenderPass`: the background (the whole view),
//! the clipped middle layer (the top section's clip rectangle) and the overlay, flushed in that order.

pub mod about;
pub mod begin;
pub mod controls;
pub mod custom_levels;
pub mod highscores;
pub mod input_diag;
pub mod language;
pub mod episodes;
pub mod first_run;
pub mod help;
pub mod in_game;
pub mod options;
pub mod pause;
pub mod start_game;
pub mod user_profile;
pub mod widgets;

use crate::canvas::{Align, Canvas, Color, Image};
use crate::font::{Font, Style, DEFAULT_COLOR, RANDOM_COLOR, TRANSPARENT_DEFAULT_COLOR, TRANSPARENT_RANDOM_COLOR};
use crate::prefs::Prefs;
use jazz2_core::content::metadata::{GenericGraphic, Metadata};
use jazz2_core::game::{LevelInit, LevelLoader};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub const MAIN_LAYER: u16 = 600;
pub const SHADOW_LAYER: u16 = 580;
pub const BACKGROUND_LAYER: u16 = 550;
pub const FONT_LAYER: u16 = 700;
pub const FONT_SHADOW_LAYER: u16 = 620;

/// `Menu::Resources`
#[allow(dead_code)]
pub mod res {
    pub const MENU_CARROT: i32 = 0;
    pub const SNOW: i32 = 1;
    pub const MENU_LINE: i32 = 2;
    pub const MENU_LINE_ARROW: i32 = 3;
    pub const MENU_DIM: i32 = 4;
    pub const MENU_GLOW: i32 = 5;
    pub const REST_IN_PEACE: i32 = 23;
    pub const PICKUP_GEM_RED: i32 = 30;
    pub const PICKUP_STOPWATCH: i32 = 34;
    pub const EPISODE_COMPLETE: i32 = 10;
    pub const MENU_DIFFICULTY_JAZZ: i32 = 11;
    pub const MENU_DIFFICULTY_SPAZ: i32 = 12;
    pub const MENU_DIFFICULTY_LORI: i32 = 13;
    pub const LORI_EXISTS_CHECK: i32 = 126;
}

/// `PlayerAction`s the menus read (bits of [`Ctx::pressed`]; the previous frame's are 16 bits up)
pub mod act {
    pub const LEFT: u32 = 0;
    pub const RIGHT: u32 = 1;
    pub const UP: u32 = 2;
    pub const DOWN: u32 = 3;
    pub const FIRE: u32 = 5;
    #[allow(dead_code)]
    pub const JUMP: u32 = 6;
    pub const RUN: u32 = 7;
    pub const CHANGE_WEAPON: u32 = 8;
    pub const MENU: u32 = 9;
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// `Easing::OutElastic`
pub fn out_elastic(t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let p = 0.3f32;
    2.0f32.powf(-10.0 * t) * ((t - p * 0.25) * (std::f32::consts::TAU / p)).sin() + 1.0
}

/// `Easing::OutCubic`
fn out_cubic(t: f32) -> f32 {
    let u = 1.0 - t;
    1.0 - u * u * u
}

/// `lerpByTime()`
pub fn lerp_by_time(a: f32, b: f32, ratio: f32, time_mult: f32) -> f32 {
    let r = 1.0 - (1.0 - ratio).powf(time_mult);
    a + (b - a) * r
}

/// The menu's graphics and fonts (`UI/MainMenu` metadata, the small and medium fonts), through one palette
pub struct Res {
    pub metadata: Option<Rc<Metadata>>,
    sheets: HashMap<i32, Option<Rc<GenericGraphic>>>,
    images: RefCell<HashMap<i32, Rc<Image>>>,
    pub small: Option<Font>,
    pub medium: Option<Font>,
    pub palette: Vec<u32>,
}

impl Res {
    pub fn load(loader: &LevelLoader, palette: Vec<u32>) -> Res {
        let metadata = loader.resources.borrow_mut().metadata("UI/MainMenu");
        let mut sheets = HashMap::new();
        if let Some(m) = &metadata {
            for a in &m.animations {
                let g = a
                    .base
                    .clone()
                    .or_else(|| a.deferred.and_then(|d| loader.resources.borrow_mut().graphics(&m.deferred[d].path)));
                sheets.insert(a.state, g);
            }
        }
        let font = |name: &str| {
            loader
                .files
                .read(&format!("Animations/UI/{name}"))
                .and_then(|d| Font::load(&d, &palette).map_err(|e| eprintln!("{name}: {e}")).ok())
        };
        // the gem rows after the palette (`RecreateGemPalettes()`)
        let palette = jazz2_core::content::sprite_palette::with_gem_palettes(&palette);
        Res {
            small: font("font_small.font"),
            medium: font("font_medium.font"),
            metadata,
            sheets,
            images: RefCell::new(HashMap::new()),
            palette,
        }
    }

    /// `FindAnimation()`: the animation and its sheet
    pub fn element(&self, state: i32) -> Option<(&jazz2_core::content::metadata::Animation, Rc<GenericGraphic>)> {
        let m = self.metadata.as_ref()?;
        let a = m.animations.iter().find(|a| a.state == state)?;
        let g = self.sheets.get(&state)?.clone()?;
        Some((a, g))
    }

    pub fn has(&self, state: i32) -> bool {
        self.metadata.as_ref().is_some_and(|m| m.animations.iter().any(|a| a.state == state))
    }

    /// The sheet as RGBA: true colour as stored, indexed through the palette (from `palette_offset`)
    fn image(&self, state: i32) -> Option<Rc<Image>> {
        if let Some(i) = self.images.borrow().get(&state) {
            return Some(i.clone());
        }
        let img = self.bake(state, &self.palette)?;
        self.images.borrow_mut().insert(state, img.clone());
        Some(img)
    }

    /// The sheet through another palette (`DrawTextureWithPalette()`: a player's recolour), not kept
    pub fn image_with_palette(&self, state: i32, palette: &[u32]) -> Option<Rc<Image>> {
        self.bake(state, palette)
    }

    fn bake(&self, state: i32, palette: &[u32]) -> Option<Rc<Image>> {
        let (a, g) = self.element(state)?;
        let px = g.pixels.as_ref()?;
        let (w, h) = (g.sheet_size.0 as usize, g.sheet_size.1 as usize);
        let c = g.channels as usize;
        let off = a.palette_offset as usize;
        let mut out = vec![0u32; w * h];
        for (i, o) in out.iter_mut().enumerate() {
            let Some(p) = px.get(i * c..i * c + c) else { break };
            *o = if g.true_color && c >= 4 {
                u32::from_le_bytes([p[0], p[1], p[2], p[3]])
            } else {
                let idx = p[0] as usize;
                if idx == 0 {
                    0
                } else {
                    let alpha = match c {
                        1 => 255,
                        2 => p[1] as u32,
                        _ => p[3] as u32,
                    };
                    let base = palette.get(idx + off).or_else(|| palette.get(idx)).copied().unwrap_or(0);
                    (base & 0x00ff_ffff) | ((((base >> 24) * alpha) / 255) << 24)
                }
            };
        }
        Some(Image::new(w, h, out))
    }
}

/// What a section asks of its container
pub enum Req {
    Switch(Box<dyn Section>),
    Leave,
    Sfx(&'static str, f32),
    /// `ChangeLevel()`
    ChangeLevel(LevelInit),
    /// in the game: back to it (`ResumeGame()`)
    Resume,
    /// in the game: the level's help pages (`InGameMenu::ShowHelp()`, Extended)
    Help,
    /// in the game: to the main menu (saving the resumable state)
    GoToMainMenu,
    /// `ResumeSavedState()`: the main menu's Continue
    ResumeSaved,
    /// `ApplyPreferencesChanges()`: the volumes (and the rest) are applied and the config is saved
    PrefsChanged,
    /// `ApplyPreferencesChanges(ChangedPreferencesType::MainMenu)` without saving (the first run's preview)
    Apply,
    /// `setClipboardText()` (the menu sound plays when it worked)
    Clipboard(String),
    /// `ApplyPreferencesChanges(ChangedPreferencesType::Language)`: `RecreateSections()`, so every page is made
    /// again in the new language
    Recreate,
    Quit,
}

/// The container as a section sees it (`IMenuContainer`)
pub struct Ctx<'a> {
    pub res: &'a Res,
    pub canvas: &'a mut Canvas,
    /// the background canvas's `AnimTime` (the elements' animations)
    pub anim_time: f32,
    pub view: (i32, i32),
    pub content: Rect,
    /// this frame's actions, last frame's 16 bits up
    pub pressed: u32,
    pub prefs: &'a mut Prefs,
    pub loader: &'a LevelLoader,
    /// `MainMenu::DrawStringShadow()`'s logo transition (1: done; the in-game menu has none)
    pub text_transition: f32,
    pub reqs: &'a mut Vec<Req>,
    pub in_game: bool,
}

impl Ctx<'_> {
    pub fn sfx(&mut self, name: &'static str, gain: f32) {
        self.reqs.push(Req::Sfx(name, gain));
    }

    pub fn switch_to(&mut self, s: Box<dyn Section>) {
        self.reqs.push(Req::Switch(s));
    }

    pub fn leave(&mut self) {
        self.reqs.push(Req::Leave);
    }

    pub fn pressed(&self, a: u32) -> bool {
        self.pressed & (1 << a) != 0
    }

    pub fn hit(&self, a: u32) -> bool {
        self.pressed & ((1 << a) | (1 << (16 + a))) == 1 << a
    }

    /// `MenuLayout::Blend()`
    pub fn blend(&self, compact: f32, full: f32) -> f32 {
        let t = ((self.view.1 - 272) as f32 / (400 - 272) as f32).clamp(0.0, 1.0);
        compact + (full - compact) * t
    }

    pub fn measure(&self, text: &str, scale: f32, char_spacing: f32) -> (f32, f32) {
        self.res.small.as_ref().map_or((0.0, 0.0), |f| f.measure(text, scale, char_spacing, 1.0))
    }

    /// `DrawElement()` with a frame (-1: the animation's frame at `AnimTime`), scaled
    #[allow(clippy::too_many_arguments)]
    pub fn draw_element(
        &mut self,
        state: i32,
        frame: i32,
        x: f32,
        y: f32,
        z: u16,
        align: Align,
        color: Color,
        sx: f32,
        sy: f32,
        additive: bool,
        unaligned: bool,
    ) {
        let Some((a, g)) = self.res.element(state) else { return };
        let Some(img) = self.res.image(state) else { return };
        let frame = if frame < 0 {
            if a.frame_count <= 1 || a.anim_duration <= 0.0 {
                a.frame_offset
            } else {
                a.frame_offset + ((self.anim_time * a.frame_count as f32 / a.anim_duration) as i32) % a.frame_count
            }
        } else {
            frame
        };
        let size = (g.frame_dimensions.0 as f32 * sx, g.frame_dimensions.1 as f32 * sy);
        let (mut px, mut py) = align.apply(x, y, size.0, size.1);
        if !unaligned {
            px = px.round();
            py = py.round();
        }
        let (rx, ry, rw, rh, ox, oy) = frame_rect(&g, frame);
        let size = (rw as f32 * sx, rh as f32 * sy);
        px += ox as f32 * sx;
        py += oy as f32 * sy;
        self.canvas.draw_texture(&img, (px, py), z, size, [rx as f32, ry as f32, rw as f32, rh as f32], color, additive, 0.0, true);
    }

    /// `DrawElement()` with a size and texture coordinates (`texCoords`: w scale, x bias, h scale, y bias)
    #[allow(clippy::too_many_arguments)]
    pub fn draw_element_rect(&mut self, state: i32, x: f32, y: f32, z: u16, align: Align, color: Color, size: (f32, f32), tc: [f32; 4]) {
        let Some(img) = self.res.image(state) else { return };
        let (px, py) = align.apply(x, y, size.0, size.1);
        let (iw, ih) = (img.w as f32, img.h as f32);
        let src = [tc[1] * iw, tc[3] * ih, tc[0] * iw, tc[2] * ih];
        self.canvas.draw_texture(&img, (px.round(), py.round()), z, size, src, color, false, 0.0, true);
    }

    /// `DrawSolid()`
    pub fn draw_solid(&mut self, x: f32, y: f32, z: u16, align: Align, size: (f32, f32), color: Color, additive: bool) {
        let (px, py) = align.apply(x, y, size.0, size.1);
        self.canvas.draw_solid((px.round(), py.round()), z, size, color, additive);
    }

    /// `DrawTexture()`
    #[allow(clippy::too_many_arguments)]
    pub fn draw_image(&mut self, img: &Rc<Image>, x: f32, y: f32, z: u16, align: Align, size: (f32, f32), color: Color, unaligned: bool, linear: bool) {
        let (mut px, mut py) = align.apply(x, y, size.0, size.1);
        if !unaligned {
            px = px.round();
            py = py.round();
        }
        self.canvas.draw_texture(img, (px, py), z, size, [0.0, 0.0, img.w as f32, img.h as f32], color, false, 0.0, linear);
    }

    /// `DrawStringShadow()` (with the main menu's logo transition)
    #[allow(clippy::too_many_arguments)]
    pub fn draw_string_shadow(&mut self, text: &str, char_offset: &mut i32, x: f32, y: f32, z: u16, align: Align, color: Color, st: Style) {
        let Some(font) = self.res.small.as_ref() else { return };
        let mut st = st;
        if self.text_transition < 1.0 {
            let t = (1.0 - self.text_transition) * 2.0;
            st.angle_offset += 0.5 * t;
            st.variance_x += 400.0 * t;
            st.variance_y += 400.0 * t;
            st.speed -= st.speed * 0.6 * t;
        }
        let mut shadow_offset = *char_offset;
        font.draw(self.canvas, text, &mut shadow_offset, x, y + 2.8 * st.scale, FONT_SHADOW_LAYER, align, Color::rgba(0.0, 0.0, 0.0, 0.29), st);
        font.draw(self.canvas, text, char_offset, x, y, z, align, color, st);
    }

    /// `DrawStringGlow()`
    #[allow(clippy::too_many_arguments)]
    pub fn draw_string_glow(&mut self, text: &str, char_offset: &mut i32, x: f32, y: f32, z: u16, align: Align, color: Color, st: Style) {
        let w = self.measure(text, st.scale, st.char_spacing).0;
        self.draw_element(
            res::MENU_GLOW,
            0,
            x,
            y,
            z - 40,
            align,
            Color::rgba(1.0, 1.0, 1.0, 0.4 * st.scale),
            (w + 30.0) * 0.06,
            4.0 * st.scale,
            true,
            true,
        );
        self.draw_string_shadow(text, char_offset, x, y, z, align, color, st);
    }

    /// `DrawMenuFrame()`
    pub fn draw_menu_frame(&mut self, center_x: f32, top: f32, bottom: f32) {
        self.draw_element_rect(
            res::MENU_DIM,
            center_x,
            (top + bottom) * 0.5,
            BACKGROUND_LAYER,
            Align::Center,
            Color::BLACK,
            (680.0, bottom - top + 2.0),
            [1.0, 0.0, 0.4, 0.3],
        );
        self.draw_element(res::MENU_LINE, 0, center_x, top, MAIN_LAYER, Align::Center, Color::WHITE, 1.6, 1.6, false, false);
        self.draw_element(res::MENU_LINE, 1, center_x, bottom, MAIN_LAYER, Align::Center, Color::WHITE, 1.6, 1.6, false, false);
    }

    /// `DrawMenuTitle()`
    pub fn draw_menu_title(&mut self, char_offset: &mut i32, text: &str, center_x: f32, top: f32) {
        self.draw_string_shadow(
            text,
            char_offset,
            center_x,
            top - 21.0,
            FONT_LAYER,
            Align::Center,
            Color::rgba(0.46, 0.46, 0.46, 0.5),
            Style::new(0.9).wobble(0.7, 1.1, 1.1, 0.4).spacing(0.9),
        );
    }

    /// `DrawMenuListItem()`
    #[allow(clippy::too_many_arguments)]
    pub fn draw_menu_list_item(&mut self, char_offset: &mut i32, text: &str, cx: f32, y: f32, selected: bool, animation: f32, transparent: bool) {
        if selected {
            let size = 0.5 + out_elastic(animation) * 0.6;
            self.draw_string_glow(
                text,
                char_offset,
                cx,
                y,
                FONT_LAYER + 10,
                Align::Center,
                if transparent { TRANSPARENT_RANDOM_COLOR } else { RANDOM_COLOR },
                Style::new(size).wobble(0.7, 1.1, 1.1, 0.4).spacing(0.9),
            );
        } else {
            self.draw_string_shadow(
                text,
                char_offset,
                cx,
                y,
                FONT_LAYER,
                Align::Center,
                if transparent { TRANSPARENT_DEFAULT_COLOR } else { DEFAULT_COLOR },
                Style::new(0.9),
            );
        }
    }

    /// `DrawMenuArrows()`
    pub fn draw_menu_arrows(&mut self, char_offset: &mut i32, cx: f32, y: f32, animation: f32, spacing: f32) {
        let size = 0.5 + out_elastic(animation) * 0.6;
        let c = Color::rgba(0.5, 0.5, 0.5, 0.5 * (0.6 + animation).min(1.0));
        self.draw_string_shadow("<", char_offset, cx - 70.0 - spacing - 30.0 * size, y, FONT_LAYER + 20, Align::Right, c, Style::new(0.8).wobble(1.1, -1.1, 0.4, 0.4));
        self.draw_string_shadow(">", char_offset, cx + 80.0 + spacing + 30.0 * size, y, FONT_LAYER + 20, Align::Right, c, Style::new(0.8).wobble(1.1, 1.1, 0.4, 0.4));
    }

    /// `DrawMenuValue()`
    #[allow(clippy::too_many_arguments)]
    pub fn draw_menu_value(&mut self, char_offset: &mut i32, value: &str, cx: f32, y: f32, selected: bool, read_only: bool, arrows: bool, animation: f32, spacing: f32) {
        if arrows {
            self.draw_menu_arrows(char_offset, cx, y, animation, spacing);
        }
        let c = if selected {
            Color::rgba(0.46, 0.46, 0.46, if read_only { 0.36 } else { 0.5 })
        } else if read_only {
            TRANSPARENT_DEFAULT_COLOR
        } else {
            DEFAULT_COLOR
        };
        self.draw_string_shadow(value, char_offset, cx, y, FONT_LAYER - 10, Align::Center, c, Style::new(0.8));
    }

    /// A frame of an element's sheet from `img` (its sheet baked by [`Res::image_with_palette`]), centred on
    /// (`x`, `y`) by the full cell and scaled (`DrawTextureWithPalette()` as the profile's previews place it)
    #[allow(clippy::too_many_arguments)]
    pub fn draw_frame_of(&mut self, img: &Rc<Image>, state: i32, frame: i32, x: f32, y: f32, z: u16, scale: f32) {
        let Some((_, g)) = self.res.element(state) else { return };
        let (rx, ry, rw, rh, ox, oy) = frame_rect(&g, frame);
        let (cw, ch) = (g.frame_dimensions.0 as f32 * scale, g.frame_dimensions.1 as f32 * scale);
        let (px, py) = Align::Center.apply(x, y, cw, ch);
        let pos = (px + ox as f32 * scale, py + oy as f32 * scale);
        let size = (rw as f32 * scale, rh as f32 * scale);
        self.canvas.draw_texture(img, pos, z, size, [rx as f32, ry as f32, rw as f32, rh as f32], Color::WHITE, false, 0.0, true);
    }

    /// `DrawMenuEdgeGlow()`
    pub fn draw_menu_edge_glow(&mut self, cx: f32, y: f32) {
        self.draw_element(res::MENU_GLOW, 0, cx, y, 900, Align::Center, Color::rgba(0.0, 0.0, 0.0, 0.3), 30.0, 5.0, false, false);
    }
}

/// A frame's rectangle in its sheet and its offset (`GetFrameRect()`, `GetFrameOffset()`)
fn frame_rect(g: &GenericGraphic, frame: i32) -> (i32, i32, i32, i32, i32, i32) {
    if let Some(r) = g.frame_rects.get(frame.max(0) as usize) {
        return (r.x as i32, r.y as i32, r.w as i32, r.h as i32, r.offset_x as i32, r.offset_y as i32);
    }
    let (fw, fh) = g.frame_dimensions;
    let cols = g.frame_configuration.0.max(1);
    ((frame % cols) * fw, (frame / cols) * fh, fw, fh, 0, 0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Background,
    Clipped,
    Overlay,
}

/// `MenuSection`
pub trait Section {
    fn on_show(&mut self, _ctx: &mut Ctx) {}
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32);
    fn draw(&mut self, ctx: &mut Ctx, layer: Layer);
    /// `GetClipRectangle()` (`None`: the whole view)
    fn clip_rect(&self, _content: Rect) -> Option<Rect> {
        None
    }
    /// `GetTransition()`: `false` for `TransitionInfo::Instant()`
    fn animated_transition(&self) -> bool {
        true
    }
    /// `GetNavigationFlags()`: which devices navigate (`controls::NAV_*`)
    fn nav_flags(&self) -> u8 {
        crate::controls::NAV_ALL
    }
    /// set while the section fades out to a level (the container stops taking input)
    #[allow(dead_code)]
    fn wants_hold(&self) -> bool {
        false
    }
}

/// `MenuSection::UpdateNavigation()`: up / down once on a press, then repeated while held
#[derive(Default)]
pub struct NavRepeat(f32);

impl NavRepeat {
    /// (up, down, play the sound)
    pub fn update(&mut self, ctx: &Ctx, time_mult: f32) -> (bool, bool, bool) {
        let (up, down) = (ctx.pressed(act::UP), ctx.pressed(act::DOWN));
        if !up && !down {
            self.0 = 0.0;
            return (false, false, false);
        }
        let fire = if ctx.hit(act::UP) || ctx.hit(act::DOWN) {
            self.0 = 26.0;
            true
        } else {
            self.0 -= time_mult;
            if self.0 <= 0.0 {
                self.0 = 10.0;
                true
            } else {
                false
            }
        };
        if fire {
            (up, !up, true)
        } else {
            (false, false, false)
        }
    }
}

/// `MenuTransition`
#[derive(Default)]
struct Transition {
    /// 0 idle, 1 forward (the outgoing section is the one under the top), -1 backward (`outgoing` owns it)
    state: i32,
    outgoing: Option<Box<dyn Section>>,
    progress: f32,
}

impl Transition {
    fn skip(&mut self) {
        self.state = 0;
        self.outgoing = None;
        self.progress = 0.0;
    }

    /// `ApplyTransform()` for `SlideHorizontal` (16 frames, `OutCubic`)
    fn apply(&self, canvas: &mut Canvas, incoming: bool) {
        let p = out_cubic(self.progress.clamp(0.0, 1.0));
        let dir = if self.state > 0 { 1.0 } else { -1.0 };
        let x = if incoming { dir * (1.0 - p) } else { -dir * p } * canvas.w as f32 * 0.18;
        canvas.layer_offset = (x, 0.0);
        canvas.layer_scale = 1.0;
        canvas.layer_color = Color::rgba(1.0, 1.0, 1.0, if incoming { p } else { 1.0 - p });
    }
}

/// The section stack and its transitions (`MenuContainerBase`), shared by the main menu and the in-game menu
pub struct Stack {
    pub sections: Vec<Box<dyn Section>>,
    transition: Transition,
}

impl Stack {
    pub fn new() -> Stack {
        Stack { sections: Vec::new(), transition: Transition::default() }
    }

    /// The current section's `GetNavigationFlags()`
    pub fn nav_flags(&self) -> u8 {
        self.sections.last().map_or(crate::controls::NAV_ALL, |s| s.nav_flags())
    }

    /// `RecreateSections()`: the stack starts again from its first page
    pub fn recreate(&mut self, root: Box<dyn Section>, ctx: &mut Ctx) {
        self.transition.skip();
        self.sections.clear();
        self.switch_to(root, ctx);
    }

    /// `SwitchToSectionDirect()`
    pub fn switch_to(&mut self, mut s: Box<dyn Section>, ctx: &mut Ctx) {
        self.transition.skip();
        let animate = !self.sections.is_empty() && s.animated_transition();
        s.on_show(ctx);
        self.sections.push(s);
        if animate {
            self.transition.state = 1;
        }
    }

    /// `LeaveSection()`
    pub fn leave(&mut self, ctx: &mut Ctx) {
        self.transition.skip();
        let Some(out) = self.sections.pop() else { return };
        if let Some(top) = self.sections.last_mut() {
            top.on_show(ctx);
            if out.animated_transition() {
                self.transition.state = -1;
                self.transition.outgoing = Some(out);
            }
        }
    }

    /// `UpdateActiveSection()`
    pub fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.transition.state != 0 {
            self.transition.progress += time_mult / 16.0;
            if self.transition.progress >= 1.0 {
                self.transition.skip();
            }
        }
        if let Some(top) = self.sections.last_mut() {
            top.update(ctx, time_mult);
        }
    }

    /// `DrawSections()` for one layer
    pub fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        if self.transition.state != 0 {
            let n = self.sections.len();
            if self.transition.state > 0 && n >= 2 {
                self.transition.apply(ctx.canvas, false);
                self.sections[n - 2].draw(ctx, layer);
            } else if self.transition.outgoing.is_some() {
                self.transition.apply(ctx.canvas, false);
                if let Some(out) = &mut self.transition.outgoing {
                    out.draw(ctx, layer);
                }
            }
            if let Some(top) = self.sections.last_mut() {
                self.transition.apply(ctx.canvas, true);
                top.draw(ctx, layer);
            }
            ctx.canvas.reset_transform();
        } else if let Some(top) = self.sections.last_mut() {
            top.draw(ctx, layer);
        }
    }

    /// The clip rectangle of the middle layer (both sections' during a transition)
    pub fn clip(&self, content: Rect, view: (i32, i32)) -> Option<(i32, i32, i32, i32)> {
        let to_i = |r: Rect| (r.x as i32, r.y as i32, r.w as i32, r.h as i32);
        let top = self.sections.last().and_then(|s| s.clip_rect(content)).map(to_i);
        if self.transition.state == 0 {
            return top;
        }
        let n = self.sections.len();
        let other = if self.transition.state > 0 && n >= 2 {
            self.sections[n - 2].clip_rect(content)
        } else {
            self.transition.outgoing.as_ref().and_then(|s| s.clip_rect(content))
        }
        .map(to_i);
        match (top, other) {
            (Some(a), Some(b)) => {
                let (x0, y0) = (a.0.min(b.0), a.1.min(b.1));
                let (x1, y1) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
                Some((x0, y0, x1 - x0, y1 - y0))
            }
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => Some((0, 0, view.0, view.1)),
        }
    }
}

impl Default for Stack {
    fn default() -> Self {
        Stack::new()
    }
}

/// `MenuContainerBase::UpdateContentBounds()`
pub fn content_bounds(view: (i32, i32)) -> Rect {
    let (w, h) = (view.0 as f32, view.1 as f32);
    let t = ((view.1 - 272) as f32 / 128.0).clamp(0.0, 1.0);
    let full_header = (200.0 * h / w - 40.0).clamp(30.0, 70.0);
    let header = 8.0 + (full_header - 8.0) * t;
    let footer = 14.0 + (30.0 - 14.0) * t;
    let top = (header + 30.0) as i32;
    Rect { x: 0.0, y: top as f32, w, h: (view.1 - (header + footer) as i32) as f32 }
}

pub mod main_menu;
pub use main_menu::MainMenu;
