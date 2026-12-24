//! The data model of libopenmpt 0.6.3 (soundlib/Snd_defs.h, modcommand.h, ModSample.h, ModInstrument.h,
//! ModChannel.h), with the same names so the port can be read against the source.
#![allow(dead_code)]

// --- MODTYPE ---
pub const MOD_TYPE_NONE: u32 = 0x00;
pub const MOD_TYPE_MOD: u32 = 0x01;
pub const MOD_TYPE_S3M: u32 = 0x02;
pub const MOD_TYPE_XM: u32 = 0x04;
pub const MOD_TYPE_MED: u32 = 0x08;
pub const MOD_TYPE_MTM: u32 = 0x10;
pub const MOD_TYPE_IT: u32 = 0x20;
pub const MOD_TYPE_669: u32 = 0x40;
pub const MOD_TYPE_ULT: u32 = 0x80;
pub const MOD_TYPE_STM: u32 = 0x100;
pub const MOD_TYPE_FAR: u32 = 0x200;
pub const MOD_TYPE_DTM: u32 = 0x400;
pub const MOD_TYPE_AMF: u32 = 0x800;
pub const MOD_TYPE_AMS: u32 = 0x1000;
pub const MOD_TYPE_DSM: u32 = 0x2000;
pub const MOD_TYPE_MDL: u32 = 0x4000;
pub const MOD_TYPE_OKT: u32 = 0x8000;
pub const MOD_TYPE_MID: u32 = 0x10000;
pub const MOD_TYPE_DMF: u32 = 0x20000;
pub const MOD_TYPE_PTM: u32 = 0x40000;
pub const MOD_TYPE_DBM: u32 = 0x80000;
pub const MOD_TYPE_MT2: u32 = 0x100000;
pub const MOD_TYPE_AMF0: u32 = 0x200000;
pub const MOD_TYPE_PSM: u32 = 0x400000;
pub const MOD_TYPE_J2B: u32 = 0x800000;
pub const MOD_TYPE_MPT: u32 = 0x1000000;
pub const MOD_TYPE_IMF: u32 = 0x2000000;
pub const MOD_TYPE_DIGI: u32 = 0x4000000;
pub const MOD_TYPE_STP: u32 = 0x8000000;
pub const MOD_TYPE_PLM: u32 = 0x10000000;
pub const MOD_TYPE_SFX: u32 = 0x20000000;

// --- ChannelFlags ---
pub const CHN_16BIT: u32 = 0x01;
pub const CHN_LOOP: u32 = 0x02;
pub const CHN_PINGPONGLOOP: u32 = 0x04;
pub const CHN_SUSTAINLOOP: u32 = 0x08;
pub const CHN_PINGPONGSUSTAIN: u32 = 0x10;
pub const CHN_PANNING: u32 = 0x20;
pub const CHN_STEREO: u32 = 0x40;
pub const CHN_REVERSE: u32 = 0x80;
pub const CHN_SURROUND: u32 = 0x100;
pub const CHN_ADLIB: u32 = 0x200;
pub const CHN_PINGPONGFLAG: u32 = 0x80;
pub const CHN_MUTE: u32 = 0x400;
pub const CHN_KEYOFF: u32 = 0x800;
pub const CHN_NOTEFADE: u32 = 0x1000;
pub const CHN_WRAPPED_LOOP: u32 = 0x2000;
pub const CHN_AMIGAFILTER: u32 = 0x4000;
pub const CHN_FILTER: u32 = 0x8000;
pub const CHN_VOLUMERAMP: u32 = 0x10000;
pub const CHN_VIBRATO: u32 = 0x20000;
pub const CHN_TREMOLO: u32 = 0x40000;
pub const CHN_PORTAMENTO: u32 = 0x80000;
pub const CHN_GLISSANDO: u32 = 0x100000;
pub const CHN_FASTVOLRAMP: u32 = 0x200000;
pub const CHN_EXTRALOUD: u32 = 0x400000;
pub const CHN_REVERB: u32 = 0x800000;
pub const CHN_NOREVERB: u32 = 0x1000000;
pub const CHN_SOLO: u32 = 0x2000000;
pub const CHN_NOFX: u32 = 0x4000000;
pub const CHN_SYNCMUTE: u32 = 0x8000000;
pub const SMP_MODIFIED: u32 = 0x2000;
pub const SMP_KEEPONDISK: u32 = 0x4000;
pub const SMP_NODEFAULTVOLUME: u32 = 0x8000;
pub const CHN_SAMPLEFLAGS: u32 =
    CHN_16BIT | CHN_LOOP | CHN_PINGPONGLOOP | CHN_SUSTAINLOOP | CHN_PINGPONGSUSTAIN | CHN_PANNING | CHN_STEREO | CHN_PINGPONGFLAG | CHN_REVERSE | CHN_SURROUND | CHN_ADLIB;
pub const CHN_CHANNELFLAGS: u32 = !CHN_SAMPLEFLAGS | CHN_SURROUND;

// --- EnvelopeFlags ---
pub const ENV_ENABLED: u8 = 0x01;
pub const ENV_LOOP: u8 = 0x02;
pub const ENV_SUSTAIN: u8 = 0x04;
pub const ENV_CARRY: u8 = 0x08;
pub const ENV_FILTER: u8 = 0x10;
pub const ENVELOPE_MIN: i32 = 0;
pub const ENVELOPE_MID: i32 = 32;
pub const ENVELOPE_MAX: i32 = 64;
pub const MAX_ENVPOINTS: usize = 240;
pub const ENV_RELEASE_NODE_UNSET: u8 = 0xFF;
pub const NOT_YET_RELEASED: i16 = -1;

pub const INS_SETPANNING: u8 = 0x01;
pub const INS_MUTE: u8 = 0x02;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EnvelopeType {
    Volume = 0,
    Panning = 1,
    Pitch = 2,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FilterMode {
    #[default]
    Unchanged = 0xFF,
    LowPass = 0,
    HighPass = 1,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum NewNoteAction {
    #[default]
    NoteCut = 0,
    Continue = 1,
    NoteOff = 2,
    NoteFade = 3,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DuplicateCheckType {
    #[default]
    None = 0,
    Note = 1,
    Sample = 2,
    Instrument = 3,
    Plugin = 4,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DuplicateNoteAction {
    #[default]
    NoteCut = 0,
    NoteOff = 1,
    NoteFade = 2,
}

// --- SongFlags ---
pub const SONG_FASTVOLSLIDES: u32 = 0x02;
pub const SONG_ITOLDEFFECTS: u32 = 0x04;
pub const SONG_ITCOMPATGXX: u32 = 0x08;
pub const SONG_LINEARSLIDES: u32 = 0x10;
pub const SONG_PATTERNLOOP: u32 = 0x20;
pub const SONG_STEP: u32 = 0x40;
pub const SONG_PAUSED: u32 = 0x80;
pub const SONG_FADINGSONG: u32 = 0x0100;
pub const SONG_ENDREACHED: u32 = 0x0200;
pub const SONG_FIRSTTICK: u32 = 0x1000;
pub const SONG_MPTFILTERMODE: u32 = 0x2000;
pub const SONG_SURROUNDPAN: u32 = 0x4000;
pub const SONG_EXFILTERRANGE: u32 = 0x8000;
pub const SONG_AMIGALIMITS: u32 = 0x1_0000;
pub const SONG_S3MOLDVIBRATO: u32 = 0x2_0000;
pub const SONG_BREAKTOROW: u32 = 0x8_0000;
pub const SONG_POSJUMP: u32 = 0x10_0000;
pub const SONG_PT_MODE: u32 = 0x20_0000;
pub const SONG_PLAYALLSONGS: u32 = 0x40_0000;
pub const SONG_ISAMIGA: u32 = 0x80_0000;
pub const SONG_IMPORTED: u32 = 0x100_0000;

pub const MAX_GLOBAL_VOLUME: u32 = 256;
pub const MAX_PATTERN_ROWS: u32 = 1024;
pub const MAX_ORDERS: usize = 65535;
pub const MAX_SAMPLES: usize = 4000;
pub const MAX_INSTRUMENTS: usize = 256;
pub const MAX_BASECHANNELS: usize = 127;
pub const MAX_CHANNELS: usize = 256;
pub const MAX_SAMPLE_LENGTH: u32 = 0x1000_0000;
pub const ROWINDEX_INVALID: u32 = u32::MAX;
pub const ORDERINDEX_INVALID: u16 = u16::MAX;
pub const PATTERNINDEX_INVALID: u16 = u16::MAX;
pub const CHANNELINDEX_INVALID: u16 = u16::MAX;

// --- ResamplingMode ---
pub const SRCMODE_NEAREST: u8 = 0;
pub const SRCMODE_LINEAR: u8 = 1;
pub const SRCMODE_CUBIC: u8 = 2;
pub const SRCMODE_SINC8: u8 = 4;
pub const SRCMODE_SINC8LP: u8 = 3;
pub const SRCMODE_DEFAULT: u8 = 5;
pub const SRCMODE_AMIGA: u8 = 0xFF;

// --- VibratoType ---
pub const VIB_SINE: u8 = 0;
pub const VIB_SQUARE: u8 = 1;
pub const VIB_RAMP_UP: u8 = 2;
pub const VIB_RAMP_DOWN: u8 = 3;
pub const VIB_RANDOM: u8 = 4;

// --- Mixer.h ---
pub const MIXING_ATTENUATION: u32 = 4;
pub const MIXING_FRACTIONAL_BITS: u32 = 27;
pub const MIXING_FILTER_PRECISION: u32 = 24;
pub const MIXBUFFERSIZE: usize = 512;
pub const VOLUMERAMPPRECISION: u32 = 12;
pub const INTERPOLATION_MAX_LOOKAHEAD: u32 = 4;
pub const INTERPOLATION_LOOKAHEAD_BUFFER_SIZE: u32 = 16;
pub const MAX_SAMPLING_POINT_SIZE: u32 = 4;

// --- notes (ModCommand::NOTE) ---
pub const NOTE_NONE: u8 = 0;
pub const NOTE_MIN: u8 = 1;
pub const NOTE_MAX: u8 = 120;
pub const NOTE_MIDDLEC: u8 = 5 * 12 + NOTE_MIN;
pub const NOTE_KEYOFF: u8 = 0xFF;
pub const NOTE_NOTECUT: u8 = 0xFE;
pub const NOTE_FADE: u8 = 0xFD;
pub const NOTE_PC: u8 = 0xFC;
pub const NOTE_PCS: u8 = 0xFB;
pub const NOTE_MIN_SPECIAL: u8 = NOTE_PCS;
pub const NOTE_MAX_SPECIAL: u8 = NOTE_KEYOFF;

// --- VolumeCommand ---
pub const VOLCMD_NONE: u8 = 0;
pub const VOLCMD_VOLUME: u8 = 1;
pub const VOLCMD_PANNING: u8 = 2;
pub const VOLCMD_VOLSLIDEUP: u8 = 3;
pub const VOLCMD_VOLSLIDEDOWN: u8 = 4;
pub const VOLCMD_FINEVOLUP: u8 = 5;
pub const VOLCMD_FINEVOLDOWN: u8 = 6;
pub const VOLCMD_VIBRATOSPEED: u8 = 7;
pub const VOLCMD_VIBRATODEPTH: u8 = 8;
pub const VOLCMD_PANSLIDELEFT: u8 = 9;
pub const VOLCMD_PANSLIDERIGHT: u8 = 10;
pub const VOLCMD_TONEPORTAMENTO: u8 = 11;
pub const VOLCMD_PORTAUP: u8 = 12;
pub const VOLCMD_PORTADOWN: u8 = 13;
pub const VOLCMD_PLAYCONTROL: u8 = 14;
pub const VOLCMD_OFFSET: u8 = 15;

// --- EffectCommand ---
pub const CMD_NONE: u8 = 0;
pub const CMD_ARPEGGIO: u8 = 1;
pub const CMD_PORTAMENTOUP: u8 = 2;
pub const CMD_PORTAMENTODOWN: u8 = 3;
pub const CMD_TONEPORTAMENTO: u8 = 4;
pub const CMD_VIBRATO: u8 = 5;
pub const CMD_TONEPORTAVOL: u8 = 6;
pub const CMD_VIBRATOVOL: u8 = 7;
pub const CMD_TREMOLO: u8 = 8;
pub const CMD_PANNING8: u8 = 9;
pub const CMD_OFFSET: u8 = 10;
pub const CMD_VOLUMESLIDE: u8 = 11;
pub const CMD_POSITIONJUMP: u8 = 12;
pub const CMD_VOLUME: u8 = 13;
pub const CMD_PATTERNBREAK: u8 = 14;
pub const CMD_RETRIG: u8 = 15;
pub const CMD_SPEED: u8 = 16;
pub const CMD_TEMPO: u8 = 17;
pub const CMD_TREMOR: u8 = 18;
pub const CMD_MODCMDEX: u8 = 19;
pub const CMD_S3MCMDEX: u8 = 20;
pub const CMD_CHANNELVOLUME: u8 = 21;
pub const CMD_CHANNELVOLSLIDE: u8 = 22;
pub const CMD_GLOBALVOLUME: u8 = 23;
pub const CMD_GLOBALVOLSLIDE: u8 = 24;
pub const CMD_KEYOFF: u8 = 25;
pub const CMD_FINEVIBRATO: u8 = 26;
pub const CMD_PANBRELLO: u8 = 27;
pub const CMD_XFINEPORTAUPDOWN: u8 = 28;
pub const CMD_PANNINGSLIDE: u8 = 29;
pub const CMD_SETENVPOSITION: u8 = 30;
pub const CMD_MIDI: u8 = 31;
pub const CMD_SMOOTHMIDI: u8 = 32;
pub const CMD_DELAYCUT: u8 = 33;
pub const CMD_XPARAM: u8 = 34;
pub const CMD_FINETUNE: u8 = 35;
pub const CMD_FINETUNE_SMOOTH: u8 = 36;
pub const CMD_DUMMY: u8 = 37;
pub const CMD_NOTESLIDEUP: u8 = 38;
pub const CMD_NOTESLIDEDOWN: u8 = 39;
pub const CMD_NOTESLIDEUPRETRIG: u8 = 40;
pub const CMD_NOTESLIDEDOWNRETRIG: u8 = 41;
pub const CMD_REVERSEOFFSET: u8 = 42;
pub const CMD_DBMECHO: u8 = 43;
pub const CMD_OFFSETPERCENTAGE: u8 = 44;
pub const CMD_DIGIREVERSESAMPLE: u8 = 45;

/// `SamplePosition`: 32.32 fixed point
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct SamplePosition(pub i64);

impl SamplePosition {
    pub const fn new(int_part: i32, fract: u32) -> Self {
        SamplePosition(((int_part as i64) * (1i64 << 32)) | fract as i64)
    }
    pub fn ratio(dividend: u32, divisor: u32) -> Self {
        SamplePosition(((dividend as i64) << 32) / divisor as i64)
    }
    pub fn from_f64(pos: f64) -> Self {
        SamplePosition((pos * 4294967296.0) as i64)
    }
    pub fn set(&mut self, int_part: i32, fract: u32) -> &mut Self {
        self.0 = ((int_part as i64) << 32) | fract as i64;
        self
    }
    pub fn set_int(&mut self, int_part: i32) -> &mut Self {
        self.0 = ((int_part as i64) << 32) | self.fract() as i64;
        self
    }
    pub fn uint(self) -> u32 {
        ((self.0 as u64) >> 32) as u32
    }
    pub fn int(self) -> i32 {
        ((self.0 as u64) >> 32) as i32
    }
    pub fn fract(self) -> u32 {
        self.0 as u32
    }
    pub fn inverted_fract(self) -> Self {
        SamplePosition(0x1_0000_0000i64 - self.fract() as i64)
    }
    pub fn negate(&mut self) {
        self.0 = -self.0;
    }
    pub fn is_zero(self) -> bool {
        self.0 == 0
    }
    pub fn is_positive(self) -> bool {
        self.0 > 0
    }
    pub fn is_negative(self) -> bool {
        self.0 < 0
    }
    pub fn is_unity(self) -> bool {
        self.0 == 0x1_0000_0000
    }
    pub fn remove_int(&mut self) {
        self.0 &= 0xFFFF_FFFF;
    }
    pub fn mul_div(&mut self, mul: u32, div: u32) {
        self.0 = (self.0 * mul as i64) / div as i64;
    }
}

impl std::ops::Add for SamplePosition {
    type Output = SamplePosition;
    fn add(self, o: Self) -> Self {
        SamplePosition(self.0.wrapping_add(o.0))
    }
}
impl std::ops::Sub for SamplePosition {
    type Output = SamplePosition;
    fn sub(self, o: Self) -> Self {
        SamplePosition(self.0.wrapping_sub(o.0))
    }
}
impl std::ops::AddAssign for SamplePosition {
    fn add_assign(&mut self, o: Self) {
        self.0 = self.0.wrapping_add(o.0);
    }
}
impl std::ops::SubAssign for SamplePosition {
    fn sub_assign(&mut self, o: Self) {
        self.0 = self.0.wrapping_sub(o.0);
    }
}
impl std::ops::Mul<i64> for SamplePosition {
    type Output = SamplePosition;
    fn mul(self, o: i64) -> Self {
        SamplePosition(self.0.wrapping_mul(o))
    }
}
impl std::ops::Div<SamplePosition> for SamplePosition {
    type Output = i64;
    fn div(self, o: Self) -> i64 {
        self.0 / o.0
    }
}

/// `TEMPO` (`FPInt<10000, uint32>`)
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Tempo(pub u32);

impl Tempo {
    pub const FRACT_FACT: u32 = 10000;
    pub fn new(int_part: u32, fract: u32) -> Self {
        Tempo(int_part * Self::FRACT_FACT + fract % Self::FRACT_FACT)
    }
    pub fn int(self) -> u32 {
        self.0 / Self::FRACT_FACT
    }
    pub fn fract(self) -> u32 {
        self.0 % Self::FRACT_FACT
    }
    pub fn raw(self) -> u32 {
        self.0
    }
    pub fn to_f64(self) -> f64 {
        self.0 as f64 / Self::FRACT_FACT as f64
    }
}

/// `ModCommand`: one pattern cell
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct ModCommand {
    pub note: u8,
    pub instr: u8,
    pub volcmd: u8,
    pub command: u8,
    pub vol: u8,
    pub param: u8,
}

impl ModCommand {
    pub fn is_note(&self) -> bool {
        is_note(self.note)
    }
    pub fn is_special_note(&self) -> bool {
        (NOTE_MIN_SPECIAL..=NOTE_MAX_SPECIAL).contains(&self.note)
    }
    pub fn is_pc_note(&self) -> bool {
        self.note == NOTE_PC || self.note == NOTE_PCS
    }
    pub fn is_empty(&self) -> bool {
        self.note == NOTE_NONE && self.instr == 0 && self.volcmd == VOLCMD_NONE && self.command == CMD_NONE
    }
    pub fn is_portamento(&self) -> bool {
        self.command == CMD_TONEPORTAMENTO || self.command == CMD_TONEPORTAVOL || self.volcmd == VOLCMD_TONEPORTAMENTO
    }
    pub fn is_global_command(&self) -> bool {
        is_global_command(self.command, self.param)
    }

    /// `ExtendedMODtoS3MEffect()`: an Exx command (MOD) as Sxx (S3M)
    pub fn extended_mod_to_s3m_effect(&mut self) {
        if self.command != CMD_MODCMDEX {
            return;
        }
        self.command = CMD_S3MCMDEX;
        let p = self.param;
        match p & 0xF0 {
            0x00 => self.command = CMD_NONE,
            0x10 => {
                self.command = CMD_PORTAMENTOUP;
                self.param |= 0xF0;
            }
            0x20 => {
                self.command = CMD_PORTAMENTODOWN;
                self.param |= 0xF0;
            }
            0x30 => self.param = (p & 0x0F) | 0x10,
            0x40 => self.param = (p & 0x03) | 0x30,
            0x50 => self.param = (p & 0x0F) | 0x20,
            0x60 => self.param = (p & 0x0F) | 0xB0,
            0x70 => self.param = (p & 0x03) | 0x40,
            0x90 => {
                self.command = CMD_RETRIG;
                self.param = p & 0x0F;
            }
            0xA0 => {
                if p & 0x0F != 0 {
                    self.command = CMD_VOLUMESLIDE;
                    self.param = (p << 4) | 0x0F;
                } else {
                    self.command = CMD_NONE;
                }
            }
            0xB0 => {
                if p & 0x0F != 0 {
                    self.command = CMD_VOLUMESLIDE;
                    self.param = 0xF0 | (p & 0x0F).min(0x0E);
                } else {
                    self.command = CMD_NONE;
                }
            }
            0xC0 => {
                if p == 0xC0 {
                    self.command = CMD_NONE;
                    self.note = NOTE_NOTECUT;
                }
            }
            0xD0 => {
                if p == 0xD0 {
                    self.command = CMD_NONE;
                }
            }
            _ => {}
        }
    }
}

pub fn is_note(note: u8) -> bool {
    (NOTE_MIN..=NOTE_MAX).contains(&note)
}

/// `ModCommand::IsGlobalCommand()`
pub fn is_global_command(command: u8, param: u8) -> bool {
    match command {
        CMD_POSITIONJUMP | CMD_PATTERNBREAK | CMD_SPEED | CMD_TEMPO | CMD_GLOBALVOLUME | CMD_GLOBALVOLSLIDE | CMD_MIDI | CMD_SMOOTHMIDI | CMD_DBMECHO => true,
        CMD_MODCMDEX => matches!(param & 0xF0, 0x00 | 0x60 | 0xE0),
        CMD_XFINEPORTAUPDOWN | CMD_S3MCMDEX => matches!(param & 0xF0, 0x60 | 0x90 | 0xB0 | 0xE0),
        _ => false,
    }
}

/// `ModSample`. The sample data is kept as OpenMPT allocates it: `data` holds the frames with the
/// interpolation lookahead space around them (see [`ModSample::allocate`]); `base` is the byte offset of the
/// first frame in `data` (the C++ `pData.pSample`).
#[derive(Clone)]
pub struct ModSample {
    pub n_length: u32,
    pub n_loop_start: u32,
    pub n_loop_end: u32,
    pub n_sustain_start: u32,
    pub n_sustain_end: u32,
    pub data: Vec<u8>,
    pub base: usize,
    pub n_c5_speed: u32,
    pub n_pan: u16,
    pub n_volume: u16,
    pub n_global_vol: u16,
    pub u_flags: u32,
    pub relative_tone: i8,
    pub n_fine_tune: i8,
    pub n_vib_type: u8,
    pub n_vib_sweep: u8,
    pub n_vib_depth: u8,
    pub n_vib_rate: u8,
    pub root_note: u8,
    pub name: String,
}

impl Default for ModSample {
    fn default() -> Self {
        let mut s = ModSample {
            n_length: 0,
            n_loop_start: 0,
            n_loop_end: 0,
            n_sustain_start: 0,
            n_sustain_end: 0,
            data: Vec::new(),
            base: 0,
            n_c5_speed: 0,
            n_pan: 0,
            n_volume: 0,
            n_global_vol: 0,
            u_flags: 0,
            relative_tone: 0,
            n_fine_tune: 0,
            n_vib_type: 0,
            n_vib_sweep: 0,
            n_vib_depth: 0,
            n_vib_rate: 0,
            root_note: 0,
            name: String::new(),
        };
        s.initialize(MOD_TYPE_NONE);
        s
    }
}

impl ModSample {
    /// `Initialize()`
    pub fn initialize(&mut self, ty: u32) {
        self.data.clear();
        self.base = 0;
        self.n_length = 0;
        self.n_loop_start = 0;
        self.n_loop_end = 0;
        self.n_sustain_start = 0;
        self.n_sustain_end = 0;
        self.n_c5_speed = 8363;
        self.n_pan = 128;
        self.n_volume = 256;
        self.n_global_vol = 64;
        self.u_flags &= !(CHN_PANNING | CHN_SUSTAINLOOP | CHN_LOOP | CHN_PINGPONGLOOP | CHN_PINGPONGSUSTAIN | CHN_ADLIB | SMP_MODIFIED | SMP_KEEPONDISK);
        if ty == MOD_TYPE_XM {
            self.u_flags |= CHN_PANNING;
        }
        self.relative_tone = 0;
        self.n_fine_tune = 0;
        self.n_vib_type = VIB_SINE;
        self.n_vib_sweep = 0;
        self.n_vib_depth = 0;
        self.n_vib_rate = 0;
        self.root_note = 0;
    }
    pub fn has_sample_data(&self) -> bool {
        !self.data.is_empty() && self.n_length != 0
    }
    pub fn elementary_size(&self) -> u32 {
        if self.u_flags & CHN_16BIT != 0 {
            2
        } else {
            1
        }
    }
    pub fn num_channels(&self) -> u32 {
        if self.u_flags & CHN_STEREO != 0 {
            2
        } else {
            1
        }
    }
    pub fn bytes_per_sample(&self) -> u32 {
        self.elementary_size() * self.num_channels()
    }
    pub fn sample_size_in_bytes(&self) -> u32 {
        self.n_length * self.bytes_per_sample()
    }
    pub fn has_loop(&self) -> bool {
        self.u_flags & CHN_LOOP != 0 && self.n_loop_end > self.n_loop_start
    }
    pub fn has_sustain_loop(&self) -> bool {
        self.u_flags & CHN_SUSTAINLOOP != 0 && self.n_sustain_end > self.n_sustain_start
    }

    /// `AllocateSample()`: room for `n_length` frames, silenced, with the lookahead space
    /// (`GetRealSampleBufferSize()`); false if the sample is too big
    pub fn allocate(&mut self) -> bool {
        self.data.clear();
        self.base = 0;
        let n = self.n_length;
        let lookahead = (MAX_SAMPLING_POINT_SIZE + 1 + 4 + 4) * INTERPOLATION_LOOKAHEAD_BUFFER_SIZE;
        if n == 0 || n > MAX_SAMPLE_LENGTH {
            return false;
        }
        let total = (n + lookahead) as usize * self.bytes_per_sample() as usize;
        self.data = vec![0; total];
        self.base = (INTERPOLATION_LOOKAHEAD_BUFFER_SIZE * MAX_SAMPLING_POINT_SIZE) as usize;
        true
    }

    /// `SanitizeLoops()`
    pub fn sanitize_loops(&mut self) {
        self.n_sustain_end = self.n_sustain_end.min(self.n_length);
        self.n_loop_end = self.n_loop_end.min(self.n_length);
        if self.n_sustain_start >= self.n_sustain_end {
            self.n_sustain_start = 0;
            self.n_sustain_end = 0;
            self.u_flags &= !(CHN_SUSTAINLOOP | CHN_PINGPONGSUSTAIN);
        }
        if self.n_loop_start >= self.n_loop_end {
            self.n_loop_start = 0;
            self.n_loop_end = 0;
            self.u_flags &= !(CHN_LOOP | CHN_PINGPONGLOOP);
        }
    }

    fn get(&self, elem: isize) -> i32 {
        let at = self.base as isize + elem * self.elementary_size() as isize;
        if self.elementary_size() == 2 {
            i16::from_le_bytes([self.data[at as usize], self.data[at as usize + 1]]) as i32
        } else {
            self.data[at as usize] as i8 as i32
        }
    }
    fn put(&mut self, elem: isize, v: i32) {
        let at = (self.base as isize + elem * self.elementary_size() as isize) as usize;
        if self.elementary_size() == 2 {
            self.data[at..at + 2].copy_from_slice(&(v as i16).to_le_bytes());
        } else {
            self.data[at] = v as i8 as u8;
        }
    }

    /// `PrecomputeLoop<T>`: the loop's wrap-around copy at element `target` (from the loop at element `start`)
    fn precompute_loop(&mut self, target: isize, start: isize, loop_end: u32, pingpong: bool, it_ping_pong_mode: bool) {
        if loop_end == 0 {
            return;
        }
        let nc = self.num_channels() as isize;
        for direction in [true, false] {
            let num = 2 * INTERPOLATION_LOOKAHEAD_BUFFER_SIZE as i32 + if direction { 1 } else { 0 };
            let mut dest = target + nc * (2 * INTERPOLATION_LOOKAHEAD_BUFFER_SIZE as isize - 1);
            let mut read = loop_end - 1;
            let write_inc: isize = if direction { 1 } else { -1 };
            let mut read_inc: i32 = write_inc as i32;
            for _ in 0..num {
                for c in 0..nc {
                    let v = self.get(start + read as isize * nc + c);
                    self.put(dest + c, v);
                }
                dest += write_inc * nc;
                if read == loop_end - 1 && read_inc > 0 {
                    if pingpong {
                        read_inc = -1;
                        if it_ping_pong_mode && read > 0 {
                            read -= 1;
                        }
                    } else {
                        read = 0;
                    }
                } else if read == 0 && read_inc < 0 {
                    if pingpong {
                        read_inc = 1;
                    } else {
                        read = loop_end - 1;
                    }
                } else {
                    read = (read as i32 + read_inc) as u32;
                }
            }
        }
    }

    /// `PrecomputeLoops()` (without updating playing channels: done before playback here)
    pub fn precompute_loops(&mut self, it_ping_pong_mode: bool) {
        if !self.has_sample_data() {
            return;
        }
        self.sanitize_loops();
        let nc = self.num_channels() as isize;
        let copy = nc * INTERPOLATION_LOOKAHEAD_BUFFER_SIZE as isize;
        let after = self.n_length as isize * nc;
        let loop_la = after + copy;
        let sustain_la = loop_la + 4 * copy;
        for i in 0..INTERPOLATION_LOOKAHEAD_BUFFER_SIZE as isize {
            for c in 0..nc {
                let v = self.get(after - nc + c);
                self.put(after + i * nc + c, v);
                let v = self.get(c);
                self.put(-(i + 1) * nc + c, v);
            }
        }
        if self.u_flags & CHN_LOOP != 0 {
            let (s, e, pp) = (self.n_loop_start, self.n_loop_end, self.u_flags & CHN_PINGPONGLOOP != 0);
            self.precompute_loop(loop_la, s as isize * nc, e - s, pp, it_ping_pong_mode);
        }
        if self.u_flags & CHN_SUSTAINLOOP != 0 {
            let (s, e, pp) = (self.n_sustain_start, self.n_sustain_end, self.u_flags & CHN_PINGPONGSUSTAIN != 0);
            self.precompute_loop(sustain_la, s as isize * nc, e - s, pp, it_ping_pong_mode);
        }
    }

    /// `TransposeToFrequency(transpose, finetune)`
    pub fn transpose_to_frequency(transpose: i32, finetune: i32) -> u32 {
        let v = (2.0f64.powf((transpose as f64 * 128.0 + finetune as f64) * (1.0 / (12.0 * 128.0))) * 8363.0).round();
        v.clamp(0.0, u32::MAX as f64) as u32
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct EnvelopeNode {
    pub tick: u16,
    pub value: u8,
}

/// `InstrumentEnvelope`
#[derive(Clone, Default, Debug)]
pub struct InstrumentEnvelope {
    pub nodes: Vec<EnvelopeNode>,
    pub dw_flags: u8,
    pub n_loop_start: u8,
    pub n_loop_end: u8,
    pub n_sustain_start: u8,
    pub n_sustain_end: u8,
    pub n_release_node: u8,
}

impl InstrumentEnvelope {
    pub fn new() -> Self {
        InstrumentEnvelope { n_release_node: ENV_RELEASE_NODE_UNSET, ..Default::default() }
    }
    pub fn size(&self) -> u32 {
        self.nodes.len() as u32
    }
    pub fn has(&self, f: u8) -> bool {
        self.dw_flags & f != 0
    }
    pub fn set(&mut self, f: u8, on: bool) {
        if on {
            self.dw_flags |= f;
        } else {
            self.dw_flags &= !f;
        }
    }
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
    pub fn back(&self) -> EnvelopeNode {
        *self.nodes.last().unwrap()
    }

    /// `Sanitize(maxValue)`
    pub fn sanitize(&mut self, max_value: u8) {
        if !self.nodes.is_empty() {
            self.nodes[0].tick = 0;
            self.nodes[0].value = self.nodes[0].value.min(max_value);
            for i in 1..self.nodes.len() {
                self.nodes[i].tick = self.nodes[i].tick.max(self.nodes[i - 1].tick);
                self.nodes[i].value = self.nodes[i].value.min(max_value);
            }
        }
        let last = (self.nodes.len() as u8).wrapping_sub(1);
        self.n_loop_end = self.n_loop_end.min(last);
        self.n_loop_start = self.n_loop_start.min(self.n_loop_end);
        self.n_sustain_end = self.n_sustain_end.min(last);
        self.n_sustain_start = self.n_sustain_start.min(self.n_sustain_end);
        if self.n_release_node != ENV_RELEASE_NODE_UNSET {
            self.n_release_node = self.n_release_node.min(last);
        }
    }

    /// `GetValueFromPosition(position, rangeOut, rangeIn = ENVELOPE_MAX)`
    pub fn get_value_from_position(&self, position: i32, range_out: i32, range_in: i32) -> i32 {
        let size = self.nodes.len() as u32;
        let mut pt = size - 1;
        const ENV_PRECISION: i32 = 1 << 16;
        for i in 0..size - 1 {
            if position <= self.nodes[i as usize].tick as i32 {
                pt = i;
                break;
            }
        }
        let x2 = self.nodes[pt as usize].tick as i32;
        let mut value: i32 = 0;
        if position >= x2 {
            value = self.nodes[pt as usize].value as i32 * ENV_PRECISION / range_in;
        } else {
            let mut x1 = 0;
            if pt != 0 {
                value = self.nodes[pt as usize - 1].value as i32 * ENV_PRECISION / range_in;
                x1 = self.nodes[pt as usize - 1].tick as i32;
            }
            if x2 > x1 && position > x1 {
                let a = position - x1;
                let b = self.nodes[pt as usize].value as i32 * ENV_PRECISION / range_in - value;
                value += ((a as i64 * b as i64) / (x2 - x1) as i64) as i32;
            }
        }
        value = value.clamp(0, ENV_PRECISION);
        (value * range_out + ENV_PRECISION / 2) / ENV_PRECISION
    }
}

/// `ModInstrument`
#[derive(Clone)]
pub struct ModInstrument {
    pub n_fade_out: u32,
    pub n_global_vol: u32,
    pub n_pan: u32,
    pub n_vol_ramp_up: u16,
    pub resampling: u8,
    pub dw_flags: u8,
    pub n_nna: NewNoteAction,
    pub n_dct: DuplicateCheckType,
    pub n_dna: DuplicateNoteAction,
    pub n_pan_swing: u8,
    pub n_vol_swing: u8,
    pub n_ifc: u8,
    pub n_ifr: u8,
    pub n_cut_swing: u8,
    pub n_res_swing: u8,
    pub filter_mode: FilterMode,
    pub n_pps: i8,
    pub n_ppc: u8,
    pub midi_pwd: i8,
    pub n_midi_channel: u8,
    pub n_mix_plug: u8,
    pub pitch_to_tempo_lock: Tempo,
    pub vol_env: InstrumentEnvelope,
    pub pan_env: InstrumentEnvelope,
    pub pitch_env: InstrumentEnvelope,
    pub note_map: [u8; 128],
    pub keyboard: [u16; 128],
    pub name: String,
}

impl ModInstrument {
    /// `ModInstrument(SAMPLEINDEX sample = 0)`
    pub fn new(sample: u16) -> Self {
        let mut i = ModInstrument {
            n_fade_out: 256,
            n_global_vol: 64,
            n_pan: 32 * 4,
            n_vol_ramp_up: 0,
            resampling: SRCMODE_DEFAULT,
            dw_flags: 0,
            n_nna: NewNoteAction::NoteCut,
            n_dct: DuplicateCheckType::None,
            n_dna: DuplicateNoteAction::NoteCut,
            n_pan_swing: 0,
            n_vol_swing: 0,
            n_ifc: 0,
            n_ifr: 0,
            n_cut_swing: 0,
            n_res_swing: 0,
            filter_mode: FilterMode::Unchanged,
            n_pps: 0,
            n_ppc: NOTE_MIDDLEC - NOTE_MIN,
            midi_pwd: 2,
            n_midi_channel: 0,
            n_mix_plug: 0,
            pitch_to_tempo_lock: Tempo(0),
            vol_env: InstrumentEnvelope::new(),
            pan_env: InstrumentEnvelope::new(),
            pitch_env: InstrumentEnvelope::new(),
            note_map: [0; 128],
            keyboard: [sample; 128],
            name: String::new(),
        };
        i.reset_note_map();
        i
    }
    /// `Sanitize(modType)`
    pub fn sanitize(&mut self, mod_type: u32) {
        self.n_fade_out = self.n_fade_out.min(65536);
        self.n_global_vol = self.n_global_vol.min(64);
        self.n_pan = self.n_pan.min(256);
        self.n_midi_channel = self.n_midi_channel.min(17);
        self.n_pan_swing = self.n_pan_swing.min(64);
        self.n_vol_swing = self.n_vol_swing.min(100);
        self.n_pps = self.n_pps.clamp(-32, 32);
        self.n_cut_swing = self.n_cut_swing.min(64);
        self.n_res_swing = self.n_res_swing.min(64);
        let range = if mod_type == MOD_TYPE_AMS { 255 } else { ENVELOPE_MAX as u8 };
        self.vol_env.sanitize(ENVELOPE_MAX as u8);
        self.pan_env.sanitize(ENVELOPE_MAX as u8);
        self.pitch_env.sanitize(range);
        for (i, n) in self.note_map.iter_mut().enumerate() {
            if *n < NOTE_MIN || *n > NOTE_MAX {
                *n = i as u8 + NOTE_MIN;
            }
        }
        if self.resampling >= SRCMODE_DEFAULT {
            self.resampling = SRCMODE_DEFAULT;
        }
    }
    /// `HasValidMIDIChannel()`
    pub fn has_valid_midi_channel(&self) -> bool {
        self.n_midi_channel >= 1 && self.n_midi_channel <= 17
    }
    pub fn reset_note_map(&mut self) {
        for (n, v) in self.note_map.iter_mut().enumerate() {
            *v = (n + 1) as u8;
        }
    }
    pub fn is_cutoff_enabled(&self) -> bool {
        self.n_ifc & 0x80 != 0
    }
    pub fn is_resonance_enabled(&self) -> bool {
        self.n_ifr & 0x80 != 0
    }
    pub fn cutoff(&self) -> u8 {
        self.n_ifc & 0x7F
    }
    pub fn resonance(&self) -> u8 {
        self.n_ifr & 0x7F
    }
    pub fn envelope(&self, t: EnvelopeType) -> &InstrumentEnvelope {
        match t {
            EnvelopeType::Volume => &self.vol_env,
            EnvelopeType::Panning => &self.pan_env,
            EnvelopeType::Pitch => &self.pitch_env,
        }
    }
}

/// `ModChannel::EnvInfo`
#[derive(Clone, Copy, Debug)]
pub struct EnvInfo {
    pub n_env_position: u32,
    pub n_env_value_at_release_jump: i16,
    pub flags: u8,
}

impl Default for EnvInfo {
    fn default() -> Self {
        EnvInfo { n_env_position: 0, n_env_value_at_release_jump: NOT_YET_RELEASED, flags: 0 }
    }
}

impl EnvInfo {
    pub fn reset(&mut self) {
        self.n_env_position = 0;
        self.n_env_value_at_release_jump = NOT_YET_RELEASED;
    }
}

/// Where a channel reads sample data from (the C++ `pCurrentSample` pointer): a sample slot and a byte
/// offset into its `data`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SamplePtr {
    pub sample: u16,
    pub offset: isize,
}

/// `ModChannel`
#[derive(Clone, Default)]
pub struct ModChannel {
    pub position: SamplePosition,
    pub increment: SamplePosition,
    pub p_current_sample: Option<SamplePtr>,
    pub left_vol: i32,
    pub right_vol: i32,
    pub left_ramp: i32,
    pub right_ramp: i32,
    pub ramp_left_vol: i32,
    pub ramp_right_vol: i32,
    pub n_filter_y: [[i32; 2]; 2],
    pub n_filter_a0: i32,
    pub n_filter_b0: i32,
    pub n_filter_b1: i32,
    pub n_filter_hp: i32,
    pub n_length: u32,
    pub n_loop_start: u32,
    pub n_loop_end: u32,
    pub dw_flags: u32,
    pub n_r_ofs: i32,
    pub n_l_ofs: i32,
    pub n_ramp_length: u32,
    /// `pModSample` as a sample index (0 is a valid empty slot in OpenMPT too)
    pub p_mod_sample: Option<u16>,
    /// `pModInstrument` as an instrument index
    pub p_mod_instrument: Option<u16>,
    pub prev_note_offset: u32,
    pub old_offset: u32,
    pub dw_old_flags: u32,
    pub new_left_vol: i32,
    pub new_right_vol: i32,
    pub n_real_volume: i32,
    pub n_real_pan: i32,
    pub n_volume: i32,
    pub n_pan: i32,
    pub n_fade_out_vol: i32,
    pub n_period: i32,
    pub n_c5_speed: i32,
    pub n_portamento_dest: i32,
    pub cached_period: i32,
    pub glissando_period: i32,
    pub n_calc_volume: i32,
    pub vol_env: EnvInfo,
    pub pan_env: EnvInfo,
    pub pitch_env: EnvInfo,
    pub n_global_vol: i32,
    pub n_ins_vol: i32,
    pub n_auto_vib_depth: i32,
    pub n_efx_offset: u32,
    pub n_pattern_loop: u32,
    pub portamento_slide: u16,
    pub n_transpose: i16,
    pub n_fine_tune: i16,
    pub micro_tuning: i16,
    pub n_vol_swing: i16,
    pub n_pan_swing: i16,
    pub n_cut_swing: i16,
    pub n_res_swing: i16,
    pub n_restore_pan_on_new_note: u16,
    pub n_master_chn: u16,
    pub row_command: ModCommand,
    pub resampling_mode: u8,
    pub n_restore_resonance_on_new_note: u8,
    pub n_restore_cutoff_on_new_note: u8,
    pub n_note: u8,
    pub n_nna: NewNoteAction,
    pub n_last_note: u8,
    pub n_arpeggio_last_note: u8,
    pub n_arpeggio_base_note: u8,
    pub n_new_note: u8,
    pub n_new_ins: u8,
    pub n_old_ins: u8,
    pub n_command: u8,
    pub n_arpeggio: u8,
    pub n_retrig_param: u8,
    pub n_retrig_count: u8,
    pub n_old_volume_slide: u8,
    pub n_old_fine_vol_up_down: u8,
    pub n_old_porta_up: u8,
    pub n_old_porta_down: u8,
    pub n_old_fine_porta_up_down: u8,
    pub n_old_extra_fine_porta_up_down: u8,
    pub n_old_pan_slide: u8,
    pub n_old_chn_vol_slide: u8,
    pub n_old_global_vol_slide: u8,
    pub n_auto_vib_pos: u8,
    pub n_vibrato_pos: u8,
    pub n_tremolo_pos: u8,
    pub n_panbrello_pos: u8,
    pub n_vibrato_type: u8,
    pub n_vibrato_speed: u8,
    pub n_vibrato_depth: u8,
    pub n_tremolo_type: u8,
    pub n_tremolo_speed: u8,
    pub n_tremolo_depth: u8,
    pub n_panbrello_type: u8,
    pub n_panbrello_speed: u8,
    pub n_panbrello_depth: u8,
    pub n_panbrello_offset: i8,
    pub n_panbrello_random_memory: i8,
    pub n_old_cmd_ex: u8,
    pub n_old_vol_param: u8,
    pub n_old_tempo: u8,
    pub n_old_hi_offset: u8,
    pub n_cut_off: u8,
    pub n_resonance: u8,
    pub n_tremor_count: u8,
    pub n_tremor_param: u8,
    pub n_pattern_loop_count: u8,
    pub n_left_vu: u8,
    pub n_right_vu: u8,
    pub n_active_macro: u8,
    pub n_filter_mode: FilterMode,
    pub n_efx_speed: u8,
    pub n_efx_delay: u8,
    pub note_slide_param: u8,
    pub note_slide_counter: u8,
    pub last_zxx_param: u8,
    pub is_first_tick: bool,
    pub trigger_note: bool,
    pub is_preview_note: bool,
    pub is_paused: bool,
    pub porta_target_reached: bool,
    pub m_re_calculate_freq_on_first_tick: bool,
    pub m_calculate_freq: bool,
    pub m_portamento_fine_steps: i32,
    pub m_portamento_tick_slide: i32,
}

impl ModChannel {
    pub fn has(&self, f: u32) -> bool {
        self.dw_flags & f != 0
    }
    pub fn set(&mut self, f: u32, on: bool) {
        if on {
            self.dw_flags |= f;
        } else {
            self.dw_flags &= !f;
        }
    }
    pub fn is_sample_playing(&self) -> bool {
        !self.increment.is_zero()
    }
    pub fn envelope(&self, t: EnvelopeType) -> &EnvInfo {
        match t {
            EnvelopeType::Volume => &self.vol_env,
            EnvelopeType::Panning => &self.pan_env,
            EnvelopeType::Pitch => &self.pitch_env,
        }
    }
    pub fn envelope_mut(&mut self, t: EnvelopeType) -> &mut EnvInfo {
        match t {
            EnvelopeType::Volume => &mut self.vol_env,
            EnvelopeType::Panning => &mut self.pan_env,
            EnvelopeType::Pitch => &mut self.pitch_env,
        }
    }
    pub fn reset_envelopes(&mut self) {
        self.vol_env.reset();
        self.pan_env.reset();
        self.pitch_env.reset();
    }
    pub fn clear_row_cmd(&mut self) {
        self.row_command = ModCommand::default();
    }
}

/// `ModChannelSettings`
#[derive(Clone, Copy, Debug)]
pub struct ModChannelSettings {
    pub dw_flags: u32,
    pub n_pan: u16,
    pub n_volume: u16,
    pub n_mix_plugin: u8,
}

impl Default for ModChannelSettings {
    fn default() -> Self {
        ModChannelSettings { dw_flags: 0, n_pan: 128, n_volume: 64, n_mix_plugin: 0 }
    }
}

pub const MAX_CHANNELNAME: usize = 20;
pub const MAX_MIXPLUGINS: usize = 250;
