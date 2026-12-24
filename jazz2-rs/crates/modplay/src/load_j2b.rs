//! load_j2b.cpp: RIFF AM / RIFF AMFF (Galaxy Sound System) modules and their zlib-compressed J2B wrapper.

use crate::sndfile::*;
use crate::types::*;

/// A bounded little-endian reader (the parts of `FileReader` the loaders use)
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0 }
    }
    pub fn len(&self) -> usize {
        self.data.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn pos(&self) -> usize {
        self.pos
    }
    pub fn bytes_left(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }
    pub fn can_read(&self, n: usize) -> bool {
        self.bytes_left() >= n
    }
    pub fn seek(&mut self, pos: usize) {
        self.pos = pos.min(self.data.len());
    }
    pub fn skip(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n).min(self.data.len());
    }
    /// `ReadStruct`-like: exactly `n` bytes or nothing
    pub fn read_bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        if !self.can_read(n) {
            return None;
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }
    /// `ReadChunk(n)`: a sub-reader of up to `n` bytes
    pub fn read_chunk(&mut self, n: usize) -> Reader<'a> {
        let n = n.min(self.bytes_left());
        let r = Reader::new(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        r
    }
    pub fn u8(&mut self) -> u8 {
        self.read_bytes(1).map(|b| b[0]).unwrap_or(0)
    }
    pub fn u16(&mut self) -> u16 {
        self.read_bytes(2).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0)
    }
    pub fn u32(&mut self) -> u32 {
        self.read_bytes(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0)
    }
    pub fn rest(&self) -> &'a [u8] {
        &self.data[self.pos.min(self.data.len())..]
    }
}

/// Little-endian field access into a fixed-size header
pub(crate) struct Fields<'a>(pub &'a [u8]);
impl Fields<'_> {
    pub(crate) fn u8(&self, o: usize) -> u8 {
        self.0[o]
    }
    pub(crate) fn u16(&self, o: usize) -> u16 {
        u16::from_le_bytes([self.0[o], self.0[o + 1]])
    }
    pub(crate) fn i16(&self, o: usize) -> i16 {
        i16::from_le_bytes([self.0[o], self.0[o + 1]])
    }
    pub(crate) fn u32(&self, o: usize) -> u32 {
        u32::from_le_bytes([self.0[o], self.0[o + 1], self.0[o + 2], self.0[o + 3]])
    }
    pub(crate) fn string(&self, o: usize, n: usize) -> String {
        let s = &self.0[o..o + n];
        let end = s.iter().position(|&b| b == 0).unwrap_or(n);
        s[..end].iter().map(|&b| b as char).collect::<String>().trim_end().to_string()
    }
}

const fn magic(s: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*s)
}
const ID_RIFF: u32 = magic(b"RIFF");
const ID_AMFF: u32 = magic(b"AMFF");
const ID_AM: u32 = magic(b"AM  ");
const ID_MAIN: u32 = magic(b"MAIN");
const ID_INIT: u32 = magic(b"INIT");
const ID_ORDR: u32 = magic(b"ORDR");
const ID_PATT: u32 = magic(b"PATT");
const ID_INST: u32 = magic(b"INST");
const ID_SAMP: u32 = magic(b"SAMP");
const ID_AI: u32 = magic(b"AI  ");
const ID_AS: u32 = magic(b"AS  ");

/// `ChunkReader::ReadChunks<AMFFRiffChunk>(alignment)`
fn read_chunks<'a>(r: &mut Reader<'a>, alignment: usize) -> Vec<(u32, Reader<'a>)> {
    let mut out = Vec::new();
    while r.can_read(8) {
        let id = r.u32();
        let len = r.u32() as usize;
        let chunk = r.read_chunk(len);
        out.push((id, chunk));
        if alignment > 1 && len % alignment != 0 {
            r.skip(alignment - len % alignment);
        }
    }
    out
}

const J2B_AUTO_VIBRATO_TRANS: [u8; 5] = [VIB_SINE, VIB_SQUARE, VIB_RAMP_UP, VIB_RAMP_DOWN, VIB_RANDOM];

const ENV_FLAG_ENABLED: u16 = 0x01;
const ENV_FLAG_SUSTAIN: u16 = 0x02;
const ENV_FLAG_LOOP: u16 = 0x04;

fn finish_envelope(env: &mut InstrumentEnvelope, flags: u16) {
    let size = env.nodes.len() as u8;
    env.set(ENV_ENABLED, flags & ENV_FLAG_ENABLED != 0);
    env.set(ENV_SUSTAIN, flags & ENV_FLAG_SUSTAIN != 0 && env.n_sustain_start <= size);
    env.set(ENV_LOOP, flags & ENV_FLAG_LOOP != 0 && env.n_loop_start <= env.n_loop_end && env.n_loop_start <= size);
}

fn fix_env_tick(env: &mut InstrumentEnvelope, i: usize, raw_tick: u16) {
    let mut t = raw_tick >> 4;
    if i == 0 {
        t = 0;
    } else if t < env.nodes[i - 1].tick {
        t = env.nodes[i - 1].tick + 1;
    }
    env.nodes[i].tick = t;
}

/// `AMFFEnvelope::ConvertEnvelope()`; `points` = 10 × (u16 tick, u8 value)
fn convert_amff_envelope(flags: u8, num_points: u8, sustain: u8, loop_start: u8, loop_end: u8, points: &[u8]) -> InstrumentEnvelope {
    let mut env = InstrumentEnvelope::new();
    let n = num_points.min(10) as usize;
    env.nodes = vec![EnvelopeNode::default(); n];
    env.n_sustain_start = sustain;
    env.n_sustain_end = sustain;
    env.n_loop_start = loop_start;
    env.n_loop_end = loop_end;
    let f = Fields(points);
    for i in 0..n {
        fix_env_tick(&mut env, i, f.u16(i * 3));
        env.nodes[i].value = f.u8(i * 3 + 2).min(64);
    }
    finish_envelope(&mut env, flags as u16);
    env
}

/// `AMEnvelope::ConvertToMPT()`; `h` = the 48-byte AMEnvelope
fn convert_am_envelope(h: &[u8], ty: EnvelopeType) -> Option<(InstrumentEnvelope, u16)> {
    let f = Fields(h);
    let flags = f.u16(0);
    let num_points = f.u8(2);
    let fadeout = f.u16(46);
    if num_points == 0xFF || num_points == 0 {
        return Some((InstrumentEnvelope::new(), fadeout));
    }
    let mut env = InstrumentEnvelope::new();
    let n = (num_points as usize + 1).min(10);
    env.nodes = vec![EnvelopeNode::default(); n];
    env.n_sustain_start = f.u8(3);
    env.n_sustain_end = f.u8(3);
    env.n_loop_start = f.u8(4);
    env.n_loop_end = f.u8(5);
    let (scale, offset): (i32, i32) = match ty {
        EnvelopeType::Volume => (32767 / ENVELOPE_MAX, 0),
        EnvelopeType::Pitch => (8192 / ENVELOPE_MAX, 4096),
        EnvelopeType::Panning => (65536 / ENVELOPE_MAX, 32768),
    };
    for i in 0..n {
        fix_env_tick(&mut env, i, f.u16(6 + i * 4));
        let mut val = f.i16(8 + i * 4) as i32 + offset;
        val = (val + scale / 2) / scale;
        env.nodes[i].value = val.clamp(ENVELOPE_MIN, ENVELOPE_MAX) as u8;
    }
    finish_envelope(&mut env, flags);
    Some((env, fadeout))
}

/// Sample header data common to both formats
struct SmpInfo {
    pan: u16,
    volume: u16,
    flags: u16,
    length: u32,
    loop_start: u32,
    loop_end: u32,
    rate: u32,
}

/// `AM(FF)SampleHeader::ConvertToMPT()`
fn convert_sample(smp: &mut ModSample, s: &SmpInfo, vib_type: u8, vib_sweep: u16, vib_depth: u16, vib_rate: u16) {
    smp.initialize(MOD_TYPE_J2B);
    smp.n_pan = s.pan;
    smp.n_volume = s.volume;
    smp.n_global_vol = 64;
    smp.n_length = s.length;
    smp.n_loop_start = s.loop_start;
    smp.n_loop_end = s.loop_end;
    smp.n_c5_speed = s.rate;
    if (vib_type as usize) < J2B_AUTO_VIBRATO_TRANS.len() {
        smp.n_vib_type = J2B_AUTO_VIBRATO_TRANS[vib_type as usize];
    }
    smp.n_vib_sweep = vib_sweep as u8;
    smp.n_vib_rate = (vib_rate / 16) as u8;
    smp.n_vib_depth = (vib_depth / 4) as u8;
    if (smp.n_vib_rate | smp.n_vib_depth) != 0 {
        smp.n_vib_sweep = 255 - smp.n_vib_sweep;
    }
    if s.flags & 0x04 != 0 {
        smp.u_flags |= CHN_16BIT;
    }
    if s.flags & 0x08 != 0 {
        smp.u_flags |= CHN_LOOP;
    }
    if s.flags & 0x10 != 0 {
        smp.u_flags |= CHN_PINGPONGLOOP;
    }
    if s.flags & 0x20 != 0 {
        smp.u_flags |= CHN_PANNING;
    }
}

/// `SampleIO(8/16 bit, mono, little endian, signed PCM).ReadSample()`
pub fn read_sample_pcm(smp: &mut ModSample, r: &mut Reader) {
    if smp.n_length == 0 || !smp.allocate() {
        smp.n_length = 0;
        return;
    }
    let bytes = smp.sample_size_in_bytes() as usize;
    let avail = r.bytes_left().min(bytes);
    let src = r.read_bytes(avail).unwrap_or(&[]);
    let base = smp.base;
    smp.data[base..base + avail].copy_from_slice(src);
}

impl SoundFile {
    /// `ConvertAMPattern()`
    fn convert_am_pattern(&mut self, mut chunk: Reader, pat: u16, is_am: bool) -> bool {
        const AM_EFF_TRANS: [u8; 26] = [
            CMD_ARPEGGIO, CMD_PORTAMENTOUP, CMD_PORTAMENTODOWN, CMD_TONEPORTAMENTO, CMD_VIBRATO, CMD_TONEPORTAVOL,
            CMD_VIBRATOVOL, CMD_TREMOLO, CMD_PANNING8, CMD_OFFSET, CMD_VOLUMESLIDE, CMD_POSITIONJUMP, CMD_VOLUME,
            CMD_PATTERNBREAK, CMD_MODCMDEX, CMD_TEMPO, CMD_GLOBALVOLUME, CMD_GLOBALVOLSLIDE, CMD_KEYOFF,
            CMD_SETENVPOSITION, CMD_CHANNELVOLUME, CMD_CHANNELVOLSLIDE, CMD_PANNINGSLIDE, CMD_RETRIG, CMD_TREMOR,
            CMD_XFINEPORTAUPDOWN,
        ];
        if chunk.bytes_left() == 0 {
            return false;
        }
        let num_rows = (chunk.u8() as u32 + 1).clamp(1, MAX_PATTERN_ROWS);
        let channels = self.m_n_channels;
        if channels == 0 {
            return false;
        }
        if self.patterns.len() <= pat as usize {
            self.patterns.resize(pat as usize + 1, None);
        }
        if self.patterns[pat as usize].is_some() {
            return false;
        }
        let mut p = Pattern::new(num_rows, channels);
        let mut row = 0u32;
        while row < num_rows && chunk.can_read(1) {
            let flags = chunk.u8();
            if flags == 0 {
                row += 1;
                continue;
            }
            let ch = ((flags & 0x1F) as u16).min(channels - 1);
            let m = &mut p.data[row as usize * channels as usize + ch as usize];
            if flags & 0xE0 != 0 {
                if flags & 0x80 != 0 {
                    m.param = chunk.u8();
                    let command = chunk.u8();
                    m.command = if (command as usize) < AM_EFF_TRANS.len() { AM_EFF_TRANS[command as usize] } else { CMD_NONE };
                    match m.command {
                        CMD_ARPEGGIO => {
                            if m.param == 0 {
                                m.command = CMD_NONE;
                            }
                        }
                        CMD_VOLUME => {
                            if m.volcmd == VOLCMD_NONE {
                                m.volcmd = VOLCMD_VOLUME;
                                m.vol = m.param.min(64);
                                m.command = CMD_NONE;
                                m.param = 0;
                            }
                        }
                        CMD_TONEPORTAVOL | CMD_VIBRATOVOL | CMD_VOLUMESLIDE | CMD_GLOBALVOLSLIDE | CMD_PANNINGSLIDE => {
                            if m.param & 0xF0 != 0 {
                                m.param &= 0xF0;
                            }
                        }
                        CMD_PANNING8 => {
                            if m.param <= 0x80 {
                                m.param = (m.param as u32 * 2).min(255) as u8;
                            } else if m.param == 0xA4 {
                                m.command = CMD_S3MCMDEX;
                                m.param = 0x91;
                            }
                        }
                        CMD_PATTERNBREAK => {
                            m.param = ((m.param >> 4).wrapping_mul(10)).wrapping_add(m.param & 0x0F);
                        }
                        CMD_MODCMDEX => m.extended_mod_to_s3m_effect(),
                        CMD_TEMPO => {
                            if m.param <= 0x1F {
                                m.command = CMD_SPEED;
                            }
                        }
                        CMD_XFINEPORTAUPDOWN => {
                            match m.param & 0xF0 {
                                0x10 => m.command = CMD_PORTAMENTOUP,
                                0x20 => m.command = CMD_PORTAMENTODOWN,
                                _ => {}
                            }
                            m.param = (m.param & 0x0F) | 0xE0;
                        }
                        _ => {}
                    }
                }
                if flags & 0x40 != 0 {
                    m.instr = chunk.u8();
                    m.note = chunk.u8();
                    if m.note == 0x80 {
                        m.note = NOTE_KEYOFF;
                    } else if m.note > 0x80 {
                        m.note = NOTE_FADE;
                    }
                }
                if flags & 0x20 != 0 {
                    m.volcmd = VOLCMD_VOLUME;
                    m.vol = chunk.u8();
                    if is_am {
                        m.vol = (m.vol as u32 * 64 / 127) as u8;
                    }
                }
            }
        }
        self.patterns[pat as usize] = Some(p);
        true
    }

    /// `ReadAM()`
    pub fn read_am(&mut self, data: &[u8]) -> bool {
        let mut file = Reader::new(data);
        if file.u32() != ID_RIFF {
            return false;
        }
        if (file.u32() as usize) < 8 + 73 {
            return false;
        }
        let format = file.u32();
        let is_am = match format {
            ID_AMFF => false,
            ID_AM => true,
            _ => return false,
        };
        let chunks = read_chunks(&mut file, if is_am { 2 } else { 1 });
        let get = |id: u32| chunks.iter().find(|c| c.0 == id).map(|c| c.1);
        let all = |id: u32| chunks.iter().filter(move |c| c.0 == id).map(|c| c.1);

        let Some(mut chunk_main) = get(if is_am { ID_INIT } else { ID_MAIN }) else { return false };
        let Some(main) = chunk_main.read_bytes(73) else { return false };
        let main = Fields(main);
        let channels = main.u8(65);
        if channels < 1 || !chunk_main.can_read(channels as usize) {
            return false;
        }

        self.initialize_globals(MOD_TYPE_J2B);
        self.m_song_flags = SONG_ITOLDEFFECTS | SONG_ITCOMPATGXX;
        self.song_set(SONG_LINEARSLIDES, main.u8(64) & 0x01 == 0);
        self.m_n_channels = (channels as u16).min(MAX_BASECHANNELS as u16);
        self.m_n_default_speed = main.u8(66) as u32;
        self.m_n_default_tempo = Tempo::new(main.u8(67) as u32, 0);
        self.m_n_default_global_volume = main.u8(72) as u32 * 2;
        self.m_song_name = main.string(0, 64);

        for n in 0..self.m_n_channels as usize {
            self.chn_settings[n] = ModChannelSettings::default();
            let pan = chunk_main.u8();
            if is_am {
                if pan > 128 {
                    self.chn_settings[n].dw_flags = CHN_MUTE;
                } else {
                    self.chn_settings[n].n_pan = pan as u16 * 2;
                }
            } else if pan >= 128 {
                self.chn_settings[n].dw_flags = CHN_MUTE;
            } else {
                self.chn_settings[n].n_pan = (pan as u16 * 4).min(256);
            }
        }

        if let Some(mut chunk) = get(ID_ORDR) {
            let num_orders = chunk.u8() as usize + 1;
            self.order.orders.clear();
            for _ in 0..num_orders {
                if !chunk.can_read(1) {
                    break;
                }
                let p = chunk.u8();
                self.order.orders.push(match p {
                    0xFF => ModSequence::INVALID,
                    0xFE => ModSequence::IGNORE,
                    p => p as u16,
                });
            }
        }

        let mut max_pattern = 0u16;
        for mut chunk in all(ID_PATT) {
            let pat = chunk.u8() as u16;
            let size = chunk.u32() as usize;
            let pc = chunk.read_chunk(size);
            self.convert_am_pattern(pc, pat, is_am);
            max_pattern = max_pattern.max(pat);
        }
        for pat in 0..max_pattern {
            if self.patterns.len() <= pat as usize {
                self.patterns.resize(pat as usize + 1, None);
            }
            if self.patterns[pat as usize].is_none() {
                self.patterns[pat as usize] = Some(Pattern::new(64, self.m_n_channels));
            }
        }

        if !is_am {
            for mut chunk in all(ID_INST) {
                let Some(h) = chunk.read_bytes(225) else { continue };
                let h = Fields(h);
                let instr = h.u8(1) as u16 + 1;
                if instr as usize >= MAX_INSTRUMENTS {
                    continue;
                }
                if !self.allocate_instrument(instr, 0) {
                    continue;
                }
                let base_sample = self.m_n_samples;
                let num_samples = h.u8(30);
                let (vib_type, vib_sweep, vib_depth, vib_rate) = (h.u8(151), h.u16(152), h.u16(154), h.u16(156));
                {
                    let ins = self.instruments[instr as usize].as_mut().unwrap();
                    ins.name = h.string(2, 28);
                    for i in 0..120 {
                        ins.keyboard[i] = h.u8(31 + i) as u16 + base_sample + 1;
                    }
                    ins.n_fade_out = (h.u16(223) as u32) << 5;
                    let e = 158;
                    let (ef, en, es, els, ele) = (h.u8(e), h.u8(e + 1), h.u8(e + 2), h.u8(e + 3), h.u8(e + 4));
                    ins.vol_env = convert_amff_envelope(ef & 0x0F, en & 0x0F, es & 0x0F, els & 0x0F, ele & 0x0F, &h.0[e + 5..e + 35]);
                    ins.pan_env = convert_amff_envelope(ef >> 4, en >> 4, es >> 4, els >> 4, ele >> 4, &h.0[e + 35..e + 65]);
                }
                for _ in 0..num_samples {
                    if !self.can_add_more_samples(1) {
                        continue;
                    }
                    let Some(sh) = chunk.read_bytes(64) else { continue };
                    let sh = Fields(sh);
                    self.m_n_samples += 1;
                    let smp = self.m_n_samples as usize;
                    if sh.u32(0) != ID_SAMP {
                        continue;
                    }
                    let info = SmpInfo {
                        pan: sh.u8(36) as u16 * 4,
                        volume: sh.u8(37) as u16 * 4,
                        flags: sh.u16(38),
                        length: sh.u32(40),
                        loop_start: sh.u32(44),
                        loop_end: sh.u32(48),
                        rate: sh.u32(52),
                    };
                    let s = &mut self.samples[smp];
                    convert_sample(s, &info, vib_type, vib_sweep, vib_depth, vib_rate);
                    s.name = sh.string(8, 28);
                    read_sample_pcm(s, &mut chunk);
                }
            }
        } else {
            for mut chunk in all(ID_RIFF) {
                if chunk.u32() != ID_AI {
                    continue;
                }
                let inst_id = chunk.u32();
                let _inst_len = chunk.u32();
                if !chunk.can_read(0) || inst_id != ID_INST {
                    continue;
                }
                let Some(h) = chunk.read_bytes(326) else { continue };
                let h = Fields(h);
                let instr = h.u8(5) as u16 + 1;
                if instr as usize >= MAX_INSTRUMENTS {
                    continue;
                }
                if !self.allocate_instrument(instr, 0) {
                    continue;
                }
                let base_sample = self.m_n_samples;
                let (vib_type, vib_sweep, vib_depth, vib_rate) = (h.u8(166), h.u16(167), h.u16(169), h.u16(171));
                let mut num_samples = h.u16(324);
                {
                    let ins = self.instruments[instr as usize].as_mut().unwrap();
                    ins.name = h.string(6, 32);
                    for i in 0..128 {
                        ins.keyboard[i] = h.u8(38 + i) as u16 + base_sample + 1;
                    }
                    let vol = 180;
                    let (env, fadeout) = convert_am_envelope(&h.0[vol..vol + 48], EnvelopeType::Volume).unwrap();
                    ins.n_fade_out = (fadeout as u32) << 5;
                    if !env.nodes.is_empty() {
                        ins.vol_env = env;
                    }
                    let (env, _) = convert_am_envelope(&h.0[vol + 48..vol + 96], EnvelopeType::Pitch).unwrap();
                    if !env.nodes.is_empty() {
                        ins.pitch_env = env;
                    }
                    let (env, _) = convert_am_envelope(&h.0[vol + 96..vol + 144], EnvelopeType::Panning).unwrap();
                    if !env.nodes.is_empty() {
                        ins.pan_env = env;
                    }
                    if num_samples == 0 {
                        ins.keyboard = [0; 128];
                    }
                }
                let sample_chunks = read_chunks(&mut chunk, 2);
                for (id, mut sc) in sample_chunks {
                    if id != ID_RIFF {
                        continue;
                    }
                    if sc.u32() != ID_AS || !self.can_add_more_samples(1) {
                        continue;
                    }
                    if num_samples == 0 {
                        break;
                    }
                    num_samples -= 1;
                    self.m_n_samples += 1;
                    let smp = self.m_n_samples as usize;
                    if !sc.can_read(8) {
                        break;
                    }
                    let sid = sc.u32();
                    let slen = sc.u32() as usize;
                    if sid != ID_SAMP {
                        break;
                    }
                    let mut sf = sc.read_chunk(slen);
                    let Some(sh) = sf.read_bytes(60) else { break };
                    let sh = Fields(sh);
                    let info = SmpInfo {
                        pan: (sh.u16(36).min(32767) as u32 * 256 / 32767) as u16,
                        volume: (sh.u16(38).min(32767) as u32 * 256 / 32767) as u16,
                        flags: sh.u16(40),
                        length: sh.u32(44),
                        loop_start: sh.u32(48),
                        loop_end: sh.u32(52),
                        rate: sh.u32(56),
                    };
                    let head_size = sh.u32(0) as usize;
                    let s = &mut self.samples[smp];
                    convert_sample(s, &info, vib_type, vib_sweep, vib_depth, vib_rate);
                    s.name = sh.string(4, 32);
                    sf.seek(head_size.saturating_add(4));
                    read_sample_pcm(s, &mut sf);
                }
            }
        }
        true
    }

    /// `ReadJ2B()`
    pub fn read_j2b(&mut self, data: &[u8]) -> bool {
        if data.len() < 24 {
            return false;
        }
        let h = Fields(&data[..24]);
        if &data[0..4] != b"MUSE" || (h.u32(4) != 0xAFBE_ADDE && h.u32(4) != 0xBEBA_ADDE) {
            return false;
        }
        let (file_length, crc, packed, unpacked) = (h.u32(8), h.u32(12), h.u32(16), h.u32(20));
        if packed == 0 || file_length != packed.wrapping_add(24) {
            return false;
        }
        if file_length as usize != data.len() || packed as usize != data.len() - 24 {
            return false;
        }
        let packed_data = &data[24..];
        if crc32(packed_data) != crc {
            return false;
        }
        let Ok(am) = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(packed_data, unpacked as usize) else {
            return false;
        };
        if am.len() != unpacked as usize {
            return false;
        }
        self.read_am(&am)
    }
}

/// zlib's `crc32()`
pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    let mut crc = !0u32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}
