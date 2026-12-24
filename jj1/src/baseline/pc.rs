//! 8259 PIC pair, 8254 PIT, 8042 keyboard controller.
use std::collections::VecDeque;

pub const PIT_HZ: u64 = 1_193_182;

#[inline]
pub fn ns_to_ticks(ns: u64) -> u64 {
    ((ns as u128 * PIT_HZ as u128) / 1_000_000_000) as u64
}
#[inline]
pub fn ticks_to_ns(t: u64) -> u64 {
    ((t as u128 * 1_000_000_000 + PIT_HZ as u128 - 1) / PIT_HZ as u128) as u64
}

#[derive(Default, Clone)]
struct Pic8259 {
    irr: u8,
    isr: u8,
    imr: u8,
    base: u8,
    read_isr: bool,
    icw_step: u8,
}

impl Pic8259 {
    fn highest(v: u8) -> Option<u8> {
        (0..8).find(|i| v & (1 << i) != 0)
    }
    /// Highest priority request that can be serviced.
    fn pending(&self) -> Option<u8> {
        let req = self.irr & !self.imr;
        let r = Self::highest(req)?;
        if let Some(s) = Self::highest(self.isr) {
            if s <= r {
                return None;
            }
        }
        Some(r)
    }
    fn write(&mut self, cmd: bool, v: u8) {
        if cmd {
            if v & 0x10 != 0 {
                // ICW1: start init; we keep DPMI vector mapping
                self.icw_step = if v & 1 != 0 { 3 } else { 2 };
                self.imr = 0;
                self.isr = 0;
                self.irr = 0;
            } else if v & 0x18 == 0 {
                // OCW2
                match v >> 5 {
                    1 => {
                        if let Some(s) = Self::highest(self.isr) {
                            self.isr &= !(1 << s);
                        }
                    }
                    3 => self.isr &= !(1 << (v & 7)),
                    _ => {}
                }
            } else if v & 0x18 == 0x08 {
                // OCW3
                if v & 2 != 0 {
                    self.read_isr = v & 1 != 0;
                }
            }
        } else if self.icw_step > 0 {
            self.icw_step -= 1;
            if self.icw_step == 0 {
                // ignore ICW contents
            }
        } else {
            self.imr = v;
        }
    }
    fn read(&self, cmd: bool) -> u8 {
        if cmd {
            if self.read_isr { self.isr } else { self.irr }
        } else {
            self.imr
        }
    }
}

#[derive(Clone)]
pub struct Pic {
    m: Pic8259,
    s: Pic8259,
}

impl Pic {
    /// Programmed configuration (for verification compares).
    pub fn config(&self) -> String {
        format!("m base {:02x} imr {:02x} / s base {:02x} imr {:02x}", self.m.base, self.m.imr, self.s.base, self.s.imr)
    }
    pub fn new() -> Self {
        let mut p = Pic { m: Pic8259::default(), s: Pic8259::default() };
        p.m.base = 0x08;
        p.s.base = 0x70;
        // Typical masks under DOS: timer, keyboard, cascade enabled.
        p.m.imr = 0xB8;
        p.s.imr = 0xFF;
        p
    }
    pub fn raise(&mut self, irq: u8) {
        if irq < 8 {
            self.m.irr |= 1 << irq;
        } else {
            self.s.irr |= 1 << (irq - 8);
            self.m.irr |= 1 << 2;
        }
    }
    /// Acknowledge highest priority interrupt; returns vector.
    pub fn ack(&mut self) -> Option<u8> {
        let r = self.m.pending()?;
        if r == 2 {
            if let Some(sr) = self.s.pending() {
                self.s.irr &= !(1 << sr);
                self.s.isr |= 1 << sr;
                if self.s.irr == 0 {
                    self.m.irr &= !4;
                }
                self.m.isr |= 4;
                return Some(self.s.base + sr);
            }
            self.m.irr &= !4;
            return None;
        }
        self.m.irr &= !(1 << r);
        self.m.isr |= 1 << r;
        Some(self.m.base + r)
    }
    pub fn read(&mut self, port: u16) -> u8 {
        match port {
            0x20 => self.m.read(true),
            0x21 => self.m.read(false),
            0xA0 => self.s.read(true),
            _ => self.s.read(false),
        }
    }
    pub fn write(&mut self, port: u16, v: u8) {
        match port {
            0x20 => self.m.write(true, v),
            0x21 => self.m.write(false, v),
            0xA0 => self.s.write(true, v),
            _ => self.s.write(false, v),
        }
    }
    pub fn eoi(&mut self, irq: u8) {
        if irq >= 8 {
            self.s.isr &= !(1 << (irq - 8));
            self.m.isr &= !4;
        } else {
            self.m.isr &= !(1 << irq);
        }
    }
    /// Fast check: is there a request that `ack` would deliver?
    #[inline]
    pub fn line(&self) -> bool {
        if self.m.irr & !self.m.imr == 0 {
            return false;
        }
        match self.m.pending() {
            Some(2) => self.s.pending().is_some(),
            Some(_) => true,
            None => false,
        }
    }
    pub fn imr(&self) -> u16 {
        self.m.imr as u16 | (self.s.imr as u16) << 8
    }
}

#[derive(Clone, Default)]
pub struct PitChannel {
    pub reload: u32, // 1..=65536
    pub mode: u8,
    pub access: u8, // 1=lo,2=hi,3=lo/hi
    pub start_tick: u64,
    write_lo_next: bool,
    pending_lo: u8,
    latched: Option<u16>,
    read_hi_next: bool,
    pub irq_count: u64,
}

impl PitChannel {
    fn count_at(&self, tick: u64) -> u16 {
        let el = tick.saturating_sub(self.start_tick) % self.reload as u64;
        let r = self.reload as u64;
        let c = if self.mode == 3 {
            let half = (r / 2).max(1);
            let p = el % half;
            r - 2 * p
        } else {
            r - el
        };
        c as u16
    }
}

#[derive(Clone)]
pub struct Pit {
    pub ch: [PitChannel; 3],
}

impl Pit {
    /// Programmed configuration (for verification compares; the counter
    /// phase is time-derived and Rust routines take no emulated time).
    pub fn config(&self) -> String {
        self.ch.iter().map(|c| format!("[reload {} mode {} access {}]", c.reload, c.mode, c.access)).collect()
    }
    pub fn new() -> Self {
        let mut c = PitChannel { reload: 65536, mode: 3, access: 3, write_lo_next: true, ..Default::default() };
        c.read_hi_next = false;
        Pit { ch: [c.clone(), c.clone(), c] }
    }
    pub fn period_ns(&self) -> u64 {
        ticks_to_ns(self.ch[0].reload as u64)
    }
    pub fn next_irq_time(&self, _now: u64) -> u64 {
        let c = &self.ch[0];
        ticks_to_ns(c.start_tick + (c.irq_count + 1) * c.reload as u64)
    }
    pub fn poll_irq(&mut self, now: u64) -> bool {
        let tick = ns_to_ticks(now);
        let c = &mut self.ch[0];
        let next = c.start_tick + (c.irq_count + 1) * c.reload as u64;
        if tick >= next {
            c.irq_count = (tick - c.start_tick) / c.reload as u64;
            true
        } else {
            false
        }
    }
    /// Output pin of channel 2 (speaker / port 61h bit 5).
    pub fn ch2_out(&self, now: u64) -> bool {
        let c = &self.ch[2];
        let el = ns_to_ticks(now).saturating_sub(c.start_tick);
        match c.mode {
            // mode 0: low until terminal count, then high
            0 => el >= c.reload as u64,
            // mode 1 (one-shot): low for the count after trigger
            1 => el >= c.reload as u64,
            // mode 2: high except one tick per period
            2 => el % c.reload as u64 != c.reload as u64 - 1,
            // mode 3 / others: square wave
            _ => (el % c.reload as u64) < (c.reload as u64 + 1) / 2,
        }
    }
    pub fn write(&mut self, port: u16, v: u8, now: u64) {
        let tick = ns_to_ticks(now);
        if port == 0x43 {
            let ch = (v >> 6) as usize;
            if ch == 3 {
                return; // read-back unsupported
            }
            let acc = (v >> 4) & 3;
            let c = &mut self.ch[ch];
            if acc == 0 {
                c.latched = Some(c.count_at(tick));
                c.read_hi_next = false;
            } else {
                c.access = acc;
                c.mode = (v >> 1) & 7;
                if c.mode > 5 {
                    c.mode -= 4;
                }
                c.write_lo_next = true;
                c.read_hi_next = false;
            }
            return;
        }
        let c = &mut self.ch[(port - 0x40) as usize];
        let newval = match c.access {
            1 => Some(v as u32),
            2 => Some((v as u32) << 8),
            _ => {
                if c.write_lo_next {
                    c.pending_lo = v;
                    c.write_lo_next = false;
                    None
                } else {
                    c.write_lo_next = true;
                    Some(c.pending_lo as u32 | (v as u32) << 8)
                }
            }
        };
        if let Some(n) = newval {
            c.reload = if n == 0 { 65536 } else { n };
            c.start_tick = tick;
            c.irq_count = 0;
        }
    }
    pub fn read(&mut self, port: u16, now: u64) -> u8 {
        if port == 0x43 {
            return 0xFF;
        }
        let tick = ns_to_ticks(now);
        let c = &mut self.ch[(port - 0x40) as usize];
        let val = c.latched.unwrap_or_else(|| c.count_at(tick));
        match c.access {
            1 => {
                c.latched = None;
                val as u8
            }
            2 => {
                c.latched = None;
                (val >> 8) as u8
            }
            _ => {
                if c.read_hi_next {
                    c.read_hi_next = false;
                    c.latched = None;
                    (val >> 8) as u8
                } else {
                    c.read_hi_next = true;
                    if c.latched.is_none() {
                        c.latched = Some(val);
                    }
                    val as u8
                }
            }
        }
    }
}

/// Delay between consecutive scancode bytes from the 8042 (~10 kbit/s link).
pub const KBD_BYTE_NS: u64 = 1_000_000;

#[derive(Clone, Default)]
pub struct Keyboard {
    pub queue: VecDeque<u8>,
    pub data: u8,
    pub full: bool,
    raised: bool,
    pub next_ready: u64,
}

impl Keyboard {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&mut self, sc: u8) {
        self.queue.push_back(sc);
    }
    /// Time at which the next queued byte will be presented (u64::MAX if none).
    pub fn next_event(&self) -> u64 {
        if self.queue.is_empty() || self.full { u64::MAX } else { self.next_ready }
    }
    /// Called by scheduler: if output buffer empty, load next byte, request IRQ.
    pub fn irq_pending(&mut self, now: u64) -> bool {
        if !self.full && now >= self.next_ready {
            if let Some(b) = self.queue.pop_front() {
                self.data = b;
                self.full = true;
                self.raised = true;
            }
        }
        if self.raised {
            self.raised = false;
            return true;
        }
        false
    }
    pub fn read_data(&mut self, now: u64) -> u8 {
        if self.full {
            self.full = false;
            self.next_ready = now + KBD_BYTE_NS;
        }
        self.data
    }
    pub fn read_status(&self) -> u8 {
        0x14 | self.full as u8
    }
}

/// PC speaker: integrates the speaker line (port 61h bits 0/1 and PIT
/// channel 2) into 44.1 kHz samples, like the cone low-passing the PWM.
#[derive(Clone, Default)]
pub struct Speaker {
    pub last: u64,
    pub out: Vec<i16>,
    pub active: bool,
    frac: f64,
    acc: f64,
}

pub const SPEAKER_RATE: u64 = 44_100;

impl Speaker {
    pub fn update(&mut self, now: u64, port61: u8, pit: &Pit) {
        if now <= self.last {
            return;
        }
        let gate = port61 & 1 != 0;
        let data = port61 & 2 != 0;
        if !data && !self.active {
            self.last = now;
            return;
        }
        self.active = data || self.active;
        // sub-sample in 1/8 of a PIT tick steps would be costly; 2 us is ample
        let step = 2_000u64;
        let per_sample = 1_000_000_000.0 / SPEAKER_RATE as f64;
        let mut t = self.last;
        while t < now {
            let dt = step.min(now - t);
            let level = if !data { 0.0 } else if !gate { 1.0 } else if pit.ch2_out(t) { 1.0 } else { 0.0 };
            self.acc += level * dt as f64;
            self.frac += dt as f64;
            if self.frac >= per_sample {
                let v = self.acc / self.frac; // 0..1 duty
                self.out.push(((v - 0.5) * 2.0 * 12000.0) as i16);
                self.acc = 0.0;
                self.frac = 0.0;
            }
            t += dt;
        }
        self.last = now;
        if self.out.len() > 1 << 20 {
            self.out.clear();
        }
    }
}
