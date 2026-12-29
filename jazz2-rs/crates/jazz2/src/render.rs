//! A software renderer for a level: the tile layers (`TileMap::DrawLayer()`'s parallax, wrapping and flips) and
//! the actors' current frames, ordered by depth, into an RGBA view. Presentation only: it reads the level and
//! changes nothing the game logic sees.

use jazz2_core::actors::state;
use jazz2_core::content::level::{tile_flags, LayerTexture, LayerType, TileMapLayer};
use jazz2_core::content::metadata::GenericGraphic;
use jazz2_core::content::sprite_palette::with_gem_palettes;
use jazz2_core::level::Level;
use jazz2_core::script::draw::{mode, pixel, Draw, Hook, Palettes, Picture, Shape};

const TILE: i32 = 32;
/// `TileMap::HardcodedOffset`
const HARDCODED_OFFSET: f32 = 70.0;

/// Where a textured layer is drawn (as `TextureView` in the C++): JJ2+ draws a `w` x `h` rectangle at (`x`, `y`) of
/// the view as the part at (`ox`, `oy`) of a `vw` x `vh` view (the whole view on the full screen surfaces)
/// Debugging: the players' sprites are not drawn (F9 in a -debug copy
/// offline, or `JAZZ2_HIDE_PLAYER=FRAME` from that test frame on), to see
/// what is behind them. Offline only: a fair-play rule.
pub static HIDE_PLAYERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Debugging: the layers in front of the sprites are not drawn (F10 in a
/// -debug copy offline, or `JAZZ2_NO_FRONT=1`): what they hide shows.
pub static HIDE_FRONT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn hide_players() -> bool {
    HIDE_PLAYERS.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug)]
struct TexView {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    vw: i32,
    vh: i32,
    ox: i32,
    oy: i32,
}

impl TexView {
    /// As `TileMap::GetTextureView()` (plus.dll 0x10227b90): the full screen surfaces are the whole view. The inner
    /// ones, along an axis the layer does not repeat on, are where the layer is in the view: INNERWINDOW as that part
    /// of the view, INNERLAYER as that part of a view the size of the layer (from its edge). `x`, `y`: the layer's
    /// position at the view's top left
    fn of(layer: &TileMapLayer, view: (i32, i32), x: f32, y: f32) -> Option<TexView> {
        let surface = layer.texture.surface;
        let d = &layer.description;
        let mut axes = [(0, 0, 0, 0); 2];
        for (axis, (view_size, pos, repeats, layer_size)) in
            [(view.0, x, d.repeat_x, layer.width * TILE), (view.1, y, d.repeat_y, layer.height * TILE)].into_iter().enumerate()
        {
            if surface < 3 || repeats {
                axes[axis] = (0, view_size, view_size, 0);
                continue;
            }
            let edge = -(pos.floor() as i32);
            let start = edge.max(0);
            let size = (edge.min(0) + layer_size).min(view_size - start);
            if size < 1 {
                return None;
            }
            axes[axis] = if surface == 3 { (start, size, view_size, start) } else { (start, size, layer_size, -edge.min(0)) };
        }
        let v = TexView { x: axes[0].0, w: axes[0].1, vw: axes[0].2, ox: axes[0].3, y: axes[1].0, h: axes[1].1, vh: axes[1].2, oy: axes[1].3 };
        (v.w > 0 && v.h > 0).then_some(v)
    }
}
/// `ILevelHandler::MainPlaneZ`: layers deeper than this are drawn behind the actors
const MAIN_PLANE_Z: u16 = 500;
/// `ILevelHandler::SpritePlaneZ`
const SPRITE_PLANE_Z: u16 = MAIN_PLANE_Z + 10;
/// `LayerRendererType::Sky` (`Circle` is the next)
const SKY: u8 = 10;

/// One tile set's image, `offset..offset + count` of the level's tile ids
struct TileImage {
    /// the first of its tiles in the level's numbering
    first: i32,
    /// and in the sheet
    offset: i32,
    count: i32,
    width: i32,
    index: Vec<u8>,
    /// the pixels of the 32-bit tiles (empty without any)
    color: Vec<u32>,
    rgba: Vec<u32>,
}

impl TileImage {
    fn read(part: &jazz2_core::tiles::TileSetPart, first: i32) -> Option<Self> {
        let set = part.data.as_ref()?;
        let (index, color) = set.sheet(&std::fs::read(&set.file).ok()?).ok()?;
        Some(TileImage { first, offset: part.offset as i32, count: part.count as i32, width: set.width as i32, index, color, rgba: Vec::new() })
    }

    fn color(&mut self, palette: &[u32]) {
        self.rgba = self.index.iter().map(|&i| if i == 0 { 0 } else { palette[i as usize] }).collect();
        for (to, &c) in self.rgba.iter_mut().zip(&self.color) {
            if c != 0 {
                *to = c;
            }
        }
    }

    /// Where tile `id` starts in the sheet
    fn at(&self, id: i32) -> (i32, i32) {
        let (local, per_row) = (id - self.first + self.offset, (self.width / TILE).max(1));
        (local % per_row * TILE, local / per_row * TILE)
    }

    fn has(&self, id: i32) -> bool {
        id >= self.first && id < self.first + self.count
    }

    fn paint(&mut self, id: i32, pixels: &[u8], palette: &[u32]) {
        let (x, y) = self.at(id);
        for (i, &c) in pixels.iter().enumerate() {
            let at = ((y + i as i32 / TILE) * self.width + x + i as i32 % TILE) as usize;
            if at < self.index.len() {
                self.index[at] = c;
                self.rgba[at] = if c == 0 { 0 } else { palette[c as usize] };
                if let Some(t) = self.color.get_mut(at) {
                    *t = 0;
                }
            }
        }
    }
}

pub struct View {
    pub w: usize,
    pub h: usize,
    /// RGBA, `r | g << 8 | b << 16 | a << 24`
    pub frame: Vec<u32>,
    tiles: Vec<TileImage>,
    /// the main tile set's palette, which the C++ also gives the 8-bit sprites
    pub palette: Vec<u32>,
    camera: (f32, f32),
    /// `_ambientLight.W` of the viewport, from [`crate::camera::Camera::ambient`]
    pub ambient: f32,
    lighting: crate::lighting::Lighting,
    lights: Vec<jazz2_core::actors::LightEmitter>,
    /// The profile's fur colour and `PlayerColorMode` (0 online only, 1 the first local player, 2 all of them)
    pub player_colors: (u32, u8),
    /// While set, the cells (the HUD's elements) draw through this palette (`DrawElementWithPalette()`)
    pub recolor: Option<std::rc::Rc<Vec<u32>>>,
    /// The recoloured palettes made so far, by fur colour and scheme (`AcquirePaletteOffset()`)
    fur_palettes: std::collections::HashMap<(u32, usize), std::rc::Rc<Vec<u32>>>,
    /// The warped background of a sky layer (by its index and the tile map's `layer_picture_changes`), drawn
    /// once from its tiles as the C++ `TexturedBackgroundPass` does, or from the picture a script gave it
    sky: Option<(usize, u32, crate::sky::Sky)>,
    /// JJ2+'s fade levels of the cylinder's rows, for the view height they were made for
    cylinder_fade: Vec<i16>,
    /// JJ2+'s tunnel table for the view size it was made for (width, height, angles, depths with the fade levels)
    tunnel: (i32, i32, Vec<i32>, Vec<i32>),
    /// Extended: the JJ1 game's sprites (JJ1 ammo bullets, and Jazz with `jj1_character`), when there is a
    /// JJ1 folder
    pub jj1: Option<std::rc::Rc<crate::jj1look::Jj1Look>>,
    pub jj1_character: bool,
    /// JJ2+'s stars over the warp horizon (x, y, speed x, speed y, brightness) and the view size they were made for
    warp_stars: (i32, i32, Vec<[i32; 5]>),
}

impl View {
    pub fn new(lvl: &Level, w: usize, h: usize) -> Result<Self, String> {
        let main = lvl.tile_map.tile_sets.first().and_then(|p| p.data.as_ref());
        let palette = main.map_or_else(|| jazz2_core::content::sprite_palette::SPRITE_PALETTE.to_vec(), |t| t.palette.clone());
        // (the pictures are read, and painted over, when the level is first drawn)
        Ok(View {
            w,
            h,
            frame: vec![0xff00_0000; w * h],
            tiles: Vec::new(),
            palette: with_gem_palettes(&palette),
            camera: (0.0, 0.0),
            ambient: lvl.default_ambient_light,
            lighting: Default::default(),
            lights: Vec::new(),
            player_colors: (0, 0),
            recolor: None,
            fur_palettes: Default::default(),
            sky: None,
            cylinder_fade: Vec::new(),
            tunnel: (0, 0, Vec::new(), Vec::new()),
            warp_stars: (0, 0, Vec::new()),
            jj1: None,
            jj1_character: false,
        })
    }

    /// An empty view to draw into off screen
    pub fn scratch(w: usize, h: usize, palette: Vec<u32>) -> Self {
        View {
            w,
            h,
            frame: vec![0; w * h],
            tiles: Vec::new(),
            palette: if palette.len() == 256 { with_gem_palettes(&palette) } else { palette },
            camera: (0.0, 0.0),
            ambient: 1.0,
            lighting: Default::default(),
            lights: Vec::new(),
            player_colors: (0, 0),
            recolor: None,
            fur_palettes: Default::default(),
            sky: None,
            cylinder_fade: Vec::new(),
            tunnel: (0, 0, Vec::new(), Vec::new()),
            warp_stars: (0, 0, Vec::new()),
            jj1: None,
            jj1_character: false,
        }
    }

    /// The camera's middle, from [`crate::camera::Camera`]
    pub fn set_camera(&mut self, c: jazz2_core::actors::Vec2) {
        self.camera = (c.x, c.y);
    }

    /// The camera's middle (the audio listener)
    pub fn camera(&self) -> jazz2_core::actors::Vec2 {
        jazz2_core::actors::Vec2 {
            x: self.camera.0,
            y: self.camera.1,
        }
    }

    /// The tile sets added and the tiles painted since the last time
    fn update_tiles(&mut self, lvl: &mut Level) {
        let mut first = 0;
        for (i, part) in lvl.tile_map.tile_sets.iter().enumerate() {
            if i >= self.tiles.len() {
                let empty = TileImage { first, offset: 0, count: 0, width: TILE, index: Vec::new(), color: Vec::new(), rgba: Vec::new() };
                let mut t = TileImage::read(part, first).unwrap_or(empty);
                t.color(&self.palette);
                for (&id, px) in &lvl.tile_map.painted {
                    if t.has(id) {
                        t.paint(id, px, &self.palette);
                    }
                }
                self.tiles.push(t);
            }
            first += part.count as i32;
        }
        for id in std::mem::take(&mut lvl.tile_map.repainted) {
            if let (Some(t), Some(px)) = (self.tiles.iter_mut().find(|t| t.has(id)), lvl.tile_map.painted.get(&id)) {
                t.paint(id, px, &self.palette);
            }
        }
    }

    pub fn draw(&mut self, lvl: &mut Level) {
        if let Some(p) = lvl.palette_applied.take() {
            // (colour 0 stays transparent)
            let mut base: Vec<u32> = p
                .iter()
                .zip(&self.palette)
                .map(|(c, old)| u32::from_le_bytes([c[0], c[1], c[2], 0]) | (old & 0xff00_0000))
                .collect();
            unique_glow(&mut base, &lvl.glow_entries);
            self.palette = with_gem_palettes(&base);
            self.fur_palettes.clear();
            self.tiles.iter_mut().for_each(|t| t.color(&self.palette));
        }
        self.update_tiles(lvl);
        self.frame.fill(0xff00_0000);
        let (cx, cy) = (
            self.camera.0 - self.w as f32 / 2.0,
            self.camera.1 - self.h as f32 / 2.0,
        );
        let sprite_size = lvl
            .tile_map
            .layers
            .get(lvl.tile_map.sprite_layer.max(0) as usize)
            .map(|l| (l.width, l.height))
            .unwrap_or((1, 1));
        // the layers from the back (lowest depth) to the front, the actors at the main plane
        let mut order: Vec<usize> = (0..lvl.tile_map.layers.len()).collect();
        order.sort_by_key(|&i| lvl.tile_map.layers[i].description.depth);
        // what the scripts drew, by the depth it is drawn at (`GetScriptDrawDepth()`)
        let mut drawn: Vec<(u16, Draw)> = std::mem::take(&mut lvl.script_draws).into_iter().map(|d| (script_depth(lvl, d.layer as i32), d)).collect();
        drawn.sort_by_key(|d| d.0);
        let mut next = 0;
        let mut actors_drawn = false;
        for i in order {
            let depth = lvl.tile_map.layers[i].description.depth;
            if !actors_drawn && depth > MAIN_PLANE_Z {
                self.draw_scripted(lvl, &drawn, &mut next, MAIN_PLANE_Z, cx, cy, sprite_size);
                self.draw_actors(lvl, cx, cy, false);
                self.draw_scripted(lvl, &drawn, &mut next, SPRITE_PLANE_Z, cx, cy, sprite_size);
                self.draw_actors(lvl, cx, cy, true);
                actors_drawn = true;
            }
            self.draw_scripted(lvl, &drawn, &mut next, depth.saturating_sub(1), cx, cy, sprite_size);
            if actors_drawn && HIDE_FRONT.load(std::sync::atomic::Ordering::Relaxed) {
                continue;
            }
            self.draw_layer(lvl, i, cx, cy, sprite_size);
            self.draw_layer_hook(lvl, i, cx, cy, sprite_size);
        }
        if !actors_drawn {
            self.draw_scripted(lvl, &drawn, &mut next, MAIN_PLANE_Z, cx, cy, sprite_size);
            self.draw_actors(lvl, cx, cy, false);
            self.draw_scripted(lvl, &drawn, &mut next, SPRITE_PLANE_Z, cx, cy, sprite_size);
            self.draw_actors(lvl, cx, cy, true);
        }
        self.draw_scripted(lvl, &drawn, &mut next, u16::MAX, cx, cy, sprite_size);
        // (a paused game draws them again)
        lvl.script_draws = drawn.into_iter().map(|d| d.1).collect();
        self.draw_debris(lvl, cx, cy);
        // the lights and the water over the scene, before the HUD (`CombineRenderer`)
        lvl.collect_lights(&mut self.lights);
        let [r, g, b] = lvl.ambient_color;
        let (ambient, lit_above_water) = lvl.combine_ambient([r, g, b, self.ambient]);
        // Extended: JJ1's glow in the dark, the listed entries' colours now (near black glows not)
        let glow: Vec<u32> = lvl
            .glow_entries
            .iter()
            .filter_map(|&e| self.palette.get(e as usize))
            .map(|c| c & 0x00ff_ffff)
            .filter(|c| (c & 0xff) + (c >> 8 & 0xff) + (c >> 16 & 0xff) >= 24)
            .collect();
        let c = crate::lighting::Combine {
            camera: self.camera,
            lights: &self.lights,
            ambient,
            // no water drawn when jjWaterLayer names no layer (JJ2+ 6.6d, MLLE's 99)
            water_level: if (1..=8).contains(&lvl.water_layer) { lvl.water_level } else { f32::MAX },
            elapsed_frames: lvl.elapsed_frames,
            blur: crate::lighting::blur_effects(),
            water_colors: (lvl.water_color_top, lvl.water_color_bottom),
            lit_above_water,
            glow: &glow,
        };
        self.lighting.apply(&mut self.frame, self.w, self.h, &c);
    }

    /// Where a layer is: the layer's position at the view's top left corner less `HARDCODED_OFFSET`
    fn layer_position(&self, lvl: &Level, index: usize, cx: f32, cy: f32, _sprite_size: (i32, i32)) -> (f32, f32) {
        lvl.tile_map.layer_position(index, cx, cy, (self.w as f32, self.h as f32))
    }

    /// `TileMap::DrawLayer()`'s tile walk, one tile at a time
    fn draw_layer(&mut self, lvl: &Level, index: usize, cx: f32, cy: f32, sprite_size: (i32, i32)) {
        let layer: &TileMapLayer = &lvl.tile_map.layers[index];
        if !layer.visible || layer.excluded || layer.width <= 0 || layer.height <= 0 {
            return;
        }
        let d = &layer.description;
        // (a picture of its own is drawn whatever the size of the layer)
        // a style a script chose other than the warp and the tunnel
        let t = layer.texture;
        // (and the tunnel, if a script chose it or changed it: a level's own is left to the sky as it was)
        let script_tunnel = t.surface != 0
            && t.style == LayerTexture::TUNNEL
            && (t.surface >= 2 || d.renderer_type != SKY + 1 || t.option || t.param.0 != 0.5 || t.param.1 != 0.5);
        // (and the warp horizon, the same, or with other fade settings than the level's)
        let script_warp = t.surface != 0
            && t.style == LayerTexture::WARP_HORIZON
            && (t.surface >= 2
                || d.renderer_type != SKY
                || t.param.0 != 0.5
                || t.param.1 != 0.5
                || t.fade == 0
                || t.rgb != [d.color[0], d.color[1], d.color[2]]
                || t.option != (d.color[3] > 0));
        let script_textured = t.surface != 0 && (t.style >= 2 || script_tunnel || script_warp);
        if script_textured {
            let (xt, yt) = self.layer_position(lvl, index, cx, cy, sprite_size);
            let (lx, ly) = (xt + HARDCODED_OFFSET, yt + HARDCODED_OFFSET);
            // (an inner surface whose layer is out of sight is not drawn)
            let Some(v) = TexView::of(layer, (self.w as i32, self.h as i32), lx, ly) else { return };
            // the picture's position (0x10228710): the layer's on the full screen surfaces; on the inner ones the
            // camera's times the inner speeds, plus the inner auto speeds a tick (and on the full screen ones the auto
            // speeds a tick, which the layer's position leaves out)
            let pos = if t.surface >= 3 {
                (cx * t.inner_speed.0 + t.inner_auto_speed.0 * t.ticks as f32, cy * t.inner_speed.1 + t.inner_auto_speed.1 * t.ticks as f32)
            } else {
                (lx + d.auto_speed_x * t.ticks as f32, ly + d.auto_speed_y * t.ticks as f32)
            };
            match t.style {
                LayerTexture::WAVE => self.draw_wave(lvl, index, v, pos),
                LayerTexture::CYLINDER => self.draw_cylinder(lvl, index, v, pos),
                LayerTexture::MENU => self.draw_menu(lvl, index, v),
                LayerTexture::TILE_MENU => self.draw_tile_menu(lvl, index, v),
                LayerTexture::REFLECTION => self.draw_reflection(lvl, index, v, pos),
                _ if script_warp => self.draw_warp_horizon(lvl, index, v, pos, (cx, cy)),
                _ if script_tunnel => self.draw_tunnel(lvl, index, v, pos),
                _ => {}
            }
            return;
        }
        let custom = lvl.tile_map.layer_pictures.contains_key(&index);
        if !script_textured && (d.renderer_type == SKY || d.renderer_type == SKY + 1) && ((layer.width == 8 && layer.height == 8) || custom) {
            self.draw_sky(lvl, index, cx, cy);
            return;
        }
        // (a sky layer's colour is that of its horizon)
        let opacity = if d.renderer_type == 0 { d.color[3] as u32 } else { 255 };
        let (vw, vh) = (self.w as f32, self.h as f32);
        let (xt, yt) = lvl.tile_map.layer_position_at(index, cx, cy, (vw, vh), false);
        let (mut x1, mut y1) = (cx - HARDCODED_OFFSET, cy - HARDCODED_OFFSET);
        let first = |t: f32, count: i32| -> (i32, i32) {
            if t > 0.0 {
                let abs = (t / TILE as f32).floor() as i32;
                (abs, abs % count)
            } else {
                let abs = (t / TILE as f32).ceil() as i32;
                (abs, (abs % count).rem_euclid(count))
            }
        };
        let (abs_x, mut tile_x) = first(xt, layer.width);
        let (abs_y, mut tile_y) = first(yt, layer.height);
        x1 -= (xt % TILE as f32) - TILE as f32;
        y1 -= (yt % TILE as f32) - TILE as f32;
        let tile_xs = tile_x;
        let x3 = x1 + (TILE * 2) as f32 + vw;
        let y3 = y1 + (TILE * 2) as f32 + vh;
        let mut y2 = y1;
        let mut yo = -1;
        while y2 <= y3 {
            tile_y += 1;
            if tile_y >= layer.height {
                tile_y = 0;
            }
            yo += 1;
            let row_ok = d.repeat_y || (abs_y + yo + 1 >= 0 && abs_y + yo + 1 < layer.height);
            if row_ok {
                tile_x = tile_xs;
                let mut xo = -1;
                let mut x2 = x1;
                while x2 <= x3 {
                    tile_x += 1;
                    if tile_x >= layer.width {
                        tile_x = 0;
                    }
                    xo += 1;
                    if d.repeat_x || (abs_x + xo + 1 >= 0 && abs_x + xo + 1 < layer.width) {
                        let tile = layer.tile(tile_x, tile_y);
                        let id = lvl.tile_map.resolve_tile_id(tile);
                        if id != 0 && tile.alpha != 0 {
                            // to the screen: the walk is in world space
                            let sx = (x2 - cx).floor() as i32;
                            let sy = (y2 - cy).floor() as i32;
                            self.blit_tile(id, sx, sy, tile.flags, (tile.alpha as u32 * opacity / 255) as u8);
                        }
                    }
                    x2 += TILE as f32;
                }
            }
            y2 += TILE as f32;
        }
        let _ = LayerType::Sprite;
    }

    /// `RenderTexturedBackground()`: the layer's 8x8 tiles warped over the whole view, moving at 0.4 and 0.16 of
    /// the camera, with the layer's colour as the horizon's (its alpha turning the stars on)
    fn draw_sky(&mut self, lvl: &Level, index: usize, cx: f32, cy: f32) {
        let d = &lvl.tile_map.layers[index].description;
        let changes = lvl.tile_map.layer_picture_changes;
        let mut sky = match self.sky.take() {
            Some((i, n, sky)) if i == index && n == changes => sky,
            _ => crate::sky::Sky { tex: self.sky_texture(lvl, index), tw: 256, th: 256, horizon: [0.0; 3], circle: false, stars: Vec::new() },
        };
        let (vw, vh) = (self.w as f32, self.h as f32);
        let lo_x = d.offset_x;
        let lo_y = d.offset_y - if d.use_inherent_offset { (vh - 200.0) / 2.0 } else { 0.0 } + 1.0;
        let (x1, y1) = (cx - HARDCODED_OFFSET, cy - HARDCODED_OFFSET);
        let shift = (x1 * 0.4 + lo_x, y1 * 0.16 + lo_y);
        let view = (self.w as i32, self.h as i32);
        sky.horizon = [d.color[0] as f32 / 255.0, d.color[1] as f32 / 255.0, d.color[2] as f32 / 255.0];
        sky.circle = d.renderer_type == SKY + 1;
        if d.color[3] > 0 {
            crate::sky::live_stars(view, (cx + vw / 2.0, cy + vh / 2.0), &mut sky.stars);
        } else {
            sky.stars.clear();
        }
        crate::sky::sky_pass(&sky, view, shift, crate::sky::dithering(), &mut self.frame);
        self.sky = Some((index, changes, sky));
    }

    /// JJ2+ `TEXTURE::WAVE` over the whole view (plus.dll 0x10228370): the layer's picture moved row by row and column
    /// by column along sine waves, in whole pixels, then repeated, placed as the layer's tiles would be (the view's
    /// top left shows the layer's pixel `(xt + 70, yt + 70)`)
    fn draw_wave(&mut self, lvl: &Level, index: usize, v: TexView, pos: (f32, f32)) {
        const SIZE: usize = 256;
        let src = self.sky_texture(lvl, index);
        let t = lvl.tile_map.layers[index].texture;
        let sin = |a: i32| (((a & 1023) as f64 * 6.283185307179586 / 1024.0).sin() * 65536.0) as i32;
        let phase = t.rgb[2] as i8 as i32 * t.ticks;
        let phase_y = if t.option { -phase } else { phase };
        let (len_x, len_y) = (t.rgb[0] as i32, t.rgb[1] as i32);
        let dy: Vec<i32> = (0..SIZE as i32)
            .map(|i| if len_y == 0 { 0 } else { ((sin(i * 1024 / (len_y + 1) + phase_y) >> 1) as f32 * t.param.1) as i32 })
            .collect();
        let mut out = vec![0u32; SIZE * SIZE];
        for row in 0..SIZE as i32 {
            let dx = if len_x == 0 { 0 } else { ((sin(row * 1024 / (len_x + 1) + phase + 256) >> 9) as f32 * t.param.0) as i32 };
            for col in 0..SIZE as i32 {
                let at = ((dy[col as usize] + row * 256) & 0xff00) | ((dx + col) & 0xff);
                out[row as usize * SIZE + col as usize] = src[at as usize];
            }
        }
        // (from the part of the view drawn)
        let (x0, y0) = (pos.0.floor() as i32 + v.ox, pos.1.floor() as i32 + v.oy);
        for y in 0..v.h {
            let row = ((y0 + y) & 255) as usize * SIZE;
            let at = (v.y + y) as usize * self.w + v.x as usize;
            for x in 0..v.w {
                self.frame[at + x as usize] = out[row + ((x0 + x) & 255) as usize];
            }
        }
    }

    /// JJ2+'s fade levels of the rows of a view of this height (the cylinder's and the warp horizon's)
    fn build_row_fade(&mut self, height: i32) {
        // the fade levels (0x10225ee0): darkest at the horizon, none from a little way off
        if self.cylinder_fade.len() != height as usize {
            let mut fade = vec![0i16; height as usize];
            let mut level = 0x4d0i32;
            let (mut i, mut j) = (0i32, height - 1);
            while i <= j {
                let d = ((height >> 1) - i) as i64 * 0x10000 / height as i64;
                level = ((((d * d * 77) >> 26) as i32) + level) / 2;
                let v = (level >> 3).min(63) as i16;
                fade[i as usize] = v;
                fade[j as usize] = v;
                i += 1;
                j -= 1;
            }
            self.cylinder_fade = fade;
        }
    }

    /// JJ2+ `TEXTURE::WARPHORIZON` over the whole view (as `TileMap::DrawWarpHorizonLayer()`, JJ2+ 6.6d in 16-bit
    /// color: plus.dll 0x10226bc0 full screen and 0x10226320 legacy, which draw the same; rows 0x102031f0): each row a
    /// line of the picture, the further from the horizon the nearer, so the narrower; with its stars
    fn draw_warp_horizon(&mut self, lvl: &Level, index: usize, v: TexView, pos: (f32, f32), camera: (f32, f32)) {
        let Some(src) = lvl.tile_map.layer_indices.get(&index) else { return };
        let t = lvl.tile_map.layers[index].texture;
        // (the rows and the fade go by the whole of the view the part drawn is of)
        let (width, height) = (v.vw, v.vh);
        if width <= 0 || height <= 0 {
            return;
        }
        self.build_row_fade(height);
        let colors = self.fade_colors(&t);
        let horizon = -((v.oy as f32 - height as f32 * t.param.1) as i32);
        let middle = width as f32 * t.param.0 - v.ox as f32;
        // (16.16 fixed point, as JJ2+ has the position: a texel a pixel)
        let start_x = (pos.0 * 65536.0).floor() as i64 as i32;
        let start_y = (pos.1 * 65536.0).floor() as i64 as i32;
        for row in 0..v.h {
            let distance = row - horizon;
            let step = 0x3c0000 / (distance.abs() + 8);
            let level = if t.fade != 0 { self.cylinder_fade[((height >> 1) + distance).clamp(0, height - 1) as usize] as usize } else { 63 };
            let level_colors = &colors[level * 128..level * 128 + 128];
            let s = start_x.wrapping_sub((middle * step as f32) as i32);
            let line = (step as u32).wrapping_mul(distance as u32).wrapping_mul(32).wrapping_add(start_y as u32) as i32;
            let src_row = ((line >> 8) & 0xff00) as usize;
            // a texel every 4 pixels, those between mixed from the two (JJ2+ adds a dither, for its 16-bit colors)
            let quad = step * 4;
            let at = (v.y + row) as usize * self.w + v.x as usize;
            let out = &mut self.frame[at..at + v.w as usize];
            for (block, pixels) in out.chunks_mut(32).enumerate() {
                let first = s.wrapping_add((block as i32).wrapping_mul(step).wrapping_mul(32)) >> 16;
                let mut samples = [0u32; 9];
                for (j, sample) in samples.iter_mut().enumerate() {
                    let offset = if j == 0 { 0 } else { (j as i32 * quad + 0x8000) >> 16 };
                    *sample = level_colors[(src[src_row + ((first + offset) & 0xff) as usize] & 0x7f) as usize];
                }
                for (i, px) in pixels.iter_mut().enumerate() {
                    let (a, b) = (samples[i >> 2], samples[(i >> 2) + 1]);
                    let mut c = 0xff00_0000u32;
                    for ch in [0, 8, 16] {
                        let (ca, cb) = ((a >> ch) & 0xff, (b >> ch) & 0xff);
                        let half = (ca + cb) >> 1;
                        let v = match i & 3 {
                            0 => ca,
                            1 => (ca + half) >> 1,
                            2 => half,
                            _ => (half + cb) >> 1,
                        };
                        c |= v << ch;
                    }
                    *px = c;
                }
            }
        }
        // (not on an inner layer)
        if t.option && t.surface != 4 {
            self.draw_warp_stars(v, camera.0, camera.1);
        }
    }

    /// The stars of the warp horizon (0x10227720, made by 0x10229120 for each view size), as
    /// `TileMap::DrawWarpStars()`: an eighth of the view's width of them, in the rows the fade leaves lighter than 56,
    /// the brighter and slower the nearer the middle; JJ2+ takes them from the game's random numbers, here they have
    /// their own (so the game's stay as they are, and the same in C++ and Rust)
    fn draw_warp_stars(&mut self, v: TexView, cx: f32, cy: f32) {
        // (over the view, as JJ2+ has them on every surface; drawn only where the layer is, which JJ2+ does not do on
        // an inner window: it draws them over the whole view)
        let (width, height) = (self.w as i32, self.h as i32);
        if self.warp_stars.0 != width || self.warp_stars.1 != height {
            let (mut top, mut bottom) = (0i32, height - 1);
            let (mut i, mut j) = (0i32, height - 1);
            while i <= j {
                if self.cylinder_fade[i as usize] > 55 {
                    top = i + 1;
                    bottom = j - 1;
                }
                i += 1;
                j -= 1;
            }
            let mut seed = 0x2a5f_3c71u32;
            let mut random = |mask: u32| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed & mask
            };
            let mut stars = Vec::with_capacity((width / 8) as usize);
            for _ in 0..width / 8 {
                let y = top + (random(0x3fff) % (bottom - top + 1).max(1) as u32) as i32;
                let level = self.cylinder_fade[y.clamp(0, height - 1) as usize] as i32;
                let x = (random(0x3fff) % width as u32) as i32;
                // (JJ2+ scales the speed by a setting of its own that is not known: 1.0 here)
                let speed_x = random(0x3f) as i32 * (level + 32);
                let brightness = random(0xff) as i32 * (64 - level) >> 6;
                stars.push([x, y, speed_x, speed_x / 4, brightness]);
            }
            self.warp_stars = (width, height, stars);
        }
        // each moves with the view at its speed, spread over 4 pixels by where it is between them, and adds white
        let camera_x = (cx as f64 * 65536.0).floor() as i64;
        let camera_y = (cy as f64 * 65536.0).floor() as i64;
        let w = self.w;
        for star in self.warp_stars.2.iter_mut() {
            let (move_x, move_y) = (star[2] as i64 * camera_x, star[3] as i64 * camera_y);
            let (frac_x, frac_y) = (((move_x >> 24) & 0xff) as i32, ((move_y >> 24) & 0xff) as i32);
            let (mut px, mut py) = (star[0] + (move_x >> 32) as i32, star[1] + (move_y >> 32) as i32);
            while px < 0 {
                px += width;
                star[0] += width;
            }
            while px >= width {
                px -= width;
                star[0] -= width;
            }
            while py < 0 {
                py += height;
                star[1] += height;
            }
            while py >= height {
                py -= height;
                star[1] -= height;
            }
            if px == width - 1 || py == height - 1 {
                continue;
            }
            let b = star[4];
            let weights = [
                (256 - frac_x) * b * (256 - frac_y) >> 18,
                b * frac_x * (256 - frac_y) >> 18,
                (256 - frac_x) * b * frac_y >> 18,
                b * frac_x * frac_y >> 18,
            ];
            for k in 0..4 {
                let (tx, ty) = (px + (k & 1) as i32, py + (k >> 1) as i32);
                if tx < v.x || ty < v.y || tx >= v.x + v.w || ty >= v.y + v.h {
                    continue;
                }
                let i = ty as usize * w + tx as usize;
                let c = self.frame[i];
                let mut out = 0xff00_0000u32;
                for ch in [0, 8, 16] {
                    out |= (((c >> ch) & 0xff) + weights[k] as u32 * 4).min(255) << ch;
                }
                self.frame[i] = out;
            }
        }
    }

    /// JJ2+ `TEXTURE::MENU` over the whole view (as `TileMap::DrawMenuLayer()`, JJ2+ 6.6d in 16-bit color: plus.dll
    /// 0x101dbee0, rows 0x10202b40; the pictures 0x10225550, recolored by 0x10225db0): JJ2's menu pictures moved into
    /// the palette rows the script chose, the holes of the 32x32 filled with the 16x16 turning backwards, those of the
    /// 128x128 with the 32x32 sliding, and that turned and zoomed about the pivot, all by the frame (jjRenderFrame)
    fn draw_menu(&mut self, lvl: &Level, index: usize, v: TexView) {
        let textures = &lvl.tile_map.menu_textures;
        let (width, height) = (v.w, v.h);
        if textures.len() != 256 + 1024 + 16384 || width <= 0 || height <= 0 {
            return;
        }
        let t = lvl.tile_map.layers[index].texture;
        let recolor = |src: &[u8], base: u8, row: u8| -> Vec<u8> {
            src.iter()
                .map(|&p| {
                    let v = p.wrapping_sub(base);
                    if p == 0 { 0 } else { (if t.option { 15u8.wrapping_sub(v) } else { v }).wrapping_add(row) }
                })
                .collect()
        };
        let texture16 = recolor(&textures[..256], 0xd0, t.rgb[0]);
        let texture32 = recolor(&textures[256..1280], 0xd0, t.rgb[1]);
        let texture128 = recolor(&textures[1280..], 0xe0, t.rgb[2]);
        let sin = |a: i32| (((a & 1023) as f64 * 6.283185307179586 / 1024.0).sin() * 65536.0) as i32;
        let time = t.ticks;
        let mut detail = [0u8; 1024];
        {
            let zoom = (sin(time.wrapping_add(0x100)) >> 4) + 0x3000;
            let s = sin(time.wrapping_mul(-2)) * 16384 / zoom;
            let c = sin(time.wrapping_mul(-2).wrapping_add(0x100)) * 16384 / zoom;
            let mut v = ((c - s) * 8) as u32;
            let mut u = (-(c + s) * 8) as u32;
            let mut i = 0;
            for _ in 0..32 {
                for _ in 0..32 {
                    let mut p = texture32[i];
                    if p == 0 {
                        p = texture16[(((((v as i32) >> 4) as u32 & 0xf000) | u) >> 12 & 0xff) as usize];
                    }
                    detail[i] = p;
                    i += 1;
                    v = v.wrapping_add(s as u32);
                    u = u.wrapping_add(c as u32);
                }
                v = v.wrapping_sub((c + s * 32) as u32);
                u = u.wrapping_add((s - c * 32) as u32);
            }
        }
        let mut picture = vec![0u8; 16384];
        {
            let mut u = (sin(time.wrapping_mul(-2)) >> 10) as u32;
            let mut v = (sin(time.wrapping_add(0x100)) >> 5) as u32;
            let mut i = 0;
            for _ in 0..128 {
                for _ in 0..128 {
                    let p = texture128[i];
                    picture[i] = if p != 0 { p } else { detail[((v & 0x3e0) + (u & 0x1f)) as usize] };
                    i += 1;
                    u = u.wrapping_add(1);
                }
                v = v.wrapping_add(0x20);
            }
        }
        // (on the inner surfaces it turns and zooms at the inner auto speeds, 1.0 being the rate of the others)
        let (turn_rate, zoom_rate) = if t.surface >= 3 {
            ((t.inner_auto_speed.0 * 65536.0) as i32 as u32, (t.inner_auto_speed.1 * 65536.0) as i32 as u32)
        } else {
            (0x10000, 0x10000)
        };
        let angle = (time as u32).wrapping_mul(turn_rate) as i32 >> 17;
        let zoom = (sin((time as u32).wrapping_mul(zoom_rate) as i32 >> 16) >> 5) + 0x3000;
        let step_x = sin(angle + 0x100) * 16384 / zoom;
        let step_y = sin(angle + 0x200) * 16384 / zoom;
        // (the pivot is in the whole of the view the part drawn is of)
        let (pivot_x, pivot_y) = (v.vw as f32 * t.param.0 - v.ox as f32, v.vh as f32 * t.param.1 - v.oy as f32);
        let first_u = (step_y as f32 * pivot_y - step_x as f32 * pivot_x) as i32;
        let first_v = (-(step_y as f32 * pivot_x + step_x as f32 * pivot_y)) as i32;
        let (base_x, base_y) = (v.x, v.y);
        for row in 0..height {
            let mut u = (first_u as u32).wrapping_sub((step_y as u32).wrapping_mul(row as u32));
            let mut v = (step_x as u32).wrapping_mul(row as u32).wrapping_add(first_v as u32);
            let at = (base_y + row) as usize * self.w + base_x as usize;
            let out = &mut self.frame[at..at + width as usize];
            for px in out.iter_mut() {
                // (the 128x128 picture is 256x256 to JJ2+: four of it)
                let p = picture[(((v >> 16) & 0x7f) * 128 + ((u >> 16) & 0x7f)) as usize];
                *px = self.palette.get(p as usize).copied().unwrap_or(0) | 0xff00_0000;
                u = u.wrapping_add(step_x as u32);
                v = v.wrapping_add(step_y as u32);
            }
        }
    }

    /// JJ2+ `TEXTURE::TILEMENU` over the whole view (as `TileMap::DrawTileMenuLayer()`, JJ2+ 6.6d in 16-bit color:
    /// plus.dll 0x101dc850 with fullSize, 0x101dc3a0 without; the tiles 0x102288f0): MENU made of the layer's own
    /// tiles, (0, 0) to (1, 1) as a 64x64 picture with the holes filled by tile (0, 2) turning backwards, the layer's
    /// picture with its holes filled by that, sliding, then turned and zoomed about the pivot, at half size unless
    /// fullSize
    fn draw_tile_menu(&mut self, lvl: &Level, index: usize, v: TexView) {
        let Some(src) = lvl.tile_map.layer_indices.get(&index) else { return };
        let (width, height) = (v.w, v.h);
        if src.len() < 65536 || width <= 0 || height <= 0 {
            return;
        }
        let t = lvl.tile_map.layers[index].texture;
        let sin = |a: i32| (((a & 1023) as f64 * 6.283185307179586 / 1024.0).sin() * 65536.0) as i32;
        let time = t.ticks;
        let mut detail = [0u8; 4096];
        {
            let zoom = (sin(time.wrapping_add(0x100)) >> 4) + 0x3000;
            let s = sin(time.wrapping_mul(-2)) * 16384 / zoom;
            let c = sin(time.wrapping_mul(-2).wrapping_add(0x100)) * 16384 / zoom;
            let mut v = ((c - s) * 16) as u32;
            let mut u = (-(c + s) * 16) as u32;
            let mut i = 0;
            for y in 0..64usize {
                for x in 0..64usize {
                    let mut p = src[y * 256 + x];
                    if p == 0 {
                        let k = (((((v as i32) >> 4) as u32 & 0x1f000) | u) >> 12 & 0x3ff) as usize;
                        p = src[(64 + (k >> 5)) * 256 + (k & 31)];
                    }
                    detail[i] = p;
                    i += 1;
                    v = v.wrapping_add(s as u32);
                    u = u.wrapping_add(c as u32);
                }
                v = v.wrapping_sub((c + s * 64) as u32);
                u = u.wrapping_add((s - c * 64) as u32);
            }
        }
        let mut picture = vec![0u8; 65536];
        {
            let mut u = (sin(time.wrapping_mul(-2)) >> 9) as u32;
            let mut v = (sin(time.wrapping_add(0x100)) >> 4) as u32;
            let mut i = 0;
            for _ in 0..256 {
                for _ in 0..256 {
                    let p = src[i];
                    picture[i] = if p != 0 { p } else { detail[((v & 0xfc0) + (u & 0x3f)) as usize] };
                    i += 1;
                    u = u.wrapping_add(1);
                }
                v = v.wrapping_add(0x40);
            }
        }
        // (on the inner surfaces it turns and zooms at the inner auto speeds, 1.0 being the rate of the others)
        let (turn_rate, zoom_rate) = if t.surface >= 3 {
            ((t.inner_auto_speed.0 * 65536.0) as i32 as u32, (t.inner_auto_speed.1 * 65536.0) as i32 as u32)
        } else {
            (0x10000, 0x10000)
        };
        let angle = (time as u32).wrapping_mul(turn_rate) as i32 >> 17;
        let zoom = (sin((time as u32).wrapping_mul(zoom_rate) as i32 >> 16) >> 5) + 0x3000;
        let step_x = sin(angle + 0x100) * 16384 / zoom;
        let step_y = sin(angle + 0x200) * 16384 / zoom;
        // (the pivot is in the whole of the view the part drawn is of)
        let (pivot_x, pivot_y) = (v.vw as f32 * t.param.0 - v.ox as f32, v.vh as f32 * t.param.1 - v.oy as f32);
        let first_u = (step_y as f32 * pivot_y - step_x as f32 * pivot_x) as i32;
        let first_v = (-(step_y as f32 * pivot_x + step_x as f32 * pivot_y)) as i32;
        let shift = if t.option { 16 } else { 15 };
        let (base_x, base_y) = (v.x, v.y);
        for row in 0..height {
            let mut u = (first_u as u32).wrapping_sub((step_y as u32).wrapping_mul(row as u32));
            let mut v = (step_x as u32).wrapping_mul(row as u32).wrapping_add(first_v as u32);
            let at = (base_y + row) as usize * self.w + base_x as usize;
            let out = &mut self.frame[at..at + width as usize];
            for px in out.iter_mut() {
                let p = picture[(((v >> shift) & 0xff) * 256 + ((u >> shift) & 0xff)) as usize];
                *px = self.palette.get(p as usize).copied().unwrap_or(0) | 0xff00_0000;
                u = u.wrapping_add(step_x as u32);
                v = v.wrapping_add(step_y as u32);
            }
        }
    }

    /// JJ2+'s 64 fade levels of the upper half of the palette, from the layer's fade color (0) to the colors themselves (63)
    fn fade_colors(&self, t: &LayerTexture) -> Vec<u32> {
        // 64 levels of the upper half of the palette, from the fade color to the color itself (0x101dcd00); JJ2+
        // keeps the channels at 247 or below
        let mut colors = vec![0u32; 64 * 128];
        for level in 0..64u32 {
            for i in 0..128usize {
                let c = self.palette.get(128 + i).copied().unwrap_or(0);
                let mut out = 0xff00_0000u32;
                for ch in 0..3 {
                    let v = ((c >> (ch * 8)) & 0xff) * level + t.rgb[ch as usize] as u32 * (63 - level);
                    out |= (if v >= 247 * 63 { 247 } else { v / 63 }) << (ch * 8);
                }
                colors[level as usize * 128 + i] = out;
            }
        }
        colors
    }

    /// JJ2+ `TEXTURE::TUNNEL` over the whole view (as `TileMap::DrawTunnelLayer()`, JJ2+ 6.6d in 16-bit color:
    /// plus.dll 0x10226190, rows 0x10203db0): the picture around a tunnel, turned and moved in by the layer's position
    fn draw_tunnel(&mut self, lvl: &Level, index: usize, v: TexView, pos: (f32, f32)) {
        let Some(src) = lvl.tile_map.layer_indices.get(&index) else { return };
        let t = lvl.tile_map.layers[index].texture;
        // (the table is the size of the whole of the view the part drawn is of: the layer's on an inner layer)
        let (width, height) = (v.vw, v.vh);
        if width <= 0 || height <= 0 {
            return;
        }
        // the table (0x10228de0), twice the view each way with its middle at (width, height): for each pixel the angle
        // (a turn is 65536) and how far in it is (1024 - log2 of the distance squared, times 32, in 1/1024), the lowest
        // 6 bits of that given to the fade level, which darkens the middle. (A view too large for a table, as a large
        // inner layer, has each pixel worked out as it is drawn: the same values)
        let point = |px: i32, py: i32| -> (i32, i32) {
            let angle = if py == 0 {
                if px < 0 { 0xc000 } else { 0x4000 }
            } else {
                ((px as f64).atan2(py as f64) / 6.283185307179586 * 65536.0) as i32
            };
            let d2 = px as i64 * px as i64 + py as i64 * py as i64;
            let distance = if d2 != 0 { d2 as f64 } else { 1.0 };
            let darkness = ((4194304.0 / distance * (height * 2) as f64) as i64 as u32) >> 13;
            let depth = ((1024.0 - distance.log2() * 32.0) * 1024.0) as i32;
            (angle, (depth & !63) | (63 - darkness.min(63) as i32))
        };
        const MAX_TABLE_PIXELS: i64 = 4096 * 4096;
        let use_table = width as i64 * height as i64 * 4 <= MAX_TABLE_PIXELS;
        if use_table && (self.tunnel.0 != width || self.tunnel.1 != height) {
            let n = width as usize * height as usize * 4;
            let (mut angles, mut depths) = (Vec::with_capacity(n), Vec::with_capacity(n));
            for py in (-height + 1..=height).rev() {
                for px in -width..width {
                    let (angle, depth) = point(px, py);
                    angles.push(angle);
                    depths.push(depth);
                }
            }
            self.tunnel = (width, height, angles, depths);
        }
        let colors = self.fade_colors(&t);
        // its middle is at the fade position (from 0 to 1 of the view); the layer's position turns it (4 pixels a
        // texel) and moves it in (a pixel a texel). The part drawn is looked up from where it is in the view
        let fade_x = t.param.0.clamp(0.0, 1.0) as f64;
        let fade_y = t.param.1.clamp(0.0, 1.0) as f64;
        let first_x = -(((fade_x - 1.0) * width as f64) as i32) + v.ox;
        let first_y = -(((fade_y - 1.0) * height as f64) as i32) + v.oy;
        let turn = ((pos.0 * 65536.0).floor() as i64 as i32) >> 10;
        let mv = ((pos.1 * 65536.0).floor() as i64 as i32) >> 8;
        let fade = t.fade != 0;
        for row in 0..v.h {
            // (the fade position keeps it within the table)
            let table_row = (first_y + row).clamp(0, height * 2 - 1);
            let i = table_row as usize * (width as usize * 2);
            let at = (v.y + row) as usize * self.w + v.x as usize;
            for col in 0..v.w {
                let k = (first_x + col).clamp(0, width * 2 - 1);
                let (angle, depth) = if use_table { (self.tunnel.2[i + k as usize], self.tunnel.3[i + k as usize]) } else { point(k - width, height - table_row) };
                let depth = depth as u32;
                let mut u = (angle as u32).wrapping_add(turn as u32);
                if t.option {
                    // the spiral turns it the more the further in (the depth squared)
                    let d = (depth & !63) as u64;
                    u = u.wrapping_add(((d * d) >> 24) as u32);
                }
                let texel = src[((depth.wrapping_add(mv as u32) & 0xff00) | (((u as i32) >> 8) & 0xff) as u32) as usize];
                let level = if fade { depth & 63 } else { 63 };
                // (the colors of the picture are taken from the upper half of the palette)
                self.frame[at + col as usize] = colors[level as usize * 128 + (texel & 0x7f) as usize];
            }
        }
    }

    /// JJ2+ `TEXTURE::CYLINDER` over the whole view (as `TileMap::DrawCylinderLayer()`, JJ2+ 6.6d in 16-bit color:
    /// plus.dll 0x101f1390, rows 0x10203fe0): each row a line across the picture, stretched the more the nearer it is
    /// to the horizon, at a fade level of its own
    fn draw_cylinder(&mut self, lvl: &Level, index: usize, v: TexView, pos: (f32, f32)) {
        let Some(src) = lvl.tile_map.layer_indices.get(&index) else { return };
        let t = lvl.tile_map.layers[index].texture;
        // (the rows and the fade go by the whole of the view the part drawn is of)
        let (width, height) = (v.vw, v.vh);
        if width <= 0 || height <= 0 {
            return;
        }
        self.build_row_fade(height);
        let colors = self.fade_colors(&t);
        let sin = |a: i32| (((a & 1023) as f64 * 6.283185307179586 / 1024.0).sin() * 65536.0) as i32;
        let horizon_y = (v.oy as f32 - height as f32 * t.param.1) as i32;
        let horizon_x = width as f32 * t.param.0 - v.ox as f32;
        // (16.16 fixed point, as JJ2+ has the position)
        let start_x = ((pos.0 * 65536.0).floor() as i64 as i32) >> 6;
        let start_y = ((pos.1 * 65536.0).floor() as i64 as i32) >> 8;
        for row in 0..v.h {
            let angle = (((horizon_y + row) * 512) / height + 256) & 1023;
            let u = (sin(angle) << if t.option { 5 } else { 3 }) + 0x100000;
            let step = (u.unsigned_abs() / width as u32) as i32;
            let mut s = start_x.wrapping_sub((step as f32 * horizon_x) as i32);
            let line = ((((v.oy + row) as u32) << if t.option { 17 } else { 16 }) / height as u32) as i32 + start_y;
            let src_row = (line & 0xff00) as usize;
            let level = if t.fade != 0 { 21 + (2 * self.cylinder_fade[(horizon_y + row + (height >> 1)).clamp(0, height - 1) as usize] as i32) / 3 } else { 63 };
            let level_colors = &colors[level as usize * 128..level as usize * 128 + 128];
            let at = (v.y + row) as usize * self.w + v.x as usize;
            let out = &mut self.frame[at..at + v.w as usize];
            for px in out.iter_mut() {
                // (the colors of the picture are taken from the upper half of the palette)
                *px = level_colors[(src[src_row + ((s >> 12) & 0xff) as usize] & 0x7f) as usize];
                s = s.wrapping_add(step);
            }
        }
    }

    /// JJ2+ `TEXTURE::REFLECTION` over the whole view (as `TileMap::DrawReflectionLayer()`, JJ2+ 6.6d: plus.dll
    /// 0x101f36c0, rows 0x102010f0): below the line at `top`, what is already drawn above it, mirrored, moved by a bump
    /// map of the picture (the further down, the further the picture), tinted and blurred
    fn draw_reflection(&mut self, lvl: &Level, index: usize, v: TexView, pos: (f32, f32)) {
        let Some(src) = lvl.tile_map.layer_indices.get(&index) else { return };
        let t = lvl.tile_map.layers[index].texture;
        let (width, height) = (v.w, v.h);
        let (opacity, distance, distortion, blur, tint) = (t.rgb[0] as u32, t.rgb[1] as i32, t.rgb[2] as i32, t.option, t.fade as usize);
        // (the line is in the whole of the view the part drawn is of, then counted from the part's top; the rows below it
        // reflect what is above it on the screen)
        let line = (v.vh as f32 * t.param.1 + 0.5 - v.oy as f32) as i32;
        if width <= 0 || line >= height {
            return;
        }
        let map = reflection_map(src, distortion);
        // (in true color: JJ2+ works on the 5 and 6 bits of 16-bit color)
        let tint = self.palette.get(tint).copied().unwrap_or(0);
        let tinted = |c: u32| -> u32 {
            let ch = |s: u32| ((((tint >> s) & 0xff) * opacity + ((c >> s) & 0xff) * (255 - opacity)) / 255) << s;
            ch(0) | ch(8) | ch(16) | 0xff00_0000
        };
        let k = distance + 32 + v.oy;
        let horizon_x = (v.vw as f32 * t.param.0) as i32;
        // (16.16 fixed point, as JJ2+ has the position)
        let pos_x = (pos.0 * 65536.0).floor() as i64 as i32;
        let pos_y = (pos.1 * 65536.0).floor() as i64 as i32;
        let w = self.w;
        for r in 0..height - line.max(0) {
            let row = (v.y + line.max(0) + r) as usize;
            let ty = ((r as i64 * ((k as i64) << 19)) / (k + r) as i64) as i32;
            let mut xs = (((horizon_x - horizon_x * k) as i64 * 65536) / (k + r) as i64) as i32;
            let step = (k << 16) / (k + r);
            // (the first rows are moved less)
            let mut shift = 0;
            let mut i = r + 1;
            while i < 16 {
                i *= 2;
                shift += 1;
            }
            let my = (((pos_y.wrapping_add(ty)) >> 16) & 0xff) as usize * 256;
            for x in 0..width {
                let c = if line <= 0 {
                    0xff00_0000
                } else {
                    let (dx, dy) = map[my + (((pos_x.wrapping_add(xs)) >> 16) & 0xff) as usize];
                    let sx = v.x + (x + (dx as i32 >> shift)).clamp(0, width - 1);
                    let up = (r + (dy as i32 >> shift)).clamp(1, line);
                    self.frame[(v.y + line - up) as usize * w + sx as usize]
                };
                self.frame[row * w + (v.x + x) as usize] = tinted(c);
                xs = xs.wrapping_add(step);
            }
            let pw = width as usize;
            if blur && pw > 2 {
                let at = row * w + v.x as usize;
                let out = &mut self.frame[at..at + pw];
                let mut left = (out[0] >> 2) & 0x3f3f3f;
                for x in 1..pw - 1 {
                    let half = (out[x] >> 1) & 0x7f7f7f;
                    out[x] = ((out[x + 1] >> 2) & 0x3f3f3f) + half + left | 0xff00_0000;
                    left = (half >> 1) & 0x7f7f7f;
                }
            }
        }
    }

    /// The 256x256 picture of a sky layer's 8x8 tiles, over black (`TexturedBackgroundPass::OnDraw()`), or the one
    /// a script gave it in the palette of the time, every index opaque (`SetCustomTexture()`)
    fn sky_texture(&self, lvl: &Level, index: usize) -> Vec<u32> {
        if let Some(px) = lvl.tile_map.layer_pictures.get(&index) {
            return px.iter().map(|&c| (self.palette.get(c as usize).copied().unwrap_or(0) & 0x00ff_ffff) | 0xff00_0000).collect();
        }
        let layer: &TileMapLayer = &lvl.tile_map.layers[index];
        let mut px = vec![0xff00_0000u32; 256 * 256];
        // (TEXTURE::FROMTILES: the first 8x8 tiles, as many as the layer has)
        for ty in 0..8.min(layer.height) {
            for tx in 0..8.min(layer.width) {
                let tile = layer.tile(tx, ty);
                let id = lvl.tile_map.resolve_tile_id(tile);
                if id == 0 {
                    continue;
                }
                let Some(img) = self.tiles.iter().find(|t| t.has(id)) else { continue };
                let (sx, sy) = img.at(id);
                for y in 0..TILE {
                    let src_y = if tile.flags & tile_flags::FLIP_Y != 0 { TILE - 1 - y } else { y };
                    for x in 0..TILE {
                        let src_x = if tile.flags & tile_flags::FLIP_X != 0 { TILE - 1 - x } else { x };
                        let Some(&c) = img.rgba.get(((sy + src_y) * img.width + sx + src_x) as usize) else { continue };
                        let a = c >> 24;
                        let mix = |v: u32| (v * a / 255) & 0xff;
                        px[((ty * TILE + y) * 256 + tx * TILE + x) as usize] = mix(c & 0xff) | mix((c >> 8) & 0xff) << 8 | mix((c >> 16) & 0xff) << 16 | 0xff00_0000;
                    }
                }
            }
        }
        px
    }

    fn blit_tile(&mut self, id: i32, sx: i32, sy: i32, flags: u8, alpha: u8) {
        self.blit_tile_part(id, sx, sy, flags, alpha, None);
    }

    /// A tile, or only the 16x16 quarter of it at `part`
    fn blit_tile_part(&mut self, id: i32, sx: i32, sy: i32, flags: u8, alpha: u8, part: Option<(i32, i32)>) {
        let Some(img) = self
            .tiles
            .iter()
            .find(|t| t.has(id))
        else {
            return;
        };
        let (tx0, ty0) = img.at(id);
        let (x0, y0, size) = part.map_or((0, 0, TILE), |(x, y)| (x, y, TILE / 2));
        for y in y0..y0 + size {
            let py = sy + y - y0;
            if py < 0 || py >= self.h as i32 {
                continue;
            }
            let src_y = if flags & tile_flags::FLIP_Y != 0 {
                TILE - 1 - y
            } else {
                y
            };
            for x in x0..x0 + size {
                let px = sx + x - x0;
                if px < 0 || px >= self.w as i32 {
                    continue;
                }
                let src_x = if flags & tile_flags::FLIP_X != 0 {
                    TILE - 1 - x
                } else {
                    x
                };
                let Some(&c) = img
                    .rgba
                    .get(((ty0 + src_y) * img.width + tx0 + src_x) as usize)
                else {
                    continue;
                };
                blend(
                    &mut self.frame[py as usize * self.w + px as usize],
                    c,
                    alpha,
                );
            }
        }
    }

    /// The actors, or the players (`PlayerZ` is in front of the other actors, the scripts' sprites between)
    fn draw_actors(&mut self, lvl: &mut Level, cx: f32, cy: f32, players: bool) {
        let frames = lvl.elapsed_frames;
        for id in lvl.actors.clone() {
            if lvl.players.contains(&id) != players {
                continue;
            }
            let Some(a) = lvl.actor(id) else { continue };
            // Extended: the JJ1 sprites (crate::jj1look) in place of the JJ2 ones
            if let Some(look) = self.jj1.clone() {
                let pos = a.base().pos;
                if let Some(n) = a.jj1_sprite() {
                    look.draw_sprite(&mut self.frame, self.w, self.h, n, pos.x - cx, pos.y - cy);
                    continue;
                }
                if self.jj1_character {
                    let st = a.base().active_animation().map_or(0, |x| x.state);
                    if let Some(p) = a.as_any().downcast_ref::<jazz2_core::actors::player::Player>() {
                        if !p.draw_enabled || p.script_invisible || hide_players() || p.script_draw.as_ref().is_some_and(|d| !d.sprite) {
                            continue;
                        }
                        look.draw_player(&mut self.frame, self.w, self.h, p, st, pos.x - cx, pos.y - cy, frames);
                        continue;
                    }
                }
            }
            if let Some(p) = a
                .as_any()
                .downcast_ref::<jazz2_core::actors::player::Player>()
            {
                if !p.draw_enabled || p.script_invisible || hide_players() {
                    continue;
                }
                // Extended: what a script's onPlayerDraw() left (jjPLAYERDRAW): no sprite, or another one in its place
                if let Some(sd) = &p.script_draw {
                    if !sd.sprite {
                        continue;
                    }
                    if let Some(d) = &sd.custom {
                        let mut d = d.clone();
                        d.x += p.base.pos.x;
                        d.y += p.base.pos.y;
                        self.paint(lvl, &d, -cx, -cy);
                        continue;
                    }
                }
            }
            // a player (or what is left of one) in the profile's colours
            let who = if let Some(p) = a.as_any().downcast_ref::<jazz2_core::actors::player::Player>() {
                Some((p.player_type, p.player_index))
            } else {
                a.as_any()
                    .downcast_ref::<jazz2_core::actors::corpse::PlayerCorpse>()
                    .map(|c| (c.player_type, c.player_index))
            };
            let recolor = who.and_then(|(ty, index)| self.fur_palette(ty, index));
            let shield = a.as_any().downcast_ref::<jazz2_core::actors::player::Player>().filter(|p| p.active_shield != 0).and_then(|p| {
                Some((p.active_shield, p.active_shield_time, p.base.metadata.clone()?))
            });
            let b = a.base();
            let Some(anim) = b.active_animation() else {
                continue;
            };
            let Some(g) = anim.base.clone() else { continue };
            let left = b.state & state::IS_FACING_LEFT != 0;
            let frame = b.renderer.current_frame;
            let hot = b.renderer.hotspot;
            let pos = b.pos;
            // `Player::DrawShield()`: the part behind the player (layer - 4), then the part in front (+ 4)
            if let Some((ty, time, meta)) = &shield {
                self.draw_shield(*ty, *time, meta, frames, (pos.x - cx, pos.y - cy), false);
            }
            self.blit_sprite(
                &g,
                recolor.as_deref().map(|v| v.as_slice()),
                anim.palette_offset,
                frame,
                pos.x - cx,
                pos.y - cy,
                hot,
                left,
            );
            if let Some((ty, time, meta)) = &shield {
                self.draw_shield(*ty, *time, meta, frames, (pos.x - cx, pos.y - cy), true);
            }
        }
    }

    /// `Player::DrawShield()` on the CPU (the `ShieldFire`/`ShieldLightning` shaders as in
    /// SwGeneratedShaders.h): `ty` the `ShieldType`, `time` the shield time left, `pos` on the screen;
    /// `front`: the part drawn over the player, else the part behind
    #[allow(clippy::too_many_arguments)]
    fn draw_shield(&mut self, ty: u8, time: f32, meta: &jazz2_core::content::metadata::Metadata, frames: f32, pos: (f32, f32), front: bool) {
        use jazz2_core::actors::anim::find_animation;
        const FIRE: i32 = 536870929;
        const WATER: i32 = 536870930;
        const LIGHTNING: i32 = 536870931;
        // (`sinApprox()` is `sinf()` on x86-64)
        let sin = f32::sin;
        let state = match ty {
            1 => FIRE,
            2 => WATER,
            3 => LIGHTNING,
            _ => return,
        };
        let Some(i) = find_animation(meta, state) else { return };
        let anim = &meta.animations[i];
        let Some(g) = anim.base.clone() else { return };
        let Some(px) = g.pixels.clone() else { return };
        let alpha = (time * 0.01).min(1.0);
        let scale = (time * 0.016 + 0.6).min(1.0);

        if state == WATER {
            // the animation's frame, scaled, added on (SrcAlpha, One), over the player only
            if !front || anim.frame_count <= 0 {
                return;
            }
            let frame = anim.frame_offset + ((frames * 0.24) as i32 % anim.frame_count);
            let (fw, fh) = g.frame_dimensions;
            let (cols, _) = g.frame_configuration;
            let (sx0, sy0, w, h) = match g.frame_rects.get(frame as usize) {
                Some(r) => (r.x as i32, r.y as i32, r.w as i32, r.h as i32),
                None if g.frame_rects.is_empty() && cols > 0 => ((frame % cols) * fw, (frame / cols) * fh, fw, fh),
                None => return,
            };
            let (dw, dh) = (w as f32 * scale, h as f32 * scale);
            let (x0, y0) = ((pos.0 - dw * 0.5).floor(), (pos.1 - dh * 0.5).floor());
            let stride = g.sheet_size.0 as i32;
            let c = g.channels as usize;
            let a8 = (alpha * 255.0) as u8;
            for py in (y0 as i32).max(0)..((y0 + dh).ceil() as i32).min(self.h as i32) {
                for pxx in (x0 as i32).max(0)..((x0 + dw).ceil() as i32).min(self.w as i32) {
                    let u = (((pxx as f32 + 0.5 - x0) / scale) as i32).clamp(0, w - 1);
                    let v = (((py as f32 + 0.5 - y0) / scale) as i32).clamp(0, h - 1);
                    let k = ((sy0 + v) * stride + sx0 + u) as usize * c;
                    let Some(p) = px.get(k..k + c) else { continue };
                    let Some(color) = sheet_color(&self.palette, &g, p, anim.palette_offset) else { continue };
                    add(&mut self.frame[py as usize * self.w + pxx as usize], color, a8);
                }
            }
            return;
        }

        // the two passes: (texture shifts, colour) of the one behind and of the one in front
        let lightning = state == LIGHTNING;
        let pm = if lightning { 0.001 } else { 0.003 };
        let (x, y) = (pos.0, pos.1);
        let (rect, color) = match (lightning, front) {
            (false, false) => ([frames * -0.008 + x * pm, frames * 0.006 - sin(frames * 0.006), -sin(frames * 0.015), frames * 0.006 + y * pm], [2.0, 2.0, 0.8, 0.9 * alpha]),
            (false, true) => ([frames * 0.006, sin(frames * 0.006) + y * pm, sin(frames * 0.015) + x * pm, frames * -0.006], [2.0, 2.0, 1.0, alpha]),
            (true, false) => ([frames * -0.008 + x * pm, frames * 0.006 - sin(frames * 0.006) + y * pm, -sin(frames * 0.015), frames * 0.006], [2.0, 2.0, 0.8, 0.9 * alpha]),
            (true, true) => ([frames * 0.006 + x * pm, sin(frames * 0.006) + y * pm, sin(frames * 0.015), frames * -0.006], [2.0, 2.0, 1.0, alpha]),
        };
        let size = 70.0 * scale + if lightning { sin(frames * 0.06) * 4.0 } else { 0.0 };
        if size <= 1.0 {
            return;
        }
        let (x0, y0) = ((x - size * 0.5).floor(), (y - size * 0.5).floor());
        let (tw, th) = (g.sheet_size.0 as i32, g.sheet_size.1 as i32);
        let c = g.channels as usize;
        if tw <= 0 || th <= 0 {
            return;
        }
        // the texture's red channel (the palette index), sampled at `uv` repeated
        let tex = |u: f32, v: f32| -> f32 {
            let tx = ((u.rem_euclid(1.0) * tw as f32) as i32).min(tw - 1);
            let ty = ((v.rem_euclid(1.0) * th as f32) as i32).min(th - 1);
            px.get((ty * tw + tx) as usize * c).map_or(0.0, |&b| b as f32 / 255.0)
        };
        let tri = |x: f32, period: f32| ((x / period).rem_euclid(1.0) - 0.5).abs() * 2.0;
        let smooth = |e0: f32, e1: f32, x: f32| {
            let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        // `aastep()`: the edge a pixel wide (dist changes 2/size a pixel)
        let aw = 2.0 / size * std::f32::consts::FRAC_1_SQRT_2;
        let aastep = |th: f32, v: f32| smooth(th - aw, th + aw, v);
        let (s1, s2) = ((rect[0], rect[1]), (rect[2], rect[3]));
        let (scx, scy, dark, a) = (color[0], color[1], color[2], color[3]);
        for py in (y0 as i32).max(0)..((y0 + size).ceil() as i32).min(self.h as i32) {
            for pxx in (x0 as i32).max(0)..((x0 + size).ceil() as i32).min(self.w as i32) {
                let vx = (pxx as f32 + 0.5 - x0) / size * 2.0 - 1.0;
                let vy = (py as f32 + 0.5 - y0) / size * 2.0 - 1.0;
                let dist = (vx * vx + vy * vy).sqrt();
                if dist > 1.0 {
                    continue;
                }
                let vz = (1.0 - vx * vx - vy * vy).max(0.0).sqrt();
                let len = (vx * vx + vy * vy + vz * vz).sqrt().max(1e-6);
                let (nx, nz) = (vx / len, vz / len);
                let b = nz;
                let q = (0.5 - 0.5 * nz.atan2(nx) / std::f32::consts::PI, -vy.clamp(-1.0, 1.0).acos() / std::f32::consts::PI);
                let near = 1.0 - aastep(0.96, dist);
                let (sum, base) = if lightning {
                    let m = tex(s1.0 + q.0 * scx, s1.1 + q.1 * scy);
                    let mn = (1.0 - (tri(s2.1 + 0.5, 2.0) - m).abs() * 8.0).max(0.0);
                    let very = 1.0 - aastep(0.024, (dist - 0.94).abs());
                    (mn.max(very), (0.1, 1.0, 0.0))
                } else {
                    let m1 = tex(s1.0 + q.0 * scx, s1.1 + q.1 * scy);
                    let n1 = (1.0 - (tri(s2.1 + 0.5, 2.0) - m1).abs() * 6.0).max(0.0);
                    let m2 = tex(s2.0 + q.0 * scx, s2.1 + q.1 * scy);
                    let n2 = (1.0 - (tri(s1.0, 1.333) - m2).abs() * 6.0).max(0.0);
                    ((n1 + n2).min(1.0), (1.0, 0.3, 0.0))
                };
                let k = (sum * 2.0 - 1.0).max(0.0);
                let mix = |c: f32| ((c + (1.0 - c) * k) * dark).clamp(0.0, 1.0);
                let out_a = ((sum * b * near * 1.3 + 0.1).min(1.0) * a).clamp(0.0, 1.0);
                let col = (mix(base.0) * 255.0) as u32 | ((mix(base.1) * 255.0) as u32) << 8 | ((mix(base.2) * 255.0) as u32) << 16 | ((out_a * 255.0) as u32) << 24;
                blend(&mut self.frame[py as usize * self.w + pxx as usize], col, 255);
            }
        }
    }

    /// Where the top left corner of a JJ2 layer (1 to 8) is on the screen
    fn layer_origin(&self, lvl: &Level, layer: i32, cx: f32, cy: f32, sprite_size: (i32, i32)) -> (f32, f32) {
        if layer == 8 && !lvl.layer8_speeds {
            return (0.0, 0.0);
        }
        let index = lvl.tile_map.map_jj2_layer(layer);
        if layer == 4 || index < 0 {
            return (-cx, -cy);
        }
        let (x, y) = self.layer_position(lvl, index as usize, cx, cy, sprite_size);
        (-x - HARDCODED_OFFSET, -y - HARDCODED_OFFSET)
    }

    /// The scripts' draws up to a depth, from `next` on
    #[allow(clippy::too_many_arguments)]
    fn draw_scripted(&mut self, lvl: &mut Level, drawn: &[(u16, Draw)], next: &mut usize, depth: u16, cx: f32, cy: f32, sprite_size: (i32, i32)) {
        while let Some((_, d)) = drawn.get(*next).filter(|d| d.0 <= depth) {
            let (ox, oy) = self.layer_origin(lvl, d.layer_xy as i32, cx, cy, sprite_size);
            self.paint(lvl, d, ox, oy);
            *next += 1;
        }
    }

    /// `onDrawLayer1()` to `onDrawLayer8()`: over the layer's tiles, placed on the layer
    fn draw_layer_hook(&mut self, lvl: &mut Level, index: usize, cx: f32, cy: f32, sprite_size: (i32, i32)) {
        if !lvl.has_script || !lvl.tile_map.layers[index].visible || lvl.tile_map.layers[index].excluded {
            return;
        }
        let Some(n) = (1..=8).find(|&n| lvl.tile_map.map_jj2_layer(n) == index as i32) else { return };
        let Some((_, drawn)) = lvl.script_canvas(Hook::Layer(n as u8)) else { return };
        let (ox, oy) = self.layer_origin(lvl, n, cx, cy, sprite_size);
        for d in &drawn {
            self.paint(lvl, d, ox, oy);
        }
    }

    /// Paints what a script drew, its position `(ox, oy)` off
    pub fn paint(&mut self, lvl: &mut Level, d: &Draw, ox: f32, oy: f32) {
        if d.mode == mode::INVISIBLE {
            return;
        }
        let (x, y) = ((d.x + ox).floor(), (d.y + oy).floor());
        let fur = match d.mode {
            mode::PLAYER | mode::TRANSLUCENTPLAYER | mode::MENUPLAYER => {
                let i = d.param as usize;
                let ty = lvl.players.get(i).copied().and_then(|id| lvl.actor(id)).and_then(|a| a.as_any().downcast_ref::<jazz2_core::actors::player::Player>()).map(|p| p.player_type);
                ty.and_then(|ty| self.fur_palette(ty, i))
            }
            _ => None,
        };
        let (w, h) = (self.w as i32, self.h as i32);
        let clip = |lo: f32, hi: f32, end: i32| (lo.max(0.0).min(end as f32) as i32, hi.ceil().max(0.0).min(end as f32) as i32);
        let pal = Palettes { level: &self.palette, player: fur.as_deref().map(|v| v.as_slice()), map: d.map.as_deref().map(|v| v.as_slice()) };
        let mut dice = 0x9e37_79b9u32 ^ (lvl.test_frame as u32).wrapping_mul(0x85eb_ca6b) | 1;
        let mut put = |frame: &mut [u32], px: i32, py: i32, index: u8| {
            let dst = &mut frame[(py * w + px) as usize];
            dice ^= dice << 13;
            dice ^= dice >> 17;
            dice ^= dice << 5;
            *dst = pixel(d.mode, d.param, index, *dst, &pal, (dice >> 8) as u8);
        };
        match &d.shape {
            Shape::Rect { w: rw, h: rh, color } => {
                // (a negative size goes the other way)
                let (l, r) = (x.min(x + *rw as f32), x.max(x + *rw as f32));
                let (t, b) = (y.min(y + *rh as f32), y.max(y + *rh as f32));
                let ((x0, x1), (y0, y1)) = (clip(l, r, w), clip(t, b, h));
                for py in y0..y1 {
                    for px in x0..x1 {
                        put(&mut self.frame, px, py, *color);
                    }
                }
            }
            Shape::Sprite { pic, scale, angle } => {
                let (sx, sy) = *scale;
                if sx == 0.0 || sy == 0.0 || !sx.is_finite() || !sy.is_finite() {
                    return;
                }
                // (a turn the way `jjSin()` and `jjCos()` go)
                let (sin, cos) = if *angle == 0 { (0.0, 1.0) } else { (*angle as f32 * std::f32::consts::TAU / 1024.0).sin_cos() };
                let (hx, hy) = (pic.hot.0 as f32, pic.hot.1 as f32);
                // (a mirrored picture is a pixel further to the right, or down)
                let (x, y) = if *angle == 0 { (x + if sx < 0.0 { 1.0 } else { 0.0 }, y + if sy < 0.0 { 1.0 } else { 0.0 }) } else { (x, y) };
                let corners = [(hx, hy), (hx + pic.w as f32, hy), (hx, hy + pic.h as f32), (hx + pic.w as f32, hy + pic.h as f32)].map(|(u, v)| {
                    let (u, v) = (u * sx, v * sy);
                    (x + u * cos + v * sin, y - u * sin + v * cos)
                });
                let low = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::MAX, f32::min);
                let high = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::MIN, f32::max);
                let ((x0, x1), (y0, y1)) = (clip(low(|c| c.0).floor(), high(|c| c.0), w), clip(low(|c| c.1).floor(), high(|c| c.1), h));
                for py in y0..y1 {
                    for px in x0..x1 {
                        let (dx, dy) = (px as f32 + 0.5 - x, py as f32 + 0.5 - y);
                        let (u, v) = (((dx * cos - dy * sin) / sx - hx).floor() as i32, ((dx * sin + dy * cos) / sy - hy).floor() as i32);
                        if u < 0 || v < 0 || u >= pic.w || v >= pic.h {
                            continue;
                        }
                        let index = pic.px[(v * pic.w + u) as usize];
                        if index != 0 {
                            put(&mut self.frame, px, py, index);
                        }
                    }
                }
            }
            Shape::Vine { pic, length, curvature } => {
                let Picture { w: pw, h: ph, px: data, .. } = pic;
                for v in 0..(*length).clamp(0, 4096) {
                    // the vine bends more the further down it goes (as measured in JJ2+)
                    let bend = ((*curvature >> 6) as i64 * v as i64 * v as i64 / 65536) as i32;
                    let (left, py) = ((x as i32).saturating_add(pic.hot.0).saturating_add(bend), (y as i32).saturating_add(v));
                    if py < 0 || py >= h {
                        continue;
                    }
                    for u in 0..*pw {
                        let index = data[((v % ph) * pw + u) as usize];
                        if index != 0 && (0..w).contains(&(left + u)) {
                            put(&mut self.frame, left + u, py, index);
                        }
                    }
                }
            }
            Shape::Tile { tile, quadrant } => {
                let t = lvl.tile_map.jj2_tile(*tile);
                let id = lvl.tile_map.resolve_tile_id(&t);
                let part = (*quadrant < 4).then_some((*quadrant as i32 % 2 * 16, *quadrant as i32 / 2 * 16));
                self.blit_tile_part(id, x as i32, y as i32, t.flags, 255, part);
            }
        }
    }

    /// `TileMap::DrawDebrisList()`: each piece a turned, scaled quad cut from a tile or a sprite sheet (nearest
    /// sampling). All of it in front of the actors: the actors here have no depth of their own either.
    fn draw_debris(&mut self, lvl: &Level, cx: f32, cy: f32) {
        use jazz2_core::debris::DebrisTexture;
        const MAX_DEBRIS_SIZE: f32 = 128.0;
        let (vw, vh) = (self.w as f32, self.h as f32);
        for d in &lvl.tile_map.debris {
            let (px, py) = (d.pos.0 - cx, d.pos.1 - cy);
            if px < -MAX_DEBRIS_SIZE || py < -MAX_DEBRIS_SIZE || px > vw + MAX_DEBRIS_SIZE || py > vh + MAX_DEBRIS_SIZE {
                continue;
            }
            if d.scale <= 0.0 || d.alpha <= 0.0 || d.size.0 <= 0.0 || d.size.1 <= 0.0 {
                continue;
            }
            let alpha = (d.alpha.min(1.0) * 255.0) as u8;
            let additive = d.flags & jazz2_core::debris::flags::ADDITIVE != 0;
            let (sin, cos) = d.angle.sin_cos();
            let (lx0, ly0) = (d.frame_offset.0 - d.size.0 * 0.5, d.frame_offset.1 - d.size.1 * 0.5);
            // the quad's corners on the screen, for its bounds
            let corner = |u: f32, v: f32| {
                let (lx, ly) = ((lx0 + u) * d.scale, (ly0 + v) * d.scale);
                (px + cos * lx - sin * ly, py + sin * lx + cos * ly)
            };
            let cs = [corner(0.0, 0.0), corner(d.size.0, 0.0), corner(0.0, d.size.1), corner(d.size.0, d.size.1)];
            let x0 = cs.iter().map(|c| c.0).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
            let x1 = cs.iter().map(|c| c.0).fold(f32::MIN, f32::max).ceil().min(vw) as i32;
            let y0 = cs.iter().map(|c| c.1).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
            let y1 = cs.iter().map(|c| c.1).fold(f32::MIN, f32::max).ceil().min(vh) as i32;
            let tile_img = match &d.texture {
                DebrisTexture::Tile(id) => {
                    let Some(img) = self.tiles.iter().position(|t| t.has(*id)) else {
                        continue;
                    };
                    Some(img)
                }
                DebrisTexture::Sprite(..) => None,
            };
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let (ex, ey) = (sx as f32 + 0.5 - px, sy as f32 + 0.5 - py);
                    let (lx, ly) = ((cos * ex + sin * ey) / d.scale, (-sin * ex + cos * ey) / d.scale);
                    let (u, v) = (lx - lx0, ly - ly0);
                    if u < 0.0 || v < 0.0 || u >= d.size.0 || v >= d.size.1 {
                        continue;
                    }
                    let tx = (d.src[0] + u / d.size.0 * d.src[2]).floor() as i32;
                    let ty = (d.src[1] + v / d.size.1 * d.src[3]).floor() as i32;
                    let color = match &d.texture {
                        DebrisTexture::Tile(id) => {
                            let img = &self.tiles[tile_img.unwrap_or(0)];
                            let (tx0, ty0) = img.at(*id);
                            let (tx, ty) = (tx.clamp(0, TILE - 1), ty.clamp(0, TILE - 1));
                            img.rgba.get(((ty0 + ty) * img.width + tx0 + tx) as usize).copied().filter(|c| c >> 24 != 0)
                        }
                        DebrisTexture::Sprite(g, pal) => self.sheet_pixel(g, tx, ty, *pal),
                    };
                    if let Some(c) = color {
                        let dst = &mut self.frame[sy as usize * self.w + sx as usize];
                        if additive {
                            add(dst, c, alpha);
                        } else {
                            blend(dst, c, alpha);
                        }
                    }
                }
            }
        }
    }

    /// `Player::GetEffectiveFurColor()` in a local game, then its palette (`None`: the level's own)
    pub fn fur_palette(&mut self, player_type: u8, player_index: usize) -> Option<std::rc::Rc<Vec<u32>>> {
        let (fur, mode) = self.player_colors;
        let fur = match mode {
            1 if player_index == 0 => fur,
            2 => fur,
            _ => 0,
        };
        if fur == 0 {
            return None;
        }
        let scheme = jazz2_core::content::sprite_palette::fur_scheme_index(player_type);
        let base = &self.palette;
        Some(
            self.fur_palettes
                .entry((fur, scheme))
                .or_insert_with(|| {
                    std::rc::Rc::new(jazz2_core::content::sprite_palette::build_player_color_palette(base, fur, scheme).to_vec())
                })
                .clone(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_sprite(
        &mut self,
        g: &GenericGraphic,
        recolor: Option<&[u32]>,
        palette_offset: u16,
        frame: i32,
        x: f32,
        y: f32,
        hot: (f32, f32),
        flip: bool,
    ) {
        let pal = palette_offset;
        let Some(px) = &g.pixels else { return };
        let (fw, fh) = g.frame_dimensions;
        let (cols, _) = g.frame_configuration;
        if frame < 0 || fw <= 0 || fh <= 0 || cols <= 0 {
            return;
        }
        // where the frame's box lies on the sheet, and where its pixels start inside that box
        let (sx0, sy0, w, h, ox, oy) = if let Some(r) = g.frame_rects.get(frame as usize) {
            (
                r.x as i32,
                r.y as i32,
                r.w as i32,
                r.h as i32,
                r.offset_x as i32,
                r.offset_y as i32,
            )
        } else if g.frame_rects.is_empty() {
            ((frame % cols) * fw, (frame / cols) * fh, fw, fh, 0, 0)
        } else {
            return;
        };
        let stride = g.sheet_size.0 as i32;
        let c = g.channels as usize;
        let (left, top) = ((x - hot.0).floor() as i32, (y - hot.1).floor() as i32);
        let right = (x + hot.0).floor() as i32;
        for ly in 0..h {
            let py = top + oy + ly;
            if py < 0 || py >= self.h as i32 {
                continue;
            }
            for lx in 0..w {
                let fx = ox + lx;
                let pxx = if flip { right - 1 - fx } else { left + fx };
                if pxx < 0 || pxx >= self.w as i32 {
                    continue;
                }
                let i = ((sy0 + ly) * stride + sx0 + lx) as usize * c;
                let Some(p) = px.get(i..i + c) else { continue };
                let Some(color) = sheet_color(recolor.unwrap_or(&self.palette), g, p, pal) else {
                    continue;
                };
                blend(
                    &mut self.frame[py as usize * self.w + pxx as usize],
                    color,
                    255,
                );
            }
        }
    }
}

/// How a cell is coloured: as it is, or as a shadow (black at this alpha, scaled by the pixel's own)
#[derive(Clone, Copy)]
pub enum Tint {
    Normal(u8),
    Shadow(u8),
    /// The font's colouring (`Colorize.shader`): the brightness `(r + g + b) / 2` times `r | g << 8 | b << 16`
    Colorize(u32, u8),
}

/// `Colorize.shader`'s colour: `(r + g + b) * 0.5` times the dye
pub fn colorize(c: u32, t: u32) -> u32 {
    let avg = ((c & 0xff) + ((c >> 8) & 0xff) + ((c >> 16) & 0xff)) as f32 * 0.5 / 255.0;
    let ch = |k: u32| ((avg * ((t >> k) & 0xff) as f32).min(255.0) + 0.5) as u32;
    ch(0) | ch(8) << 8 | ch(16) << 16 | (c & 0xff00_0000)
}

/// A colour's channels times a tint's (`r | g << 8 | b << 16`)
pub fn modulate(c: u32, t: u32) -> u32 {
    let ch = |k: u32| (((c >> k) & 0xff) * ((t >> k) & 0xff) + 127) / 255;
    ch(0) | ch(8) << 8 | ch(16) << 16 | (c & 0xff00_0000)
}

impl View {
    /// One frame of a sheet with its cell's top-left at (x, y) in view pixels, scaled (nearest) by `sx`, `sy`
    /// `draw_cell()` turned by `angle` (radians, clockwise on screen) about the drawn cell's middle, as the C++
    /// `Canvas::DrawTexture()` does for an angle over 0.01
    pub fn draw_cell_rotated(
        &mut self,
        g: &GenericGraphic,
        frame: i32,
        x: f32,
        y: f32,
        sx: f32,
        sy: f32,
        tint: Tint,
        angle: f32,
        pal: u16,
    ) {
        if angle.abs() <= 0.01 {
            return self.draw_cell(g, frame, x, y, sx, sy, tint, pal);
        }
        let Some(px) = &g.pixels else { return };
        let (fw, fh) = g.frame_dimensions;
        let (cols, _) = g.frame_configuration;
        if frame < 0 || fw <= 0 || fh <= 0 || cols <= 0 || sx <= 0.0 || sy <= 0.0 {
            return;
        }
        let (sx0, sy0, w, h, ox, oy) = if let Some(r) = g.frame_rects.get(frame as usize) {
            (
                r.x as i32,
                r.y as i32,
                r.w as i32,
                r.h as i32,
                r.offset_x as i32,
                r.offset_y as i32,
            )
        } else if g.frame_rects.is_empty() {
            ((frame % cols) * fw, (frame / cols) * fh, fw, fh, 0, 0)
        } else {
            return;
        };
        let stride = g.sheet_size.0 as i32;
        let c = g.channels as usize;
        let (left, top) = (x + ox as f32 * sx, y + oy as f32 * sy);
        let (dw, dh) = (w as f32 * sx, h as f32 * sy);
        let (mx, my) = (left + dw * 0.5, top + dh * 0.5);
        let r = (dw * dw + dh * dh).sqrt() * 0.5 + 1.0;
        let (sin, cos) = angle.sin_cos();
        for py in ((my - r).floor() as i32).max(0)..((my + r).ceil() as i32).min(self.h as i32) {
            for pxx in ((mx - r).floor() as i32).max(0)..((mx + r).ceil() as i32).min(self.w as i32)
            {
                // back from the screen into the cell
                let (ex, ey) = (pxx as f32 + 0.5 - mx, py as f32 + 0.5 - my);
                let (u, v) = (
                    cos * ex + sin * ey + dw * 0.5,
                    -sin * ex + cos * ey + dh * 0.5,
                );
                if u < 0.0 || v < 0.0 || u >= dw || v >= dh {
                    continue;
                }
                let (lx, ly) = (((u / sx) as i32).min(w - 1), ((v / sy) as i32).min(h - 1));
                let i = ((sy0 + ly) * stride + sx0 + lx) as usize * c;
                let Some(p) = px.get(i..i + c) else { continue };
                let palette: &[u32] = match &self.recolor { Some(r) => r, None => &self.palette };
                let Some(color) = sheet_color(palette, g, p, pal) else {
                    continue;
                };
                let dst = &mut self.frame[py as usize * self.w + pxx as usize];
                match tint {
                    Tint::Normal(alpha) => blend(dst, color, alpha),
                    Tint::Shadow(alpha) => blend(dst, color & 0xff00_0000, alpha),
                    Tint::Colorize(t, alpha) => blend(dst, colorize(color, t), alpha),
                }
            }
        }
    }

    pub fn draw_cell(
        &mut self,
        g: &GenericGraphic,
        frame: i32,
        x: f32,
        y: f32,
        sx: f32,
        sy: f32,
        tint: Tint,
        pal: u16,
    ) {
        let Some(px) = &g.pixels else { return };
        let (fw, fh) = g.frame_dimensions;
        let (cols, _) = g.frame_configuration;
        if frame < 0 || fw <= 0 || fh <= 0 || cols <= 0 || sx <= 0.0 || sy <= 0.0 {
            return;
        }
        let (sx0, sy0, w, h, ox, oy) = if let Some(r) = g.frame_rects.get(frame as usize) {
            (
                r.x as i32,
                r.y as i32,
                r.w as i32,
                r.h as i32,
                r.offset_x as i32,
                r.offset_y as i32,
            )
        } else if g.frame_rects.is_empty() {
            ((frame % cols) * fw, (frame / cols) * fh, fw, fh, 0, 0)
        } else {
            return;
        };
        let stride = g.sheet_size.0 as i32;
        let c = g.channels as usize;
        let left = (x + ox as f32 * sx).round() as i32;
        let top = (y + oy as f32 * sy).round() as i32;
        let (dw, dh) = (
            ((w as f32) * sx).round() as i32,
            ((h as f32) * sy).round() as i32,
        );
        for dy in 0..dh {
            let py = top + dy;
            if py < 0 || py >= self.h as i32 {
                continue;
            }
            let ly = ((dy as f32 + 0.5) / sy) as i32;
            for dx in 0..dw {
                let pxx = left + dx;
                if pxx < 0 || pxx >= self.w as i32 {
                    continue;
                }
                let lx = ((dx as f32 + 0.5) / sx) as i32;
                let i = ((sy0 + ly.min(h - 1)) * stride + sx0 + lx.min(w - 1)) as usize * c;
                let Some(p) = px.get(i..i + c) else { continue };
                let palette: &[u32] = match &self.recolor { Some(r) => r, None => &self.palette };
                let Some(color) = sheet_color(palette, g, p, pal) else {
                    continue;
                };
                let dst = &mut self.frame[py as usize * self.w + pxx as usize];
                match tint {
                    Tint::Normal(alpha) => blend(dst, color, alpha),
                    Tint::Shadow(alpha) => blend(dst, color & 0xff00_0000, alpha),
                    Tint::Colorize(t, alpha) => blend(dst, colorize(color, t), alpha),
                }
            }
        }
    }

    /// A sheet's pixel (sheet coordinates, clamped) as drawn, if it isn't transparent
    pub fn sheet_pixel(&self, g: &GenericGraphic, x: i32, y: i32, pal: u16) -> Option<u32> {
        let px = g.pixels.as_ref()?;
        let (sw, sh) = (g.sheet_size.0 as i32, g.sheet_size.1 as i32);
        if sw <= 0 || sh <= 0 {
            return None;
        }
        let c = g.channels as usize;
        let i = (y.clamp(0, sh - 1) * sw + x.clamp(0, sw - 1)) as usize * c;
        let palette: &[u32] = match &self.recolor { Some(r) => r, None => &self.palette };
        sheet_color(palette, g, px.get(i..i + c)?, pal)
    }

    /// A pixel of colour `c` blended at `alpha`
    pub fn put(&mut self, x: i32, y: i32, c: u32, alpha: u8) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            blend(&mut self.frame[y as usize * self.w + x as usize], c, alpha);
        }
    }
}

/// A sheet pixel's colour (`RequestGraphicsAura()`'s baking): RGBA as stored when true colour, else the palette
/// entry at the first byte with its alpha times the pixel's (none for 1 channel, the 2nd byte for 2, the 4th for
/// more), from `pal` on (the gem rows); index 0 is transparent. (The player recolour rows are not drawn yet.)
fn sheet_color(palette: &[u32], g: &GenericGraphic, p: &[u8], pal: u16) -> Option<u32> {
    let c = p.len();
    let color = if g.true_color && c >= 4 {
        u32::from_le_bytes([p[0], p[1], p[2], p[3]])
    } else {
        let idx = p[0] as usize;
        if idx == 0 {
            return None;
        }
        let alpha = match c {
            1 => 255,
            2 => p[1] as u32,
            _ => p[3] as u32,
        };
        let base = palette.get(idx + pal as usize).copied().unwrap_or(palette[idx]);
        (base & 0x00ff_ffff) | ((((base >> 24) * alpha) / 255) << 24)
    };
    (color >> 24 != 0).then_some(color)
}

/// `SrcAlpha, One`: `src` times its alpha (and `alpha`/255) added onto `dst`
fn add(dst: &mut u32, src: u32, alpha: u8) {
    let a = ((src >> 24) * alpha as u32) / 255;
    if a == 0 {
        return;
    }
    let ch = |k: u32| ((((src >> k) & 0xff) * a / 255) + ((*dst >> k) & 0xff)).min(255);
    *dst = ch(0) | ch(8) << 8 | ch(16) << 16 | 0xff00_0000;
}

/// `dst` over by `src` with its alpha times `alpha`/255
fn blend(dst: &mut u32, src: u32, alpha: u8) {
    let a = ((src >> 24) * alpha as u32) / 255;
    if a == 0 {
        return;
    }
    if a >= 255 {
        *dst = src | 0xff00_0000;
        return;
    }
    let mix = |s: u32, d: u32| (s * a + d * (255 - a)) / 255;
    let (sr, sg, sb) = (src & 0xff, (src >> 8) & 0xff, (src >> 16) & 0xff);
    let (dr, dg, db) = (*dst & 0xff, (*dst >> 8) & 0xff, (*dst >> 16) & 0xff);
    *dst = mix(sr, dr) | mix(sg, dg) << 8 | mix(sb, db) << 16 | 0xff00_0000;
}

/// `TileMap::GetScriptDrawDepth()`: in front of a JJ2 layer
fn script_depth(lvl: &Level, layer: i32) -> u16 {
    lvl.tile_map.script_draw_depth(layer)
}

/// A reflection's bump map of its picture (JJ2+ 6.6d 0x10228c30, scaled by 0x10228800): per texel the differences of
/// the texels `k` to each side, `k` the smaller the rougher the picture, times `distortion / 32`
fn reflection_map(src: &[u8], distortion: i32) -> Vec<(i8, i8)> {
    let at = |x: i32, y: i32| src[((y & 255) * 256 + (x & 255)) as usize] as i32;
    let mut rough = 0i64;
    for y in 0..256 {
        for x in 0..256 {
            rough += (at(x, y) - at(x + 1, y)).abs() as i64 + (at(x, y) != at(x, y + 1)) as i64;
        }
    }
    let k = if rough == 0 { 0 } else { (0x80000 / rough).clamp(1, 64) as i32 };
    let clamp = |v: i32| v.clamp(-127, 127);
    let mut map = Vec::with_capacity(256 * 256);
    for y in 0..256 {
        for x in 0..256 {
            let dx = clamp(at(x + k, y) - at(x - k, y));
            let dy = clamp(at(x, y + k) - at(x, y - k));
            map.push((clamp(dx * distortion / 32) as i8, clamp(dy * distortion / 32) as i8));
        }
    }
    map
}

/// Extended: the glow entries' colours made unique in the palette (the
/// blue channel moved by one step until no other entry has the colour), so
/// the lighting's glow test (`Combine::glow`) finds their pixels only
fn unique_glow(pal: &mut [u32], glow: &[u8]) {
    for &g in glow {
        let g = g as usize;
        if g >= pal.len() {
            continue;
        }
        let taken = |pal: &[u32], c: u32| pal.iter().enumerate().any(|(i, &o)| i != g && !glow.contains(&(i as u8)) && o & 0x00ff_ffff == c);
        let c0 = pal[g] & 0x00ff_ffff;
        let mut c = c0;
        for step in 1..64u32 {
            if !taken(pal, c) {
                break;
            }
            let b = (c0 >> 16) & 0xff;
            let nb = if b >= step { b - step } else { b + step };
            c = (c0 & 0x0000_ffff) | (nb.min(255) << 16);
        }
        pal[g] = (pal[g] & 0xff00_0000) | c;
    }
}

