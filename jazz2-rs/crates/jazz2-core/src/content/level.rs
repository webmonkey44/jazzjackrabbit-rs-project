//! Levels in Resurrection's own format (`Cache/Episodes/<episode>/<level>.j2l`, written by its importer):
//! `ContentResolver::TryLoadLevel()`, `TileMap::ReadAnimatedTiles()` / `ReadLayerConfiguration()` /
//! `SetTileEventFlags()` and `EventMap::ReadEvents()`.

use super::stream::{ReadError, Reader, Result};
use crate::event_type::EventType;

/// `0x2095A59FF0BFBBEF`, then `ContentFileType::Level`
pub const LEVEL_SIGNATURE: u64 = 0x2095_A59F_F0BF_BBEF;
pub const CONTENT_FILE_TYPE_LEVEL: u8 = 1;
pub const TILE_SIZE: i32 = 32;
/// `ILevelHandler::MainPlaneZ`
pub const MAIN_PLANE_Z: i32 = 500;

pub mod level_flags {
    pub const HAS_PIT: u16 = 0x01;
    pub const HAS_PIT_INSTANT_DEATH: u16 = 0x02;
    pub const USE_LEVEL_PALETTE: u16 = 0x04;
    pub const IS_HIDDEN: u16 = 0x08;
    pub const IS_MULTIPLAYER_LEVEL: u16 = 0x10;
    pub const HAS_LAPS: u16 = 0x20;
    pub const HAS_CAPTURE_THE_FLAG: u16 = 0x40;
    pub const HAS_VERTICAL_SPLITSCREEN: u16 = 0x80;
    pub const HAS_MULTIPLAYER_SPAWN_POINTS: u16 = 0x100;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PitType {
    FallForever,
    InstantDeathPit,
    StandOnPlatform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GameDifficulty {
    Easy,
    #[default]
    Normal,
    Hard,
}

/// `LayerTileFlags`
pub mod tile_flags {
    pub const FLIP_X: u8 = 0x01;
    pub const FLIP_Y: u8 = 0x02;
    pub const ONE_WAY: u8 = 0x10;
    pub const COLLAPSING: u8 = 0x80;
}

/// `TileDestructType`
pub mod destruct_type {
    pub const NONE: u8 = 0x00;
    pub const WEAPON: u8 = 0x01;
    pub const SPEED: u8 = 0x02;
    pub const COLLAPSE: u8 = 0x04;
    pub const SPECIAL: u8 = 0x08;
    pub const TRIGGER: u8 = 0x10;
    pub const IGNORE_SOLID_TILES: u8 = 0x20;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SuspendType {
    #[default]
    None,
    Vine,
    Hook,
    SwingingVine,
}

/// `LayerTile`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct LayerTile {
    pub tile_id: u16,
    pub tile_params: u16,
    pub destruct_animation: i16,
    pub destruct_frame_index: i16,
    pub flags: u8,
    pub alpha: u8,
    pub suspend: SuspendType,
    pub destruct_type: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerType {
    Other,
    Sky,
    Sprite,
}

/// `LayerDescription` (what the game logic needs of it; rendering fields included for completeness)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerDescription {
    pub speed_model_x: u8,
    pub speed_model_y: u8,
    pub offset_x: f32,
    pub offset_y: f32,
    pub speed_x: f32,
    pub speed_y: f32,
    pub auto_speed_x: f32,
    pub auto_speed_y: f32,
    pub repeat_x: bool,
    pub repeat_y: bool,
    pub depth: u16,
    pub use_inherent_offset: bool,
    pub renderer_type: u8,
    /// r, g, b, a as stored (a tinted layer's colour comes from the palette at draw time)
    pub color: [u8; 4],
}

#[derive(Clone, Debug, PartialEq)]
pub struct TileMapLayer {
    pub kind: LayerType,
    /// How a script has it drawn as a JJ2+ texture effect
    pub texture: LayerTexture,
    pub width: i32,
    pub height: i32,
    pub visible: bool,
    /// The script left it out of the drawing order
    pub excluded: bool,
    /// Whether it has tiles in the original level
    pub has_tile_map: bool,
    pub description: LayerDescription,
    pub layout: Vec<LayerTile>,
    /// The part of the offset that is auto scrolling, since a script last set it (Extended: a textured layer's
    /// position leaves it out, as JJ2+ has it)
    pub auto_scrolled: (f32, f32),
}

/// How a layer is drawn as a JJ2+ texture effect (Extended), set from the script's `jjLAYER` each frame; only what
/// is drawn so far
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerTexture {
    /// `SURFACE::Surface`: 0 untextured (tiles), 1 legacy, 2 full screen, 3 inner window, 4 inner layer
    pub surface: u8,
    /// `TEXTURE::Style`
    pub style: u8,
    /// The shared settings block of `jjLAYER` (`wave`, `cylinder`, ...), as JJ2+ keeps it: `fadePositionX/Y`,
    /// `pivotX/Y` or `amplitudeX/Y`
    pub param: (f32, f32),
    /// The fade color, the menu's palette rows, or `wavelengthX/Y` and `waveSpeed`
    pub rgb: [u8; 3],
    /// `stars`, `spiral`, `halfSize`, `lightToDark`, `fullSize`, `blur` or `distortionAngle`
    pub option: bool,
    /// `fade` (not zero) or `tintColor`
    pub fade: u8,
    /// `jjGameTicks` when last given, which moves the waves
    pub ticks: i32,
    /// `xInnerSpeed`/`yInnerSpeed`: how the picture follows the camera on the inner surfaces
    pub inner_speed: (f32, f32),
    /// `xInnerAutoSpeed`/`yInnerAutoSpeed`: pixels a tick it moves by itself on the inner surfaces
    pub inner_auto_speed: (f32, f32),
}

impl LayerTexture {
    /// `TEXTURE::WARPHORIZON`
    pub const WARP_HORIZON: u8 = 0;
    /// `TEXTURE::TUNNEL`
    pub const TUNNEL: u8 = 1;
    /// `TEXTURE::MENU`
    pub const MENU: u8 = 2;
    /// `TEXTURE::TILEMENU`
    pub const TILE_MENU: u8 = 3;
    /// `TEXTURE::WAVE`
    pub const WAVE: u8 = 4;
    /// `TEXTURE::CYLINDER`
    pub const CYLINDER: u8 = 5;
    /// `TEXTURE::REFLECTION`
    pub const REFLECTION: u8 = 6;
}

impl Default for LayerTexture {
    fn default() -> Self {
        LayerTexture { surface: 0, style: 0, param: (0.5, 0.5), rgb: [0; 3], option: false, fade: 192, ticks: 0, inner_speed: (0.0, 0.0), inner_auto_speed: (0.0, 0.0) }
    }
}

impl TileMapLayer {
    pub fn tile(&self, x: i32, y: i32) -> &LayerTile {
        &self.layout[(x + y * self.width) as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedTileFrame {
    pub tile_id: u16,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedTile {
    pub frame_duration: f32,
    pub delay: u16,
    pub delay_jitter: u16,
    pub is_ping_pong: bool,
    pub ping_pong_delay: u16,
    pub tiles: Vec<AnimatedTileFrame>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtraTileSet {
    pub flags: u8,
    pub name: String,
    pub offset: u16,
    pub count: u16,
    /// 256 entries (8-bit set) or 1 (24-bit set: the alternate palette index)
    pub palette_remapping: Option<Vec<u8>>,
}

/// `EventMap::EventTile`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct EventTile {
    /// `ActorState` bits (only `Illuminated` = 0x04 comes from the file)
    pub event_flags: u32,
    pub event: EventType,
    pub is_event_active: bool,
    pub event_params: [u8; 16],
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeneratorInfo {
    pub event_pos: i32,
    pub event: EventType,
    pub event_params: [u8; 16],
    pub delay: u8,
    pub time_left: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpawnPoint {
    pub player_type_mask: u8,
    pub pos: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WarpTarget {
    pub id: u16,
    pub pos: (f32, f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventMap {
    pub width: i32,
    pub height: i32,
    pub pit_type: PitType,
    pub layout: Vec<EventTile>,
    pub generators: Vec<GeneratorInfo>,
    pub spawn_points: Vec<SpawnPoint>,
    /// Extended: the multiplayer start points (`LevelStartMultiplayer`), used only online (see
    /// `level::set_multiplayer_spawns`)
    pub mp_spawn_points: Vec<(f32, f32)>,
    /// the team of each of `mp_spawn_points` (`EventParams[0]`, MpLevelHandler)
    pub mp_spawn_point_teams: Vec<u8>,
    pub warp_targets: Vec<WarpTarget>,
    /// The rollback checkpoint (`CreateCheckpointForRollback()`): `None` until there is one
    pub rollback: Option<EventRollback>,
    /// The events as the JJ2 level has them, for scripts (empty: the level was converted by an older version)
    pub original: Vec<u32>,
}

/// `_eventActiveForRollback` and `_eventLayoutForRollback`: the active bits at the checkpoint, and each tile's
/// value from before `StoreTileEvent()` first changed it after the checkpoint (sorted by index)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventRollback {
    pub active: Vec<bool>,
    pub saved: Vec<(u32, EventTile)>,
    pub original: Vec<u32>,
}

impl EventRollback {
    /// `SaveTileForRollback()`: only a tile's first saved value is its checkpoint value
    pub fn save(&mut self, index: u32, tile: EventTile) {
        if let Err(at) = self.saved.binary_search_by_key(&index, |e| e.0) {
            self.saved.insert(at, (index, tile));
        }
    }
}

impl EventMap {
    /// `CreateCheckpointForRollback()`
    pub fn create_checkpoint_for_rollback(&mut self) {
        let active = self.layout.iter().map(|t| t.is_event_active).collect();
        self.rollback = Some(EventRollback { active, saved: Vec::new(), original: self.original.clone() });
    }

    pub fn tile(&self, x: i32, y: i32) -> &EventTile {
        &self.layout[(x + y * self.width) as usize]
    }

    /// `StoreTileEvent()`
    pub fn store_tile_event(&mut self, x: i32, y: i32, event: EventType, flags: u32, params: Option<&[u8; 16]>) {
        if event == EventType::EMPTY && (x < 0 || y < 0 || x >= self.width || y >= self.height) {
            return;
        }
        let i = (x + y * self.width) as usize;
        let prev = self.layout[i];
        if let Some(r) = &mut self.rollback {
            r.save(i as u32, prev);
        }
        let mut t = EventTile { event_flags: flags, event, is_event_active: prev.event == event && prev.is_event_active, event_params: [0; 16] };
        if let Some(p) = params {
            t.event_params = *p;
        }
        self.layout[i] = t;
        // a consumed event is gone for scripts too, its parameters stay
        if event == EventType::EMPTY {
            if let Some(o) = self.original.get_mut(i) {
                *o &= !0xff;
            }
        }
    }

    /// `SetOriginalEvent()`
    pub fn set_original(&mut self, x: i32, y: i32, value: u32) {
        if x >= 0 && y >= 0 && x < self.width && y < self.height {
            if let Some(o) = self.original.get_mut((x + y * self.width) as usize) {
                *o = value;
            }
        }
    }

    /// The original event of a tile, 0 out of the level
    pub fn original(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return 0;
        }
        self.original.get((x + y * self.width) as usize).copied().unwrap_or(0)
    }

    /// `AddGenerator()`: a generator on a tile
    pub fn add_generator(&mut self, x: i32, y: i32, event: EventType, params: &[u8; 16], delay: u8, initial: bool, flags: u32) {
        let index = self.generators.len() as u32;
        self.generators.push(GeneratorInfo { event_pos: x + y * self.width, event, event_params: *params, delay, time_left: if initial { delay as f32 } else { 0.0 } });
        let mut p = *params;
        p[..4].copy_from_slice(&index.to_le_bytes());
        self.store_tile_event(x, y, EventType::GENERATOR, flags, Some(&p));
    }

    /// `RemoveTargets()`: the warp targets of a tile
    pub fn remove_targets(&mut self, x: i32, y: i32) {
        let pos = ((x * 32 + 16) as f32, (y * 32 + 16) as f32);
        self.warp_targets.retain(|w| w.pos != pos);
    }
}

/// `LevelDescriptor` plus the tile map and event map it builds
#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub flags: u16,
    pub display_name: String,
    pub next_level: String,
    pub secret_level: String,
    pub bonus_level: String,
    pub default_tileset: String,
    pub music_path: String,
    pub ambient_color: u32,
    pub weather: u8,
    pub weather_intensity: u8,
    pub water_level: u16,
    pub caption_tile_id: u16,
    pub pit_type: PitType,
    pub palette: Option<Vec<u32>>,
    pub additional_palettes: Vec<(String, Vec<u32>)>,
    pub extra_tilesets: Vec<ExtraTileSet>,
    /// `(tile, 32x32 palette indices)`
    pub overridden_diffuse: Vec<(u16, Vec<u8>)>,
    /// `(tile, 32x32 mask bytes)`
    pub overridden_masks: Vec<(u16, Vec<u8>)>,
    pub level_texts: Vec<String>,
    /// The weapon section of the MLLE data, for the script (empty: none)
    pub mlle_weapons: Vec<u8>,
    /// What the conversion left out (`None`: converted by an older version)
    pub original: Option<OriginalData>,
    pub animated_tiles_offset: u16,
    pub animated_tiles: Vec<AnimatedTile>,
    pub layers: Vec<TileMapLayer>,
    /// `_sprLayerIndex` (-1: none)
    pub sprite_layer: i32,
    pub events: EventMap,
}

impl Level {
    /// `TileMap::GetSize()`: the sprite layer's size
    pub fn size(&self) -> (i32, i32) {
        match self.layers.get(self.sprite_layer as usize) {
            Some(l) if self.sprite_layer >= 0 => (l.width, l.height),
            _ => (0, 0),
        }
    }

    /// `TileMap::SetTileEventFlags()`
    fn set_tile_event_flags(&mut self, x: i32, y: i32, event: EventType, p: &[u8; 16]) {
        let l = &mut self.layers[self.sprite_layer as usize];
        let tile = &mut l.layout[(x + y * l.width) as usize];
        let first = tile.tile_id.checked_sub(self.animated_tiles_offset).map(|i| self.animated_tiles[i as usize].tiles[0].tile_id);
        tile.set_event_flags(first, event, p);
    }
}

impl LayerTile {
    /// `TileMap::SetTileEventFlags()`; `first` is the first frame of an animated tile
    pub fn set_event_flags(&mut self, first: Option<u16>, event: EventType, p: &[u8; 16]) {
        let (kind, params) = match event {
            EventType::MODIFIER_ONE_WAY => return self.flags |= tile_flags::ONE_WAY,
            EventType::MODIFIER_VINE => return self.suspend = SuspendType::Vine,
            EventType::MODIFIER_HOOK => return self.suspend = SuspendType::Hook,
            EventType::SCENERY_DESTRUCT => (destruct_type::WEAPON, p[0] as u16 | (p[1] as u16) << 8),
            EventType::SCENERY_DESTRUCT_BUTTSTOMP => (destruct_type::SPECIAL, p[0] as u16),
            EventType::TRIGGER_AREA => (destruct_type::TRIGGER, p[0] as u16),
            EventType::SCENERY_DESTRUCT_SPEED => (destruct_type::SPEED, p[0] as u16),
            EventType::SCENERY_COLLAPSE => (destruct_type::COLLAPSE, p[0] as u16),
            _ => return,
        };
        // `SetTileDestructibleEventParams()`
        self.destruct_type = kind;
        self.destruct_animation = self.tile_id as i16;
        if let Some(id) = first {
            self.tile_id = id;
        }
        self.tile_params = params;
        self.destruct_frame_index = 0;
    }

    /// `ResetTileEventFlags()`: without what its event set
    pub fn reset_event_flags(&mut self) {
        self.flags &= !tile_flags::ONE_WAY;
        self.suspend = SuspendType::None;
        self.destruct_type = destruct_type::NONE;
    }
}

fn read_palette(r: &mut Reader) -> Result<Vec<u32>> {
    (0..256).map(|_| r.u32()).collect()
}

fn read_animated_tiles(r: &mut Reader) -> Result<(u16, Vec<AnimatedTile>)> {
    let offset = r.u16()?;
    let count = r.u16()?;
    let mut tiles = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let frame_count = r.u8()?;
        if frame_count == 0 {
            // (skipped, as the C++ does: later indices shift)
            continue;
        }
        let frame_duration = r.u16()? as f32 / 16.0;
        let delay = r.u16()?;
        let delay_jitter = r.u16()?;
        let is_ping_pong = r.u8()? != 0;
        let ping_pong_delay = r.u16()?;
        let mut frames = Vec::with_capacity(frame_count as usize);
        for _ in 0..frame_count {
            let _flag = r.u8()?;
            frames.push(AnimatedTileFrame { tile_id: r.u16()? });
        }
        tiles.push(AnimatedTile { frame_duration, delay, delay_jitter, is_ping_pong, ping_pong_delay, tiles: frames });
    }
    Ok((offset, tiles))
}

fn read_layer(r: &mut Reader) -> Result<TileMapLayer> {
    let kind = match r.u8()? {
        1 => LayerType::Sky,
        2 => LayerType::Sprite,
        _ => LayerType::Other,
    };
    let flags = r.u16()?;
    let width = r.i32()?;
    let height = r.i32()?;
    let visible = flags & 0x08 != 0;
    let description = if kind != LayerType::Sprite {
        let models = r.u8()?;
        let (offset_x, offset_y, speed_x, speed_y, auto_speed_x, auto_speed_y) = (r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?, r.f32()?);
        let depth = r.i16()?;
        let renderer_type = r.u8()?;
        let color = [r.u8()?, r.u8()?, r.u8()?, r.u8()?];
        LayerDescription {
            speed_model_x: models & 0x0F,
            speed_model_y: (models >> 4) & 0x0F,
            offset_x,
            offset_y,
            speed_x,
            speed_y,
            auto_speed_x,
            auto_speed_y,
            repeat_x: flags & 0x01 != 0,
            repeat_y: flags & 0x02 != 0,
            depth: (MAIN_PLANE_Z - depth as i32) as u16,
            use_inherent_offset: flags & 0x04 != 0,
            renderer_type,
            color,
        }
    } else {
        LayerDescription {
            speed_model_x: 0,
            speed_model_y: 0,
            offset_x: 0.0,
            offset_y: 0.0,
            speed_x: 1.0,
            speed_y: 1.0,
            auto_speed_x: 0.0,
            auto_speed_y: 0.0,
            repeat_x: false,
            repeat_y: false,
            depth: (MAIN_PLANE_Z - 50) as u16,
            use_inherent_offset: false,
            renderer_type: 0,
            color: [255, 255, 255, 255],
        }
    };
    if width < 0 || height < 0 || (width as i64 * height as i64) > 64 * 1024 * 1024 {
        return Err(ReadError(format!("layer size {width}x{height}")));
    }
    let n = (width * height) as usize;
    let mut layout = Vec::with_capacity(n);
    for _ in 0..n {
        let tile_flags = r.u8()?;
        let tile_id = r.u16()?;
        let modifier = tile_flags >> 4;
        layout.push(LayerTile {
            tile_id,
            tile_params: 0,
            destruct_animation: -1,
            destruct_frame_index: 0,
            flags: tile_flags & 0x0F,
            alpha: match modifier {
                1 => 192,
                2 => 0,
                _ => 255,
            },
            suspend: SuspendType::None,
            destruct_type: destruct_type::NONE,
        });
    }
    Ok(TileMapLayer { kind, texture: LayerTexture::default(), width, height, visible, excluded: false, has_tile_map: true, description, layout, auto_scrolled: (0.0, 0.0) })
}

/// `EventMap::ReadEvents()`
fn read_events(r: &mut Reader, level: &mut Level, difficulty: GameDifficulty) -> Result<()> {
    let difficulty_bit = match difficulty {
        GameDifficulty::Easy => 4,
        GameDifficulty::Normal => 5,
        GameDifficulty::Hard => 6,
    };
    let (w, h) = (level.events.width, level.events.height);
    for y in 0..h {
        for x in 0..w {
            let event = EventType(r.u16()?);
            let mut flags = r.u8()?;
            let (gen_flags, gen_delay) = if flags & 0x02 != 0 { (r.u8()?, r.u8()?) } else { (0, 0) };
            let mut params = [0u8; 16];
            if flags & 0x01 == 0 {
                flags ^= 0x01;
                params.copy_from_slice(r.bytes(16)?);
            }
            let actor_flags = (flags & 0x04) as u32;
            if flags & 0x02 != 0 {
                if event != EventType::EMPTY && flags & (1 << difficulty_bit) != 0 && flags & 0x80 == 0 {
                    let idx = level.events.generators.len() as u32;
                    level.events.generators.push(GeneratorInfo {
                        event_pos: x + y * w,
                        event,
                        event_params: params,
                        delay: gen_delay,
                        time_left: if gen_flags & 0x01 != 0 { gen_delay as f32 } else { 0.0 },
                    });
                    let mut p = params;
                    p[0..4].copy_from_slice(&idx.to_le_bytes());
                    level.events.store_tile_event(x, y, EventType::GENERATOR, actor_flags, Some(&p));
                }
                continue;
            }
            if flags == 0 || (flags & (1 << difficulty_bit) != 0 && flags & 0x80 == 0) {
                match event {
                    EventType::EMPTY => {}
                    EventType::LEVEL_START => {
                        if params[0] != 0 {
                            level.events.spawn_points.push(SpawnPoint {
                                player_type_mask: params[0],
                                pos: ((x * TILE_SIZE) as f32, (y * TILE_SIZE) as f32 - 8.0),
                            });
                        }
                    }
                    EventType::LEVEL_START_MULTIPLAYER => {
                        level.events.mp_spawn_points.push(((x * TILE_SIZE) as f32, (y * TILE_SIZE) as f32 - 8.0));
                        level.events.mp_spawn_point_teams.push(params[0]);
                    }
                    EventType::MODIFIER_ONE_WAY
                    | EventType::MODIFIER_VINE
                    | EventType::MODIFIER_HOOK
                    | EventType::SCENERY_DESTRUCT
                    | EventType::SCENERY_DESTRUCT_BUTTSTOMP
                    | EventType::TRIGGER_AREA
                    | EventType::SCENERY_DESTRUCT_SPEED
                    | EventType::SCENERY_COLLAPSE
                    | EventType::MODIFIER_H_POLE
                    | EventType::MODIFIER_V_POLE => {
                        level.events.store_tile_event(x, y, event, actor_flags, Some(&params));
                        level.set_tile_event_flags(x, y, event, &params);
                    }
                    EventType::WARP_TARGET => level.events.warp_targets.push(WarpTarget {
                        id: params[0] as u16,
                        pos: ((x * TILE_SIZE + TILE_SIZE / 2) as f32, (y * TILE_SIZE + TILE_SIZE / 2) as f32),
                    }),
                    _ => level.events.store_tile_event(x, y, event, actor_flags, Some(&params)),
                }
            }
        }
    }
    // off-grid events: read and dropped (the C++ does not spawn them either)
    let off_grid = r.var_u32()?;
    for _ in 0..off_grid {
        let _x = r.var_u32()?;
        let _y = r.var_u32()?;
        let _event = r.u16()?;
        let flags = r.u8()?;
        if flags & 0x02 != 0 {
            r.skip(2)?;
        }
        if flags & 0x01 == 0 {
            r.skip(16)?;
        }
    }
    Ok(())
}

/// A level file's flags and display name (`CustomLevelSelectSection::AddLevel()` reads no further)
pub fn read_level_header(file: &[u8]) -> Result<(u16, String)> {
    let mut f = Reader::new(file);
    let signature = f.u64()?;
    let file_type = f.u8()?;
    if signature != LEVEL_SIGNATURE || file_type != CONTENT_FILE_TYPE_LEVEL {
        return Err(ReadError("not a Resurrection level".into()));
    }
    let flags = f.u16()?;
    let packed = f.i32()?;
    let data = f.inflate(packed.max(0) as usize)?;
    let name = Reader::new(&data).string8()?;
    Ok((flags, name))
}

/// A level file's next level (Extended: the episode menu follows the chain to see whether it changed)
pub fn read_level_next(file: &[u8]) -> Result<String> {
    let mut f = Reader::new(file);
    if f.u64()? != LEVEL_SIGNATURE || f.u8()? != CONTENT_FILE_TYPE_LEVEL {
        return Err(ReadError("not a Resurrection level".into()));
    }
    let _flags = f.u16()?;
    let packed = f.i32()?;
    let data = f.inflate(packed.max(0) as usize)?;
    let mut r = Reader::new(&data);
    let _name = r.string8()?;
    r.string8()
}

/// What marks MLLE's weapon section after the compressed data (older versions stop reading before it)
pub const MLLE_WEAPONS: &[u8; 4] = b"MLWP";
/// What marks the [`OriginalData`] after it
pub const ORIGINAL_DATA: &[u8; 4] = b"JJ2X";

/// A layer (1 to 8) as the JJ2 level has it, also the ones without tiles the conversion leaves out
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OriginalLayer {
    pub flags: u32,
    pub used: bool,
    pub width: i32,
    pub real_width: i32,
    pub height: i32,
    /// speed x and y, automatic speed x and y, offset x and y
    pub speeds: [f32; 6],
    pub sprite_mode: u8,
    pub sprite_param: u8,
    /// Index into the layers of the converted level (it gets one when a script needs it)
    pub index: Option<usize>,
    /// Its place in the drawing order
    pub order: i32,
    pub rotation_angle: i32,
    pub rotation_radius: i32,
    /// The name in the MLLE data
    pub name: Vec<u8>,
}

/// How the eight layers rotate while the player is stoned: angle and radius multiplier
pub const LAYER_ROTATION: [(i32, i32); 8] = [(-512, 4), (-256, 3), (0, 0), (0, 0), (0, 2), (256, 2), (512, 1), (768, 1)];

impl OriginalLayer {
    fn read(&mut self, r: &mut Reader) -> Result<()> {
        (self.flags, self.used, self.width, self.real_width, self.height) = (r.u32()?, r.u8()? != 0, r.i32()?, r.i32()?, r.i32()?);
        for f in &mut self.speeds {
            *f = r.f32()?;
        }
        (self.sprite_mode, self.sprite_param) = (r.u8()?, r.u8()?);
        Ok(())
    }
}

/// What the conversion of a JJ2 level leaves out but scripts can ask for (`JJ2OriginalData` in the C++; the
/// events go to [`EventMap::original`])
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OriginalData {
    pub tsf: bool,
    pub lighting_start: u8,
    pub tileset: Vec<u8>,
    pub level_name: String,
    pub width: i32,
    pub height: i32,
    pub events: Vec<u32>,
    pub layers: Vec<OriginalLayer>,
    pub tile_types: Vec<u8>,
}

impl OriginalData {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let mut r = Reader::new(data);
        let version = r.u8()?;
        if !(1..=2).contains(&version) {
            return Err(ReadError("unknown version of the original data".into()));
        }
        let mut o = OriginalData { tsf: r.u8()? & 1 != 0, lighting_start: r.u8()?, ..Default::default() };
        let n = r.u8()? as usize;
        o.tileset = r.bytes(n)?.to_vec();
        let n = r.u8()? as usize;
        o.level_name = String::from_utf8_lossy(r.bytes(n)?).into_owned();
        (o.width, o.height) = (r.u16()? as i32, r.u16()? as i32);
        let events = r.bytes((o.width * o.height) as usize * 4)?;
        o.events = events.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let mut next = 0..;
        for i in 0..r.u8()? as usize {
            let (rotation_angle, rotation_radius) = LAYER_ROTATION.get(i).copied().unwrap_or_default();
            let mut l = OriginalLayer { order: i as i32, rotation_angle, rotation_radius, ..Default::default() };
            l.read(&mut r)?;
            l.index = if l.used && l.width != 0 && l.height != 0 { next.next() } else { None };
            o.layers.push(l);
        }
        let n = r.u16()? as usize;
        o.tile_types = r.bytes(n)?.to_vec();
        if version >= 2 {
            let mut next = 0..;
            let first = o.layers.len();
            for i in 0..r.u8()? as usize {
                if i >= o.layers.len() {
                    o.layers.push(OriginalLayer::default());
                }
                let l = &mut o.layers[i];
                let converted = r.u8()? != 0;
                (l.order, l.rotation_angle, l.rotation_radius) = (r.u8()? as i32, r.i32()?, r.i32()?);
                let n = r.u8()? as usize;
                l.name = r.bytes(n)?.to_vec();
                if i >= first {
                    l.read(&mut r)?;
                }
                l.index = if converted { next.next() } else { None };
            }
        }
        Ok(o)
    }
}

/// `ContentResolver::TryLoadLevel()` on a file's bytes (the tile sets are loaded separately, see `tileset`)
pub fn read_level(file: &[u8], difficulty: GameDifficulty) -> Result<Level> {
    let mut f = Reader::new(file);
    let signature = f.u64()?;
    let file_type = f.u8()?;
    if signature != LEVEL_SIGNATURE || file_type != CONTENT_FILE_TYPE_LEVEL {
        return Err(ReadError("not a Resurrection level".into()));
    }
    let flags = f.u16()?;
    let packed = f.i32()?;
    let data = f.inflate(packed.max(0) as usize)?;
    let (mlle_weapons, original) = read_sections(f.bytes(f.remaining())?);
    let mut original = original.and_then(|d| OriginalData::parse(&d).ok());
    let r = &mut Reader::new(&data);

    let display_name = r.string8()?;
    let next_level = r.string8()?;
    let secret_level = r.string8()?;
    let bonus_level = r.string8()?;
    let default_tileset = r.string8()?;
    let music_path = r.string8()?;
    let ambient_color = r.u32()?;
    let weather = r.u8()?;
    let weather_intensity = r.u8()?;
    let water_level = r.u16()?;
    let caption_tile_id = r.u16()?;
    let pit_type = if flags & level_flags::HAS_PIT != 0 {
        if flags & level_flags::HAS_PIT_INSTANT_DEATH != 0 { PitType::InstantDeathPit } else { PitType::FallForever }
    } else {
        PitType::StandOnPlatform
    };
    let palette = if flags & level_flags::USE_LEVEL_PALETTE != 0 { Some(read_palette(r)?) } else { None };
    let mut additional_palettes = Vec::new();
    for _ in 0..r.u8()? {
        let name = r.string8()?;
        additional_palettes.push((name, read_palette(r)?));
    }
    let mut extra_tilesets = Vec::new();
    for _ in 0..r.u8()? {
        let flags = r.u8()?;
        let name = r.string8()?;
        let offset = r.u16()?;
        let count = r.u16()?;
        let palette_remapping = if flags & 0x01 != 0 {
            Some(if flags & 0x02 != 0 { vec![r.u8()?] } else { r.bytes(256)?.to_vec() })
        } else {
            None
        };
        extra_tilesets.push(ExtraTileSet { flags, name, offset, count, palette_remapping });
    }
    let mut overridden_diffuse = Vec::new();
    for _ in 0..r.var_u32()? {
        let id = r.u16()?;
        overridden_diffuse.push((id, r.bytes(32 * 32)?.to_vec()));
    }
    let mut overridden_masks = Vec::new();
    for _ in 0..r.var_u32()? {
        let id = r.u16()?;
        overridden_masks.push((id, r.bytes(32 * 32)?.to_vec()));
    }
    let mut level_texts = Vec::new();
    for _ in 0..r.u8()? {
        level_texts.push(r.string16()?);
    }
    let (animated_tiles_offset, animated_tiles) = read_animated_tiles(r)?;
    let mut layers = Vec::new();
    let mut sprite_layer = -1;
    for _ in 0..r.u8()? {
        let layer = read_layer(r)?;
        if layer.kind == LayerType::Sprite {
            sprite_layer = layers.len() as i32;
        }
        layers.push(layer);
    }
    let mut level = Level {
        mlle_weapons,
        original: None,
        flags,
        display_name,
        next_level,
        secret_level,
        bonus_level,
        default_tileset,
        music_path,
        ambient_color,
        weather,
        weather_intensity,
        water_level,
        caption_tile_id,
        pit_type,
        palette,
        additional_palettes,
        extra_tilesets,
        overridden_diffuse,
        overridden_masks,
        level_texts,
        animated_tiles_offset,
        animated_tiles,
        layers,
        sprite_layer,
        events: EventMap { width: 0, height: 0, pit_type, layout: Vec::new(), generators: Vec::new(), spawn_points: Vec::new(), mp_spawn_points: Vec::new(), mp_spawn_point_teams: Vec::new(), warp_targets: Vec::new(), rollback: None, original: Vec::new() },
    };
    let (w, h) = level.size();
    level.events.width = w;
    level.events.height = h;
    level.events.layout = vec![EventTile::default(); (w * h) as usize];
    if level.sprite_layer < 0 {
        return Err(ReadError("level has no sprite layer".into()));
    }
    read_events(r, &mut level, difficulty)?;
    if let Some(o) = original.as_mut().filter(|o| (o.width, o.height) == (w, h)) {
        level.events.original = std::mem::take(&mut o.events);
        // an event that is not for this difficulty is not there at all, as in the original game
        for e in &mut level.events.original {
            let there = match *e >> 8 & 3 {
                0 => true,
                1 => difficulty == GameDifficulty::Easy,
                2 => difficulty == GameDifficulty::Hard,
                _ => false,
            };
            if !there {
                *e = 0;
            }
        }
    }
    level.original = original;
    Ok(level)
}

/// The sections after the compressed data: MLLE's weapons and the unpacked original data
pub fn read_sections(data: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut f = Reader::new(data);
    let mut weapons = Vec::new();
    while let (Ok(m), Ok(n)) = (f.bytes(4), f.i32()) {
        if m == MLLE_WEAPONS {
            let Ok(d) = f.bytes(n.max(0) as usize) else { break };
            weapons = d.to_vec();
        } else if m == ORIGINAL_DATA {
            let Ok(size) = f.i32() else { break };
            let packed = f.bytes(n.max(0) as usize).unwrap_or_default();
            let limit = size.clamp(0, 256 * 1024 * 1024) as usize;
            let data = miniz_oxide::inflate::decompress_to_vec_with_limit(packed, limit).ok().filter(|d| d.len() == limit);
            return (weapons, data);
        } else {
            break;
        }
    }
    (weapons, None)
}

#[cfg(test)]
mod tests {
    /// The header of the dev game folder's custom levels, when it's there
    #[test]
    fn level_headers() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/linux-dev/Cache/Episodes/unknown");
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let mut n = 0;
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("j2l") {
                let data = std::fs::read(&p).unwrap();
                let (flags, name) = super::read_level_header(&data).unwrap();
                let level = super::read_level(&data, super::GameDifficulty::Normal).unwrap();
                assert_eq!(name, level.display_name, "{}", p.display());
                let _ = flags;
                n += 1;
            }
        }
        assert!(n > 0);
    }
}
