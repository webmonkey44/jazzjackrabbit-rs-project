//! modplay: a pure-Rust module player ported from libopenmpt 0.6.3 (BSD-3-Clause, OpenMPT Project Developers),
//! limited to what JJ2 needs: J2B (RIFF AM/AMFF) with libopenmpt's default render settings (integer mixer,
//! 8-tap polyphase resampler, 363/952 µs volume ramps, no DSP/plugins). Verified bit-exact against the C++
//! game's libopenmpt on all 25 JJ2 songs (tools/openmpt-render.py + examples/render.rs). The OpenMPT license
//! is in LICENSE-OpenMPT.
//!
//! ```no_run
//! let data = std::fs::read("Castle.j2b").unwrap();
//! let mut m = modplay::Module::load(&data, 44100).unwrap();
//! m.set_repeat_count(-1);
//! let mut buf = [0i16; 2 * 1024];
//! let frames = m.read_i16(&mut buf);
//! ```
#![allow(non_upper_case_globals, non_snake_case, clippy::too_many_arguments, clippy::needless_range_loop)]

pub mod behaviour;
pub mod fastmix;
pub mod load_it;
pub mod load_j2b;
pub mod load_mod;
pub mod load_s3m;
pub mod load_xm;
pub mod resampler;
pub mod rowvisitor;
pub mod sampleio;
pub mod snd_fx;
pub mod sndfile;
pub mod sndmix;
pub mod tables;
pub mod types;
pub mod upgrade;

use sndfile::SoundFile;

/// `Dither_SimpleImpl<1, false, true>` for 16 bit output (libopenmpt's default dither), one per channel
#[derive(Default, Clone, Copy)]
struct Dither {
    error: i32,
}

impl Dither {
    #[inline]
    fn process(&mut self, val: i32, prng: &mut u32) -> i32 {
        // rshift = 32 - 16 - MIX_HEADROOM_BITS(4) = 12
        const RSHIFT: i32 = 12;
        const ROUND_MASK: i32 = !((1 << RSHIFT) - 1);
        const ROUND_OFFSET: i32 = 1 << (RSHIFT - 1);
        const NOISE_BIAS: i32 = 1 << (RSHIFT - 1);
        *prng ^= *prng << 13;
        *prng ^= *prng >> 17;
        *prng ^= *prng << 5;
        let noise = (*prng >> (32 - RSHIFT)) as i32 - NOISE_BIAS;
        let v = val.wrapping_add(self.error >> 1);
        let rounded = v.wrapping_add(noise).wrapping_add(ROUND_OFFSET) & ROUND_MASK;
        self.error = v.wrapping_sub(rounded);
        rounded
    }
}

/// A loaded module ready for rendering
pub struct Module {
    sf: Box<SoundFile>,
    dither: [Dither; 2],
    dither_prng: u32,
}

impl Module {
    /// Loads a module (J2B, raw RIFF AM/AMFF, IT, S3M, XM, MOD and its SoundTracker / Ice Tracker / PT3.6 variants) for rendering at `sample_rate` Hz
    pub fn load(data: &[u8], sample_rate: u32) -> Option<Module> {
        // in libopenmpt's loader order; each attempt starts from a fresh CSoundFile
        type Loader = fn(&mut SoundFile, &[u8]) -> bool;
        let loaders: [(fn(&[u8]) -> bool, Loader); 9] = [
            (|d| d.starts_with(b"Extended Module: "), SoundFile::read_xm),
            (|d| d.starts_with(b"IMPM"), SoundFile::read_it),
            (|d| d.len() >= 48 && &d[44..48] == b"SCRM", SoundFile::read_s3m),
            (|d| d.starts_with(b"RIFF"), SoundFile::read_am),
            (|d| d.starts_with(b"MUSE"), SoundFile::read_j2b),
            (load_mod::is_pt36, SoundFile::read_pt36),
            (load_mod::is_mod, SoundFile::read_mod),
            (load_mod::is_ice, SoundFile::read_ice),
            (|_| true, SoundFile::read_m15),
        ];
        let mut sf = loaders.iter().filter(|(probe, _)| probe(data)).find_map(|(_, read)| {
            let mut sf = Box::<SoundFile>::default();
            sf.m_mixer_settings.mixing_freq = sample_rate.clamp(4000, 192000);
            (read(&mut sf, data) && sf.finish_create()).then_some(sf)
        })?;
        sf.check_mod_vblank();
        sf.visited_initialize(true);
        sf.init_player();
        Some(Module { sf, dither: [Dither::default(); 2], dither_prng: 0x2545_F491 })
    }

    /// Recognized file types (by content)
    pub fn probe(data: &[u8]) -> bool {
        data.starts_with(b"MUSE") || data.starts_with(b"IMPM") || data.starts_with(b"Extended Module: ") || load_mod::is_mod(data) || load_mod::is_pt36(data) || load_mod::is_ice(data) || (data.len() >= 48 && &data[44..48] == b"SCRM") || (data.starts_with(b"RIFF") && data.len() >= 12 && (&data[8..12] == b"AMFF" || &data[8..12] == b"AM  "))
    }

    /// `openmpt_module_set_repeat_count`: -1 loops forever, 0 plays once, n plays n+1 times
    pub fn set_repeat_count(&mut self, n: i32) {
        self.sf.m_n_repeat_count = n;
    }

    /// `RENDER_INTERPOLATIONFILTER_LENGTH`: 0 = default (8-tap), 1 = nearest, 2 = linear, 4 = cubic, 8 = 8-tap
    /// polyphase (cubic and windowed FIR are rendered with the polyphase resampler here)
    pub fn set_interpolation_filter_length(&mut self, len: i32) {
        use types::*;
        self.sf.m_src_mode = match len {
            1 => SRCMODE_NEAREST,
            2 => SRCMODE_LINEAR,
            3 | 4 => SRCMODE_CUBIC,
            _ => SRCMODE_SINC8LP,
        };
    }

    /// `RENDER_VOLUMERAMPING_STRENGTH`: -1 = default, 0 = off, n = n ms
    pub fn set_volume_ramping(&mut self, strength: i32) {
        let d = sndfile::MixerSettings::default();
        let ms = &mut self.sf.m_mixer_settings;
        if strength < 0 {
            ms.volume_ramp_up_us = d.volume_ramp_up_us;
            ms.volume_ramp_down_us = d.volume_ramp_down_us;
        } else {
            ms.volume_ramp_up_us = strength * 1000;
            ms.volume_ramp_down_us = strength * 1000;
        }
    }

    /// Debug: trace the mixer's channel state to stderr
    pub fn set_trace(&mut self, on: bool) {
        self.sf.trace = on;
    }

    /// The song title from the file
    pub fn title(&self) -> &str {
        &self.sf.m_song_name
    }

    /// Back to the start of the song (`set_position_seconds(0)`)
    pub fn rewind(&mut self) {
        let rate = self.sf.m_mixer_settings.mixing_freq;
        let repeat = self.sf.m_n_repeat_count;
        let _ = (rate, repeat);
        self.sf.reset_play_pos();
        self.sf.visited_initialize(true);
    }

    /// `get_current_order()`, `get_current_row()`, `get_current_speed()`, `get_current_tempo()`
    pub fn position(&self) -> (i32, i32, i32, i32) {
        let ps = &self.sf.m_ps;
        (ps.m_n_current_order as i32, ps.m_n_row as i32, ps.m_n_music_speed as i32, ps.m_n_music_tempo.int() as i32)
    }

    /// `set_position_order_row()` (without its `GetLength()` replay of the song up to there, which this port
    /// lacks; `reset` first goes back to the song's start, so the speed, tempo and volumes are its own again).
    /// Nothing for an order or row the song does not have
    pub fn set_position_order_row(&mut self, order: i32, row: i32, reset: bool) -> bool {
        let sf = &mut self.sf;
        let mut len = sf.order.len();
        while len > 0 && sf.order.get(len - 1) == sndfile::ModSequence::INVALID {
            len -= 1;
        }
        if order < 0 || order as usize >= len {
            return false;
        }
        let pat = sf.order.get(order as usize);
        let row = if sf.is_valid_pat(pat) {
            if row < 0 || row as u32 >= sf.pattern_rows(pat) {
                return false;
            }
            row as u32
        } else {
            0
        };
        if reset {
            sf.reset_play_pos();
        }
        sf.m_ps.m_n_current_order = order as u16;
        sf.set_current_order(order as u16);
        sf.m_ps.m_n_next_row = row;
        sf.m_ps.m_n_row = row;
        // (the rows seen so far would read as the song's end when played again)
        sf.visited_initialize(true);
        true
    }

    /// The interactive interface's `set_current_speed()` (1-65535)
    pub fn set_speed(&mut self, speed: i32) {
        if (1..=65535).contains(&speed) {
            self.sf.m_ps.m_n_music_speed = speed as u32;
        }
    }

    /// The interactive interface's `set_current_tempo()` (32-512 here)
    pub fn set_tempo(&mut self, tempo: i32) {
        if (32..=512).contains(&tempo) {
            self.sf.m_ps.m_n_music_tempo = types::Tempo::new(tempo as u32, 0);
        }
    }

    /// `get_num_channels()`
    pub fn channels(&self) -> i32 {
        self.sf.m_n_channels as i32
    }

    /// The interactive interface's `get_channel_volume()` (1 is full)
    pub fn channel_volume(&self, channel: i32) -> f32 {
        if channel < 0 || channel >= self.channels() {
            return 0.0;
        }
        self.sf.m_ps.chn[channel as usize].n_global_vol as f32 / 64.0
    }

    /// The interactive interface's `set_channel_volume()`
    pub fn set_channel_volume(&mut self, channel: i32, volume: f32) {
        if channel >= 0 && channel < self.channels() && volume.is_finite() {
            self.sf.m_ps.chn[channel as usize].n_global_vol = (volume.clamp(0.0, 1.0) * 64.0).round() as i32;
        }
    }

    /// Renders interleaved stereo float frames (libopenmpt's `read_interleaved_float_stereo`). Returns the
    /// number of frames written; 0 once the song has ended.
    pub fn read_f32(&mut self, out: &mut [f32]) -> usize {
        self.sf.read_f32(out)
    }

    /// Renders interleaved stereo int16 frames (libopenmpt's `read_interleaved_stereo`, with its default
    /// dither). Returns the number of frames written; 0 once the song has ended.
    pub fn read_i16(&mut self, out: &mut [i16]) -> usize {
        let Module { sf, dither, dither_prng, .. } = self;
        let mut pos = 0usize;
        sf.read(out.len() / 2, &mut |buf| {
            for (i, &v) in buf.iter().enumerate() {
                let d = dither[i & 1].process(v, dither_prng);
                let s = (d.wrapping_add(1 << 11)) >> 12;
                out[pos + i] = s.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            }
            pos += buf.len();
        })
    }
}
