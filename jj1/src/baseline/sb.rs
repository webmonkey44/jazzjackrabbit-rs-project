//! Sound Blaster 16 (DSP 4.05) + 8237 DMA controllers.
//!
//! The DSP consumes DMA memory in virtual time. Each completed block raises
//! the SB IRQ, exactly as the real card does; the decoded samples are
//! appended to `out` (interleaved stereo i16 at the programmed rate) for the
//! host audio backend.

use std::collections::VecDeque;

#[derive(Clone, Default)]
pub struct DmaChannel {
    pub base_addr: u16,
    pub base_count: u16,
    pub cur_addr: u16,
    pub cur_count: u16,
    pub page: u8,
    pub mode: u8,
    pub masked: bool,
}

impl DmaChannel {
    fn autoinit(&self) -> bool {
        self.mode & 0x10 != 0
    }
}

#[derive(Clone)]
pub struct Dma {
    pub ch: [DmaChannel; 8],
    ff: [bool; 2],
}

impl Dma {
    pub fn new() -> Self {
        let mut d = Dma { ch: Default::default(), ff: [false; 2] };
        for c in d.ch.iter_mut() {
            c.masked = true;
        }
        d
    }
    /// Physical address of the next transfer unit for channel n.
    pub fn phys(&self, n: usize) -> u32 {
        let c = &self.ch[n];
        if n < 4 {
            (c.page as u32) << 16 | c.cur_addr as u32
        } else {
            ((c.page as u32 & 0xFE) << 16) | ((c.cur_addr as u32) << 1)
        }
    }
    /// Advance channel by one unit. Returns true on terminal count.
    pub fn advance(&mut self, n: usize) -> bool {
        let c = &mut self.ch[n];
        c.cur_addr = c.cur_addr.wrapping_add(1);
        let (cnt, tc) = c.cur_count.overflowing_sub(1);
        c.cur_count = cnt;
        if tc {
            if c.autoinit() {
                c.cur_addr = c.base_addr;
                c.cur_count = c.base_count;
            } else {
                c.masked = true;
            }
            return true;
        }
        false
    }
    pub fn write(&mut self, port: u16, v: u8) {
        match port {
            0x00..=0x07 => {
                let n = (port / 2) as usize;
                let c = &mut self.ch[n];
                let hi = self.ff[0];
                self.ff[0] = !hi;
                if port & 1 == 0 {
                    c.base_addr = if hi { (c.base_addr & 0xFF) | (v as u16) << 8 } else { (c.base_addr & 0xFF00) | v as u16 };
                    c.cur_addr = c.base_addr;
                } else {
                    c.base_count = if hi { (c.base_count & 0xFF) | (v as u16) << 8 } else { (c.base_count & 0xFF00) | v as u16 };
                    c.cur_count = c.base_count;
                }
            }
            0xC0..=0xCF => {
                let n = 4 + ((port - 0xC0) / 4) as usize;
                let c = &mut self.ch[n];
                let hi = self.ff[1];
                self.ff[1] = !hi;
                if (port - 0xC0) & 2 == 0 {
                    c.base_addr = if hi { (c.base_addr & 0xFF) | (v as u16) << 8 } else { (c.base_addr & 0xFF00) | v as u16 };
                    c.cur_addr = c.base_addr;
                } else {
                    c.base_count = if hi { (c.base_count & 0xFF) | (v as u16) << 8 } else { (c.base_count & 0xFF00) | v as u16 };
                    c.cur_count = c.base_count;
                }
            }
            0x0A => self.ch[(v & 3) as usize].masked = v & 4 != 0,
            0xD4 => self.ch[4 + (v & 3) as usize].masked = v & 4 != 0,
            0x0B => self.ch[(v & 3) as usize].mode = v,
            0xD6 => self.ch[4 + (v & 3) as usize].mode = v,
            0x0C => self.ff[0] = false,
            0xD8 => self.ff[1] = false,
            0x0D => {
                self.ff[0] = false;
                for c in &mut self.ch[0..4] {
                    c.masked = true;
                }
            }
            0xDA => {
                self.ff[1] = false;
                for c in &mut self.ch[4..8] {
                    c.masked = true;
                }
            }
            0x0F => {
                for i in 0..4 {
                    self.ch[i].masked = v & (1 << i) != 0;
                }
            }
            0xDE => {
                for i in 0..4 {
                    self.ch[4 + i].masked = v & (1 << i) != 0;
                }
            }
            0x87 => self.ch[0].page = v,
            0x83 => self.ch[1].page = v,
            0x81 => self.ch[2].page = v,
            0x82 => self.ch[3].page = v,
            0x8B => self.ch[5].page = v,
            0x89 => self.ch[6].page = v,
            0x8A => self.ch[7].page = v,
            _ => {}
        }
    }
    pub fn read(&mut self, port: u16) -> u8 {
        match port {
            0x00..=0x07 => {
                let n = (port / 2) as usize;
                let c = &self.ch[n];
                let v = if port & 1 == 0 { c.cur_addr } else { c.cur_count };
                let hi = self.ff[0];
                self.ff[0] = !hi;
                if hi { (v >> 8) as u8 } else { v as u8 }
            }
            0xC0..=0xCF => {
                let n = 4 + ((port - 0xC0) / 4) as usize;
                let c = &self.ch[n];
                let v = if (port - 0xC0) & 2 == 0 { c.cur_addr } else { c.cur_count };
                let hi = self.ff[1];
                self.ff[1] = !hi;
                if hi { (v >> 8) as u8 } else { v as u8 }
            }
            0x08 | 0xD0 => 0,
            _ => 0xFF,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Xfer {
    None,
    Dma8 { auto: bool, stereo: bool, signed: bool, legacy: bool },
    Dma16 { auto: bool, stereo: bool, signed: bool },
}

pub struct SoundBlaster {
    pub base: u16,
    pub irq: u8,
    pub dma8: usize,
    pub dma16: usize,
    reset_latch: bool,
    out_q: VecDeque<u8>,
    cmd: Option<u8>,
    args: Vec<u8>,
    time_const: u8,
    pub rate: u32,
    block: u32,        // in samples (DSP units) minus 1 semantics handled at use
    xfer: Xfer,
    paused: bool,
    speaker: bool,
    pub irq8_pending: bool,
    pub irq16_pending: bool,
    pub raise_irq: bool,
    test_reg: u8,
    mixer_idx: u8,
    pub mixer: [u8; 256],
    /// virtual time of next sample
    next_sample: u64,
    remaining: u32, // units left in current block
    last_l: i16,
    last_r: i16,
    stereo_phase: bool,
    pub out: Vec<i16>, // interleaved stereo at `rate`
    pub out_rate: u32,
    sbpro_stereo: bool,
    pub dsp_cmds: u64,
    /// DSP version reported by E1h: SB 2.0 = 2.01, SB Pro = 3.02, SB16 = 4.05
    pub dsp_version: (u8, u8),
}

/// The DSP's port-level conversation state (read queue, command being
/// written, reset latch, mixer index), without the time-driven playback:
/// the port verifier puts it back between the original and the Rust run,
/// so a routine reading one queued byte sees the same byte both times.
#[derive(Clone)]
pub struct DspIo {
    reset_latch: bool,
    out_q: VecDeque<u8>,
    cmd: Option<u8>,
    args: Vec<u8>,
    test_reg: u8,
    mixer_idx: u8,
}

impl SoundBlaster {
    pub fn dsp_io(&self) -> DspIo {
        DspIo { reset_latch: self.reset_latch, out_q: self.out_q.clone(), cmd: self.cmd, args: self.args.clone(), test_reg: self.test_reg, mixer_idx: self.mixer_idx }
    }
    pub fn set_dsp_io(&mut self, d: DspIo) {
        (self.reset_latch, self.out_q, self.cmd, self.args, self.test_reg, self.mixer_idx) = (d.reset_latch, d.out_q, d.cmd, d.args, d.test_reg, d.mixer_idx);
    }
    pub fn new() -> Self {
        let mut mixer = [0u8; 256];
        mixer[0x80] = 0x02; // IRQ5
        mixer[0x81] = 0x22; // DMA1, DMA5
        mixer[0x22] = 0xFF;
        mixer[0x04] = 0xFF;
        mixer[0x30] = 0xF8;
        mixer[0x31] = 0xF8;
        mixer[0x32] = 0xF8;
        mixer[0x33] = 0xF8;
        SoundBlaster {
            base: 0x220,
            irq: 5,
            dma8: 1,
            dma16: 5,
            reset_latch: false,
            out_q: VecDeque::new(),
            cmd: None,
            args: Vec::new(),
            time_const: 0,
            rate: 22050,
            block: 0x7FF,
            xfer: Xfer::None,
            paused: false,
            speaker: false,
            irq8_pending: false,
            irq16_pending: false,
            raise_irq: false,
            test_reg: 0,
            mixer_idx: 0,
            mixer,
            next_sample: 0,
            remaining: 0,
            last_l: 0,
            last_r: 0,
            stereo_phase: false,
            out: Vec::new(),
            out_rate: 22050,
            sbpro_stereo: false,
            dsp_cmds: 0,
            dsp_version: (4, 5),
        }
    }

    pub fn handles(&self, port: u16) -> bool {
        port >= self.base && port < self.base + 0x10
    }

    fn sample_ns(&self) -> u64 {
        1_000_000_000 / self.rate.max(4000) as u64
    }

    /// Time of the next block-end IRQ (samples themselves are pulled lazily).
    pub fn next_event(&self) -> u64 {
        if !self.active() {
            return u64::MAX;
        }
        let ch = match self.xfer {
            Xfer::Dma8 { stereo, .. } | Xfer::Dma16 { stereo, .. } => if stereo { 2 } else { 1 },
            Xfer::None => 1,
        };
        let frames = (self.remaining as u64 + ch - 1) / ch;
        self.next_sample + frames.saturating_sub(1) * self.frame_ns()
    }

    fn frame_ns(&self) -> u64 {
        let legacy_stereo = matches!(self.xfer, Xfer::Dma8 { stereo: true, legacy: true, .. });
        self.sample_ns() * if legacy_stereo { 2 } else { 1 }
    }

    fn active(&self) -> bool {
        self.xfer != Xfer::None && !self.paused
    }

    fn reset(&mut self) {
        self.out_q.clear();
        self.out_q.push_back(0xAA);
        self.cmd = None;
        self.args.clear();
        self.xfer = Xfer::None;
        self.paused = false;
        self.irq8_pending = false;
        self.irq16_pending = false;
        self.sbpro_stereo = false;
    }

    pub fn read(&mut self, port: u16) -> u8 {
        match port - self.base {
            0x0A => self.out_q.pop_front().unwrap_or(0xFF),
            0x0C => 0x7F, // write buffer always ready
            0x0E => {
                self.irq8_pending = false;
                if self.out_q.is_empty() { 0x7F } else { 0xFF }
            }
            0x0F => {
                self.irq16_pending = false;
                0xFF
            }
            0x05 => {
                if self.mixer_idx == 0x82 {
                    (self.irq8_pending as u8) | (self.irq16_pending as u8) << 1
                } else {
                    self.mixer[self.mixer_idx as usize]
                }
            }
            0x04 => self.mixer_idx,
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, port: u16, v: u8, now: u64) {
        match port - self.base {
            0x06 => {
                if v & 1 != 0 {
                    self.reset_latch = true;
                } else if self.reset_latch {
                    self.reset_latch = false;
                    self.reset();
                }
            }
            0x0C => self.dsp_write(v, now),
            0x04 => self.mixer_idx = v,
            0x05 => {
                let i = self.mixer_idx as usize;
                if dbg_on() {
                    eprintln!("[sb] mixer[{:02x}] <- {:02x}", i, v);
                }
                if i == 0x00 {
                    // reset mixer
                    self.mixer[0x80] = 0x02;
                } else {
                    self.mixer[i] = v;
                }
                if i == 0x0E {
                    self.sbpro_stereo = v & 2 != 0;
                }
            }
            _ => {}
        }
    }

    fn args_needed(c: u8) -> usize {
        match c {
            0x10 | 0x40 | 0xE0 | 0xE4 => 1,
            0x14 | 0x16 | 0x17 | 0x24 | 0x48 | 0x74..=0x77 => 2,
            0x41 | 0x42 => 2,
            0xB0..=0xCF => 3,
            0xE2 => 1,
            _ => 0,
        }
    }

    fn dsp_write(&mut self, v: u8, now: u64) {
        self.dsp_cmds += 1;
        if dbg_on() && self.dsp_cmds < 60 {
            eprintln!("[sb] dsp <- {:02x}{}", v, if self.cmd.is_some() { " (arg)" } else { "" });
        }
        let c = match self.cmd {
            None => {
                self.cmd = Some(v);
                self.args.clear();
                v
            }
            Some(c) => {
                self.args.push(v);
                c
            }
        };
        if self.args.len() < Self::args_needed(c) {
            return;
        }
        self.cmd = None;
        let a = self.args.clone();
        match c {
            0x10 => {}
            0x14 | 0x16 | 0x17 => {
                self.block = a[0] as u32 | (a[1] as u32) << 8;
                self.start(Xfer::Dma8 { auto: false, stereo: self.sbpro_stereo, signed: false, legacy: true }, now);
            }
            0x1C | 0x1F => self.start(Xfer::Dma8 { auto: true, stereo: self.sbpro_stereo, signed: false, legacy: true }, now),
            0x90 => self.start(Xfer::Dma8 { auto: true, stereo: self.sbpro_stereo, signed: false, legacy: true }, now),
            0x91 => self.start(Xfer::Dma8 { auto: false, stereo: self.sbpro_stereo, signed: false, legacy: true }, now),
            0x40 => {
                self.time_const = a[0];
                let div = 256 - a[0] as u32;
                self.rate = 1_000_000 / div.max(1);
                if self.sbpro_stereo {
                    // SBPro stereo: time constant is for the doubled rate
                }
            }
            0x41 | 0x42 => self.rate = (a[0] as u32) << 8 | a[1] as u32,
            0x48 => self.block = a[0] as u32 | (a[1] as u32) << 8,
            0xB0..=0xCF if self.dsp_version.0 < 4 => {} // SB16-only commands
            0xB0..=0xCF => {
                let mode = a[0];
                let len = a[1] as u32 | (a[2] as u32) << 8;
                self.block = len;
                let auto = c & 0x04 != 0;
                let stereo = mode & 0x20 != 0;
                let signed = mode & 0x10 != 0;
                if c < 0xC0 {
                    self.start(Xfer::Dma16 { auto, stereo, signed }, now);
                } else {
                    self.start(Xfer::Dma8 { auto, stereo, signed, legacy: false }, now);
                }
            }
            0xD0 | 0xD5 => self.paused = true,
            0xD4 | 0xD6 => {
                if self.paused {
                    self.paused = false;
                    self.next_sample = now + self.sample_ns();
                }
            }
            0xD1 => self.speaker = true,
            0xD3 => self.speaker = false,
            0xD8 => self.out_q.push_back(if self.speaker { 0xFF } else { 0 }),
            0xD9 | 0xDA => {
                // exit auto-init after current block
                self.xfer = match self.xfer {
                    Xfer::Dma8 { stereo, signed, legacy, .. } => Xfer::Dma8 { auto: false, stereo, signed, legacy },
                    Xfer::Dma16 { stereo, signed, .. } => Xfer::Dma16 { auto: false, stereo, signed },
                    x => x,
                };
            }
            0xE0 => self.out_q.push_back(!a[0]),
            0xE1 => {
                self.out_q.push_back(self.dsp_version.0);
                self.out_q.push_back(self.dsp_version.1);
            }
            0xE3 => {
                for b in b"COPYRIGHT (C) CREATIVE TECHNOLOGY LTD, 1992.\0" {
                    self.out_q.push_back(*b);
                }
            }
            0xE4 => self.test_reg = a[0],
            0xE8 => self.out_q.push_back(self.test_reg),
            0xF2 => {
                self.irq8_pending = true;
                self.raise_irq = true;
            }
            0xF3 => {
                self.irq16_pending = true;
                self.raise_irq = true;
            }
            0xF8 => self.out_q.push_back(0),
            _ => {}
        }
    }

    fn start(&mut self, x: Xfer, now: u64) {
        self.xfer = x;
        self.paused = false;
        self.remaining = self.block + 1;
        self.next_sample = now + self.frame_ns();
        // SB Pro stereo: the time constant is for both channels together
        self.out_rate = if matches!(x, Xfer::Dma8 { stereo: true, legacy: true, .. }) { self.rate / 2 } else { self.rate };
    }

    /// Run the DSP up to virtual time `now`, pulling from DMA.
    pub fn update(&mut self, now: u64, dma: &mut Dma, ram: &[u8]) {
        if !self.active() {
            return;
        }
        let mut guard = 0;
        while self.next_sample <= now && self.active() {
            guard += 1;
            if guard > 100_000 {
                break;
            }
            let (is16, auto, stereo, signed) = match self.xfer {
                Xfer::Dma8 { auto, stereo, signed, .. } => (false, auto, stereo, signed),
                Xfer::Dma16 { auto, stereo, signed } => (true, auto, stereo, signed),
                Xfer::None => break,
            };
            let ch = if is16 { self.dma16 } else { self.dma8 };
            if dma.ch[ch].masked {
                // DMA not ready: DSP stalls
                self.next_sample += self.sample_ns();
                continue;
            }
            let channels = if stereo { 2 } else { 1 };
            let mut vals = [0i16; 2];
            let mut tc = false;
            for k in 0..channels {
                let a = dma.phys(ch) as usize & (ram.len() - 1);
                let s = if is16 {
                    let raw = u16::from_le_bytes([ram[a], ram[(a + 1) & (ram.len() - 1)]]);
                    if signed { raw as i16 } else { (raw ^ 0x8000) as i16 }
                } else {
                    let raw = ram[a];
                    let b = if signed { raw as i8 as i16 } else { raw as i16 - 128 };
                    b << 8
                };
                vals[k] = s;
                tc |= dma.advance(ch);
                // SB16: block counts samples (per channel unit) for 16-bit/8-bit DSP4 commands
                self.remaining = self.remaining.saturating_sub(1);
            }
            let (l, r) = if stereo { (vals[0], vals[1]) } else { (vals[0], vals[0]) };
            let (l, r) = if self.speaker || is16 || true { (l, r) } else { (0, 0) };
            self.out.push(l);
            self.out.push(r);
            self.last_l = l;
            self.last_r = r;
            self.next_sample += self.frame_ns();
            let _ = tc;
            if self.remaining == 0 {
                if is16 {
                    self.irq16_pending = true;
                } else {
                    self.irq8_pending = true;
                }
                self.raise_irq = true;
                if auto {
                    self.remaining = self.block + 1;
                } else {
                    self.xfer = Xfer::None;
                }
            }
        }
    }
}

fn dbg_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JAZZ_SBLOG").is_ok())
}
