//! `CSoundFile` (soundlib/Sndfile.h, Sndfile.cpp): the module, its play state and the player settings.
#![allow(dead_code)]

use crate::behaviour::*;
use crate::resampler::Resampler;
use crate::types::*;

/// `TICKS_ROW_FINISHED`
pub const TICKS_ROW_FINISHED: u32 = u32::MAX - 1;
pub const FREQ_FRACBITS: u32 = 4;
pub const MAX_ROWS_PER_BEAT: u32 = 65536;
pub const FADESONGDELAY: u32 = 100;

/// `MixLevels`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MixLevels {
    Original,
    V1_17RC1,
    V1_17RC2,
    V1_17RC3,
    Compatible,
    CompatibleFT2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PanningMode {
    Undetermined,
    SoftPanning,
    NoSoftPanning,
    FT2Panning,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TempoMode {
    Classic,
    Alternative,
    Modern,
}

/// `CSoundFilePlayConfig`: the parts the mixer uses
#[derive(Clone, Copy, Debug)]
pub struct PlayConfig {
    pub global_volume_applies_to_master: bool,
    pub use_global_pre_amp: bool,
    pub panning_mode: PanningMode,
    pub extra_sample_attenuation: i32,
}

impl PlayConfig {
    pub fn new(levels: MixLevels) -> Self {
        match levels {
            MixLevels::Original | MixLevels::V1_17RC1 => PlayConfig {
                global_volume_applies_to_master: false,
                use_global_pre_amp: true,
                panning_mode: PanningMode::Undetermined,
                extra_sample_attenuation: MIXING_ATTENUATION as i32,
            },
            MixLevels::V1_17RC2 => PlayConfig {
                global_volume_applies_to_master: true,
                use_global_pre_amp: true,
                panning_mode: PanningMode::Undetermined,
                extra_sample_attenuation: MIXING_ATTENUATION as i32,
            },
            MixLevels::V1_17RC3 => PlayConfig {
                global_volume_applies_to_master: true,
                use_global_pre_amp: false,
                panning_mode: PanningMode::SoftPanning,
                extra_sample_attenuation: 0,
            },
            MixLevels::Compatible | MixLevels::CompatibleFT2 => PlayConfig {
                global_volume_applies_to_master: true,
                use_global_pre_amp: false,
                panning_mode: if levels == MixLevels::Compatible { PanningMode::NoSoftPanning } else { PanningMode::FT2Panning },
                extra_sample_attenuation: 1,
            },
        }
    }
}

/// `MixerSettings`
#[derive(Clone, Copy, Debug)]
pub struct MixerSettings {
    pub stereo_separation: i32,
    pub max_mix_channels: u32,
    pub mixing_freq: u32,
    pub channels: u32,
    pub pre_amp: u32,
    pub volume_ramp_up_us: i32,
    pub volume_ramp_down_us: i32,
}

impl Default for MixerSettings {
    fn default() -> Self {
        MixerSettings {
            stereo_separation: 128,
            max_mix_channels: MAX_CHANNELS as u32,
            mixing_freq: 48000,
            channels: 2,
            pre_amp: 128,
            volume_ramp_up_us: 363,
            volume_ramp_down_us: 952,
        }
    }
}

impl MixerSettings {
    pub const STEREO_SEPARATION_SCALE: i32 = 128;
    pub fn volume_ramp_up_samples(&self) -> i32 {
        muldivr(self.volume_ramp_up_us, self.mixing_freq as i32, 1_000_000)
    }
    pub fn volume_ramp_down_samples(&self) -> i32 {
        muldivr(self.volume_ramp_down_us, self.mixing_freq as i32, 1_000_000)
    }
}

/// `Util::muldiv`
pub fn muldiv(a: i32, b: i32, c: i32) -> i32 {
    ((a as i64 * b as i64) / c as i64).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}
/// `Util::muldivr`
pub fn muldivr(a: i32, b: i32, c: i32) -> i32 {
    ((a as i64 * b as i64 + (c / 2) as i64) / c as i64).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}
/// `Util::muldiv_unsigned`
pub fn muldiv_unsigned(a: u32, b: u32, c: u32) -> u32 {
    ((a as u64 * b as u64) / c as u64).min(u32::MAX as u64) as u32
}
/// `Util::muldivr_unsigned`
pub fn muldivr_unsigned(a: u32, b: u32, c: u32) -> u32 {
    ((a as u64 * b as u64 + (c / 2) as u64) / c as u64).min(u32::MAX as u64) as u32
}

/// `CPattern`
#[derive(Clone, Default)]
pub struct Pattern {
    pub rows: u32,
    pub data: Vec<ModCommand>,
}

impl Pattern {
    pub fn new(rows: u32, channels: u16) -> Self {
        Pattern { rows, data: vec![ModCommand::default(); rows as usize * channels as usize] }
    }
}

/// `ModSequence`
#[derive(Clone, Default)]
pub struct ModSequence {
    pub orders: Vec<u16>,
    pub restart_pos: u16,
}

impl ModSequence {
    /// `GetInvalidPatIndex()`
    pub const INVALID: u16 = u16::MAX;
    /// `GetIgnoreIndex()`
    pub const IGNORE: u16 = u16::MAX - 1;
    pub fn len(&self) -> usize {
        self.orders.len()
    }
    pub fn get(&self, ord: usize) -> u16 {
        self.orders[ord]
    }
    /// `Shrink()`: drop the trailing invalid entries
    pub fn shrink(&mut self) {
        while let Some(&last) = self.orders.last() {
            if last == Self::INVALID {
                self.orders.pop();
            } else {
                break;
            }
        }
    }
}

/// `PlayState`
#[derive(Clone)]
pub struct PlayState {
    pub m_l_total_sample_count: u64,
    pub m_n_buffer_count: u32,
    pub m_d_buffer_diff: f64,
    pub m_n_tick_count: u32,
    pub m_n_pattern_delay: u32,
    pub m_n_frame_delay: u32,
    pub m_n_samples_per_tick: u32,
    pub m_n_current_rows_per_beat: u32,
    pub m_n_current_rows_per_measure: u32,
    pub m_n_music_speed: u32,
    pub m_n_music_tempo: Tempo,
    pub m_n_row: u32,
    pub m_n_next_row: u32,
    pub m_next_pat_start_row: u32,
    pub m_break_row: u32,
    pub m_pat_loop_row: u32,
    pub m_pos_jump: u16,
    pub m_n_pattern: u16,
    pub m_n_current_order: u16,
    pub m_n_next_order: u16,
    pub m_n_seq_override: u16,
    pub m_n_global_volume: i32,
    pub m_n_samples_to_global_vol_ramp_dest: i32,
    pub m_n_global_volume_ramp_amount: i32,
    pub m_n_global_volume_destination: i32,
    pub m_l_high_res_ramping_global_volume: i32,
    pub chn_mix: Vec<u16>,
    pub chn: Vec<ModChannel>,
}

impl Default for PlayState {
    fn default() -> Self {
        let mut chn = vec![ModChannel::default(); MAX_CHANNELS];
        for c in chn.iter_mut() {
            c.n_filter_mode = FilterMode::LowPass;
        }
        PlayState {
            m_l_total_sample_count: 0,
            m_n_buffer_count: 0,
            m_d_buffer_diff: 0.0,
            m_n_tick_count: 0,
            m_n_pattern_delay: 0,
            m_n_frame_delay: 0,
            m_n_samples_per_tick: 0,
            m_n_current_rows_per_beat: 0,
            m_n_current_rows_per_measure: 0,
            m_n_music_speed: 0,
            m_n_music_tempo: Tempo(0),
            m_n_row: 0,
            m_n_next_row: 0,
            m_next_pat_start_row: 0,
            m_break_row: 0,
            m_pat_loop_row: 0,
            m_pos_jump: 0,
            m_n_pattern: 0,
            m_n_current_order: 0,
            m_n_next_order: 0,
            m_n_seq_override: ORDERINDEX_INVALID,
            m_n_global_volume: MAX_GLOBAL_VOLUME as i32,
            m_n_samples_to_global_vol_ramp_dest: 0,
            m_n_global_volume_ramp_amount: 0,
            m_n_global_volume_destination: 0,
            m_l_high_res_ramping_global_volume: 0,
            chn_mix: vec![0; MAX_CHANNELS],
            chn,
        }
    }
}

impl PlayState {
    pub fn reset_global_volume_ramping(&mut self) {
        self.m_l_high_res_ramping_global_volume = self.m_n_global_volume << VOLUMERAMPPRECISION;
        self.m_n_global_volume_destination = self.m_n_global_volume;
        self.m_n_samples_to_global_vol_ramp_dest = 0;
        self.m_n_global_volume_ramp_amount = 0;
    }
    pub fn ticks_on_row(&self) -> u32 {
        (self.m_n_music_speed + self.m_n_frame_delay) * self.m_n_pattern_delay.max(1)
    }
}

/// Which `ModChannel::Reset()` parts to do
pub const RESET_SET_POS_BASIC: u32 = 1;
pub const RESET_SET_POS_ADVANCED: u32 = 2;
pub const RESET_CHANNEL_SETTINGS: u32 = 4;
pub const RESET_SET_POS_FULL: u32 = RESET_SET_POS_BASIC | RESET_SET_POS_ADVANCED | RESET_CHANNEL_SETTINGS;
pub const RESET_TOTAL: u32 = RESET_SET_POS_FULL;

/// The MIDI macro configuration, reduced to what the default (and IT-embedded) macros do without plugins:
/// the parametered macros `SFx` and fixed macros `Zxx` as their text
#[derive(Clone)]
pub struct MidiMacroConfig {
    pub sfx: Vec<String>,
    pub zxx: Vec<String>,
}

impl Default for MidiMacroConfig {
    /// `MIDIMacroConfig::Reset()` + `CreateFixedMacro(kZxxReso4Bit)`... as libopenmpt starts (`Reset()` only)
    fn default() -> Self {
        let mut sfx = vec![String::new(); 16];
        sfx[0] = "F0F000z".to_string();
        let mut zxx = vec![String::new(); 128];
        for (i, z) in zxx.iter_mut().enumerate().take(16) {
            *z = format!("F0F001{:02X}", i * 8);
        }
        MidiMacroConfig { sfx, zxx }
    }
}

/// Small PRNG standing in for `mpt::default_prng` (random waveforms and swings; libopenmpt seeds it randomly)
#[derive(Clone)]
pub struct Prng(u32);

impl Prng {
    pub fn next_u32(&mut self) -> u32 {
        // xorshift32
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// `mpt::random<int8>`
    pub fn random_i8(&mut self) -> i8 {
        self.next_u32() as i8
    }
    /// `mpt::random<int, 7>`: 7 random bits
    pub fn random_bits7(&mut self) -> i32 {
        (self.next_u32() & 0x7F) as i32
    }
}

/// `CSoundFile`
#[derive(Clone)]
pub struct SoundFile {
    pub m_n_type: u32,
    pub m_play_behaviour: u128,
    pub m_n_channels: u16,
    pub m_n_samples: u16,
    pub m_n_instruments: u16,
    pub m_n_sample_pre_amp: u32,
    pub m_n_default_speed: u32,
    pub m_n_default_tempo: Tempo,
    pub m_n_default_global_volume: u32,
    pub m_n_default_rows_per_beat: u32,
    pub m_n_default_rows_per_measure: u32,
    pub m_song_flags: u32,
    pub m_n_min_period: i32,
    pub m_n_max_period: i32,
    pub m_n_resampling: u8,
    pub m_n_tempo_mode: TempoMode,
    pub m_n_mix_levels: MixLevels,
    pub m_play_config: PlayConfig,
    pub m_n_repeat_count: i32,
    pub m_n_tempo_factor: u32,
    pub m_n_freq_factor: u32,
    pub m_n_mix_channels: u32,
    pub m_mixer_settings: MixerSettings,
    pub m_resampler: Resampler,
    pub m_midi_cfg: MidiMacroConfig,
    pub m_prng: Prng,
    pub m_song_name: String,
    /// Samples[1..=m_nSamples] (slot 0 is the empty sample the C++ also has)
    pub samples: Vec<ModSample>,
    /// Instruments[1..=m_nInstruments]
    pub instruments: Vec<Option<Box<ModInstrument>>>,
    pub chn_settings: Vec<ModChannelSettings>,
    pub patterns: Vec<Option<Pattern>>,
    pub order: ModSequence,
    pub m_ps: PlayState,
    /// `m_dryLOfsVol` etc.: the remaining DC offsets of stopped channels
    pub m_dry_l_ofs_vol: i32,
    pub m_dry_r_ofs_vol: i32,
    pub mix_sound_buffer: Vec<i32>,
    /// `m_visitedRows`
    pub visited: crate::rowvisitor::RowVisitor,
    /// Debug: per-mix channel state on stderr (matches the instrumented libopenmpt's MPT_TRACE output)
    pub trace: bool,
    /// `ReadMOD()` wants the song length for its VBlank heuristic (see `check_mod_vblank`)
    pub mod_vblank_check: bool,
    /// `m_Resampler.m_Settings.SrcMode` (libopenmpt's default: 8-tap polyphase)
    pub m_src_mode: u8,
    /// `m_dwLastSavedWithVersion` (0 = not made with OpenMPT / ModPlug)
    pub m_dw_last_saved_with_version: u32,
}

impl Default for SoundFile {
    fn default() -> Self {
        SoundFile {
            m_n_type: MOD_TYPE_NONE,
            m_play_behaviour: 0,
            m_n_channels: 0,
            m_n_samples: 0,
            m_n_instruments: 0,
            m_n_sample_pre_amp: 48,
            m_n_default_speed: 6,
            m_n_default_tempo: Tempo::new(125, 0),
            m_n_default_global_volume: MAX_GLOBAL_VOLUME,
            m_n_default_rows_per_beat: 4,
            m_n_default_rows_per_measure: 16,
            m_song_flags: 0,
            m_n_min_period: 16,
            m_n_max_period: 32767,
            m_n_resampling: SRCMODE_DEFAULT,
            m_n_tempo_mode: TempoMode::Classic,
            m_n_mix_levels: MixLevels::Compatible,
            m_play_config: PlayConfig::new(MixLevels::Compatible),
            m_n_repeat_count: 0,
            m_n_tempo_factor: 65536,
            m_n_freq_factor: 65536,
            m_n_mix_channels: 0,
            m_mixer_settings: MixerSettings::default(),
            m_resampler: Resampler::default(),
            m_midi_cfg: MidiMacroConfig::default(),
            m_prng: Prng(0x1234_5678),
            m_song_name: String::new(),
            samples: vec![ModSample::default(); MAX_SAMPLES],
            instruments: vec![None; MAX_INSTRUMENTS],
            chn_settings: vec![ModChannelSettings::default(); MAX_BASECHANNELS],
            patterns: Vec::new(),
            order: ModSequence::default(),
            m_ps: PlayState::default(),
            m_dry_l_ofs_vol: 0,
            m_dry_r_ofs_vol: 0,
            mix_sound_buffer: vec![0; MIXBUFFERSIZE * 4],
            visited: Default::default(),
            trace: false,
            mod_vblank_check: false,
            m_src_mode: SRCMODE_SINC8LP,
            m_dw_last_saved_with_version: 0,
        }
    }
}

impl SoundFile {
    /// `m_playBehaviour[k]`
    #[inline]
    pub fn pb(&self, k: usize) -> bool {
        self.m_play_behaviour & (1u128 << k) != 0
    }
    pub fn pb_set(&mut self, k: usize, on: bool) {
        if on {
            self.m_play_behaviour |= 1u128 << k;
        } else {
            self.m_play_behaviour &= !(1u128 << k);
        }
    }
    #[inline]
    pub fn song(&self, f: u32) -> bool {
        self.m_song_flags & f != 0
    }
    pub fn song_set(&mut self, f: u32, on: bool) {
        if on {
            self.m_song_flags |= f;
        } else {
            self.m_song_flags &= !f;
        }
    }
    #[inline]
    pub fn get_type(&self) -> u32 {
        self.m_n_type
    }
    pub fn num_channels(&self) -> u16 {
        self.m_n_channels
    }
    pub fn ins(&self, i: Option<u16>) -> Option<&ModInstrument> {
        i.and_then(|i| self.instruments.get(i as usize)).and_then(|x| x.as_deref())
    }
    pub fn smp(&self, i: Option<u16>) -> Option<&ModSample> {
        i.map(|i| &self.samples[i as usize])
    }
    /// `PeriodsAreFrequencies()`
    pub fn periods_are_frequencies(&self) -> bool {
        self.pb(kPeriodsAreHertz) && !self.song(SONG_AMIGALIMITS)
    }
    /// `UseFinetuneAndTranspose()`
    pub fn use_finetune_and_transpose(&self) -> bool {
        self.get_type() & (MOD_TYPE_AMF0 | MOD_TYPE_DIGI | MOD_TYPE_MED | MOD_TYPE_MOD | MOD_TYPE_MTM | MOD_TYPE_OKT | MOD_TYPE_SFX | MOD_TYPE_STP | MOD_TYPE_XM) != 0
    }
    /// `IsFirstTick()` (of the whole song) = `IsGlobalVolumeUnset()`
    pub fn is_first_tick(&self) -> bool {
        self.m_ps.m_l_total_sample_count == 0
    }
    pub fn is_valid_pat(&self, pat: u16) -> bool {
        (pat as usize) < self.patterns.len() && self.patterns[pat as usize].is_some()
    }
    /// `Order().IsValidPat(ord)`
    pub fn order_is_valid_pat(&self, ord: u16) -> bool {
        (ord as usize) < self.order.len() && self.is_valid_pat(self.order.get(ord as usize))
    }
    pub fn pattern_rows(&self, pat: u16) -> u32 {
        self.patterns[pat as usize].as_ref().map(|p| p.rows).unwrap_or(0)
    }
    pub fn cell(&self, pat: u16, row: u32, chn: u16) -> ModCommand {
        let p = self.patterns[pat as usize].as_ref().unwrap();
        p.data[row as usize * self.m_n_channels as usize + chn as usize]
    }

    /// `GetBestSaveFormat()`
    pub fn get_best_save_format(&self) -> u32 {
        match self.get_type() {
            MOD_TYPE_MOD | MOD_TYPE_S3M | MOD_TYPE_XM | MOD_TYPE_IT | MOD_TYPE_MPT => self.get_type(),
            MOD_TYPE_AMF0 | MOD_TYPE_DIGI | MOD_TYPE_SFX | MOD_TYPE_STP => MOD_TYPE_MOD,
            MOD_TYPE_669 | MOD_TYPE_FAR | MOD_TYPE_STM | MOD_TYPE_DSM | MOD_TYPE_AMF | MOD_TYPE_MTM => MOD_TYPE_S3M,
            MOD_TYPE_MID => MOD_TYPE_MPT,
            _ => MOD_TYPE_IT,
        }
    }

    /// `GetSupportedPlaybackBehaviour()`
    pub fn get_supported_playback_behaviour(ty: u32) -> u128 {
        let list: &[usize] = match ty {
            MOD_TYPE_MPT | MOD_TYPE_IT => &[
                MSF_COMPATIBLE_PLAY, kPeriodsAreHertz, kTempoClamp, kPerChannelGlobalVolSlide, kPanOverride, kITInstrWithoutNote,
                kITVolColFinePortamento, kITArpeggio, kITOutOfRangeDelay, kITPortaMemoryShare, kITPatternLoopTargetReset,
                kITFT2PatternLoop, kITPingPongNoReset, kITEnvelopeReset, kITClearOldNoteAfterCut, kITVibratoTremoloPanbrello,
                kITTremor, kITRetrigger, kITMultiSampleBehaviour, kITPortaTargetReached, kITPatternLoopBreak, kITOffset,
                kITSwingBehaviour, kITNNAReset, kITSCxStopsSample, kITEnvelopePositionHandling, kITPortamentoInstrument,
                kITPingPongMode, kITRealNoteMapping, kITHighOffsetNoRetrig, kITFilterBehaviour, kITNoSurroundPan,
                kITShortSampleRetrig, kITPortaNoNote, kITFT2DontResetNoteOffOnPorta, kITVolColMemory, kITPortamentoSwapResetsPos,
                kITEmptyNoteMapSlot, kITFirstTickHandling, kITSampleAndHoldPanbrello, kITClearPortaTarget, kITPanbrelloHold,
                kITPanningReset, kITPatternLoopWithJumps, kITInstrWithNoteOff, kITMultiSampleInstrumentNumber,
                kRowDelayWithNoteDelay, kITInstrWithNoteOffOldEffects, kITDoNotOverrideChannelPan, kITDCTBehaviour,
                kITPitchPanSeparation,
            ],
            MOD_TYPE_XM => &[
                MSF_COMPATIBLE_PLAY, kFT2VolumeRamping, kTempoClamp, kPerChannelGlobalVolSlide, kPanOverride, kITFT2PatternLoop,
                kITFT2DontResetNoteOffOnPorta, kFT2Arpeggio, kFT2Retrigger, kFT2VolColVibrato, kFT2PortaNoNote, kFT2KeyOff,
                kFT2PanSlide, kFT2ST3OffsetOutOfRange, kFT2RestrictXCommand, kFT2RetrigWithNoteDelay, kFT2SetPanEnvPos,
                kFT2PortaIgnoreInstr, kFT2VolColMemory, kFT2LoopE60Restart, kFT2ProcessSilentChannels, kFT2ReloadSampleSettings,
                kFT2PortaDelay, kFT2Transpose, kFT2PatternLoopWithJumps, kFT2PortaTargetNoReset, kFT2EnvelopeEscape, kFT2Tremor,
                kFT2OutOfRangeDelay, kFT2Periods, kFT2PanWithDelayedNoteOff, kFT2VolColDelay, kFT2FinetunePrecision,
                kFT2NoteOffFlags, kRowDelayWithNoteDelay, kFT2MODTremoloRampWaveform, kFT2PortaUpDownMemory,
                kFT2PanSustainRelease, kFT2NoteDelayWithoutInstr, kFT2PortaResetDirection,
            ],
            MOD_TYPE_S3M => &[
                MSF_COMPATIBLE_PLAY, kTempoClamp, kPanOverride, kITPanbrelloHold, kFT2ST3OffsetOutOfRange, kST3NoMutedChannels,
                kST3PortaSampleChange, kST3EffectMemory, kST3VibratoMemory, KST3PortaAfterArpeggio, kRowDelayWithNoteDelay,
                kST3OffsetWithoutInstrument, kST3RetrigAfterNoteCut, kST3SampleSwap, kOPLNoteOffOnNoteChange,
                kApplyUpperPeriodLimit,
            ],
            MOD_TYPE_MOD => &[
                kMODVBlankTiming, kMODOneShotLoops, kMODIgnorePanning, kMODSampleSwap, kMODOutOfRangeNoteDelay,
                kMODTempoOnSecondTick, kRowDelayWithNoteDelay, kFT2MODTremoloRampWaveform,
            ],
            _ => &[MSF_COMPATIBLE_PLAY, kPeriodsAreHertz, kTempoClamp, kPanOverride],
        };
        let mut set = 0u128;
        for &k in list {
            set |= 1u128 << k;
        }
        set
    }

    /// `GetDefaultPlaybackBehaviour()`
    pub fn get_default_playback_behaviour(ty: u32) -> u128 {
        match ty {
            MOD_TYPE_MPT => {
                let mut set = 0u128;
                for k in [
                    kPeriodsAreHertz, kPerChannelGlobalVolSlide, kPanOverride, kITArpeggio, kITPortaMemoryShare,
                    kITPatternLoopTargetReset, kITFT2PatternLoop, kITPingPongNoReset, kITClearOldNoteAfterCut,
                    kITVibratoTremoloPanbrello, kITMultiSampleBehaviour, kITPortaTargetReached, kITPatternLoopBreak,
                    kITSwingBehaviour, kITSCxStopsSample, kITEnvelopePositionHandling, kITPingPongMode, kITRealNoteMapping,
                    kITPortaNoNote, kITVolColMemory, kITFirstTickHandling, kITClearPortaTarget, kITSampleAndHoldPanbrello,
                    kITPanbrelloHold, kITPanningReset, kITInstrWithNoteOff, kOPLFlexibleNoteOff, kITDoNotOverrideChannelPan,
                    kITDCTBehaviour, kOPLwithNNA, kITPitchPanSeparation,
                ] {
                    set |= 1u128 << k;
                }
                set
            }
            MOD_TYPE_S3M => Self::get_supported_playback_behaviour(ty) & !(1u128 << kST3SampleSwap),
            MOD_TYPE_XM => Self::get_supported_playback_behaviour(ty) & !(1u128 << kFT2VolumeRamping),
            MOD_TYPE_MOD => 1u128 << kRowDelayWithNoteDelay,
            _ => Self::get_supported_playback_behaviour(ty),
        }
    }

    pub fn set_mix_levels(&mut self, levels: MixLevels) {
        self.m_n_mix_levels = levels;
        self.m_play_config = PlayConfig::new(levels);
    }

    /// `InitializeGlobals(type)`
    pub fn initialize_globals(&mut self, ty: u32) {
        self.m_n_type = ty;
        let best = self.get_best_save_format();
        self.m_play_behaviour = Self::get_default_playback_behaviour(best);
        for i in self.instruments.iter_mut() {
            *i = None;
        }
        self.m_n_channels = 0;
        self.m_n_instruments = 0;
        self.m_n_samples = 0;
        self.m_n_sample_pre_amp = 48;
        self.m_n_default_speed = 6;
        self.m_n_default_tempo = Tempo::new(125, 0);
        self.m_n_default_global_volume = MAX_GLOBAL_VOLUME;
        self.m_song_flags = 0;
        self.m_n_min_period = 16;
        self.m_n_max_period = 32767;
        self.m_n_resampling = SRCMODE_DEFAULT;
        self.set_mix_levels(MixLevels::Compatible);
        self.patterns.clear();
        self.order = ModSequence::default();
        self.m_song_name.clear();
        if ty & (MOD_TYPE_DIGI | MOD_TYPE_MOD | MOD_TYPE_OKT | MOD_TYPE_SFX | MOD_TYPE_STP) != 0 {
            self.m_song_flags |= SONG_ISAMIGA;
        }
    }

    /// `GetChannelMuteFlag()` (libopenmpt)
    pub fn get_channel_mute_flag() -> u32 {
        CHN_SYNCMUTE
    }

    /// `ModChannel::Reset()`
    pub fn reset_channel(&mut self, n: usize, mask: u32) {
        let mute_flag = Self::get_channel_mute_flag();
        let it_retrigger = self.pb(kITRetrigger);
        let settings = if n < MAX_BASECHANNELS { Some(self.chn_settings[n]) } else { None };
        let c = &mut self.m_ps.chn[n];
        if mask & RESET_SET_POS_BASIC != 0 {
            c.n_note = NOTE_NONE;
            c.n_new_note = NOTE_NONE;
            c.n_new_ins = 0;
            c.n_old_ins = 0;
            c.p_mod_sample = None;
            c.p_mod_instrument = None;
            c.n_portamento_dest = 0;
            c.n_command = CMD_NONE;
            c.n_pattern_loop_count = 0;
            c.n_pattern_loop = 0;
            c.n_fade_out_vol = 0;
            c.dw_flags |= CHN_KEYOFF | CHN_NOTEFADE;
            c.dw_old_flags = 0;
            if it_retrigger {
                c.n_retrig_param = 1;
                c.n_retrig_count = 0;
            }
            c.micro_tuning = 0;
            c.n_tremor_count = 0;
            c.n_efx_speed = 0;
            c.prev_note_offset = 0;
            c.last_zxx_param = 0xFF;
            c.is_first_tick = false;
            c.trigger_note = false;
            c.is_preview_note = false;
            c.is_paused = false;
            c.porta_target_reached = false;
            c.row_command = ModCommand::default();
        }
        if mask & RESET_SET_POS_ADVANCED != 0 {
            c.increment = SamplePosition(0);
            c.n_period = 0;
            c.position = SamplePosition(0);
            c.n_length = 0;
            c.n_loop_start = 0;
            c.n_loop_end = 0;
            c.n_r_ofs = 0;
            c.n_l_ofs = 0;
            c.p_mod_sample = None;
            c.p_mod_instrument = None;
            c.n_cut_off = 0x7F;
            c.n_resonance = 0;
            c.n_filter_mode = FilterMode::LowPass;
            c.right_vol = 0;
            c.left_vol = 0;
            c.new_right_vol = 0;
            c.new_left_vol = 0;
            c.right_ramp = 0;
            c.left_ramp = 0;
            c.n_volume = 0;
            c.n_vibrato_pos = 0;
            c.n_tremolo_pos = 0;
            c.n_panbrello_pos = 0;
            c.n_old_hi_offset = 0;
            c.n_left_vu = 0;
            c.n_right_vu = 0;
            c.m_re_calculate_freq_on_first_tick = false;
            c.m_calculate_freq = false;
            c.m_portamento_fine_steps = 0;
            c.m_portamento_tick_slide = 0;
        }
        if mask & RESET_CHANNEL_SETTINGS != 0 {
            if let Some(s) = settings {
                c.dw_flags = s.dw_flags;
                c.n_pan = s.n_pan as i32;
                c.n_global_vol = s.n_volume as i32;
                if c.dw_flags & CHN_MUTE != 0 {
                    c.dw_flags &= !CHN_MUTE;
                    c.dw_flags |= mute_flag;
                }
            } else {
                c.dw_flags = 0;
                c.n_pan = 128;
                c.n_global_vol = 64;
            }
            c.n_restore_pan_on_new_note = 0;
            c.n_restore_cutoff_on_new_note = 0;
            c.n_restore_resonance_on_new_note = 0;
        }
    }

    /// `AllocateInstrument()`
    pub fn allocate_instrument(&mut self, instr: u16, assigned_sample: u16) -> bool {
        if instr == 0 || instr as usize >= MAX_INSTRUMENTS {
            return false;
        }
        self.instruments[instr as usize] = Some(Box::new(ModInstrument::new(assigned_sample)));
        self.m_n_instruments = self.m_n_instruments.max(instr);
        true
    }

    /// `CanAddMoreSamples()`
    pub fn can_add_more_samples(&self, amount: u16) -> bool {
        (amount as usize) < MAX_SAMPLES && (self.m_n_samples as usize) < MAX_SAMPLES - amount as usize
    }

    /// The part of `CreateInternal()` after a loader succeeded
    pub fn finish_create(&mut self) -> bool {
        let mute_flag = Self::get_channel_mute_flag();
        let _ = mute_flag;
        for chn in 0..MAX_BASECHANNELS {
            let s = &mut self.chn_settings[chn];
            s.n_volume = s.n_volume.min(64);
            if s.n_pan > 256 {
                s.n_pan = 128;
            }
            self.reset_channel(chn, RESET_TOTAL);
        }
        let it_ping_pong = self.pb(kITPingPongMode);
        for smp in 1..=self.m_n_samples as usize {
            let sample = &mut self.samples[smp];
            if sample.has_sample_data() {
                sample.precompute_loops(it_ping_pong);
            } else if sample.u_flags & SMP_KEEPONDISK == 0 {
                sample.n_length = 0;
                sample.n_loop_start = 0;
                sample.n_loop_end = 0;
                sample.n_sustain_start = 0;
                sample.n_sustain_end = 0;
                sample.u_flags &= !(CHN_LOOP | CHN_PINGPONGLOOP | CHN_SUSTAINLOOP | CHN_PINGPONGSUSTAIN);
            }
            if sample.n_global_vol > 64 {
                sample.n_global_vol = 64;
            }
        }
        let mut max_instr = 0;
        let ty = self.get_type();
        for i in 0..=self.m_n_instruments as usize {
            if let Some(ins) = self.instruments[i].as_mut() {
                max_instr = i as u16;
                ins.sanitize(ty);
            }
        }
        self.m_n_instruments = max_instr;
        if self.m_n_default_tempo.int() == 0 {
            self.m_n_default_tempo = Tempo::new(125, 0);
        } else {
            self.m_n_default_tempo = self.m_n_default_tempo.min(Tempo::new(u16::MAX as u32, 0));
        }
        if self.m_n_default_speed == 0 {
            self.m_n_default_speed = 6;
        }
        if self.m_n_default_rows_per_measure < self.m_n_default_rows_per_beat {
            self.m_n_default_rows_per_measure = self.m_n_default_rows_per_beat;
        }
        self.m_n_default_rows_per_beat = self.m_n_default_rows_per_beat.min(MAX_ROWS_PER_BEAT);
        self.m_n_default_rows_per_measure = self.m_n_default_rows_per_measure.min(MAX_ROWS_PER_BEAT);
        self.m_n_default_global_volume = self.m_n_default_global_volume.min(MAX_GLOBAL_VOLUME);

        let ps = &mut self.m_ps;
        ps.m_n_music_speed = self.m_n_default_speed;
        ps.m_n_music_tempo = self.m_n_default_tempo;
        ps.m_n_current_rows_per_beat = self.m_n_default_rows_per_beat;
        ps.m_n_current_rows_per_measure = self.m_n_default_rows_per_measure;
        ps.m_n_global_volume = self.m_n_default_global_volume as i32;
        ps.reset_global_volume_ramping();
        ps.m_n_next_order = 0;
        ps.m_n_current_order = 0;
        ps.m_n_pattern = 0;
        ps.m_n_buffer_count = 0;
        ps.m_d_buffer_diff = 0.0;
        ps.m_n_tick_count = TICKS_ROW_FINISHED;
        ps.m_n_next_row = 0;
        ps.m_n_row = 0;
        ps.m_n_pattern_delay = 0;
        ps.m_n_frame_delay = 0;
        ps.m_next_pat_start_row = 0;
        ps.m_n_seq_override = ORDERINDEX_INVALID;

        if self.use_finetune_and_transpose() {
            self.pb_set(kPeriodsAreHertz, false);
        }
        self.recalculate_samples_per_tick();
        self.order.shrink();
        if self.order.restart_pos as usize >= self.order.len() {
            self.order.restart_pos = 0;
        }
        if self.get_type() == MOD_TYPE_NONE {
            return false;
        }
        if self.m_dw_last_saved_with_version != 0 {
            self.upgrade_module();
        }
        self.set_mix_levels(self.m_n_mix_levels);
        true
    }

    /// `RecalculateSamplesPerTick()` (classic tempo mode only, which is what the supported formats use)
    pub fn recalculate_samples_per_tick(&mut self) {
        let mut spt = match self.m_n_tempo_mode {
            TempoMode::Alternative => muldiv(
                self.m_mixer_settings.mixing_freq as i32,
                Tempo::FRACT_FACT as i32,
                self.m_ps.m_n_music_tempo.raw().max(1) as i32,
            ) as u32,
            TempoMode::Modern => {
                let num = self.m_mixer_settings.mixing_freq as u64 * 60 * Tempo::FRACT_FACT as u64;
                let den = (self.m_ps.m_n_music_speed as u64 * self.m_ps.m_n_current_rows_per_beat as u64 * self.m_ps.m_n_music_tempo.raw() as u64).max(1);
                (num / den) as u32
            }
            TempoMode::Classic => muldiv(
                self.m_mixer_settings.mixing_freq as i32,
                5 * Tempo::FRACT_FACT as i32,
                (self.m_ps.m_n_music_tempo.raw() << 1).max(1) as i32,
            ) as u32,
        };
        spt = muldivr(spt as i32, self.m_n_tempo_factor as i32, 65536) as u32;
        self.m_ps.m_n_samples_per_tick = spt.max(1);
    }

    /// `GetTickDuration()`
    pub fn get_tick_duration(&mut self) -> u32 {
        let freq = self.m_mixer_settings.mixing_freq;
        let ps = &mut self.m_ps;
        let mut retval = match self.m_n_tempo_mode {
            TempoMode::Classic => muldiv(freq as i32, 5 * Tempo::FRACT_FACT as i32, (ps.m_n_music_tempo.raw() << 1).max(1) as i32) as u32,
            TempoMode::Alternative => muldiv(freq as i32, Tempo::FRACT_FACT as i32, ps.m_n_music_tempo.raw().max(1) as i32) as u32,
            TempoMode::Modern => {
                let accurate = freq as f64
                    * (60.0 / (ps.m_n_music_tempo.to_f64() * (ps.m_n_music_speed as u64 * ps.m_n_current_rows_per_beat as u64) as f64));
                let mut buffer_count = accurate as i32 as u32;
                ps.m_d_buffer_diff += accurate - buffer_count as f64;
                if ps.m_d_buffer_diff >= 1.0 {
                    buffer_count += 1;
                    ps.m_d_buffer_diff -= 1.0;
                } else if ps.m_d_buffer_diff <= -1.0 {
                    buffer_count -= 1;
                    ps.m_d_buffer_diff += 1.0;
                }
                buffer_count
            }
        };
        retval = muldivr_unsigned(retval, self.m_n_tempo_factor, 65536);
        retval.max(1)
    }

    /// `SetCurrentOrder()`
    pub fn set_current_order(&mut self, mut ord: u16) {
        while (ord as usize) < self.order.len() && self.order.get(ord as usize) == ModSequence::IGNORE {
            ord += 1;
        }
        if ord as usize >= self.order.len() {
            return;
        }
        for c in self.m_ps.chn.iter_mut() {
            c.n_period = 0;
            c.n_note = NOTE_NONE;
            c.n_portamento_dest = 0;
            c.n_command = CMD_NONE;
            c.n_pattern_loop_count = 0;
            c.n_pattern_loop = 0;
            c.n_vibrato_pos = 0;
            c.n_tremolo_pos = 0;
            c.n_panbrello_pos = 0;
            c.n_tremor_count = 0;
        }
        if ord == 0 {
            self.reset_play_pos();
        } else {
            let ps = &mut self.m_ps;
            ps.m_n_next_order = ord;
            ps.m_n_row = 0;
            ps.m_n_next_row = 0;
            ps.m_n_pattern = 0;
            ps.m_n_tick_count = TICKS_ROW_FINISHED;
            ps.m_n_buffer_count = 0;
            ps.m_n_pattern_delay = 0;
            ps.m_n_frame_delay = 0;
            ps.m_next_pat_start_row = 0;
        }
        self.m_song_flags &= !(SONG_FADINGSONG | SONG_ENDREACHED);
    }

    /// `ResetPlayPos()`
    pub fn reset_play_pos(&mut self) {
        for i in 0..MAX_CHANNELS {
            self.reset_channel(i, RESET_SET_POS_FULL);
        }
        self.m_song_flags &= !(SONG_FADINGSONG | SONG_ENDREACHED);
        let ps = &mut self.m_ps;
        ps.m_n_global_volume = self.m_n_default_global_volume as i32;
        ps.m_n_music_speed = self.m_n_default_speed;
        ps.m_n_music_tempo = self.m_n_default_tempo;
        ps.reset_global_volume_ramping();
        ps.m_n_next_order = 0;
        ps.m_n_next_row = 0;
        ps.m_n_tick_count = TICKS_ROW_FINISHED;
        ps.m_n_buffer_count = 0;
        ps.m_n_pattern_delay = 0;
        ps.m_n_frame_delay = 0;
        ps.m_next_pat_start_row = 0;
        ps.m_l_total_sample_count = 0;
    }

    /// `InitPlayer(true)`
    pub fn init_player(&mut self) {
        self.m_dry_l_ofs_vol = 0;
        self.m_dry_r_ofs_vol = 0;
    }

    /// `GetSampleIndex()`
    pub fn get_sample_index(&self, note: u8, instr: u32) -> u16 {
        let mut smp = 0u16;
        if self.m_n_instruments != 0 {
            if is_note(note) && instr <= self.m_n_instruments as u32 {
                if let Some(ins) = self.instruments[instr as usize].as_ref() {
                    smp = ins.keyboard[(note - NOTE_MIN) as usize];
                }
            }
        } else {
            smp = instr as u16;
        }
        if smp <= self.m_n_samples {
            smp
        } else {
            0
        }
    }
}
