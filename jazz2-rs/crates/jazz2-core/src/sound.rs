//! What the game asks of its audio: `ActorBase::PlaySfx()`, `Player::PlayPlayerSfx()`,
//! `LevelHandler::PlayCommonSfx()` and what the actors then do with the `AudioBufferPlayer` they get back.
//!
//! Headless the C++ loads no samples, so every `PlaySfx()` returns `nullptr` and the game logic runs the
//! "no sound" branches. The port always runs those branches (lockstep needs it); when the game has audio,
//! the same calls also leave commands here for the platform to play. Nothing here feeds back into the game:
//! a handle is only ever used to send further commands, so the logic is the same with sound on or off.
//!
//! What the platform does differently from the C++ windowed build: when a sound has several samples, the
//! C++ picks one with the level's `Random()`, which the headless oracle never draws. The platform picks with
//! its own generator, so the level's sequence stays the headless one.

use crate::actors::Vec2;

/// An `AudioBufferPlayer` the game holds on to
pub type SoundId = u32;

/// Where a sound's samples are described
#[derive(Clone, Debug, PartialEq)]
pub enum SoundSet {
    /// the actor's metadata (by path)
    Metadata(String),
    /// `_commonResources` (`Common/Scenery`)
    Common,
    /// a script's own sample (`jjSampleLoad()`): the file's full path
    File(std::path::PathBuf),
    /// a stock sample a script names (`jjSample(SOUND::...)`): its converted file under `Animations/`
    Content(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SoundCmd {
    /// `LevelHandler::PlaySfx()`: `pos` in pixels (`relative`: around the listener, as `PlayPlayerSfx()`'s
    /// zero); `pitch` is already lowered under water
    Play { id: SoundId, set: SoundSet, key: String, pos: Vec2, relative: bool, gain: f32, pitch: f32 },
    Stop(SoundId),
    Pause(SoundId),
    /// `play()` again: from the start when stopped, from where it was when paused
    Resume(SoundId),
    Position(SoundId, Vec2),
    Looping(SoundId, bool),
    Gain(SoundId, f32),
    Pitch(SoundId, f32),
    /// played at so many samples a second (over the sample's own rate, on top of the pitch)
    Rate(SoundId, i32),
    /// another music file (`jjMusicLoad()`)
    Music(String),
    /// `jjMusicStop()` 0, `jjMusicPlay()` 1 (from the start when stopped), `jjMusicPause()` 2, `jjMusicResume()` 3
    MusicControl(u8),
    /// `jjSetModPosition()`: order, row, whether the song starts over first
    ModPosition(i32, i32, bool),
    /// `jjSetModSpeed()`
    ModSpeed(i32),
    /// `jjSetModTempo()`
    ModTempo(i32),
    /// `jjSlideModChannelVolume()`: channel, volume (1 is the module's own), milliseconds of music
    ModChannelVolume(i32, f32, i32),
}

/// `PreferencesCache::MasterVolume * SfxVolume` (the defaults)
pub const SFX_VOLUME: f32 = 0.7 * 0.8;

/// The commands of the frames run since the platform last took them
#[derive(Debug)]
pub struct SoundQueue {
    /// off (the default) for lockstep and headless runs: nothing is recorded
    pub enabled: bool,
    next: SoundId,
    pub cmds: Vec<SoundCmd>,
    /// the held sounds still playing (the platform keeps it up to date; `isPlaying()`)
    pub playing: std::collections::HashSet<SoundId>,
    /// for the draws only a live sound makes (never the level's `Random()`)
    rng: u32,
    /// where a script's samples are looked for (`OpenScriptFile()`: `Content/`, then `Source/`)
    pub script_dirs: Vec<std::path::PathBuf>,
    /// The folder of the level's script, searched after `Content/` and before `Source/` (Extended)
    pub level_dir: Option<std::path::PathBuf>,
    /// the module music's order, row, speed and tempo, as the platform last saw them (-1 for no module, as in
    /// headless runs)
    pub module_pos: (i32, i32, i32, i32),
}

impl Default for SoundQueue {
    fn default() -> Self {
        SoundQueue {
            enabled: false,
            next: 0,
            cmds: Vec::new(),
            playing: Default::default(),
            rng: 0,
            script_dirs: Vec::new(),
            level_dir: None,
            module_pos: (-1, -1, -1, -1),
        }
    }
}

impl SoundQueue {
    /// Asks the module music for a change (`jjSetModPosition()`...); what the scripts read shows it at once, as
    /// JJ2+ does. Nothing without a module.
    pub fn module(&mut self, cmd: SoundCmd) {
        if !self.enabled || self.module_pos.0 < 0 {
            return;
        }
        match cmd {
            SoundCmd::ModPosition(o, r, _) => {
                self.module_pos.0 = o;
                self.module_pos.1 = r;
            }
            SoundCmd::ModSpeed(s) => self.module_pos.2 = s,
            SoundCmd::ModTempo(t) => self.module_pos.3 = t,
            _ => {}
        }
        self.cmds.push(cmd);
    }

    /// `BeginPlayMusic()` from a script; `false` as the C++ returns
    /// `jjMusicStop()`/`Play()`/`Pause()`/`Resume()` (`SoundCmd::MusicControl`)
    pub fn music_control(&mut self, c: u8) {
        if self.enabled {
            self.cmds.push(SoundCmd::MusicControl(c));
        }
    }

    pub fn music(&mut self, path: &str) -> bool {
        if self.enabled {
            self.cmds.push(SoundCmd::Music(path.to_string()));
        }
        false
    }

    /// Records a play; `None` when sound is off or the set has no such sound (the C++ `nullptr`)
    #[allow(clippy::too_many_arguments)]
    pub fn play(&mut self, set: SoundSet, known: bool, key: &str, pos: Vec2, relative: bool, gain: f32, pitch: f32, water_level: f32) -> Option<SoundId> {
        if !self.enabled || !known {
            return None;
        }
        self.next = self.next.wrapping_add(1).max(1);
        let id = self.next;
        // under water: a lower pitch (and a low-pass the SDL mixer leaves out)
        let pitch = if pos.y >= water_level { pitch * 0.7 } else { pitch };
        self.cmds.push(SoundCmd::Play { id, set, key: key.to_string(), pos, relative, gain: gain * SFX_VOLUME, pitch });
        Some(id)
    }

    /// `OpenScriptFile(name)` for a sample (`jjSampleLoad()`): the file, if one of the script folders has it. A
    /// name that is absolute or climbs out with `..` is refused (`IsScriptFileNameSafe()`).
    pub fn script_file(&self, name: &str) -> Option<std::path::PathBuf> {
        let p = std::path::Path::new(name);
        if name.is_empty() || p.is_absolute() || name.split(['/', '\\']).any(|s| s == "..") {
            return None;
        }
        // (test hook: `JAZZ2_INCLUDE_DIR=DIR` is searched first)
        let test = std::env::var_os("JAZZ2_INCLUDE_DIR").map(std::path::PathBuf::from);
        // `Content/`, the level script's folder, then `Source/`
        let (first, rest) = self.script_dirs.split_at(self.script_dirs.len().min(1));
        test.iter().chain(first).chain(&self.level_dir).chain(rest).filter_map(|d| crate::content::import::find_ci(d, name)).find(|f| f.is_file())
    }

    /// A command on a held sound (nothing without one)
    pub fn send(&mut self, cmd: impl FnOnce(SoundId) -> SoundCmd, id: Option<SoundId>) {
        if let (true, Some(id)) = (self.enabled, id) {
            self.cmds.push(cmd(id));
        }
    }

    /// A `FastFloat(lo, hi)` the C++ draws only with a sound playing (so headless never): from here instead
    pub fn random_float(&mut self, lo: f32, hi: f32) -> f32 {
        if self.rng == 0 {
            self.rng = 0x9e37_79b9;
        }
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        lo + (hi - lo) * (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    /// `->isPlaying()` (false without a handle)
    pub fn is_playing(&self, id: Option<SoundId>) -> bool {
        id.is_some_and(|id| self.playing.contains(&id) || self.cmds.iter().any(|c| matches!(c, SoundCmd::Play { id: i, .. } if *i == id)))
    }

    /// `->stop()` and dropping the handle
    pub fn stop(&mut self, id: &mut Option<SoundId>) {
        self.send(SoundCmd::Stop, id.take());
    }
}
