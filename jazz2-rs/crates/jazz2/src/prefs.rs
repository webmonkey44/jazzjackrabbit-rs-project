//! `PreferencesCache`: the options and the episodes' progress, in the C++ game's `Jazz2.config` format
//! (version 17; older files are read as the C++ reads them), so a config can move between the two games.
//!
//! Where it lives: `--config FILE`, else a portable `Jazz2.config` in the game folder when one exists, else
//! `jazz2-extended-rs/Jazz2.config` in the user's config folder (its own, so the C++ game's is never touched).
//! The parts the port does not use yet (the touch layout) are written back as they were read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const SIGNATURE: u64 = 0x2095_A59F_F0BF_BBEF;
/// `ContentFileType::Config`
const FILE_TYPE: u8 = 4;
const FILE_VERSION: u8 = 17;
/// `TouchButtonSlot::Count` entries of 6 bytes
const TOUCH_BYTES: usize = 7 * 6;
/// `sizeof(EpisodeContinuationState)` (with its padding; 84 bytes are written)
const STATE_SIZE: u16 = 96;
/// `LegacyEpisodeContinuationStateSize` (16-bit ammo)
const LEGACY_STATE_SIZE: u16 = 72;
const WEAPON_COUNT: usize = 10;

#[allow(dead_code)]
pub mod opt {
    pub const ENABLE_FULLSCREEN: u64 = 0x01;
    pub const SHOW_PERFORMANCE_METRICS: u64 = 0x02;
    pub const KEEP_ASPECT_RATIO_IN_CINEMATICS: u64 = 0x04;
    pub const SHOW_PLAYER_TRAILS: u64 = 0x08;
    pub const LOW_WATER_QUALITY: u64 = 0x10;
    pub const UNALIGNED_VIEWPORT: u64 = 0x20;
    pub const PREFER_VERTICAL_SPLITSCREEN: u64 = 0x40;
    pub const PREFER_ZOOM_OUT: u64 = 0x80;
    pub const ENABLE_REFORGED_GAMEPLAY: u64 = 0x100;
    pub const ENABLE_LEDGE_CLIMB: u64 = 0x200;
    pub const ENABLE_WEAPON_WHEEL: u64 = 0x400;
    pub const ENABLE_RGB_LIGHTS: u64 = 0x800;
    pub const ALLOW_UNSIGNED_SCRIPTS: u64 = 0x1000;
    pub const USE_NATIVE_BACK_BUTTON: u64 = 0x2000;
    pub const ENABLE_DISCORD_INTEGRATION: u64 = 0x4000;
    pub const SHOW_WEAPON_WHEEL_AMMO_COUNT: u64 = 0x8000;
    pub const TUTORIAL_COMPLETED: u64 = 0x10000;
    pub const SET_LANGUAGE: u64 = 0x20000;
    pub const RESUME_ON_START: u64 = 0x40000;
    pub const ENABLE_REFORGED_HUD: u64 = 0x100000;
    pub const ENABLE_REFORGED_MAIN_MENU: u64 = 0x200000;
    pub const TOGGLE_RUN_ACTION: u64 = 0x400000;
    pub const ALLOW_CHEATS: u64 = 0x1000000;
    pub const BACKGROUND_DITHERING: u64 = 0x2000000;
    pub const PLAYSTATION_EXTENDED_SUPPORT: u64 = 0x4000000;
    pub const SWITCH_TO_NEW_WEAPON: u64 = 0x8000000;
    pub const ENABLE_CONTINUOUS_JUMP: u64 = 0x10000000;
    pub const BLUR_EFFECTS: u64 = 0x20000000;
    pub const ENABLE_TOUCH_JOYSTICK: u64 = 0x40000000;
    pub const ENABLE_TOUCH_VIBRATION: u64 = 0x80000000;
    pub const SHOW_MINIMAP: u64 = 0x100000000;
    pub const EXTENDED_AMMO_LIMIT: u64 = 0x200000000;
    // Extended: the JJ1 look (drawing only, from the JJ1 folder: `crate::jj1files`)
    pub const JJ1_CHARACTER: u64 = 0x0100000000000000;
    pub const JJ1_HUD: u64 = 0x0200000000000000;
    // Extended: the optional game modes take the top bits, clear of any upstream option (`jazz2_core::level::game_mode`)
    pub const UNLIMITED_LIVES_MODE: u64 = 0x0400000000000000;
    pub const SPAWN_PROTECTION_MODE: u64 = 0x0800000000000000;
    pub const DEFLECT_PROJECTILES_MODE: u64 = 0x1000000000000000;
    pub const AMMO_RETENTION_MODE: u64 = 0x2000000000000000;
    pub const FLY_EVERYWHERE_MODE: u64 = 0x4000000000000000;
    pub const UNDERWATER_MODE: u64 = 0x8000000000000000;
}

/// `EpisodeContinuationFlags`
pub const EPISODE_COMPLETED: u8 = 0x01;
pub const EPISODE_CHEATS_USED: u8 = 0x02;

/// `EpisodeContinuationState`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EpisodeState {
    pub flags: u8,
    /// difficulty in the low 4 bits, player type in the high 4
    pub difficulty_and_player_type: u8,
    pub lives: u8,
    pub unused1: u8,
    pub score: i32,
    pub unused2: u16,
    pub elapsed_ms: u64,
    pub gems: [i32; 4],
    pub ammo: [u32; WEAPON_COUNT],
    pub weapon_upgrades: [u8; WEAPON_COUNT],
}

/// `EpisodeContinuationStateWithLevel`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EpisodeContinue {
    pub level_name: String,
    pub state: EpisodeState,
}

#[derive(Clone, Debug)]
pub struct Prefs {
    pub path: PathBuf,
    /// `FirstRun`: there was no config to read
    pub first_run: bool,
    /// the `BoolOptions` bits
    pub options: u64,
    pub language: [u8; 6],
    pub unlocked_episodes: u32,
    pub rescale_mode: u8,
    pub master_volume: f32,
    pub sfx_volume: f32,
    pub music_volume: f32,
    pub gamepad_button_labels: u8,
    pub gamepad_rumble: u8,
    /// `EpisodeEndOverwriteMode`: 0 always, 1 no cheats only, 2 higher score only
    pub overwrite_episode_end: u8,
    pub unique_player_id: [u8; 16],
    pub player_name: String,
    pub unique_server_id: [u8; 16],
    pub lighting_resolution_percent: u8,
    touch_buttons: Vec<u8>,
    /// per player, per action: the mapping targets (`MappingTarget::Data`)
    pub controls: Vec<Vec<Vec<u32>>>,
    pub episode_end: BTreeMap<String, EpisodeState>,
    pub episode_continue: BTreeMap<String, EpisodeContinue>,
    pub player_fur_color: u32,
    pub player_colors: u8,
    pub rendering_resolution_percent: u8,
    pub particles: u8,
    pub audio_sample_rate: u16,
}

/// Little-endian reads over the inflated body (short reads give zeros, as a failed `ReadValue` does)
struct Rd<'a> {
    d: &'a [u8],
    p: usize,
}

impl Rd<'_> {
    fn bytes(&mut self, n: usize) -> &[u8] {
        let s = self.p.min(self.d.len());
        let e = (self.p + n).min(self.d.len());
        self.p += n;
        &self.d[s..e]
    }
    fn u8(&mut self) -> u8 {
        self.bytes(1).first().copied().unwrap_or(0)
    }
    fn le<const N: usize>(&mut self) -> [u8; N] {
        let mut a = [0u8; N];
        let b = self.bytes(N);
        a[..b.len()].copy_from_slice(b);
        a
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.le())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.le())
    }
    fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.le())
    }
    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.le())
    }
    /// `ReadVariableUint32()` (7 bits a byte, low first)
    fn var_u32(&mut self) -> u32 {
        let mut v = 0u32;
        for shift in (0..35).step_by(7) {
            let b = self.u8();
            v |= ((b & 0x7f) as u32) << shift;
            if b & 0x80 == 0 {
                break;
            }
        }
        v
    }
    fn string(&mut self, n: usize) -> String {
        String::from_utf8_lossy(self.bytes(n)).into_owned()
    }
    fn state(&mut self, legacy_ammo: bool) -> EpisodeState {
        let mut s = EpisodeState {
            flags: self.u8(),
            difficulty_and_player_type: self.u8(),
            lives: self.u8(),
            unused1: self.u8(),
            score: self.i32(),
            unused2: self.u16(),
            elapsed_ms: self.u64(),
            ..Default::default()
        };
        for g in &mut s.gems {
            *g = self.i32();
        }
        for a in &mut s.ammo {
            *a = if legacy_ammo {
                match self.u16() {
                    u16::MAX => u32::MAX,
                    v => v as u32,
                }
            } else {
                self.u32()
            };
        }
        for u in &mut s.weapon_upgrades {
            *u = self.u8();
        }
        s
    }
}

fn write_state(o: &mut Vec<u8>, s: &EpisodeState) {
    o.extend_from_slice(&[s.flags, s.difficulty_and_player_type, s.lives, s.unused1]);
    o.extend_from_slice(&s.score.to_le_bytes());
    o.extend_from_slice(&s.unused2.to_le_bytes());
    o.extend_from_slice(&s.elapsed_ms.to_le_bytes());
    for g in &s.gems {
        o.extend_from_slice(&g.to_le_bytes());
    }
    for a in &s.ammo {
        o.extend_from_slice(&a.to_le_bytes());
    }
    o.extend_from_slice(&s.weapon_upgrades);
}

/// Bytes that differ from run to run (the UUIDs of a fresh config): the clock and the address of a local
fn fresh_uuid() -> [u8; 16] {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let local = 0u8;
    let mut x = (t as u64) ^ ((&local as *const u8 as u64).rotate_left(32)) ^ 0x9E37_79B9_7F4A_7C15;
    let mut out = [0u8; 16];
    for b in out.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = (x >> 24) as u8;
    }
    // version 4, variant 1
    out[6] = (out[6] & 0x0f) | 0x40;
    out[8] = (out[8] & 0x3f) | 0x80;
    out
}

/// The user's config folder for the port (`$XDG_CONFIG_HOME` or `~/.config`, `%APPDATA%` on Windows)
fn user_config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("jazz2-extended-rs"));
    }
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(x).join("jazz2-extended-rs"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("jazz2-extended-rs"))
}

impl Prefs {
    /// The static initialisers' defaults
    pub fn defaults(path: PathBuf) -> Prefs {
        use opt::*;
        Prefs {
            path,
            first_run: true,
            options: SHOW_PLAYER_TRAILS
                | SHOW_MINIMAP
                | PREFER_ZOOM_OUT
                | BACKGROUND_DITHERING
                | BLUR_EFFECTS
                | ENABLE_REFORGED_GAMEPLAY
                | ENABLE_REFORGED_HUD
                | ENABLE_REFORGED_MAIN_MENU
                | ENABLE_CONTINUOUS_JUMP
                | ENABLE_LEDGE_CLIMB
                | ENABLE_WEAPON_WHEEL
                | SWITCH_TO_NEW_WEAPON
                | ENABLE_RGB_LIGHTS
                | ALLOW_UNSIGNED_SCRIPTS
                | ENABLE_TOUCH_VIBRATION
                | ENABLE_DISCORD_INTEGRATION,
            language: [0; 6],
            unlocked_episodes: 0,
            rescale_mode: 0,
            master_volume: 0.7,
            sfx_volume: 0.8,
            music_volume: 0.4,
            gamepad_button_labels: 0,
            gamepad_rumble: 1,
            overwrite_episode_end: 0,
            unique_player_id: fresh_uuid(),
            player_name: std::env::var("USER").or_else(|_| std::env::var("USERNAME")).unwrap_or_default(),
            unique_server_id: fresh_uuid(),
            lighting_resolution_percent: 100,
            touch_buttons: Vec::new(),
            controls: crate::controls::defaults(),
            episode_end: BTreeMap::new(),
            episode_continue: BTreeMap::new(),
            player_fur_color: 0,
            player_colors: 2, // `PlayerColorMode::AllLocalPlayers`
            rendering_resolution_percent: 100,
            particles: 2,
            audio_sample_rate: 0,
        }
    }

    /// Where the config is: `explicit`, a portable one in `game_dir`, or the user's
    pub fn locate(explicit: Option<&Path>, game_dir: &Path) -> PathBuf {
        if let Some(p) = explicit {
            return p.to_path_buf();
        }
        let portable = game_dir.join("Jazz2.config");
        if portable.is_file() {
            return portable;
        }
        user_config_dir().map(|d| d.join("Jazz2.config")).unwrap_or(portable)
    }

    /// `PreferencesCache::Initialize()`: the file at `path`, or the defaults when it is missing, too new or
    /// corrupted
    pub fn load(path: PathBuf) -> Prefs {
        let mut p = Prefs::defaults(path);
        let Ok(file) = std::fs::read(&p.path) else { return p };
        if file.len() <= 18 {
            return p;
        }
        let sig = u64::from_le_bytes(file[0..8].try_into().unwrap_or([0; 8]));
        let (ty, version) = (file[8], file[9]);
        if sig != SIGNATURE || ty != FILE_TYPE || version > FILE_VERSION {
            eprintln!("{}: not a config the game can read, using the defaults", p.path.display());
            return p;
        }
        let body = if version == 1 { &file[18..] } else { &file[10..] };
        let Ok(data) = miniz_oxide::inflate::decompress_to_vec(body) else {
            eprintln!("{}: corrupted, using the defaults", p.path.display());
            return p;
        };
        p.first_run = false;
        let mut r = Rd { d: &data, p: 0 };
        use opt::*;
        let b = r.u64();
        let defaults = p.options;
        // what this version of the file knows; the rest keeps its default
        let mut known = !0u64;
        if version < 3 {
            known &= !(ENABLE_REFORGED_HUD | ENABLE_REFORGED_MAIN_MENU);
        }
        if version < 7 {
            known &= !(ALLOW_CHEATS | PLAYSTATION_EXTENDED_SUPPORT | SWITCH_TO_NEW_WEAPON);
        }
        if version < 12 {
            known &= !ENABLE_CONTINUOUS_JUMP;
        }
        if version < 13 {
            known &= !BLUR_EFFECTS;
        }
        if version < 15 {
            known &= !(SHOW_MINIMAP | EXTENDED_AMMO_LIMIT);
        }
        p.options = (b & known) | (defaults & !known);
        if b & ENABLE_WEAPON_WHEEL == 0 {
            p.options &= !SHOW_WEAPON_WHEEL_AMMO_COUNT;
        }
        if b & SET_LANGUAGE != 0 {
            p.language.copy_from_slice(&r.le::<6>());
        }
        p.unlocked_episodes = r.u32();
        p.rescale_mode = r.u8();
        p.master_volume = r.u8() as f32 / 255.0;
        p.sfx_volume = r.u8() as f32 / 255.0;
        p.music_volume = r.u8() as f32 / 255.0;
        if version < 14 {
            r.u32();
        }
        if version >= 5 {
            p.gamepad_button_labels = r.u8();
        }
        if version >= 6 {
            p.gamepad_rumble = r.u8();
        }
        if version >= 7 {
            p.overwrite_episode_end = r.u8();
        }
        if version >= 10 {
            p.unique_player_id = r.le();
            let n = r.var_u32() as usize;
            p.player_name = r.string(n);
        }
        if version >= 11 {
            p.unique_server_id = r.le();
        }
        if version >= 13 {
            p.lighting_resolution_percent = r.u8().clamp(10, 100);
        }
        if version >= 14 {
            p.touch_buttons = r.bytes(TOUCH_BYTES).to_vec();
        }
        if version >= 4 {
            let players = r.u8() as usize;
            let actions = r.u8() as usize;
            let mut all = Vec::new();
            for _ in 0..players {
                let mut pm = Vec::new();
                for _ in 0..actions {
                    let n = r.u8() as usize;
                    pm.push((0..n).map(|_| r.u32()).collect());
                }
                all.push(pm);
            }
            // mappings older than version 9 are reset
            if version >= 9 {
                p.controls = crate::controls::from_config(&all);
            }
        } else {
            let n = r.u8() as usize;
            r.bytes(n * 4);
        }
        let size = r.u16();
        let count = r.u16();
        for _ in 0..count {
            let n = r.u8() as usize;
            let name = r.string(n);
            let state = if size == LEGACY_STATE_SIZE || size == STATE_SIZE {
                r.state(size == LEGACY_STATE_SIZE)
            } else {
                r.bytes(size as usize);
                EpisodeState { flags: EPISODE_COMPLETED, ..Default::default() }
            };
            p.episode_end.insert(name, state);
        }
        let size = r.u16();
        let count = r.u16();
        for _ in 0..count {
            let n = r.u8() as usize;
            let name = r.string(n);
            let n = r.u8() as usize;
            if size == LEGACY_STATE_SIZE || size == STATE_SIZE {
                let level_name = r.string(n);
                let state = r.state(size == LEGACY_STATE_SIZE);
                p.episode_continue.insert(name, EpisodeContinue { level_name, state });
            } else {
                r.bytes(n + size as usize);
            }
        }
        if version >= 15 {
            p.player_fur_color = r.u32();
            p.player_colors = r.u8();
        }
        if version >= 16 {
            p.rendering_resolution_percent = r.u8().clamp(25, 100);
            let particles = r.u8();
            if particles <= 3 {
                p.particles = particles;
            }
            let rate = r.u16();
            if rate == 0 || (8000..=48000).contains(&rate) {
                p.audio_sample_rate = rate;
            }
        }
        p
    }

    /// `PreferencesCache::Save()`
    pub fn save(&mut self) -> Result<(), String> {
        self.first_run = false;
        let mut o = Vec::new();
        let mut b = self.options & !opt::SET_LANGUAGE;
        if self.language[0] != 0 {
            b |= opt::SET_LANGUAGE;
        }
        o.extend_from_slice(&b.to_le_bytes());
        if self.language[0] != 0 {
            o.extend_from_slice(&self.language);
        }
        o.extend_from_slice(&self.unlocked_episodes.to_le_bytes());
        o.push(self.rescale_mode);
        for v in [self.master_volume, self.sfx_volume, self.music_volume] {
            o.push((v.clamp(0.0, 1.0) * 255.0) as u8);
        }
        o.push(self.gamepad_button_labels);
        o.push(self.gamepad_rumble);
        o.push(self.overwrite_episode_end);
        o.extend_from_slice(&self.unique_player_id);
        let mut n = self.player_name.len() as u32;
        loop {
            let byte = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                o.push(byte);
                break;
            }
            o.push(byte | 0x80);
        }
        o.extend_from_slice(self.player_name.as_bytes());
        o.extend_from_slice(&self.unique_server_id);
        o.push(self.lighting_resolution_percent);
        if self.touch_buttons.len() == TOUCH_BYTES {
            o.extend_from_slice(&self.touch_buttons);
        } else {
            // `ResetTouchButtons()`'s layout is not ported: a neutral one (anchors and offsets 0, scale 1)
            for _ in 0..7 {
                o.extend_from_slice(&[0, 0, 0, 0, ((1.0f32 - 0.5) / 2.5 * 255.0) as u8, 0]);
            }
        }
        // the C++ game reads zero players as "keep the default controls"
        o.push(self.controls.len() as u8);
        o.push(self.controls.first().map_or(0, |p| p.len()) as u8);
        for pm in &self.controls {
            for m in pm {
                o.push(m.len() as u8);
                for t in m {
                    o.extend_from_slice(&t.to_le_bytes());
                }
            }
        }
        o.extend_from_slice(&STATE_SIZE.to_le_bytes());
        o.extend_from_slice(&(self.episode_end.len() as u16).to_le_bytes());
        for (name, s) in &self.episode_end {
            o.push(name.len() as u8);
            o.extend_from_slice(name.as_bytes());
            write_state(&mut o, s);
        }
        o.extend_from_slice(&STATE_SIZE.to_le_bytes());
        o.extend_from_slice(&(self.episode_continue.len() as u16).to_le_bytes());
        for (name, c) in &self.episode_continue {
            o.push(name.len() as u8);
            o.extend_from_slice(name.as_bytes());
            o.push(c.level_name.len() as u8);
            o.extend_from_slice(c.level_name.as_bytes());
            write_state(&mut o, &c.state);
        }
        o.extend_from_slice(&self.player_fur_color.to_le_bytes());
        o.push(self.player_colors);
        o.push(self.rendering_resolution_percent);
        o.push(self.particles);
        o.extend_from_slice(&self.audio_sample_rate.to_le_bytes());

        let mut file = SIGNATURE.to_le_bytes().to_vec();
        file.push(FILE_TYPE);
        file.push(FILE_VERSION);
        file.extend_from_slice(&miniz_oxide::deflate::compress_to_vec(&o, 6));
        if let Some(d) = self.path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        std::fs::write(&self.path, file).map_err(|e| format!("{}: {e}", self.path.display()))
    }

    /// The values the running game reads
    /// `PreferencesCache::Language` as text
    pub fn language_id(&self) -> String {
        let n = self.language.iter().position(|&b| b == 0).unwrap_or(self.language.len());
        String::from_utf8_lossy(&self.language[..n]).into_owned()
    }

    /// `PreferencesCache::Language = id` (at most 5 bytes, NUL-padded)
    pub fn set_language(&mut self, id: &str) {
        self.language = [0; 6];
        let b = id.as_bytes();
        let n = b.len().min(5);
        self.language[..n].copy_from_slice(&b[..n]);
    }

    /// A file in the config's directory (`PreferencesCache::GetDirectory()`)
    pub fn sibling(&self, name: &str) -> PathBuf {
        self.path.parent().map(|d| d.join(name)).unwrap_or_else(|| PathBuf::from(name))
    }

    /// `HasResumableState()`
    pub fn has_resumable_state(&self) -> bool {
        self.sibling(jazz2_core::resume::STATE_FILE_NAME).is_file()
    }

    pub fn game_prefs(&self) -> jazz2_core::level::GamePrefs {
        jazz2_core::level::GamePrefs {
            continuous_jump: self.has(opt::ENABLE_CONTINUOUS_JUMP),
            ledge_climb: self.has(opt::ENABLE_LEDGE_CLIMB),
            toggle_run: self.has(opt::TOGGLE_RUN_ACTION),
            switch_to_new_weapon: self.has(opt::SWITCH_TO_NEW_WEAPON),
            extended_ammo_limit: self.has(opt::EXTENDED_AMMO_LIMIT),
            weapon_wheel: if !self.has(opt::ENABLE_WEAPON_WHEEL) {
                0
            } else if self.has(opt::SHOW_WEAPON_WHEEL_AMMO_COUNT) {
                2
            } else {
                1
            },
            show_player_trails: self.has(opt::SHOW_PLAYER_TRAILS),
        }
    }

    /// Extended: the game modes the next level starts with (`PreferencesCache::GetGameModes()`)
    pub fn game_modes(&self) -> u64 {
        self.options & jazz2_core::level::game_mode::ALL
    }

    pub fn has(&self, bit: u64) -> bool {
        self.options & bit != 0
    }

    pub fn set(&mut self, bit: u64, on: bool) {
        if on {
            self.options |= bit;
        } else {
            self.options &= !bit;
        }
    }

    /// `GetEpisodeEnd()`
    pub fn episode_end(&self, name: &str) -> Option<&EpisodeState> {
        self.episode_end.get(name)
    }

    /// `GetEpisodeContinue()`
    pub fn episode_continue(&self, name: &str) -> Option<&EpisodeContinue> {
        self.episode_continue.get(name)
    }

    /// `RemoveEpisodeContinue()`
    pub fn remove_episode_continue(&mut self, name: &str) {
        if self.episode_continue.remove(name).is_some() {
            if let Err(e) = self.save() {
                eprintln!("saving the config: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let dir = std::env::temp_dir().join(format!("jazz2-prefs-test-{}", std::process::id()));
        let path = dir.join("Jazz2.config");
        let mut p = Prefs::defaults(path.clone());
        p.music_volume = 0.6;
        p.player_name = "someone".into();
        p.episode_end.insert(
            "prince".into(),
            EpisodeState { flags: EPISODE_COMPLETED, lives: 3, score: 1234, ammo: [7; 10], ..Default::default() },
        );
        p.episode_continue.insert(
            "rescue".into(),
            EpisodeContinue { level_name: "03_rescue3".into(), state: EpisodeState { lives: 5, ..Default::default() } },
        );
        p.save().unwrap();
        let q = Prefs::load(path);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!q.first_run);
        assert_eq!(q.options, p.options);
        assert_eq!((q.music_volume * 255.0).round(), (0.6f32 * 255.0).floor());
        assert_eq!(q.player_name, "someone");
        assert_eq!(q.unique_player_id, p.unique_player_id);
        assert_eq!(q.episode_end, p.episode_end);
        assert_eq!(q.episode_continue, p.episode_continue);
    }
}
