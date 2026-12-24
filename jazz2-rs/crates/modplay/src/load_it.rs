//! Load_it.cpp / ITTools.cpp / InstrumentExtensions.cpp: Impulse Tracker modules (and the OpenMPT extensions
//! stored in them). MPTM files are not supported.

use crate::behaviour::*;
use crate::load_j2b::{Fields, Reader};
use crate::sampleio::{Channels, Encoding, SampleIO};
use crate::sndfile::*;
use crate::types::*;

/// `MPT_V("a.b.c.d")` with the hex digit groups as written
pub const fn ver(a: u32, b: u32, c: u32, d: u32) -> u32 {
    (a << 24) | (b << 16) | (c << 8) | d
}

const AUTO_VIBRATO_IT2XM: [u8; 8] = [VIB_SINE, VIB_RAMP_DOWN, VIB_SQUARE, VIB_RANDOM, VIB_RAMP_UP, 0, 0, 0];
const IT_PATTERNS_MAX: usize = 200;

/// `SchismVersionFromDate<y, m, d>::date`
const fn schism_date(y: i32, m: i32, d: i32) -> i32 {
    let mm = (m + 9) % 12;
    let yy = y - mm / 10;
    yy * 365 + yy / 4 - yy / 100 + yy / 400 + (mm * 306 + 5) / 10 + (d - 1)
}
const SCHISM_EPOCH: i32 = schism_date(2009, 10, 31);

pub(crate) fn nna_from(v: u8) -> NewNoteAction {
    match v {
        1 => NewNoteAction::Continue,
        2 => NewNoteAction::NoteOff,
        3 => NewNoteAction::NoteFade,
        _ => NewNoteAction::NoteCut,
    }
}
pub(crate) fn dct_from(v: u8) -> DuplicateCheckType {
    match v {
        1 => DuplicateCheckType::Note,
        2 => DuplicateCheckType::Sample,
        3 => DuplicateCheckType::Instrument,
        4 => DuplicateCheckType::Plugin,
        _ => DuplicateCheckType::None,
    }
}
pub(crate) fn dna_from(v: u8) -> DuplicateNoteAction {
    match v {
        1 => DuplicateNoteAction::NoteOff,
        2 => DuplicateNoteAction::NoteFade,
        _ => DuplicateNoteAction::NoteCut,
    }
}
pub(crate) fn mix_levels_from(v: i32) -> MixLevels {
    match v {
        0 => MixLevels::Original,
        1 => MixLevels::V1_17RC1,
        2 => MixLevels::V1_17RC2,
        3 => MixLevels::V1_17RC3,
        4 => MixLevels::Compatible,
        5 => MixLevels::CompatibleFT2,
        _ => MixLevels::Original,
    }
}

/// `CSoundFile::S3MConvert()`
pub fn s3m_convert(m: &mut ModCommand, from_it: bool) {
    m.command = match m.command | 0x40 {
        b'@' => {
            if m.param != 0 {
                CMD_DUMMY
            } else {
                CMD_NONE
            }
        }
        b'A' => CMD_SPEED,
        b'B' => CMD_POSITIONJUMP,
        b'C' => {
            if !from_it {
                m.param = (m.param >> 4).wrapping_mul(10).wrapping_add(m.param & 0x0F);
            }
            CMD_PATTERNBREAK
        }
        b'D' => CMD_VOLUMESLIDE,
        b'E' => CMD_PORTAMENTODOWN,
        b'F' => CMD_PORTAMENTOUP,
        b'G' => CMD_TONEPORTAMENTO,
        b'H' => CMD_VIBRATO,
        b'I' => CMD_TREMOR,
        b'J' => CMD_ARPEGGIO,
        b'K' => CMD_VIBRATOVOL,
        b'L' => CMD_TONEPORTAVOL,
        b'M' => CMD_CHANNELVOLUME,
        b'N' => CMD_CHANNELVOLSLIDE,
        b'O' => CMD_OFFSET,
        b'P' => CMD_PANNINGSLIDE,
        b'Q' => CMD_RETRIG,
        b'R' => CMD_TREMOLO,
        b'S' => CMD_S3MCMDEX,
        b'T' => CMD_TEMPO,
        b'U' => CMD_FINEVIBRATO,
        b'V' => CMD_GLOBALVOLUME,
        b'W' => CMD_GLOBALVOLSLIDE,
        b'X' => CMD_PANNING8,
        b'Y' => CMD_PANBRELLO,
        b'Z' => CMD_MIDI,
        b'\\' => {
            if from_it {
                CMD_SMOOTHMIDI
            } else {
                CMD_MIDI
            }
        }
        b']' if from_it => CMD_DELAYCUT,
        b'[' if from_it => CMD_XPARAM,
        b'^' if from_it => CMD_FINETUNE,
        b'_' if from_it => CMD_FINETUNE_SMOOTH,
        0x72 if from_it => CMD_KEYOFF,
        0x73 if from_it => CMD_SETENVPOSITION,
        _ => CMD_NONE,
    };
}

/// `ITEnvelope::ConvertToMPT()`; `e` = the 82-byte ITEnvelope
fn convert_it_envelope(e: &[u8], env: &mut InstrumentEnvelope, offset: u8, max_nodes: u8) {
    let f = Fields(e);
    let flags = f.u8(0);
    let num = f.u8(1);
    env.set(ENV_ENABLED, flags & 0x01 != 0);
    env.set(ENV_LOOP, flags & 0x02 != 0);
    env.set(ENV_SUSTAIN, flags & 0x04 != 0);
    env.set(ENV_CARRY, flags & 0x08 != 0);
    env.nodes.resize(num.min(max_nodes) as usize, EnvelopeNode::default());
    env.n_loop_start = f.u8(2).min(max_nodes);
    env.n_loop_end = f.u8(3).clamp(env.n_loop_start, max_nodes);
    env.n_sustain_start = f.u8(4).min(max_nodes);
    env.n_sustain_end = f.u8(5).clamp(env.n_sustain_start, max_nodes);
    for ev in 0..num.min(25) as usize {
        if ev >= env.nodes.len() {
            break;
        }
        let value = f.u8(6 + ev * 3) as i8 as i32;
        env.nodes[ev].value = ((value + offset as i32) as i8).clamp(0, 64) as u8;
        let mut tick = f.u16(7 + ev * 3);
        if ev > 0 && tick < env.nodes[ev - 1].tick && tick & 0xFF00 == 0 {
            tick |= env.nodes[ev - 1].tick & 0xFF00;
            if tick < env.nodes[ev - 1].tick {
                tick = tick.wrapping_add(0x100);
            }
        }
        env.nodes[ev].tick = tick;
    }
}

/// `ITOldInstrument::ConvertToMPT()`
fn convert_old_instrument(h: &[u8], ins: &mut ModInstrument) {
    if &h[0..4] != b"IMPI" {
        return;
    }
    let f = Fields(h);
    ins.name = f.string(32, 26);
    ins.n_fade_out = (f.u16(24) as u32) << 6;
    ins.n_global_vol = 64;
    ins.n_pan = 128;
    ins.n_nna = nna_from(f.u8(26));
    ins.n_dct = dct_from(f.u8(27));
    for i in 0..120 {
        let note = f.u8(64 + i * 2);
        let smp = f.u8(64 + i * 2 + 1) as u16;
        ins.keyboard[i] = smp;
        ins.note_map[i] = if note < 120 { note + 1 } else { i as u8 + 1 };
    }
    let flags = f.u8(17);
    let env = &mut ins.vol_env;
    env.set(ENV_ENABLED, flags & 0x01 != 0);
    env.set(ENV_LOOP, flags & 0x02 != 0);
    env.set(ENV_SUSTAIN, flags & 0x04 != 0);
    env.n_loop_start = f.u8(18);
    env.n_loop_end = f.u8(19);
    env.n_sustain_start = f.u8(20);
    env.n_sustain_end = f.u8(21);
    env.nodes = vec![EnvelopeNode::default(); 25];
    for i in 0..25 {
        let tick = f.u8(504 + i * 2);
        env.nodes[i].tick = tick as u16;
        if tick == 0xFF {
            env.nodes.truncate(i);
            break;
        }
        env.nodes[i].value = f.u8(504 + i * 2 + 1);
    }
    let size = env.nodes.len() as u8;
    if env.n_loop_start.max(env.n_loop_end) >= size {
        env.set(ENV_LOOP, false);
    }
    if env.n_sustain_start.max(env.n_sustain_end) >= size {
        env.set(ENV_SUSTAIN, false);
    }
}

/// `ITInstrumentEx::ConvertToMPT()`; `h` = up to 674 bytes (zero-padded). Returns the instrument size.
fn convert_instrument(h: &[u8], ins: &mut ModInstrument) -> usize {
    if &h[0..4] != b"IMPI" {
        return 0;
    }
    let f = Fields(h);
    ins.name = f.string(32, 26);
    ins.n_fade_out = (f.u16(20) as u32) << 5;
    ins.n_global_vol = (f.u8(24) as u32 / 2).min(64);
    ins.n_pan = (f.u8(25) as u32 & 0x7F) * 4;
    if ins.n_pan > 256 {
        ins.n_pan = 128;
    }
    if f.u8(25) & 0x80 == 0 {
        ins.dw_flags |= INS_SETPANNING;
    } else {
        ins.dw_flags &= !INS_SETPANNING;
    }
    ins.n_vol_swing = f.u8(26).min(100);
    ins.n_pan_swing = f.u8(27).min(64);
    ins.n_nna = nna_from(f.u8(17));
    ins.n_dct = dct_from(f.u8(18));
    ins.n_dna = dna_from(f.u8(19));
    ins.n_pps = f.u8(22) as i8;
    ins.n_ppc = f.u8(23);
    ins.n_ifc = f.u8(58);
    ins.n_ifr = f.u8(59);
    ins.n_midi_channel = f.u8(60);
    if ins.n_midi_channel >= 128 {
        ins.n_mix_plug = ins.n_midi_channel - 128;
        ins.n_midi_channel = 0;
    }
    let max_nodes = 25;
    convert_it_envelope(&h[304..386], &mut ins.vol_env, 0, max_nodes);
    convert_it_envelope(&h[386..468], &mut ins.pan_env, 32, max_nodes);
    convert_it_envelope(&h[468..550], &mut ins.pitch_env, 32, max_nodes);
    ins.pitch_env.set(ENV_FILTER, f.u8(468) & 0x80 != 0);
    for i in 0..120 {
        let note = f.u8(64 + i * 2);
        ins.keyboard[i] = f.u8(64 + i * 2 + 1) as u16;
        ins.note_map[i] = if note < 120 { note + NOTE_MIN } else { i as u8 + NOTE_MIN };
    }
    if &h[550..554] != b"MPTX" && &h[550..554] != b"XTPM" {
        return 554;
    }
    for i in 0..120 {
        ins.keyboard[i] |= (h[554 + i] as u16) << 8;
    }
    674
}

/// `ReadSizedIntLE<T>` for an unsigned `T` of `bytes` bytes (sign-extending when `signed`)
fn read_sized(r: &mut Reader, size: usize, bytes: usize, signed: bool) -> u32 {
    if size == 0 || !r.can_read(size) {
        return 0;
    }
    let n = size.min(bytes);
    let mut v: u32 = 0;
    let mut neg = false;
    for i in 0..n {
        let b = r.u8();
        v |= (b as u32) << (8 * i);
        neg = signed && b & 0x80 != 0;
    }
    if neg && n < 4 {
        v |= u32::MAX << (8 * n);
    }
    r.skip(size - n);
    if bytes < 4 {
        v &= (1u32 << (8 * bytes)) - 1;
    }
    v
}

const fn be(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}
const fn le(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}

/// `ReadInstrumentExtensionField()` (with `ReadInstrumentHeaderField`): consumes `size` bytes
fn read_instrument_extension_field(ins: &mut ModInstrument, code: u32, size: usize, file: &mut Reader) {
    let start = file.pos();
    let ok = read_instrument_header_field(ins, code, size, file);
    if !ok {
        file.seek(start);
        file.skip(size);
        return;
    }
    if code == be(b"dF..") {
        convert_read_extended_flags(ins);
    }
}

fn read_instrument_header_field(ins: &mut ModInstrument, code: u32, size: usize, file: &mut Reader) -> bool {
    // sized members: (code, byte size, signed)
    macro_rules! sized {
        ($bytes:expr, $signed:expr) => {{
            if size > $bytes || !file.can_read(size) {
                return false;
            }
            read_sized(file, size, $bytes, $signed)
        }};
    }
    macro_rules! env_field {
        ($env:expr, $tick:expr) => {{
            let mut chunk = file.read_chunk(size);
            for n in $env.nodes.iter_mut() {
                if $tick {
                    n.tick = chunk.u16();
                } else {
                    n.value = chunk.u8();
                }
            }
            true
        }};
    }
    match code {
        c if c == be(b"FO..") => ins.n_fade_out = sized!(4, false),
        c if c == be(b"dF..") => ins.dw_flags = sized!(1, false) as u8,
        c if c == be(b"GV..") => ins.n_global_vol = sized!(4, false),
        c if c == be(b"P...") => ins.n_pan = sized!(4, false),
        c if c == be(b"VLS.") => ins.vol_env.n_loop_start = sized!(1, false) as u8,
        c if c == be(b"VLE.") => ins.vol_env.n_loop_end = sized!(1, false) as u8,
        c if c == be(b"VSB.") => ins.vol_env.n_sustain_start = sized!(1, false) as u8,
        c if c == be(b"VSE.") => ins.vol_env.n_sustain_end = sized!(1, false) as u8,
        c if c == be(b"PLS.") => ins.pan_env.n_loop_start = sized!(1, false) as u8,
        c if c == be(b"PLE.") => ins.pan_env.n_loop_end = sized!(1, false) as u8,
        c if c == be(b"PSB.") => ins.pan_env.n_sustain_start = sized!(1, false) as u8,
        c if c == be(b"PSE.") => ins.pan_env.n_sustain_end = sized!(1, false) as u8,
        c if c == be(b"PiLS") => ins.pitch_env.n_loop_start = sized!(1, false) as u8,
        c if c == be(b"PiLE") => ins.pitch_env.n_loop_end = sized!(1, false) as u8,
        c if c == be(b"PiSB") => ins.pitch_env.n_sustain_start = sized!(1, false) as u8,
        c if c == be(b"PiSE") => ins.pitch_env.n_sustain_end = sized!(1, false) as u8,
        c if c == be(b"NNA.") => ins.n_nna = nna_from(sized!(1, false) as u8),
        c if c == be(b"DCT.") => ins.n_dct = dct_from(sized!(1, false) as u8),
        c if c == be(b"DNA.") => ins.n_dna = dna_from(sized!(1, false) as u8),
        c if c == be(b"PS..") => ins.n_pan_swing = sized!(1, false) as u8,
        c if c == be(b"VS..") => ins.n_vol_swing = sized!(1, false) as u8,
        c if c == be(b"IFC.") => ins.n_ifc = sized!(1, false) as u8,
        c if c == be(b"IFR.") => ins.n_ifr = sized!(1, false) as u8,
        c if c == be(b"MB..") => {
            sized!(2, false);
        }
        c if c == be(b"MP..") => {
            sized!(1, false);
        }
        c if c == be(b"MC..") => ins.n_midi_channel = sized!(1, false) as u8,
        c if c == be(b"PPS.") => ins.n_pps = sized!(1, true) as u8 as i8,
        c if c == be(b"PPC.") => ins.n_ppc = sized!(1, false) as u8,
        c if c == be(b"VP[.") => return env_field!(ins.vol_env, true),
        c if c == be(b"PP[.") => return env_field!(ins.pan_env, true),
        c if c == be(b"PiP[") => return env_field!(ins.pitch_env, true),
        c if c == be(b"VE[.") => return env_field!(ins.vol_env, false),
        c if c == be(b"PE[.") => return env_field!(ins.pan_env, false),
        c if c == be(b"PiE[") => return env_field!(ins.pitch_env, false),
        c if c == be(b"NM[.") => {
            if size > 128 {
                return false;
            }
            let mut chunk = file.read_chunk(size);
            for n in ins.note_map.iter_mut() {
                *n = chunk.u8();
            }
        }
        c if c == be(b"n[..") || c == be(b"fn[.") => {
            if size > 32 {
                return false;
            }
            file.skip(size);
        }
        c if c == be(b"MiP.") => ins.n_mix_plug = sized!(1, false) as u8,
        c if c == be(b"VR..") => ins.n_vol_ramp_up = sized!(2, false) as u16,
        c if c == be(b"CS..") => ins.n_cut_swing = sized!(1, false) as u8,
        c if c == be(b"RS..") => ins.n_res_swing = sized!(1, false) as u8,
        c if c == be(b"FM..") => {
            ins.filter_mode = match sized!(1, false) {
                0 => FilterMode::LowPass,
                1 => FilterMode::HighPass,
                _ => FilterMode::Unchanged,
            }
        }
        c if c == be(b"PVEH") || c == be(b"PVOH") => {
            sized!(1, false);
        }
        c if c == be(b"PERN") => ins.pitch_env.n_release_node = sized!(1, false) as u8,
        c if c == be(b"AERN") => ins.pan_env.n_release_node = sized!(1, false) as u8,
        c if c == be(b"VERN") => ins.vol_env.n_release_node = sized!(1, false) as u8,
        c if c == be(b"PFLG") => ins.pitch_env.dw_flags = sized!(1, false) as u8,
        c if c == be(b"AFLG") => ins.pan_env.dw_flags = sized!(1, false) as u8,
        c if c == be(b"VFLG") => ins.vol_env.dw_flags = sized!(1, false) as u8,
        c if c == be(b"MPWD") => ins.midi_pwd = sized!(1, true) as u8 as i8,
        c if c == be(b"R...") => {
            let v = read_sized(file, size, 4, false);
            if matches!(v as u8, SRCMODE_NEAREST | SRCMODE_LINEAR | SRCMODE_CUBIC | SRCMODE_SINC8 | SRCMODE_SINC8LP | SRCMODE_DEFAULT) && v < 256
                || v == SRCMODE_AMIGA as u32
            {
                ins.resampling = v as u8;
            }
        }
        c if c == be(b"PTTL") => {
            let v = read_sized(file, size, 2, false);
            ins.pitch_to_tempo_lock = Tempo::new(v, ins.pitch_to_tempo_lock.fract());
        }
        c if c == le(b"PTTF") => {
            let v = read_sized(file, size, 2, false);
            ins.pitch_to_tempo_lock = Tempo::new(ins.pitch_to_tempo_lock.int(), v);
        }
        c if c == be(b"VE..") => {
            let n = read_sized(file, size, 4, false).min(240) as usize;
            ins.vol_env.nodes.resize(n, EnvelopeNode::default());
        }
        c if c == be(b"PE..") => {
            let n = read_sized(file, size, 4, false).min(240) as usize;
            ins.pan_env.nodes.resize(n, EnvelopeNode::default());
        }
        c if c == be(b"PiE.") => {
            let n = read_sized(file, size, 4, false).min(240) as usize;
            ins.pitch_env.nodes.resize(n, EnvelopeNode::default());
        }
        _ => return false,
    }
    true
}

/// `ConvertReadExtendedFlags()`
fn convert_read_extended_flags(ins: &mut ModInstrument) {
    let old = ins.dw_flags as u32;
    ins.vol_env.set(ENV_ENABLED, old & 0x0001 != 0);
    ins.vol_env.set(ENV_SUSTAIN, old & 0x0002 != 0);
    ins.vol_env.set(ENV_LOOP, old & 0x0004 != 0);
    ins.vol_env.set(ENV_CARRY, old & 0x0800 != 0);
    ins.pan_env.set(ENV_ENABLED, old & 0x0008 != 0);
    ins.pan_env.set(ENV_SUSTAIN, old & 0x0010 != 0);
    ins.pan_env.set(ENV_LOOP, old & 0x0020 != 0);
    ins.pan_env.set(ENV_CARRY, old & 0x1000 != 0);
    ins.pitch_env.set(ENV_ENABLED, old & 0x0040 != 0);
    ins.pitch_env.set(ENV_SUSTAIN, old & 0x0080 != 0);
    ins.pitch_env.set(ENV_LOOP, old & 0x0100 != 0);
    ins.pitch_env.set(ENV_CARRY, old & 0x2000 != 0);
    ins.pitch_env.set(ENV_FILTER, old & 0x0400 != 0);
    ins.dw_flags = 0;
    if old & 0x0200 != 0 {
        ins.dw_flags |= INS_SETPANNING;
    }
    if old & 0x4000 != 0 {
        ins.dw_flags |= INS_MUTE;
    }
}

/// `ITSample::GetSampleFormat()`
fn it_sample_format(flags: u8, cvt: u8, cwtv: u16) -> SampleIO {
    let b16 = flags & 0x02 != 0;
    let mut io = SampleIO::new(if b16 { 16 } else { 8 }, Channels::Mono, false, if cvt & 0x01 != 0 { Encoding::Signed } else { Encoding::Unsigned });
    if flags & 0x04 != 0 && cwtv >= 0x214 {
        io.channels = Channels::StereoSplit;
    }
    if flags & 0x08 != 0 {
        io.encoding = if cvt & 0x04 != 0 { Encoding::It215 } else { Encoding::It214 };
    } else if !b16 && cvt == 0xFF {
        io.encoding = Encoding::Adpcm;
    } else {
        if cvt & 0x02 != 0 {
            io.big_endian = true;
        }
        if cvt & 0x04 != 0 {
            io.encoding = Encoding::Delta;
        }
        if cvt & 0x08 != 0 && b16 {
            io.encoding = Encoding::Ptm8Dto16;
        }
    }
    io
}

impl SoundFile {
    /// `LoadExtendedInstrumentProperties()`
    pub(crate) fn load_extended_instrument_properties(&mut self, file: &mut Reader) -> bool {
        if !file.can_read(4) || &file.rest()[..4] != b"XTPM" {
            return false;
        }
        file.skip(4);
        while file.can_read(6) {
            let code = file.u32();
            if code == be(b"MPTS") || code == le(b"228\x04") || code & 0x8080_8080 != 0 || code & 0x6060_6060 == 0 {
                file.seek(file.pos() - 4);
                break;
            }
            let size = file.u16() as usize;
            for i in 1..=self.m_n_instruments as usize {
                if let Some(ins) = self.instruments[i].as_mut() {
                    read_instrument_extension_field(ins, code, size, file);
                }
            }
        }
        true
    }

    /// `LoadExtendedSongProperties()`
    pub(crate) fn load_extended_song_properties(&mut self, file: &mut Reader, ignore_channel_count: bool, interpret_mpt_made: &mut bool) {
        if !file.can_read(4) || &file.rest()[..4] != b"STPM" {
            return;
        }
        file.skip(4);
        *interpret_mpt_made = true;
        self.m_play_behaviour = 0;
        while file.can_read(7) {
            let code = file.u32();
            let size = file.u16() as usize;
            if code == le(b"228\x04") {
                file.seek(file.pos() - 6);
                break;
            } else if code & 0x8080_8080 != 0 || code & 0x6060_6060 == 0 || !file.can_read(size) {
                break;
            }
            let mut chunk = file.read_chunk(size);
            let c = &mut chunk;
            match code {
                x if x == be(b"DT..") => {
                    let t = read_sized(c, size, 4, false);
                    self.m_n_default_tempo = Tempo::new(t, self.m_n_default_tempo.fract());
                }
                x if x == le(b"DTFR") => {
                    let t = read_sized(c, size, 4, false);
                    self.m_n_default_tempo = Tempo::new(self.m_n_default_tempo.int(), t);
                }
                x if x == be(b"RPB.") => self.m_n_default_rows_per_beat = read_sized(c, size, 4, false),
                x if x == be(b"RPM.") => self.m_n_default_rows_per_measure = read_sized(c, size, 4, false),
                x if x == be(b"C...") => {
                    if !ignore_channel_count {
                        let chn = read_sized(c, size, 2, false) as u16;
                        self.m_n_channels = chn.clamp(self.m_n_channels, MAX_BASECHANNELS as u16);
                    }
                }
                x if x == be(b"TM..") => {
                    self.m_n_tempo_mode = match read_sized(c, size, 4, true) as i32 as u8 {
                        1 => TempoMode::Alternative,
                        2 => TempoMode::Modern,
                        _ => TempoMode::Classic,
                    }
                }
                x if x == be(b"PMM.") => self.m_n_mix_levels = mix_levels_from(read_sized(c, size, 4, true) as i32 as u8 as i32),
                x if x == be(b"LSWV") => {
                    let v = read_sized(c, size, 4, false);
                    if v != 0 {
                        self.m_dw_last_saved_with_version = v;
                    }
                }
                x if x == be(b"SPA.") => self.m_n_sample_pre_amp = read_sized(c, size, 4, false),
                x if x == be(b"DGV.") => self.m_n_default_global_volume = read_sized(c, size, 4, false),
                x if x == be(b"RP..") => {
                    if self.get_type() != MOD_TYPE_XM {
                        self.order.restart_pos = read_sized(c, size, 2, false) as u16;
                    }
                }
                x if x == le(b"RSMP") => {
                    let v = read_sized(c, size, 4, true) as u8;
                    self.m_n_resampling = if v <= SRCMODE_DEFAULT || v == SRCMODE_AMIGA { v } else { SRCMODE_DEFAULT };
                }
                x if x == be(b"ChnS") => {
                    if size <= (MAX_BASECHANNELS - 64) * 2 && size % 2 == 0 {
                        let limit = (64 + size / 2).min(MAX_BASECHANNELS);
                        for chn in 64..limit {
                            let pan = c.u8();
                            let vol = c.u8();
                            if pan != 0xFF {
                                let s = &mut self.chn_settings[chn];
                                s.n_volume = vol as u16;
                                s.n_pan = 128;
                                s.dw_flags = 0;
                                if pan & 0x80 != 0 {
                                    s.dw_flags |= CHN_MUTE;
                                }
                                let p = pan & 0x7F;
                                if p <= 64 {
                                    s.n_pan = (p as u16) << 2;
                                }
                                if p == 100 {
                                    s.dw_flags |= CHN_SURROUND;
                                }
                            }
                        }
                    }
                }
                x if x == be(b"MSF.") => {
                    self.m_play_behaviour = 0;
                    let mut bit = 0usize;
                    while c.can_read(1) && bit < kMaxPlayBehaviours {
                        let b = c.u8();
                        for i in 0..8 {
                            if b & (1 << i) != 0 && bit < kMaxPlayBehaviours {
                                self.m_play_behaviour |= 1u128 << bit;
                            }
                            bit += 1;
                        }
                    }
                }
                _ => {}
            }
        }
        let (tmin, tmax) = match self.get_best_save_format() {
            MOD_TYPE_XM => (32, 1000),
            MOD_TYPE_S3M => (33, 255),
            MOD_TYPE_MOD => (32, 255),
            _ => (32, 255),
        };
        self.m_n_default_tempo = self.m_n_default_tempo.max(Tempo::new(tmin, 0)).min(Tempo::new(tmax, 0));
        self.m_n_default_global_volume = self.m_n_default_global_volume.min(MAX_GLOBAL_VOLUME);
        self.m_n_default_rows_per_beat = self.m_n_default_rows_per_beat.min(MAX_ROWS_PER_BEAT);
        self.m_n_default_rows_per_measure = self.m_n_default_rows_per_measure.min(MAX_ROWS_PER_BEAT);
    }

    /// `LoadMixPlugins()`: only skips the plugin chunks; returns whether the file is from BeRoTracker
    pub(crate) fn load_mix_plugins(&mut self, file: &mut Reader) -> bool {
        let mut is_bero = false;
        while file.can_read(9) {
            let code = file.read_bytes(4).unwrap();
            let size = file.u32() as usize;
            if code == b"IMPI" || code == b"IMPS" || code == b"XTPM" || code == b"STPM" || !file.can_read(size) {
                file.seek(file.pos() - 8);
                return is_bero;
            }
            file.skip(size);
            if code == b"MODU" {
                is_bero = true;
                self.m_dw_last_saved_with_version = 0;
            }
        }
        is_bero
    }

    /// `ReadIT()`
    pub fn read_it(&mut self, data: &[u8]) -> bool {
        let mut file = Reader::new(data);
        let Some(hb) = file.read_bytes(192) else { return false };
        let h = Fields(hb);
        if &hb[0..4] != b"IMPM" || h.u16(34) > 0xFF || h.u16(36) as usize >= MAX_SAMPLES {
            return false;
        }
        let (ordnum, insnum, smpnum, patnum) = (h.u16(32) as usize, h.u16(34) as usize, h.u16(36) as usize, h.u16(38) as usize);
        let (cwtv, cmwt, flags, special) = (h.u16(40), h.u16(42), h.u16(44), h.u16(46));
        let (globalvol, mv, speed, tempo, sep, pwd) = (h.u8(48), h.u8(49), h.u8(50), h.u8(51), h.u8(52), h.u8(53));
        let (msglength, msgoffset, reserved) = (h.u16(54), h.u32(56), h.u32(60));
        let (hl_minor, hl_major) = (h.u8(30), h.u8(31));
        let chnpan = &hb[64..128];
        let chnvol = &hb[128..192];
        if !file.can_read(ordnum + (insnum + smpnum + patnum) * 4) {
            return false;
        }

        self.initialize_globals(MOD_TYPE_IT);
        self.m_dw_last_saved_with_version = 0;
        let mut interpret_mpt_made = false;
        let mut made_with_known = false;

        if cwtv > 0x888 && cwtv <= 0xFFF && data.len() >= 4 {
            let p = u32::from_le_bytes(data[data.len() - 4..].try_into().unwrap()) as usize;
            if p >= 0x100 && p < data.len() && data[p..].starts_with(b"228") {
                return false; // MPTM
            }
        }
        if cwtv & 0xF000 == 0x5000 {
            let mut v = ((cwtv & 0x0FFF) as u32) << 16;
            if &hb[60..64] == b"OMPT" {
                interpret_mpt_made = true;
            } else if v >= ver(1, 0x29, 0, 0) {
                v |= reserved & 0xFFFF;
            }
            self.m_dw_last_saved_with_version = v;
        } else if cmwt == 0x888 || cwtv == 0x888 {
            interpret_mpt_made = true;
            self.m_dw_last_saved_with_version = ver(1, 0x17, 0, 0);
        } else if cwtv == 0x0217 && cmwt == 0x0200 && reserved == 0 {
            self.m_dw_last_saved_with_version = if chnpan.contains(&0xFF) { ver(1, 0x16, 0, 0) } else { ver(1, 0x17, 0, 0) };
            made_with_known = true;
            interpret_mpt_made = true;
        } else if cwtv == 0x0214 && cmwt == 0x0202 && reserved == 0 {
            self.m_dw_last_saved_with_version = ver(1, 0x09, 0, 0);
            made_with_known = true;
            interpret_mpt_made = true;
        } else if cwtv == 0x0300 && cmwt == 0x0300 && reserved == 0 && ordnum == 256 && sep == 128 && pwd == 0 {
            self.m_dw_last_saved_with_version = ver(1, 0x17, 0x02, 0x20);
            interpret_mpt_made = true;
        }

        self.song_set(SONG_LINEARSLIDES, flags & 0x08 != 0);
        self.song_set(SONG_ITOLDEFFECTS, flags & 0x10 != 0);
        self.song_set(SONG_ITCOMPATGXX, flags & 0x20 != 0);
        self.song_set(SONG_EXFILTERRANGE, flags & 0x1000 != 0);
        self.m_song_name = h.string(4, 26);

        if special & 0x04 != 0 && (self.m_dw_last_saved_with_version == 0 || self.m_dw_last_saved_with_version >= ver(1, 0x17, 0x03, 0x02)) {
            self.m_n_default_rows_per_beat = hl_minor as u32;
            self.m_n_default_rows_per_measure = hl_major as u32;
        }
        self.m_n_default_global_volume = ((globalvol as u32) << 1).min(MAX_GLOBAL_VOLUME);
        if speed != 0 {
            self.m_n_default_speed = speed as u32;
        }
        self.m_n_default_tempo = Tempo::new(tempo.max(31) as u32, 0);
        self.m_n_sample_pre_amp = mv.min(128) as u32;

        for i in 0..64 {
            if chnpan[i] != 0xFF {
                let s = &mut self.chn_settings[i];
                *s = ModChannelSettings::default();
                s.n_volume = chnvol[i].min(64) as u16;
                if chnpan[i] & 0x80 != 0 {
                    s.dw_flags |= CHN_MUTE;
                }
                let n = chnpan[i] & 0x7F;
                if n <= 64 {
                    s.n_pan = n as u16 * 4;
                }
                if n == 100 {
                    s.dw_flags |= CHN_SURROUND;
                }
            }
        }

        // ReadOrderFromFile<uint8>
        if file.can_read(ordnum) {
            let n = ordnum.min(MAX_ORDERS);
            self.order.orders = (0..n)
                .map(|_| match file.u8() {
                    0xFF => ModSequence::INVALID,
                    0xFE => ModSequence::IGNORE,
                    p => p as u16,
                })
                .collect();
        }
        let ins_pos: Vec<u32> = (0..insnum).map(|_| file.u32()).collect();
        let smp_pos: Vec<u32> = (0..smpnum).map(|_| file.u32()).collect();
        let pat_pos: Vec<u32> = (0..patnum).map(|_| file.u32()).collect();

        let mut min_ptr = u32::MAX;
        for &p in ins_pos.iter().chain(smp_pos.iter()).chain(pat_pos.iter()) {
            if p > 0 && p < min_ptr {
                min_ptr = p;
            }
        }
        if special & 0x01 != 0 {
            min_ptr = min_ptr.min(msgoffset);
        }

        let possibly_unmo3 =
            cmwt == 0x0214 && (cwtv == 0x0214 || cwtv == 0) && hl_major == 0 && hl_minor == 0 && pwd == 0 && reserved == 0 && flags & (0x40 | 0x80) == 0;
        if possibly_unmo3 && insnum == 0 && smpnum > 0 && file.pos() + 4 * smp_pos.len() + 2 <= min_ptr as usize {
            let start = file.pos();
            let mut old_unmo3 = true;
            for _ in 0..smpnum {
                if file.u32() != 0 {
                    old_unmo3 = false;
                    file.seek(start);
                    break;
                }
            }
            made_with_known |= old_unmo3;
        }
        if possibly_unmo3 && cwtv == 0 {
            made_with_known = true;
        }

        if special & 0x02 != 0 {
            let nflt = file.u16() as usize;
            if file.can_read(nflt * 8) && file.pos() + nflt * 8 <= min_ptr as usize {
                file.skip(nflt * 8);
                if possibly_unmo3 && nflt == 0 {
                    made_with_known = true;
                }
            } else {
                file.seek(file.pos() - 2);
            }
        } else if possibly_unmo3 && special <= 1 {
            if file.u16() == 0 {
                made_with_known = true;
            } else {
                file.seek(file.pos() - 2);
            }
        }

        let has_midi_config = flags & 0x80 != 0 || special & 0x08 != 0;
        if has_midi_config && file.can_read(4896) {
            let cfg = file.read_bytes(4896).unwrap();
            let macro_at = |i: usize| -> String {
                let mut m: Vec<u8> = cfg[i * 32..i * 32 + 32].to_vec();
                m[31] = 0;
                let len = m.iter().position(|&b| b == 0).unwrap_or(31);
                m[..len].iter().map(|&b| if !(32..127).contains(&b) { ' ' } else { b as char }).collect()
            };
            self.m_midi_cfg.sfx = (0..16).map(|i| macro_at(9 + i)).collect();
            self.m_midi_cfg.zxx = (0..128).map(|i| macro_at(25 + i)).collect();
        }
        if cwtv < 0x0214 {
            self.m_midi_cfg.sfx.iter_mut().for_each(|s| s.clear());
            self.m_midi_cfg.zxx.iter_mut().for_each(|s| s.clear());
        }

        if file.rest().starts_with(b"PNAM") {
            file.skip(4);
            let n = file.u32() as usize;
            file.read_chunk(n);
        }
        self.m_n_channels = 1;
        if file.rest().starts_with(b"CNAM") {
            file.skip(4);
            let n = file.u32() as usize;
            let chunk = file.read_chunk(n);
            self.m_n_channels = (chunk.len() / MAX_CHANNELNAME).min(MAX_BASECHANNELS) as u16;
        }
        let plugin_len = if min_ptr as usize >= file.pos() { min_ptr as usize - file.pos() } else { file.bytes_left() };
        let mut plugin_chunk = file.read_chunk(plugin_len);
        let is_bero = self.load_mix_plugins(&mut plugin_chunk);

        // Instruments
        self.m_n_instruments = 0;
        if flags & 0x04 != 0 {
            self.m_n_instruments = (insnum as u16).min(MAX_INSTRUMENTS as u16 - 1);
        }
        for i in 0..self.m_n_instruments as usize {
            let p = ins_pos[i] as usize;
            if p == 0 || p > data.len() {
                continue;
            }
            file.seek(p);
            if !file.can_read(554) {
                continue;
            }
            if !self.allocate_instrument(i as u16 + 1, 0) {
                continue;
            }
            let ins = self.instruments[i + 1].as_mut().unwrap();
            if cmwt < 0x0200 {
                convert_old_instrument(file.rest(), ins);
            } else {
                let mut buf = [0u8; 674];
                let avail = file.bytes_left().min(674);
                buf[..avail].copy_from_slice(&file.rest()[..avail]);
                let size = convert_instrument(&buf, ins);
                file.skip(size);
                if file.rest().starts_with(b"MSNI") {
                    file.skip(4);
                    let n = file.u32() as usize;
                    let mut md = file.read_chunk(n);
                    if md.rest().starts_with(b"GULP") {
                        md.skip(4);
                        ins.n_mix_plug = md.u8();
                        if ins.n_mix_plug as usize > MAX_MIXPLUGINS {
                            ins.n_mix_plug = 0;
                        }
                    }
                }
            }
            ins.midi_pwd = pwd as i8;
        }

        // Samples
        let mut last_sample_offset = if smpnum > 0 { smp_pos[smpnum - 1] as usize + 80 } else { 0 };
        self.m_n_samples = (smpnum as u16).min(MAX_SAMPLES as u16 - 1);
        for i in 0..self.m_n_samples as usize {
            let p = smp_pos[i] as usize;
            if p == 0 || p > data.len() {
                continue;
            }
            file.seek(p);
            let Some(sb) = file.read_bytes(80) else { continue };
            if &sb[0..4] != b"IMPS" {
                continue;
            }
            let s = Fields(sb);
            let smp = &mut self.samples[i + 1];
            smp.initialize(MOD_TYPE_IT);
            smp.n_volume = (s.u8(19) as u16 * 4).min(256);
            smp.n_global_vol = (s.u8(17) as u16).min(64);
            smp.n_pan = ((s.u8(47) & 0x7F) as u16 * 4).min(256);
            let sflags = s.u8(18);
            if s.u8(47) & 0x80 != 0 {
                smp.u_flags |= CHN_PANNING;
            }
            if sflags & 0x10 != 0 {
                smp.u_flags |= CHN_LOOP;
            }
            if sflags & 0x20 != 0 {
                smp.u_flags |= CHN_SUSTAINLOOP;
            }
            if sflags & 0x40 != 0 {
                smp.u_flags |= CHN_PINGPONGLOOP;
            }
            if sflags & 0x80 != 0 {
                smp.u_flags |= CHN_PINGPONGSUSTAIN;
            }
            smp.n_c5_speed = s.u32(60);
            if smp.n_c5_speed == 0 {
                smp.n_c5_speed = 8363;
            }
            if smp.n_c5_speed < 256 {
                smp.n_c5_speed = 256;
            }
            smp.n_length = s.u32(48);
            smp.n_loop_start = s.u32(52);
            smp.n_loop_end = s.u32(56);
            smp.n_sustain_start = s.u32(64);
            smp.n_sustain_end = s.u32(68);
            smp.sanitize_loops();
            smp.n_vib_type = AUTO_VIBRATO_IT2XM[(s.u8(79) & 7) as usize];
            smp.n_vib_rate = s.u8(76);
            smp.n_vib_depth = s.u8(77) & 0x7F;
            smp.n_vib_sweep = s.u8(78);
            smp.name = s.string(20, 26);
            let cvt = s.u8(46);
            let sample_offset = s.u32(72) as usize;
            if cvt == 0x40 || cvt == 0x80 {
                // OPL instrument / external sample: not supported, left silent
                smp.n_length = 0;
                continue;
            }
            if sample_offset > data.len() {
                continue;
            }
            file.seek(sample_offset);
            let io = it_sample_format(sflags, cvt, cwtv);
            io.read_sample(smp, &mut file);
            last_sample_offset = last_sample_offset.max(file.pos());
        }
        self.m_n_samples = self.m_n_samples.max(1);

        self.m_n_min_period = 0;
        self.m_n_max_period = i32::MAX;

        // First pass: the channel count
        let num_pats = patnum.min(IT_PATTERNS_MAX);
        for &p in pat_pos.iter().take(num_pats) {
            let p = p as usize;
            if p == 0 || p > data.len() {
                continue;
            }
            file.seek(p);
            let len = file.u16() as usize;
            let rows = file.u16() as u32;
            if rows < 1 || rows > MAX_PATTERN_ROWS || !file.can_read(4) {
                continue;
            }
            file.skip(4);
            let mut pd = file.read_chunk(len);
            let mut mask = vec![0u8; self.m_n_channels as usize];
            let mut row = 0;
            while row < rows && pd.can_read(1) {
                let b = pd.u8();
                if b == 0 {
                    row += 1;
                    continue;
                }
                let mut ch = (b & 0x7F) as usize;
                if ch != 0 {
                    ch -= 1;
                }
                if ch >= mask.len() {
                    mask.resize(ch + 1, 0);
                }
                if b & 0x80 != 0 {
                    mask[ch] = pd.u8();
                }
                if mask[ch] & 0x0F != 0 && ch >= self.m_n_channels as usize && ch < MAX_BASECHANNELS {
                    self.m_n_channels = ch as u16 + 1;
                }
                for (bit, n) in [(1, 1), (2, 1), (4, 1), (8, 2)] {
                    if mask[ch] & bit != 0 {
                        pd.skip(n);
                    }
                }
            }
            last_sample_offset = last_sample_offset.max(file.pos());
        }

        if last_sample_offset > 0 {
            file.seek(last_sample_offset);
        }
        interpret_mpt_made |= self.load_extended_instrument_properties(&mut file);
        if interpret_mpt_made && !is_bero {
            self.m_play_behaviour = 0;
            self.m_n_mix_levels = MixLevels::Original;
        }
        self.load_extended_song_properties(&mut file, false, &mut interpret_mpt_made);

        // Second pass: the pattern data
        let nch = self.m_n_channels as usize;
        self.patterns = vec![None; num_pats];
        for pat in 0..num_pats {
            let p = pat_pos[pat] as usize;
            if p == 0 || p > data.len() {
                self.patterns[pat] = Some(Pattern::new(64, self.m_n_channels));
                continue;
            }
            file.seek(p);
            let len = file.u16() as usize;
            let rows = file.u16() as u32;
            if !file.can_read(4) || rows == 0 || rows > MAX_PATTERN_ROWS {
                continue;
            }
            file.skip(4);
            let mut pattern = Pattern::new(rows, self.m_n_channels);
            let mut pd = file.read_chunk(len);
            let mut mask = vec![0u8; nch];
            let mut last = vec![ModCommand::default(); nch];
            let mut row = 0u32;
            while row < rows && pd.can_read(1) {
                let b = pd.u8();
                if b == 0 {
                    row += 1;
                    continue;
                }
                let mut ch = (b & 0x7F) as usize;
                if ch != 0 {
                    ch -= 1;
                }
                if ch >= mask.len() {
                    mask.resize(ch + 1, 0);
                    last.resize(ch + 1, ModCommand::default());
                }
                if b & 0x80 != 0 {
                    mask[ch] = pd.u8();
                }
                let mut dummy = ModCommand::default();
                let m: &mut ModCommand = if ch < nch { &mut pattern.data[row as usize * nch + ch] } else { &mut dummy };
                let mk = mask[ch];
                let lv = &mut last[ch];
                if mk & 0x10 != 0 {
                    m.note = lv.note;
                }
                if mk & 0x20 != 0 {
                    m.instr = lv.instr;
                }
                if mk & 0x40 != 0 {
                    m.volcmd = lv.volcmd;
                    m.vol = lv.vol;
                }
                if mk & 0x80 != 0 {
                    m.command = lv.command;
                    m.param = lv.param;
                }
                if mk & 1 != 0 {
                    let mut note = pd.u8();
                    if note < 0x80 {
                        note += NOTE_MIN;
                    }
                    if note > NOTE_MAX && note < 0xFD {
                        note = NOTE_FADE;
                    } else if note == 0xFD {
                        note = NOTE_NONE;
                    }
                    m.note = note;
                    lv.note = note;
                }
                if mk & 2 != 0 {
                    let instr = pd.u8();
                    m.instr = instr;
                    lv.instr = instr;
                }
                if mk & 4 != 0 {
                    let vol = pd.u8();
                    let (vc, vv) = match vol {
                        0..=64 => (VOLCMD_VOLUME, vol),
                        128..=192 => (VOLCMD_PANNING, vol - 128),
                        65..=74 => (VOLCMD_FINEVOLUP, vol - 65),
                        75..=84 => (VOLCMD_FINEVOLDOWN, vol - 75),
                        85..=94 => (VOLCMD_VOLSLIDEUP, vol - 85),
                        95..=104 => (VOLCMD_VOLSLIDEDOWN, vol - 95),
                        105..=114 => (VOLCMD_PORTADOWN, vol - 105),
                        115..=124 => (VOLCMD_PORTAUP, vol - 115),
                        193..=202 => (VOLCMD_TONEPORTAMENTO, vol - 193),
                        203..=212 => {
                            let v = self.m_dw_last_saved_with_version;
                            let vv = vol - 203;
                            if vv != 0 && v != 0 && v <= ver(1, 0x17, 0x02, 0x54) {
                                (VOLCMD_VIBRATOSPEED, vv)
                            } else {
                                (VOLCMD_VIBRATODEPTH, vv)
                            }
                        }
                        223..=232 => (VOLCMD_OFFSET, vol - 223),
                        _ => (m.volcmd, m.vol),
                    };
                    m.volcmd = vc;
                    m.vol = vv;
                    lv.volcmd = vc;
                    lv.vol = vv;
                }
                if mk & 8 != 0 {
                    m.command = pd.u8();
                    m.param = pd.u8();
                    s3m_convert(m, true);
                    lv.command = m.command;
                    lv.param = m.param;
                }
            }
            self.patterns[pat] = Some(pattern);
        }

        if self.m_dw_last_saved_with_version == 0 && cwtv == 0x0888 {
            self.m_dw_last_saved_with_version = ver(1, 0x17, 0, 0);
        }
        if self.m_dw_last_saved_with_version == 0 || made_with_known {
            let schism_date_version = SCHISM_EPOCH.wrapping_add(if cwtv == 0x1FFF { reserved as i32 } else { cwtv as i32 - 0x1050 });
            match cwtv >> 12 {
                0 => {
                    if is_bero {
                    } else if cwtv == 0x0214
                        && cmwt == 0x0200
                        && flags == 9
                        && special == 0
                        && hl_major == 0
                        && hl_minor == 0
                        && insnum == 0
                        && patnum + 1 == ordnum
                        && globalvol == 128
                        && mv == 100
                        && speed == 1
                        && sep == 128
                        && pwd == 0
                        && msglength == 0
                        && msgoffset == 0
                        && reserved == 0
                    {
                        // OpenSPC conversion
                    } else if cwtv == 0x0214 && cmwt == 0x0200 && hl_major == 0 && hl_minor == 0 && reserved == 0 {
                        self.m_dw_last_saved_with_version = ver(1, 0, 0, 0xA5);
                    } else if cwtv == 0x0214 && cmwt == 0x0214 && &hb[60..64] == b"CHBI" {
                        self.pb_set(kITShortSampleRetrig, false);
                    }
                }
                1 => {
                    let linear = self.song(SONG_LINEARSLIDES);
                    if (schism_date_version < schism_date(2015, 1, 29) && linear) || (schism_date_version < schism_date(2021, 5, 2) && !linear) {
                        self.pb_set(kPeriodsAreHertz, false);
                    }
                    if schism_date_version < schism_date(2016, 5, 13) {
                        self.pb_set(kITShortSampleRetrig, false);
                    }
                    if schism_date_version < schism_date(2021, 5, 2) {
                        self.pb_set(kITDoNotOverrideChannelPan, false);
                        self.pb_set(kITPanningReset, false);
                    }
                    if schism_date_version < schism_date(2021, 11, 1) {
                        self.pb_set(kImprecisePingPongLoops, true);
                        self.pb_set(kITPitchPanSeparation, false);
                    }
                }
                _ => {}
            }
        }
        true
    }
}
