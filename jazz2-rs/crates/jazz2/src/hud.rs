//! The in-game HUD (`UI::HUD`, the Reforged layout the C++ uses by default): score, lives and health carrots,
//! the weapon and its ammo, the boss's health bar; and the small font (`UI::Font`, `.font` files) it writes with.
//! The coins and gems counters and the level texts (`ShowLevelText()`, through the menu's full font port for the
//! wobble, the colour tags and the lines; translated as `_x(levelName, text)`) come from the level's
//! [`HudEvent`]s. The shield and sugar rush timers. Not yet: the weapon wheel.

use crate::render::{Tint, View};
use jazz2_core::actors::player::{Player, WeaponWheelState};
use jazz2_core::content::metadata::{read_image, GenericGraphic, Metadata};
use jazz2_core::content::stream::Reader;
use jazz2_core::game::LevelLoader;
use jazz2_core::level::{action, HudEvent, Level};
use jazz2_core::script::draw::Hook;
use std::collections::HashMap;
use std::rc::Rc;

// `UI::Resources` (HUD.cpp)
const WEAPON_BLASTER_JAZZ: i32 = 0;
const WEAPON_POWER_UP_BLASTER_JAZZ: i32 = 20;
const WEAPON_TOASTER_DISABLED: i32 = 47;
const CHARACTER_JAZZ: i32 = 60;
const CHARACTER_FROG: i32 = 63;
const HEART: i32 = 70;
const PICKUP_GEM_RED: i32 = 71;
const PICKUP_COIN: i32 = 75;
const PICKUP_FOOD: i32 = 76;
const PICKUP_CARROT: i32 = 77;
const PICKUP_STOPWATCH: i32 = 78;
const BOSS_HEALTH_BAR: i32 = 79;
const WEAPON_WHEEL: i32 = 80;
const WEAPON_WHEEL_INNER: i32 = 81;
const WEAPON_WHEEL_DIM: i32 = 82;
/// `WeaponWheelAnimDuration`
const WHEEL_ANIM_DURATION: f32 = 20.0;

/// `HUD::WeaponWheelState` (the vertices and render commands aside)
#[derive(Clone, Copy)]
struct WheelState {
    weapon_count: i32,
    last_index: i32,
    anim: f32,
    shown: bool,
}

impl Default for WheelState {
    fn default() -> Self {
        WheelState { weapon_count: 0, last_index: -1, anim: 0.0, shown: false }
    }
}

/// `GetCurrentWeapon()`: a weapon's HUD icon and the nudge of its position
fn weapon_icon(player_type: u8, weapon: usize, upgraded: bool, in_water: bool) -> (i32, f32, f32) {
    if weapon == 5 && in_water {
        return (WEAPON_TOASTER_DISABLED, 0.0, 2.0);
    }
    let dx = match weapon {
        3 | 6 => 2.0,
        8 => 6.0,
        _ => 0.0,
    };
    let base = if upgraded { WEAPON_POWER_UP_BLASTER_JAZZ } else { WEAPON_BLASTER_JAZZ };
    // the blaster has one icon per character, the others follow it
    let state = if weapon == 0 { base + (player_type.saturating_sub(1) as i32).min(2) } else { base + 2 + weapon as i32 };
    (state, dx, 0.0)
}

/// `GetWeaponCount()`: the weapons with ammo, or 0 for fewer than 2
fn weapon_count(p: &Player) -> i32 {
    let n = wheel_slots(p).len() as i32;
    if n < 2 {
        0
    } else {
        n
    }
}

/// Extended: the wheel's weapons with ammo, each followed by its JJ1 version when there is one
fn wheel_slots(p: &Player) -> Vec<(usize, bool)> {
    let jj1 = jazz2_core::level::jj1_weapons();
    let mut v = Vec::new();
    for (i, &a) in p.weapon_ammo.iter().enumerate() {
        if a != 0 {
            v.push((i, false));
            if jj1 && matches!(i, 0 | 1 | 4 | 5 | 6) {
                v.push((i, true));
            }
        }
    }
    v
}

/// The player with this index, as a `Player`
fn player_mut(lvl: &mut Level, index: usize) -> Option<&mut Player> {
    let id = *lvl.players.get(index)?;
    lvl.actor(id)?.as_any().downcast_mut::<Player>()
}

/// `FontFormat::Glyph`
#[derive(Clone, Copy, Default)]
struct Glyph {
    x: u16,
    y: u16,
    w: u8,
    h: u8,
    bearing_x: i8,
    bearing_y: i8,
    advance: u8,
}

/// `UI::Font`: glyphs on one 8-bit sheet
pub struct Font {
    ascii: [Glyph; 128],
    unicode: HashMap<u32, Glyph>,
    line_height: i32,
    base_spacing: i32,
    width: usize,
    /// palette indices (0: transparent)
    pixels: Vec<u8>,
}

impl Font {
    pub fn load(file: &[u8]) -> Result<Font, String> {
        let mut f = Reader::new(file);
        let rd = |e: jazz2_core::content::stream::ReadError| e.to_string();
        let _signature = f.u64().map_err(rd)?;
        let (_ty, _version, _flags) = (
            f.u8().map_err(rd)?,
            f.u8().map_err(rd)?,
            f.u8().map_err(rd)?,
        );
        let size = f.i32().map_err(rd)?;
        let data = f.inflate(size.max(0) as usize).map_err(rd)?;
        let mut r = Reader::new(&data);
        let w = r.u16().map_err(rd)? as usize;
        let h = r.u16().map_err(rd)? as usize;
        let line_height = r.u16().map_err(rd)? as i32;
        let base_spacing = r.i16().map_err(rd)? as i32;
        let ascii_first = r.u8().map_err(rd)? as usize;
        let ascii_count = r.u8().map_err(rd)? as usize;
        let unicode_count = r.u16().map_err(rd)? as usize;
        let glyph = |r: &mut Reader| -> Result<Glyph, String> {
            Ok(Glyph {
                x: r.u16().map_err(rd)?,
                y: r.u16().map_err(rd)?,
                w: r.u8().map_err(rd)?,
                h: r.u8().map_err(rd)?,
                bearing_x: r.u8().map_err(rd)? as i8,
                bearing_y: r.u8().map_err(rd)? as i8,
                advance: r.u8().map_err(rd)?,
            })
        };
        let mut ascii = [Glyph::default(); 128];
        for i in 0..ascii_count {
            let g = glyph(&mut r)?;
            if ascii_first + i < 128 {
                ascii[ascii_first + i] = g;
            }
        }
        let mut unicode = HashMap::new();
        for _ in 0..unicode_count {
            let c = r.u32().map_err(rd)?;
            let g = glyph(&mut r)?;
            // `FontFormat::FallbackCodepoint`
            if c == 0xFFFD {
                ascii[0] = g;
            } else {
                unicode.insert(c, g);
            }
        }
        let mut pos = r.position();
        let pixels = read_image(&data, &mut pos, w, h, 1).map_err(rd)?;
        Ok(Font {
            ascii,
            unicode,
            line_height,
            base_spacing,
            width: w,
            pixels,
        })
    }

    fn glyph(&self, c: char) -> Glyph {
        let c = c as u32;
        if c < 128 {
            self.ascii[c as usize]
        } else {
            self.unicode.get(&c).copied().unwrap_or(self.ascii[0])
        }
    }

    fn width_of(&self, text: &str, scale: f32, spacing: f32) -> f32 {
        text.chars()
            .map(|c| self.glyph(c))
            .filter(|g| g.advance > 0)
            .map(|g| (g.advance as i32 + self.base_spacing) as f32 * scale * spacing)
            .sum()
    }

    /// `Font::DrawString()` for one line, without the wobble
    pub fn draw(
        &self,
        view: &mut View,
        text: &str,
        x: f32,
        y: f32,
        align: Align,
        tint: Tint,
        scale: f32,
        spacing: f32,
    ) {
        let (w, h) = (
            self.width_of(text, scale, spacing),
            self.line_height as f32 * scale,
        );
        let (mut ox, oy) = align.apply(x, y, w, h);
        for c in text.chars() {
            let g = self.glyph(c);
            if g.advance == 0 {
                continue;
            }
            let (gx, gy) = (
                ox + g.bearing_x as f32 * scale,
                oy + g.bearing_y as f32 * scale,
            );
            let (dw, dh) = (
                (g.w as f32 * scale).round() as i32,
                (g.h as f32 * scale).round() as i32,
            );
            for dy in 0..dh {
                for dx in 0..dw {
                    let (lx, ly) = (
                        ((dx as f32 + 0.5) / scale) as usize,
                        ((dy as f32 + 0.5) / scale) as usize,
                    );
                    let idx = self
                        .pixels
                        .get((g.y as usize + ly) * self.width + g.x as usize + lx)
                        .copied()
                        .unwrap_or(0);
                    if idx == 0 {
                        continue;
                    }
                    let color = view.palette[idx as usize];
                    let (px, py) = (gx.round() as i32 + dx, gy.round() as i32 + dy);
                    match tint {
                        Tint::Normal(a) => view.put(px, py, color, a),
                        Tint::Shadow(a) => view.put(px, py, color & 0xff00_0000, a),
                        Tint::Colorize(t, a) => view.put(px, py, crate::render::colorize(color, t), a),
                    }
                }
            }
            ox += (g.advance as i32 + self.base_spacing) as f32 * scale * spacing;
        }
    }
}

/// `Alignment`
#[derive(Clone, Copy)]
pub enum Align {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Left,
    Right,
    Center,
}

impl Align {
    /// `ApplyAlignment()`: the top-left corner of a `w` x `h` box anchored at (x, y)
    fn apply(self, x: f32, y: f32, w: f32, h: f32) -> (f32, f32) {
        match self {
            Align::TopLeft => (x, y),
            Align::TopRight => (x - w, y),
            Align::BottomLeft => (x, y - h),
            Align::BottomRight => (x - w, y - h),
            Align::Left => (x, y - h * 0.5),
            Align::Right => (x - w, y - h * 0.5),
            Align::Center => (x - w * 0.5, y - h * 0.5),
        }
    }
}

pub struct Hud {
    metadata: Option<Rc<Metadata>>,
    /// each HUD animation's sheet (deferred ones loaded on first use)
    sheets: HashMap<i32, Option<Rc<GenericGraphic>>>,
    font: Option<Font>,
    /// `AnimTime` in seconds
    time: f32,
    boss_time: f32,
    /// `--jj1-hud`: the classic JJ1 panel in place of the score, health and weapon corners
    pub jj1: Option<crate::jj1hud::Jj1Panel>,
    /// Extended: the JJ1 panel was asked for but there are no JJ1 files (not tried again)
    pub jj1_missing: bool,
    /// `PreferencesCache::EnableReforgedHUD` (off: the legacy score and the hearts)
    pub reforged: bool,
    /// `_levelText`, `_levelTextTime` (-1: none)
    level_text: String,
    level_text_time: f32,
    /// JJ2+ scripts' `STRING::Size`
    level_text_scale: f32,
    /// `_coins`, `_coinsTime`, `_gems`, `_gemsLastType`, `_gemsTime`
    coins: i32,
    coins_time: f32,
    gems: i32,
    gems_last_type: u8,
    gems_time: f32,
    /// the full `UI::Font` (wobble, tags, lines) for the level texts, made with the level's palette on first use
    rich_font_file: Option<Vec<u8>>,
    rich_font: Option<(crate::font::Font, Vec<u32>)>,
    canvas: Option<crate::canvas::Canvas>,
    /// `_weaponWheel` (the port has one viewport: player 1's)
    wheel: [WheelState; 4],
}

/// `StillTime`, `TransitionTime` of the coins and gems
const COUNTER_STILL: f32 = 120.0;
const COUNTER_TRANSITION: f32 = 60.0;

impl Hud {
    pub fn new(loader: &LevelLoader) -> Self {
        let metadata = loader.resources.borrow_mut().metadata("UI/HUD");
        let font = loader
            .files
            .read("Animations/UI/font_small.font")
            .and_then(|d| {
                Font::load(&d)
                    .map_err(|e| eprintln!("the HUD font: {e}"))
                    .ok()
            });
        let mut sheets = HashMap::new();
        if let Some(m) = &metadata {
            for a in &m.animations {
                let g = a.base.clone().or_else(|| {
                    a.deferred
                        .and_then(|d| loader.resources.borrow_mut().graphics(&m.deferred[d].path))
                });
                sheets.insert(a.state, g);
            }
        }
        Hud {
            metadata,
            sheets,
            font,
            time: 0.0,
            boss_time: 0.0,
            jj1: None,
            jj1_missing: false,
            reforged: true,
            level_text: String::new(),
            level_text_time: -1.0,
            level_text_scale: 1.0,
            coins: 0,
            coins_time: -1.0,
            gems: 0,
            gems_last_type: 0,
            gems_time: -1.0,
            rich_font_file: loader.files.read("Animations/UI/font_small.font"),
            rich_font: None,
            canvas: None,
            wheel: [WheelState::default(); 4],
        }
    }

    /// `ShowLevelText()`
    fn show_level_text(&mut self, text: String, scale: f32) {
        if (self.level_text == text && self.level_text_scale == scale) || text.is_empty() {
            return;
        }
        self.level_text = text;
        self.level_text_scale = scale;
        self.level_text_time = 0.0;
    }

    /// `ShowCoins()`
    fn show_coins(&mut self, count: i32) {
        self.coins = count;
        if self.coins_time < 0.0 {
            self.coins_time = 0.0;
        } else if self.coins_time > COUNTER_TRANSITION {
            self.coins_time = COUNTER_TRANSITION;
        }
        if self.gems_time >= 0.0 {
            if self.gems_time <= COUNTER_TRANSITION + COUNTER_STILL {
                self.gems_time = COUNTER_TRANSITION + COUNTER_STILL;
            } else {
                self.gems_time = -1.0;
            }
        }
    }

    /// `ShowGems()`
    fn show_gems(&mut self, gem_type: u8, count: i32) {
        self.gems = count;
        self.gems_last_type = gem_type;
        if self.gems_time < 0.0 {
            self.gems_time = 0.0;
        } else if self.gems_time > COUNTER_TRANSITION {
            self.gems_time = COUNTER_TRANSITION;
        }
        if self.coins_time >= 0.0 {
            if self.coins_time <= COUNTER_TRANSITION + COUNTER_STILL {
                self.coins_time = COUNTER_TRANSITION + COUNTER_STILL;
            } else {
                self.coins_time = -1.0;
            }
        }
    }

    /// `GetFrameForTime()` of a state's animation, or `frame` when given
    /// The sheet, the frame and the palette offset
    fn element(&self, state: i32, frame: i32) -> Option<(Rc<GenericGraphic>, i32, u16)> {
        let m = self.metadata.as_ref()?;
        let a = m.animations.iter().find(|a| a.state == state)?;
        let g = self.sheets.get(&state)?.clone()?;
        let f = if frame >= 0 {
            frame
        } else if a.frame_count > 1 && a.anim_duration > 0.0 {
            ((self.time * a.frame_count as f32 / a.anim_duration) as i32).rem_euclid(a.frame_count)
        } else {
            0
        };
        Some((g, a.frame_offset + f, a.palette_offset))
    }

    /// `DrawElement()`
    fn draw(
        &self,
        view: &mut View,
        state: i32,
        frame: i32,
        x: f32,
        y: f32,
        align: Align,
        tint: Tint,
        scale: f32,
    ) {
        let Some((g, f, pal)) = self.element(state, frame) else {
            return;
        };
        let (w, h) = (
            g.frame_dimensions.0 as f32 * scale,
            g.frame_dimensions.1 as f32 * scale,
        );
        let (ax, ay) = align.apply(x, y, w, h);
        view.draw_cell(&g, f, ax, ay, scale, scale, tint, pal);
    }

    fn draw_rotated(
        &self,
        view: &mut View,
        state: i32,
        frame: i32,
        x: f32,
        y: f32,
        align: Align,
        tint: Tint,
        scale: f32,
        angle: f32,
    ) {
        let Some((g, f, pal)) = self.element(state, frame) else {
            return;
        };
        let (w, h) = (
            g.frame_dimensions.0 as f32 * scale,
            g.frame_dimensions.1 as f32 * scale,
        );
        let (ax, ay) = align.apply(x, y, w, h);
        view.draw_cell_rotated(&g, f, ax, ay, scale, scale, tint, angle, pal);
    }

    /// An element with its shadow 1.6 px below
    fn draw_shadowed(
        &self,
        view: &mut View,
        state: i32,
        frame: i32,
        x: f32,
        y: f32,
        align: Align,
        shadow: u8,
    ) {
        self.draw(
            view,
            state,
            frame,
            x,
            y + 1.6,
            align,
            Tint::Shadow(shadow),
            1.0,
        );
        self.draw(view, state, frame, x, y, align, Tint::Normal(255), 1.0);
    }

    fn text(
        &self,
        view: &mut View,
        text: &str,
        x: f32,
        y: f32,
        align: Align,
        scale: f32,
        spacing: f32,
    ) {
        if let Some(f) = &self.font {
            f.draw(
                view,
                text,
                x,
                y + 1.0,
                align,
                Tint::Shadow(82),
                scale,
                spacing,
            );
            f.draw(view, text, x, y, align, Tint::Normal(255), scale, spacing);
        }
    }

    /// Advances the HUD's timers by one game step (done every step, drawn or not, as the C++ `OnUpdate()`)
    pub fn update(&mut self, lvl: &mut Level, time_mult: f32) {
        // what the level handed its HUD
        for e in std::mem::take(&mut lvl.hud.events) {
            match e {
                // (`GetLevelText()` translates a whole text in the level's context)
                HudEvent::LevelText { text, whole, scale } => {
                    let text = if whole && !text.is_empty() { crate::i18n::trx_owned(&lvl.level_name, &text) } else { text };
                    self.show_level_text(text, scale);
                }
                HudEvent::Coins(n) => self.show_coins(n),
                HudEvent::Gems(t, n) => self.show_gems(t, n),
            }
        }
        if self.level_text_time >= 0.0 {
            self.level_text_time += time_mult;
        }
        if self.coins_time >= 0.0 {
            self.coins_time += time_mult;
        }
        if self.gems_time >= 0.0 {
            self.gems_time += time_mult;
        }
        if let Some(c) = &mut self.canvas {
            c.update(time_mult);
        }
        // `Canvas::AnimTimeMultiplier`
        self.time += time_mult * 0.014;
        // the boss's bar slides in over a second
        if lvl.active_boss.and_then(|b| lvl.actor(b)).is_some() {
            self.boss_time += time_mult;
        } else {
            self.boss_time = 0.0;
        }
        if let Some(j) = &mut self.jj1 {
            j.update(lvl);
        }
        self.update_weapon_wheel(lvl, time_mult);
    }

    /// `IsWeaponWheelVisible()`
    pub fn is_weapon_wheel_visible(&self, player_index: usize) -> bool {
        self.wheel.get(player_index).is_some_and(|w| w.anim > 0.0)
    }

    /// `UpdateWeaponWheel()`
    fn update_weapon_wheel(&mut self, lvl: &mut Level, time_mult: f32) {
        let index = 0;
        if lvl.players.is_empty() {
            return;
        }
        if self.prepare_weapon_wheel(lvl, index) {
            let st = &mut self.wheel[index];
            if st.anim < WHEEL_ANIM_DURATION {
                st.anim = (st.anim + time_mult).min(WHEEL_ANIM_DURATION);
            }
        } else {
            let st = &mut self.wheel[index];
            if st.anim > 0.0 {
                st.anim -= time_mult * 2.0;
                if st.anim <= 0.0 {
                    st.anim = 0.0;
                    lvl.inputs[index].frozen = false;
                    if let Some(p) = player_mut(lvl, index) {
                        if p.weapon_wheel_state == WeaponWheelState::Visible {
                            p.weapon_wheel_state = WeaponWheelState::Closing;
                        }
                    }
                }
            }
        }
    }

    /// `PrepareWeaponWheel()`: whether the wheel is held open (a release picks the weapon)
    fn prepare_weapon_wheel(&mut self, lvl: &mut Level, index: usize) -> bool {
        let st = &mut self.wheel[index];
        st.weapon_count = 0;
        let (style, reforged) = (lvl.prefs.weapon_wheel, lvl.is_reforged);
        let Some(p) = player_mut(lvl, index) else { return false };
        if style == 0 || !((p.controllable && p.controllable_external) || !reforged) || p.player_type == 4 {
            if st.anim > 0.0 {
                st.shown = false;
                st.last_index = -1;
            }
            return false;
        }
        if !lvl.action_pressed(index, action::CHANGE_WEAPON) || !lvl.action_is_gamepad(index, action::CHANGE_WEAPON) {
            if st.anim > 0.0 {
                let id = lvl.players[index];
                if let Some(mut a) = lvl.take_actor(id) {
                    if let Some(p) = a.as_any().downcast_mut::<Player>() {
                        if st.anim < WHEEL_ANIM_DURATION * 0.5 {
                            // a short press switches to the next weapon
                            if st.shown {
                                p.switch_to_next_weapon(lvl);
                            }
                        } else if st.last_index != -1 {
                            p.switch_to_weapon_by_index(lvl, st.last_index as usize);
                        }
                        st.weapon_count = weapon_count(p);
                    }
                    lvl.put_actor(id, a);
                }
                st.shown = false;
                st.last_index = -1;
            }
            return false;
        }
        st.shown = true;
        st.weapon_count = player_mut(lvl, index).map_or(0, |p| weapon_count(p));
        st.weapon_count > 0
    }

    /// `DrawWeaponWheel()`
    fn draw_weapon_wheel(&mut self, view: &mut View, lvl: &mut Level, index: usize) {
        use std::f32::consts::{FRAC_PI_2, TAU};
        let st = self.wheel[index];
        if st.anim <= 0.0 || st.weapon_count <= 0 {
            return;
        }
        let Some((line, _, line_pal)) = self.element(WEAPON_WHEEL, 0) else { return };
        let input = &mut lvl.inputs[index];
        if !input.frozen {
            input.frozen = true;
            input.frozen_movement = input.movement;
        }
        let (mut h, mut v) = (input.movement.x, input.movement.y);
        let style = lvl.prefs.weapon_wheel;
        let Some(p) = player_mut(lvl, index) else { return };
        if p.weapon_wheel_state == WeaponWheelState::Hidden && p.sugar_rush_left <= 0.0 && st.anim >= WHEEL_ANIM_DURATION * 0.1 {
            p.weapon_wheel_state = WeaponWheelState::Opening;
        }
        let (ammo, upgrades, ty, in_water) = (p.weapon_ammo, p.weapon_upgrades, p.player_type, p.in_water);
        let slots = wheel_slots(p);

        let (vw, vh) = (view.w as f32, view.h as f32);
        let center = (vw * 0.5, vh * 0.5);
        let angle_step = TAU / st.weapon_count as f32;
        if h.abs() + v.abs() < 0.5 {
            h = 0.0;
            v = 0.0;
        }
        let (requested_angle, requested_index) = if h == 0.0 && v == 0.0 {
            (f32::NAN, -1)
        } else {
            let mut a = v.atan2(h);
            if a < 0.0 {
                a += TAU;
            }
            let mut adjusted = a + FRAC_PI_2 + angle_step * 0.5;
            if adjusted >= TAU {
                adjusted -= TAU;
            }
            (a, (st.weapon_count as f32 * adjusted / TAU) as i32)
        };

        let scale = (vw.min(vh) * 0.0034).min(1.0);
        let alpha = st.anim / WHEEL_ANIM_DURATION;
        let easing = 1.0 - (1.0 - alpha).powi(3);
        let distance = scale * (20.0 + 70.0 * easing);
        let distance2 = scale * (10.0 + 50.0 * easing);
        let distance3 = distance2 * 2.0;
        let alpha_inner = ((h * h + v * v).sqrt() * easing * 1.5 - 0.6).min(1.0);
        let a8 = |a: f32| (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;

        // the weapons with ammo, clockwise from the top
        struct Item {
            weapon: usize,
            angle: f32,
            selected: bool,
            jj1: bool,
        }
        let mut items = Vec::new();
        let mut angle = -FRAC_PI_2;
        for &(i, jj1) in &slots {
            let selected = items.len() as i32 == requested_index;
            if selected {
                // (Extended: + 10, the JJ1 version)
                self.wheel[index].last_index = i as i32 + if jj1 { 10 } else { 0 };
            }
            items.push(Item { weapon: i, angle, selected, jj1 });
            angle += angle_step;
        }

        // in the C++ layers' order: the dim spots, the segments' shadows, the segments, the pointer, the icons,
        // the ammo counts
        for it in &items {
            let pos = (center.0 + it.angle.cos() * distance, center.1 + it.angle.sin() * distance);
            self.draw(view, WEAPON_WHEEL_DIM, -1, pos.0, pos.1, Align::Center, Tint::Shadow(a8(alpha * 0.6)), 5.0);
        }
        let (sx, sy) = (center.0 - distance2, center.1 - distance2);
        for it in &items {
            let (from, to) = (it.angle - angle_step * 0.4, it.angle + angle_step * 0.4);
            let shadow = a8(alpha * 0.2);
            for (dx, dy) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0), (-0.5, 0.0), (0.5, 0.0), (0.0, -0.5), (0.0, 0.5)] {
                draw_wheel_segment(view, &line, line_pal, sx + dx, sy + dy, distance3, distance3, from, to, 0, shadow);
            }
        }
        for it in &items {
            let (from, to) = (it.angle - angle_step * 0.4, it.angle + angle_step * 0.4);
            let (tint, a) = if it.selected { (0x80_ccff, alpha) } else { (0xff_ffff, alpha * 0.9) };
            draw_wheel_segment(view, &line, line_pal, sx, sy, distance3, distance3, from, to, tint, a8(a));
            if it.selected {
                let one = 1.0f32.to_radians();
                draw_wheel_segment(view, &line, line_pal, sx - 1.0, sy - 1.0, distance3 + 2.0, distance3 + 2.0, from + one, to - one, 0x80_ccff, a8(alpha * 0.3));
            }
        }
        if alpha_inner > 0.0 {
            self.draw_rotated(view, WEAPON_WHEEL_INNER, -1, center.0, center.1, Align::Center, Tint::Normal(a8(alpha_inner)), scale * easing, requested_angle);
        }
        for it in &items {
            let (state, dx, dy) = weapon_icon(ty, it.weapon, upgrades[it.weapon] & 1 != 0, in_water);
            let pos = (center.0 + it.angle.cos() * distance + dx, center.1 + it.angle.sin() * distance + dy);
            let (a, s) = if it.selected { (alpha, 1.0) } else { (alpha * 0.7, 0.9) };
            if it.jj1 {
                if let Some(look) = view.jj1.clone() {
                    let p = (center.0 + it.angle.cos() * distance, center.1 + it.angle.sin() * distance);
                    let (w, h) = (view.w, view.h);
                    look.draw_card(&mut view.frame, w, h, it.weapon, p.0.round(), p.1.round(), a8(a));
                    continue;
                }
            }
            // the Blaster in the player's colours when they are recoloured (the other weapons' colours are fixed)
            if it.weapon == 0 {
                view.recolor = view.fur_palette(ty, index);
            }
            self.draw(view, state, -1, pos.0.round(), pos.1.round(), Align::Center, Tint::Normal(a8(a)), s);
            view.recolor = None;
        }
        if style == 2 {
            if let Some(f) = &self.font {
                for it in &items {
                    let a = ammo[it.weapon];
                    let text = if a == u32::MAX { "x\u{221E}".to_string() } else { format!("x{}", a / 256) };
                    // `Colorize`: the dye's alpha is doubled
                    let tint = if it.selected {
                        Tint::Colorize(0x57_709e, a8(alpha))
                    } else {
                        Tint::Colorize(0x73_7373, a8(0.96 * alpha))
                    };
                    let (x, y) = (center.0 + it.angle.cos() * distance * 1.4, center.1 + it.angle.sin() * distance * 1.4);
                    f.draw(view, &text, x, y, Align::Center, tint, 0.9, 0.9);
                }
            }
        }
    }

    pub fn draw_hud(&mut self, view: &mut View, lvl: &mut Level) {
        self.draw_hud_elements(view, lvl);
        if !lvl.players.is_empty() {
            self.draw_weapon_wheel(view, lvl, 0);
        }
    }

    fn draw_hud_elements(&mut self, view: &mut View, lvl: &mut Level) {
        let (vw, vh) = (view.w as f32, view.h as f32);
        let boss = lvl
            .active_boss
            .and_then(|b| lvl.actor(b))
            .map(|a| (a.base().health, a.base().max_health));
        let Some(p) = lvl
            .players
            .first()
            .copied()
            .and_then(|id| lvl.actor(id))
            .and_then(|a| a.as_any().downcast_ref::<Player>())
        else {
            return;
        };
        let (score, lives, health) = (p.score, p.lives, p.base.health);
        let (ty, weapon, ammo, upgraded) = (
            p.player_type,
            p.current_weapon,
            p.weapon_ammo[p.current_weapon.min(9)],
            p.weapon_upgrades[p.current_weapon.min(9)] & 1 != 0,
        );
        let (weapon_allowed, in_water) = (p.weapon_allowed, p.in_water);
        let jj1_weapon = p.is_jj1();
        // the timed power-ups' seconds left (`ceilf(time * SecondsPerFrame)`): the shield, then the sugar rush
        let timers: Vec<i32> = [
            (p.active_shield != 0).then_some(p.active_shield_time),
            (p.sugar_rush_left > 0.0).then_some(p.sugar_rush_left),
        ]
        .into_iter()
        .flatten()
        .map(|t| (t * (1.0 / 60.0)).ceil() as i32)
        .collect();

        if let Some(j) = &self.jj1 {
            j.draw(view);
        } else {
            // OnDrawScore()
            let score_done = hook(view, lvl, Hook::Score);
            if score_done {
            } else if self.reforged {
                self.draw_shadowed(view, PICKUP_FOOD, -1, 3.0, 3.0, Align::TopLeft, 102);
                self.text(view, &format!("{:08}", score), 14.0, 5.0, Align::TopLeft, 1.0, 0.88);
            } else {
                self.text(view, &format!("{:08}", score), 4.0, 1.0, Align::TopLeft, 1.2, 0.88);
            }

            let health = if health < 32 && hook(view, lvl, Hook::Health) { 32 } else { health };
            let lives_done = hook(view, lvl, Hook::Lives);
            // OnDrawHealth(): the character, the lives, the carrots (the hearts in the legacy layout)
            let icon =
                CHARACTER_JAZZ + (ty.saturating_sub(1) as i32).min(CHARACTER_FROG - CHARACTER_JAZZ);
            // in the player's colours when they are recoloured
            view.recolor = view.fur_palette(ty, 0);
            if !lives_done {
                self.draw_shadowed(view, icon, -1, 38.0, vh - 1.0, Align::BottomRight, 102);
            }
            let lives = if lives_done { 0 } else { lives };
            view.recolor = None;
            if !self.reforged {
                if health < 32 {
                    for i in 0..health {
                        self.draw_shadowed(view, HEART, -1, vw - 4.0 - i as f32 * 16.0, 4.0, Align::TopRight, 77);
                    }
                }
                if lives > 0 {
                    let s = if lives < 255 { format!("x{lives}") } else { "x\u{221E}".to_string() };
                    self.text(view, &s, 32.0, vh - 1.0, Align::BottomLeft, 1.0, 1.0);
                }
            } else if lives > 0 {
                if health < 32 {
                    self.draw_carrots(view, 24.0, vh - 30.0, health);
                }
                let s = if lives < 255 {
                    format!("x{lives}")
                } else {
                    "x\u{221E}".to_string()
                };
                self.text(view, &s, 32.0, vh - 1.0, Align::BottomLeft, 1.0, 1.0);
            } else if health < 32 {
                self.draw_carrots(view, 24.0, vh - 20.0, health);
            }
            self.draw_timers(view, &timers);
            hook(view, lvl, Hook::PlayerTimer);

            // OnDrawWeaponAmmo() (not for the frog)
            if !hook(view, lvl, Hook::Ammo) && weapon_allowed && ty != 4 {
                let (mut px, mut py) = (vw - 40.0, vh - 2.0);
                let state = match weapon {
                    5 if in_water => {
                        py += 2.0;
                        WEAPON_TOASTER_DISABLED
                    }
                    _ => {
                        match weapon {
                            3 | 6 => px += 2.0,
                            8 => px += 6.0,
                            _ => {}
                        }
                        let base = if upgraded {
                            WEAPON_POWER_UP_BLASTER_JAZZ
                        } else {
                            WEAPON_BLASTER_JAZZ
                        };
                        // the blaster has one icon per character, the others follow it
                        if weapon == 0 {
                            base + (ty.saturating_sub(1) as i32).min(2)
                        } else {
                            base + 2 + weapon as i32
                        }
                    }
                };
                let s = if ammo == u32::MAX {
                    "x\u{221E}".to_string()
                } else {
                    format!("x{}", ammo / 256)
                };
                self.text(view, &s, vw - 40.0, vh - 2.0, Align::BottomLeft, 1.0, 0.96);
                // Extended: the JJ1 version's card
                let card = view.jj1.clone().filter(|l| jj1_weapon && l.has_card(weapon));
                if let Some(look) = card {
                    let (w, h) = (view.w, view.h);
                    look.draw_card(&mut view.frame, w, h, weapon, vw - 58.0, vh - 10.0, 255);
                } else if let Some((g, _, _)) = self.element(state, -1) {
                    if g.frame_dimensions.1 < 20 {
                        py -= ((20 - g.frame_dimensions.1) as f32 * 0.5).round();
                    }
                    if weapon == 0 {
                        view.recolor = view.fur_palette(ty, 0);
                    }
                    self.draw_shadowed(view, state, -1, px, py, Align::BottomRight, 102);
                    view.recolor = None;
                }
            }
        }

        self.draw_counters(view);

        // OnDrawActiveBoss()
        if let Some((h, max)) = boss {
            const TRANSITION: f32 = 60.0;
            let (y, alpha) = if self.boss_time < TRANSITION {
                let t = (TRANSITION - self.boss_time) / 8.0;
                (vh * 0.1 - t * t, (self.boss_time / TRANSITION).max(0.0))
            } else {
                (vh * 0.1, 1.0)
            };
            let perc = 0.08 + 0.84 * (h as f32 / max.max(1) as f32).clamp(0.0, 1.0);
            let a = (alpha * 255.0) as u8;
            self.draw(
                view,
                BOSS_HEALTH_BAR,
                0,
                vw * 0.5,
                y + 2.0,
                Align::Center,
                Tint::Shadow((0.1 * alpha * 255.0) as u8),
                1.0,
            );
            self.draw(
                view,
                BOSS_HEALTH_BAR,
                0,
                vw * 0.5,
                y,
                Align::Center,
                Tint::Normal(a),
                1.0,
            );
            // the fill, clipped to the health left (`DrawElementClipped()`)
            if let Some((g, f, pal)) = self.element(BOSS_HEALTH_BAR, 1) {
                let (w, hh) = (g.frame_dimensions.0 as f32, g.frame_dimensions.1 as f32);
                let (x0, y0) = Align::Center.apply(vw * 0.5, y, w, hh);
                let mut clip = View::scratch(
                    g.frame_dimensions.0 as usize,
                    g.frame_dimensions.1 as usize,
                    view.palette.clone(),
                );
                clip.draw_cell(&g, f, 0.0, 0.0, 1.0, 1.0, Tint::Normal(255), pal);
                let cw = (w * perc) as usize;
                for yy in 0..clip.h {
                    for xx in 0..cw.min(clip.w) {
                        let c = clip.frame[yy * clip.w + xx];
                        if c >> 24 != 0 {
                            view.put(x0 as i32 + xx as i32, y0 as i32 + yy as i32, c, a);
                        }
                    }
                }
            }
        }
    }

    /// The timed power-ups (`OnDrawHealth()`): a stopwatch and the seconds, right of the lives counter (the
    /// legacy layout: at the top, right of the middle), each one shifting the next to the right
    fn draw_timers(&self, view: &mut View, timers: &[i32]) {
        let (vw, vh) = (view.w as f32, view.h as f32);
        let mut x = if self.reforged { 68.0 } else { vw * 0.5 - 30.0 };
        for t in timers {
            let s = t.to_string();
            if self.reforged {
                self.draw(view, PICKUP_STOPWATCH, -1, x, vh - 8.0 + 1.6, Align::BottomLeft, Tint::Shadow(77), 0.6);
                self.draw(view, PICKUP_STOPWATCH, -1, x, vh - 8.0, Align::BottomLeft, Tint::Normal(255), 0.6);
                self.text(view, &s, x + 16.0, vh - 8.0, Align::BottomLeft, 0.8, 0.92);
                x += 40.0;
            } else {
                self.draw(view, PICKUP_STOPWATCH, -1, x, 1.0 + 1.6, Align::TopLeft, Tint::Shadow(77), 1.0);
                self.draw(view, PICKUP_STOPWATCH, -1, x, 1.0, Align::TopLeft, Tint::Normal(255), 1.0);
                self.text(view, &s, x + 24.0, 6.0, Align::TopLeft, 1.0, 1.0);
                x += 52.0;
            }
        }
    }

    /// `OnDrawCoins()` and `OnDrawGems()`: the counter slides up from the bottom, stays, then drops away
    fn draw_counters(&mut self, view: &mut View) {
        const TOTAL: f32 = COUNTER_STILL + COUNTER_TRANSITION * 2.0;
        let (vw, vh) = (view.w as f32, view.h as f32);
        for gems in [false, true] {
            let time = if gems { self.gems_time } else { self.coins_time };
            if time < 0.0 {
                continue;
            }
            let (offset, alpha) = if time < COUNTER_TRANSITION {
                let o = (COUNTER_TRANSITION - time) / 10.0;
                (-(o * o), (time / COUNTER_TRANSITION).max(0.1))
            } else if time > COUNTER_TRANSITION + COUNTER_STILL {
                let o = (time - COUNTER_TRANSITION - COUNTER_STILL) / 10.0;
                (o * o, (TOTAL - time) / COUNTER_TRANSITION)
            } else {
                (0.0, 1.0)
            };
            let alpha = alpha.clamp(0.0, 1.0);
            let alpha2 = alpha * alpha;
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
            let (x, y) = (vw * 0.5, vh * 0.92 + offset);
            let (state, shadow, main, count) = if gems {
                (PICKUP_GEM_RED + self.gems_last_type as i32, 0.4 * alpha2, 0.8 * alpha2, self.gems)
            } else {
                (PICKUP_COIN, 0.2 * alpha, alpha2, self.coins)
            };
            self.draw(view, state, -1, x, y + 2.5, Align::Right, Tint::Shadow(byte(shadow)), 0.8);
            self.draw(view, state, -1, x, y, Align::Right, Tint::Normal(byte(main)), 0.8);
            if let Some(f) = &self.font {
                let s = format!("x{count}");
                f.draw(view, &s, x, y + 2.5, Align::Left, Tint::Shadow(byte(0.3 * alpha)), 1.0, 1.0);
                f.draw(view, &s, x, y, Align::Left, Tint::Normal(byte(alpha2)), 1.0, 1.0);
            }
            if time > TOTAL {
                if gems {
                    self.gems_time = -1.0;
                } else {
                    self.coins_time = -1.0;
                }
            }
        }
    }

    /// `OnDrawLevelText()`: the text drops in from above the middle, stays, then rises away; drawn over the frame
    /// (after everything else, as the C++ draws it last)
    pub fn draw_level_text(&mut self, view: &mut View) {
        const STILL: f32 = 350.0;
        const TRANSITION: f32 = 100.0;
        const TOTAL: f32 = STILL + TRANSITION * 2.0;
        if self.level_text_time < 0.0 {
            return;
        }
        let t = self.level_text_time;
        let offset = if t < TRANSITION {
            ((TRANSITION - t) / 12.0).powi(3)
        } else if t > TRANSITION + STILL {
            -((t - TRANSITION - STILL) / 12.0).powi(3)
        } else {
            0.0
        };
        if self.rich_font.as_ref().map(|(_, p)| p != &view.palette).unwrap_or(true) {
            self.rich_font = self
                .rich_font_file
                .as_ref()
                .and_then(|d| crate::font::Font::load(d, &view.palette).ok())
                .map(|f| (f, view.palette.clone()));
        }
        let canvas = self.canvas.get_or_insert_with(|| crate::canvas::Canvas::new(view.w as i32, view.h as i32));
        if let Some((font, _)) = &self.rich_font {
            use crate::canvas::{Align as CAlign, Color};
            use crate::font::{Style, DEFAULT_COLOR};
            let (vw, vh) = (view.w as f32, view.h as f32);
            let scale = (if view.w >= 360 { 1.0 } else { 0.8 }) * self.level_text_scale;
            let st = Style::full(scale, 0.72, 0.8, 0.8, 0.4, 1.0, 1.0);
            let (mut co_shadow, mut co) = (0, 0);
            font.draw(canvas, &self.level_text, &mut co_shadow, vw * 0.5 + offset, vh * 0.04 + 2.5 * self.level_text_scale, 50, CAlign::Top, Color::rgba(0.0, 0.0, 0.0, 0.3), st);
            font.draw(canvas, &self.level_text, &mut co, vw * 0.5 + offset, vh * 0.04, 60, CAlign::Top, DEFAULT_COLOR, st);
            canvas.flush(&mut view.frame, view.w, view.h, None);
        }
        if t > TOTAL {
            self.level_text_time = -1.0;
            self.level_text.clear();
        }
    }

    /// `DrawHealthCarrots()`: 1, 3, 2, the extra ones, 5, 4, at half size, each swaying on its own
    fn draw_carrots(&self, view: &mut View, x: f32, y: f32, health: i32) {
        let carrot = |view: &mut View, frame: i32, cx: f32, cy: f32, angle: f32| {
            self.draw_rotated(
                view,
                PICKUP_CARROT,
                frame,
                cx - 1.0,
                cy + 1.0,
                Align::Left,
                Tint::Shadow(127),
                0.5,
                angle,
            );
            self.draw_rotated(
                view,
                PICKUP_CARROT,
                frame,
                cx + 1.0,
                cy + 1.0,
                Align::Left,
                Tint::Shadow(127),
                0.5,
                angle,
            );
            self.draw_rotated(
                view,
                PICKUP_CARROT,
                frame,
                cx,
                cy,
                Align::Left,
                Tint::Normal(255),
                0.5,
                angle,
            );
        };
        let (deg, rad) = (std::f32::consts::PI / 180.0, 180.0 / std::f32::consts::PI);
        // the sway moves in steps of a third of a degree
        let step = |a: f32| (a * 3.0 * rad).round() / (3.0 * rad);
        let t = self.time;
        let a1 = step((t * 10.0).sin() * deg);
        let a2 = step((t * 12.0 + 3.0).sin() * deg);
        let a3 = step((t * 11.0 + 7.0).sin() * deg);
        let mut off = 0.0;
        if health >= 1 {
            carrot(
                view,
                1,
                x + 1.0,
                y + 2.0,
                a1 * if health > 1 { -6.0 } else { -14.0 } + 0.2,
            );
            off = 7.0;
        }
        if health >= 3 {
            off -= 1.0;
            carrot(view, 2, x + off, y, a3 * 10.0);
            off += 6.0;
        }
        if health >= 2 {
            carrot(view, 2, x + off, y, a2 * -6.0 + 0.2);
            off = 17.0;
        }
        if health >= 6 {
            for i in 0..health - 5 {
                let mut a = if i % 3 == 1 { a2 } else { a3 } * (4.0 + ((i * 7) % 6) as f32);
                if i % 2 == 1 {
                    a = -a;
                }
                carrot(view, 2, x + off, y, a);
                off += 5.0;
            }
        }
        if health >= 5 {
            off -= 1.0;
            carrot(view, 3, x + off, y, a1 * 10.0);
            off += 5.0;
        }
        if health >= 4 {
            off -= 2.0;
            carrot(view, 5, x + off, y + 2.0, a2 * -6.0 - 0.4);
        }
    }
}

/// `DrawWeaponWheelSegment()`: an arc of the ellipse in the box (`x`, `y`, `width`, `height`) from `min_angle` to
/// `max_angle`, with a spoke out to 2.2 times the radius at each end, as a 1-px line strip textured along its length
/// by the top row of `texture` and tinted (`r | g << 8 | b << 16`)
fn draw_wheel_segment(
    view: &mut View,
    texture: &GenericGraphic,
    pal: u16,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    min_angle: f32,
    max_angle: f32,
    tint: u32,
    alpha: u8,
) {
    use std::f32::consts::TAU;
    let (w, h) = (width * 0.5, height * 0.5);
    let (x, y) = (x + w, y + h);
    let range = (max_angle - min_angle).min(TAU);
    let segments = ((w.max(h).powf(0.65) * 3.5 * range / TAU).round() as i32).clamp(4, 128);
    let step = range / (segments - 1) as f32;
    let count = segments + 2;
    const MULT: f32 = 2.2;
    let mut verts = Vec::with_capacity(count as usize);
    let mut angle = min_angle;
    verts.push((x + angle.cos() * (w * MULT - 0.5), y + angle.sin() * (h * MULT - 0.5), 0.0f32));
    for i in 1..count - 1 {
        verts.push((x + angle.cos() * (w - 0.5), y + angle.sin() * (h - 0.5), 0.15 + 0.7 * (i - 1) as f32 / (count - 3) as f32));
        angle += step;
    }
    angle -= step;
    verts.push((x + angle.cos() * (w * MULT - 0.5), y + angle.sin() * (h * MULT - 0.5), 1.0));
    let tex_w = texture.sheet_size.0 as f32;
    for (k, pair) in verts.windows(2).enumerate() {
        let ((x0, y0, u0), (x1, y1, u1)) = (pair[0], pair[1]);
        let n = (x1 - x0).abs().max((y1 - y0).abs()).ceil().max(1.0) as i32;
        // each segment leaves its last pixel to the next one, except the strip's last
        let last = if k + 2 == verts.len() { n } else { n - 1 };
        for j in 0..=last {
            let t = j as f32 / n as f32;
            let (px, py) = ((x0 + (x1 - x0) * t).floor() as i32, (y0 + (y1 - y0) * t).floor() as i32);
            let u = u0 + (u1 - u0) * t;
            if let Some(c) = view.sheet_pixel(texture, (u * tex_w) as i32, 0, pal) {
                view.put(px, py, crate::render::modulate(c, tint), alpha);
            }
        }
    }
}

/// Lets the level's script draw a part of the HUD (`LevelScriptLoader::OnDraw()`); whether that replaces it
fn hook(view: &mut View, lvl: &mut Level, hook: Hook) -> bool {
    if !lvl.has_script {
        return false;
    }
    let Some((replaces, drawn)) = lvl.script_canvas(hook) else { return false };
    for d in &drawn {
        view.paint(lvl, d, 0.0, 0.0);
    }
    replaces
}
