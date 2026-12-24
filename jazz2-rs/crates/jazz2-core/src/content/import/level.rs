//! `JJ2Level`: an original `.j2l` level (with its MLLE data), converted to the game's own level file in
//! `Cache/Episodes/<episode>/`.

use super::events::{self, param_int, Converted, BOOL, UINT};
use super::{file_type, jj2_event, level_token, recode_string, strip_suffix_ci, Block, LevelToken, Writer, SIGNATURE};
use crate::event_type::EventType as E;
use std::path::{Path, PathBuf};

const LAYER_COUNT: usize = 8;
const TEXT_COUNT: usize = 16;
const MAX_ANIM_FRAMES: usize = 64;

// `LayerSectionSpeedModel`
const SPEED_LEGACY: u8 = 1;
const SPEED_FIT_LEVEL: u8 = 4;
const SPEED_MULTIPLIERS: u8 = 5;

#[derive(Default)]
struct Layer {
    flags: u32,
    used: bool,
    visible: bool,
    width: i32,
    internal_width: i32,
    height: i32,
    depth: i32,
    offset_x: f32,
    offset_y: f32,
    speed_x: f32,
    speed_y: f32,
    auto_speed_x: f32,
    auto_speed_y: f32,
    speed_model_x: u8,
    speed_model_y: u8,
    textured_type: u8,
    textured_params: [u8; 3],
    sprite_mode: u8,
    sprite_param: u8,
    /// For the level's script: MLLE's place in the drawing order (None: the usual one), rotation and name
    order: Option<i32>,
    rotation: (i32, i32),
    name: Vec<u8>,
    tiles: Vec<u16>,
}

#[derive(Clone)]
struct TileEvent {
    event_type: u8,
    generator_flags: u8,
    difficulty: u8,
    illuminate: bool,
    tile_params: u32,
    generator_delay: i32,
    converted: Converted,
}

impl Default for TileEvent {
    fn default() -> TileEvent {
        TileEvent { event_type: 0, generator_flags: 0, difficulty: 0, illuminate: false, tile_params: 0, generator_delay: 0, converted: (E::EMPTY, [0; 16]) }
    }
}

#[derive(Clone, Copy, Default)]
struct StaticTile {
    ty: u8,
}

struct AnimatedTile {
    delay: u16,
    delay_jitter: u16,
    reverse_delay: u16,
    ping_pong: bool,
    speed: u8,
    frame_count: u8,
    frames: [u16; MAX_ANIM_FRAMES],
}

struct ExtraTileset {
    name: Vec<u8>,
    offset: u16,
    count: u16,
    color_mode: u8,
    remapping: [u8; 256],
}

struct OffGridEvent {
    x: u16,
    y: u16,
    event: TileEvent,
}

pub struct Level {
    /// `LevelName`: the file name without its extension, lowercase
    pub level_name: String,
    display_name: Vec<u8>,
    /// `Tileset`: as read; [`Level::convert`] makes it the tile set's file name (lowercase, no extension)
    pub tileset: Vec<u8>,
    alternate_palettes: Vec<(Vec<u8>, Vec<u8>)>,
    extra_tilesets: Vec<ExtraTileset>,
    pub music: Vec<u8>,
    next_level: Vec<u8>,
    bonus_level: Vec<u8>,
    secret_level: Vec<u8>,
    lighting_start: u8,
    /// `JJ2Version::BaseGame` (version 0x202 or older), otherwise TSF
    base_game: bool,
    anim_count: u16,
    is_hidden: bool,
    vertical_split: bool,
    is_mp_level: bool,
    has_pit: bool,
    has_pit_instant_death: bool,
    has_ctf: bool,
    has_laps: bool,
    darkness_color: u32,
    weather_type: u8,
    weather_intensity: u8,
    water_level: u16,
    text: Vec<Vec<u8>>,
    level_palette: Vec<u8>,
    use_level_palette: bool,
    layers: Vec<Layer>,
    static_tiles: Vec<StaticTile>,
    animated_tiles: Vec<AnimatedTile>,
    overridden_diffuse: Vec<(u16, Vec<u8>)>,
    overridden_mask: Vec<(u16, Vec<u8>)>,
    events: Vec<TileEvent>,
    token_text_ids: Vec<u8>,
    off_grid: Vec<OffGridEvent>,
    /// The weapon section, kept as it is for the level's script (the hook's number in front of it)
    mlle_weapons: Vec<u8>,
    /// The events as the file has them
    raw_events: Vec<u32>,
    /// Where the events start in the converted level's deflated body (set by [`Level::convert`])
    pub events_offset: usize,
}

fn lowercase(v: &mut [u8]) {
    v.make_ascii_lowercase();
}

/// `ReadFloat()`
fn read_float(b: &mut Block) -> f32 {
    f32::from_bits(b.u32())
}

/// `ReadFloatEncoded()`
fn read_float_encoded(b: &mut Block) -> f32 {
    b.i32() as f32 / 65536.0
}

/// `ReadUint7bitEncoded()` (the high groups first)
fn read_7bit(b: &mut Block) -> usize {
    let mut result: i32 = 0;
    loop {
        if b.remaining() == 0 {
            b.skip(usize::MAX);
            break;
        }
        let c = b.u8();
        result |= (c & 0x7F) as i32;
        if c >= 0x80 {
            result = result.wrapping_shl(7);
        } else {
            break;
        }
    }
    result.max(0) as usize
}

fn event_from(data: u32) -> TileEvent {
    TileEvent {
        event_type: (data & 0xFF) as u8,
        difficulty: ((data & 0x300) >> 8) as u8,
        illuminate: (data & 0x400) >> 10 == 1,
        tile_params: (data & 0xFFFF_F000) >> 12,
        ..Default::default()
    }
}

impl Level {
    /// `Open(path, strictParser = false)`
    pub fn open(path: &Path) -> Option<Level> {
        let data = std::fs::read(path).ok()?;
        let mut header = Block::new(data.get(180..262)?, 0);
        if header.u32() != 0x4C56_454C {
            return None;
        }
        let level_name = path.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        header.skip(3);
        let is_hidden = header.bool();
        let display_name = header.string(32, true);
        let version = header.u16();
        let _size = header.i32();
        let _crc = header.i32();
        let mut sizes = [0usize; 8];
        for s in sizes.iter_mut() {
            *s = header.i32().max(0) as usize;
        }
        let mut pos = 262usize;
        let mut block = |packed: usize, unpacked: usize| {
            let end = pos.saturating_add(packed).min(data.len());
            let b = Block::new(&data[pos.min(end)..end], unpacked);
            pos = end;
            b
        };
        let mut info = block(sizes[0], sizes[1]);
        let mut events = block(sizes[2], sizes[3]);
        let mut dict = block(sizes[4], sizes[5]);
        let mut layout = block(sizes[6], sizes[7]);

        let mut l = Level {
            level_name,
            display_name,
            tileset: Vec::new(),
            alternate_palettes: Vec::new(),
            extra_tilesets: Vec::new(),
            music: Vec::new(),
            next_level: Vec::new(),
            bonus_level: Vec::new(),
            secret_level: Vec::new(),
            lighting_start: 0,
            base_game: version <= 0x202,
            anim_count: 0,
            is_hidden,
            vertical_split: false,
            is_mp_level: false,
            has_pit: false,
            has_pit_instant_death: false,
            has_ctf: false,
            has_laps: false,
            darkness_color: 0,
            weather_type: 0,
            weather_intensity: 0,
            water_level: 32767,
            text: vec![Vec::new(); TEXT_COUNT],
            level_palette: vec![0; 768],
            use_level_palette: false,
            layers: Vec::new(),
            static_tiles: Vec::new(),
            animated_tiles: Vec::new(),
            overridden_diffuse: Vec::new(),
            overridden_mask: Vec::new(),
            events: Vec::new(),
            token_text_ids: Vec::new(),
            off_grid: Vec::new(),
            mlle_weapons: Vec::new(),
            raw_events: Vec::new(),
            events_offset: 0,
        };
        l.load_metadata(&mut info);
        l.load_events(&mut events);
        l.load_layers(&mut dict, sizes[5] / 8, &mut layout);

        // The MLLE stream after the blocks
        let rest = &data[pos.min(data.len())..];
        let u32_at = |o: usize| rest.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0);
        if u32_at(0) == 0x454C_4C4D {
            let version = u32_at(4);
            let packed = u32_at(8) as i32;
            let unpacked = u32_at(12) as i32;
            let start = 16usize.min(rest.len());
            let end = start.saturating_add(packed.max(0) as usize).min(rest.len());
            let mut mlle = Block::new(&rest[start..end], unpacked.max(0) as usize);
            l.load_mlle(&mut mlle, version, path);
        }
        Some(l)
    }

    fn max_tiles(&self) -> usize {
        if self.base_game {
            1024
        } else {
            4096
        }
    }

    fn load_metadata(&mut self, b: &mut Block) {
        b.skip(9);
        let _lighting_min = b.u8();
        self.lighting_start = b.u8();
        self.anim_count = b.u16();
        self.vertical_split = b.bool();
        self.is_mp_level = b.bool();
        let _header_size = b.i32();
        let _second_name = b.string(32, true);
        self.tileset = b.string(32, true);
        self.bonus_level = b.string(32, true);
        self.next_level = b.string(32, true);
        self.secret_level = b.string(32, true);
        self.music = b.string(32, true);
        for i in 0..TEXT_COUNT {
            self.text[i] = b.string(512, true);
        }
        self.load_layer_metadata(b);
        let _static_count = b.u16();
        let max = self.max_tiles();
        self.static_tiles = vec![StaticTile::default(); max];
        // The tile events, then whether each is flipped: neither is converted
        b.skip(4 * max);
        b.skip(max);
        for t in self.static_tiles.iter_mut() {
            t.ty = b.u8();
        }
        // XMask
        b.skip(max);
        for _ in 0..self.anim_count {
            let mut t = AnimatedTile { delay: b.u16(), delay_jitter: b.u16(), reverse_delay: b.u16(), ping_pong: b.bool(), speed: b.u8(), frame_count: b.u8(), frames: [0; MAX_ANIM_FRAMES] };
            t.frame_count = t.frame_count.min(MAX_ANIM_FRAMES as u8);
            for f in t.frames.iter_mut() {
                *f = b.u16();
            }
            self.animated_tiles.push(t);
        }
    }

    fn load_layer_metadata(&mut self, b: &mut Block) {
        self.layers = (0..LAYER_COUNT).map(|_| Layer::default()).collect();
        let ls = &mut self.layers;
        for l in ls.iter_mut() {
            l.flags = b.u32();
        }
        for _ in 0..LAYER_COUNT {
            b.u8(); // Type
        }
        for l in ls.iter_mut() {
            l.used = b.bool();
            l.visible = true;
        }
        for l in ls.iter_mut() {
            l.width = b.i32();
        }
        for l in ls.iter_mut() {
            l.internal_width = b.i32();
        }
        for l in ls.iter_mut() {
            l.height = b.i32();
        }
        for l in ls.iter_mut() {
            l.depth = b.i32();
        }
        for _ in 0..LAYER_COUNT {
            b.u8(); // DetailLevel
        }
        for l in ls.iter_mut() {
            l.offset_x = read_float_encoded(b);
        }
        for l in ls.iter_mut() {
            l.offset_y = read_float_encoded(b);
        }
        for l in ls.iter_mut() {
            l.speed_x = read_float_encoded(b);
        }
        for l in ls.iter_mut() {
            l.speed_y = read_float_encoded(b);
        }
        for l in ls.iter_mut() {
            l.auto_speed_x = read_float_encoded(b);
        }
        for l in ls.iter_mut() {
            l.auto_speed_y = read_float_encoded(b);
        }
        for l in ls.iter_mut() {
            l.textured_type = b.u8();
        }
        for l in ls.iter_mut() {
            l.textured_params = [b.u8(), b.u8(), b.u8()];
        }
        for (l, r) in ls.iter_mut().zip(crate::content::level::LAYER_ROTATION) {
            l.rotation = r;
        }
    }

    fn load_events(&mut self, b: &mut Block) {
        let (w, h) = (self.layers[3].width, self.layers[3].height);
        if w <= 0 && h <= 0 {
            return;
        }
        let n = (w.max(0) * h.max(0)) as usize;
        self.raw_events = (0..n).map(|_| b.u32()).collect();
        self.events = self.raw_events.iter().map(|&e| event_from(e)).collect();
        let Some(last) = self.events.last() else { return };
        match last.event_type {
            jj2_event::MODIFIER_ONE_WAY => {
                self.has_pit = false;
                self.has_pit_instant_death = false;
            }
            jj2_event::MCE => {
                self.has_pit = true;
                self.has_pit_instant_death = true;
            }
            _ => {
                self.has_pit = true;
                self.has_pit_instant_death = false;
            }
        }
        for e in &self.events {
            if e.event_type == jj2_event::CTF_BASE {
                self.has_ctf = true;
            } else if e.event_type == jj2_event::WARP_ORIGIN && (e.tile_params >> 16) & 1 == 1 {
                self.has_laps = true;
            }
        }
    }

    fn load_layers(&mut self, dict: &mut Block, dict_len: usize, layout: &mut Block) {
        let dictionary: Vec<[u16; 4]> = (0..dict_len).map(|_| [dict.u16(), dict.u16(), dict.u16(), dict.u16()]).collect();
        for layer in self.layers.iter_mut() {
            let iw = layer.internal_width.max(0) as usize;
            let h = layer.height.max(0) as usize;
            layer.tiles = vec![0; iw * h];
            if !layer.used {
                continue;
            }
            for y in 0..h {
                let mut x = 0usize;
                while x < iw {
                    let idx = layout.u16() as usize;
                    for j in 0..4 {
                        if (j + x) as i64 >= layer.width as i64 {
                            break;
                        }
                        if let Some(t) = layer.tiles.get_mut(j + x + y * iw) {
                            *t = dictionary.get(idx).map(|d| d[j]).unwrap_or(0);
                        }
                    }
                    x += 4;
                }
            }
        }
    }

    fn load_mlle(&mut self, b: &mut Block, version: u32, path: &Path) {
        if version > 0x107 {
            return;
        }
        let snowing = b.bool();
        let outdoors_only = b.bool();
        let intensity = b.u8();
        let snow_type = b.u8();
        if snowing {
            self.weather_intensity = intensity;
            self.weather_type = snow_type.wrapping_add(1);
            if self.weather_type != 0 && outdoors_only {
                self.weather_type |= 0x80;
            }
        }
        b.bool(); // warpsTransmuteCoins
        b.bool(); // delayGeneratedCrateOrigins
        b.i32(); // echo
        let bgra = b.u32();
        self.darkness_color = ((bgra >> 16) & 0xFF) | (bgra & 0x0000_FF00) | ((bgra << 16) & 0x00FF_0000);
        read_float(b); // waterChangeSpeed
        b.u8(); // waterInteraction
        b.i32(); // waterLayer
        b.u8(); // waterLighting
        self.water_level = read_float(b) as i32 as u16;
        b.u32();
        b.u32();

        self.use_level_palette = b.bool();
        if self.use_level_palette {
            b.raw_into(&mut self.level_palette);
            if version >= 0x106 {
                b.bool();
            }
        }
        if version >= 0x106 {
            let mut count = b.u8();
            while count != 0 {
                count -= 1;
                let len = read_7bit(b);
                let mut name = vec![0u8; len];
                b.raw_into(&mut name);
                let mut colors = vec![0u8; 768];
                b.raw_into(&mut colors);
                self.alternate_palettes.push((name, colors));
            }
        }
        for _ in 0..(if version >= 0x105 { 20 } else { 11 }) {
            if b.bool() {
                b.skip(256);
            }
        }
        let extra = b.u8();
        for _ in 0..extra {
            let len = read_7bit(b);
            let name = b.string(len, false);
            let offset = b.u16();
            let count = b.u16();
            let color_mode = b.u8();
            let mut remapping = [0u8; 256];
            match color_mode {
                1 => b.raw_into(&mut remapping),
                3 => remapping[0] = b.u8(),
                _ => {}
            }
            self.extra_tilesets.push(ExtraTileset { name, offset, count, color_mode, remapping });
        }

        if version < 0x102 {
            return;
        }
        let layer_count = b.i32();
        let mut i = 8;
        while i < layer_count {
            let s = path.to_string_lossy();
            let base = match s.rfind('.') {
                Some(d) => &s[..d],
                None => &s[..],
            };
            let extra_path = PathBuf::from(format!("{base}-MLLE-Data-{}.j2l", i / 8));
            let extra_path = find_path_ci(&extra_path);
            match Level::open(&extra_path) {
                Some(mut f) => {
                    let mut j = 0;
                    while j < 8 && i + j < layer_count {
                        let taken = f.layers.get_mut(j as usize).map(std::mem::take).unwrap_or_default();
                        self.layers.push(taken);
                        j += 1;
                    }
                }
                None => {
                    let mut j = 0;
                    while j < 8 && i + j < layer_count {
                        self.layers.push(Layer::default());
                        j += 1;
                    }
                }
            }
            i += 8;
        }

        let lc = layer_count.max(0) as usize;
        let mut order = vec![0i32; lc];
        let mut next_extra = LAYER_COUNT;
        let mut dummy = Layer::default();
        for k in 0..lc {
            let id = b.u8() as i8;
            let idx = if id >= 0 {
                id as usize
            } else {
                next_extra += 1;
                next_extra - 1
            };
            if let Some(o) = order.get_mut(idx) {
                *o = k as i32;
            }
            let len = read_7bit(b);
            let name = b.string(len, false);
            let layer = match self.layers.get_mut(idx) {
                Some(l) => l,
                None => &mut dummy,
            };
            layer.visible = !b.bool();
            layer.sprite_mode = b.u8();
            layer.sprite_param = b.u8();
            layer.name = name;
            layer.order = Some(k as i32);
            layer.rotation = (b.i32(), b.i32());
            if version >= 0x106 {
                layer.speed_model_x = b.u8();
                layer.speed_model_y = b.u8();
                b.skip(26);
                if (b.u8() as i8) < 0 {
                    b.skip(256 * 256);
                }
            }
        }
        let zero = order.get(3).copied().unwrap_or(0);
        for (k, layer) in self.layers.iter_mut().enumerate() {
            let new_idx = order.get(k).copied().unwrap_or(0);
            layer.depth = (new_idx - zero) * 100;
            if layer.depth < -200 {
                layer.depth = -200 - (200 - layer.depth) / 20;
            } else if layer.depth > 300 {
                layer.depth = 300 + (layer.depth - 300) / 20;
            }
        }

        if version >= 0x103 {
            for target in [&mut self.overridden_diffuse, &mut self.overridden_mask] {
                let n = b.i16();
                for _ in 0..n.max(0) {
                    let id = b.i16() as u16;
                    let mut px = vec![0u8; 1024];
                    b.raw_into(&mut px);
                    target.push((id, px));
                }
            }
        }
        if version >= 0x105 {
            let hook_prefix = if version >= 0x106 { b.i16() } else { -1 };
            let start = b.offset();
            for weapon in 0..9 {
                let custom = b.bool();
                b.i32();
                b.skip(5);
                if weapon >= 6 {
                    b.u8();
                }
                if custom {
                    let len = read_7bit(b);
                    b.skip(len);
                    let params = b.i32();
                    b.skip(params.max(0) as usize);
                } else if weapon == 7 {
                    b.u8();
                }
            }
            if let (Some(start), Some(end)) = (start, b.offset()) {
                self.mlle_weapons = hook_prefix.to_le_bytes().to_vec();
                self.mlle_weapons.extend_from_slice(b.slice(start, end));
            }
        }
        if version >= 0x106 {
            let n = b.i16();
            for _ in 0..n.max(0) {
                let x = b.i16() as u16;
                let y = b.i16() as u16;
                let data = b.u32();
                self.off_grid.push(OffGridEvent { x, y, event: event_from(data) });
            }
        }
    }

    fn convert_event(&mut self, e: &mut TileEvent) -> bool {
        let mut mp_start = false;
        let ty = if e.event_type == jj2_event::MODIFIER_GENERATOR {
            let p = param_int(e.tile_params, &[(UINT, 8), (UINT, 8), (BOOL, 1)]);
            e.generator_delay = p[1] as i32;
            e.generator_flags = p[2];
            p[0]
        } else {
            e.generator_delay = -1;
            e.generator_flags = 0;
            mp_start = e.event_type == jj2_event::MP_LEVEL_START;
            e.event_type
        };
        let mut ctx = events::Ctx { tileset: &self.tileset, level_name: &self.level_name, lighting_start: self.lighting_start, tsf: !self.base_game, token_text_ids: &mut self.token_text_ids };
        e.converted = events::convert(&mut ctx, ty, e.tile_params);
        mp_start
    }

    /// `CheckWaterLevelAroundStart()`
    fn check_water_level_around_start(&mut self) {
        let (w, h) = (self.layers[3].width, self.layers[3].height);
        let mut around = true;
        let mut reset_lighting = true;
        let mut level_around = i32::MIN;
        let ev = |x: i32, y: i32| &self.events[(x + y * w) as usize];
        for y in 0..h {
            for x in 0..w {
                let t = ev(x, y).converted.0;
                if t != E::LEVEL_START && t != E::LEVEL_START_MULTIPLAYER {
                    continue;
                }
                let y2 = (y + 1).min(h - 1);
                let mut check = |wt: &TileEvent| {
                    let p = &wt.converted.1;
                    if wt.converted.0 != E::MODIFIER_SET_WATER || wt.difficulty != 0 || p[2] == 0 {
                        around = false;
                    } else {
                        let lvl = p[0] as i32 | ((p[1] as i32) << 8);
                        if level_around == i32::MIN {
                            level_around = lvl;
                        } else if level_around != lvl {
                            around = false;
                        }
                        if p[3] != 0 {
                            reset_lighting = false;
                        }
                    }
                };
                if x - 1 >= 0 {
                    check(ev(x - 1, y2));
                }
                if y2 != y {
                    check(ev(x, y2));
                }
                if x + 1 < w {
                    check(ev(x + 1, y2));
                }
            }
        }
        if around && level_around != i32::MIN {
            self.water_level = level_around as u16;
            if reset_lighting {
                self.lighting_start = 64;
            }
        }
    }

    /// `GetScriptLayer()`: a layer (0 to 7) as scripts see it, and its tiles as `jjTileGet()` returns them, `width`
    /// of the layer in each row. `anim_count` is how many animated tiles the level that gets the layer has: JJ2+
    /// numbers them from there.
    pub fn script_layer(&self, index: usize, anim_count: usize) -> Option<(crate::content::level::OriginalLayer, Vec<u16>)> {
        let l = self.layers.get(index).filter(|l| index < LAYER_COUNT && l.width > 0 && l.height > 0)?;
        let info = crate::content::level::OriginalLayer {
            flags: l.flags,
            used: l.used,
            width: l.width,
            real_width: l.internal_width,
            height: l.height,
            speeds: [l.speed_x, l.speed_y, l.auto_speed_x, l.auto_speed_y, l.offset_x, l.offset_y],
            rotation_angle: l.rotation.0,
            rotation_radius: l.rotation.1,
            ..Default::default()
        };
        let max: i32 = if self.base_game { 1024 } else { 4096 };
        let first = max - anim_count as i32;
        let mut tiles = Vec::with_capacity((l.width * l.height) as usize);
        for y in 0..l.height {
            for x in 0..l.width {
                let raw = l.tiles.get((y * l.internal_width + x) as usize).copied().unwrap_or(0);
                let id = raw as i32 & (max - 1);
                let mut t = if id >= first { 0x8000 | (id - first) as u16 } else { id as u16 };
                if raw as i32 & max != 0 {
                    t |= 0x1000;
                }
                if raw & 0x2000 != 0 {
                    t |= 0x2000;
                }
                tiles.push(t);
            }
        }
        Some((info, tiles))
    }

    /// What scripts can ask for but the converted level does not have: see `JJ2OriginalData` in the C++ and
    /// [`crate::content::level::OriginalData::parse`]
    fn original_data(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u8(2);
        w.u8(!self.base_game as u8);
        w.u8(self.lighting_start);
        for s in [&self.tileset[..], self.level_name.as_bytes()] {
            let s = &s[..s.len().min(255)];
            w.u8(s.len() as u8);
            w.bytes(s);
        }
        let (width, height) = if self.raw_events.is_empty() { (0, 0) } else { (self.layers[3].width, self.layers[3].height) };
        w.u16(width as u16);
        w.u16(height as u16);
        self.raw_events.iter().for_each(|&e| w.u32(e));
        let n = self.layers.len().min(LAYER_COUNT);
        w.u8(n as u8);
        let layer = |w: &mut Writer, l: &Layer| {
            w.u32(l.flags);
            w.u8(l.used as u8);
            w.i32(l.width);
            w.i32(l.internal_width);
            w.i32(l.height);
            [l.speed_x, l.speed_y, l.auto_speed_x, l.auto_speed_y, l.offset_x, l.offset_y].iter().for_each(|&f| w.f32(f));
            w.u8(l.sprite_mode);
            w.u8(l.sprite_param);
        };
        self.layers[..n].iter().for_each(|l| layer(&mut w, l));
        // (most tiles have no type)
        let tiles = self.static_tiles.iter().rposition(|t| t.ty != 0).map_or(0, |i| i + 1);
        w.u16(tiles as u16);
        self.static_tiles[..tiles].iter().for_each(|t| w.u8(t.ty));
        let total = self.layers.len().min(255);
        w.u8(total as u8);
        for (i, l) in self.layers[..total].iter().enumerate() {
            w.u8((l.used && l.width != 0 && l.height != 0) as u8);
            w.u8(l.order.unwrap_or(i as i32) as u8);
            w.i32(l.rotation.0);
            w.i32(l.rotation.1);
            let name = &l.name[..l.name.len().min(255)];
            w.u8(name.len() as u8);
            w.bytes(name);
            if i >= n {
                layer(&mut w, l);
            }
        }
        w.data
    }

    /// `Convert()`: the converted file. The level's tile set and extra tile sets' names become the file names
    /// they are converted under (see [`Level::used_tilesets`]).
    pub fn convert(&mut self) -> Vec<u8> {
        let mut so = Writer::default();
        so.u64(SIGNATURE);
        so.u8(file_type::LEVEL);
        // (some of this is changed by the conversion below)
        let original = self.original_data();

        let mut has_mp_spawns = false;
        let mut evs = std::mem::take(&mut self.events);
        let (w, h) = (self.layers[3].width.max(0) as usize, self.layers[3].height.max(0) as usize);
        for e in evs.iter_mut().take(w * h) {
            has_mp_spawns |= self.convert_event(e);
        }
        self.events = evs;
        let mut og = std::mem::take(&mut self.off_grid);
        for o in og.iter_mut() {
            self.convert_event(&mut o.event);
        }
        self.off_grid = og;
        self.check_water_level_around_start();

        let mut flags = 0u16;
        if self.has_pit {
            flags |= 0x01;
        }
        if self.has_pit_instant_death {
            flags |= 0x02;
        }
        if self.use_level_palette {
            flags |= 0x04;
        }
        if self.is_hidden {
            flags |= 0x08;
        }
        if self.is_mp_level {
            flags |= 0x10;
            if self.has_laps {
                flags |= 0x20;
            }
            if self.has_ctf {
                flags |= 0x40;
            }
        }
        if self.vertical_split {
            flags |= 0x80;
        }
        if has_mp_spawns {
            flags |= 0x100;
        }
        so.u16(flags);

        let mut co = Writer::default();
        let name = recode_string(&self.display_name, true, false);
        co.u8(name.len() as u8);
        co.bytes(name.as_bytes());
        for v in [&mut self.next_level, &mut self.secret_level, &mut self.bonus_level] {
            lowercase(v);
        }
        for v in [&self.next_level, &self.secret_level, &self.bonus_level] {
            write_level_name(&mut co, v);
        }

        lowercase(&mut self.tileset);
        if self.tileset.ends_with(b".j2t") {
            self.tileset.truncate(self.tileset.len() - 4);
        }
        if self.level_name == "arace2" && self.tileset == b"hauntedh" {
            self.tileset = b"hauntedh1".to_vec();
        }
        co.u8(self.tileset.len() as u8);
        co.bytes(&self.tileset);

        lowercase(&mut self.music);
        let music = self.music_file();
        co.u8(music.len() as u8);
        co.bytes(&music);

        co.u8((self.darkness_color & 0xFF) as u8);
        co.u8(((self.darkness_color >> 8) & 0xFF) as u8);
        co.u8(((self.darkness_color >> 16) & 0xFF) as u8);
        co.u8((self.lighting_start as i32 * 255 / 64).min(255) as u8);
        co.u8(self.weather_type);
        co.u8(self.weather_intensity);
        co.u16(self.water_level);

        let max_tiles = self.max_tiles() as u16;
        let caption = self.static_tiles.iter().position(|t| t.ty == 4).unwrap_or(0) as u16;
        co.u16(caption);

        let rgba = |c: &[u8], i: usize| if i != 0 { c[i] as u32 | (c[i + 1] as u32) << 8 | (c[i + 2] as u32) << 16 | 0xFF00_0000 } else { 0 };
        if self.use_level_palette {
            for i in (0..768).step_by(3) {
                co.u32(rgba(&self.level_palette, i));
            }
        }
        co.u8(self.alternate_palettes.len() as u8);
        for (name, colors) in self.alternate_palettes.iter().take(self.alternate_palettes.len() as u8 as usize) {
            co.u8(name.len() as u8);
            co.bytes(name);
            for i in (0..768).step_by(3) {
                co.u32(rgba(colors, i));
            }
        }

        co.u8(self.extra_tilesets.len() as u8);
        for t in self.extra_tilesets.iter_mut() {
            let mut f = 0u8;
            if t.color_mode == 1 || t.color_mode == 3 {
                f |= 0x01;
            }
            if t.color_mode == 2 || t.color_mode == 3 {
                f |= 0x02;
            }
            co.u8(f);
            lowercase(&mut t.name);
            if t.name.ends_with(b".j2t") {
                t.name.truncate(t.name.len() - 4);
            }
            co.u8(t.name.len() as u8);
            co.bytes(&t.name);
            co.u16(t.offset);
            co.u16(t.count);
            if t.color_mode == 1 {
                co.bytes(&t.remapping);
            } else if t.color_mode == 3 {
                co.u8(t.remapping[0]);
            }
        }

        for list in [&self.overridden_diffuse, &self.overridden_mask] {
            write_7bit(&mut co, list.len() as u32);
            for (id, px) in list {
                co.u16(*id);
                co.bytes(px);
            }
        }

        co.u8(TEXT_COUNT as u8);
        for i in 0..TEXT_COUNT {
            let text = &self.text[i];
            let out: Vec<u8> = if self.token_text_ids.contains(&(i as u8)) {
                let mut adjusted = Vec::new();
                for (k, part) in text.split(|&c| c == b'|').enumerate() {
                    if k != 0 {
                        adjusted.push(b'|');
                    }
                    let lower = String::from_utf8_lossy(part).to_ascii_lowercase();
                    let LevelToken { episode, level } = level_token(&lower);
                    if !episode.is_empty() {
                        adjusted.extend_from_slice(episode.as_bytes());
                        adjusted.push(b'/');
                    }
                    adjusted.extend_from_slice(level.as_bytes());
                }
                adjusted
            } else {
                recode_string(text, false, false).into_bytes()
            };
            co.u16(out.len() as u16);
            co.bytes(&out);
        }

        let last_tileset_tile = max_tiles.wrapping_sub(self.anim_count);
        co.u16(last_tileset_tile);
        let static_type = |i: u16| self.static_tiles.get(i as usize).map(|t| t.ty).unwrap_or(0);

        co.u16(self.anim_count);
        for t in &self.animated_tiles {
            co.u8(t.frame_count);
            co.u16(if t.speed == 0 { 0 } else { (16 * 50 / t.speed as i32) as u16 });
            co.u16(t.delay);
            co.u16(t.delay_jitter);
            co.u8(t.ping_pong as u8);
            co.u16(t.reverse_delay);
            for k in 0..t.frame_count as usize {
                let mut idx = t.frames[k];
                let (mut fx, mut fy) = (false, false);
                if idx & max_tiles != 0 {
                    fx = true;
                    idx &= !max_tiles;
                }
                if idx & 0x2000 != 0 {
                    fy = true;
                    idx &= !0x2000;
                }
                if idx >= last_tileset_tile {
                    let a = idx - last_tileset_tile;
                    idx = match self.animated_tiles.get(a as usize) {
                        Some(at) if a < self.anim_count => at.frames[0],
                        _ => 0,
                    };
                }
                let mut tf = 0u8;
                if fx {
                    tf |= 0x01;
                }
                if fy {
                    tf |= 0x02;
                }
                match static_type(idx) {
                    1 => tf |= 0x10,
                    3 => tf |= 0x20,
                    _ => {}
                }
                co.u8(tf);
                co.u16(idx);
            }
        }

        let mut layer_count = 0u8;
        for l in self.layers.iter_mut() {
            if l.width == 0 || l.height == 0 {
                l.used = false;
            }
            if l.used {
                layer_count = layer_count.wrapping_add(1);
            }
        }
        co.u8(layer_count);
        for (i, l) in self.layers.iter().enumerate() {
            if !l.used {
                continue;
            }
            let sky = i == 7;
            let sprite = i == 3;
            co.u8(if sprite {
                2
            } else if sky {
                1
            } else {
                0
            });
            let mut lf = (l.flags & 0x07) as u16;
            if l.visible {
                lf |= 0x08;
            }
            co.u16(lf);
            co.i32(l.width);
            co.i32(l.height);
            if !sprite {
                let model = |m: u8| match m {
                    SPEED_LEGACY => 1u8,
                    SPEED_FIT_LEVEL => 2,
                    SPEED_MULTIPLIERS => 3,
                    _ => 0,
                };
                co.u8((model(l.speed_model_x) & 0x0F) | ((model(l.speed_model_y) & 0x0F) << 4));
                let textured = l.flags & 0x08 == 0x08;
                if sky && !textured && l.speed_model_x <= SPEED_LEGACY && l.speed_model_y <= SPEED_LEGACY {
                    co.f32(180.0);
                    co.f32(-300.0);
                } else {
                    co.f32(l.offset_x);
                    co.f32(l.offset_y);
                }
                let (mut sx, mut sy, mut ax, mut ay) = (l.speed_x, l.speed_y, l.auto_speed_x, l.auto_speed_y);
                if l.speed_model_x == SPEED_FIT_LEVEL || (l.speed_model_x <= SPEED_LEGACY && !textured && ax.abs() > 0.0) {
                    sx = 0.0;
                }
                if l.speed_model_y == SPEED_FIT_LEVEL || (l.speed_model_y <= SPEED_LEGACY && !textured && ay.abs() > 0.0) {
                    sy = 0.0;
                }
                if l.speed_model_x == SPEED_FIT_LEVEL {
                    ax = 0.0;
                }
                if l.speed_model_y == SPEED_FIT_LEVEL {
                    ay = 0.0;
                }
                co.f32(sx);
                co.f32(sy);
                co.f32(ax);
                co.f32(ay);
                co.i16(l.depth as i16);
                if sky && textured {
                    co.u8(l.textured_type.wrapping_add(10));
                    co.bytes(&l.textured_params);
                    co.u8(if l.flags & 0x10 == 0x10 { 255 } else { 0 });
                } else if l.sprite_mode == 2 {
                    co.bytes(&[2, l.sprite_param, 0, 0, 255]);
                } else {
                    co.bytes(&[0, 255, 255, 255, 255]);
                }
            }
            let iw = l.internal_width.max(0) as usize;
            for y in 0..l.height.max(0) as usize {
                for x in 0..l.width.max(0) as usize {
                    let mut idx = l.tiles.get(y * iw + x).copied().unwrap_or(0);
                    let (mut fx, mut fy) = (false, false);
                    if idx & 0x2000 != 0 {
                        fy = true;
                        idx -= 0x2000;
                    }
                    let keep = max_tiles | (max_tiles - 1);
                    if idx & !keep != 0 {
                        idx = (idx & keep) | max_tiles;
                    }
                    if idx & max_tiles > 0 {
                        fx = true;
                        idx -= max_tiles;
                    }
                    let mut tf = 0u8;
                    if fx {
                        tf |= 0x01;
                    }
                    if fy {
                        tf |= 0x02;
                    }
                    if idx < last_tileset_tile {
                        match static_type(idx) {
                            1 => tf |= 0x10,
                            3 => tf |= 0x20,
                            _ => {}
                        }
                    }
                    co.u8(tf);
                    co.u16(idx);
                }
            }
        }

        self.events_offset = co.data.len();
        for e in self.events.iter().take(w * h) {
            write_event(&mut co, e);
        }
        write_7bit(&mut co, self.off_grid.len() as u32);
        for o in &self.off_grid {
            write_7bit(&mut co, o.x as u32);
            write_7bit(&mut co, o.y as u32);
            write_event(&mut co, &o.event);
        }

        let packed = miniz_oxide::deflate::compress_to_vec(&co.data, 9);
        so.i32(packed.len() as i32);
        so.bytes(&packed);
        if !self.mlle_weapons.is_empty() {
            so.bytes(crate::content::level::MLLE_WEAPONS);
            so.i32(self.mlle_weapons.len() as i32);
            so.bytes(&self.mlle_weapons);
        }
        let packed = miniz_oxide::deflate::compress_to_vec(&original, 9);
        so.bytes(crate::content::level::ORIGINAL_DATA);
        so.i32(packed.len() as i32);
        so.i32(original.len() as i32);
        so.bytes(&packed);
        so.data
    }

    /// The music file the converted level asks for (after [`Level::convert`]: lowercase), empty: none
    pub fn music_file(&self) -> Vec<u8> {
        let mut m = self.music.clone();
        if !m.contains(&b'.') {
            m.extend_from_slice(b".j2b");
        }
        m
    }

    /// The tile sets the level uses (after [`Level::convert`]: their file names without the extension)
    pub fn used_tilesets(&self) -> Vec<String> {
        let mut v = vec![String::from_utf8_lossy(&self.tileset).into_owned()];
        v.extend(self.extra_tilesets.iter().map(|t| String::from_utf8_lossy(&t.name).into_owned()));
        v
    }
}

fn find_path_ci(p: &Path) -> PathBuf {
    match (p.parent(), p.file_name()) {
        (Some(dir), Some(name)) => super::find_ci(dir, &name.to_string_lossy()).unwrap_or_else(|| p.to_path_buf()),
        _ => p.to_path_buf(),
    }
}

/// `Stream::WriteVariableUint32()`
fn write_7bit(w: &mut Writer, mut v: u32) {
    while v >= 0x80 {
        w.u8((v | 0x80) as u8);
        v >>= 7;
    }
    w.u8(v as u8);
}

/// `WriteLevelName()` with `LevelTokenConversion`
fn write_level_name(w: &mut Writer, value: &[u8]) {
    if value.is_empty() {
        w.u8(0);
        return;
    }
    let s = String::from_utf8_lossy(value).into_owned();
    let adjusted = strip_suffix_ci(&s, ".j2l").or_else(|| strip_suffix_ci(&s, ".lev")).unwrap_or(&s);
    let t = level_token(adjusted);
    let full = if t.episode.is_empty() { t.level } else { format!("{}/{}", t.episode, t.level) };
    w.u8(full.len() as u8);
    w.bytes(full.as_bytes());
}

fn write_event(w: &mut Writer, e: &TileEvent) {
    let mut flags = 0u8;
    if e.illuminate {
        flags |= 0x04;
    }
    if e.difficulty != 2 {
        flags |= 0x10;
    }
    if e.difficulty == 0 {
        flags |= 0x20;
    }
    if e.difficulty != 1 {
        flags |= 0x40;
    }
    if e.difficulty == 3 {
        flags |= 0x80;
    }
    let (ty, params) = &e.converted;
    w.u16(ty.0);
    let all_zero = *ty == E::EMPTY || params.iter().all(|&p| p == 0);
    let generator = e.generator_delay != -1;
    w.u8(flags | if all_zero { 0x01 } else { 0 } | if generator { 0x02 } else { 0 });
    if generator {
        w.u8(e.generator_flags);
        w.u8(e.generator_delay as u8);
    }
    if !all_zero {
        w.bytes(params);
    }
}

/// Splits a converted level file into (the header, the inflated rest), for comparing two conversions
pub fn split_converted(data: &[u8]) -> Option<(&[u8], Vec<u8>)> {
    let head = data.get(..11)?;
    let n = i32::from_le_bytes(data.get(11..15)?.try_into().ok()?) as usize;
    let inflated = miniz_oxide::inflate::decompress_to_vec(data.get(15..15 + n)?).ok()?;
    Some((head, inflated))
}

/// The sections after a converted level's body, for comparing two conversions (the packed one unpacked)
pub fn split_sections(data: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let n = i32::from_le_bytes(data.get(11..15)?.try_into().ok()?) as usize;
    let (weapons, original) = crate::content::level::read_sections(data.get(15 + n..)?);
    Some((weapons, original.unwrap_or_default()))
}

/// How many of an event's parameter bytes the original's converter defines, for the events whose
/// parameters it copies from an uninitialized array (`ParamIntToParamList()`: the rest are whatever was on
/// the stack); 16 for the others
pub fn defined_params(ty: E) -> usize {
    match ty {
        E::LEVEL_START_MULTIPLAYER | E::AREA_WATER_BLOCK | E::TRIGGER_AREA | E::WARP_TARGET | E::ROLLING_ROCK_TRIGGER | E::MOTH => 1,
        E::CTF_BASE => 2,
        E::TRIGGER_ZONE | E::ROLLING_ROCK => 3,
        E::AREA_AMBIENT_SOUND | E::CRATE_GEM | E::BARREL_GEM => 4,
        _ => 16,
    }
}

/// The events of a converted level's body from `offset` (`count` on the grid, then the off-grid ones), each
/// as (type, flags without NoParams, generator bytes, parameters with the undefined ones zeroed)
pub fn read_events(body: &[u8], offset: usize, count: usize) -> Option<Vec<(u16, u8, [u8; 2], [u8; 16])>> {
    let mut p = offset;
    let mut out = Vec::new();
    let one = |p: &mut usize| -> Option<(u16, u8, [u8; 2], [u8; 16])> {
        let ty = u16::from_le_bytes(body.get(*p..*p + 2)?.try_into().ok()?);
        let flags = *body.get(*p + 2)?;
        *p += 3;
        let mut g = [0u8; 2];
        if flags & 0x02 != 0 {
            g.copy_from_slice(body.get(*p..*p + 2)?);
            *p += 2;
        }
        let mut params = [0u8; 16];
        if flags & 0x01 == 0 {
            params.copy_from_slice(body.get(*p..*p + 16)?);
            *p += 16;
        }
        for b in params.iter_mut().skip(defined_params(E(ty))) {
            *b = 0;
        }
        Some((ty, flags & !0x01, g, params))
    };
    for _ in 0..count {
        out.push(one(&mut p)?);
    }
    let read7 = |p: &mut usize| -> Option<u32> {
        let mut v = 0u32;
        let mut shift = 0;
        loop {
            let c = *body.get(*p)?;
            *p += 1;
            v |= ((c & 0x7F) as u32) << shift;
            if c < 0x80 {
                return Some(v);
            }
            shift += 7;
        }
    };
    let n = read7(&mut p)?;
    for _ in 0..n {
        let x = read7(&mut p)?;
        let y = read7(&mut p)?;
        let mut e = one(&mut p)?;
        e.2 = [x as u8, y as u8];
        e.3[14] = (x >> 8) as u8;
        e.3[15] = (y >> 8) as u8;
        out.push(e);
    }
    (p == body.len()).then_some(out)
}

impl Level {
    /// The number of events on the grid
    pub fn grid_events(&self) -> usize {
        (self.layers[3].width.max(0) * self.layers[3].height.max(0)) as usize
    }
}
