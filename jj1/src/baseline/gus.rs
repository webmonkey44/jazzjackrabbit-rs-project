//! Gravis Ultrasound (GF1) emulation.
//!
//! Ports at base (0x240 by the ULTRASND variable):
//!   base+0 mix control, base+6 IRQ status, base+8/9 timer control/data,
//!   base+B IRQ/DMA control, base+102 voice select, base+103 register
//!   select, base+104/105 data low/high, base+107 DRAM poke/peek.
//! Voices play from on-board DRAM with linear interpolation at
//! 617400 / active-voices Hz; volumes are the GF1's 12-bit log scale.

#[derive(Clone, Default)]
struct Voice {
    ctrl: u8,      // 0:stopped 1:stop 2:16bit 3:loop 4:bidir 5:irq 6:backward 7:irq pending
    fc: u16,       // frequency control
    start: u32,    // 20.9 fixed
    end: u32,
    cur: u32,
    ramp_rate: u8,
    ramp_start: u8,
    ramp_end: u8,
    vol: u16,      // 16-bit register, top 12 bits used
    vctrl: u8,     // volume ramp control (same bit layout)
    pan: u8,
}

#[derive(Clone)]
pub struct Gus {
    pub base: u16,
    pub irq: u8,
    pub dma: usize,
    pub ram: Vec<u8>,
    voices: Vec<Voice>,
    active: usize,
    voice_sel: usize,
    reg_sel: u8,
    data_lo: u8,
    dram_addr: u32,
    mix: u8,
    reset: u8,
    dma_ctrl: u8,
    dma_addr: u16,
    timer_ctrl: u8,
    timer1: u8,
    timer2: u8,
    timer_mask: u8,
    timer_status: u8,
    t1_next: u64,
    t2_next: u64,
    irq_status: u8,
    voice_irq_mask: u32,
    ramp_irq_mask: u32,
    irq_dma_sel: u8,
    pub raise_irq: bool,
    next_sample: u64,
    pub out: Vec<i16>,
    pub out_rate: u32,
    vol_tab: Vec<f32>,
    pan_tab: [(f32, f32); 16],
    pub used: bool,
    pending_dma: bool,
    dma_tc: bool,
    /// GF1 quirk: port 3x3 reads back the last byte written to 3x3 or 3x5
    /// (MASI's detection writes reg 0Eh = CEh and checks this).
    sel_latch: u8,
    /// port 2x8 index (AdLib register select); 4 = timer control
    adlib_sel: u8,
    /// AdLib-style status read at 2x8: bit6 T1, bit5 T2, bit7 any
    adlib_status: u8,
}

const RAM: usize = 1 << 20;

impl Gus {
    pub fn new() -> Self {
        let vol_tab = (0..4096)
            .map(|i: u32| {
                // GF1: 4-bit exponent, 8-bit mantissa
                let e = (i >> 8) as i32;
                let m = (i & 0xFF) as f32;
                (2f32.powi(e) * (1.0 + m / 256.0) / 65536.0).min(1.0)
            })
            .collect();
        let mut pan_tab = [(0.0, 0.0); 16];
        for p in 0..16 {
            let a = p as f32 / 15.0 * std::f32::consts::FRAC_PI_2;
            pan_tab[p] = (a.cos(), a.sin());
        }
        Gus {
            base: 0x240,
            irq: 11,
            dma: 1,
            ram: vec![0; RAM],
            voices: vec![Voice::default(); 32],
            active: 14,
            voice_sel: 0,
            reg_sel: 0,
            data_lo: 0,
            dram_addr: 0,
            mix: 0x0B,
            reset: 0,
            dma_ctrl: 0,
            dma_addr: 0,
            timer_ctrl: 0,
            timer1: 0,
            timer2: 0,
            timer_mask: 0,
            timer_status: 0,
            t1_next: u64::MAX,
            t2_next: u64::MAX,
            irq_status: 0,
            voice_irq_mask: 0,
            ramp_irq_mask: 0,
            irq_dma_sel: 0,
            raise_irq: false,
            next_sample: 0,
            out: Vec::new(),
            out_rate: 44100,
            vol_tab,
            pan_tab,
            used: false,
            pending_dma: false,
            dma_tc: false,
            sel_latch: 0,
            adlib_sel: 0,
            adlib_status: 0,
        }
    }

    /// The programmed state the driver controls (for the port verifier):
    /// registers, voices without their play positions and stopped bits (a
    /// voice or ramp ends with time, which a Rust call does not take), and
    /// a DRAM checksum
    pub fn config(&self) -> String {
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in &self.ram {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        let mut s = format!(
            "sel {} reg {:02x} lo {:02x} dram {:05x} mix {:02x} reset {:02x} dma {:02x}/{:04x} tctl {:02x} t {:02x}/{:02x} mask {:02x} irqsel {:02x} adlib {:02x} active {} ram {h:016x}",
            self.voice_sel, self.reg_sel, self.data_lo, self.dram_addr, self.mix, self.reset, self.dma_ctrl, self.dma_addr,
            self.timer_ctrl, self.timer1, self.timer2, self.timer_mask, self.irq_dma_sel, self.adlib_sel, self.active
        );
        for (i, v) in self.voices.iter().enumerate() {
            s += &format!(
                " v{i}:{:02x},{:04x},{:x},{:x},{:02x},{:02x},{:02x},{:02x},{:02x}",
                v.ctrl & !1, v.fc, v.start, v.end, v.ramp_rate, v.ramp_start, v.ramp_end, v.vctrl & !1, v.pan
            );
        }
        s
    }

    pub fn handles(&self, p: u16) -> bool {
        (p >= self.base && p < self.base + 0x10) || (p >= self.base + 0x100 && p < self.base + 0x108)
    }

    fn rate(&self) -> u32 {
        617_400 / self.active.max(14) as u32
    }
    fn sample_ns(&self) -> u64 {
        1_000_000_000 / self.rate() as u64
    }
    pub fn running(&self) -> bool {
        self.reset & 1 != 0
    }

    pub fn next_event(&self) -> u64 {
        let mut t = self.t1_next.min(self.t2_next);
        if self.running() && (self.voice_irq_mask != 0 || self.ramp_irq_mask != 0 || self.any_irq_voice()) {
            // voice IRQs are produced while mixing: keep mixing granular
            t = t.min(self.next_sample + 64 * self.sample_ns());
        }
        t
    }

    fn any_irq_voice(&self) -> bool {
        self.voices[..self.active].iter().any(|v| (v.ctrl & 0x20 != 0 && v.ctrl & 1 == 0) || (v.vctrl & 0x20 != 0 && v.vctrl & 1 == 0))
    }

    pub fn read(&mut self, p: u16, now: u64) -> u8 {
        let v = self.read_inner(p, now);
        if dbg_on() {
            let pc = unsafe { crate::cpu::LAST_PC };
            eprintln!("[gus] in  {:03x} -> {:02x} (reg {:02x} voice {}) @{:04x}:{:04x}", p, v, self.reg_sel, self.voice_sel, pc.0, pc.1);
        }
        v
    }

    fn read_inner(&mut self, p: u16, now: u64) -> u8 {
        self.update(now);
        let o = p - self.base;
        match o {
            0x006 => {
                let mut s = self.irq_status;
                if self.voice_irq_mask != 0 {
                    s |= 0x20;
                }
                if self.ramp_irq_mask != 0 {
                    s |= 0x40;
                }
                s | self.timer_status
            }
            0x008 => self.adlib_status | if self.adlib_status & 0x60 != 0 { 0x80 } else { 0 },
            0x00A => 0,
            0x102 => self.voice_sel as u8,
            0x103 => self.sel_latch,
            0x104 => self.reg_read() as u8,
            0x105 => (self.reg_read() >> 8) as u8,
            0x107 => self.ram[(self.dram_addr as usize) & (RAM - 1)],
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, p: u16, v: u8, now: u64) {
        if dbg_on() {
            eprintln!("[gus] out {:03x} <- {:02x} (reg {:02x})", p, v, self.reg_sel);
        }
        self.update(now);
        self.used = true;
        let o = p - self.base;
        match o {
            0x000 => self.mix = v,
            0x008 => self.adlib_sel = v,
            0x009 => {
                // AdLib-style timer data port: bit 7 resets IRQ flags, else start/mask
                if self.adlib_sel == 4 {
                    if v & 0x80 != 0 {
                        self.adlib_status = 0;
                    } else {
                        self.timer_mask = v;
                        if v & 1 != 0 && self.t1_next == u64::MAX {
                            self.t1_next = now + self.t1_period();
                        }
                        if v & 1 == 0 {
                            self.t1_next = u64::MAX;
                        }
                        if v & 2 != 0 && self.t2_next == u64::MAX {
                            self.t2_next = now + self.t2_period();
                        }
                        if v & 2 == 0 {
                            self.t2_next = u64::MAX;
                        }
                    }
                }
            }
            0x00B => {
                if self.mix & 0x40 != 0 {
                    self.irq_dma_sel = v; // IRQ control
                }
            }
            0x00F => {}
            0x102 => self.voice_sel = (v & 31) as usize,
            0x103 => {
                self.reg_sel = v;
                self.sel_latch = v;
            }
            0x104 => self.data_lo = v,
            0x105 => {
                self.sel_latch = v;
                let w = (v as u16) << 8 | self.data_lo as u16;
                self.reg_write(w);
            }
            0x107 => {
                let a = (self.dram_addr as usize) & (RAM - 1);
                self.ram[a] = v;
            }
            _ => {}
        }
    }

    fn t1_period(&self) -> u64 {
        (256 - self.timer1 as u64) * 80_000
    }
    fn t2_period(&self) -> u64 {
        (256 - self.timer2 as u64) * 320_000
    }

    fn reg_write(&mut self, w: u16) {
        let b = (w >> 8) as u8;
        let vi = self.voice_sel;
        let v = &mut self.voices[vi];
        match self.reg_sel {
            0x00 => v.ctrl = b & 0x7F,
            0x01 => v.fc = w,
            0x02 => v.start = (v.start & 0x0000_FFFF) | ((w as u32 & 0x1FFF) << 16),
            0x03 => v.start = (v.start & 0xFFFF_0000) | w as u32,
            0x04 => v.end = (v.end & 0x0000_FFFF) | ((w as u32 & 0x1FFF) << 16),
            0x05 => v.end = (v.end & 0xFFFF_0000) | w as u32,
            0x06 => v.ramp_rate = b,
            0x07 => v.ramp_start = b,
            0x08 => v.ramp_end = b,
            0x09 => v.vol = w,
            0x0A => v.cur = (v.cur & 0x0000_FFFF) | ((w as u32 & 0x1FFF) << 16),
            0x0B => v.cur = (v.cur & 0xFFFF_0000) | w as u32,
            0x0C => v.pan = b & 15,
            0x0D => v.vctrl = b & 0x7F,
            0x0E => self.active = ((b & 31) as usize + 1).max(14),
            0x41 => {
                self.dma_ctrl = b;
                if b & 1 != 0 {
                    self.pending_dma = true;
                }
            }
            0x42 => self.dma_addr = w,
            0x43 => self.dram_addr = (self.dram_addr & 0xF_0000) | w as u32,
            0x44 => self.dram_addr = (self.dram_addr & 0xFFFF) | (((b & 0x0F) as u32) << 16),
            0x45 => {
                self.timer_ctrl = b;
                if b & 4 == 0 {
                    self.timer_status &= !0x04;
                }
                if b & 8 == 0 {
                    self.timer_status &= !0x08;
                }
            }
            0x46 => self.timer1 = b,
            0x47 => self.timer2 = b,
            0x4C => {
                self.reset = b;
                if b & 1 == 0 {
                    self.voice_irq_mask = 0;
                    self.ramp_irq_mask = 0;
                }
            }
            _ => {}
        }
    }

    fn reg_read(&mut self) -> u16 {
        let vi = self.voice_sel;
        let v = &self.voices[vi];
        match self.reg_sel {
            0x80 => (v.ctrl as u16 | if self.voice_irq_mask & (1 << vi) != 0 { 0x80 } else { 0 }) << 8,
            0x81 => v.fc,
            0x82 => ((v.start >> 16) & 0x1FFF) as u16,
            0x83 => v.start as u16,
            0x84 => ((v.end >> 16) & 0x1FFF) as u16,
            0x85 => v.end as u16,
            0x86 => (v.ramp_rate as u16) << 8,
            0x87 => (v.ramp_start as u16) << 8,
            0x88 => (v.ramp_end as u16) << 8,
            0x89 => v.vol,
            0x8A => ((v.cur >> 16) & 0x1FFF) as u16,
            0x8B => v.cur as u16,
            0x8C => (v.pan as u16) << 8,
            0x8D => (v.vctrl as u16 | if self.ramp_irq_mask & (1 << vi) != 0 { 0x80 } else { 0 }) << 8,
            0x8E => (((self.active - 1) as u16) | 0xC0) << 8,
            0x8F => {
                // IRQ source: bit7 = no wave IRQ, bit6 = no ramp IRQ, voice number
                let mut r = 0xE0u16;
                for i in 0..32 {
                    let wv = self.voice_irq_mask & (1 << i) != 0;
                    let rv = self.ramp_irq_mask & (1 << i) != 0;
                    if wv || rv {
                        r = i as u16 | if wv { 0 } else { 0x80 } | if rv { 0 } else { 0x40 } | 0x20;
                        if wv {
                            self.voice_irq_mask &= !(1 << i);
                        }
                        if rv {
                            self.ramp_irq_mask &= !(1 << i);
                        }
                        break;
                    }
                }
                r << 8
            }
            0x41 => {
                let r = (self.dma_ctrl as u16 & !0x40) | if self.dma_tc { 0x40 } else { 0 };
                self.dma_tc = false;
                r << 8
            }
            0x45 => (self.timer_ctrl as u16) << 8,
            0x49 => 0,
            0x4C => (self.reset as u16) << 8,
            _ => 0,
        }
    }

    /// Advance timers and voices to `now`.
    pub fn update(&mut self, now: u64) {
        while self.t1_next <= now {
            if self.timer_mask & 0x40 == 0 {
                self.adlib_status |= 0x40;
            }
            if self.timer_ctrl & 4 != 0 {
                self.timer_status |= 0x04;
                self.raise_irq = true;
            }
            self.t1_next += self.t1_period();
        }
        while self.t2_next <= now {
            if self.timer_mask & 0x20 == 0 {
                self.adlib_status |= 0x20;
            }
            if self.timer_ctrl & 8 != 0 {
                self.timer_status |= 0x08;
                self.raise_irq = true;
            }
            self.t2_next += self.t2_period();
        }
        if !self.running() {
            self.next_sample = now;
            return;
        }
        let sns = self.sample_ns();
        let mut guard = 0;
        while self.next_sample + sns <= now && guard < 200_000 {
            self.mix_sample();
            self.next_sample += sns;
            guard += 1;
        }
        self.out_rate = self.rate();
    }

    fn mix_sample(&mut self) {
        let (mut l, mut r) = (0f32, 0f32);
        for i in 0..self.active {
            let (s, pan, vol) = {
                let v = &self.voices[i];
                let vol = self.vol_tab[(v.vol >> 4) as usize];
                (if v.ctrl & 3 == 0 { self.sample(v) } else { 0.0 }, v.pan, vol)
            };
            let (pl, pr) = self.pan_tab[pan as usize];
            l += s * vol * pl;
            r += s * vol * pr;
            self.step_voice(i);
            self.step_ramp(i);
        }
        let k = 32767.0 * 0.6;
        self.out.push((l * k).clamp(-32768.0, 32767.0) as i16);
        self.out.push((r * k).clamp(-32768.0, 32767.0) as i16);
        if self.out.len() > 1 << 22 {
            self.out.clear();
        }
    }

    fn sample(&self, v: &Voice) -> f32 {
        let a = (v.cur >> 9) as usize;
        let f = (v.cur & 0x1FF) as f32 / 512.0;
        let get = |a: usize| -> f32 {
            if v.ctrl & 4 != 0 {
                // 16-bit: address translation within 256K banks
                let ad = ((a & 0xC_0000) | ((a & 0x1_FFFF) << 1)) & (RAM - 2);
                i16::from_le_bytes([self.ram[ad], self.ram[ad + 1]]) as f32 / 32768.0
            } else {
                self.ram[a & (RAM - 1)] as i8 as f32 / 128.0
            }
        };
        let s0 = get(a);
        let s1 = get(a + 1);
        s0 + (s1 - s0) * f
    }

    fn step_voice(&mut self, i: usize) {
        let inc = (self.voices[i].fc as u32 >> 1) as u32;
        let v = &mut self.voices[i];
        if v.ctrl & 3 != 0 {
            return;
        }
        let back = v.ctrl & 0x40 != 0;
        if back {
            v.cur = v.cur.wrapping_sub(inc);
            if (v.cur as i64) <= v.start as i64 || v.cur > 0x1FFF_FFFF {
                self.wave_boundary(i, true);
            }
        } else {
            v.cur = v.cur.wrapping_add(inc);
            if v.cur >= v.end {
                self.wave_boundary(i, false);
            }
        }
    }

    fn wave_boundary(&mut self, i: usize, at_start: bool) {
        let v = &mut self.voices[i];
        if v.ctrl & 0x20 != 0 {
            self.voice_irq_mask |= 1 << i;
            self.raise_irq = true;
        }
        if v.ctrl & 0x08 != 0 {
            if v.ctrl & 0x10 != 0 {
                v.ctrl ^= 0x40;
            } else if at_start {
                v.cur = v.end.wrapping_sub(v.start.wrapping_sub(v.cur));
            } else {
                v.cur = v.start.wrapping_add(v.cur.wrapping_sub(v.end));
            }
        } else {
            v.cur = if at_start { v.start } else { v.end };
            v.ctrl |= 1;
        }
    }

    fn step_ramp(&mut self, i: usize) {
        let v = &mut self.voices[i];
        if v.vctrl & 3 != 0 {
            return;
        }
        let rate = v.ramp_rate;
        let inc = ((rate & 0x3F) as u32) << 4;
        let div = 1u32 << (3 * (rate >> 6) as u32);
        // apply the increment once every `div` samples (approximated per sample)
        let step = (inc as f32 / div as f32) as i32;
        let cur = (v.vol >> 4) as i32;
        let (lo, hi) = ((v.ramp_start as i32) << 4, (v.ramp_end as i32) << 4);
        let mut n = if v.vctrl & 0x40 != 0 { cur - step.max(1) } else { cur + step.max(1) };
        let mut hit = false;
        if v.vctrl & 0x40 != 0 && n <= lo {
            n = lo;
            hit = true;
        }
        if v.vctrl & 0x40 == 0 && n >= hi {
            n = hi;
            hit = true;
        }
        v.vol = ((n.clamp(0, 4095) as u16) << 4) | (v.vol & 0xF);
        if hit {
            if v.vctrl & 0x20 != 0 {
                self.ramp_irq_mask |= 1 << i;
                self.raise_irq = true;
            }
            let v = &mut self.voices[i];
            if v.vctrl & 0x08 != 0 {
                if v.vctrl & 0x10 != 0 {
                    v.vctrl ^= 0x40;
                } else {
                    v.vol = (((if v.vctrl & 0x40 != 0 { hi } else { lo }) as u16) << 4) | (v.vol & 0xF);
                }
            } else {
                v.vctrl |= 1;
            }
        }
    }
}

// DMA upload state lives outside the main struct definition for clarity.
impl Gus {
    /// Perform a pending DRAM DMA transfer from system memory.
    pub fn do_dma(&mut self, dma: &mut crate::sb::Dma, ram: &[u8]) {
        if !self.pending_dma {
            return;
        }
        let ch = self.dma;
        if dma.ch[ch].masked {
            return;
        }
        self.pending_dma = false;
        let wide = self.dma_ctrl & 4 != 0 && ch >= 4;
        let mut addr = (self.dma_addr as usize) << 4;
        if wide {
            addr = ((addr & 0xC_0000) | ((addr & 0x1_FFFF) << 1)) & (RAM - 1);
        }
        let invert = self.dma_ctrl & 0x80 != 0;
        let sixteen = self.dma_ctrl & 0x40 != 0;
        let mut n = 0usize;
        loop {
            let a = dma.phys(ch) as usize & (ram.len() - 1);
            let mut b = ram[a];
            if invert && (!sixteen || n & 1 == 1) {
                b ^= 0x80;
            }
            self.ram[(addr + n) & (RAM - 1)] = b;
            n += 1;
            if dma.advance(ch) {
                break;
            }
            if n > RAM {
                break;
            }
        }
        self.dma_tc = true;
        if self.dma_ctrl & 0x20 != 0 {
            self.irq_status |= 0x80;
            self.raise_irq = true;
        }
    }
}

fn dbg_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JAZZ_GUSLOG").is_ok())
}
