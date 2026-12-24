//! Load_s3m.cpp / S3MTools.cpp: Scream Tracker 3 modules (PCM samples; AdLib instruments are left silent).

use crate::behaviour::*;
use crate::load_it::{s3m_convert, ver};
use crate::load_j2b::{Fields, Reader};
use crate::sampleio::{Channels, Encoding, SampleIO};
use crate::sndfile::*;
use crate::types::*;

const fn schism_date(y: i32, m: i32, d: i32) -> i32 {
    let mm = (m + 9) % 12;
    let yy = y - mm / 10;
    yy * 365 + yy / 4 - yy / 100 + yy / 400 + (mm * 306 + 5) / 10 + (d - 1)
}
const SCHISM_EPOCH: i32 = schism_date(2009, 10, 31);

const TRK_SCREAMTRACKER: u16 = 0x1000;
const TRK_IMAGOORPHEUS: u16 = 0x2000;
const TRK_IMPULSETRACKER: u16 = 0x3000;
const TRK_SCHISMTRACKER: u16 = 0x4000;
const TRK_OPENMPT: u16 = 0x5000;
const TRK_BEROTRACKER: u16 = 0x6000;
const TRK_ST3_00: u16 = 0x1300;
const TRK_ST3_20: u16 = 0x1320;
const TRK_ST3_01: u16 = 0x1301;
const TRK_IT2_14: u16 = 0x3214;
const TRK_BEROTRACKER_OLD: u16 = 0x4100;

impl SoundFile {
    /// `ReadS3M()`
    pub fn read_s3m(&mut self, data: &[u8]) -> bool {
        let mut file = Reader::new(data);
        let Some(hb) = file.read_bytes(96) else { return false };
        let h = Fields(hb);
        let format_version = h.u16(42);
        if &hb[44..48] != b"SCRM" || h.u8(29) != 0x10 || (format_version != 1 && format_version != 2) {
            return false;
        }
        let (ord_num, smp_num, pat_num) = (h.u16(32) as usize, h.u16(34) as usize, h.u16(36) as usize);
        if !file.can_read(ord_num + (smp_num + pat_num) * 2) {
            return false;
        }
        let (flags, cwtv) = (h.u16(38), h.u16(40));
        let (global_vol, speed, tempo, master_volume, ultra_clicks, use_pan_table) = (h.u8(48), h.u8(49), h.u8(50), h.u8(51), h.u8(52), h.u8(53));
        let (reserved2, special) = (h.u16(54), h.u16(62));
        let channels = &hb[64..96];

        self.initialize_globals(MOD_TYPE_S3M);
        self.m_dw_last_saved_with_version = 0;
        self.m_n_min_period = 64;
        self.m_n_max_period = 32767;

        let mut keep_midi_macros = false;
        let mut non_compat = false;
        let mut is_st3 = false;
        let schism_date_version = SCHISM_EPOCH.wrapping_add(if cwtv == 0x4FFF { reserved2 as i32 } else { cwtv as i32 - 0x4050 });
        match cwtv & 0xF000 {
            TRK_SCREAMTRACKER => {
                if cwtv == TRK_ST3_20 && special == 0 && ord_num & 0x0F == 0 && ultra_clicks == 0 && flags & !0x50 == 0 {
                    self.m_dw_last_saved_with_version = if master_volume & 0x80 != 0 { ver(1, 0x16, 0, 0) } else { ver(1, 0, 0, 0) };
                    keep_midi_macros = true;
                    non_compat = true;
                    self.pb_set(kST3LimitPeriod, true);
                } else if cwtv == TRK_ST3_20 && special == 0 && ultra_clicks == 0 && flags == 0 && use_pan_table == 0 {
                    // Velvet Studio
                } else {
                    is_st3 = true;
                }
            }
            TRK_IMAGOORPHEUS => non_compat = true,
            TRK_IMPULSETRACKER => {
                non_compat = true;
                self.pb_set(kPeriodsAreHertz, true);
                self.pb_set(kITRetrigger, true);
                self.pb_set(kITShortSampleRetrig, true);
                self.pb_set(kST3SampleSwap, true);
                self.m_n_min_period = 1;
            }
            TRK_SCHISMTRACKER => {
                if cwtv == TRK_BEROTRACKER_OLD {
                    self.pb_set(kST3LimitPeriod, true);
                } else {
                    self.m_n_min_period = 1;
                    if schism_date_version >= schism_date(2021, 5, 2) {
                        self.pb_set(kPeriodsAreHertz, true);
                    }
                    if schism_date_version >= schism_date(2016, 5, 13) {
                        self.pb_set(kITShortSampleRetrig, true);
                    }
                }
                non_compat = true;
            }
            TRK_OPENMPT => {
                let mut v = ((cwtv & 0x0FFF) as u32) << 16;
                if v >= ver(1, 0x29, 0, 0) {
                    v |= reserved2 as u32;
                }
                self.m_dw_last_saved_with_version = v;
            }
            TRK_BEROTRACKER => self.pb_set(kST3LimitPeriod, true),
            _ => {}
        }
        if non_compat {
            for b in [kST3NoMutedChannels, kST3EffectMemory, kST3PortaSampleChange, kST3VibratoMemory, KST3PortaAfterArpeggio, kST3OffsetWithoutInstrument, kApplyUpperPeriodLimit] {
                self.pb_set(b, false);
            }
        }
        if cwtv & 0xF000 > TRK_SCREAMTRACKER && (cwtv & 0xF000 != TRK_IMPULSETRACKER || cwtv >= TRK_IT2_14) {
            keep_midi_macros = true;
        }
        self.m_midi_cfg = MidiMacroConfig::default();
        if !keep_midi_macros {
            self.m_midi_cfg.sfx.iter_mut().for_each(|s| s.clear());
            self.m_midi_cfg.zxx.iter_mut().for_each(|s| s.clear());
        }

        self.m_song_name = h.string(0, 28);
        if flags & 0x10 != 0 {
            self.song_set(SONG_AMIGALIMITS, true);
        }
        if flags & 0x01 != 0 {
            self.song_set(SONG_S3MOLDVIBRATO, true);
        }
        if cwtv == TRK_ST3_00 || flags & 0x40 != 0 {
            self.song_set(SONG_FASTVOLSLIDES, true);
        }
        self.m_n_default_speed = speed as u32;
        if speed == 0 || (speed == 255 && is_st3) {
            self.m_n_default_speed = 6;
        }
        self.m_n_default_tempo = Tempo::new(tempo as u32, 0);
        if tempo < 33 {
            self.m_n_default_tempo = Tempo::new(if is_st3 { 125 } else { 32 }, 0);
        }
        self.m_n_default_global_volume = global_vol.min(64) as u32 * 4;
        if self.m_n_default_global_volume == 0 && cwtv < TRK_ST3_20 {
            self.m_n_default_global_volume = MAX_GLOBAL_VOLUME;
        }
        self.m_n_sample_pre_amp = if format_version == 1 && master_volume < 8 {
            ((master_volume as u32 + 1) * 0x10).min(0x7F)
        } else if master_volume == 2 || master_volume == (2 | 0x10) {
            0x20
        } else if master_volume & 0x7F == 0 {
            48
        } else {
            ((master_volume & 0x7F) as u32).max(0x10)
        };
        let is_stereo = master_volume & 0x80 != 0 || self.m_dw_last_saved_with_version != 0;
        if !is_stereo {
            self.m_n_sample_pre_amp = muldivr_unsigned(self.m_n_sample_pre_amp, 8, 11);
        }

        self.m_n_channels = 4;
        let mut is_adlib = [false; 32];
        for i in 0..32 {
            let s = &mut self.chn_settings[i];
            *s = ModChannelSettings::default();
            let ctype = channels[i] & !0x80;
            if channels[i] != 0xFF {
                self.m_n_channels = i as u16 + 1;
                if is_stereo {
                    s.n_pan = if ctype & 8 != 0 { 0xCC } else { 0x33 };
                }
            }
            if channels[i] & 0x80 != 0 {
                s.dw_flags = CHN_MUTE;
            }
            if (16..=29).contains(&ctype) {
                s.n_pan = 128;
                is_adlib[i] = true;
            }
        }

        if file.can_read(ord_num) {
            self.order.orders = (0..ord_num.min(MAX_ORDERS))
                .map(|_| match file.u8() {
                    0xFF => ModSequence::INVALID,
                    0xFE => ModSequence::IGNORE,
                    p => p as u16,
                })
                .collect();
        }
        let sample_offsets: Vec<u16> = (0..smp_num).map(|_| file.u16()).collect();
        let pattern_offsets: Vec<u16> = (0..pat_num).map(|_| file.u16()).collect();
        if use_pan_table == 0xFC {
            if let Some(pan) = file.read_bytes(32) {
                for i in 0..32 {
                    if pan[i] & 0x20 != 0 && (!is_st3 || !is_adlib[i]) {
                        self.chn_settings[i].n_pan = (((pan[i] & 0x0F) as u16) * 256 + 8) / 15;
                    }
                }
            }
        }

        self.m_n_samples = (smp_num as u16).min(MAX_SAMPLES as u16 - 1);
        let mut any_samples = false;
        let mut gus_addresses: u16 = 0;
        for smp in 0..self.m_n_samples as usize {
            let off = sample_offsets[smp] as usize * 16;
            if off > data.len() {
                continue;
            }
            file.seek(off);
            let Some(sb) = file.read_bytes(80) else { continue };
            let s = Fields(sb);
            let sample_type = s.u8(0);
            let length = s.u32(16);
            let sflags = s.u8(31);
            let mpt = &mut self.samples[smp + 1];
            mpt.initialize(MOD_TYPE_S3M);
            if sample_type == 1 || sample_type == 0 {
                if sample_type == 1 {
                    mpt.n_length = length;
                    mpt.n_loop_start = s.u32(20).min(mpt.n_length.wrapping_sub(1));
                    mpt.n_loop_end = s.u32(24).min(mpt.n_length);
                    if sflags & 0x01 != 0 {
                        mpt.u_flags |= CHN_LOOP;
                    } else {
                        mpt.u_flags &= !CHN_LOOP;
                    }
                }
                if mpt.n_loop_end < 2 || mpt.n_loop_start >= mpt.n_loop_end {
                    mpt.n_loop_start = 0;
                    mpt.n_loop_end = 0;
                    mpt.u_flags = 0;
                }
            } else if sample_type == 2 {
                // AdLib instrument: not supported (silent)
                mpt.u_flags |= CHN_ADLIB;
            }
            mpt.n_volume = s.u8(28).min(64) as u16 * 4;
            mpt.n_c5_speed = s.u32(32);
            if is_st3 {
                if sample_type == 2 {
                    mpt.n_c5_speed &= 0xFFFF;
                } else {
                    mpt.n_c5_speed = mpt.n_c5_speed.min(0xFFFF);
                }
            }
            if mpt.n_c5_speed == 0 {
                mpt.n_c5_speed = 8363;
            } else if mpt.n_c5_speed < 1024 {
                mpt.n_c5_speed = 1024;
            }
            mpt.name = s.string(48, 28);
            if sample_type < 2 {
                let sample_offset = ((sb[14] as usize) << 4) | ((sb[15] as usize) << 12) | ((sb[13] as usize) << 20);
                if length != 0 && sample_offset <= data.len() {
                    file.seek(sample_offset);
                    let b16 = sflags & 0x04 != 0;
                    let stereo = sflags & 0x02 != 0;
                    let io = if s.u8(30) == 0x04 && !b16 && !stereo {
                        SampleIO::new(8, Channels::Mono, false, Encoding::Adpcm)
                    } else {
                        SampleIO::new(
                            if b16 { 16 } else { 8 },
                            if stereo { Channels::StereoSplit } else { Channels::Mono },
                            false,
                            if format_version == 1 { Encoding::Signed } else { Encoding::Unsigned },
                        )
                    };
                    io.read_sample(mpt, &mut file);
                    any_samples = true;
                }
                gus_addresses |= s.u16(40);
            }
        }
        if is_st3 && any_samples && gus_addresses == 0 && cwtv != TRK_ST3_00 {
            // not really ST3
        } else if is_st3 {
            let use_gus = gus_addresses > 1;
            self.pb_set(kST3PortaSampleChange, use_gus);
            self.pb_set(kST3SampleSwap, !use_gus);
            self.pb_set(kITShortSampleRetrig, !use_gus);
            if use_gus {
                self.m_n_sample_pre_amp = 48;
            }
        }

        let mut pix_play_panning = cwtv < TRK_ST3_20;
        let (mut zxx_left, mut zxx_right) = (0i32, 0i32);
        let read_patterns = pat_num.min(255);
        let nch = self.m_n_channels as usize;
        self.patterns = vec![None; read_patterns];
        for pat in 0..read_patterns {
            let mut pattern = Pattern::new(64, self.m_n_channels);
            let off = pattern_offsets[pat] as usize * 16;
            if pattern_offsets[pat] == 0 || off > data.len() {
                self.patterns[pat] = Some(pattern);
                continue;
            }
            file.seek(off);
            file.skip(2);
            let mut row = 0usize;
            while row < 64 {
                let info = file.u8();
                if info == 0 {
                    row += 1;
                    continue;
                }
                let channel = (info & 0x1F) as usize;
                let mut dummy = ModCommand::default();
                let m: &mut ModCommand = if channel < nch { &mut pattern.data[row * nch + channel] } else { &mut dummy };
                if info & 0x20 != 0 {
                    let (note, instr) = file.read_bytes(2).map(|b| (b[0], b[1])).unwrap_or((0, 0));
                    if note < 0xF0 {
                        m.note = ((note & 0x0F) as i32 + 12 * (note >> 4) as i32 + 12 + NOTE_MIN as i32).clamp(NOTE_MIN as i32, NOTE_MAX as i32) as u8;
                    } else if note == 0xFE {
                        m.note = NOTE_NOTECUT;
                    } else if note == 0xFF {
                        m.note = NOTE_NONE;
                    }
                    m.instr = instr;
                }
                if info & 0x40 != 0 {
                    let volume = file.u8();
                    if (128..=192).contains(&volume) {
                        m.volcmd = VOLCMD_PANNING;
                        m.vol = volume - 128;
                    } else {
                        m.volcmd = VOLCMD_VOLUME;
                        m.vol = volume.min(64);
                    }
                }
                if info & 0x80 != 0 {
                    let (command, param) = file.read_bytes(2).map(|b| (b[0], b[1])).unwrap_or((0, 0));
                    m.command = command;
                    m.param = param;
                    s3m_convert(m, false);
                    if m.command == CMD_S3MCMDEX && m.param & 0xF0 == 0xA0 && cwtv < TRK_ST3_20 {
                        m.param = 0x80 | ((m.param & 0x0F) ^ 8);
                    } else if m.command == CMD_MIDI {
                        if m.param > 0x0F {
                            pix_play_panning = false;
                        } else if m.param < 0x08 {
                            zxx_left += 1;
                        } else if m.param > 0x08 {
                            zxx_right += 1;
                        }
                    } else if m.command == CMD_OFFSET && m.param == 0 && cwtv <= TRK_ST3_01 {
                        m.command = CMD_DUMMY;
                    }
                }
            }
            self.patterns[pat] = Some(pattern);
        }
        if pix_play_panning && zxx_left + zxx_right >= nch as i32 && zxx_right - zxx_left < nch as i32 {
            for p in self.patterns.iter_mut().flatten() {
                for m in p.data.iter_mut() {
                    if m.command == CMD_MIDI {
                        m.command = CMD_S3MCMDEX;
                        m.param |= 0x80;
                    }
                }
            }
        }
        true
    }
}
