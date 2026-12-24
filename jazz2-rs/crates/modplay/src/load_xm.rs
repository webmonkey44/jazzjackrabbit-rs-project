//! Load_xm.cpp / XMTools.cpp: FastTracker 2 modules (and the OpenMPT extensions stored in them).
//! OggMod (OXM) samples are left silent.

use crate::behaviour::*;
use crate::load_it::ver;
use crate::load_j2b::{Fields, Reader};
use crate::sampleio::{Channels, Encoding, SampleIO};
use crate::sndfile::*;
use crate::types::*;

// TrackerVersions
const VER_OLD_MODPLUG: u32 = 0x01;
const VER_NEW_MODPLUG: u32 = 0x02;
const VER_MODPLUG_1_09: u32 = 0x04;
const VER_OPENMPT: u32 = 0x08;
const VER_CONFIRMED: u32 = 0x10;
const VER_FT2_GENERIC: u32 = 0x20;
const VER_FT2_CLONE: u32 = 0x80;
const VER_DIGITRAKKER: u32 = 0x100;
const VER_EMPTY_ORDERS: u32 = 0x400;

const XM_INSTRUMENT_HEADER_SIZE: usize = 263;
const XM_SAMPLE_HEADER_SIZE: usize = 40;

/// `CSoundFile::ConvertModCommand()`: ProTracker / FastTracker 2 effect numbers to internal commands
pub fn convert_mod_command(m: &mut ModCommand) {
    m.command = match m.command {
        0x00 => {
            if m.param != 0 {
                CMD_ARPEGGIO
            } else {
                // stays 0 = CMD_NONE
                CMD_NONE
            }
        }
        0x01 => CMD_PORTAMENTOUP,
        0x02 => CMD_PORTAMENTODOWN,
        0x03 => CMD_TONEPORTAMENTO,
        0x04 => CMD_VIBRATO,
        0x05 => CMD_TONEPORTAVOL,
        0x06 => CMD_VIBRATOVOL,
        0x07 => CMD_TREMOLO,
        0x08 => CMD_PANNING8,
        0x09 => CMD_OFFSET,
        0x0A => CMD_VOLUMESLIDE,
        0x0B => CMD_POSITIONJUMP,
        0x0C => CMD_VOLUME,
        0x0D => {
            m.param = (m.param >> 4).wrapping_mul(10).wrapping_add(m.param & 0x0F);
            CMD_PATTERNBREAK
        }
        0x0E => CMD_MODCMDEX,
        0x0F => {
            if m.param < 0x20 {
                CMD_SPEED
            } else {
                CMD_TEMPO
            }
        }
        16 => CMD_GLOBALVOLUME,      // G
        17 => CMD_GLOBALVOLSLIDE,    // H
        20 => CMD_KEYOFF,            // K
        21 => CMD_SETENVPOSITION,    // L
        25 => CMD_PANNINGSLIDE,      // P
        27 => CMD_RETRIG,            // R
        29 => CMD_TREMOR,            // T
        32 => CMD_DUMMY,             // W
        33 => CMD_XFINEPORTAUPDOWN,  // X
        34 => CMD_PANBRELLO,         // Y
        35 => CMD_MIDI,              // Z
        36 => CMD_SMOOTHMIDI,        // '\\' - 56
        37 => CMD_SMOOTHMIDI,
        38 => CMD_XPARAM,            // '#' + 3
        _ => CMD_NONE,
    };
}

/// `XMInstrument::ConvertEnvelopeToMPT()`
fn convert_envelope(env: &mut InstrumentEnvelope, nodes: &[u8], num_points: u8, flags: u8, sustain: u8, loop_start: u8, loop_end: u8) {
    let f = Fields(nodes);
    env.nodes = vec![EnvelopeNode::default(); num_points.min(12) as usize];
    for i in 0..env.nodes.len() {
        let mut tick = f.u16(i * 4);
        let value = f.u16(i * 4 + 2) as u8;
        if i > 0 && tick < env.nodes[i - 1].tick && tick & 0xFF00 == 0 {
            tick |= env.nodes[i - 1].tick & 0xFF00;
            if tick < env.nodes[i - 1].tick {
                tick = tick.wrapping_add(0x100);
            }
        }
        env.nodes[i] = EnvelopeNode { tick, value };
    }
    env.dw_flags = 0;
    if flags & 0x01 != 0 && !env.nodes.is_empty() {
        env.dw_flags |= ENV_ENABLED;
    }
    if sustain < 12 {
        if flags & 0x02 != 0 {
            env.dw_flags |= ENV_SUSTAIN;
        }
        env.n_sustain_start = sustain;
        env.n_sustain_end = sustain;
    }
    if loop_end < 12 && loop_end >= loop_start {
        if flags & 0x04 != 0 {
            env.dw_flags |= ENV_LOOP;
        }
        env.n_loop_start = loop_start;
        env.n_loop_end = loop_end;
    }
}

/// `XMInstrumentHeader::ConvertToMPT()` (`h` is the 263-byte header)
fn convert_instrument(h: &[u8], ins: &mut ModInstrument) {
    let f = Fields(h);
    let num_samples = f.u16(27);
    let x = &h[33..]; // XMInstrument
    let xf = Fields(x);
    ins.n_fade_out = xf.u16(206) as u32;
    convert_envelope(&mut ins.vol_env, &x[96..144], x[192], x[200], x[194], x[195], x[196]);
    convert_envelope(&mut ins.pan_env, &x[144..192], x[193], x[201], x[197], x[198], x[199]);
    for i in 0..96 {
        ins.keyboard[i + 12] = x[i] as u16;
    }
    let midi_enabled = x[208];
    if midi_enabled != 0 {
        ins.n_midi_channel = x[209].wrapping_add(1).clamp(1, 16);
    }
    ins.midi_pwd = xf.u16(212) as i8;
    for i in 0..96 {
        ins.keyboard[i + 12] = if (x[i] as u16) < num_samples { x[i] as u16 } else { 0 };
    }
    ins.name = f.string(4, 22);
}

/// `XMSample::ConvertToMPT()`
fn convert_sample(s: &Fields, smp: &mut ModSample) {
    smp.initialize(MOD_TYPE_XM);
    smp.n_volume = (s.u8(12) as u16 * 4).min(256);
    smp.n_pan = s.u8(15) as u16;
    smp.u_flags = CHN_PANNING;
    smp.n_fine_tune = s.u8(13) as i8;
    smp.relative_tone = s.u8(16) as i8;
    let flags = s.u8(14);
    smp.n_length = s.u32(0);
    smp.n_loop_start = s.u32(4);
    smp.n_loop_end = smp.n_loop_start.wrapping_add(s.u32(8));
    if flags & 0x10 != 0 {
        smp.n_length /= 2;
        smp.n_loop_start /= 2;
        smp.n_loop_end /= 2;
    }
    if flags & 0x20 != 0 {
        smp.n_length /= 2;
        smp.n_loop_start /= 2;
        smp.n_loop_end /= 2;
    }
    if flags & 0x03 != 0 && smp.n_loop_end > smp.n_loop_start {
        smp.u_flags |= CHN_LOOP;
        if flags & 0x02 != 0 {
            smp.u_flags |= CHN_PINGPONGLOOP;
        }
    }
}

/// `XMSample::GetSampleFormat()`
fn sample_format(s: &Fields) -> SampleIO {
    let flags = s.u8(14);
    if s.u8(17) == 0xAD && flags & 0x30 == 0 {
        return SampleIO::new(8, Channels::Mono, false, Encoding::Adpcm);
    }
    SampleIO::new(
        if flags & 0x10 != 0 { 16 } else { 8 },
        if flags & 0x20 != 0 { Channels::StereoSplit } else { Channels::Mono },
        false,
        Encoding::Delta,
    )
}

/// `Version::Parse()`: dot-separated hex groups
fn parse_version(s: &[u8]) -> u32 {
    let mut result = 0u32;
    for (i, part) in s.split(|&b| b == b'.').take(4).enumerate() {
        // std::istream >> std::hex: skip leading whitespace, then hex digits; failure gives 0
        let mut v: u64 = 0;
        let mut any = false;
        let mut overflow = false;
        for &b in part.iter().skip_while(|b| b.is_ascii_whitespace()) {
            let d = match (b as char).to_digit(16) {
                Some(d) => d as u64,
                None => break,
            };
            any = true;
            v = v * 16 + d;
            if v > u32::MAX as u64 {
                overflow = true;
            }
        }
        let v = if !any { 0 } else if overflow { u32::MAX } else { v as u32 };
        result |= (v & 0xFF) << ((3 - i) * 8);
    }
    result
}

impl SoundFile {
    /// `AllocateXMSamples()` (without the removal of unused samples when all 3999 slots are taken)
    fn allocate_xm_samples(&mut self, num_samples: u16) -> Vec<u16> {
        let num_samples = num_samples.min(32);
        let mut found: Vec<u16> = Vec::with_capacity(num_samples as usize);
        for _ in 0..num_samples {
            let mut candidate = self.m_n_samples + 1;
            if candidate as usize >= MAX_SAMPLES {
                for j in 1..=self.m_n_samples {
                    if self.samples[j as usize].has_sample_data() {
                        continue;
                    }
                    if !found.contains(&j) {
                        candidate = j;
                        for ins in self.instruments.iter_mut().take(self.m_n_instruments as usize + 1).skip(1).flatten() {
                            for k in ins.keyboard.iter_mut() {
                                if *k == candidate {
                                    *k = 0;
                                }
                            }
                        }
                        break;
                    }
                }
            }
            if candidate as usize >= MAX_SAMPLES {
                break;
            }
            found.push(candidate);
            if candidate > self.m_n_samples {
                self.m_n_samples = candidate;
            }
        }
        found
    }

    /// `ReadXMPatterns()`
    fn read_xm_patterns(&mut self, file: &mut Reader, version: u16, num_patterns: usize) {
        let nch = self.m_n_channels as usize;
        self.patterns = vec![None; num_patterns];
        for pat in 0..num_patterns {
            let cur_pos = file.pos();
            let header_size = file.u32() as usize;
            file.skip(1);
            let mut num_rows = if version == 0x0102 { file.u8() as u32 + 1 } else { file.u16() as u32 };
            let packed_size = file.u16() as usize;
            if num_rows == 0 {
                num_rows = 64;
            } else if num_rows > MAX_PATTERN_ROWS {
                num_rows = MAX_PATTERN_ROWS;
            }
            file.seek(cur_pos.saturating_add(header_size));
            let mut chunk = file.read_chunk(packed_size);
            let mut pattern = Pattern::new(num_rows, self.m_n_channels);
            if packed_size == 0 {
                self.patterns[pat] = Some(pattern);
                continue;
            }
            for m in pattern.data.iter_mut().take(num_rows as usize * nch) {
                let mut info = chunk.u8();
                let mut vol = 0u8;
                if info & 0x80 != 0 {
                    if info & 0x01 != 0 {
                        m.note = chunk.u8();
                    }
                } else {
                    m.note = info;
                    info = 0xFF;
                }
                if info & 0x02 != 0 {
                    m.instr = chunk.u8();
                }
                if info & 0x04 != 0 {
                    vol = chunk.u8();
                }
                if info & 0x08 != 0 {
                    m.command = chunk.u8();
                }
                if info & 0x10 != 0 {
                    m.param = chunk.u8();
                }
                if m.note == 97 {
                    m.note = NOTE_KEYOFF;
                } else if m.note > 0 && m.note < 97 {
                    m.note += 12;
                } else {
                    m.note = NOTE_NONE;
                }
                if m.command | m.param != 0 {
                    convert_mod_command(m);
                } else {
                    m.command = CMD_NONE;
                }
                if m.instr == 0xFF {
                    m.instr = 0;
                }
                if (0x10..=0x50).contains(&vol) {
                    m.volcmd = VOLCMD_VOLUME;
                    m.vol = vol - 0x10;
                } else if vol >= 0x60 {
                    const TRANS: [u8; 10] = [
                        VOLCMD_VOLSLIDEDOWN,
                        VOLCMD_VOLSLIDEUP,
                        VOLCMD_FINEVOLDOWN,
                        VOLCMD_FINEVOLUP,
                        VOLCMD_VIBRATOSPEED,
                        VOLCMD_VIBRATODEPTH,
                        VOLCMD_PANNING,
                        VOLCMD_PANSLIDELEFT,
                        VOLCMD_PANSLIDERIGHT,
                        VOLCMD_TONEPORTAMENTO,
                    ];
                    m.volcmd = TRANS[((vol - 0x60) >> 4) as usize];
                    m.vol = vol & 0x0F;
                    if m.volcmd == VOLCMD_PANNING {
                        m.vol *= 4;
                    }
                }
            }
            self.patterns[pat] = Some(pattern);
        }
    }

    /// `ModSequence::RemovePattern()`
    fn order_remove_pattern(&mut self, pat: u16) {
        let len = self.order.orders.iter().rposition(|&p| p != ModSequence::INVALID).map(|i| i + 1).unwrap_or(0);
        let mut new_position = vec![0u16; len];
        let mut max_jump = 0u16;
        for (i, np) in new_position.iter_mut().enumerate() {
            *np = (i as u16).wrapping_sub(max_jump);
            if self.order.orders[i] == pat {
                max_jump += 1;
            }
        }
        if max_jump == 0 {
            return;
        }
        self.order.orders.retain(|&p| p != pat);
        // like the C++, a pattern that occurs several times in the order list is remapped several times
        for oi in 0..self.order.orders.len() {
            let pi = self.order.orders[oi] as usize;
            if pi < self.patterns.len() {
                if let Some(pt) = self.patterns[pi].as_mut() {
                    for m in pt.data.iter_mut() {
                        if m.command == CMD_POSITIONJUMP && (m.param as usize) < new_position.len() {
                            m.param = new_position[m.param as usize] as u8;
                        }
                    }
                }
            }
        }
        if (self.order.restart_pos as usize) < new_position.len() {
            self.order.restart_pos = new_position[self.order.restart_pos as usize];
        }
    }

    /// `ReadXM()`
    pub fn read_xm(&mut self, data: &[u8]) -> bool {
        let mut file = Reader::new(data);
        let Some(hb) = file.read_bytes(80) else { return false };
        let h = Fields(hb);
        let song_name = &hb[17..37];
        let tracker_name = &hb[38..58];
        let version = h.u16(58);
        let size = h.u32(60);
        let (orders, restart_pos, channels, patterns, instruments, flags, speed, tempo) =
            (h.u16(64), h.u16(66), h.u16(68), h.u16(70), h.u16(72), h.u16(74), h.u16(76), h.u16(78));
        if channels == 0 || channels as usize > MAX_BASECHANNELS || &hb[0..17] != b"Extended Module: " {
            return false;
        }
        if !file.can_read(orders as usize + 4 * (patterns as usize + instruments as usize)) {
            return false;
        }

        self.initialize_globals(MOD_TYPE_XM);
        for s in self.chn_settings.iter_mut() {
            *s = ModChannelSettings::default();
        }
        self.m_n_mix_levels = MixLevels::Compatible;
        self.m_dw_last_saved_with_version = 0;

        let mut made_with: u32;
        let mut is_mad_tracker = false;
        if tracker_name == b"FastTracker v2.00   " && size == 276 {
            made_with = if version < 0x0104 {
                VER_FT2_GENERIC | VER_CONFIRMED
            } else if song_name.contains(&0) {
                VER_FT2_CLONE | VER_NEW_MODPLUG | VER_EMPTY_ORDERS
            } else {
                VER_FT2_GENERIC | VER_NEW_MODPLUG
            };
        } else if tracker_name == b"FastTracker v 2.00  " {
            made_with = VER_OLD_MODPLUG;
        } else {
            made_with = VER_CONFIRMED;
            if tracker_name.starts_with(b"OpenMPT ") {
                made_with = VER_OPENMPT | VER_CONFIRMED | VER_EMPTY_ORDERS;
            } else if tracker_name.starts_with(b"MilkyTracker ") {
                if &tracker_name[12..20] != b"        " {
                    self.m_n_mix_levels = MixLevels::CompatibleFT2;
                }
            } else if tracker_name == b"Fasttracker II clone" {
                made_with = VER_FT2_GENERIC | VER_CONFIRMED;
            } else if tracker_name.starts_with(b"MadTracker 2.0\0") {
                self.pb_set(kFT2PortaNoNote, false);
                self.pb_set(kFT2Arpeggio, false);
                is_mad_tracker = true;
            } else if tracker_name.starts_with(b"Skale Tracker\0") || tracker_name.starts_with(b"Sk@le Tracker\0") {
                self.pb_set(kFT2ST3OffsetOutOfRange, false);
                self.pb_set(kFT2Arpeggio, false);
            } else if tracker_name.starts_with(b"*Converted ") {
                made_with = VER_DIGITRAKKER;
            }
        }
        let _ = is_mad_tracker;

        self.m_song_name = h.string(17, 20);
        self.m_n_min_period = 1;
        self.m_n_max_period = 31999;
        self.order.restart_pos = restart_pos;
        self.m_n_channels = channels;
        self.m_n_instruments = instruments.min(MAX_INSTRUMENTS as u16 - 1);
        if speed != 0 {
            self.m_n_default_speed = speed as u32;
        }
        if tempo != 0 {
            self.m_n_default_tempo = Tempo::new((tempo as u32).clamp(32, 1000), 0);
        }
        self.m_song_flags = 0;
        self.song_set(SONG_LINEARSLIDES, flags & 0x01 != 0);
        self.song_set(SONG_EXFILTERRANGE, flags & 0x1000 != 0);
        if self.song(SONG_EXFILTERRANGE) && made_with == (VER_FT2_GENERIC | VER_NEW_MODPLUG) {
            made_with = VER_FT2_CLONE | VER_NEW_MODPLUG | VER_CONFIRMED;
        }

        // ReadOrderFromFile<uint8> (no stop/ignore index conversion)
        if file.can_read(orders as usize) {
            self.order.orders = (0..(orders as usize).min(MAX_ORDERS)).map(|_| file.u8() as u16).collect();
        }
        if orders == 0 && made_with & VER_EMPTY_ORDERS == 0 {
            self.order.orders = vec![0];
        }
        file.seek((size as usize).saturating_add(60));

        if version >= 0x0104 {
            self.read_xm_patterns(&mut file, version, patterns as usize);
        }

        let mut sample_flags: Vec<SampleIO> = Vec::new();
        let mut sample_reserved = 0u8;
        let mut instr_type: i32 = -1;

        for instr in 1..=self.m_n_instruments {
            let mut header_size = file.u32() as usize;
            if header_size == 0 {
                header_size = XM_INSTRUMENT_HEADER_SIZE;
            }
            file.seek(file.pos().saturating_sub(4));
            // ReadStructPartial
            let mut ih = [0u8; XM_INSTRUMENT_HEADER_SIZE];
            let copy = header_size.min(XM_INSTRUMENT_HEADER_SIZE).min(file.bytes_left());
            ih[..copy].copy_from_slice(&file.rest()[..copy]);
            file.skip(header_size);
            let ihf = Fields(&ih);
            let ih_size = ihf.u32(0);
            let num_samples = ihf.u16(27);
            let sample_header_size = ihf.u32(29);

            if made_with == VER_OLD_MODPLUG {
                made_with |= VER_CONFIRMED;
                if ih_size == 245 {
                    self.m_dw_last_saved_with_version = ver(1, 0, 0, 0xA5);
                } else if ih_size == 263 {
                    self.m_dw_last_saved_with_version = ver(1, 0, 0, 0xB3);
                } else {
                    made_with = VER_CONFIRMED;
                }
            } else if num_samples == 0 {
                if ih_size == 263 && sample_header_size == 0 && made_with & VER_NEW_MODPLUG != 0 {
                    made_with |= VER_CONFIRMED;
                } else if ih_size != 29 && made_with & VER_DIGITRAKKER != 0 {
                    made_with &= !VER_DIGITRAKKER;
                } else if made_with & (VER_FT2_CLONE | VER_FT2_GENERIC) != 0 && ih_size != 33 {
                    made_with = 0;
                }
            }

            if !self.allocate_instrument(instr, 0) {
                continue;
            }
            convert_instrument(&ih, self.instruments[instr as usize].as_mut().unwrap());

            let itype = ih[26] as i32;
            if instr_type == -1 {
                instr_type = itype;
            } else if instr_type != itype && made_with & VER_FT2_GENERIC != 0 {
                made_with &= !VER_FT2_GENERIC;
                made_with |= VER_FT2_CLONE;
            }

            if num_samples > 0 {
                let x = &ih[33..];
                if (x[208] | x[209] | x[210] | x[211] | x[214]) != 0 {
                    made_with &= !(VER_OLD_MODPLUG | VER_NEW_MODPLUG);
                }
                let slots = self.allocate_xm_samples(num_samples);
                {
                    let ins = self.instruments[instr as usize].as_mut().unwrap();
                    for k in 12..96 + 12 {
                        let v = ins.keyboard[k] as usize;
                        if v < slots.len() {
                            ins.keyboard[k] = slots[v];
                        }
                    }
                }
                if version >= 0x0104 {
                    sample_flags.clear();
                }
                let mut sample_size = vec![0u32; num_samples as usize];
                let vib = (x[202], x[203], x[204], x[205]);
                for sample in 0..num_samples as usize {
                    let sh: [u8; XM_SAMPLE_HEADER_SIZE] = match file.read_bytes(XM_SAMPLE_HEADER_SIZE) {
                        Some(b) => b.try_into().unwrap(),
                        None => [0; XM_SAMPLE_HEADER_SIZE],
                    };
                    let s = Fields(&sh);
                    sample_flags.push(sample_format(&s));
                    sample_size[sample] = s.u32(0);
                    sample_reserved |= s.u8(17);
                    if sample < slots.len() {
                        let smp = &mut self.samples[slots[sample] as usize];
                        convert_sample(&s, smp);
                        smp.n_vib_type = vib.0;
                        smp.n_vib_sweep = vib.1;
                        smp.n_vib_depth = vib.2;
                        smp.n_vib_rate = vib.3;
                        smp.name = s.string(18, 22);
                        if s.u8(14) & 3 == 3 && made_with & VER_NEW_MODPLUG != 0 {
                            made_with |= VER_MODPLUG_1_09;
                        }
                    }
                }
                if version >= 0x0104 {
                    for sample in 0..num_samples as usize {
                        let io = sample_flags[sample];
                        let len = if io.encoding != Encoding::Adpcm {
                            sample_size[sample] as usize
                        } else {
                            16 + (sample_size[sample].wrapping_add(1) / 2) as usize
                        };
                        let mut chunk = file.read_chunk(len);
                        // an empty chunk is an invalid FileReader: ReadSample() returns before allocating
                        if sample < slots.len() && !chunk.is_empty() {
                            let smp = &mut self.samples[slots[sample] as usize];
                            let r = chunk.rest();
                            if r.len() >= 8 && &r[4..8] == b"OggS" {
                                // OggMod sample: not decoded (silent)
                                if io.bits >= 16 {
                                    smp.u_flags |= CHN_16BIT;
                                }
                                if io.channels != Channels::Mono {
                                    smp.u_flags |= CHN_STEREO;
                                }
                                let original = u32::from_le_bytes([r[0], r[1], r[2], r[3]]);
                                smp.n_length = original
                                    / (if smp.u_flags & CHN_16BIT != 0 { 2 } else { 1 })
                                    / (if smp.u_flags & CHN_STEREO != 0 { 2 } else { 1 });
                            } else {
                                io.read_sample(smp, &mut chunk);
                            }
                        }
                    }
                }
            }
        }

        if sample_reserved == 0 && made_with & VER_NEW_MODPLUG != 0 && song_name.contains(&0) {
            made_with |= VER_CONFIRMED;
        }

        if version < 0x0104 {
            self.read_xm_patterns(&mut file, version, patterns as usize);
            for sample in 1..=self.m_n_samples as usize {
                if let Some(io) = sample_flags.get(sample - 1).copied() {
                    io.read_sample(&mut self.samples[sample], &mut file);
                }
            }
        }

        if file.rest().starts_with(b"text") {
            file.skip(4);
            let n = file.u32() as usize;
            file.skip(n);
            made_with |= VER_CONFIRMED;
        }

        let mut has_midi_config = false;
        if file.rest().starts_with(b"MIDI") {
            file.skip(4);
            let n = file.u32() as usize;
            let mut cfg = vec![0u8; 4896];
            let copy = n.min(4896).min(file.bytes_left());
            cfg[..copy].copy_from_slice(&file.rest()[..copy]);
            file.skip(n);
            let macro_at = |i: usize| -> String {
                let mut m: Vec<u8> = cfg[i * 32..i * 32 + 32].to_vec();
                m[31] = 0;
                let len = m.iter().position(|&b| b == 0).unwrap_or(31);
                m[..len].iter().map(|&b| if !(32..127).contains(&b) { ' ' } else { b as char }).collect()
            };
            self.m_midi_cfg.sfx = (0..16).map(|i| macro_at(9 + i)).collect();
            self.m_midi_cfg.zxx = (0..128).map(|i| macro_at(25 + i)).collect();
            has_midi_config = true;
            made_with |= VER_CONFIRMED;
        }

        if file.rest().starts_with(b"PNAM") {
            file.skip(4);
            let n = (file.u32() as usize / 32).min(self.patterns.len());
            file.skip(n * 32);
            made_with |= VER_CONFIRMED;
        }
        if file.rest().starts_with(b"CNAM") {
            file.skip(4);
            let n = (file.u32() as usize / MAX_CHANNELNAME).min(self.m_n_channels as usize);
            file.skip(n * MAX_CHANNELNAME);
            made_with |= VER_CONFIRMED;
        }
        if file.can_read(8) {
            let old = file.pos();
            self.load_mix_plugins(&mut file);
            if file.pos() != old {
                made_with |= VER_CONFIRMED;
            }
        }

        if made_with & VER_CONFIRMED != 0 {
            if made_with & VER_MODPLUG_1_09 != 0 {
                self.m_dw_last_saved_with_version = ver(1, 0x09, 0, 0);
            } else if made_with & VER_NEW_MODPLUG != 0 {
                self.m_dw_last_saved_with_version = ver(1, 0x16, 0, 0);
            }
        }

        if tracker_name.starts_with(b"OpenMPT ") {
            self.m_dw_last_saved_with_version = parse_version(&tracker_name[8..20]);
            made_with = VER_OPENMPT | VER_CONFIRMED;
            self.m_n_mix_levels = if self.m_dw_last_saved_with_version < ver(1, 0x22, 0x07, 0x19) {
                MixLevels::Compatible
            } else {
                MixLevels::CompatibleFT2
            };
        }

        if self.m_dw_last_saved_with_version != 0 && made_with & VER_OPENMPT == 0 {
            self.m_n_mix_levels = MixLevels::Original;
            self.m_play_behaviour = 0;
        }

        if made_with & VER_FT2_GENERIC != 0 {
            self.m_n_mix_levels = MixLevels::CompatibleFT2;
            if !has_midi_config {
                self.m_midi_cfg.sfx.iter_mut().for_each(|s| s.clear());
                self.m_midi_cfg.zxx.iter_mut().for_each(|s| s.clear());
            }
            if version >= 0x0104 {
                self.pb_set(kFT2VolumeRamping, true);
            }
        }

        let mut is_openmpt_made = false;
        if self.m_n_instruments != 0 {
            is_openmpt_made = self.load_extended_instrument_properties(&mut file);
        }
        self.load_extended_song_properties(&mut file, true, &mut is_openmpt_made);
        if is_openmpt_made && self.m_dw_last_saved_with_version < ver(1, 0x17, 0, 0) {
            self.m_dw_last_saved_with_version = ver(1, 0x17, 0, 0);
        }

        if self.m_dw_last_saved_with_version != 0 && self.m_dw_last_saved_with_version < ver(1, 0x22, 0x02, 0x02) {
            if !self.is_valid_pat(0xFE) {
                self.order_remove_pattern(0xFE);
            }
            if !self.is_valid_pat(0xFF) {
                for p in self.order.orders.iter_mut() {
                    if *p == 0xFF {
                        *p = ModSequence::INVALID;
                    }
                }
            }
        }
        true
    }
}
