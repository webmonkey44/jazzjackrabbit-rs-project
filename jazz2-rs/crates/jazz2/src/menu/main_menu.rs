//! `MainMenu`: the title screen and the root of the section stack. Its background is the Reforged one (a tile
//! set's 8x8 block warped by `TexturedBackground.shader`, the level's "sky" effect) or, with the Reforged menu
//! off, the legacy one (three tiled textures turning); then the logo, the version and copyright corners, the
//! December snow, and the white fade after the intro.

use super::{content_bounds, res, Ctx, Layer, Rect, Req, Res, Stack};
use crate::canvas::{Affine, Align, Blend, Canvas, Color, Quad, Shader};
use crate::font::{Style, DEFAULT_COLOR};
use crate::prefs::{opt, Prefs};
use jazz2_core::content::tileset::read_tileset;
use jazz2_core::game::LevelLoader;
use crate::sky::{sky_pass, star_field, Sky};

const MENU16: i32 = 120;
const MENU32: i32 = 121;
const MENU128: i32 = 122;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Preset {
    None,
    Default,
    Carrotus,
    SharewareDemo,
    Xmas,
}

/// `TileMap::DestructibleDebris` as the menu's snow uses it
struct Debris {
    pos: (f32, f32),
    depth: u16,
    size: (f32, f32),
    speed: (f32, f32),
    accel: (f32, f32),
    scale: f32,
    angle: f32,
    angle_speed: f32,
    alpha: f32,
    alpha_speed: f32,
    time: f32,
    frame: i32,
}

pub struct MainMenu {
    pub res: Res,
    stack: Stack,
    bg: Canvas,
    clipped: Canvas,
    overlay: Canvas,
    view: (i32, i32),
    content: Rect,
    transition_white: f32,
    logo_transition: f32,
    preset: Preset,
    sky: Option<Sky>,
    bg_pos: (f32, f32),
    bg_phase: f32,
    debris: Vec<Debris>,
    pressed: u32,
    rng: u64,
    /// the song the menu wants (`PlayMenuMusic()`), taken by the game
    pub music: Option<String>,
    reforged: bool,
    dithering: bool,
}

/// The month now (0 = January), from the clock in UTC (`time()` + `localtime()`; `None` before 2000)
fn current_month() -> Option<u32> {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    let days = secs.div_euclid(86400);
    // civil_from_days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y >= 2000).then_some((m - 1) as u32)
}

impl MainMenu {
    /// `MainMenu::MainMenu()`: the background preset (and its palette), the metadata and fonts, the music, then
    /// the first section
    pub fn new(loader: &LevelLoader, prefs: &mut Prefs, after_intro: bool, view: (i32, i32)) -> MainMenu {
        let reforged = prefs.has(opt::ENABLE_REFORGED_MAIN_MENU);
        let (preset, sky, palette) = prepare_textured_background(loader, view);
        let res = Res::load(loader, palette);
        let mut rng = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            | 1;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let music = if reforged {
            Some(if next() & 1 == 0 { "bonus2.j2b" } else { "bonus3.j2b" }.to_string())
        } else {
            Some("menu.j2b".to_string())
        };
        let mut m = MainMenu {
            res,
            stack: Stack::new(),
            bg: Canvas::new(view.0, view.1),
            clipped: Canvas::new(view.0, view.1),
            overlay: Canvas::new(view.0, view.1),
            view,
            content: content_bounds(view),
            transition_white: if after_intro { 1.0 } else { 0.0 },
            logo_transition: 0.0,
            preset,
            sky,
            bg_pos: (0.0, 0.0),
            bg_phase: 0.0,
            debris: Vec::new(),
            // Fire and Menu count as held, so the key that got here does nothing
            pressed: (1 << super::act::FIRE) | (1 << (super::act::FIRE + 16)) | (1 << super::act::MENU) | (1 << (super::act::MENU + 16)),
            rng,
            music,
            reforged,
            dithering: prefs.has(opt::BACKGROUND_DITHERING),
        };
        let mut reqs = Vec::new();
        m.with_ctx(prefs, loader, &mut reqs, |stack, ctx| {
            stack.switch_to(Box::new(super::begin::BeginSection::new()), ctx);
            // the play style is chosen on the first run
            if ctx.prefs.first_run {
                let s = super::first_run::FirstRunSection::new(ctx);
                stack.switch_to(Box::new(s), ctx);
            }
        });
        m
    }

    fn next_u32(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 16) as u32
    }

    /// `Random().FastFloat(a, b)`
    fn rand_f(&mut self, a: f32, b: f32) -> f32 {
        a + (self.next_u32() as f32 / u32::MAX as f32) * (b - a)
    }

    /// Runs `f` with the stack and a context on the background canvas
    fn with_ctx<R>(
        &mut self,
        prefs: &mut Prefs,
        loader: &LevelLoader,
        reqs: &mut Vec<Req>,
        f: impl FnOnce(&mut Stack, &mut Ctx) -> R,
    ) -> R {
        let mut ctx = Ctx {
            res: &self.res,
            canvas: &mut self.bg,
            anim_time: 0.0,
            view: self.view,
            content: self.content,
            pressed: self.pressed,
            prefs,
            loader,
            text_transition: self.logo_transition,
            reqs,
            in_game: false,
        };
        ctx.anim_time = ctx.canvas.anim_time;
        f(&mut self.stack, &mut ctx)
    }

    /// `ApplyPreferencesChanges()` for what the menu itself shows
    pub fn prefs_changed(&mut self, prefs: &Prefs) {
        self.dithering = prefs.has(opt::BACKGROUND_DITHERING);
        let reforged = prefs.has(opt::ENABLE_REFORGED_MAIN_MENU);
        if reforged != self.reforged {
            self.reforged = reforged;
            // `ChangedPreferencesType::MainMenu`: the music is chosen again
            self.music = Some(if reforged {
                if self.next_u32() & 1 == 0 { "bonus2.j2b" } else { "bonus3.j2b" }
            } else {
                "menu.j2b"
            }
            .to_string());
        }
    }

    pub fn nav_flags(&self) -> u8 {
        self.stack.nav_flags()
    }

    /// Opens a section over the current one (`SwitchToSection()` from outside the menu)
    pub fn open(&mut self, prefs: &mut Prefs, loader: &LevelLoader, make: impl FnOnce(&mut Ctx) -> Box<dyn super::Section>) {
        let mut reqs = Vec::new();
        self.with_ctx(prefs, loader, &mut reqs, |stack, ctx| {
            let s = make(ctx);
            stack.switch_to(s, ctx);
        });
    }

    /// `OnBeginFrame()`: input (`nav`: this frame's actions), the background's drift, the fades, the snow, the
    /// sections. Returns what the game must do (start a level, quit, play sounds).
    pub fn update(&mut self, nav: u32, prefs: &mut Prefs, loader: &LevelLoader, time_mult: f32) -> Vec<Req> {
        self.pressed = ((self.pressed & 0xffff) << 16) | nav;
        self.update_debris(time_mult);
        self.bg_pos.0 += time_mult * 1.2;
        self.bg_pos.1 += time_mult * -0.2 + time_mult * self.bg_phase.sin() * 0.6;
        self.bg_phase += time_mult * 0.001;
        if self.transition_white > 0.0 {
            self.transition_white = (self.transition_white - 0.02 * time_mult).max(0.0);
        }
        if self.logo_transition < 1.0 {
            self.logo_transition = (self.logo_transition + time_mult * 0.04).min(1.0);
        }
        for c in [&mut self.bg, &mut self.clipped, &mut self.overlay] {
            c.update(time_mult);
        }
        let mut reqs = Vec::new();
        self.with_ctx(prefs, loader, &mut reqs, |stack, ctx| stack.update(ctx, time_mult));
        self.handle(reqs, prefs, loader)
    }

    /// Carries out the stack's requests; returns the game's
    fn handle(&mut self, mut reqs: Vec<Req>, prefs: &mut Prefs, loader: &LevelLoader) -> Vec<Req> {
        let mut out = Vec::new();
        while !reqs.is_empty() {
            let mut more = Vec::new();
            for r in reqs {
                match r {
                    Req::Switch(s) => self.with_ctx(prefs, loader, &mut more, |st, ctx| st.switch_to(s, ctx)),
                    Req::Leave => self.with_ctx(prefs, loader, &mut more, |st, ctx| st.leave(ctx)),
                    Req::PrefsChanged => {
                        self.prefs_changed(prefs);
                        out.push(Req::PrefsChanged);
                    }
                    Req::Apply => self.prefs_changed(prefs),
                    Req::Recreate => self.with_ctx(prefs, loader, &mut more, |st, ctx| st.recreate(Box::new(super::begin::BeginSection::new()), ctx)),
                    other => out.push(other),
                }
            }
            reqs = more;
        }
        out
    }

    fn update_debris(&mut self, time_mult: f32) {
        if self.preset == Preset::Xmas && self.reforged {
            let n = (self.next_u32() % ((3.0 * time_mult) as u32 + 1)) as i32;
            for _ in 0..n {
                let (vw, vh) = (self.view.0 as f32, self.view.1 as f32);
                let pos = (self.rand_f(vw * -0.3, vw * 1.3), self.rand_f(vh * -0.5, vh * 0.5));
                let Some((a, g)) = self.res.element(res::SNOW) else { break };
                let (frame_offset, frame_count) = (a.frame_offset, a.frame_count.max(1));
                let scale = self.rand_f(0.4, 1.1);
                let speed_x = self.rand_f(-1.6, -1.2) * scale;
                let speed_y = self.rand_f(3.0, 4.0) * scale;
                let accel = self.rand_f(-0.008, 0.008) * scale;
                let frame = frame_offset + (self.next_u32() % frame_count as u32) as i32;
                let (_, _, w, h, _, _) = super::frame_rect(&g, frame);
                let angle = self.rand_f(0.0, std::f32::consts::TAU);
                self.debris.push(Debris {
                    pos,
                    depth: (super::MAIN_LAYER as f32 - 100.0 + 200.0 * scale) as u16,
                    size: (w as f32, h as f32),
                    speed: (speed_x, speed_y),
                    accel: (accel, accel.abs()),
                    scale,
                    angle,
                    angle_speed: speed_x * 0.02,
                    alpha: 1.0,
                    alpha_speed: 0.0,
                    time: 160.0,
                    frame,
                });
            }
        }
        let t = time_mult;
        self.debris.retain(|d| d.scale > 0.0 && d.alpha > 0.0);
        for d in &mut self.debris {
            d.time -= t;
            if d.time <= 0.0 {
                d.alpha_speed = -(0.02f32).min(d.alpha);
            }
            d.pos.0 += d.speed.0 * t + 0.5 * d.accel.0 * t * t;
            d.pos.1 += d.speed.1 * t + 0.5 * d.accel.1 * t * t;
            if d.accel.0 != 0.0 {
                d.speed.0 = (d.speed.0 + d.accel.0 * t).min(10.0);
            }
            if d.accel.1 != 0.0 {
                d.speed.1 = (d.speed.1 + d.accel.1 * t).min(10.0);
            }
            d.angle += d.angle_speed * t;
            d.alpha += d.alpha_speed * t;
        }
    }

    /// Draws the menu into `frame` (the view's size)
    pub fn render(&mut self, frame: &mut [u32], prefs: &mut Prefs, loader: &LevelLoader) {
        let (w, h) = (self.view.0 as usize, self.view.1 as usize);
        frame.iter_mut().for_each(|p| *p = 0xff00_0000);
        let legacy = !self.reforged && self.draw_legacy_background(loader);
        if !legacy {
            self.draw_sky(frame);
        }
        self.draw_title(prefs, loader);
        let mut reqs = Vec::new();
        // the sections, layer by layer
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
                text_transition: self.logo_transition,
                reqs: &mut reqs,
                in_game: false,
            };
            ctx.anim_time = ctx.canvas.anim_time;
            self.stack.draw(&mut ctx, layer);
        }
        self.draw_debris();
        if self.transition_white > 0.0 {
            self.overlay.draw_solid((0.0, 0.0), 950, (w as f32, h as f32), Color::rgba(1.0, 1.0, 1.0, self.transition_white), false);
        }
        self.bg.flush(frame, w, h, None);
        let clip = self.stack.clip(self.content, self.view);
        self.clipped.flush(frame, w, h, clip);
        self.overlay.flush(frame, w, h, None);
    }

    /// The logo, the version and the copyright (`MenuBackgroundCanvas::OnDraw()`)
    fn draw_title(&mut self, prefs: &mut Prefs, loader: &LevelLoader) {
        let sections = self.stack.sections.len();
        draw_logo(&self.res, &mut self.bg, prefs, loader, self.view, self.content, self.logo_transition, sections);
    }

    /// `RenderLegacyBackground()`: false when the textures are missing
    fn draw_legacy_background(&mut self, loader: &LevelLoader) -> bool {
        let (Some(i16), Some(i32_), Some(i128)) = (self.res.image(MENU16), self.res.image(MENU32), self.res.image(MENU128)) else {
            return false;
        };
        let dims = |s: i32| self.res.element(s).map(|(_, g)| (g.frame_dimensions.0 as f32, g.frame_dimensions.1 as f32));
        let (Some(d16), Some(d32), Some(d128)) = (dims(MENU16), dims(MENU32), dims(MENU128)) else { return false };
        let t = self.bg.anim_time;
        let center = ((self.view.0 / 2) as f32, (self.view.1 / 2) as f32);
        let layers = [
            (i16, d16, 96.0, (0.6 + 0.04 * (t * 0.2).sin()), center, t * -0.2, 100u16),
            (
                i32_,
                d32,
                56.0,
                (0.6 + 0.04 * (t * 0.2).sin()),
                (center.0 + 96.0 * (t * 0.37).sin(), center.1 + 96.0 * (t * 0.31).cos()),
                t * 0.4,
                110,
            ),
            (
                i128,
                d128,
                20.0,
                (0.6 + 0.2 * (t * 0.4).sin()),
                (center.0 + 64.0 * (t * 0.25).sin(), center.1 + 64.0 * (t * 0.32).cos()),
                t * 0.3,
                120,
            ),
        ];
        for (img, dim, repeats, s, c, angle, z) in layers {
            let scale = s * repeats;
            let size = (dim.0 * scale, dim.1 * scale);
            let xf = Affine::translation(c.0, c.1).then_rotate(angle).then_translate(size.0 * -0.5, size.1 * -0.5);
            let src = [0.0, 0.0, img.w as f32 * repeats, img.h as f32 * repeats];
            self.bg.quad(
                z,
                Quad { img, src, size, xf, color: Color::WHITE, shader: Shader::Sprite, blend: Blend::Alpha, linear: false, wrap: true },
            );
        }
        let title_y = self.content.y - 30.0;
        let anim_time = self.bg.anim_time;
        let mut prefs = Prefs::defaults(std::path::PathBuf::new());
        draw_element_on(
            &self.res,
            &mut self.bg,
            &mut prefs,
            loader,
            anim_time,
            res::MENU_GLOW,
            0,
            center.0,
            title_y,
            130,
            Align::Center,
            Color::rgba(1.0, 1.0, 1.0, 0.14),
            16.0,
            10.0,
            true,
            true,
        );
        true
    }

    /// `RenderTexturedBackground()`: `TexturedBackground.shader` (the dithered variant when the option is on)
    fn draw_sky(&self, frame: &mut [u32]) {
        if let Some(sky) = &self.sky {
            sky_pass(sky, self.view, self.bg_pos, self.dithering, frame);
        }
    }

    fn draw_debris(&mut self) {
        let Some(img) = self.res.image(res::SNOW) else { return };
        let Some((_, g)) = self.res.element(res::SNOW) else { return };
        for d in &self.debris {
            let (x, y, w, h, _, _) = super::frame_rect(&g, d.frame);
            let xf = Affine::translation(d.pos.0, d.pos.1)
                .then_rotate(d.angle)
                .then_scale(d.scale, d.scale)
                .then_translate(d.size.0 * -0.5, d.size.1 * -0.5);
            self.overlay.quad(
                d.depth,
                Quad {
                    img: img.clone(),
                    src: [x as f32, y as f32, w as f32, h as f32],
                    size: d.size,
                    xf,
                    color: Color::rgba(1.0, 1.0, 1.0, d.alpha),
                    shader: Shader::Sprite,
                    blend: Blend::Alpha,
                    linear: true,
                    wrap: false,
                },
            );
        }
    }
}

/// [`Ctx::draw_element`] without a context (the container's own drawing)
#[allow(clippy::too_many_arguments)]
fn draw_element_on(
    res: &Res,
    canvas: &mut Canvas,
    prefs: &mut Prefs,
    loader: &LevelLoader,
    anim_time: f32,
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
    let mut reqs = Vec::new();
    let mut ctx = Ctx {
        res,
        canvas,
        anim_time,
        view: (0, 0),
        content: Rect::default(),
        pressed: 0,
        prefs,
        loader,
        text_transition: 1.0,
        reqs: &mut reqs,
        in_game: false,
    };
    ctx.draw_element(state, frame, x, y, z, align, color, sx, sy, additive, unaligned);
}

/// `PrepareTexturedBackground()` + `TryLoadBackgroundPreset()`: the preset, the warped block and the palette the
/// menu's sprites and fonts take
fn prepare_textured_background(loader: &LevelLoader, view: (i32, i32)) -> (Preset, Option<Sky>, Vec<u32>) {
    let month = current_month();
    let mut order = Vec::new();
    if matches!(month, Some(11) | Some(0)) {
        order.push((Preset::Xmas, "xmas2"));
    }
    order.extend([(Preset::Default, "easter99"), (Preset::Carrotus, "carrot1"), (Preset::SharewareDemo, "diam2")]);
    for (preset, name) in order {
        let path = loader.files.paths.tileset_file(name);
        let Ok(file) = std::fs::read(&path) else { continue };
        let Ok(ts) = read_tileset(name, &file) else { continue };
        let Ok(rgba) = ts.image_rgba(&file) else { continue };
        let per_row = (ts.width as usize / 32).max(1);
        // the 8x8 layout of tile ids
        let mut ids = Vec::with_capacity(64);
        if preset == Preset::SharewareDemo {
            for i in (240..240 + 6 * 10).step_by(10) {
                ids.extend((0..8).map(|j| i + j));
            }
            for i in (451..451 + 2 * 10).step_by(10) {
                ids.extend((0..8).map(|j| i + j));
            }
        } else {
            let start = if preset == Preset::Xmas { 420 } else { 360 };
            for i in (start..start + 8 * 10).step_by(10) {
                ids.extend((0..8).map(|j| i + j));
            }
        }
        let mut px = vec![0xff00_0000u32; 256 * 256];
        for (n, &id) in ids.iter().enumerate() {
            let (bx, by) = ((n % 8) * 32, (n / 8) * 32);
            let (sx, sy) = ((id % per_row) * 32, (id / per_row) * 32);
            for y in 0..32 {
                for x in 0..32 {
                    let Some(&c) = rgba.get((sy + y) * ts.width as usize + sx + x) else { continue };
                    // over the render target's black
                    let a = c >> 24;
                    let mix = |s: u32| (s * a / 255) & 0xff;
                    px[(by + y) * 256 + bx + x] = mix(c & 0xff) | mix((c >> 8) & 0xff) << 8 | mix((c >> 16) & 0xff) << 16 | 0xff00_0000;
                }
            }
        }
        let (horizon, with_stars) = match preset {
            Preset::Default => ([0.098, 0.35, 1.0], false),
            _ => ([0.0, 0.0, 0.06], true),
        };
        let mut stars = Vec::new();
        if with_stars {
            let (w, h) = (view.0 as usize, view.1 as usize);
            stars = vec![0.0f32; w * h];
            for py in 0..h {
                for x in 0..w {
                    // (UV * uViewSize / uViewSize.xx): both in units of the view's width
                    let (sx, sy) = ((x as f32 + 0.5) / w as f32, (py as f32 + 0.5) / w as f32);
                    let a = star_field(sx * 7.0, sy * 7.0, 0.00008);
                    let b = star_field((sx + 0.5) * 7.0, (sy + 0.5) * 7.0, 0.00008);
                    stars[py * w + x] = a + b;
                }
            }
        }
        return (preset, Some(Sky { tex: px, tw: 256, th: 256, horizon, circle: false, stars }), ts.palette.clone());
    }
    (Preset::None, None, jazz2_core::content::sprite_palette::SPRITE_PALETTE.to_vec())
}

/// The logo, the version and the copyright (`MenuBackgroundCanvas::OnDraw()`, also the in-game menu's)
#[allow(clippy::too_many_arguments)]
pub fn draw_logo(res: &Res, bg: &mut Canvas, prefs: &mut Prefs, loader: &LevelLoader, view: (i32, i32), content: Rect, logo_transition: f32, sections: usize) {
    let (vw, vh) = (view.0 as f32, view.1 as f32);
    let center = ((view.0 / 2) as f32, (view.1 / 2) as f32);
    let t = ((view.1 - 272) as f32 / 128.0).clamp(0.0, 1.0);
    let blend = |c: f32, f: f32| c + (f - c) * t;
    let title_offset = blend(12.0, 30.0);
    let title_y = content.y - title_offset;
    let base = blend(0.85, 1.0);
    let lt = logo_transition;
    let logo_scale = base + (1.0 - lt) * 7.0;
    let text_scale = base + (1.0 - lt) * 2.0;
    let tx = base + (1.0 - lt) * 1.2;
    let ty = (1.0 - lt) * 120.0;
    let text_t = (1.0 - lt) * 60.0;
    let mut reqs = Vec::new();
    // the logo's carrot and its shadow
    {
        let anim_time = bg.anim_time;
        let canvas = &mut *bg;
        
        let mut el = |state: i32, x: f32, y: f32, z: u16, c: Color, s: f32| {
            draw_element_on(res, canvas, prefs, loader, anim_time, state, -1, x, y, z, Align::Center, c, s, s, false, false);
        };
        el(res::MENU_CARROT, center.0 - 76.0 * tx, title_y - 6.0 + ty + 2.0, super::SHADOW_LAYER + 200, Color::rgba(0.0, 0.0, 0.0, 0.3), 0.8 * logo_scale);
        el(res::MENU_CARROT, center.0 - 76.0 * tx, title_y - 6.0 + ty, super::MAIN_LAYER + 200, Color::WHITE, 0.8 * logo_scale);
    }
    if let Some(medium) = &res.medium {
        let mut co = 0;
        let fsl = super::FONT_SHADOW_LAYER + 200;
        let fl = super::FONT_LAYER + 200;
        let shadow = |a: f32| Color::rgba(0.0, 0.0, 0.0, a);
        let jazz = Style::full(0.75 * text_scale, 1.65, 3.0, 3.0, 0.0, 0.92, 1.0);
        let two = Style::full(0.5 * text_scale, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0);
        let resur = Style::full(0.5 * text_scale, 0.4, 1.2, 1.2, 0.46, 0.8, 1.0);
        let c = &mut *bg;
        medium.draw(c, "Jazz", &mut co, center.0 - 63.0 * tx + text_t, title_y + ty + 2.0, fsl, Align::Left, shadow(0.32), jazz);
        medium.draw(c, "2", &mut co, center.0 - 19.0 * tx + text_t, title_y - 8.0 + ty + 2.0, fsl, Align::Left, shadow(0.32), two);
        medium.draw(c, "Resurrection", &mut co, center.0 - 10.0 * tx + text_t, title_y + 4.0 + ty + 2.5, fsl, Align::Left, shadow(0.3), resur);
        let mut co = 0;
        medium.draw(c, "Jazz", &mut co, center.0 - 63.0 * tx + text_t, title_y + ty, fl, Align::Left, Color::rgba(0.54, 0.44, 0.34, 0.5), jazz);
        medium.draw(c, "2", &mut co, center.0 - 19.0 * tx + text_t, title_y - 8.0 + ty, fl, Align::Left, Color::rgba(0.54, 0.44, 0.34, 0.5), two);
        medium.draw(c, "Resurrection", &mut co, center.0 - 10.0 * tx + text_t, title_y + 4.0 + ty, fl, Align::Left, Color::rgba(0.6, 0.42, 0.42, 0.5), resur);
    }
    // the corners, while the view is tall enough or the root section is on top
    if view.1 >= 300 || sections <= 1 {
        let by = vh - blend(4.0, 10.0);
        let st = Style::full(0.7, 0.4, 1.2, 1.2, 0.46, 0.8, 1.0);
        let version = format!("v{} (Rust)", env!("CARGO_PKG_VERSION"));
        let mut ctx = Ctx {
            res,
            canvas: bg,
            anim_time: 0.0,
            view: view,
            content: content,
            pressed: 0,
            prefs,
            loader,
            text_transition: logo_transition,
            reqs: &mut reqs,
            in_game: false,
        };
        let mut co = 0;
        ctx.draw_string_shadow(&version, &mut co, vw - 24.0, by, super::FONT_LAYER, Align::BottomRight, DEFAULT_COLOR, st);
        ctx.draw_string_shadow("\u{a9} 2016-2026  Dan R.", &mut co, 24.0, by, super::FONT_LAYER, Align::BottomLeft, DEFAULT_COLOR, st);
    }
}
