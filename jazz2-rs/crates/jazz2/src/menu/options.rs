//! `WidgetSection` and the options built on it: `OptionsSection` (the list of pages), `GameplayOptionsSection` and
//! `SoundsOptionsSection`. A change is applied and saved at once ([`Req::PrefsChanged`]) where the C++ saves when the
//! page closes; the file is the same either way.

use super::widgets::{Event, Input, List, Widget};
use super::{act, out_cubic, Ctx, Layer, NavRepeat, Rect, Req, Section, FONT_LAYER};
use crate::canvas::{Align, Color};
use crate::font::Style;
use crate::prefs::opt;
use crate::i18n::tr;

const TOP_LINE: f32 = 31.0;
const BOTTOM_LINE: f32 = 42.0;

/// `WidgetSection`: a title, the menu frame and a list
pub struct ListSection {
    pub title: &'static str,
    pub list: List,
    nav: NavRepeat,
}

impl ListSection {
    pub fn new(title: &'static str, list: List) -> ListSection {
        ListSection { title, list, nav: NavRepeat::default() }
    }

    /// `OnUpdate()`: `None` with the back action taken (`OnBackPressed()`) or nothing done
    pub fn update(&mut self, ctx: &mut Ctx, time_mult: f32) -> Option<Event> {
        if ctx.hit(act::MENU) {
            ctx.sfx("MenuSelect", 0.5);
            ctx.leave();
            return None;
        }
        self.list.update(time_mult);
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
        self.list.navigate(&input, ctx)
    }

    pub fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        let c = ctx.content;
        match layer {
            Layer::Background => {
                let cx = c.x + c.w * 0.5;
                let top = c.y + TOP_LINE;
                ctx.draw_menu_frame(cx, top, c.y + c.h - BOTTOM_LINE);
                if !self.title.is_empty() {
                    let mut co = 0;
                    ctx.draw_menu_title(&mut co, self.title, cx, top);
                }
            }
            Layer::Clipped => {
                let clip = clip_rect(c);
                let mut co = 0;
                self.list.draw(ctx, clip, &mut co, &mut |_, _, _, _| {});
            }
            Layer::Overlay => {}
        }
    }

    /// `draw()` with the section's own rows (`CustomValueItem::DrawValue`)
    pub fn draw_with(&mut self, ctx: &mut Ctx, layer: Layer, custom: &mut dyn FnMut(&mut Ctx, &Widget, Rect, &mut i32)) {
        match layer {
            Layer::Clipped => {
                let clip = clip_rect(ctx.content);
                let mut co = 0;
                self.list.draw(ctx, clip, &mut co, custom);
            }
            _ => self.draw(ctx, layer),
        }
    }

    /// The keys and text typed since the last step, for a row being edited
    pub fn text_events(&mut self, ctx: &mut Ctx) -> Option<Event> {
        if !self.list.is_capturing() {
            return None;
        }
        let (keys, text) = crate::controls::with_input(|i| (i.key_events.clone(), i.text.clone()));
        self.list.text_input(&keys, &text, ctx)
    }
}

pub fn clip_rect(c: Rect) -> Rect {
    Rect { x: c.x, y: c.y + TOP_LINE - 1.0, w: c.w, h: c.h - TOP_LINE - BOTTOM_LINE + 2.0 }
}

/// `OptionsSection`
pub struct OptionsSection {
    s: ListSection,
}

const GAMEPLAY: u32 = 0;
const SOUNDS: u32 = 1;
const GRAPHICS: u32 = 2;
const CONTROLS: u32 = 3;
const USER_PROFILE: u32 = 4;

impl OptionsSection {
    pub fn new() -> OptionsSection {
        let mut list = List::scroll_view();
        list.add(Widget::item(GAMEPLAY, tr("Gameplay")));
        list.add(Widget::item(GRAPHICS, tr("Graphics")));
        list.add(Widget::item(SOUNDS, tr("Sounds")));
        list.add(Widget::item(CONTROLS, tr("Controls")));
        list.add(Widget::item(USER_PROFILE, tr("User Profile")));
        OptionsSection { s: ListSection::new(tr("Options"), list) }
    }
}

impl Default for OptionsSection {
    fn default() -> Self {
        OptionsSection::new()
    }
}

impl Section for OptionsSection {
    fn on_show(&mut self, ctx: &mut Ctx) {
        // `GetItemHeight()`
        let h = ctx.blend(32.0, 40.0);
        for w in &mut self.s.list.children {
            w.height = h;
        }
    }

    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if let Some(Event::Activate(id)) = self.s.update(ctx, time_mult) {
            match id {
                GAMEPLAY => ctx.switch_to(Box::new(GameplayOptionsSection::new(ctx))),
                GRAPHICS => ctx.switch_to(Box::new(GraphicsOptionsSection::new(ctx))),
                SOUNDS => ctx.switch_to(Box::new(SoundsOptionsSection::new(ctx))),
                CONTROLS => ctx.switch_to(Box::new(super::controls::ControlsOptionsSection::new(ctx))),
                USER_PROFILE => ctx.switch_to(Box::new(super::user_profile::UserProfileOptionsSection::new(ctx))),
                _ => {}
            }
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        self.s.draw(ctx, layer);
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(clip_rect(c))
    }
}

/// `GameplayOptionsSection` (the scripting switch is not in the port yet)
pub struct GameplayOptionsSection {
    s: ListSection,
}

mod gp {
    pub const ENHANCEMENTS: u32 = 10;
    pub const LANGUAGE: u32 = 11;
    pub const CONTINUOUS_JUMP: u32 = 0;
    pub const SWITCH_TO_NEW_WEAPON: u32 = 1;
    pub const AMMO_LIMIT: u32 = 2;
    pub const SHOW_MINIMAP: u32 = 3;
    pub const ALLOW_CHEATS: u32 = 4;
    pub const OVERWRITE_EPISODE_END: u32 = 5;
}

fn enabled(on: bool) -> &'static str {
    if on {
        tr("Enabled")
    } else {
        tr("Disabled")
    }
}

impl GameplayOptionsSection {
    pub fn new(ctx: &Ctx) -> GameplayOptionsSection {
        let mut list = List::scroll_view();
        let in_game = ctx.in_game;
        list.add(Widget::item(gp::ENHANCEMENTS, tr("Enhancements")));
        list.add(Widget::item(gp::LANGUAGE, tr("Language")));
        list.add(Widget::choice(gp::CONTINUOUS_JUMP, tr("Continuous Jump"), ""));
        list.add(Widget::choice(gp::SWITCH_TO_NEW_WEAPON, tr("Switch To New Weapon"), ""));
        list.add(Widget::choice(gp::AMMO_LIMIT, tr("Ammo Limit"), ""));
        list.add(Widget::choice(gp::SHOW_MINIMAP, tr("Show Minimap"), ""));
        list.add(Widget::choice(gp::ALLOW_CHEATS, tr("Allow Cheats"), "").read_only(in_game));
        list.add(Widget::choice(gp::OVERWRITE_EPISODE_END, tr("Overwrite Episode Completion"), "").read_only(in_game));
        let mut s = GameplayOptionsSection { s: ListSection::new(tr("Gameplay"), list) };
        s.refresh(ctx);
        s
    }

    fn refresh(&mut self, ctx: &Ctx) {
        let p = &*ctx.prefs;
        let values = [
            (gp::CONTINUOUS_JUMP, enabled(p.has(opt::ENABLE_CONTINUOUS_JUMP))),
            (gp::SWITCH_TO_NEW_WEAPON, enabled(p.has(opt::SWITCH_TO_NEW_WEAPON))),
            (gp::AMMO_LIMIT, if p.has(opt::EXTENDED_AMMO_LIMIT) { "999" } else { "99" }),
            (gp::SHOW_MINIMAP, enabled(p.has(opt::SHOW_MINIMAP))),
            (gp::ALLOW_CHEATS, if p.has(opt::ALLOW_CHEATS) { tr("Yes") } else { tr("No") }),
            (
                gp::OVERWRITE_EPISODE_END,
                match p.overwrite_episode_end {
                    1 => tr("No Cheats Only"),
                    2 => tr("Higher Score Only"),
                    _ => tr("Always"),
                },
            ),
        ];
        for (id, v) in values {
            if let Some(w) = self.s.list.by_id(id) {
                w.set_value(v);
            }
        }
        // (on without the JJ1 files: said so; the JJ2 look stays)
        let files = ctx.loader.source_dir.parent().and_then(crate::jj1files::dir).is_some();
        for (id, bit) in [(en::JJ1_HUD, opt::JJ1_HUD), (en::JJ1_CHARACTER, opt::JJ1_CHARACTER)] {
            if let Some(w) = self.s.list.by_id(id) {
                w.set_value(if p.has(bit) && !files { tr("Enabled, No JJ1 Folder") } else { enabled(p.has(bit)) });
            }
        }
    }
}

impl Section for GameplayOptionsSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        let ev = self.s.update(ctx, time_mult);
        if let Some(Event::Activate(gp::ENHANCEMENTS)) = ev {
            ctx.switch_to(Box::new(EnhancementsSection::new(ctx)));
        }
        if let Some(Event::Activate(gp::LANGUAGE)) = ev {
            ctx.switch_to(Box::new(super::language::LanguageSelectSection::new(ctx)));
        }
        if let Some(Event::Change(id, dir)) = ev {
            let p = &mut *ctx.prefs;
            let mut toggle = |bit: u64| {
                let on = p.has(bit);
                p.set(bit, !on);
            };
            match id {
                gp::CONTINUOUS_JUMP => toggle(opt::ENABLE_CONTINUOUS_JUMP),
                gp::SWITCH_TO_NEW_WEAPON => toggle(opt::SWITCH_TO_NEW_WEAPON),
                gp::AMMO_LIMIT => toggle(opt::EXTENDED_AMMO_LIMIT),
                gp::SHOW_MINIMAP => toggle(opt::SHOW_MINIMAP),
                gp::ALLOW_CHEATS => toggle(opt::ALLOW_CHEATS),
                gp::OVERWRITE_EPISODE_END => p.overwrite_episode_end = ((p.overwrite_episode_end as i32 + dir + 3) % 3) as u8,
                _ => return,
            }
            ctx.reqs.push(Req::PrefsChanged);
            self.refresh(ctx);
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        self.s.draw(ctx, layer);
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(clip_rect(c))
    }
}

/// `GameplayEnhancementsSection`: the reforged switches and the weapon wheel, under an intro header
pub struct EnhancementsSection {
    s: ListSection,
    transition: f32,
}

mod en {
    pub const REFORGED_GAMEPLAY: u32 = 0;
    pub const REFORGED_HUD: u32 = 1;
    pub const REFORGED_MAIN_MENU: u32 = 2;
    pub const LEDGE_CLIMB: u32 = 3;
    pub const WEAPON_WHEEL: u32 = 4;
    pub const UNDERWATER: u32 = 5;
    pub const FLY_EVERYWHERE: u32 = 6;
    pub const AMMO_RETENTION: u32 = 7;
    pub const DEFLECT_PROJECTILES: u32 = 8;
    pub const SPAWN_PROTECTION: u32 = 9;
    pub const UNLIMITED_LIVES: u32 = 10;
    pub const JJ1_HUD: u32 = 11;
    pub const JJ1_CHARACTER: u32 = 12;
}

/// Extended: the optional game modes - item, label and config bit
const GAME_MODES: [(u32, &str, u64); 6] = [
    (en::UNDERWATER, "Underwater Mode", opt::UNDERWATER_MODE),
    (en::FLY_EVERYWHERE, "Fly Everywhere", opt::FLY_EVERYWHERE_MODE),
    (en::AMMO_RETENTION, "Keep Ammo On Death", opt::AMMO_RETENTION_MODE),
    (en::DEFLECT_PROJECTILES, "Deflect Projectiles", opt::DEFLECT_PROJECTILES_MODE),
    // (always on in JJ2+ levels)
    (en::SPAWN_PROTECTION, "Spawn Protection", opt::SPAWN_PROTECTION_MODE),
    (en::UNLIMITED_LIVES, "Unlimited Lives", opt::UNLIMITED_LIVES_MODE),
];

/// The intro panel slides the frame down by this much and reveals the header text
const INTRO_OFFSET: f32 = 28.0;
/// Extra arrow spacing so the arrows clear the wider values ("Enabled With Ammo Count")
const WIDE_ARROW_SPACING: f32 = 40.0;

/// `WeaponWheelStyle` from the two flags: 0 disabled, 1 enabled, 2 enabled with the ammo count
fn weapon_wheel(p: &crate::prefs::Prefs) -> i32 {
    if !p.has(opt::ENABLE_WEAPON_WHEEL) {
        0
    } else if p.has(opt::SHOW_WEAPON_WHEEL_AMMO_COUNT) {
        2
    } else {
        1
    }
}

impl EnhancementsSection {
    pub fn new(ctx: &Ctx) -> EnhancementsSection {
        let mut list = List::scroll_view();
        // in the game the reforged gameplay is fixed; the ledge climbing only in a remote session (none here)
        let ro = ctx.in_game;
        list.add(Widget::choice(en::REFORGED_GAMEPLAY, tr("Reforged Gameplay"), "").read_only(ro).arrow_spacing(WIDE_ARROW_SPACING));
        list.add(Widget::choice(en::REFORGED_HUD, tr("Reforged HUD"), "").arrow_spacing(WIDE_ARROW_SPACING));
        list.add(Widget::choice(en::REFORGED_MAIN_MENU, tr("Reforged Main Menu"), "").arrow_spacing(WIDE_ARROW_SPACING));
        list.add(Widget::choice(en::LEDGE_CLIMB, tr("Ledge Climbing"), "").arrow_spacing(WIDE_ARROW_SPACING));
        list.add(Widget::choice(en::WEAPON_WHEEL, tr("Weapon Wheel"), "").arrow_spacing(WIDE_ARROW_SPACING));
        // Extended: the JJ1 look, from a JJ1 folder in the game folder (drawing only, so also in the game)
        list.add(Widget::choice(en::JJ1_HUD, tr("Jazz 1 HUD"), "").arrow_spacing(WIDE_ARROW_SPACING));
        list.add(Widget::choice(en::JJ1_CHARACTER, tr("Jazz 1 Character"), "").arrow_spacing(WIDE_ARROW_SPACING));
        // Extended: the game modes are fixed when a level starts - so, like Reforged Gameplay, not changed in the game
        for (id, label, _) in GAME_MODES {
            list.add(Widget::choice(id, tr(label), "").read_only(ro).arrow_spacing(WIDE_ARROW_SPACING));
        }
        let mut s = EnhancementsSection { s: ListSection::new(tr("Enhancements"), list), transition: 0.0 };
        s.refresh(ctx);
        s
    }

    fn refresh(&mut self, ctx: &Ctx) {
        let p = &*ctx.prefs;
        let values = [
            (en::REFORGED_GAMEPLAY, enabled(p.has(opt::ENABLE_REFORGED_GAMEPLAY))),
            (en::REFORGED_HUD, enabled(p.has(opt::ENABLE_REFORGED_HUD))),
            (en::REFORGED_MAIN_MENU, enabled(p.has(opt::ENABLE_REFORGED_MAIN_MENU))),
            (en::LEDGE_CLIMB, enabled(p.has(opt::ENABLE_LEDGE_CLIMB))),
            (
                en::WEAPON_WHEEL,
                match weapon_wheel(p) {
                    2 => tr("Enabled With Ammo Count"),
                    1 => tr("Enabled"),
                    _ => tr("Disabled"),
                },
            ),
        ];
        for (id, v) in values {
            if let Some(w) = self.s.list.by_id(id) {
                w.set_value(v);
            }
        }
        for (id, _, bit) in GAME_MODES {
            if let Some(w) = self.s.list.by_id(id) {
                w.set_value(enabled(p.has(bit)));
            }
        }
    }

    fn clip(c: Rect) -> Rect {
        let top = TOP_LINE + INTRO_OFFSET;
        Rect { x: c.x, y: c.y + top - 1.0, w: c.w, h: c.h - top - BOTTOM_LINE + 2.0 }
    }
}

impl Section for EnhancementsSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if self.transition < 1.0 {
            self.transition = (self.transition + time_mult * 0.14).min(1.0);
        }
        if let Some(Event::Change(id, dir)) = self.s.update(ctx, time_mult) {
            let p = &mut *ctx.prefs;
            let mut toggle = |bit: u64| {
                let on = p.has(bit);
                p.set(bit, !on);
            };
            match id {
                en::REFORGED_GAMEPLAY => toggle(opt::ENABLE_REFORGED_GAMEPLAY),
                en::REFORGED_HUD => toggle(opt::ENABLE_REFORGED_HUD),
                en::REFORGED_MAIN_MENU => toggle(opt::ENABLE_REFORGED_MAIN_MENU),
                en::LEDGE_CLIMB => toggle(opt::ENABLE_LEDGE_CLIMB),
                en::JJ1_HUD => toggle(opt::JJ1_HUD),
                en::JJ1_CHARACTER => toggle(opt::JJ1_CHARACTER),
                en::WEAPON_WHEEL => {
                    let v = (weapon_wheel(p) + dir + 3) % 3;
                    p.set(opt::ENABLE_WEAPON_WHEEL, v != 0);
                    p.set(opt::SHOW_WEAPON_WHEEL_AMMO_COUNT, v == 2);
                }
                _ => match GAME_MODES.iter().find(|m| m.0 == id) {
                    Some(m) => toggle(m.2),
                    None => return,
                },
            }
            ctx.reqs.push(Req::PrefsChanged);
            self.refresh(ctx);
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        let c = ctx.content;
        let cx = c.x + c.w * 0.5;
        match layer {
            Layer::Background => {
                let top = c.y + TOP_LINE + INTRO_OFFSET * out_cubic(self.transition);
                ctx.draw_menu_frame(cx, top, c.y + c.h - BOTTOM_LINE);
                let mut co = 0;
                ctx.draw_menu_title(&mut co, self.s.title, cx, c.y + TOP_LINE);
                let color = Color::rgba(0.46, 0.46, 0.46, 0.2 + 0.3 * self.transition);
                let st = Style::full(0.76, 0.7, 1.1, 1.1, 0.4, 0.9, 1.0);
                ctx.draw_string_shadow(
                    tr("You can enable enhancements that were added to this remake."),
                    &mut co,
                    cx,
                    top - 15.0 - 4.0,
                    FONT_LAYER - 2,
                    Align::Center,
                    color,
                    st,
                );
            }
            Layer::Clipped => {
                let mut co = 0;
                self.s.list.draw(ctx, Self::clip(c), &mut co, &mut |_, _, _, _| {});
            }
            Layer::Overlay => {}
        }
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(Self::clip(c))
    }
}

/// `GraphicsOptionsSection` (the port's renderer is a software one: no rescale shaders, rendering or lighting
/// resolution, antialiasing, dithering or water quality; the lighting's blur is drawn, so it has its item)
pub struct GraphicsOptionsSection {
    s: ListSection,
    resolution: (u32, u32),
}

mod gx {
    pub const SCREEN_RESOLUTION: u32 = 0;
    pub const FULLSCREEN: u32 = 1;
    pub const PARTICLES: u32 = 2;
    pub const PLAYER_TRAILS: u32 = 3;
    pub const SPLITSCREEN: u32 = 4;
    pub const ZOOM_OUT: u32 = 5;
    pub const CINEMATICS_ASPECT: u32 = 6;
    pub const UNALIGNED_VIEWPORT: u32 = 7;
    pub const METRICS: u32 = 8;
    pub const BLUR: u32 = 9;
}

fn drawable() -> (u32, u32) {
    let v = crate::DRAWABLE.load(std::sync::atomic::Ordering::Relaxed);
    (v >> 16, v & 0xffff)
}

impl GraphicsOptionsSection {
    pub fn new(ctx: &Ctx) -> GraphicsOptionsSection {
        let mut list = List::scroll_view();
        list.add(Widget::choice(gx::SCREEN_RESOLUTION, tr("Screen Resolution"), "").fixed());
        list.add(Widget::choice(gx::FULLSCREEN, tr("Fullscreen"), ""));
        list.add(Widget::choice(gx::BLUR, tr("Blur Effects"), ""));
        list.add(Widget::choice(gx::PARTICLES, tr("Particle Quality"), ""));
        list.add(Widget::choice(gx::PLAYER_TRAILS, tr("Show Player Trails"), ""));
        list.add(Widget::choice(gx::SPLITSCREEN, tr("Preferred Splitscreen"), ""));
        list.add(Widget::choice(gx::ZOOM_OUT, tr("Prefer Zoom Out"), ""));
        list.add(Widget::choice(gx::CINEMATICS_ASPECT, tr("Keep Aspect Ratio In Cinematics"), ""));
        list.add(Widget::choice(gx::UNALIGNED_VIEWPORT, tr("Unaligned Viewport"), ""));
        list.add(Widget::choice(gx::METRICS, tr("Performance Metrics"), ""));
        let mut s = GraphicsOptionsSection { s: ListSection::new(tr("Graphics"), list), resolution: (0, 0) };
        s.refresh(ctx);
        s
    }

    fn refresh(&mut self, ctx: &Ctx) {
        let p = &*ctx.prefs;
        self.resolution = drawable();
        let res = format!("{}x{}", self.resolution.0, self.resolution.1);
        let values: [(u32, &str); 10] = [
            (gx::SCREEN_RESOLUTION, &res),
            (gx::FULLSCREEN, enabled(p.has(opt::ENABLE_FULLSCREEN))),
            (gx::BLUR, enabled(p.has(opt::BLUR_EFFECTS))),
            (
                gx::PARTICLES,
                match p.particles {
                    0 => tr("Off"),
                    1 => tr("Low"),
                    _ => tr("High"),
                },
            ),
            (gx::PLAYER_TRAILS, enabled(p.has(opt::SHOW_PLAYER_TRAILS))),
            (gx::SPLITSCREEN, if p.has(opt::PREFER_VERTICAL_SPLITSCREEN) { tr("Vertical") } else { tr("Horizontal") }),
            (gx::ZOOM_OUT, enabled(p.has(opt::PREFER_ZOOM_OUT))),
            (gx::CINEMATICS_ASPECT, enabled(p.has(opt::KEEP_ASPECT_RATIO_IN_CINEMATICS))),
            (
                gx::UNALIGNED_VIEWPORT,
                if p.has(opt::UNALIGNED_VIEWPORT) { tr("Enabled \x0c[c:#d0705d](Experimental)\x0c[/c]") } else { tr("Disabled") },
            ),
            (gx::METRICS, enabled(p.has(opt::SHOW_PERFORMANCE_METRICS))),
        ];
        for (id, v) in values {
            if let Some(w) = self.s.list.by_id(id) {
                w.set_value(v);
            }
        }
    }
}

impl Section for GraphicsOptionsSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        // the window can be resized (or made fullscreen) under the page
        if drawable() != self.resolution {
            self.refresh(ctx);
        }
        if let Some(Event::Change(id, dir)) = self.s.update(ctx, time_mult) {
            let p = &mut *ctx.prefs;
            let mut toggle = |bit: u64| {
                let on = p.has(bit);
                p.set(bit, !on);
            };
            match id {
                gx::FULLSCREEN => toggle(opt::ENABLE_FULLSCREEN),
                gx::BLUR => toggle(opt::BLUR_EFFECTS),
                gx::PARTICLES => p.particles = (p.particles.min(2) as i32 + dir).clamp(0, 2) as u8,
                gx::PLAYER_TRAILS => toggle(opt::SHOW_PLAYER_TRAILS),
                gx::SPLITSCREEN => toggle(opt::PREFER_VERTICAL_SPLITSCREEN),
                gx::ZOOM_OUT => toggle(opt::PREFER_ZOOM_OUT),
                gx::CINEMATICS_ASPECT => toggle(opt::KEEP_ASPECT_RATIO_IN_CINEMATICS),
                gx::UNALIGNED_VIEWPORT => toggle(opt::UNALIGNED_VIEWPORT),
                gx::METRICS => toggle(opt::SHOW_PERFORMANCE_METRICS),
                _ => return,
            }
            ctx.reqs.push(Req::PrefsChanged);
            self.refresh(ctx);
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        self.s.draw(ctx, layer);
        if layer == Layer::Background && ctx.prefs.has(opt::SHOW_PERFORMANCE_METRICS) {
            let fps = f32::from_bits(crate::FPS.load(std::sync::atomic::Ordering::Relaxed)).round() as i32;
            let mut co = 0;
            let st = Style::full(0.8, 0.0, 0.0, 0.0, 0.0, 0.96, 1.0);
            let x = ctx.view.0 as f32 - 4.0;
            ctx.draw_string_shadow(&fps.to_string(), &mut co, x, 1.0, FONT_LAYER, Align::TopRight, crate::font::DEFAULT_COLOR, st);
        }
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(clip_rect(c))
    }
}

/// `SoundsOptionsSection`
pub struct SoundsOptionsSection {
    s: ListSection,
}

const MASTER: u32 = 0;
const SFX: u32 = 1;
const MUSIC: u32 = 2;

impl SoundsOptionsSection {
    pub fn new(ctx: &Ctx) -> SoundsOptionsSection {
        let mut list = List::scroll_view();
        list.content_padding = 24.0;
        list.add(Widget::slider(MASTER, tr("Master Volume"), ctx.prefs.master_volume));
        list.add(Widget::slider(SFX, tr("SFX Volume"), ctx.prefs.sfx_volume));
        list.add(Widget::slider(MUSIC, tr("Music Volume"), ctx.prefs.music_volume));
        SoundsOptionsSection { s: ListSection::new(tr("Sounds"), list) }
    }
}

impl Section for SoundsOptionsSection {
    fn update(&mut self, ctx: &mut Ctx, time_mult: f32) {
        if let Some(Event::Adjust(id, delta)) = self.s.update(ctx, time_mult) {
            let p = &mut *ctx.prefs;
            let v = match id {
                MASTER => &mut p.master_volume,
                SFX => &mut p.sfx_volume,
                MUSIC => &mut p.music_volume,
                _ => return,
            };
            *v = (*v + delta).clamp(0.0, 1.0);
            let v = *v;
            if let Some(w) = self.s.list.by_id(id) {
                w.set_slider(v);
            }
            ctx.reqs.push(Req::PrefsChanged);
        }
    }

    fn draw(&mut self, ctx: &mut Ctx, layer: Layer) {
        self.s.draw(ctx, layer);
    }

    fn clip_rect(&self, c: Rect) -> Option<Rect> {
        Some(clip_rect(c))
    }
}
