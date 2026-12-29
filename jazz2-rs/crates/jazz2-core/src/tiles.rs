//! The tile map's collision queries (Jazz2/Tiles/TileMap.cpp): which pixels of the sprite layer are
//! solid, one-way, destructible, a trigger or a vine/hook, as the actors ask it every frame.
//!
//! The destruction side of a box query (`is_box_empty_mut`: weapon, speed, special and collapsing tiles)
//! advances the tile's destruct animation and draws the sound's pitch from the game generator; the
//! sound itself and the debris need no game state in a headless run. A tile a freezer shot hits is
//! left in `frozen_tiles` for the level (`OnTileFrozen()`).
//! `TileSet`'s column-span fast path gives the same answers as the pixel scan, so only the scan is here.

use crate::content::level::{destruct_type, tile_flags, AnimatedTile, LayerDescription, LayerTile, LayerType, Level, PitType, SuspendType, TileMapLayer};
use crate::content::tileset::TileSet;
use crate::random::RandomGenerator;

pub const TILE_SIZE: i32 = 32;

/// `TileCollisionParams`
#[derive(Clone, Copy, Debug, Default)]
pub struct TileCollisionParams {
    /// `TileDestructType` bits
    pub destruct_type: u8,
    pub downwards: bool,
    /// `WeaponType` (0 = Blaster)
    pub used_weapon_type: u8,
    pub weapon_strength: i32,
    pub speed: f32,
    pub tiles_destroyed: i32,
}

/// An axis-aligned box (`AABBf`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

/// One tile set of the map (`TileMap::TileSetPart`) with the flags `TileSet` precomputes
pub struct TileSetPart {
    pub data: Option<TileSet>,
    pub offset: u16,
    pub count: u16,
    mask_empty: Vec<bool>,
    mask_filled: Vec<bool>,
    /// The set's sheet of palette indices, once a script looks at a tile
    sheet: Option<Vec<u8>>,
}

impl TileSetPart {
    pub fn new(data: Option<TileSet>, offset: u16, count: u16) -> Self {
        let (mut mask_empty, mut mask_filled) = (Vec::new(), Vec::new());
        if let Some(t) = &data {
            let max = t.mask.len() / 128;
            for i in 0..t.tile_count as usize {
                let m = if i < max { &t.mask[i * 128..i * 128 + 128] } else { &[][..] };
                mask_empty.push(m.iter().all(|&b| b == 0));
                mask_filled.push(m.iter().all(|&b| b == 0xFF));
            }
        }
        TileSetPart { data, offset, count, mask_empty, mask_filled, sheet: None }
    }
}

/// The state of an animated tile (`TileMap::AnimatedTile`). The C++ value-initialises it: frame 0,
/// nothing left of it, and not going forwards, so the first update takes the "back at frame 0" branch
#[derive(Clone, Debug)]
pub struct AnimatedTileState {
    pub desc: AnimatedTile,
    pub current_tile_idx: usize,
    pub frames_left: f32,
    pub forwards: bool,
}

/// What a Resurrection server tells its clients about the tile map and the level (`MpLevelHandler`'s
/// overrides), queued in call order. The server drains it.
#[derive(Clone, Debug)]
pub enum TileRemote {
    /// `PlayCommonSfx()`
    CommonSfx { key: String, x: i32, y: i32, gain: f32, pitch: f32 },
    /// `OnAdvanceDestructibleTileAnimation()`
    Advance { tx: i32, ty: i32, amount: i32 },
    /// `SetTrigger()`
    Trigger { id: u8, state: bool },
    /// `HandleCreateParticleDebrisOnPerish()` (the `ParticleDebrisEffect` value)
    ParticleDebris { actor: crate::level::ActorId, effect: u8, speed: (f32, f32) },
    /// `HandleCreateSpriteDebris()`
    SpriteDebris { actor: crate::level::ActorId, state: i32, count: i32 },
}

pub struct TileMap {
    pub layers: Vec<TileMapLayer>,
    /// Extended: the Resurrection server's queue (None elsewhere)
    pub remote: Option<Vec<TileRemote>>,
    /// JJ2's menu pictures for `TEXTURE::MENU` (`Menu.Texture.16x16`, `32x32`, `128x128` of `Data.j2d`, one after another)
    pub menu_textures: Vec<u8>,
    /// `_sprLayerIndex` (-1: none)
    pub sprite_layer: i32,
    pub tile_sets: Vec<TileSetPart>,
    /// The pictures (32x32 palette indices) that replace the tile sets' own, by tile
    pub painted: std::collections::HashMap<i32, Vec<u8>>,
    /// The tiles painted since the drawing side last looked
    pub repainted: std::collections::BTreeSet<i32>,
    /// The pictures scripts gave to layers for their texture effects (256x256 palette indices, JJ2+
    /// `jjPIXELMAP::makeTexture()`), by layer, and a count of their changes for the drawing side (`SetCustomTexture()`)
    pub layer_pictures: std::collections::HashMap<usize, Vec<u8>>,
    pub layer_picture_changes: u32,
    /// The pictures (256x256 palette indices) of the layers drawn by a texture effect that works on palette indices
    /// (`TEXTURE::CYLINDER`, `REFLECTION`), made again each frame the script gives its settings (`GetLayerPicture()`)
    pub layer_indices: std::collections::HashMap<usize, Vec<u8>>,
    /// The layers from front to back, and those of the JJ2 numbers 1 to 8 (empty until a script needs them)
    pub layer_order: Vec<usize>,
    pub jj2_layers: [usize; 8],
    pub animated_tiles_offset: i32,
    pub animated_tiles: Vec<AnimatedTileState>,
    pub pit_type: PitType,
    /// `_activeCollapsingTiles`
    pub active_collapsing_tiles: Vec<(i32, i32)>,
    /// `_collapsingTimer`
    pub collapsing_timer: f32,
    /// `OnTileFrozen()` calls not yet handled by the level (tile centres in pixels)
    pub frozen_tiles: Vec<(i32, i32)>,
    /// `_triggerState` (`TriggerCount` = 32 bits)
    pub trigger_state: u32,
    /// `_sprLayerForRollback` and `_triggerStateForRollback` as the resumable state reads them: the sprite
    /// layer's destruct frame indices and the triggers at the checkpoint
    pub checkpoint: Option<(Vec<i16>, u32)>,
    /// `_sprLayerForRollback` as the C++ keeps it: the destructible tiles of the sprite layer, whole, by index
    /// (a server rolls the level back at the round start, `MpLevelHandler::RollbackLevelState()`)
    pub rollback_tiles: Vec<(u32, LayerTile)>,
    /// `_debrisList` (see [`crate::debris`])
    pub debris: Vec<crate::debris::Debris>,
    /// The debris' own generator (the C++ draws from the shared one, but only in a windowed run)
    pub debris_rng: RandomGenerator,
    /// `PreferencesCache::Particles` (0 = off, as in a headless run)
    pub particles: u8,
}

/// `WeaponType::Freezer`
const WEAPON_FREEZER: u8 = 2;

/// A borrowed tile set and the id inside it (`ResolveTileSet`'s result)
struct Resolved<'a> {
    part: &'a TileSetPart,
    id: i32,
}

impl Resolved<'_> {
    fn mask_empty(&self) -> bool {
        self.part.mask_empty.get(self.id as usize).copied().unwrap_or(true)
    }
    fn mask_filled(&self) -> bool {
        self.part.mask_filled.get(self.id as usize).copied().unwrap_or(false)
    }
    /// `TileSet::GetColumnSpans()` when `IsColumnContiguous()`: each column's first and last solid row
    /// (0xFF, 0xFF for an empty one), `None` when a column has a gap
    fn column_spans(&self) -> Option<[(u8, u8); 32]> {
        let rows: [u32; 32] = std::array::from_fn(|y| self.row(y as i32));
        let mut spans = [(0xFF, 0xFF); 32];
        for (col, span) in spans.iter_mut().enumerate() {
            let solid: Vec<usize> = (0..32).filter(|&y| (rows[y] >> col) & 1 != 0).collect();
            if let (Some(&first), Some(&last)) = (solid.first(), solid.last()) {
                if last - first + 1 != solid.len() {
                    return None;
                }
                *span = (first as u8, last as u8);
            }
        }
        Some(spans)
    }
    /// `TileSet::GetTileMaskRow()`
    fn row(&self, y: i32) -> u32 {
        let Some(t) = &self.part.data else { return 0 };
        if self.id >= t.tile_count as i32 {
            return 0;
        }
        let at = self.id as usize * 128 + y as usize * 4;
        t.mask.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn empty_tile() -> LayerTile {
    LayerTile { alpha: 255, destruct_animation: -1, ..LayerTile::default() }
}

/// `ResetScriptLayer()`
pub fn script_layer(width: i32, height: i32) -> TileMapLayer {
    TileMapLayer {
        kind: LayerType::Other,
        texture: Default::default(),
        width,
        height,
        visible: true,
        excluded: true,
        has_tile_map: true,
        description: LayerDescription { depth: ordered_depth(4), color: [255; 4], ..Default::default() },
        layout: vec![empty_tile(); (width * height) as usize],
        auto_scrolled: (0.0, 0.0),
    }
}

/// `GetOrderedLayerDepth()`: the depth of a layer `place` layers behind the sprite layer
fn ordered_depth(place: i32) -> u16 {
    let depth = match place * 100 {
        d if d < -200 => -200 - (200 - d) / 20,
        d if d > 300 => 300 + (d - 300) / 20,
        d => d,
    };
    (crate::level::MAIN_PLANE_Z - depth).clamp(1, 2 * crate::level::MAIN_PLANE_Z) as u16
}

/// `(~0u >> (31 - right)) & (~0u << left)`
fn range_mask(left: i32, right: i32) -> u32 {
    (!0u32 >> (31 - right)) & (!0u32 << left)
}

fn flip(tile: &LayerTile, left: &mut i32, right: &mut i32, top: &mut i32, bottom: &mut i32) {
    if tile.flags & tile_flags::FLIP_X != 0 {
        let l2 = *left;
        *left = TILE_SIZE - 1 - *right;
        *right = TILE_SIZE - 1 - l2;
    }
    if tile.flags & tile_flags::FLIP_Y != 0 {
        let t2 = *top;
        *top = TILE_SIZE - 1 - *bottom;
        *bottom = TILE_SIZE - 1 - t2;
    }
}

impl TileMap {
    /// Where a layer is, as `TileMap::GetLayerPosition()`: the layer's position at the view's top left corner (cx, cy)
    /// less `HARDCODED_OFFSET`, for a view of this size (`TileMap::DrawLayer()`'s speed models; the renderer draws the
    /// layer there and `jjLAYER::getXPosition()/getYPosition()` give it, plus the offset)
    ///
    /// A textured layer's leaves out its auto scrolling, which JJ2+ adds to the picture's position only (0x10228710)
    pub fn layer_position(&self, index: usize, cx: f32, cy: f32, view: (f32, f32)) -> (f32, f32) {
        let still = self.layers.get(index).is_some_and(|l| l.texture.surface != 0);
        self.layer_position_at(index, cx, cy, view, still)
    }

    /// `layer_position()`, with or without (`still`) the layer's auto scrolling
    pub fn layer_position_at(&self, index: usize, cx: f32, cy: f32, view: (f32, f32), still: bool) -> (f32, f32) {
        const HARDCODED_OFFSET: f32 = 70.0;
        const TILE: i32 = TILE_SIZE;
        let Some(layer) = self.layers.get(index) else { return (0.0, 0.0) };
        let sprite_size = self.layers.get(self.sprite_layer.max(0) as usize).map(|l| (l.width, l.height)).unwrap_or((1, 1));
        let d = &layer.description;
        let (vw, vh) = view;
        let view_center = (cx + vw / 2.0, cy + vh / 2.0);
        let auto_scrolled = if still { layer.auto_scrolled } else { (0.0, 0.0) };
        let lo_x = d.offset_x - auto_scrolled.0;
        let lo_y = d.offset_y - auto_scrolled.1
            - if d.use_inherent_offset {
                (vh - 200.0) / 2.0
            } else {
                0.0
            }
            + 1.0;
        let x1 = cx - HARDCODED_OFFSET;
        let y1 = cy - HARDCODED_OFFSET;
        let translate = |c: f32, speed: f32, offset: f32, view: f32, is_y: bool| {
            let alignment = ((if is_y {
                view as i32 - 200
            } else {
                view as i32 - 320
            }) / 2) as f32
                + HARDCODED_OFFSET;
            c * speed + offset + alignment * (speed - 1.0)
        };
        let model = |m: u8,
                     c: f32,
                     center: f32,
                     size: i32,
                     sprite: i32,
                     view: f32,
                     speed: f32,
                     auto: f32,
                     offset: f32,
                     is_y: bool| match m {
            // AlwaysOnTop
            1 => -HARDCODED_OFFSET,
            // FitLevel
            2 => {
                let progress = center / (sprite * TILE) as f32;
                progress.clamp(0.0, 1.0) * ((size * TILE) as f32 - view + HARDCODED_OFFSET) + offset
            }
            // SpeedMultipliers
            3 => {
                let progress = center / (sprite * TILE) as f32;
                let p = if speed < auto {
                    progress.clamp(speed, auto)
                } else {
                    (speed + auto) * 0.5
                };
                p * ((size * TILE) as f32 - HARDCODED_OFFSET) + offset
            }
            _ => translate(c, speed, offset, view, is_y),
        };
        let xt = model(
            d.speed_model_x,
            x1,
            view_center.0,
            layer.width,
            sprite_size.0,
            vw,
            d.speed_x,
            d.auto_speed_x,
            lo_x,
            false,
        );
        let yt = model(
            d.speed_model_y,
            y1,
            view_center.1,
            layer.height,
            sprite_size.1,
            vh,
            d.speed_y,
            d.auto_speed_y,
            lo_y,
            true,
        );
        (xt, yt)
    }

    /// `SetTrigger(triggerId, newState)`: the sprite layer's trigger tiles of that id open or close
    pub fn set_trigger(&mut self, trigger_id: u8, new_state: bool) {
        assert!(trigger_id < 32, "trigger {trigger_id} is past TriggerCount (the C++ BitArray would overrun)");
        self.remote_push(TileRemote::Trigger { id: trigger_id, state: new_state });
        let bit = 1u32 << trigger_id;
        if (self.trigger_state & bit != 0) == new_state {
            return;
        }
        self.trigger_state ^= bit;
        let offset = self.animated_tiles_offset;
        let layer = &mut self.layers[self.sprite_layer as usize];
        for tile in layer.layout.iter_mut() {
            if tile.destruct_type == destruct_type::TRIGGER && tile.tile_params == trigger_id as u16 {
                let anim = tile.destruct_animation as i32;
                if anim >= offset {
                    let frames = &self.animated_tiles[(anim - offset) as usize].desc.tiles;
                    if frames.len() > 1 {
                        tile.destruct_frame_index = new_state as i16;
                        tile.tile_id = frames[tile.destruct_frame_index as usize].tile_id;
                    }
                } else {
                    tile.destruct_frame_index = new_state as i16;
                    tile.tile_id = if new_state { 0 } else { tile.destruct_animation as u16 };
                }
            }
        }
    }

    /// `MapJJ2Layer()`: a JJ2 layer number (4 is the sprite layer) as an index into the layers (-1: none)
    pub fn map_jj2_layer(&self, jj2_layer: i32) -> i32 {
        if self.sprite_layer < 0 || !(1..=8).contains(&jj2_layer) {
            return -1;
        }
        if !self.layer_order.is_empty() {
            return self.jj2_layers[jj2_layer as usize - 1] as i32;
        }
        if jj2_layer == 4 {
            return self.sprite_layer;
        }
        // the conversion leaves out unused layers, but a layer's depth still tells its number
        let depth = (jj2_layer - 4) * 100;
        let compressed = match depth {
            d if d < -200 => -200 - (200 - d) / 20,
            d if d > 300 => 300 + (d - 300) / 20,
            d => d,
        };
        let found = self.layers.iter().enumerate().position(|(i, l)| {
            let d = crate::level::MAIN_PLANE_Z - l.description.depth as i32;
            i as i32 != self.sprite_layer && (d == depth || d == compressed)
        });
        found.map_or(-1, |i| i as i32)
    }

    /// `AddScriptLayer(width, height)`: an empty layer that is not drawn until it is in the drawing order
    pub fn add_script_layer(&mut self, width: i32, height: i32) -> usize {
        self.layers.push(script_layer(width, height));
        self.layers.len() - 1
    }

    /// `PrepareScriptLayers()`: numbers and orders the layers as in the original level. Layers the conversion left
    /// out are added, without any tiles. Does nothing if it was done already.
    pub fn prepare_script_layers(&mut self, data: Option<&mut crate::content::level::OriginalData>) {
        if !self.layer_order.is_empty() || self.sprite_layer < 0 {
            return;
        }
        let converted = self.layers.len();
        let mut entries: Vec<(i32, usize)> = Vec::new();
        let mut numbers = [0usize; 8];
        let missing = |original: Option<&crate::content::level::OriginalLayer>| {
            let (w, h) = original.map_or((1, 1), |o| (o.width.clamp(1, 1023), o.height.clamp(1, 1023)));
            let mut l = script_layer(w, h);
            (l.visible, l.has_tile_map) = (false, false);
            if let Some(o) = original {
                let d = &mut l.description;
                [d.speed_x, d.speed_y, d.auto_speed_x, d.auto_speed_y, d.offset_x, d.offset_y] = o.speeds;
                (d.repeat_x, d.repeat_y, d.use_inherent_offset) = (o.flags & 1 != 0, o.flags & 2 != 0, o.flags & 4 != 0);
            }
            l
        };
        match data {
            Some(d) if d.layers.len() >= 8 && d.layers.iter().filter(|l| l.index.is_some()).count() == converted && d.layers[3].index == Some(self.sprite_layer as usize) => {
                for (i, o) in d.layers.iter_mut().enumerate() {
                    let index = o.index.unwrap_or_else(|| {
                        self.layers.push(missing(Some(o)));
                        self.layers.len() - 1
                    });
                    o.index = Some(index);
                    entries.push((o.order, index));
                    if let Some(n) = numbers.get_mut(i) {
                        *n = index;
                    }
                }
            }
            data => {
                // converted by an older version: only the depth of a layer tells its number
                let known = data.map(|d| &*d).filter(|d| d.layers.len() >= 8);
                let found: Vec<i32> = (1..=8).map(|n| self.map_jj2_layer(n)).collect();
                for (i, f) in found.into_iter().enumerate() {
                    numbers[i] = usize::try_from(f).unwrap_or_else(|_| {
                        let mut l = missing(known.map(|d| &d.layers[i]));
                        l.description.depth = ordered_depth(i as i32 - 3);
                        self.layers.push(l);
                        self.layers.len() - 1
                    });
                }
                entries.extend(self.layers.iter().enumerate().map(|(i, l)| (-(l.description.depth as i32), i)));
            }
        }
        entries.sort_by_key(|e| e.0);
        self.jj2_layers = numbers;
        self.set_layer_order(entries.into_iter().map(|e| e.1).collect());
    }

    /// `SetLayerOrder()`: only these layers are drawn from now on, the first in front
    pub fn set_layer_order(&mut self, order: Vec<usize>) {
        let sprite = self.sprite_layer as usize;
        let at = order.iter().position(|&i| i == sprite).unwrap_or(order.len()) as i32;
        self.layers.iter_mut().for_each(|l| l.excluded = true);
        for (i, &index) in order.iter().enumerate() {
            // a layer that is there more than once is drawn at its first place
            let l = &mut self.layers[index];
            if l.excluded && index != sprite {
                l.description.depth = ordered_depth(i as i32 - at);
            }
            l.excluded = false;
        }
        self.layer_order = order;
    }

    /// `GetScriptDrawDepth()`: just in front of a JJ2 layer's tiles, counted from the sprite layer in the drawing order
    pub fn script_draw_depth(&self, jj2_layer: i32) -> u16 {
        const MAIN: u16 = crate::level::MAIN_PLANE_Z as u16;
        if jj2_layer == 4 {
            return MAIN + 10;
        }
        let beyond = if jj2_layer < 4 { MAIN + 100 } else { MAIN - 100 };
        if let Some(sprite) = self.layer_order.iter().position(|&i| i as i32 == self.sprite_layer) {
            let place = (sprite as i32 + jj2_layer - 4).clamp(0, self.layer_order.len() as i32 - 1) as usize;
            return if place != sprite { self.layers[self.layer_order[place]].description.depth + 1 } else { beyond };
        }
        match self.map_jj2_layer(jj2_layer) {
            i if i < 0 => beyond,
            i => self.layers[i as usize].description.depth + 1,
        }
    }

    /// `CopyLayerTiles()`: what is seen of a layer, to another one of the same size
    pub fn copy_layer_tiles(&mut self, from: usize, to: usize) {
        if from == to || (self.layers[from].width, self.layers[from].height) != (self.layers[to].width, self.layers[to].height) {
            return;
        }
        let tiles: Vec<LayerTile> = self.layers[from].layout.iter().map(|t| LayerTile { tile_id: t.tile_id, flags: t.flags & (tile_flags::FLIP_X | tile_flags::FLIP_Y), alpha: t.alpha, ..empty_tile() }).collect();
        let d = &self.layers[from].description;
        let (renderer, color) = (d.renderer_type, d.color);
        let l = &mut self.layers[to];
        (l.layout, l.description.renderer_type, l.description.color) = (tiles, renderer, color);
    }

    /// `GetTile(layerIndex, x, y)`: the packed tile (index, `0x1000` flip x, `0x2000` flip y, `0x8000` animated)
    pub fn get_tile(&self, layer_index: i32, x: i32, y: i32) -> u16 {
        let Some(layer) = usize::try_from(layer_index).ok().and_then(|i| self.layers.get(i)) else { return 0 };
        if x < 0 || y < 0 || x >= layer.width || y >= layer.height {
            return 0;
        }
        let tile = &layer.layout[(y * layer.width + x) as usize];
        let id = tile.tile_id as i32;
        let mut r = if id >= self.animated_tiles_offset { (((id - self.animated_tiles_offset) & 0x0FFF) as u16) | 0x8000 } else { (id & 0x0FFF) as u16 };
        if tile.flags & tile_flags::FLIP_X != 0 {
            r |= 0x1000;
        }
        if tile.flags & tile_flags::FLIP_Y != 0 {
            r |= 0x2000;
        }
        r
    }

    /// `ResetTileEventFlags()` and `SetTileEventFlags()`: the tile does what its new event says
    pub fn change_tile_event(&mut self, x: i32, y: i32, event: crate::event_type::EventType, p: &[u8; 16]) {
        let Some(l) = usize::try_from(self.sprite_layer).ok().and_then(|i| self.layers.get_mut(i)) else { return };
        let Some(tile) = l.layout.get_mut((x + y * l.width) as usize) else { return };
        tile.reset_event_flags();
        let first = (tile.tile_id as i32 - self.animated_tiles_offset).try_into().ok().and_then(|i: usize| self.animated_tiles.get(i)).map(|a| a.desc.tiles[0].tile_id);
        tile.set_event_flags(first, event, p);
    }

    /// `SetTileAlpha()`: how opaque a tile is wherever it is used
    pub fn set_tile_alpha(&mut self, id: u16, alpha: u8) {
        for t in self.layers.iter_mut().flat_map(|l| l.layout.iter_mut()).filter(|t| t.tile_id == id) {
            t.alpha = alpha;
        }
    }

    /// A packed tile on its own (`jjDrawTile()`), as [`TileMap::set_tile`] would put it on a layer
    pub fn jj2_tile(&self, value: u16) -> LayerTile {
        let index = value & 0x0FFF;
        let mut t = LayerTile { tile_id: if value & 0x8000 != 0 { (self.animated_tiles_offset + index as i32) as u16 } else { index }, alpha: 255, ..LayerTile::default() };
        if value & 0x1000 != 0 {
            t.flags |= tile_flags::FLIP_X;
        }
        if value & 0x2000 != 0 {
            t.flags |= tile_flags::FLIP_Y;
        }
        t
    }

    /// `SetTile(layerIndex, x, y, tileValue)`. (The value it replaces would join the rollback copy, which only
    /// a saved game reads: `RollbackToCheckpoint()` leaves the tiles as they are.)
    pub fn set_tile(&mut self, layer_index: i32, x: i32, y: i32, value: u16) -> bool {
        let offset = self.animated_tiles_offset;
        let Some(layer) = usize::try_from(layer_index).ok().and_then(|i| self.layers.get_mut(i)) else { return false };
        if x < 0 || y < 0 || x >= layer.width || y >= layer.height {
            return false;
        }
        let li = (y * layer.width + x) as usize;
        // a script can overwrite any tile: the value it replaces joins the checkpoint (only its first one),
        // or a rollback would keep the scripted tile
        if self.checkpoint.is_some() && layer_index == self.sprite_layer {
            if let Err(k) = self.rollback_tiles.binary_search_by_key(&(li as u32), |t| t.0) {
                self.rollback_tiles.insert(k, (li as u32, layer.layout[li]));
            }
        }
        let tile = &mut layer.layout[li];
        let index = value & 0x0FFF;
        tile.tile_id = if value & 0x8000 != 0 { (offset + index as i32) as u16 } else { index };
        let mut flags = tile.flags & !(tile_flags::FLIP_X | tile_flags::FLIP_Y);
        if value & 0x1000 != 0 {
            flags |= tile_flags::FLIP_X;
        }
        if value & 0x2000 != 0 {
            flags |= tile_flags::FLIP_Y;
        }
        tile.flags = flags;
        true
    }

    /// The tile map as `ContentResolver::TryLoadLevel()` leaves it: the level's layers and animated
    /// tiles, `default_tileset` first, then the extra tile sets in `extra` (None:
    /// could not be loaded); the level's overridden masks follow with `dump::apply_mask_overrides()`
    pub fn new(level: &Level, default_tileset: TileSet, extra: Vec<Option<TileSet>>) -> Self {
        let count = default_tileset.tile_count;
        let mut tile_sets = vec![TileSetPart::new(Some(default_tileset), 0, count)];
        for (e, t) in level.extra_tilesets.iter().zip(extra.into_iter().chain(std::iter::repeat_with(|| None))) {
            tile_sets.push(TileSetPart::new(t, e.offset, e.count));
        }
        TileMap {
            layers: level.layers.clone(),
            sprite_layer: level.sprite_layer,
            tile_sets,
            painted: Default::default(),
            repainted: Default::default(),
            layer_pictures: Default::default(),
            layer_indices: Default::default(),
            menu_textures: Vec::new(),
            remote: None,
            layer_picture_changes: 0,
            layer_order: Vec::new(),
            jj2_layers: [0; 8],
            animated_tiles_offset: level.animated_tiles_offset as i32,
            trigger_state: 0,
            animated_tiles: level.animated_tiles.iter().map(|a| AnimatedTileState { desc: a.clone(), current_tile_idx: 0, frames_left: 0.0, forwards: false }).collect(),
            pit_type: level.pit_type,
            active_collapsing_tiles: Vec::new(),
            collapsing_timer: 0.0,
            frozen_tiles: Vec::new(),
            checkpoint: None,
            rollback_tiles: Vec::new(),
            debris: Vec::new(),
            debris_rng: RandomGenerator::with_seed(0x6465_6272_6973),
            particles: 0,
        }
    }

    /// `TileSet::IsTileFilled()` of a resolved tile id (None: no tile set has it)
    pub fn is_tile_id_filled(&self, id: i32) -> Option<bool> {
        self.resolve_tile_set(id).map(|r| r.mask_filled())
    }

    /// `CreateCheckpointForRollback()`
    pub fn create_checkpoint_for_rollback(&mut self) {
        let frames = match self.layers.get(self.sprite_layer.max(0) as usize) {
            Some(l) if self.sprite_layer >= 0 => l.layout.iter().map(|t| t.destruct_frame_index).collect(),
            _ => Vec::new(),
        };
        self.checkpoint = Some((frames, self.trigger_state));
        self.rollback_tiles = match self.layers.get(self.sprite_layer.max(0) as usize) {
            Some(l) if self.sprite_layer >= 0 => l.layout.iter().enumerate().filter(|(_, t)| t.destruct_type != 0).map(|(i, t)| (i as u32, *t)).collect(),
            _ => Vec::new(),
        };
    }

    /// `RollbackToCheckpoint()`: the destructible tiles and the triggers as they were at the checkpoint
    pub fn rollback_to_checkpoint(&mut self) {
        let Some((_, triggers)) = self.checkpoint else { return };
        if self.sprite_layer >= 0 {
            if let Some(l) = self.layers.get_mut(self.sprite_layer as usize) {
                for (i, t) in &self.rollback_tiles {
                    if let Some(d) = l.layout.get_mut(*i as usize) {
                        *d = *t;
                    }
                }
            }
        }
        self.trigger_state = triggers;
    }

    /// `SerializeResumableToStream(dest, false)`: the sprite layer's destruct frame indices and the triggers
    /// (the SyncTileMap packet of a server)
    pub fn serialize_resumable(&self, out: &mut Vec<u8>) {
        let layer = if self.sprite_layer >= 0 { self.layers.get(self.sprite_layer as usize) } else { None };
        let Some(l) = layer else {
            out.extend_from_slice(&(-1i32).to_le_bytes());
            return;
        };
        let zz = |v: i32| ((v << 1) ^ (v >> 31)) as u32;
        let put = |out: &mut Vec<u8>, v: i32| {
            let mut u = zz(v);
            while u >= 0x80 {
                out.push(u as u8 | 0x80);
                u >>= 7;
            }
            out.push(u as u8);
        };
        put(out, l.layout.len() as i32);
        for t in &l.layout {
            put(out, t.destruct_frame_index as i32);
        }
        out.extend_from_slice(&self.trigger_state.to_le_bytes());
    }

    /// `OnUpdate()`: the animated tiles (their delay jitter draws from the game's generator), the
    /// layers' auto-scrolling and the collapsing tiles (debris is not drawn headless)
    pub fn update(&mut self, time_mult: f32, rng: &mut RandomGenerator) {
        for a in &mut self.animated_tiles {
            let n = a.desc.tiles.len();
            if a.desc.frame_duration <= 0.0 || n < 2 {
                continue;
            }
            // Delay and DelayJitter are int16_t in the C++, PingPongDelay int32_t
            let delay = a.desc.delay as i16 as i32;
            let jitter = a.desc.delay_jitter as i16 as i32;
            let delay_frames = |rng: &mut RandomGenerator| {
                let mut d = 1 + delay;
                if jitter > 0 {
                    d = d.wrapping_add(rng.next_range(0, (jitter + 1) as u32) as i32);
                }
                d
            };
            a.frames_left -= time_mult;
            while a.frames_left <= 0.0 {
                if a.forwards {
                    if a.current_tile_idx == n - 1 {
                        if a.desc.is_ping_pong {
                            a.forwards = false;
                            a.frames_left += a.desc.frame_duration * (1 + a.desc.ping_pong_delay as i32) as f32;
                        } else {
                            a.current_tile_idx = 0;
                            let d = delay_frames(rng);
                            a.frames_left += a.desc.frame_duration * d as f32;
                        }
                    } else {
                        a.current_tile_idx += 1;
                        a.frames_left += a.desc.frame_duration;
                    }
                } else if a.current_tile_idx == 0 {
                    a.forwards = true;
                    let d = delay_frames(rng);
                    a.frames_left += a.desc.frame_duration * d as f32;
                } else {
                    a.current_tile_idx -= 1;
                    a.frames_left += a.desc.frame_duration;
                }
            }
        }

        const SPEED_MULTIPLIERS: u8 = 3;
        for layer in &mut self.layers {
            let (w, h) = ((layer.width * 32) as f32, (layer.height * 32) as f32);
            let d = &mut layer.description;
            let auto = &mut layer.auto_scrolled;
            if d.speed_model_x != SPEED_MULTIPLIERS && d.auto_speed_x.abs() > 0.0 {
                d.offset_x += d.auto_speed_x * time_mult;
                auto.0 += d.auto_speed_x * time_mult;
                if d.repeat_x {
                    if d.auto_speed_x > 0.0 {
                        while d.offset_x > w {
                            d.offset_x -= w;
                            auto.0 -= w;
                        }
                    } else {
                        while d.offset_x < 0.0 {
                            d.offset_x += w;
                            auto.0 += w;
                        }
                    }
                }
            }
            if d.speed_model_y != SPEED_MULTIPLIERS && d.auto_speed_y.abs() > 0.0 {
                d.offset_y += d.auto_speed_y * time_mult;
                auto.1 += d.auto_speed_y * time_mult;
                if d.repeat_y {
                    if d.auto_speed_y > 0.0 {
                        while d.offset_y > h {
                            d.offset_y -= h;
                            auto.1 -= h;
                        }
                    } else {
                        while d.offset_y < 0.0 {
                            d.offset_y += h;
                            auto.1 += h;
                        }
                    }
                }
            }
        }

        self.advance_collapsing_tile_timers(time_mult, rng);
        self.update_debris(time_mult);
    }

    /// `AdvanceCollapsingTileTimers()`: every collapsing tile crumbles one frame every 5 ticks
    fn advance_collapsing_tile_timers(&mut self, time_mult: f32, rng: &mut RandomGenerator) {
        self.collapsing_timer -= time_mult;
        if self.collapsing_timer > 0.0 {
            return;
        }
        self.collapsing_timer = 1.0;
        let Some(width) = self.spr().map(|l| l.width) else { return };
        let mut i = 0;
        while i < self.active_collapsing_tiles.len() {
            let (x, y) = self.active_collapsing_tiles[i];
            let idx = (x + y * width) as usize;
            let sl = self.sprite_layer as usize;
            if self.layers[sl].layout[idx].tile_params == 0 {
                let mut amount = 1;
                if !self.advance_destructible(idx, x, y, &mut amount, Some("SceneryCollapse"), rng) {
                    let tile = &mut self.layers[sl].layout[idx];
                    tile.destruct_type = destruct_type::NONE;
                    tile.flags &= !tile_flags::COLLAPSING;
                    self.active_collapsing_tiles.swap_remove(i);
                    continue;
                } else {
                    self.layers[sl].layout[idx].tile_params = 4;
                }
            } else {
                self.layers[sl].layout[idx].tile_params -= 1;
            }
            i += 1;
        }
    }

    /// `AdvanceDestructibleTileAnimation(tile, tx, ty, amount, soundName)` on the sprite-layer tile at
    /// `idx`. With a sound, its pitch is drawn from the generator (`PlayCommonSfx(.., FastFloat(0.9,
    /// 1.1))`); the sound has no effect headless, the debris draws from its own generator.
    fn advance_destructible(&mut self, idx: usize, tx: i32, ty: i32, amount: &mut i32, sound: Option<&str>, rng: &mut RandomGenerator) -> bool {
        if *amount <= 0 {
            return false;
        }
        let sl = self.sprite_layer as usize;
        let offset = self.animated_tiles_offset;
        let tile = &mut self.layers[sl].layout[idx];
        if tile.destruct_animation as i32 >= offset {
            let anim = &self.animated_tiles[(tile.destruct_animation as i32 - offset) as usize].desc;
            let max = anim.tiles.len() as i32 - 2;
            if (tile.destruct_frame_index as i32) < max {
                let frame_count = (*amount).min(max - tile.destruct_frame_index as i32);
                tile.destruct_frame_index = (tile.destruct_frame_index as i32 + frame_count) as i16;
                tile.tile_id = anim.tiles[tile.destruct_frame_index as usize].tile_id;
                let done = tile.destruct_frame_index as i32 >= max;
                let last = anim.tiles.last().map(|t| t.tile_id as i32).unwrap_or(0);
                if done {
                    if let Some(key) = sound {
                        let pitch = rng.fast_float_range(0.9, 1.1);
                        self.remote_common_sfx(key, tx, ty, pitch);
                    }
                }
                *amount -= frame_count;
                if done {
                    self.create_tile_debris(last, tx, ty);
                }
                self.remote_push(TileRemote::Advance { tx, ty, amount: frame_count });
                return true;
            }
        } else if tile.destruct_frame_index == 0 {
            tile.destruct_frame_index += 1;
            tile.tile_id = 0;
            let id = tile.destruct_animation as i32;
            if let Some(key) = sound {
                let pitch = rng.fast_float_range(0.9, 1.1);
                self.remote_common_sfx(key, tx, ty, pitch);
            }
            *amount -= 1;
            self.create_tile_debris(id, tx, ty);
            self.remote_push(TileRemote::Advance { tx, ty, amount: 1 });
            return true;
        }
        false
    }

    /// Queues for the Resurrection server (nothing elsewhere)
    pub fn remote_push(&mut self, e: TileRemote) {
        if let Some(q) = self.remote.as_mut() {
            q.push(e);
        }
    }

    /// `PlayCommonSfx()` at the centre of a tile
    fn remote_common_sfx(&mut self, key: &str, tx: i32, ty: i32, pitch: f32) {
        if self.remote.is_some() {
            self.remote_push(TileRemote::CommonSfx { key: key.to_string(), x: tx * 32 + 16, y: ty * 32 + 16, gain: 1.0, pitch });
        }
    }

    /// `AdvanceDestructibleTileAnimation(tx, ty, amount)` (no sound)
    pub fn advance_destructible_tile_animation(&mut self, tx: i32, ty: i32, amount: i32, rng: &mut RandomGenerator) -> bool {
        let Some(width) = self.spr().map(|l| l.width) else { return false };
        let mut amount = amount;
        self.advance_destructible((tx + ty * width) as usize, tx, ty, &mut amount, None, rng)
    }

    /// `IsTileEmpty(AABB, params)`: the full query, destroying what `params` can destroy on the way
    /// (`params.tiles_destroyed` counts it)
    pub fn is_box_empty_mut(&mut self, aabb: &Aabb, params: &mut TileCollisionParams, rng: &mut RandomGenerator) -> bool {
        let w = match self.window(aabb) {
            Ok(w) => w,
            Err(e) => return e,
        };
        let (hy1, hy2) = (w.2, w.3);
        let sl = self.sprite_layer as usize;
        let width = self.layers[sl].width;
        let pd = params.destruct_type;
        for y in w.2 / TILE_SIZE..=w.3 / TILE_SIZE {
            for x in w.0 / TILE_SIZE..=w.1 / TILE_SIZE {
                let idx = (y * width + x) as usize;
                // (`goto RecheckTile`: the destroyed tile is looked at again)
                loop {
                    let tile = self.layers[sl].layout[idx];
                    let td = tile.destruct_type;
                    if td == destruct_type::WEAPON && pd & destruct_type::WEAPON != 0 {
                        if tile.tile_params as u32 & (1u32 << params.used_weapon_type as u32) != 0 {
                            let mut strength = params.weapon_strength;
                            let advanced = self.advance_destructible(idx, x, y, &mut strength, Some("SceneryDestruct"), rng);
                            params.weapon_strength = strength;
                            if advanced {
                                params.tiles_destroyed += 1;
                                if params.weapon_strength <= 0 {
                                    return false;
                                }
                                continue;
                            }
                        } else if params.used_weapon_type == WEAPON_FREEZER && (tile.destruct_frame_index as i32) < self.destructible_frame_count(&tile) {
                            self.frozen_tiles.push((x * TILE_SIZE + TILE_SIZE / 2, y * TILE_SIZE + TILE_SIZE / 2));
                            return false;
                        }
                    } else if td == destruct_type::SPECIAL && pd & destruct_type::SPECIAL != 0 {
                        if pd & VERTICAL_MOVE == 0 || (y + 1) * TILE_SIZE <= hy1 + 8 || hy2 - 8 <= y * TILE_SIZE {
                            let mut amount = 1;
                            if self.advance_destructible(idx, x, y, &mut amount, Some("SceneryDestruct"), rng) {
                                params.tiles_destroyed += 1;
                                continue;
                            }
                        }
                    } else if td == destruct_type::SPEED && pd & destruct_type::SPEED != 0 {
                        let mut amount = 1;
                        if tile.tile_params as f32 <= params.speed && self.advance_destructible(idx, x, y, &mut amount, Some("SceneryDestruct"), rng) {
                            params.tiles_destroyed += 1;
                            continue;
                        }
                    } else if td == destruct_type::COLLAPSE && pd & destruct_type::COLLAPSE != 0 && tile.flags & tile_flags::COLLAPSING == 0 {
                        self.layers[sl].layout[idx].flags |= tile_flags::COLLAPSING;
                        self.active_collapsing_tiles.push((x, y));
                        params.tiles_destroyed += 1;
                    }
                    break;
                }
                let tile = self.layers[sl].layout[idx];
                if self.tile_blocks(&tile, x, y, w, params) {
                    return false;
                }
            }
        }
        true
    }

    fn spr(&self) -> Option<&TileMapLayer> {
        if self.sprite_layer < 0 {
            None
        } else {
            self.layers.get(self.sprite_layer as usize)
        }
    }

    /// The number of tiles in all the tile sets
    pub fn tile_total(&self) -> i32 {
        self.tile_sets.iter().map(|p| p.count as i32).sum()
    }

    /// `OverrideTileDiffuse()`: a tile's new picture
    pub fn paint_tile(&mut self, id: i32, pixels: &[u8]) -> bool {
        if pixels.len() != 1024 || id < 0 || id >= self.tile_total() {
            return false;
        }
        self.painted.insert(id, pixels.to_vec());
        self.repainted.insert(id);
        true
    }

    /// `SetCustomTexture()`: a layer's own picture for its textured background, or with `None` its tiles again
    pub fn set_custom_texture(&mut self, layer: usize, pixels: Option<Vec<u8>>) {
        match pixels {
            Some(px) if px.len() == 256 * 256 && layer < self.layers.len() => {
                self.layer_pictures.insert(layer, px);
            }
            None if self.layer_pictures.contains_key(&layer) => {
                self.layer_pictures.remove(&layer);
            }
            _ => return,
        }
        self.layer_picture_changes = self.layer_picture_changes.wrapping_add(1);
    }

    /// Extended: the textured background takes the layer's tiles again (`jjUpdateTexturedBG()`, as JJ2+ 6.6d)
    pub fn refresh_textured_background(&mut self) {
        self.layer_picture_changes = self.layer_picture_changes.wrapping_add(1);
    }

    /// The 256x256 picture of a layer as palette indices: the one a script gave it, or its first 8x8 tiles
    /// (`TEXTURE::FROMTILES`), as many as it has (`GetLayerPicture()`)
    pub fn layer_picture(&mut self, index: usize) -> Vec<u8> {
        const SIZE: usize = 256;
        if let Some(px) = self.layer_pictures.get(&index) {
            return px.clone();
        }
        let mut px = vec![0u8; SIZE * SIZE];
        let Some(layer) = self.layers.get(index) else { return px };
        let tiles: Vec<(usize, usize, LayerTile)> = (0..8.min(layer.height.max(0) as usize))
            .flat_map(|ty| (0..8.min(layer.width.max(0) as usize)).map(move |tx| (tx, ty)))
            .map(|(tx, ty)| (tx, ty, layer.layout[tx + ty * layer.width as usize]))
            .collect();
        for (tx, ty, tile) in tiles {
            let id = self.resolve_tile_id(&tile);
            if id == 0 {
                continue;
            }
            let pic = self.tile_picture(id);
            for y in 0..32 {
                let sy = if tile.flags & tile_flags::FLIP_Y != 0 { 31 - y } else { y };
                for x in 0..32 {
                    let sx = if tile.flags & tile_flags::FLIP_X != 0 { 31 - x } else { x };
                    px[(ty * 32 + y) * SIZE + tx * 32 + x] = pic[sy * 32 + sx];
                }
            }
        }
        px
    }

    /// A tile's picture as palette indices, 0 where nothing is (a 32-bit tile has none)
    pub fn tile_picture(&mut self, id: i32) -> Vec<u8> {
        if let Some(p) = self.painted.get(&id) {
            return p.clone();
        }
        let mut out = vec![0u8; 1024];
        let (Some(part), local) = self.locate(id) else { return out };
        let Some(set) = &part.data else { return out };
        let w = set.width as usize;
        let sheet = part.sheet.get_or_insert_with(|| std::fs::read(&set.file).ok().and_then(|f| set.sheet(&f).ok()).map_or(Vec::new(), |s| s.0));
        let per_row = (w / 32).max(1);
        let (x, y) = (local as usize % per_row * 32, local as usize / per_row * 32);
        for (row, to) in out.chunks_exact_mut(32).enumerate() {
            if let Some(from) = sheet.get((y + row) * w + x..(y + row) * w + x + 32) {
                to.copy_from_slice(from);
            }
        }
        out
    }

    /// A tile's mask, one bit a pixel
    pub fn tile_mask(&mut self, id: i32) -> [u8; 128] {
        let mut out = [0u8; 128];
        if let (Some(TileSetPart { data: Some(set), .. }), local) = self.locate(id) {
            if let Some(m) = set.mask.get(local as usize * 128..local as usize * 128 + 128) {
                out.copy_from_slice(m);
            }
        }
        out
    }

    /// `OverrideTileMask()`
    pub fn set_tile_mask(&mut self, id: i32, mask: &[u8; 128]) -> bool {
        let (Some(part), local) = self.locate(id) else { return false };
        let local = local as usize;
        let Some(m) = part.data.as_mut().and_then(|d| d.mask.get_mut(local * 128..local * 128 + 128)) else { return false };
        m.copy_from_slice(mask);
        part.mask_empty[local] = mask.iter().all(|&b| b == 0);
        part.mask_filled[local] = mask.iter().all(|&b| b == 0xff);
        true
    }

    /// The tile set a tile is in and its number there
    fn locate(&mut self, mut id: i32) -> (Option<&mut TileSetPart>, i32) {
        if id < 0 {
            return (None, 0);
        }
        for part in &mut self.tile_sets {
            if id < part.count as i32 {
                let local = id + part.offset as i32;
                return (Some(part), local);
            }
            id -= part.count as i32;
        }
        (None, 0)
    }

    /// `jjGetStaticTile()`: the current tile of an animated one
    pub fn static_tile(&self, id: u16) -> u16 {
        if id & 0x8000 == 0 {
            return id;
        }
        let frame = self.animated_tiles.get((id & 0xfff) as usize).map_or(0, |a| a.desc.tiles[a.current_tile_idx].tile_id);
        frame & 0xfff | id & 0x3000
    }

    /// `AddTileSet()` while the level runs: the new tiles come after all others, the animated ones make room
    pub fn add_tile_set(&mut self, set: TileSet, offset: u16, count: u16) {
        self.tile_sets.push(TileSetPart::new(Some(set), offset, count));
        let (old, new) = (self.animated_tiles_offset, 0x4000);
        if self.tile_total() <= old {
            return;
        }
        for tile in self.layers.iter_mut().flat_map(|l| l.layout.iter_mut()) {
            if tile.tile_id as i32 >= old {
                tile.tile_id = (tile.tile_id as i32 - old + new) as u16;
            }
            if tile.destruct_animation as i32 >= old {
                tile.destruct_animation = (tile.destruct_animation as i32 - old + new) as _;
            }
        }
        self.animated_tiles_offset = new;
    }

    /// `ResolveTileID()`
    pub fn resolve_tile_id(&self, tile: &LayerTile) -> i32 {
        let mut id = tile.tile_id as i32;
        if id >= self.animated_tiles_offset {
            id -= self.animated_tiles_offset;
            let Some(a) = self.animated_tiles.get(id as usize) else { return 0 };
            id = a.desc.tiles[a.current_tile_idx].tile_id as i32;
        }
        id
    }

    /// `ResolveTileSet()`
    fn resolve_tile_set(&self, mut id: i32) -> Option<Resolved<'_>> {
        for part in &self.tile_sets {
            if id < part.count as i32 {
                return part.data.as_ref().map(|_| Resolved { part, id: id + part.offset as i32 });
            }
            id -= part.count as i32;
        }
        None
    }

    fn resolve(&self, tile: &LayerTile) -> Option<Resolved<'_>> {
        self.resolve_tile_set(self.resolve_tile_id(tile))
    }

    /// The sprite-layer tile at (tx, ty), None outside the layer (or without one)
    fn tile_in(&self, tx: i32, ty: i32) -> Option<&LayerTile> {
        let l = self.spr()?;
        if tx < 0 || ty < 0 || tx >= l.width || ty >= l.height {
            return None;
        }
        Some(&l.layout[(ty * l.width + tx) as usize])
    }

    /// `GetSize()`: the sprite layer's size in tiles ((0, 0) without one)
    pub fn size(&self) -> (i32, i32) {
        self.spr().map_or((0, 0), |l| (l.width, l.height))
    }

    /// `IsTileEmpty(tx, ty)`
    pub fn is_tile_empty(&self, tx: i32, mut ty: i32) -> bool {
        let Some(l) = self.spr() else { return true };
        if tx < 0 || tx >= l.width {
            return false;
        }
        if ty >= l.height {
            if self.pit_type == PitType::StandOnPlatform {
                return false;
            }
            ty = l.height - 1;
        } else if ty < 0 {
            ty = 0;
        }
        let tile = &l.layout[(ty * l.width + tx) as usize];
        self.resolve(tile).map_or(true, |r| r.mask_empty())
    }

    /// `IsTileDestructible()`: weapon, speed or special (collapsing tiles are not a passage)
    pub fn is_tile_destructible(&self, tx: i32, ty: i32) -> bool {
        self.tile_in(tx, ty)
            .is_some_and(|t| matches!(t.destruct_type, destruct_type::WEAPON | destruct_type::SPEED | destruct_type::SPECIAL))
    }

    /// `IsTileOneWay()`
    pub fn is_tile_one_way(&self, tx: i32, ty: i32) -> bool {
        self.tile_in(tx, ty).is_some_and(|t| t.flags & tile_flags::ONE_WAY != 0)
    }

    /// `IsTileCornerEmpty()`: the ~1/3 corner of the tile towards (cornerX, cornerY) has no solid pixel
    pub fn is_tile_corner_empty(&self, tx: i32, ty: i32, corner_x: i32, corner_y: i32) -> bool {
        if self.spr().is_none() {
            return true;
        }
        let Some(tile) = self.tile_in(tx, ty) else { return false };
        let Some(r) = self.resolve(tile) else { return true };
        if r.mask_empty() {
            return true;
        }
        if r.mask_filled() {
            return false;
        }
        const CORNER: i32 = TILE_SIZE / 3;
        let mut left = if corner_x < 0 { 0 } else { TILE_SIZE - CORNER };
        let mut right = if corner_x < 0 { CORNER - 1 } else { TILE_SIZE - 1 };
        let mut top = if corner_y < 0 { 0 } else { TILE_SIZE - CORNER };
        let mut bottom = if corner_y < 0 { CORNER - 1 } else { TILE_SIZE - 1 };
        flip(tile, &mut left, &mut right, &mut top, &mut bottom);
        let m = range_mask(left, right);
        (top..=bottom).all(|ry| r.row(ry) & m == 0)
    }

    /// `IsTilePartiallySolid()`: a mask neither empty nor full
    pub fn is_tile_partially_solid(&self, tx: i32, ty: i32) -> bool {
        self.tile_in(tx, ty).and_then(|t| self.resolve(t)).is_some_and(|r| !r.mask_empty() && !r.mask_filled())
    }

    /// `IsTileTrigger()`
    pub fn is_tile_trigger(&self, tx: i32, ty: i32) -> bool {
        self.tile_in(tx, ty).is_some_and(|t| t.destruct_type & destruct_type::TRIGGER != 0)
    }

    /// `IsTilePointEmpty()`
    pub fn is_tile_point_empty(&self, x: i32, mut y: i32, downwards: bool) -> bool {
        let Some(l) = self.spr() else { return true };
        let (limit_r, limit_b) = (l.width * TILE_SIZE, l.height * TILE_SIZE);
        if x < 0 || x >= limit_r {
            return false;
        }
        if y >= limit_b {
            if self.pit_type == PitType::StandOnPlatform {
                return false;
            }
            y = limit_b - 1;
        } else if y < 0 {
            y = 0;
        }
        let tile = &l.layout[((y / TILE_SIZE) * l.width + x / TILE_SIZE) as usize];
        if tile.suspend != SuspendType::None || (tile.flags & tile_flags::ONE_WAY != 0 && !downwards) {
            return true;
        }
        let Some(r) = self.resolve(tile) else { return true };
        if r.mask_empty() {
            return true;
        }
        if r.mask_filled() {
            return false;
        }
        let mut px = x % TILE_SIZE;
        let mut py = y % TILE_SIZE;
        if tile.flags & tile_flags::FLIP_X != 0 {
            px = TILE_SIZE - 1 - px;
        }
        if tile.flags & tile_flags::FLIP_Y != 0 {
            py = TILE_SIZE - 1 - py;
        }
        r.row(py) & (1 << px) == 0
    }

    /// The covered pixel window of a box (`hx1, hx2, hy1, hy2`), or the early answer for one outside
    /// the level
    fn window(&self, aabb: &Aabb) -> Result<(i32, i32, i32, i32), bool> {
        let l = self.spr().ok_or(true)?;
        let (limit_r, limit_b) = (l.width * TILE_SIZE, l.height * TILE_SIZE);
        if aabb.l < 0.0 || aabb.r >= limit_r as f32 {
            return Err(false);
        }
        if aabb.b >= limit_b as f32 && self.pit_type == PitType::StandOnPlatform {
            return Err(false);
        }
        let hx1 = (aabb.l as i32).max(0);
        let hx2 = (aabb.r.ceil() as i32).min(limit_r - 1);
        let hy1 = (aabb.t as i32).clamp(0, limit_b - 2);
        let hy2 = (aabb.b.ceil() as i32).clamp(1, limit_b - 1);
        Ok((hx1, hx2, hy1, hy2))
    }

    /// The solid-pixel test of one covered tile (the part both box queries share): Some(false) = it
    /// collides
    fn tile_blocks(&self, tile: &LayerTile, x: i32, y: i32, w: (i32, i32, i32, i32), params: &TileCollisionParams) -> bool {
        if params.destruct_type & destruct_type::IGNORE_SOLID_TILES != 0
            || tile.suspend != SuspendType::None
            || (tile.flags & tile_flags::ONE_WAY != 0 && !params.downwards)
        {
            return false;
        }
        let Some(r) = self.resolve(tile) else { return false };
        if r.mask_empty() {
            return false;
        }
        if r.mask_filled() {
            return true;
        }
        let (hx1, hx2, hy1, hy2) = w;
        let (tx, ty) = (x * TILE_SIZE, y * TILE_SIZE);
        let mut left = (hx1 - tx).max(0);
        let mut right = (hx2 - tx).min(TILE_SIZE - 1);
        let mut top = (hy1 - ty).max(0);
        let mut bottom = (hy2 - ty).min(TILE_SIZE - 1);
        flip(tile, &mut left, &mut right, &mut top, &mut bottom);
        if top > bottom {
            // An inverted box (a hitbox upside down, as some metadata makes it): the C++ takes a fast path
            // for tiles whose columns are contiguous (`IsColumnContiguous()`), a span overlap test that can
            // report a hit here where the row scan sees no rows at all
            return match r.column_spans() {
                Some(spans) => (left..=right).any(|c| spans[c as usize].0 as i32 <= bottom && spans[c as usize].1 as i32 >= top),
                None => false,
            };
        }
        let m = range_mask(left, right);
        (top..=bottom).any(|ry| r.row(ry) & m != 0)
    }

    /// `IsTileEmpty(AABB, params)` for queries that destroy nothing (`params.destruct_type` without
    /// weapon, speed, special or collapse bits)
    pub fn is_box_empty(&self, aabb: &Aabb, params: &mut TileCollisionParams) -> bool {
        assert!(
            params.destruct_type & (destruct_type::WEAPON | destruct_type::SPEED | destruct_type::SPECIAL | destruct_type::COLLAPSE) == 0,
            "tile destruction is not ported yet"
        );
        let w = match self.window(aabb) {
            Ok(w) => w,
            Err(e) => return e,
        };
        let l = self.spr().unwrap();
        for y in w.2 / TILE_SIZE..=w.3 / TILE_SIZE {
            for x in w.0 / TILE_SIZE..=w.1 / TILE_SIZE {
                let tile = &l.layout[(y * l.width + x) as usize];
                if self.tile_blocks(tile, x, y, w, params) {
                    return false;
                }
            }
        }
        true
    }

    /// `GetTileDestructibleFrameCount()`: the destruct animation's frames less two, 1 without one
    pub fn destructible_frame_count(&self, tile: &LayerTile) -> i32 {
        let a = tile.destruct_animation as i32;
        if a >= self.animated_tiles_offset {
            self.animated_tiles[(a - self.animated_tiles_offset) as usize].desc.tiles.len() as i32 - 2
        } else {
            1
        }
    }

    /// `CanBeDestroyed()`
    pub fn can_be_destroyed(&self, aabb: &Aabb, params: &TileCollisionParams) -> bool {
        let w = match self.window(aabb) {
            Ok(w) => w,
            Err(e) => return e,
        };
        let (hy1, hy2) = (w.2, w.3);
        let l = self.spr().unwrap();
        let pd = params.destruct_type;
        for y in w.2 / TILE_SIZE..=w.3 / TILE_SIZE {
            for x in w.0 / TILE_SIZE..=w.1 / TILE_SIZE {
                let tile = &l.layout[(y * l.width + x) as usize];
                let td = tile.destruct_type;
                if td & destruct_type::WEAPON != 0 && pd & destruct_type::WEAPON != 0 {
                    if (tile.destruct_frame_index as i32) < self.destructible_frame_count(tile)
                        && ((tile.tile_params as u32 & (1u32 << params.used_weapon_type as u32)) != 0 || params.used_weapon_type == 2)
                    {
                        return true;
                    }
                } else if td & destruct_type::SPECIAL != 0 && pd & destruct_type::SPECIAL != 0 {
                    if (pd & VERTICAL_MOVE == 0 || (y + 1) * TILE_SIZE <= hy1 + 8 || hy2 - 8 <= y * TILE_SIZE)
                        && (tile.destruct_frame_index as i32) < self.destructible_frame_count(tile)
                    {
                        return true;
                    }
                } else if td & destruct_type::SPEED != 0 && pd & destruct_type::SPEED != 0 {
                    if (tile.destruct_frame_index as i32) < self.destructible_frame_count(tile) && tile.tile_params as f32 <= params.speed {
                        return true;
                    }
                } else if td & destruct_type::COLLAPSE != 0 && pd & destruct_type::COLLAPSE != 0 {
                    if tile.flags & tile_flags::COLLAPSING == 0 {
                        return true;
                    }
                }
                if self.tile_blocks(tile, x, y, w, params) {
                    return false;
                }
            }
        }
        false
    }

    /// `GetTileSuspendState(x, y)`: the vine/hook under (x, y), with 4 px of tolerance up and down
    pub fn tile_suspend_state(&self, x: f32, y: f32) -> SuspendType {
        const TOLERANCE: i32 = 4;
        let (tx, ty) = (x as i32 / TILE_SIZE, y as i32 / TILE_SIZE);
        let Some(tile) = self.tile_in(tx, ty) else { return SuspendType::None };
        if tile.suspend == SuspendType::None {
            return SuspendType::None;
        }
        let Some(r) = self.resolve(tile) else { return SuspendType::None };
        let mut rx = x as i32 & 31;
        let mut ry = y as i32 & 31;
        if tile.flags & tile_flags::FLIP_X != 0 {
            rx = TILE_SIZE - 1 - rx;
        }
        if tile.flags & tile_flags::FLIP_Y != 0 {
            ry = TILE_SIZE - 1 - ry;
        }
        let top = (ry - TOLERANCE).max(0);
        let bottom = (ry + TOLERANCE).min(TILE_SIZE - 1);
        if (top..=bottom).rev().any(|row| r.row(row) & (1 << rx) != 0) {
            tile.suspend
        } else {
            SuspendType::None
        }
    }

    /// `GetTileSuspendState(x, y, toleranceX, toleranceUp, toleranceDown, snapOffset)`: the lowest
    /// attachment point in reach, the closest one horizontally in its row
    pub fn tile_suspend_state_snap(&self, x: f32, y: f32, tol_x: f32, tol_up: f32, tol_down: f32) -> (SuspendType, (f32, f32)) {
        let Some(l) = self.spr() else { return (SuspendType::None, (0.0, 0.0)) };
        let (ox, oy) = (x as i32, y as i32);
        let left = (ox - tol_x as i32).max(0);
        let right = (ox + tol_x as i32).min(l.width * TILE_SIZE - 1);
        let top = (oy - tol_up as i32).max(0);
        let bottom = (oy + tol_down as i32).min(l.height * TILE_SIZE - 1);
        if left > right || top > bottom {
            return (SuspendType::None, (0.0, 0.0));
        }
        let (tx_left, tx_right, ty_top) = (left / TILE_SIZE, right / TILE_SIZE, top / TILE_SIZE);
        let mut ty = bottom / TILE_SIZE;
        while ty >= ty_top {
            let tile_oy = ty * TILE_SIZE;
            let row_top = (top - tile_oy).max(0);
            let row_bottom = (bottom - tile_oy).min(TILE_SIZE - 1);
            let mut found = [(SuspendType::None, 0i32); TILE_SIZE as usize];
            for tx in tx_left..=tx_right {
                let tile = &l.layout[(tx + ty * l.width) as usize];
                if tile.suspend == SuspendType::None {
                    continue;
                }
                let Some(r) = self.resolve(tile) else { continue };
                let flip_x = tile.flags & tile_flags::FLIP_X != 0;
                let flip_y = tile.flags & tile_flags::FLIP_Y != 0;
                let tile_ox = tx * TILE_SIZE;
                let mut col_l = (left - tile_ox).max(0);
                let mut col_r = (right - tile_ox).min(TILE_SIZE - 1);
                if flip_x {
                    let f = TILE_SIZE - 1 - col_r;
                    col_r = TILE_SIZE - 1 - col_l;
                    col_l = f;
                }
                let m = range_mask(col_l, col_r);
                for row in row_top..=row_bottom {
                    let bits = r.row(if flip_y { TILE_SIZE - 1 - row } else { row }) & m;
                    if bits == 0 {
                        continue;
                    }
                    for col in col_l..=col_r {
                        if bits & (1 << col) == 0 {
                            continue;
                        }
                        let cx = tile_ox + if flip_x { TILE_SIZE - 1 - col } else { col };
                        let f = &mut found[row as usize];
                        if f.0 == SuspendType::None || (cx - ox).abs() < (f.1 - ox).abs() {
                            *f = (tile.suspend, cx);
                        }
                    }
                }
            }
            for row in (row_top..=row_bottom).rev() {
                let f = found[row as usize];
                if f.0 != SuspendType::None {
                    return (f.0, (f.1 as f32 - x, (tile_oy + row) as f32 - y));
                }
            }
            ty -= 1;
        }
        (SuspendType::None, (0.0, 0.0))
    }
}

/// `TileDestructType::VerticalMove`
pub const VERTICAL_MOVE: u8 = 0x40;
