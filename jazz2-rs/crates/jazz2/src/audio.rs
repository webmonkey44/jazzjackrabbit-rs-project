//! The sound effects: nCine's SDL backend (`SdlAudioDevice`), a software mixer of 32 voices at 44.1 kHz
//! stereo, with OpenAL's positional model (`AudioMixer::ComputeStereoGains()`) and the player's near-field
//! smoothing (`IAudioPlayer::getAdjustedPosition()`). The listener is the camera.
//!
//! The game logic leaves [`SoundCmd`]s in `Level::sound`; [`Audio::apply`] takes them each frame. The
//! samples (`Animations/<path>`, 8- or 16-bit PCM WAV) are read the first time something plays them, as the
//! C++ `ContentResolver::ResolveSound()` does.

use jazz2_core::actors::Vec2;
use jazz2_core::level::Level;
use jazz2_core::sound::{SoundCmd, SoundId, SoundSet};
use sdl2::audio::{AudioCallback, AudioDevice, AudioSpecDesired};
use std::collections::HashMap;
use std::sync::Arc;

/// `IAudioDevice::LengthToPhysical`, `ReferenceDistance`, `MaxDistance`
const LENGTH_TO_PHYSICAL: f32 = 1.0 / 100.0;
const REFERENCE_DISTANCE: f32 = 200.0 * LENGTH_TO_PHYSICAL;
const MAX_DISTANCE: f32 = 900.0 * LENGTH_TO_PHYSICAL;
/// `SdlAudioDevice::MaxSources`, `BlockFrames`
const MAX_SOURCES: usize = 32;
const BLOCK_FRAMES: u16 = 1024;

/// A decoded sample: 16-bit frames (8-bit ones re-centred and shifted up, as the backend's upload does)
pub struct Sample {
    freq: i32,
    channels: usize,
    data: Vec<i16>,
}

impl Sample {
    fn frames(&self) -> usize {
        self.data.len() / self.channels
    }

    /// A PCM WAV file (the chunks are walked, where `AudioLoaderWav` takes the canonical 44-byte header)
    pub fn from_wav(d: &[u8]) -> Option<Sample> {
        if d.len() < 12 || &d[0..4] != b"RIFF" || &d[8..12] != b"WAVE" {
            return None;
        }
        let (mut fmt, mut data) = (None, None);
        let mut at = 12;
        while at + 8 <= d.len() {
            let len = u32::from_le_bytes(d[at + 4..at + 8].try_into().ok()?) as usize;
            let body = &d[at + 8..(at + 8 + len).min(d.len())];
            match &d[at..at + 4] {
                b"fmt " if body.len() >= 16 => fmt = Some(body),
                b"data" => data = Some(body),
                _ => {}
            }
            at += 8 + len + (len & 1);
        }
        let (fmt, data) = (fmt?, data?);
        let channels = u16::from_le_bytes([fmt[2], fmt[3]]) as usize;
        let freq = u32::from_le_bytes(fmt[4..8].try_into().ok()?) as i32;
        let bits = u16::from_le_bytes([fmt[14], fmt[15]]);
        if !(1..=2).contains(&channels) || freq <= 0 {
            return None;
        }
        let data: Vec<i16> = match bits {
            8 => data
                .iter()
                .map(|&b| ((b as i32 - 128) << 8) as i16)
                .collect(),
            16 => data
                .chunks_exact(2)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect(),
            _ => return None,
        };
        let s = Sample {
            freq,
            channels,
            data,
        };
        (s.frames() > 0).then_some(s)
    }
}

#[derive(Default)]
struct Voice {
    id: SoundId,
    sample: Option<Arc<Sample>>,
    /// 32.32 frames
    cursor: i64,
    playing: bool,
    paused: bool,
    looping: bool,
    relative: bool,
    gain: f32,
    pitch: f32,
    /// the adjusted position, in physical units
    position: [f32; 3],
}

/// The music playing: a JJ1 song or a module (J2B), as `AudioStreamPlayer` with an `AudioReaderMpt` plays it
pub enum MusicStream {
    Psm(crate::psm::PsmStream),
    Module(ModuleStream),
}

impl MusicStream {
    fn mix_into(&mut self, acc: &mut [i32]) {
        match self {
            MusicStream::Psm(p) => p.mix_into(acc),
            MusicStream::Module(m) => m.mix_into(acc),
        }
    }
}

/// A module rendered at the output rate (`openmpt_module_read_interleaved_stereo`, looping as
/// `setLooping(true)` asks), times the source gain
pub struct ModuleStream {
    module: modplay::Module,
    buf: Vec<i16>,
    /// `MasterVolume * MusicVolume`
    pub gain: f32,
    /// `jjSlideModChannelVolume()`s under way: channel, start (None: where it is when the slide begins), target,
    /// frames in all, frames done
    slides: Vec<(i32, Option<f32>, f32, usize, usize)>,
}

impl ModuleStream {
    pub fn new(mut module: modplay::Module, gain: f32) -> ModuleStream {
        module.set_repeat_count(-1);
        ModuleStream { module, buf: Vec::new(), gain, slides: Vec::new() }
    }

    /// Played once, then silent (a cinematic's music: `setLooping()` isn't called for it)
    pub fn once(mut module: modplay::Module, gain: f32) -> ModuleStream {
        module.set_repeat_count(0);
        ModuleStream { module, buf: Vec::new(), gain, slides: Vec::new() }
    }

    /// A script's change (`jjSetModPosition()`, `jjSetModSpeed()`, `jjSetModTempo()`, `jjSlideModChannelVolume()`)
    fn control(&mut self, cmd: &SoundCmd, out_freq: i32) {
        match *cmd {
            SoundCmd::ModPosition(order, row, reset) => {
                self.module.set_position_order_row(order, row, reset);
            }
            SoundCmd::ModSpeed(s) => self.module.set_speed(s),
            SoundCmd::ModTempo(t) => self.module.set_tempo(t),
            SoundCmd::ModChannelVolume(channel, volume, ms) => {
                if channel >= 0 && channel < self.module.channels() {
                    // (a new slide of a channel replaces the one it had)
                    self.slides.retain(|s| s.0 != channel);
                    let frames = if ms > 0 { (ms as i64 * out_freq as i64 / 1000) as usize } else { 0 };
                    self.slides.push((channel, None, volume, frames, 0));
                }
            }
            _ => {}
        }
    }

    /// Where the song is: order, row, speed, tempo
    fn position(&self) -> (i32, i32, i32, i32) {
        self.module.position()
    }

    /// Moves the slides on by `frames` (JJ2+: at (target - start) / time, stopping at 0 or 1 even if the target is
    /// beyond them)
    fn step_slides(&mut self, frames: usize) {
        let module = &mut self.module;
        self.slides.retain_mut(|(channel, from, to, total, done)| {
            let from = *from.get_or_insert_with(|| module.channel_volume(*channel));
            *done = (*done + frames).min(*total);
            let mut v = if *total > 0 { from + (*to - from) * (*done as f32 / *total as f32) } else { *to };
            let mut finished = *done >= *total;
            if v <= 0.0 || v >= 1.0 {
                v = v.clamp(0.0, 1.0);
                finished = true;
            }
            module.set_channel_volume(*channel, v);
            !finished
        });
    }

    /// Adds `acc.len() / 2` stereo frames into `acc`
    fn mix_into(&mut self, acc: &mut [i32]) {
        self.buf.clear();
        self.buf.resize(acc.len(), 0);
        let mut done = 0;
        while done < acc.len() / 2 {
            // (a slide moves in steps of 512 frames, about 12 ms)
            let mut end = acc.len();
            if !self.slides.is_empty() {
                let step = (acc.len() / 2 - done).min(512);
                self.step_slides(step);
                end = (done + step) * 2;
            }
            let n = self.module.read_i16(&mut self.buf[done * 2..end]);
            if n == 0 {
                // the song ended anyway (looping keeps it going, so only a broken module gets here)
                break;
            }
            done += n;
        }
        for (a, &s) in acc.iter_mut().zip(&self.buf[..done * 2]) {
            *a += (s as f32 * self.gain) as i32;
        }
    }
}

/// What the SDL audio thread mixes
pub struct Mixer {
    voices: Vec<Voice>,
    /// the listener, in pixels
    listener: Vec2,
    out_freq: i32,
    acc: Vec<i32>,
    /// the music stream (JJ1 songs natively, or a module)
    music: Option<MusicStream>,
    /// `jjMusicPause()`/`jjMusicStop()`: silent where it is; stopped starts over on `jjMusicPlay()`
    music_paused: bool,
    music_stopped: bool,
    /// the configured `MasterVolume * SfxVolume` over the defaults the level's gains carry
    pub sfx_scale: f32,
}

impl Mixer {
    fn voice(&mut self, id: SoundId) -> Option<&mut Voice> {
        self.voices
            .iter_mut()
            .find(|v| v.id == id && v.sample.is_some())
    }

    /// `AudioMixer::ComputeStereoGains()`
    fn gains(&self, v: &Voice) -> (f32, f32) {
        let clamp01 = |x: f32| x.clamp(0.0, 1.0);
        let gain0 = clamp01(v.gain * self.sfx_scale);
        let mut d = v.position;
        if !v.relative {
            d[0] -= self.listener.x * LENGTH_TO_PHYSICAL;
            d[1] -= self.listener.y * -LENGTH_TO_PHYSICAL;
        }
        let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let mut att = 1.0;
        if dist > REFERENCE_DISTANCE {
            att = 1.0
                - (dist.min(MAX_DISTANCE) - REFERENCE_DISTANCE)
                    / (MAX_DISTANCE - REFERENCE_DISTANCE);
        }
        let pan = if dist > 0.0001 {
            clamp01(0.5 + 0.5 * (d[0] / dist))
        } else {
            0.5
        };
        let g = gain0 * att;
        (g * (1.0 - pan).sqrt(), g * pan.sqrt())
    }

    /// `SdlAudioDevice::MixSource()`: false when the voice ran out
    fn mix_voice(&mut self, i: usize, frames: usize) -> bool {
        let (lg, rg) = self.gains(&self.voices[i]);
        let (lq, rq) = ((lg * 32768.0 + 0.5) as i32, (rg * 32768.0 + 0.5) as i32);
        let out_freq = self.out_freq;
        let v = &mut self.voices[i];
        let Some(s) = v.sample.clone() else {
            return false;
        };
        let step = ((s.freq as f64 / out_freq as f64) * v.pitch as f64 * 4294967296.0) as i64;
        let n = s.frames() as i64;
        let end = n << 32;
        let read = |f: i64| {
            let k = f as usize * s.channels;
            let l = s.data[k] as i32;
            (
                l,
                if s.channels == 2 {
                    s.data[k + 1] as i32
                } else {
                    l
                },
            )
        };
        for o in 0..frames {
            while v.cursor >= end {
                if v.looping {
                    v.cursor %= end;
                } else {
                    return false;
                }
            }
            let idx = v.cursor >> 32;
            let frac = ((v.cursor >> 24) & 0xff) as i32;
            let next = if idx + 1 < n { idx + 1 } else { idx };
            let ((l0, r0), (l1, r1)) = (read(idx), read(next));
            let l = l0 + (((l1 - l0) * frac) >> 8);
            let r = r0 + (((r1 - r0) * frac) >> 8);
            self.acc[o * 2] += (l * lq) >> 15;
            self.acc[o * 2 + 1] += (r * rq) >> 15;
            v.cursor += step;
        }
        true
    }
}

impl AudioCallback for Mixer {
    type Channel = i16;

    /// `SdlAudioDevice::MixInto()`
    fn callback(&mut self, out: &mut [i16]) {
        if !self.voices.iter().any(|v| v.playing && !v.paused) && self.music.is_none() {
            out.fill(0);
            return;
        }
        let frames = out.len() / 2;
        self.acc.clear();
        self.acc.resize(out.len(), 0);
        for i in 0..self.voices.len() {
            let v = &self.voices[i];
            if !v.playing || v.paused {
                continue;
            }
            if !self.mix_voice(i, frames) {
                let v = &mut self.voices[i];
                v.playing = false;
                v.cursor = 0;
            }
        }
        if let Some(m) = self.music.as_mut().filter(|_| !self.music_paused) {
            m.mix_into(&mut self.acc);
        }
        for (o, a) in out.iter_mut().zip(&self.acc) {
            *o = (*a).clamp(-32768, 32767) as i16;
        }
    }
}

/// `IAudioPlayer::getAdjustedPosition()`: pixels to physical units, smoothed near the listener and kept in
/// front of it
fn adjusted_position(pos: [f32; 3], relative: bool, listener: Vec2) -> [f32; 3] {
    let mut a = [
        pos[0] * LENGTH_TO_PHYSICAL,
        pos[1] * -LENGTH_TO_PHYSICAL,
        pos[2] * -LENGTH_TO_PHYSICAL,
    ];
    let lp = if relative {
        [0.0; 3]
    } else {
        [
            listener.x * LENGTH_TO_PHYSICAL,
            listener.y * -LENGTH_TO_PHYSICAL,
            0.0,
        ]
    };
    for k in 0..3 {
        a[k] -= lp[k];
    }
    a[2] *= 0.5;
    const SMOOTH_PAN_RADIUS: f32 = 26.0;
    let dist = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    if dist < SMOOTH_PAN_RADIUS {
        let t = dist / SMOOTH_PAN_RADIUS;
        let near = [0.0, 0.0, 1.0 + (SMOOTH_PAN_RADIUS - 1.0) * t];
        for k in 0..3 {
            a[k] = near[k] + (a[k] - near[k]) * t;
        }
    }
    a[2] = -a[2].abs();
    for k in 0..3 {
        a[k] += lp[k];
    }
    a
}

enum Output {
    Device(AudioDevice<Mixer>),
    Offline(Box<Mixer>, Vec<i16>),
}

enum MixerRef<'a> {
    Locked(sdl2::audio::AudioDeviceLockGuard<'a, Mixer>),
    Plain(&'a mut Mixer),
}

impl std::ops::Deref for MixerRef<'_> {
    type Target = Mixer;
    fn deref(&self) -> &Mixer {
        match self {
            MixerRef::Locked(g) => g,
            MixerRef::Plain(m) => m,
        }
    }
}

impl std::ops::DerefMut for MixerRef<'_> {
    fn deref_mut(&mut self) -> &mut Mixer {
        match self {
            MixerRef::Locked(g) => &mut *g,
            MixerRef::Plain(m) => m,
        }
    }
}

/// The game's side: the device, the samples read so far, and the choice among a sound's samples
pub struct Audio {
    out: Output,
    files: &'static jazz2_core::content::ContentFiles,
    samples: HashMap<String, Option<Arc<Sample>>>,
    /// for choosing among a sound's samples (not the level's `Random()`; see `jazz2_core::sound`)
    rng: u32,
    /// `JAZZ2_TRACE`: each sound played
    trace: bool,
    /// a script loaded other music (`jjMusicLoad()`): the level names it
    music_changed: bool,
    /// a script's changes to the module music asked for after other music: for that music once it plays
    pending_module: Vec<SoundCmd>,
}

impl Audio {
    pub fn open(
        sdl: &sdl2::Sdl,
        files: &'static jazz2_core::content::ContentFiles,
    ) -> Result<Audio, String> {
        let audio = sdl.audio()?;
        let want = AudioSpecDesired {
            freq: Some(44100),
            channels: Some(2),
            samples: Some(BLOCK_FRAMES),
        };
        let device = audio.open_playback(None, &want, |spec| Mixer {
            voices: (0..MAX_SOURCES).map(|_| Voice::default()).collect(),
            listener: Vec2::default(),
            out_freq: spec.freq,
            acc: Vec::new(),
            music: None,
            music_paused: false,
            music_stopped: false,
            sfx_scale: 1.0,
        })?;
        device.resume();
        Ok(Audio {
            out: Output::Device(device),
            files,
            samples: HashMap::new(),
            rng: 0x2545_f491,
            trace: std::env::var_os("JAZZ2_TRACE").is_some(),
            music_changed: false,
            pending_module: Vec::new(),
        })
    }

    /// No device: [`Audio::render`] mixes on demand (for `--wav`)
    pub fn offline(files: &'static jazz2_core::content::ContentFiles) -> Audio {
        let m = Mixer {
            voices: (0..MAX_SOURCES).map(|_| Voice::default()).collect(),
            listener: Vec2::default(),
            out_freq: 44100,
            acc: Vec::new(),
            music: None,
            music_paused: false,
            music_stopped: false,
            sfx_scale: 1.0,
        };
        Audio {
            out: Output::Offline(Box::new(m), Vec::new()),
            files,
            samples: HashMap::new(),
            rng: 0x2545_f491,
            trace: std::env::var_os("JAZZ2_TRACE").is_some(),
            music_changed: false,
            pending_module: Vec::new(),
        }
    }

    /// Offline: mixes one 60 Hz frame's worth (735 stereo frames at 44.1 kHz) onto the recording
    pub fn render(&mut self) {
        if let Output::Offline(m, rec) = &mut self.out {
            let mut block = vec![0i16; 735 * 2];
            m.callback(&mut block);
            rec.extend_from_slice(&block);
        }
    }

    /// Offline: the recording as a 16-bit stereo WAV file
    pub fn wav(&self) -> Vec<u8> {
        let rec: &[i16] = if let Output::Offline(_, r) = &self.out {
            r
        } else {
            &[]
        };
        wav_bytes(rec)
    }

    /// The output rate (for the music streams)
    pub fn out_rate(&mut self) -> u32 {
        self.mixer().out_freq as u32
    }

    /// Whether a script asked for other music since the last call
    pub fn take_music_change(&mut self) -> bool {
        std::mem::take(&mut self.music_changed)
    }

    /// Replaces the music (`None`: silence)
    pub fn set_music(&mut self, m: Option<MusicStream>) {
        let pending = std::mem::take(&mut self.pending_module);
        let mut mixer = self.mixer();
        let out_freq = mixer.out_freq;
        mixer.music = m;
        (mixer.music_paused, mixer.music_stopped) = (false, false);
        if let Some(MusicStream::Module(module)) = &mut mixer.music {
            for c in &pending {
                module.control(c, out_freq);
            }
        }
    }

    fn mixer(&mut self) -> MixerRef<'_> {
        match &mut self.out {
            Output::Device(d) => MixerRef::Locked(d.lock()),
            Output::Offline(m, _) => MixerRef::Plain(m),
        }
    }

    fn sample(&mut self, path: &str) -> Option<Arc<Sample>> {
        if let Some(s) = self.samples.get(path) {
            return s.clone();
        }
        let s = self
            .files
            .read(&format!("Animations/{path}"))
            .and_then(|d| Sample::from_wav(&d))
            .map(Arc::new);
        if s.is_none() {
            eprintln!("sound: cannot read Animations/{path}");
        }
        self.samples.insert(path.to_string(), s.clone());
        s
    }

    /// A sample from a file outside the content (`jjSampleLoad()`), cached by its path
    fn file_sample(&mut self, path: &std::path::Path) -> Option<Arc<Sample>> {
        let key = format!("file:{}", path.display());
        if let Some(s) = self.samples.get(&key) {
            return s.clone();
        }
        let s = std::fs::read(path).ok().and_then(|d| Sample::from_wav(&d)).map(Arc::new);
        if s.is_none() {
            eprintln!("sound: cannot read {}", path.display());
        }
        self.samples.insert(key, s.clone());
        s
    }

    fn next_random(&mut self, n: usize) -> usize {
        // xorshift32
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng as usize % n
    }

    /// Plays what the level asked for since the last call; `listener` is the camera
    pub fn apply(&mut self, lvl: &mut Level, listener: Vec2) {
        let cmds = std::mem::take(&mut lvl.sound.cmds);
        let mut plays = Vec::new();
        for c in &cmds {
            if let SoundCmd::Play { id, set, key, .. } = c {
                let found: Vec<Arc<Sample>> = match set {
                    // a script's own file, and a stock sample by its converted name
                    SoundSet::File(p) => self.file_sample(p).into_iter().collect(),
                    SoundSet::Content(p) => self.sample(p).into_iter().collect(),
                    SoundSet::Metadata(_) | SoundSet::Common => {
                        let meta = match set {
                            SoundSet::Metadata(p) => lvl.request_metadata(p),
                            _ => lvl.request_metadata("Common/Scenery"),
                        };
                        let paths = meta.and_then(|m| m.sound_paths.get(key).cloned()).unwrap_or_default();
                        paths.iter().filter_map(|p| self.sample(p)).collect()
                    }
                };
                let s = match found.len() {
                    0 => None,
                    1 => Some(found[0].clone()),
                    n => Some(found[self.next_random(n)].clone()),
                };
                if self.trace {
                    eprintln!(
                        "frame {} sound {key} ({}){}",
                        lvl.test_frame,
                        match set {
                            SoundSet::Metadata(p) => p.clone(),
                            SoundSet::Common => "common".to_string(),
                            SoundSet::File(p) => p.display().to_string(),
                            SoundSet::Content(p) => p.clone(),
                        },
                        if s.is_none() { ": no sample" } else { "" }
                    );
                }
                plays.push((*id, s));
            }
        }
        // (a change to the module music after other music was asked for is for that music)
        let mut after_music = self.music_changed;
        let mut pending = Vec::new();
        self.music_changed |= cmds.iter().any(|c| matches!(c, SoundCmd::Music(_)));
        let mut m = self.mixer();
        let out_freq = m.out_freq;
        let mut plays = plays.into_iter();
        for c in cmds {
            match c {
                SoundCmd::Music(_) => after_music = true,
                // (the C++'s AudioStreamPlayer: stop() rewinds, pause() keeps the place, play() goes on)
                SoundCmd::MusicControl(c) => match c {
                    0 => (m.music_paused, m.music_stopped) = (true, true),
                    1 => {
                        if m.music_stopped {
                            if let Some(MusicStream::Module(module)) = &mut m.music {
                                module.control(&SoundCmd::ModPosition(0, 0, true), out_freq);
                            }
                        }
                        (m.music_paused, m.music_stopped) = (false, false);
                    }
                    2 => m.music_paused |= !m.music_stopped,
                    _ => {
                        if !m.music_stopped {
                            m.music_paused = false;
                        }
                    }
                },
                SoundCmd::ModPosition(..) | SoundCmd::ModSpeed(_) | SoundCmd::ModTempo(_) | SoundCmd::ModChannelVolume(..) => {
                    if after_music {
                        pending.push(c);
                    } else if let Some(MusicStream::Module(module)) = &mut m.music {
                        module.control(&c, out_freq);
                    }
                }
                SoundCmd::Play {
                    id,
                    relative,
                    pos,
                    gain,
                    pitch,
                    ..
                } => {
                    let Some((_, Some(sample))) = plays.next() else {
                        continue;
                    };
                    // a free source, or the sound is not heard (`UnavailableSource`)
                    let Some(v) = m.voices.iter_mut().find(|v| !v.playing && !v.paused) else {
                        continue;
                    };
                    let position = adjusted_position([pos.x, pos.y, 100.0], relative, listener);
                    *v = Voice {
                        id,
                        sample: Some(sample),
                        cursor: 0,
                        playing: true,
                        paused: false,
                        looping: false,
                        relative,
                        gain,
                        pitch,
                        position,
                    };
                }
                SoundCmd::Stop(id) => {
                    if let Some(v) = m.voice(id) {
                        v.playing = false;
                        v.paused = false;
                        v.cursor = 0;
                    }
                }
                SoundCmd::Pause(id) => {
                    if let Some(v) = m.voice(id) {
                        v.paused = v.playing;
                    }
                }
                SoundCmd::Resume(id) => {
                    // `play()`: nothing while playing, on from where it was when paused, from the start once
                    // it has stopped
                    if let Some(v) = m.voice(id) {
                        if !v.playing {
                            v.cursor = 0;
                        }
                        v.playing = true;
                        v.paused = false;
                    }
                }
                SoundCmd::Position(id, p) => {
                    if let Some(v) = m.voice(id) {
                        v.position = adjusted_position([p.x, p.y, 0.8], v.relative, listener);
                    }
                }
                SoundCmd::Looping(id, on) => {
                    if let Some(v) = m.voice(id) {
                        v.looping = on;
                    }
                }
                SoundCmd::Gain(id, g) => {
                    if let Some(v) = m.voice(id) {
                        v.gain = g;
                    }
                }
                SoundCmd::Rate(id, hz) => {
                    if let Some(v) = m.voice(id) {
                        if let Some(f) = v.sample.as_ref().map(|s| s.freq).filter(|&f| f > 0) {
                            v.pitch *= hz as f32 / f as f32;
                        }
                    }
                }
                SoundCmd::Pitch(id, p) => {
                    if let Some(v) = m.voice(id) {
                        v.pitch = p;
                    }
                }
            }
        }
        // where the module music is, for the scripts (-1 without one; kept while other music is on its way)
        if !after_music {
            lvl.sound.module_pos = match &m.music {
                Some(MusicStream::Module(module)) => module.position(),
                _ => (-1, -1, -1, -1),
            };
        }
        // the listener moves after the frame's sounds are placed, as in `LevelHandler::OnFrameEnd()`
        m.listener = listener;
        lvl.sound.playing = m
            .voices
            .iter()
            .filter(|v| v.playing && v.sample.is_some())
            .map(|v| v.id)
            .collect();
        drop(m);
        self.pending_module.extend(pending);
    }

    /// The volumes: `MasterVolume * SfxVolume` and `MasterVolume * MusicVolume`
    pub fn set_volumes(&mut self, sfx: f32, music: f32) {
        let mut m = self.mixer();
        m.sfx_scale = sfx / jazz2_core::sound::SFX_VOLUME;
        match &mut m.music {
            Some(MusicStream::Psm(p)) => p.gain = music,
            Some(MusicStream::Module(x)) => x.gain = music,
            None => {}
        }
    }

    /// `MenuContainerBase::PlaySfx()`: one of a menu sound's samples, centred (the voice ids above the level's)
    pub fn play_ui(&mut self, paths: &[String], gain: f32) {
        self.play_ui_at(paths, gain, 0.0);
    }

    /// `play_ui()` panned (`setPosition(panning, 0, 0)` of a 2D player: a cinematic's sounds)
    pub fn play_ui_at(&mut self, paths: &[String], gain: f32, panning: f32) {
        let found: Vec<Arc<Sample>> = paths.iter().filter_map(|p| self.sample(p)).collect();
        let sample = match found.len() {
            0 => return,
            1 => found[0].clone(),
            n => found[self.next_random(n)].clone(),
        };
        let mut m = self.mixer();
        let Some(v) = m.voices.iter_mut().find(|v| !v.playing && !v.paused) else { return };
        *v = Voice {
            id: SoundId::MAX,
            sample: Some(sample),
            cursor: 0,
            playing: true,
            paused: false,
            looping: false,
            relative: true,
            gain: gain * jazz2_core::sound::SFX_VOLUME,
            pitch: 1.0,
            position: [panning, 0.0, 0.0],
        };
    }

    /// Silences everything (a level change: the C++ level's players go with it)
    pub fn stop_all(&mut self) {
        let mut m = self.mixer();
        for v in m.voices.iter_mut() {
            *v = Voice::default();
        }
    }
}

/// 16-bit stereo 44.1 kHz samples as a WAV file
pub fn wav_bytes(rec: &[i16]) -> Vec<u8> {
    let n = (rec.len() * 2) as u32;
    let mut d = Vec::with_capacity(44 + n as usize);
    d.extend_from_slice(b"RIFF");
    d.extend_from_slice(&(36 + n).to_le_bytes());
    d.extend_from_slice(b"WAVEfmt ");
    for v in [16u32, 0x0002_0001, 44100, 44100 * 4, 0x0010_0004] {
        d.extend_from_slice(&v.to_le_bytes());
    }
    d.extend_from_slice(b"data");
    d.extend_from_slice(&n.to_le_bytes());
    for x in rec {
        d.extend_from_slice(&x.to_le_bytes());
    }
    d
}
