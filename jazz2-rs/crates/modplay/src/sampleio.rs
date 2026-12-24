//! SampleIO.cpp / ModSampleCopy.h / ITCompression.cpp: decoding sample data into a `ModSample` (the
//! encodings the IT, S3M, XM and MOD loaders use).

use crate::load_j2b::Reader;
use crate::types::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Channels {
    Mono,
    StereoInterleaved,
    StereoSplit,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Encoding {
    Signed,
    Unsigned,
    Delta,
    /// PTM 8-bit delta values forming a 16-bit sample
    Ptm8Dto16,
    /// ModPlug 4-bit ADPCM (8-bit mono only)
    Adpcm,
    It214,
    It215,
}

#[derive(Clone, Copy, Debug)]
pub struct SampleIO {
    pub bits: u8,
    pub channels: Channels,
    pub big_endian: bool,
    pub encoding: Encoding,
}

impl SampleIO {
    pub fn new(bits: u8, channels: Channels, big_endian: bool, encoding: Encoding) -> Self {
        SampleIO { bits, channels, big_endian, encoding }
    }
    fn num_channels(&self) -> usize {
        if self.channels == Channels::Mono {
            1
        } else {
            2
        }
    }
    /// `GetEncodedBitsPerSample()`
    fn encoded_bits(&self) -> usize {
        match self.encoding {
            Encoding::It214 | Encoding::It215 => 0,
            Encoding::Ptm8Dto16 => 16,
            Encoding::Adpcm => 4,
            _ => self.bits as usize,
        }
    }
    fn header_size(&self) -> usize {
        if self.encoding == Encoding::Adpcm {
            16
        } else {
            0
        }
    }
    pub fn is_variable_length(&self) -> bool {
        self.encoded_bits() == 0
    }
    /// `CalculateEncodedSize()`
    pub fn encoded_size(&self, length: u32) -> usize {
        let bps = self.encoded_bits();
        if bps == 0 {
            return 0;
        }
        let length = length as usize;
        if bps % 8 != 0 {
            return self.header_size() + (length + 1) / 2 * self.num_channels();
        }
        self.header_size() + length * (bps / 8) * self.num_channels()
    }

    /// `ReadSample()`: decodes into `smp` (allocating it) and advances `file` past the consumed data.
    /// Returns the number of bytes read.
    pub fn read_sample(&self, smp: &mut ModSample, file: &mut Reader) -> usize {
        smp.n_length = smp.n_length.min(MAX_SAMPLE_LENGTH);
        let file_pos = file.pos();
        let source: &[u8];
        let file_size: usize;
        if self.is_variable_length() {
            source = &[];
            file_size = file.bytes_left();
        } else {
            let n = self.encoded_size(smp.n_length).min(file.bytes_left());
            source = &file.rest()[..n];
            file_size = n;
        }
        if !self.is_variable_length() && smp.n_length > 0x40000 {
            let mut max_len = file_size - self.header_size().min(file_size);
            let bps = self.encoded_bits();
            if bps % 8 != 0 {
                max_len = max_len.saturating_mul(2);
            } else {
                let ebps = self.num_channels() * bps / 8;
                max_len = max_len.saturating_add(ebps - 1) / ebps;
            }
            smp.n_length = smp.n_length.min(max_len.min(u32::MAX as usize) as u32);
        } else if self.is_variable_length() {
            let per_byte = 8 / self.num_channels();
            let max_len = file_size.saturating_mul(per_byte);
            smp.n_length = smp.n_length.min(max_len.min(u32::MAX as usize) as u32);
        }
        if smp.n_length < 1 {
            return 0;
        }
        set_flag(&mut smp.u_flags, CHN_16BIT, self.bits >= 16);
        set_flag(&mut smp.u_flags, CHN_STEREO, self.channels != Channels::Mono);
        if !smp.allocate() {
            smp.n_length = 0;
            return 0;
        }

        let bytes_read = match self.encoding {
            // combinations ReadSample() has no decoder for: the sample stays silent
            Encoding::Adpcm | Encoding::Ptm8Dto16 if self.channels != Channels::Mono => 0,
            Encoding::Adpcm if self.bits != 8 || self.big_endian => 0,
            Encoding::Ptm8Dto16 if self.bits != 16 => 0,
            Encoding::Adpcm => {
                if file.can_read(16) {
                    let table: Vec<i8> = source[..16].iter().map(|&b| b as i8).collect();
                    file.skip(16);
                    let read_len = ((smp.n_length as usize + 1) / 2).min(file.bytes_left());
                    let mut delta: i8 = 0;
                    let mut out = Vec::with_capacity(read_len * 2);
                    for &b in &source[16..16 + read_len] {
                        delta = delta.wrapping_add(table[(b & 0x0F) as usize]);
                        out.push(delta);
                        delta = delta.wrapping_add(table[(b >> 4) as usize]);
                        out.push(delta);
                    }
                    // the C++ writes whole bytes even past nLength (into the lookahead area)
                    for (i, v) in out.into_iter().enumerate() {
                        put8(smp, i, v);
                    }
                    16 + read_len
                } else {
                    0
                }
            }
            Encoding::It214 | Encoding::It215 => {
                it_decompress(file, smp, self.encoding == Encoding::It215);
                file.pos() - file_pos
            }
            _ => self.copy_pcm(smp, source),
        };
        file.seek(file_pos + bytes_read);
        bytes_read
    }

    fn copy_pcm(&self, smp: &mut ModSample, src: &[u8]) -> usize {
        let b16 = self.bits >= 16;
        let in_inc = if self.encoding == Encoding::Ptm8Dto16 { 2 } else { self.bits as usize / 8 };
        let len = smp.n_length as usize;
        let mut dec = Decoder { enc: self.encoding, b16, big: self.big_endian, delta: 0 };
        match self.channels {
            Channels::Mono => {
                let n = (src.len() / in_inc).min(len);
                for i in 0..n {
                    let v = dec.decode(&src[i * in_inc..]);
                    put(smp, b16, i, v);
                }
                n * in_inc
            }
            Channels::StereoInterleaved => {
                let n = (src.len() / (2 * in_inc)).min(len);
                let mut dec_r = dec;
                for i in 0..n {
                    let l = dec.decode(&src[2 * i * in_inc..]);
                    let r = dec_r.decode(&src[(2 * i + 1) * in_inc..]);
                    put(smp, b16, 2 * i, l);
                    put(smp, b16, 2 * i + 1, r);
                }
                n * 2 * in_inc
            }
            Channels::StereoSplit => {
                let size_l = (len * in_inc).min(src.len());
                let size_r = (len * in_inc).min(src.len() - size_l);
                let (nl, nr) = (size_l / in_inc, size_r / in_inc);
                let mut dec_r = dec;
                for i in 0..nl {
                    let v = dec.decode(&src[i * in_inc..]);
                    put(smp, b16, 2 * i, v);
                }
                for i in 0..nr {
                    let v = dec_r.decode(&src[(len + i) * in_inc..]);
                    put(smp, b16, 2 * i + 1, v);
                }
                (nl + nr) * in_inc
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Decoder {
    enc: Encoding,
    b16: bool,
    big: bool,
    delta: u16,
}

impl Decoder {
    #[inline]
    fn decode(&mut self, b: &[u8]) -> i32 {
        if self.enc == Encoding::Ptm8Dto16 {
            self.delta = self.delta.wrapping_add(b[0] as u16);
            let mut result = self.delta & 0xFF;
            self.delta = self.delta.wrapping_add(b[1] as u16);
            result |= self.delta << 8;
            return result as i16 as i32;
        }
        if !self.b16 {
            return match self.enc {
                Encoding::Unsigned => b[0] as i32 - 128,
                Encoding::Delta => {
                    self.delta = (self.delta as u8).wrapping_add(b[0]) as u16;
                    self.delta as u8 as i8 as i32
                }
                _ => b[0] as i8 as i32,
            };
        }
        let raw = if self.big { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) };
        match self.enc {
            Encoding::Unsigned => raw.wrapping_sub(0x8000) as i16 as i32,
            Encoding::Delta => {
                self.delta = self.delta.wrapping_add(raw);
                self.delta as i16 as i32
            }
            _ => raw as i16 as i32,
        }
    }
}

fn set_flag(flags: &mut u32, f: u32, on: bool) {
    if on {
        *flags |= f;
    } else {
        *flags &= !f;
    }
}

#[inline]
fn put(smp: &mut ModSample, b16: bool, elem: usize, v: i32) {
    if b16 {
        let at = smp.base + elem * 2;
        smp.data[at..at + 2].copy_from_slice(&(v as i16).to_le_bytes());
    } else {
        put8(smp, elem, v as i8);
    }
}

#[inline]
fn put8(smp: &mut ModSample, elem: usize, v: i8) {
    let at = smp.base + elem;
    if at < smp.data.len() {
        smp.data[at] = v as u8;
    }
}

/// `BitReader`: LSB-first bit reads; `None` at the end of the data (the C++ `eof` exception)
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    bits: i32,
}

impl BitReader<'_> {
    fn read(&mut self, n: i32) -> Option<u32> {
        while self.bits < n {
            let b = *self.data.get(self.pos)?;
            self.pos += 1;
            self.buf |= (b as u32) << self.bits;
            self.bits += 8;
        }
        let v = self.buf & ((1u32 << n) - 1);
        self.buf >>= n;
        self.bits -= n;
        Some(v)
    }
}

struct ItParams {
    fetch_a: i32,
    lower_b: i32,
    upper_b: i32,
    def_width: i32,
    b16: bool,
}
const IT8: ItParams = ItParams { fetch_a: 3, lower_b: -4, upper_b: 3, def_width: 9, b16: false };
const IT16: ItParams = ItParams { fetch_a: 4, lower_b: -8, upper_b: 7, def_width: 17, b16: true };

struct ItState {
    written: u32,
    write_pos: u32,
    cur_length: u32,
    mem1: u32,
    mem2: u32,
    is215: bool,
    nc: u32,
}

/// `ITDecompression`
fn it_decompress(file: &mut Reader, smp: &mut ModSample, is215: bool) {
    let nc = smp.num_channels();
    let p = if smp.elementary_size() > 1 { &IT16 } else { &IT8 };
    for chn in 0..nc {
        let mut st = ItState { written: 0, write_pos: 0, cur_length: 0, mem1: 0, mem2: 0, is215, nc };
        while st.written < smp.n_length && file.can_read(2) {
            let size = file.u16() as usize;
            if size == 0 {
                continue;
            }
            let chunk = file.read_chunk(size);
            let mut bits = BitReader { data: chunk.rest(), pos: 0, buf: 0, bits: 0 };
            st.mem1 = 0;
            st.mem2 = 0;
            uncompress(p, &mut bits, &mut st, smp, chn);
        }
    }
}

fn uncompress(p: &ItParams, bits: &mut BitReader, st: &mut ItState, smp: &mut ModSample, chn: u32) {
    let block = if p.b16 { 0x8000 / 2 } else { 0x8000 };
    st.cur_length = (smp.n_length - st.written).min(block);
    let mut width = p.def_width;
    while st.cur_length > 0 {
        if width > p.def_width {
            return;
        }
        let Some(v) = bits.read(width) else { return };
        let v = v as i32;
        let top = 1i32 << (width - 1);
        if width <= 6 {
            if v == top {
                let Some(w) = bits.read(p.fetch_a) else { return };
                change_width(&mut width, w as i32);
            } else {
                it_write(p, v, top, st, smp, chn);
            }
        } else if width < p.def_width {
            if v >= top + p.lower_b && v <= top + p.upper_b {
                change_width(&mut width, v - (top + p.lower_b));
            } else {
                it_write(p, v, top, st, smp, chn);
            }
        } else if v & top != 0 {
            width = (v & !top) + 1;
        } else {
            it_write(p, v & !top, 0, st, smp, chn);
        }
    }
}

fn change_width(cur: &mut i32, mut width: i32) {
    width += 1;
    if width >= *cur {
        width += 1;
    }
    *cur = width;
}

fn it_write(p: &ItParams, mut v: i32, top: i32, st: &mut ItState, smp: &mut ModSample, chn: u32) {
    if v & top != 0 {
        v -= top << 1;
    }
    st.mem1 = st.mem1.wrapping_add(v as u32);
    st.mem2 = st.mem2.wrapping_add(st.mem1);
    let out = if st.is215 { st.mem2 } else { st.mem1 } as i32;
    let elem = (st.write_pos + chn) as usize;
    put(smp, p.b16, elem, if p.b16 { out as i16 as i32 } else { out as i8 as i32 });
    st.written += 1;
    st.write_pos += st.nc;
    st.cur_length -= 1;
}
