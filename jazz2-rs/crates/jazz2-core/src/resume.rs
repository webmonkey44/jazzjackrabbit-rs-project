//! The resumable state (`Jazz2.resume`, `GameEventHandler::SaveStateToStream()` and
//! `ResumeStateFromStream()`): a level as it was at its last checkpoint, so the main menu's Continue picks it up
//! there. The C++ format, versions 1 to 5 read, version 5 written (single player / classic local session).

use crate::actors::player::Player;
use crate::content::level::GameDifficulty;
use crate::event_type::EventType;
use crate::level::Level;

const SIGNATURE: u64 = 0x2095_A59F_F0BF_BBEF;
/// `ContentFileType::State`
const FILE_TYPE: u8 = 5;
/// `StateVersion`
pub const STATE_VERSION: u16 = 5;
/// `StateFileName`
pub const STATE_FILE_NAME: &str = "Jazz2.resume";
/// `WeaponType::Count`
const WEAPON_COUNT: usize = 10;

/// A player's part (`Player::SerializeResumableToStream()`): its checkpoint inventory
#[derive(Clone, Debug, PartialEq)]
pub struct ResumePlayer {
    pub index: i32,
    pub ty: u8,
    pub ty_original: u8,
    pub checkpoint_pos: (f32, f32),
    pub checkpoint_light: f32,
    pub lives: i32,
    pub coins: i32,
    pub food_eaten: i32,
    pub score: i32,
    pub gems: [i32; 4],
    pub gems_total: [i32; 4],
    pub current_weapon: i32,
    pub ammo: [u32; WEAPON_COUNT],
    pub upgrades: [u8; WEAPON_COUNT],
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResumeState {
    pub is_reforged: bool,
    pub cheats_used: bool,
    /// `episode/level`
    pub level_name: String,
    /// `GameDifficulty` (1 easy, 2 normal, 3 hard)
    pub difficulty: u8,
    pub elapsed_ms_begin: u64,
    pub checkpoint_frames: f32,
    pub water_level: f32,
    pub weather: (u8, u8),
    /// the sprite layer's destruct frame indices and the triggers (`None`: no sprite layer)
    pub tiles: Option<(Vec<i16>, [u8; 4])>,
    /// each event tile's event, flags and parameters
    pub events: Vec<(u32, u32, [u8; 16])>,
    pub players: Vec<ResumePlayer>,
}

// The `Stream` variable-length integers

fn put_var(o: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        o.push((v as u8) | 0x80);
        v >>= 7;
    }
    o.push(v as u8);
}

fn put_var_i32(o: &mut Vec<u8>, v: i32) {
    put_var(o, ((v << 1) ^ (v >> 31)) as u32 as u64);
}

struct Rd<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Rd<'_> {
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let b = self.d.get(self.pos..self.pos + n)?;
        self.pos += n;
        Some(b)
    }

    fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    fn var(&mut self, bits: u32) -> Option<u64> {
        let (mut result, mut shift) = (0u64, 0u32);
        loop {
            let b = self.u8()?;
            if shift < bits {
                result |= ((b & 0x7f) as u64) << shift;
            }
            shift += 7;
            if b & 0x80 == 0 {
                break;
            }
        }
        Some(if bits < 64 { result & ((1u64 << bits) - 1) } else { result })
    }

    fn var_u32(&mut self) -> Option<u32> {
        Some(self.var(32)? as u32)
    }

    fn var_i32(&mut self) -> Option<i32> {
        let n = self.var_u32()?;
        Some((n >> 1) as i32 ^ -((n & 1) as i32))
    }

    fn string8(&mut self) -> Option<String> {
        let n = self.u8()? as usize;
        Some(String::from_utf8_lossy(self.bytes(n)?).into_owned())
    }
}

impl ResumeState {
    pub fn difficulty(&self) -> GameDifficulty {
        match self.difficulty {
            1 => GameDifficulty::Easy,
            3 => GameDifficulty::Hard,
            _ => GameDifficulty::Normal,
        }
    }

    /// `LevelHandler::SerializeResumableToStream()`: the level as it was at its checkpoint (the event and tile
    /// values from before what changed since; the players' checkpoint inventories)
    pub fn from_level(lvl: &mut Level) -> ResumeState {
        let mut players = Vec::new();
        for id in lvl.players.clone() {
            let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) else { continue };
            let c = &p.inventory_checkpoint;
            players.push(ResumePlayer {
                index: p.player_index as i32,
                ty: p.player_type,
                ty_original: p.player_type_original,
                checkpoint_pos: (p.checkpoint_pos.x, p.checkpoint_pos.y),
                checkpoint_light: p.checkpoint_light,
                lives: p.lives,
                coins: c.coins,
                food_eaten: c.food_eaten,
                score: p.score,
                gems: c.gems,
                gems_total: p.gems_total,
                current_weapon: p.current_weapon as i32,
                ammo: c.weapon_ammo,
                upgrades: c.weapon_upgrades,
            });
        }
        let tm = &lvl.tile_map;
        let tiles = tm.layers.get(tm.sprite_layer.max(0) as usize).filter(|_| tm.sprite_layer >= 0).map(|layer| {
            match &tm.checkpoint {
                Some((frames, triggers)) if frames.len() == layer.layout.len() => (frames.clone(), triggers.to_le_bytes()),
                _ => (layer.layout.iter().map(|t| t.destruct_frame_index).collect(), tm.trigger_state.to_le_bytes()),
            }
        });
        let mut saved = lvl.events.rollback.as_ref().map(|r| r.saved.iter().peekable());
        let events = lvl
            .events
            .layout
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut tile = t;
                if let Some(s) = &mut saved {
                    if let Some((_, st)) = s.next_if(|e| e.0 == i as u32) {
                        tile = st;
                    }
                }
                (tile.event.0 as u32, tile.event_flags, tile.event_params)
            })
            .collect();
        let difficulty = match lvl.difficulty {
            0 => 1,
            2 => 3,
            _ => 2,
        };
        ResumeState {
            is_reforged: lvl.is_reforged,
            cheats_used: lvl.cheats_used,
            level_name: lvl.level_name.clone(),
            difficulty,
            elapsed_ms_begin: lvl.elapsed_ms_begin,
            checkpoint_frames: lvl.checkpoint_frames,
            water_level: lvl.water_level,
            weather: lvl.weather,
            tiles,
            events,
            players,
        }
    }

    /// `Initialize(Stream&)` after the level's components: the water, the weather, the tiles
    /// (`TileMap::InitializeFromStream()`), the events and the players (`CreateResumablePlayer()` +
    /// `Player::InitializeFromStream()`)
    pub fn apply(&self, lvl: &mut Level) {
        lvl.water_level = self.water_level;
        lvl.weather = self.weather;
        if let Some((frames, triggers)) = &self.tiles {
            let tm = &mut lvl.tile_map;
            let off = tm.animated_tiles_offset;
            if let Some(layer) = tm.layers.get_mut(tm.sprite_layer.max(0) as usize).filter(|_| tm.sprite_layer >= 0) {
                if frames.len() == layer.layout.len() {
                    for (tile, &f) in layer.layout.iter_mut().zip(frames) {
                        tile.destruct_frame_index = f;
                        if tile.destruct_animation < 0 {
                            continue;
                        }
                        let da = tile.destruct_animation as i32;
                        if da >= off {
                            if let Some(anim) = tm.animated_tiles.get((da - off) as usize) {
                                let max = anim.desc.tiles.len() as i32 - 2;
                                tile.destruct_frame_index = (tile.destruct_frame_index as i32).min(max).max(0) as i16;
                                if let Some(t) = anim.desc.tiles.get(tile.destruct_frame_index as usize) {
                                    tile.tile_id = t.tile_id;
                                }
                            }
                        } else if tile.destruct_frame_index >= 1 {
                            tile.destruct_frame_index = 1;
                            tile.tile_id = 0;
                        }
                    }
                    tm.trigger_state = u32::from_le_bytes(*triggers);
                }
            }
        }
        if self.events.len() == lvl.events.layout.len() {
            for (t, &(event, flags, params)) in lvl.events.layout.iter_mut().zip(&self.events) {
                t.event = EventType(event as u16);
                t.event_flags = flags;
                t.event_params = params;
            }
        }
        for rp in &self.players {
            let pos = (rp.checkpoint_pos.0 as i32, rp.checkpoint_pos.1 as i32, 0);
            let id = Player::spawn(lvl, rp.ty, rp.index.max(0) as usize, pos);
            let Some(p) = lvl.actor(id).and_then(|a| a.as_any().downcast_mut::<Player>()) else { continue };
            p.player_type_original = rp.ty_original;
            p.lives = rp.lives;
            p.coins = rp.coins;
            p.inventory_checkpoint.coins = rp.coins;
            p.food_eaten = rp.food_eaten;
            p.inventory_checkpoint.food_eaten = rp.food_eaten;
            p.score = rp.score;
            p.gems = rp.gems;
            p.inventory_checkpoint.gems = rp.gems;
            p.gems_total = rp.gems_total;
            p.current_weapon = (rp.current_weapon.max(0) as usize).min(WEAPON_COUNT - 1);
            p.inventory_checkpoint.weapon_ammo = rp.ammo;
            p.inventory_checkpoint.weapon_upgrades = rp.upgrades;
            p.weapon_ammo = rp.ammo;
            p.weapon_upgrades = rp.upgrades;
            if p.weapon_ammo[p.current_weapon] == 0 {
                // SetCurrentWeapon(Blaster, Rollback)
                p.current_weapon = 0;
            }
            p.checkpoint_light = rp.checkpoint_light;
            let light = rp.checkpoint_light;
            if let Some(mut a) = lvl.take_actor(id) {
                if let Some(p) = a.as_any().downcast_mut::<Player>() {
                    p.set_ambient_light(lvl, light);
                }
                lvl.put_actor(id, a);
            }
        }
    }

    /// `SaveStateToStream()`
    pub fn write(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.push(0); // session kind: single player / classic local
        o.push(self.is_reforged as u8 | (self.cheats_used as u8) << 1);
        let (episode, level) = self.level_name.split_once('/').unwrap_or(("", &self.level_name));
        for s in [episode, level] {
            let b = &s.as_bytes()[..s.len().min(255)];
            o.push(b.len() as u8);
            o.extend_from_slice(b);
        }
        o.push(self.difficulty);
        put_var(&mut o, self.elapsed_ms_begin);
        o.extend_from_slice(&self.checkpoint_frames.to_le_bytes());
        o.extend_from_slice(&self.water_level.to_le_bytes());
        o.push(self.weather.0);
        o.push(self.weather.1);
        match &self.tiles {
            // (the C++ writes a raw 4-byte -1 here, which its reader, taking a variable integer, misreads; a
            // variable -1 reads back right on both sides)
            None => put_var_i32(&mut o, -1),
            Some((frames, triggers)) => {
                put_var_i32(&mut o, frames.len() as i32);
                for &f in frames {
                    put_var_i32(&mut o, f as i32);
                }
                o.extend_from_slice(triggers);
            }
        }
        put_var_i32(&mut o, self.events.len() as i32);
        for (event, flags, params) in &self.events {
            put_var(&mut o, *event as u64);
            put_var(&mut o, *flags as u64);
            o.extend_from_slice(params);
        }
        o.push(self.players.len() as u8);
        for p in &self.players {
            put_var_i32(&mut o, p.index);
            o.push(p.ty);
            o.push(p.ty_original);
            o.extend_from_slice(&p.checkpoint_pos.0.to_le_bytes());
            o.extend_from_slice(&p.checkpoint_pos.1.to_le_bytes());
            o.extend_from_slice(&p.checkpoint_light.to_le_bytes());
            put_var_i32(&mut o, p.lives);
            put_var_i32(&mut o, p.coins);
            put_var_i32(&mut o, p.food_eaten);
            put_var_i32(&mut o, p.score);
            for g in p.gems.iter().chain(&p.gems_total) {
                put_var_i32(&mut o, *g);
            }
            put_var_i32(&mut o, WEAPON_COUNT as i32);
            put_var_i32(&mut o, p.current_weapon);
            for a in p.ammo {
                o.extend_from_slice(&a.to_le_bytes());
            }
            o.extend_from_slice(&p.upgrades);
        }
        let mut file = Vec::new();
        file.extend_from_slice(&SIGNATURE.to_le_bytes());
        file.push(FILE_TYPE);
        file.extend_from_slice(&STATE_VERSION.to_le_bytes());
        file.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&o, 6));
        file
    }

    /// `ResumeStateFromStream()` up to the level: `None` when the file isn't a state this can resume (a local
    /// splitscreen session needs multiplayer)
    pub fn read(data: &[u8]) -> Option<ResumeState> {
        let mut h = Rd { d: data, pos: 0 };
        let signature = u64::from_le_bytes(h.bytes(8)?.try_into().ok()?);
        let file_type = h.u8()?;
        let version = u16::from_le_bytes(h.bytes(2)?.try_into().ok()?);
        if signature != SIGNATURE || file_type != FILE_TYPE || version > STATE_VERSION {
            return None;
        }
        if version == 1 {
            // the compressed and decompressed sizes
            h.var_i32()?;
            h.var_i32()?;
        }
        let body = miniz_oxide::inflate::decompress_to_vec(&data[h.pos..]).ok()?;
        let mut r = Rd { d: &body, pos: 0 };
        if version >= 4 && r.u8()? != 0 {
            return None;
        }
        let flags = r.u8()?;
        let episode = r.string8()?;
        let level = r.string8()?;
        let difficulty = r.u8()?;
        let elapsed_ms_begin = if version >= 3 { r.var(64)? } else { 0 };
        let checkpoint_frames = r.f32()?;
        let water_level = r.f32()?;
        let weather = (r.u8()?, r.u8()?);
        let size = r.var_i32()?;
        let tiles = if size == -1 {
            None
        } else {
            let frames = (0..size.max(0)).map(|_| r.var_i32().map(|v| v as i16)).collect::<Option<Vec<_>>>()?;
            Some((frames, r.bytes(4)?.try_into().ok()?))
        };
        let size = r.var_i32()?;
        let events = (0..size.max(0))
            .map(|_| Some((r.var_u32()?, r.var_u32()?, r.bytes(16)?.try_into().ok()?)))
            .collect::<Option<Vec<_>>>()?;
        let count = r.u8()?;
        let mut players = Vec::new();
        for _ in 0..count {
            let index = r.var_i32()? & 0xff;
            let ty = r.u8()?;
            let ty_original = r.u8()?;
            let checkpoint_pos = (r.f32()?, r.f32()?);
            let checkpoint_light = r.f32()?;
            let lives = r.var_i32()?;
            let coins = r.var_i32()?;
            let food_eaten = r.var_i32()?;
            let score = r.var_i32()?;
            let mut gems = [r.var_i32()?, 0, 0, 0];
            let mut gems_total = [0; 4];
            if version >= 3 {
                for g in &mut gems[1..] {
                    *g = r.var_i32()?;
                }
                for g in &mut gems_total {
                    *g = r.var_i32()?;
                }
            }
            if r.var_i32()? != WEAPON_COUNT as i32 {
                return None;
            }
            let current_weapon = r.var_i32()?;
            let mut ammo = [0u32; WEAPON_COUNT];
            for a in &mut ammo {
                *a = if version >= 5 {
                    u32::from_le_bytes(r.bytes(4)?.try_into().ok()?)
                } else {
                    // 16-bit, `UINT16_MAX` unlimited
                    match u16::from_le_bytes(r.bytes(2)?.try_into().ok()?) {
                        u16::MAX => u32::MAX,
                        v => v as u32,
                    }
                };
            }
            let upgrades = r.bytes(WEAPON_COUNT)?.try_into().ok()?;
            players.push(ResumePlayer {
                index,
                ty,
                ty_original,
                checkpoint_pos,
                checkpoint_light,
                lives,
                coins,
                food_eaten,
                score,
                gems,
                gems_total,
                current_weapon,
                ammo,
                upgrades,
            });
        }
        Some(ResumeState {
            is_reforged: flags & 0x01 != 0,
            cheats_used: flags & 0x02 != 0,
            level_name: format!("{episode}/{level}"),
            difficulty,
            elapsed_ms_begin,
            checkpoint_frames,
            water_level,
            weather,
            tiles,
            events,
            players,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let st = ResumeState {
            is_reforged: true,
            cheats_used: false,
            level_name: "prince/02_castle1n".into(),
            difficulty: 2,
            elapsed_ms_begin: 123_456,
            checkpoint_frames: 4321.5,
            water_level: 8000.0,
            weather: (1, 5),
            tiles: Some((vec![0, 1, -1, 3], [1, 0, 0, 0x80])),
            events: vec![(0, 0, [0; 16]), (89, 0x200, [7; 16])],
            players: vec![ResumePlayer {
                index: 0,
                ty: 1,
                ty_original: 1,
                checkpoint_pos: (320.0, 1000.0),
                checkpoint_light: 0.5,
                lives: 4,
                coins: 2,
                food_eaten: 33,
                score: 15000,
                gems: [1, 2, 3, 4],
                gems_total: [5, 6, 7, 8],
                current_weapon: 2,
                ammo: [u32::MAX, 30, 20, 0, 0, 0, 0, 0, 0, 0],
                upgrades: [1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            }],
        };
        assert_eq!(ResumeState::read(&st.write()), Some(st.clone()));
        let none = ResumeState { tiles: None, ..st };
        assert_eq!(ResumeState::read(&none.write()), Some(none));
    }

    /// A level played a while, saved and resumed: the same state again (the dev game folder's, when it's there)
    #[test]
    fn resume_dev_level() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test/linux-dev");
        if !dir.join("Cache/Episodes/prince/01_castle1.j2l").is_file() {
            return;
        }
        let loader = crate::game::LevelLoader::new(&dir, false);
        let init = crate::game::LevelInit::new_game("prince/01_castle1", 1);
        let mut lvl = loader.start(&init, crate::game::seeded_rng(), 0).unwrap();
        // right (1) and fire (5) for a while
        let input = crate::level::frame::TestInput { spans: vec![(1, 900, (1 << 1) | (1 << 5))], ..Default::default() };
        for _ in 0..900 {
            lvl.run_frame(&input, 1.0);
        }
        let st = ResumeState::read(&ResumeState::from_level(&mut lvl).write()).unwrap();
        assert!(st.events.iter().any(|e| e.0 != 0));
        let mut back = loader.resume(&st, crate::game::seeded_rng(), 0).unwrap();
        assert_eq!(back.elapsed_frames, st.checkpoint_frames);
        let again = ResumeState::from_level(&mut back);
        assert_eq!(again.events, st.events);
        assert_eq!(again.tiles, st.tiles);
        let strip = |p: &ResumePlayer| ResumePlayer { checkpoint_pos: (0.0, 0.0), ..p.clone() };
        assert_eq!(again.players.iter().map(strip).collect::<Vec<_>>(), st.players.iter().map(strip).collect::<Vec<_>>());
        assert_eq!((again.level_name, again.difficulty, again.water_level), (st.level_name.clone(), st.difficulty, st.water_level));
    }
}
