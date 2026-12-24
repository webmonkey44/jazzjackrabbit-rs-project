//! Load_mod.cpp: ProTracker and compatible MODs (M.K., xCHN, FLTx, ...), 15-sample SoundTracker modules,
//! SoundTracker 2.6 / Ice Tracker and ProTracker 3.6 IFF files. Startrekker AM synth instruments (external
//! files) are not supported, like in libopenmpt builds without external samples.

use crate::behaviour::*;
use crate::load_j2b::Reader;
use crate::load_xm::convert_mod_command;
use crate::sampleio::{Channels, Encoding, SampleIO};
use crate::snd_fx::mod2xm_fine_tune;
use crate::sndfile::*;
use crate::tables::ProTrackerPeriodTable;
use crate::types::*;

const INVALID_BYTE_THRESHOLD: u32 = 40;
const INVALID_BYTE_FRAGILE_THRESHOLD: u32 = 1;

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}

/// `MODSampleHeader` (30 bytes)
#[derive(Clone, Copy)]
struct ModSampleHeader {
    name: [u8; 22],
    length: u16,
    finetune: u8,
    volume: u8,
    loop_start: u16,
    loop_length: u16,
}

impl ModSampleHeader {
    fn parse(b: Option<&[u8]>) -> Self {
        let b = b.unwrap_or(&[0u8; 30]);
        let mut name = [0u8; 22];
        name.copy_from_slice(&b[..22]);
        ModSampleHeader { name, length: be16(b, 22), finetune: b[24], volume: b[25], loop_start: be16(b, 26), loop_length: be16(b, 28) }
    }

    /// `ConvertToMPT()`
    fn convert(&self, smp: &mut ModSample, is_4chn: bool) {
        smp.initialize(MOD_TYPE_MOD);
        smp.n_length = self.length as u32 * 2;
        smp.n_fine_tune = mod2xm_fine_tune((self.finetune & 0x0F) as i32);
        smp.n_volume = 4 * self.volume.min(64) as u16;
        let mut l_start = self.loop_start as u32 * 2;
        let l_length = self.loop_length as u32 * 2;
        if l_length > 2 && l_start + l_length > smp.n_length && l_start / 2 + l_length <= smp.n_length {
            l_start /= 2;
        }
        if smp.n_length == 2 {
            smp.n_length = 0;
        }
        if smp.n_length != 0 {
            smp.n_loop_start = l_start;
            smp.n_loop_end = l_start + l_length;
            if smp.n_loop_start >= smp.n_length {
                smp.n_loop_start = smp.n_length - 1;
            }
            if smp.n_loop_start > smp.n_loop_end || smp.n_loop_end < 4 || smp.n_loop_end - smp.n_loop_start < 4 {
                smp.n_loop_start = 0;
                smp.n_loop_end = 0;
            }
            if smp.n_loop_end <= 8 && smp.n_loop_start == 0 && smp.n_length > smp.n_loop_end && is_4chn {
                smp.n_loop_end = 0;
            }
            if smp.n_loop_end > smp.n_loop_start {
                smp.u_flags |= CHN_LOOP;
            }
        }
    }

    fn invalid_byte_score(&self) -> u32 {
        (self.volume > 64) as u32 + (self.finetune > 15) as u32 + (self.loop_start as u32 > self.length as u32 * 2) as u32
    }
}

fn sample_name(name: &[u8; 22]) -> String {
    let end = name.iter().position(|&b| b == 0).unwrap_or(22);
    name[..end].iter().map(|&c| if c < b' ' { ' ' } else { c as char }).collect::<String>().trim_end().to_string()
}

/// `ReadSample()` (the header part)
fn read_sample_header(file: &mut Reader, smp: &mut ModSample, is_4chn: bool) -> (ModSampleHeader, u32) {
    let h = ModSampleHeader::parse(file.read_bytes(30));
    h.convert(smp, is_4chn);
    smp.name = sample_name(&h.name);
    let score = h.invalid_byte_score();
    (h, score)
}

type ModPatternData = [[u8; 4]; 256];

fn read_pattern_data(file: &mut Reader) -> Option<ModPatternData> {
    let b = file.read_bytes(1024)?;
    let mut d = [[0u8; 4]; 256];
    for (i, e) in d.iter_mut().enumerate() {
        e.copy_from_slice(&b[i * 4..i * 4 + 4]);
    }
    Some(d)
}

fn count_malformed(data: &ModPatternData, allow_31_samples: bool) -> u32 {
    let mask = if allow_31_samples { 0xE0 } else { 0xF0 };
    data.iter().filter(|e| e[0] & mask != 0).count() as u32
}

fn validate_pattern_data(file: &mut Reader, threshold: u32, allow_31_samples: bool) -> bool {
    match read_pattern_data(file) {
        Some(d) => count_malformed(&d, allow_31_samples) <= threshold,
        None => false,
    }
}

/// `ReadMODPatternEntry()`
fn read_pattern_entry(data: [u8; 4], m: &mut ModCommand) {
    let period = (((data[0] & 0x0F) as u16) << 8) | data[1] as u16;
    let mut note = NOTE_NONE as usize;
    if period > 0 && period != 0xFFF {
        let table = &ProTrackerPeriodTable;
        note = table.len() + 23 + NOTE_MIN as usize;
        for i in 0..table.len() {
            if period >= table[i] {
                if period != table[i] && i != 0 {
                    let (p1, p2) = (table[i - 1], table[i]);
                    if (p1 as i32 - period as i32) < (period as i32 - p2 as i32) {
                        note = i + 23 + NOTE_MIN as usize;
                        break;
                    }
                }
                note = i + 24 + NOTE_MIN as usize;
                break;
            }
        }
    }
    m.note = note as u8;
    m.instr = (data[2] >> 4) | (data[0] & 0x10);
    m.command = data[2] & 0x0F;
    m.param = data[3];
}

fn read_entry(file: &mut Reader) -> [u8; 4] {
    file.read_bytes(4).map(|b| [b[0], b[1], b[2], b[3]]).unwrap_or([0; 4])
}

fn is_amiga_note(note: u8) -> bool {
    !is_note(note) || (note >= NOTE_MIDDLEC - 12 && note < NOTE_MIDDLEC + 24)
}

#[derive(Default)]
struct MagicResult {
    invalid_byte_threshold: u32,
    pattern_data_offset: usize,
    num_channels: u16,
    is_noise_tracker: bool,
    is_startrekker: bool,
    is_generic_multi_channel: bool,
    set_mod_vblank_timing: bool,
}

/// `CheckMODMagic()`
fn check_magic(magic: &[u8]) -> Option<MagicResult> {
    let mut r = MagicResult { invalid_byte_threshold: INVALID_BYTE_THRESHOLD, pattern_data_offset: 1084, ..Default::default() };
    let is = |s: &[u8; 4]| magic == s;
    let digit = |c: u8| c.is_ascii_digit();
    if is(b"M.K.") || is(b"M!K!") || is(b"PATT") || is(b"NSMS") || is(b"LARD") {
        r.num_channels = 4;
    } else if is(b"M&K!") || is(b"FEST") || is(b"N.T.") {
        r.is_noise_tracker = true;
        r.num_channels = 4;
    } else if is(b"OKTA") || is(b"OCTA") {
        r.num_channels = 8;
    } else if is(b"CD81") || is(b"CD61") {
        r.num_channels = (magic[2] - b'0') as u16;
    } else if is(b"M\0\0\0") || is(b"8\0\0\0") {
        r.invalid_byte_threshold = INVALID_BYTE_FRAGILE_THRESHOLD;
        r.num_channels = if magic[0] == b'8' { 8 } else { 4 };
    } else if &magic[..3] == b"FA0" && (b'4'..=b'8').contains(&magic[3]) {
        r.num_channels = (magic[3] - b'0') as u16;
        r.pattern_data_offset = 1088;
    } else if (&magic[..3] == b"FLT" || &magic[..3] == b"EXO") && (b'4'..=b'9').contains(&magic[3]) {
        r.is_startrekker = true;
        r.set_mod_vblank_timing = true;
        r.num_channels = (magic[3] - b'0') as u16;
    } else if (b'1'..=b'9').contains(&magic[0]) && &magic[1..4] == b"CHN" {
        r.is_generic_multi_channel = true;
        r.num_channels = (magic[0] - b'0') as u16;
    } else if (b'1'..=b'9').contains(&magic[0]) && digit(magic[1]) && (&magic[2..4] == b"CH" || &magic[2..4] == b"CN") {
        r.is_generic_multi_channel = true;
        r.num_channels = ((magic[0] - b'0') * 10 + magic[1] - b'0') as u16;
    } else if &magic[..3] == b"TDZ" && (b'1'..=b'9').contains(&magic[3]) {
        r.num_channels = (magic[3] - b'0') as u16;
    } else {
        return None;
    }
    Some(r)
}

/// `ReadOrderFromArray()` for the 128-entry MOD order list
fn order_from_array(orders: &[u8]) -> Vec<u16> {
    orders.iter().map(|&p| p as u16).collect()
}

impl SoundFile {
    /// `SetupMODPanning()` (without SNDMIX_MAXDEFAULTPAN)
    fn setup_mod_panning(&mut self) {
        if self.get_type() & MOD_TYPE_MOD == 0 {
            return;
        }
        for (n, s) in self.chn_settings.iter_mut().enumerate() {
            s.n_volume = 64;
            s.dw_flags &= !CHN_SURROUND;
            s.n_pan = if (n & 3) == 1 || (n & 3) == 2 { 0xC0 } else { 0x40 };
        }
    }

    /// `GetNumPatterns()`
    #[allow(clippy::too_many_arguments)]
    fn mod_num_patterns(
        &mut self,
        file: &mut Reader,
        num_orders: usize,
        total_sample_len: u32,
        num_channels: &mut u16,
        wow_sample_len: u32,
        validate_hidden: bool,
    ) -> usize {
        let mut num_patterns = 0usize;
        let mut official_patterns = 0usize;
        let mut num_patterns_illegal = 0usize;
        for ord in 0..128 {
            let pat = self.order.orders[ord] as usize;
            if pat < 128 && num_patterns <= pat {
                num_patterns = pat + 1;
                if ord < num_orders {
                    official_patterns = num_patterns;
                }
            }
            if pat >= num_patterns_illegal {
                num_patterns_illegal = pat + 1;
            }
        }
        self.order.orders.resize(num_orders, 0);

        let pattern_start = file.pos();
        let size_without_patterns = total_sample_len as usize + pattern_start;
        let size_with_official = size_without_patterns + official_patterns * *num_channels as usize * 256;
        let file_len = file.len();
        if wow_sample_len != 0 && (wow_sample_len as usize + pattern_start) + num_patterns * 8 * 256 == (file_len & !1) {
            file.seek(pattern_start + num_patterns * 4 * 256);
            if validate_pattern_data(file, 16, true) {
                *num_channels = 8;
            }
            file.seek(pattern_start);
        } else if num_patterns != official_patterns && (validate_hidden || size_with_official == file_len) {
            file.seek(pattern_start + official_patterns * *num_channels as usize * 256);
            if !validate_pattern_data(file, 64, true) {
                num_patterns = official_patterns;
            }
            file.seek(pattern_start);
        }

        if num_patterns_illegal > num_patterns && size_without_patterns + num_patterns_illegal * *num_channels as usize * 256 == file_len {
            num_patterns = num_patterns_illegal;
        } else if num_patterns_illegal >= 0xFF {
            for p in self.order.orders.iter_mut() {
                if *p == 0xFE {
                    *p = ModSequence::IGNORE;
                } else if *p == 0xFF {
                    *p = ModSequence::INVALID;
                }
            }
        }
        num_patterns
    }

    /// `ReadMOD()`
    pub fn read_mod(&mut self, data: &[u8]) -> bool {
        if data.len() < 1084 {
            return false;
        }
        let mut file = Reader::new(data);
        let magic = [data[1080], data[1081], data[1082], data[1083]];
        self.initialize_globals(MOD_TYPE_MOD);
        let Some(mut mr) = check_magic(&magic) else { return false };
        if mr.num_channels < 1 || mr.num_channels as usize > MAX_BASECHANNELS {
            return false;
        }
        self.m_n_channels = mr.num_channels;
        let mut is_noise_tracker = mr.is_noise_tracker;
        let is_startrekker = mr.is_startrekker;
        let mut is_generic_multi_channel = mr.is_generic_multi_channel;
        let is_inconexia = &magic == b"M\0\0\0" || &magic == b"8\0\0\0";
        let mut has_rep_len0 = false;
        let mut has_empty_sample_with_volume = false;
        if mr.set_mod_vblank_timing {
            self.pb_set(kMODVBlankTiming, true);
        }
        let is_flt8 = is_startrekker && self.m_n_channels == 8;
        let is_mdkd = &magic == b"M.K.";
        let is_hmnt = &magic == b"M&K!" || &magic == b"FEST";
        let mut maybe_wow = is_mdkd;

        self.m_song_name = {
            let n = &data[..20];
            let end = n.iter().position(|&b| b == 0).unwrap_or(20);
            n[..end].iter().map(|&b| b as char).collect::<String>().trim_end().to_string()
        };

        file.seek(20);
        let mut total_sample_len: u32 = 0;
        let mut wow_sample_len: u32 = 0;
        self.m_n_samples = 31;
        let mut invalid_bytes = 0u32;
        let is_4chn = self.m_n_channels == 4;
        for smp in 1..=31usize {
            let (h, score) = read_sample_header(&mut file, &mut self.samples[smp], is_4chn);
            invalid_bytes += score;
            total_sample_len = total_sample_len.wrapping_add(self.samples[smp].n_length);
            if is_hmnt {
                let ft = ((h.finetune as i32) << 3) as i8;
                self.samples[smp].n_fine_tune = (-(ft as i32)) as i8;
            } else if self.samples[smp].n_length > 65535 {
                is_noise_tracker = false;
            }
            if h.length != 0 && h.loop_length == 0 {
                has_rep_len0 = true;
            } else if h.length == 0 && h.volume == 64 {
                has_empty_sample_with_volume = true;
            }
            if maybe_wow {
                wow_sample_len = wow_sample_len.wrapping_add(h.length as u32 * 2);
                if h.finetune != 0 || (h.length > 0 && h.volume != 64) {
                    maybe_wow = false;
                }
            }
        }
        if invalid_bytes > mr.invalid_byte_threshold {
            return false;
        }

        let fh = file.read_bytes(130).map(|b| b.to_vec()).unwrap_or_else(|| vec![0; 130]);
        let (num_orders, restart_pos) = (fh[0], fh[1]);
        file.seek(mr.pattern_data_offset);
        if restart_pos > 0 {
            maybe_wow = false;
        }
        if !maybe_wow {
            wow_sample_len = 0;
        }
        self.order.orders = order_from_array(&fh[2..130]);
        let mut real_orders = num_orders as usize;
        if real_orders > 128 {
            real_orders = 128;
        } else if real_orders == 0 {
            real_orders = 128;
            while real_orders > 1 && self.order.orders[real_orders - 1] == 0 {
                real_orders -= 1;
            }
        }

        let mut nch = self.m_n_channels;
        let mut num_patterns = self.mod_num_patterns(&mut file, real_orders, total_sample_len, &mut nch, wow_sample_len, false);
        self.m_n_channels = nch;
        if maybe_wow && self.m_n_channels == 8 {
            is_generic_multi_channel = true;
        }
        if is_flt8 {
            for p in self.order.orders.iter_mut() {
                *p /= 2;
            }
        }

        let real_orders = real_orders - 1;
        self.order.restart_pos = restart_pos as u16;
        if restart_pos as usize > real_orders || (restart_pos == 0x78 && self.m_n_channels == 4) {
            self.order.restart_pos = 0;
        }

        self.m_n_default_speed = 6;
        self.m_n_default_tempo = Tempo::new(125, 0);
        self.m_n_min_period = 14 * 4;
        self.m_n_max_period = 3424 * 4;
        self.m_n_sample_pre_amp = (256 / self.m_n_channels as u32).clamp(32, 128);
        self.m_song_flags = 0;
        self.setup_mod_panning();

        let mut only_amiga_notes = true;
        let mut fix_7bit_panning = false;
        let mut max_panning = 0u8;
        const ENABLE_MOD_PANNING_THRESHOLD: u8 = 0x30;
        if !is_noise_tracker {
            let (mut left_panning, mut extended_panning) = (false, false);
            is_noise_tracker = is_mdkd;
            for _ in 0..num_patterns {
                let mut pattern_breaks = 0u16;
                for _ in 0..256 {
                    let mut m = ModCommand::default();
                    read_pattern_entry(read_entry(&mut file), &mut m);
                    if !is_amiga_note(m.note) {
                        is_noise_tracker = false;
                        only_amiga_notes = false;
                    }
                    if (m.command > 0x06 && m.command < 0x0A)
                        || (m.command == 0x0E && m.param > 0x01)
                        || (m.command == 0x0F && m.param > 0x1F)
                        || (m.command == 0x0D && {
                            pattern_breaks += 1;
                            pattern_breaks > 1
                        })
                    {
                        is_noise_tracker = false;
                    }
                    if m.command == 0x08 {
                        max_panning = max_panning.max(m.param);
                        if m.param < 0x80 {
                            left_panning = true;
                        } else if m.param > 0x8F && m.param != 0xA4 {
                            extended_panning = true;
                        }
                    } else if m.command == 0x0E && m.param & 0xF0 == 0x80 {
                        max_panning = max_panning.max((m.param & 0x0F) << 4);
                    }
                }
            }
            fix_7bit_panning = left_panning && !extended_panning && max_panning >= ENABLE_MOD_PANNING_THRESHOLD;
        }
        file.seek(mr.pattern_data_offset);

        let read_channels = if is_flt8 { 4 } else { self.m_n_channels as usize };
        if is_flt8 {
            num_patterns += 1;
        }
        let (mut has_tempo_commands, mut definitely_cia) = (false, false);
        let mut filter_state = false;
        let mut filter_transitions = 0;
        let nch = self.m_n_channels as usize;

        self.patterns = vec![None; num_patterns];
        for pat in 0..num_patterns {
            let (actual, chn_offset) = if is_flt8 { (pat / 2, if pat % 2 == 0 { 0 } else { 4 }) } else { (pat, 0) };
            if !is_flt8 || pat % 2 == 0 {
                self.patterns[actual] = Some(Pattern::new(64, self.m_n_channels));
            }
            let mut last_instrument = vec![0u8; nch];
            let mut instr_without_note_count = vec![0u8; nch];
            for row in 0..64 {
                let (mut has_speed_on_row, mut has_tempo_on_row) = (false, false);
                for chn in 0..read_channels {
                    let entry = read_entry(&mut file);
                    let pattern = self.patterns[actual].as_mut().unwrap();
                    let m = &mut pattern.data[row * nch + chn_offset + chn];
                    read_pattern_entry(entry, m);
                    if m.command != 0 || m.param != 0 {
                        if is_startrekker && m.command == 0x0E {
                            m.command = CMD_NONE;
                            m.param = 0;
                        } else if is_startrekker && m.command == 0x0F && m.param > 0x1F {
                            m.param = 0x1F;
                        }
                        convert_mod_command(m);
                    }
                    if m.command == CMD_TEMPO {
                        has_tempo_on_row = true;
                        if m.param < 100 {
                            has_tempo_commands = true;
                        }
                    } else if m.command == CMD_SPEED {
                        has_speed_on_row = true;
                    } else if m.command == CMD_PATTERNBREAK && is_noise_tracker {
                        m.param = 0;
                    } else if m.command == CMD_PANNING8 && fix_7bit_panning {
                        if m.param == 0xA4 {
                            m.command = CMD_S3MCMDEX;
                            m.param = 0x91;
                        } else {
                            m.param = (m.param as u32 * 2).min(255) as u8;
                        }
                    } else if m.command == CMD_MODCMDEX && m.param < 0x10 {
                        let new_state = m.param & 0x01 == 0;
                        if new_state != filter_state {
                            filter_state = new_state;
                            filter_transitions += 1;
                        }
                    }
                    let (note, instr) = (m.note, m.instr);
                    if note == NOTE_NONE && instr > 0 && !is_flt8 {
                        if last_instrument[chn] > 0 && last_instrument[chn] != instr {
                            instr_without_note_count[chn] += 1;
                            if instr_without_note_count[chn] >= 4 {
                                self.pb_set(kMODSampleSwap, true);
                            }
                        }
                    } else if note != NOTE_NONE {
                        instr_without_note_count[chn] = 0;
                    }
                    if instr != 0 {
                        last_instrument[chn] = instr;
                    }
                }
                if has_speed_on_row && has_tempo_on_row {
                    definitely_cia = true;
                }
            }
        }

        if only_amiga_notes && !has_rep_len0 && (&magic == b"M.K." || &magic == b"M!K!" || &magic == b"PATT") {
            self.song_set(SONG_AMIGALIMITS, true);
            self.song_set(SONG_PT_MODE, true);
            self.pb_set(kMODSampleSwap, true);
            self.pb_set(kMODOutOfRangeNoteDelay, true);
            self.pb_set(kMODTempoOnSecondTick, true);
            if max_panning < ENABLE_MOD_PANNING_THRESHOLD {
                self.pb_set(kMODIgnorePanning, true);
                if restart_pos != 0x7F {
                    self.pb_set(kMODOneShotLoops, true);
                }
            }
        }
        if only_amiga_notes && !is_generic_multi_channel && filter_transitions < 7 {
            self.song_set(SONG_ISAMIGA, true);
        }
        if is_generic_multi_channel || is_mdkd {
            self.pb_set(kFT2MODTremoloRampWaveform, true);
        }
        if is_inconexia {
            self.pb_set(kMODIgnorePanning, true);
        }

        file.seek(mr.pattern_data_offset + (read_channels * 64 * 4) * num_patterns);
        for smp in 1..=31usize {
            if self.samples[smp].n_length == 0 {
                continue;
            }
            let mut encoding = Encoding::Signed;
            if is_inconexia {
                encoding = Encoding::Delta;
            } else if file.rest().starts_with(b"ADPCM") {
                file.skip(5);
                encoding = Encoding::Adpcm;
            }
            let io = SampleIO::new(8, Channels::Mono, false, encoding);
            let sample = &mut self.samples[smp];
            let next_sample = file.pos() + io.encoded_size(sample.n_length);
            if is_mdkd && only_amiga_notes && !has_empty_sample_with_volume {
                sample.n_length = sample.n_length.max(sample.n_loop_end);
            }
            io.read_sample(sample, &mut file);
            if next_sample <= file.len() {
                file.seek(next_sample);
            }
        }

        // VBlank detection needs the song length: done by `check_mod_vblank()` once the module is set up
        self.mod_vblank_check = is_mdkd && has_tempo_commands && !definitely_cia;
        let _ = &mut mr;
        true
    }

    /// The `GetLength()` part of `ReadMOD()`'s VBlank detection, measured by playing the song without mixing.
    pub fn check_mod_vblank(&mut self) {
        if !self.mod_vblank_check {
            return;
        }
        self.mod_vblank_check = false;
        let song_time = self.song_duration(None);
        if song_time >= 480.0 {
            self.pb_set(kMODVBlankTiming, true);
            let vblank_time = self.song_duration(Some(song_time));
            if vblank_time >= song_time {
                self.pb_set(kMODVBlankTiming, false);
            }
        }
    }

    /// Plays a copy of the module (once, no mixing) and returns the elapsed seconds; stops early once `limit` is reached
    fn song_duration(&self, limit: Option<f64>) -> f64 {
        let mut sim = self.clone();
        sim.trace = false;
        sim.m_n_repeat_count = 0;
        sim.visited_initialize(true);
        sim.init_player();
        let rate = sim.m_mixer_settings.mixing_freq as f64;
        let mut samples = 0u64;
        while sim.read_note() {
            samples += sim.m_ps.m_n_buffer_count as u64;
            sim.m_ps.m_n_buffer_count = 0;
            if let Some(l) = limit {
                if samples as f64 / rate >= l {
                    break;
                }
            }
        }
        samples as f64 / rate
    }

    /// `ReadM15()`: 15-sample (Ultimate) SoundTracker modules
    pub fn read_m15(&mut self, data: &[u8]) -> bool {
        const UST1_00: u8 = 0;
        const UST1_80: u8 = 1;
        const ST2_00_EXTERMINATOR: u8 = 2;
        const ST_III: u8 = 3;
        const ST_IX: u8 = 4;
        const MST1_00: u8 = 5;
        const ST2_00: u8 = 6;

        let mut file = Reader::new(data);
        let Some(hb) = file.read_bytes(20 + 15 * 30 + 130) else { return false };
        let songname = &hb[..20];
        let count_invalid = |s: &[u8]| s.iter().filter(|&&c| c != 0 && (c as i8) < b' ' as i8).count() as u32;
        // ValidateHeader
        {
            let mut invalid = count_invalid(songname);
            if invalid > 5 {
                return false;
            }
            let mut total = 0u32;
            let mut all_volumes = 0u8;
            for smp in 0..15 {
                let h = ModSampleHeader::parse(Some(&hb[20 + smp * 30..50 + smp * 30]));
                invalid += count_invalid(&h.name);
                if invalid > 48 || h.volume > 64 || h.finetune != 0 || h.length > 32768 {
                    return false;
                }
                total += h.length as u32;
                all_volumes |= h.volume;
            }
            if total == 0 || all_volumes == 0 {
                return false;
            }
            let fh = &hb[470..600];
            if fh[0] > 128 || fh[1] > 220 {
                return false;
            }
            let max_pattern = *fh[2..130].iter().max().unwrap();
            if max_pattern > 63 {
                return false;
            }
            if fh[1] == 0 && fh[0] == 0 && max_pattern == 0 {
                return false;
            }
        }
        {
            let pos = file.pos();
            if !validate_pattern_data(&mut file, 512 / 64 * 2, false) {
                return false;
            }
            file.seek(pos);
        }

        self.initialize_globals(MOD_TYPE_MOD);
        self.pb_set(kMODOneShotLoops, false);
        self.pb_set(kMODIgnorePanning, true);
        self.pb_set(kMODSampleSwap, true);
        self.m_n_channels = 4;

        let mut min_version = UST1_00;
        let mut has_disk_names = true;
        let mut total_sample_len = 0u32;
        self.m_n_samples = 15;
        file.seek(20);
        for smp in 1..=15usize {
            let (h, _) = read_sample_header(&mut file, &mut self.samples[smp], true);
            let s = &mut self.samples[smp];
            total_sample_len = total_sample_len.wrapping_add(s.n_length);
            // m_szNames: spacePadded read (NULs become spaces, trailing spaces trimmed), then control chars replaced
            let mut nb = [0u8; 23];
            let mut len = 22;
            for i in 0..22 {
                nb[i] = if h.name[i] == 0 { b' ' } else { h.name[i] };
            }
            while len > 0 && nb[len - 1] == b' ' {
                len -= 1;
            }
            for (i, c) in nb.iter_mut().enumerate() {
                if i >= len {
                    *c = 0;
                } else if (*c as i8) > 0 && *c < b' ' {
                    *c = b' ';
                }
            }
            if nb[0] != 0 && ((&nb[..3] != b"st-" && &nb[..3] != b"ST-") || nb[5] != b':') {
                has_disk_names = false;
            }
            if h.loop_length > 1 {
                s.n_loop_start = h.loop_start as u32;
                s.n_loop_end = h.loop_start as u32 + h.loop_length as u32 * 2;
                s.sanitize_loops();
            }
            if h.length > 4999 || h.loop_start > 9999 {
                min_version = min_version.max(MST1_00);
            }
        }

        let fh = file.read_bytes(130).map(|b| b.to_vec()).unwrap_or_else(|| vec![0; 130]);
        let (num_orders, mut restart_pos) = (fh[0], fh[1]);
        self.order.orders = order_from_array(&fh[2..130]);
        let mut nch = 4u16;
        let num_patterns = self.mod_num_patterns(&mut file, num_orders as usize, total_sample_len, &mut nch, 0, true);
        if restart_pos == 0 && num_orders == 0 && num_patterns <= 1 {
            return false;
        }
        if file.bytes_left() + 65536 < num_patterns * 64 * 4 * 4 + total_sample_len as usize {
            return false;
        }

        if restart_pos == 0 {
            restart_pos = 0x78;
        }
        if songname.starts_with(b"jjk55\0") {
            restart_pos = 0x78;
        }
        self.m_n_default_tempo = Tempo::new(125, 0);
        if restart_pos != 0x78 {
            let t = (709379.0 * 125.0 / 50.0) / ((240 - restart_pos as i32) as f64 * 122.0);
            self.m_n_default_tempo = Tempo((t * Tempo::FRACT_FACT as f64).round().clamp(0.0, u32::MAX as f64) as u32);
            if min_version > UST1_80 {
                min_version = min_version.max(if has_disk_names { ST_IX } else { MST1_00 });
            } else {
                min_version = min_version.max(if has_disk_names { UST1_80 } else { ST2_00_EXTERMINATOR });
            }
        }
        self.m_n_min_period = 113 * 4;
        self.m_n_max_period = 856 * 4;
        self.m_n_sample_pre_amp = 64;
        self.song_set(SONG_PT_MODE, true);
        self.m_song_name = {
            let end = songname.iter().position(|&b| b == 0).unwrap_or(20);
            songname[..end].iter().map(|&b| b as char).collect::<String>().trim_end().to_string()
        };
        self.setup_mod_panning();

        let pat_offset = file.pos();
        let mut illegal_bytes = 0u32;
        let mut total_num_dxx = 0u32;
        for pat in 0..num_patterns {
            let pattern_in_use = self.order.orders.contains(&(pat as u16));
            let mut num_dxx = 0u8;
            let mut empty_cmds = 0u8;
            let pd = read_pattern_data(&mut file).unwrap_or([[0; 4]; 256]);
            if pattern_in_use {
                illegal_bytes += count_malformed(&pd, false);
                if illegal_bytes > 512 {
                    return false;
                }
            }
            for row in 0..64 {
                for chn in 0..4 {
                    let d = pd[row * 4 + chn];
                    let (eff, param) = (d[2] & 0x0F, d[3]);
                    if empty_cmds != 0 && d == [0, 0, 0, 0] {
                        empty_cmds = empty_cmds.wrapping_add(1);
                        if empty_cmds > 32 {
                            min_version = ST2_00;
                        }
                    } else {
                        empty_cmds = 0;
                    }
                    match eff {
                        1 | 2 => {
                            if param > 0x1F && min_version == UST1_80 {
                                min_version = if has_disk_names { UST1_80 } else { UST1_00 };
                            } else if eff == 1 && param > 0 && param < 0x03 {
                                min_version = min_version.max(ST2_00_EXTERMINATOR);
                            } else if eff == 1 && (param == 0x37 || param == 0x47) && min_version <= ST2_00_EXTERMINATOR {
                                min_version = if has_disk_names { UST1_80 } else { UST1_00 };
                            }
                        }
                        0x0B => min_version = ST2_00,
                        0x0C | 0x0D | 0x0E => {
                            min_version = min_version.max(ST2_00_EXTERMINATOR);
                            if eff == 0x0D {
                                empty_cmds = 1;
                                if !(param == 0 && row == 0) {
                                    num_dxx = num_dxx.wrapping_add(1);
                                }
                            }
                        }
                        0x0F => min_version = min_version.max(ST_III),
                        _ => {}
                    }
                }
            }
            if num_dxx > 0 && num_dxx < 3 {
                min_version = ST2_00;
            }
            total_num_dxx += num_dxx as u32;
        }
        if total_num_dxx > num_patterns as u32 + 32 && min_version == ST2_00 {
            min_version = MST1_00;
        }

        file.seek(pat_offset);
        self.patterns = vec![None; num_patterns];
        for pat in 0..num_patterns {
            let pd = read_pattern_data(&mut file).unwrap_or([[0; 4]; 256]);
            let mut pattern = Pattern::new(64, 4);
            let mut auto_slide = [0u8; 4];
            for row in 0..64 {
                for chn in 0..4 {
                    let m = &mut pattern.data[row * 4 + chn];
                    read_pattern_entry(pd[row * 4 + chn], m);
                    if m.param == 0 || m.command == 0x0E {
                        auto_slide[chn] = 0;
                    }
                    if m.command != 0 || m.param != 0 {
                        if auto_slide[chn] != 0 {
                            if auto_slide[chn] & 0xF0 != 0 {
                                m.volcmd = VOLCMD_VOLSLIDEUP;
                                m.vol = auto_slide[chn] >> 4;
                            } else {
                                m.volcmd = VOLCMD_VOLSLIDEDOWN;
                                m.vol = auto_slide[chn] & 0x0F;
                            }
                        }
                        if m.command == 0x0D {
                            if min_version != ST2_00 {
                                m.command = 0x0A;
                            } else {
                                m.param = 0;
                            }
                        } else if m.command == 0x0C {
                            m.param &= 0x7F;
                        } else if m.command == 0x0E && (m.param > 0x01 || min_version < ST_IX) {
                            m.command = 0x0A;
                            auto_slide[chn] = m.param;
                        } else if m.command == 0x0F {
                            m.param &= 0x0F;
                        }
                        if min_version <= UST1_80 {
                            match m.command {
                                0 => m.command = if m.param < 0x03 { CMD_NONE } else { CMD_ARPEGGIO },
                                1 => m.command = CMD_ARPEGGIO,
                                2 => {
                                    if m.param & 0x0F != 0 {
                                        m.command = CMD_PORTAMENTOUP;
                                        m.param &= 0x0F;
                                    } else if m.param >> 4 != 0 {
                                        m.command = CMD_PORTAMENTODOWN;
                                        m.param >>= 4;
                                    }
                                }
                                _ => m.command = CMD_NONE,
                            }
                        } else {
                            convert_mod_command(m);
                        }
                    } else {
                        auto_slide[chn] = 0;
                    }
                }
            }
            self.patterns[pat] = Some(pattern);
        }

        for smp in 1..=15usize {
            let s = &mut self.samples[smp];
            file.skip(s.n_loop_start as usize);
            s.n_length = s.n_length.wrapping_sub(s.n_loop_start);
            s.n_loop_end = s.n_loop_end.wrapping_sub(s.n_loop_start);
            s.n_loop_start = 0;
            SampleIO::new(8, Channels::Mono, true, Encoding::Signed).read_sample(s, &mut file);
        }
        true
    }

    /// `ReadICE()`: SoundTracker 2.6 / Ice Tracker
    pub fn read_ice(&mut self, data: &[u8]) -> bool {
        if data.len() < 1468 {
            return false;
        }
        let magic = &data[1464..1468];
        if magic != b"MTN\0" && magic != b"IT10" {
            return false;
        }
        let mut file = Reader::new(data);
        self.initialize_globals(MOD_TYPE_MOD);
        self.pb_set(kMODOneShotLoops, false);
        self.pb_set(kMODIgnorePanning, true);
        self.pb_set(kMODSampleSwap, true);
        self.m_song_name = {
            let n = &data[..20];
            let end = n.iter().position(|&b| b == 0).unwrap_or(20);
            n[..end].iter().map(|&b| b as char).collect::<String>().trim_end().to_string()
        };
        file.seek(20);
        self.m_n_samples = 31;
        let mut invalid = 0;
        for smp in 1..=31usize {
            invalid += read_sample_header(&mut file, &mut self.samples[smp], true).1;
        }
        if invalid > INVALID_BYTE_THRESHOLD {
            return false;
        }
        let (num_orders, num_tracks) = (file.u8() as usize, file.u8() as usize);
        if num_orders > 128 {
            return false;
        }
        let tracks: Vec<u8> = file.read_bytes(512).map(|b| b.to_vec()).unwrap_or_else(|| vec![0; 512]);
        if tracks.iter().any(|&t| t as usize > num_tracks) {
            return false;
        }

        self.m_n_channels = 4;
        self.m_n_instruments = 0;
        self.m_n_default_speed = 6;
        self.m_n_default_tempo = Tempo::new(125, 0);
        self.m_n_min_period = 14 * 4;
        self.m_n_max_period = 3424 * 4;
        self.m_n_sample_pre_amp = 64;
        self.song_set(SONG_PT_MODE | SONG_IMPORTED, true);
        self.setup_mod_panning();

        self.order.orders = (0..num_orders as u16).collect();
        let mut speed = [0u8; 2];
        let mut speed_pos = 0u8;
        self.patterns = vec![None; num_orders];
        for pat in 0..num_orders {
            let mut pattern = Pattern::new(64, 4);
            for chn in 0..4 {
                file.seek(1468 + tracks[pat * 4 + chn] as usize * 64 * 4);
                for row in 0..64 {
                    let m = &mut pattern.data[row * 4 + chn];
                    read_pattern_entry(read_entry(&mut file), m);
                    if (m.command != 0 || m.param != 0)
                        && !(m.command == 0x0E && m.param >= 0x10)
                        && !(m.command >= 0x05 && m.command <= 0x09)
                    {
                        convert_mod_command(m);
                    } else {
                        m.command = CMD_NONE;
                    }
                }
            }
            for row in 0..64 {
                for chn in 0..4 {
                    let m = &mut pattern.data[row * 4 + chn];
                    if m.command == CMD_SPEED || m.command == CMD_TEMPO {
                        m.command = CMD_SPEED;
                        speed_pos = 0;
                        if m.param & 0xF0 != 0 {
                            if (m.param >> 4) != (m.param & 0x0F) && (m.param & 0x0F) != 0 {
                                speed[0] = m.param >> 4;
                                speed[1] = m.param & 0x0F;
                                speed_pos = 1;
                            }
                            m.param >>= 4;
                        }
                    }
                }
                if speed_pos != 0 {
                    write_speed_effect(&mut pattern.data[row * 4..row * 4 + 4], speed[speed_pos as usize - 1]);
                    speed_pos += 1;
                    if speed_pos == 3 {
                        speed_pos = 1;
                    }
                }
            }
            self.patterns[pat] = Some(pattern);
        }

        file.seek(1468 + num_tracks * 64 * 4);
        for smp in 1..=31usize {
            if self.samples[smp].n_length != 0 {
                SampleIO::new(8, Channels::Mono, false, Encoding::Signed).read_sample(&mut self.samples[smp], &mut file);
            }
        }
        true
    }

    /// `ReadPT36()`: ProTracker 3.6 IFF wrapper around a MOD
    pub fn read_pt36(&mut self, data: &[u8]) -> bool {
        if data.len() < 12 || &data[0..4] != b"FORM" || &data[8..12] != b"MODL" {
            return false;
        }
        let mut file = Reader::new(data);
        file.seek(12);
        let (mut ok, mut info_ok) = (false, false);
        let mut info = [0u8; 64];
        let read_head = |f: &mut Reader| -> Option<(u32, u32)> {
            let b = f.read_bytes(8)?;
            Some((u32::from_be_bytes([b[0], b[1], b[2], b[3]]), u32::from_be_bytes([b[4], b[5], b[6], b[7]])))
        };
        let Some((mut sig, mut size)) = read_head(&mut file) else { return false };
        size = size.wrapping_sub(4);
        loop {
            size = size.wrapping_sub(8);
            let chunk = file.read_chunk(size as usize);
            if chunk.is_empty() {
                break;
            }
            match &sig.to_be_bytes() {
                b"INFO" => {
                    if let Some(b) = chunk.rest().get(..64) {
                        info.copy_from_slice(b);
                        info_ok = true;
                    } else {
                        info_ok = false;
                    }
                }
                b"PTDT" => ok = self.read_mod(chunk.rest()),
                _ => {}
            }
            match read_head(&mut file) {
                Some((s, z)) => {
                    sig = s;
                    size = z;
                }
                None => break,
            }
        }
        if ok && info_ok {
            let flags = be16(&info, 42);
            let vblank = flags & 0x100 == 0;
            self.pb_set(kMODVBlankTiming, vblank);
            // the VBlank flag is taken from the INFO chunk
            self.mod_vblank_check = false;
            let volume = be16(&info, 38);
            if volume != 0 {
                self.m_n_sample_pre_amp = volume.min(64) as u32;
            }
            let tempo = be16(&info, 40);
            if tempo != 0 && !vblank {
                self.m_n_default_tempo = Tempo::new(tempo as u32, 0);
            }
            if info[0] != 0 {
                let end = info[..32].iter().position(|&b| b == 0).unwrap_or(32);
                self.m_song_name = info[..end].iter().map(|&b| b as char).collect();
            }
        }
        self.song_set(SONG_PT_MODE, true);
        self.pb_set(kMODIgnorePanning, true);
        self.pb_set(kMODOneShotLoops, true);
        self.pb_set(kMODSampleSwap, false);
        ok
    }
}

/// `CPattern::WriteEffect(EffectWriter(CMD_SPEED, param).Row(row))` for a 4-channel MOD row
fn write_speed_effect(row: &mut [ModCommand], param: u8) {
    if row.iter().any(|m| m.command == CMD_SPEED) {
        return;
    }
    if let Some(m) = row.iter_mut().find(|m| m.command == CMD_NONE) {
        m.command = CMD_SPEED;
        m.param = param;
        return;
    }
    // retry: move a panning command into the volume column
    if let Some(m) = row.iter_mut().find(|m| m.command == CMD_PANNING8) {
        m.volcmd = VOLCMD_PANNING;
        m.command = CMD_SPEED;
        m.vol = ((m.param as u32 + 2) / 4) as u8;
        m.param = param;
    }
}

/// Probing helpers for `Module::load`
pub fn is_mod(data: &[u8]) -> bool {
    data.len() >= 1084 && check_magic(&data[1080..1084]).is_some()
}
pub fn is_ice(data: &[u8]) -> bool {
    data.len() >= 1468 && (&data[1464..1468] == b"MTN\0" || &data[1464..1468] == b"IT10")
}
pub fn is_pt36(data: &[u8]) -> bool {
    data.len() >= 12 && &data[0..4] == b"FORM" && &data[8..12] == b"MODL"
}
