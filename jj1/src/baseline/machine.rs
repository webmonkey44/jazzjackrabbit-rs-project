//! The emulated PC: memory, descriptor table, interrupt vectors, devices.

use crate::cpu::{Bus, Cpu, Descriptor, Exit};
use crate::pc::{Keyboard, Pic, Pit, Speaker};
use crate::gus::Gus;
use crate::sb::{Dma, SoundBlaster};
use crate::vga::Vga;

pub const RAM_SIZE: usize = 64 << 20;
pub const RAM_MASK: usize = RAM_SIZE - 1;
pub const LDT_SIZE: usize = 8192;
/// Linear address of the HLE thunk area (inside conventional memory, never allocated).
pub const THUNK_BASE: u32 = 0x000F_0000;
pub const THUNK_SIZE: u32 = 0x8000;

/// Virtual nanoseconds per executed instruction. 30ns ≈ 33 MIPS, roughly a
/// 486DX2-66 running this kind of code (the class of machine Jazz targeted).
pub static mut NS_PER_INSN_V: u64 = 30;
#[inline(always)]
pub fn nsi() -> u64 {
    unsafe { NS_PER_INSN_V }
}

/// Debug write watchpoint (`JAZZ_WATCHW=<DGROUP offset hex>`): linear
/// address, 0 = off. Logs every write by emulated code with the
/// instruction's CS:EIP (Rust hooks writing through `Bus` show the last
/// emulated instruction).
pub static WATCH_LIN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[inline(always)]
fn watch_write(a: u32, n: u32, v: u32) {
    let w = WATCH_LIN.load(std::sync::atomic::Ordering::Relaxed);
    if w != 0 && a <= w && w < a + n {
        let (cs, ip) = unsafe { crate::cpu::LAST_PC };
        eprintln!("[watchw] {a:06x} <- {v:x} by {cs:04x}:{ip:04x}");
    }
}

pub struct Hw {
    pub ram: Box<[u8; RAM_SIZE]>,
    pub ldt: Vec<Option<Descriptor>>,
    /// Protected mode interrupt vectors.
    pub pm_vec: [(u16, u32); 256],
    /// Real mode interrupt vectors (bookkeeping only).
    pub rm_vec: [(u16, u16); 256],
    /// Exception handlers (DPMI 0202/0203).
    pub exc_vec: [(u16, u32); 32],
    pub vga: Vga,
    pub pic: Pic,
    pub pit: Pit,
    pub kbd: Keyboard,
    pub sb: SoundBlaster,
    pub speaker: Speaker,
    pub gus: Option<Gus>,
    pub dma: Dma,
    /// Virtual time in ns.
    pub now: u64,
    pub port61: u8,
    pub unknown_ports: std::collections::BTreeMap<u16, u32>,
    pub trace_io: bool,
    pub thunk_sel: u16,
    pub joy_buttons: u8,
    pub joy_axes: [u64; 4], // timeouts in ns for joystick axes
    /// a stick on the game port (a controller in pad mode "joystick");
    /// without one the port reads FFh, as on a PC with no stick, and the
    /// game's stick read times out and turns the joystick off itself
    pub joy_present: bool,
    pub joy_fire_time: u64,
    /// virtual time / instruction count at the start of the current slice
    pub slice_t0: u64,
    pub slice_i0: u64,
    /// side-effect counters (spin detection)
    pub writes: u64,
    /// highest RAM address written through the bus (verify snapshots only
    /// need RAM up to here, or up to the allocator's top)
    pub write_hi: u32,
    pub ios: u64,
    /// optional log of written ranges (lockstep verification)
    pub wlog: Option<Vec<(u32, u32)>>,
    /// JAZZ_READMAP: one bit per RAM byte read through the bus (rd8/16/32,
    /// not instruction fetches): which EXE bytes the game reads as data
    pub rmap: Option<Vec<u8>>,
    /// with the extracted game data: one bit per byte of original code it
    /// does not contain (reading or executing one stops the game)
    pub gone: Option<Vec<u8>>,
    /// set when an access hit device memory (VGA window)
    pub dev_touch: bool,
    pub ldt_dirty: bool,
    /// expanded widescreen view: what the last level page flip showed
    /// (None unless that view is on; never read by the emulation)
    pub wide: Option<crate::wide::Tap>,
}

impl Hw {
    pub fn new() -> Self {
        Hw {
            ram: vec![0u8; RAM_SIZE].into_boxed_slice().try_into().unwrap(),
            ldt: vec![None; LDT_SIZE],
            pm_vec: [(0, 0); 256],
            rm_vec: [(0, 0); 256],
            exc_vec: [(0, 0); 32],
            vga: Vga::new(),
            pic: Pic::new(),
            pit: Pit::new(),
            kbd: Keyboard::new(),
            sb: SoundBlaster::new(),
            speaker: Speaker::default(),
            gus: None,
            dma: Dma::new(),
            now: 0,
            port61: 0,
            unknown_ports: Default::default(),
            trace_io: false,
            thunk_sel: 0,
            joy_buttons: 0xF0,
            joy_axes: [0; 4],
            joy_present: false,
            joy_fire_time: 0,
            slice_t0: 0,
            slice_i0: 0,
            writes: 0,
            write_hi: 0,
            ios: 0,
            wlog: None,
            gone: None,
            rmap: std::env::var_os("JAZZ_READMAP").map(|_| vec![0u8; RAM_SIZE / 8]),
            dev_touch: false,
            ldt_dirty: true,
            wide: None,
        }
    }

    #[inline]
    pub fn time_at(&self, icount: u64) -> u64 {
        self.slice_t0 + (icount - self.slice_i0) * nsi()
    }

    pub fn sb_update(&mut self, now: u64) {
        let ram: &[u8] = &self.ram[..];
        self.sb.update(now, &mut self.dma, ram);
        self.sync_irqs();
    }
    fn gus_dma(&mut self) {
        if let Some(g) = self.gus.as_mut() {
            let ram: &[u8] = &self.ram[..];
            g.do_dma(&mut self.dma, ram);
        }
    }

    /// Propagate device interrupt requests to the PIC immediately.
    pub fn sync_irqs(&mut self) {
        if let Some(g) = self.gus.as_mut() {
            if g.raise_irq {
                g.raise_irq = false;
                let irq = g.irq;
                self.pic.raise(irq);
            }
        }
        if self.sb.raise_irq {
            self.sb.raise_irq = false;
            let irq = self.sb.irq;
            self.pic.raise(irq);
        }
    }

    // ---- selectors ----
    pub fn alloc_selectors(&mut self, n: usize) -> Option<u16> {
        // find n consecutive free entries (start at index 16 to keep low ones reserved)
        let mut i = 16;
        while i + n <= LDT_SIZE {
            if (i..i + n).all(|k| self.ldt[k].is_none()) {
                self.ldt_dirty = true;
                for k in i..i + n {
                    self.ldt[k] = Some(Descriptor { present: true, writable: true, ..Default::default() });
                }
                return Some(((i as u16) << 3) | 7);
            }
            i += 1;
        }
        None
    }
    #[inline]
    pub fn dirty(&mut self, a: u32, len: u32) {
        if let Some(w) = self.wlog.as_mut() {
            w.push((a, len));
        }
    }
    pub fn set_desc(&mut self, sel: u16, d: Descriptor) {
        self.ldt_dirty = true;
        self.ldt[(sel >> 3) as usize] = Some(d);
    }
    pub fn desc(&self, sel: u16) -> Option<Descriptor> {
        self.ldt.get((sel >> 3) as usize).copied().flatten()
    }
    pub fn desc_mut(&mut self, sel: u16) -> Option<&mut Descriptor> {
        self.ldt_dirty = true;
        self.ldt.get_mut((sel >> 3) as usize).and_then(|d| d.as_mut())
    }
    pub fn free_selector(&mut self, sel: u16) {
        self.ldt_dirty = true;
        if let Some(e) = self.ldt.get_mut((sel >> 3) as usize) {
            *e = None;
        }
    }
    pub fn data_sel(&mut self, base: u32, limit: u32) -> u16 {
        let s = self.alloc_selectors(1).expect("out of selectors");
        self.set_desc(s, Descriptor { base, limit, code: false, writable: true, big: false, present: true });
        s
    }
    pub fn sel_base(&self, sel: u16) -> u32 {
        self.desc(sel).map(|d| d.base).unwrap_or(0)
    }
    /// Linear address for selector:offset.
    pub fn lin(&self, sel: u16, off: u32) -> u32 {
        self.sel_base(sel).wrapping_add(off)
    }

    // ---- raw memory helpers for HLE ----
    pub fn read_bytes(&mut self, lin: u32, n: usize) -> Vec<u8> {
        (0..n).map(|i| self.rd8(lin + i as u32)).collect()
    }
    pub fn write_bytes(&mut self, lin: u32, data: &[u8]) {
        for (i, b) in data.iter().enumerate() {
            self.wr8(lin + i as u32, *b);
        }
    }
    pub fn read_cstr(&mut self, lin: u32) -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..512 {
            let b = self.rd8(lin + i);
            if b == 0 {
                break;
            }
            v.push(b);
        }
        v
    }

    #[inline(always)]
    fn is_vga(a: u32) -> bool {
        a.wrapping_sub(0xA0000) < 0x20000
    }
}

impl Hw {
    /// a byte the extracted game data does not contain: stop with a message
    #[cold]
    fn gone_hit(&self, a: u32, what: &str) -> ! {
        eprintln!("This part of the game still needs the original JAZZ.EXE: it {what} removed byte {a:#x} of the original code.\nRun with the game directory's JAZZ.EXE present (and without --data).");
        crate::app::die(3)
    }
    #[inline(always)]
    fn check_gone(&self, a: u32, n: usize, what: &str) {
        if let Some(g) = self.gone.as_ref() {
            for i in a as usize..a as usize + n {
                let i = i & RAM_MASK;
                if g[i / 8] >> (i & 7) & 1 != 0 {
                    self.gone_hit(i as u32, what);
                }
            }
        }
    }
}

impl Bus for Hw {
    #[inline(always)]
    fn rd8(&mut self, a: u32) -> u8 {
        self.check_gone(a, 1, "read");
        if let Some(r) = self.rmap.as_mut() {
            let i = a as usize & RAM_MASK;
            r[i / 8] |= 1 << (i & 7);
        }
        if Self::is_vga(a) {
            if let Some(v) = self.vga.mem_read(a) {
                self.dev_touch = true;
                return v;
            }
        }
        self.ram[a as usize & RAM_MASK]
    }
    #[inline(always)]
    fn fetch8(&mut self, a: u32) -> u8 {
        self.check_gone(a, 1, "executed");
        self.ram[a as usize & RAM_MASK]
    }
    #[inline(always)]
    fn fetch16(&mut self, a: u32) -> u16 {
        self.check_gone(a, 2, "executed");
        let i = a as usize & RAM_MASK;
        if i + 1 < RAM_SIZE { u16::from_le_bytes([self.ram[i], self.ram[i + 1]]) } else { 0 }
    }
    #[inline(always)]
    fn wr8(&mut self, a: u32, v: u8) {
        if let Some(g) = self.gone.as_mut() {
            let i = a as usize & RAM_MASK;
            g[i / 8] &= !(1 << (i & 7));
        }
        self.writes += 1;
        if a > self.write_hi {
            self.write_hi = a;
        }
        watch_write(a, 1, v as u32);
        if Self::is_vga(a) && self.vga.mem_write(a, v) {
            self.dev_touch = true;
            return;
        }
        if let Some(w) = self.wlog.as_mut() {
            w.push((a, 1));
        }
        self.ram[a as usize & RAM_MASK] = v;
    }
    #[inline]
    fn rd16(&mut self, a: u32) -> u16 {
        let i = a as usize;
        if !Self::is_vga(a) && !Self::is_vga(a + 1) && i + 1 < RAM_SIZE {
            self.check_gone(a, 2, "read");
            if let Some(r) = self.rmap.as_mut() {
                for j in i..i + 2 {
                    r[j / 8] |= 1 << (j & 7);
                }
            }
            return u16::from_le_bytes([self.ram[i], self.ram[i + 1]]);
        }
        self.rd8(a) as u16 | (self.rd8(a.wrapping_add(1)) as u16) << 8
    }
    #[inline]
    fn wr16(&mut self, a: u32, v: u16) {
        if let Some(g) = self.gone.as_mut() {
            for i in a as usize..a as usize + 2 {
                let i = i & RAM_MASK;
                g[i / 8] &= !(1 << (i & 7));
            }
        }
        self.writes += 1;
        if a + 1 > self.write_hi {
            self.write_hi = a + 1;
        }
        watch_write(a, 2, v as u32);
        let i = a as usize;
        if !Self::is_vga(a) && !Self::is_vga(a + 1) && i + 1 < RAM_SIZE {
            if let Some(w) = self.wlog.as_mut() {
                w.push((a, 2));
            }
            self.ram[i..i + 2].copy_from_slice(&v.to_le_bytes());
            return;
        }
        self.wr8(a, v as u8);
        self.wr8(a.wrapping_add(1), (v >> 8) as u8);
    }
    #[inline]
    fn rd32(&mut self, a: u32) -> u32 {
        let i = a as usize;
        if !Self::is_vga(a) && !Self::is_vga(a + 3) && i + 3 < RAM_SIZE {
            self.check_gone(a, 4, "read");
            if let Some(r) = self.rmap.as_mut() {
                for j in i..i + 4 {
                    r[j / 8] |= 1 << (j & 7);
                }
            }
            return u32::from_le_bytes([self.ram[i], self.ram[i + 1], self.ram[i + 2], self.ram[i + 3]]);
        }
        self.rd16(a) as u32 | (self.rd16(a.wrapping_add(2)) as u32) << 16
    }
    #[inline]
    fn wr32(&mut self, a: u32, v: u32) {
        self.writes += 1;
        if a + 3 > self.write_hi {
            self.write_hi = a + 3;
        }
        let i = a as usize;
        if !Self::is_vga(a) && !Self::is_vga(a + 3) && i + 3 < RAM_SIZE {
            if let Some(w) = self.wlog.as_mut() {
                w.push((a, 4));
            }
            self.ram[i..i + 4].copy_from_slice(&v.to_le_bytes());
            return;
        }
        self.wr16(a, v as u16);
        self.wr16(a.wrapping_add(2), (v >> 16) as u16);
    }

    fn port_in(&mut self, port: u16, size: u8, icount: u64) -> u32 {
        if size == 16 {
            return self.port_in(port, 8, icount) | self.port_in(port + 1, 8, icount) << 8;
        }
        if size == 32 {
            return self.port_in(port, 16, icount) | self.port_in(port + 2, 16, icount) << 16;
        }
        self.ios += 1;
        let now = self.time_at(icount);
        let v = match port {
            0x20 | 0x21 | 0xA0 | 0xA1 => self.pic.read(port),
            0x40..=0x43 => self.pit.read(port, now),
            0x60 => self.kbd.read_data(now),
            0x61 => {
                // bit 4 toggles with DRAM refresh (~15us), bit 5 = PIT ch2 output
                let refresh = ((now / 15_085) & 1) as u8;
                (self.port61 & 0x0F) | (refresh << 4) | ((self.pit.ch2_out(now) as u8) << 5)
            }
            0x64 => self.kbd.read_status(),
            0x201 if !self.joy_present => 0xFF,
            0x201 => {
                let mut v = self.joy_buttons & 0xF0;
                for i in 0..4 {
                    if now < self.joy_fire_time + self.joy_axes[i] {
                        v |= 1 << i;
                    }
                }
                v
            }
            0x3C0..=0x3DF => self.vga.port_in(port, now),
            p if self.gus.as_ref().map_or(false, |g| g.handles(p)) => {
                let v = self.gus.as_mut().unwrap().read(p, now);
                self.sync_irqs();
                v
            }
            p if self.sb.handles(p) => {
                self.sb_update(now);
                self.sb.read(p)
            }
            0x00..=0x0F | 0x80..=0x8F | 0xC0..=0xDF => {
                self.sb_update(now);
                self.dma.read(port)
            }
            _ => {
                *self.unknown_ports.entry(port).or_default() += 1;
                0xFF
            }
        };
        if self.trace_io {
            eprintln!("IN  {:04x} -> {:02x}", port, v);
        }
        v as u32
    }

    fn port_out(&mut self, port: u16, v: u32, size: u8, icount: u64) {
        if size == 16 {
            self.port_out(port, v & 0xFF, 8, icount);
            self.port_out(port + 1, (v >> 8) & 0xFF, 8, icount);
            return;
        }
        if size == 32 {
            self.port_out(port, v & 0xFFFF, 16, icount);
            self.port_out(port + 2, v >> 16, 16, icount);
            return;
        }
        let v = v as u8;
        if self.trace_io {
            eprintln!("OUT {:04x} <- {:02x}", port, v);
        }
        self.ios += 1;
        let now = self.time_at(icount);
        match port {
            0x20 | 0x21 | 0xA0 | 0xA1 => self.pic.write(port, v),
            0x40..=0x43 => {
                if port == 0x42 || (port == 0x43 && v >> 6 == 2) {
                    self.speaker.update(now, self.port61, &self.pit);
                }
                self.pit.write(port, v, now)
            }
            0x61 => {
                self.speaker.update(now, self.port61, &self.pit);
                self.port61 = v;
            }
            0x64 => {}
            0x201 => self.joy_fire_time = now,
            0x3C0..=0x3DF => {
                if port == 0x3C0 && self.vga.attr_data_reg() == Some(0x13) {
                    if let Some(t) = self.wide.as_mut() {
                        crate::wide::capture(t, &self.ram[..], self.vga.crtc_start(), self.vga.frame_count);
                    }
                }
                self.vga.port_out(port, v, now)
            }
            p if self.gus.as_ref().map_or(false, |g| g.handles(p)) => {
                self.gus.as_mut().unwrap().write(p, v, now);
                self.gus_dma();
                self.sync_irqs();
            }
            p if self.sb.handles(p) => {
                self.sb_update(now);
                self.sb.write(p, v, now);
                self.sync_irqs();
            }
            0x00..=0x0F | 0x81..=0x8F | 0xC0..=0xDF => {
                self.sb_update(now);
                self.dma.write(port, v);
                self.gus_dma();
            }
            0x80 => {} // POST/delay port
            _ => {
                *self.unknown_ports.entry(port).or_default() += 1;
            }
        }
    }

    fn descriptor(&self, sel: u16) -> Option<Descriptor> {
        self.desc(sel)
    }
    #[inline]
    fn irq_line(&self) -> bool {
        self.pic.line()
    }
    fn int_vector(&self, n: u8) -> (u16, u32) {
        self.pm_vec[n as usize]
    }
}

pub struct Machine {
    pub cpu: Cpu,
    pub hw: Hw,
    pub hle: crate::hle::Hle,
    pub exited: Option<u8>,
    pub slices: u64,
    pub skipped: u64,
    pub last_clean: bool,
    pub irqs: u64,
    pub profile: Option<std::collections::HashMap<(u16, u32), u64>>,
    pub evlog: Option<std::io::BufWriter<std::fs::File>>,
    pub noskip: bool,
    pub probe_hits: u64,
    pub last_probe_t: u64,
    /// set when a probe was hit; run_until returns early so the caller can act
    pub probe_stop: bool,
    /// end of a bounded (headless) run: nested Rust->original calls stop here
    pub deadline: u64,
    pub on_probe: Option<Box<dyn FnMut(&mut Machine)>>,
    /// Interactive front end: called about every millisecond of virtual
    /// time from inside `run_until` (so also during Rust->original nested
    /// calls) to handle input, audio, video and real-time pacing. Returns
    /// true when the user quits.
    pub pump: Option<Box<dyn FnMut(&mut Machine) -> bool>>,
    pub next_pump: u64,
    /// the VGA frame the pump last saw: a new frame runs it at once, so the
    /// window shows each frame at its emulated retrace time (as DOSBox does)
    pub pump_frame: u64,
    /// longest virtual time between pump calls (ns)
    pub pump_ns: u64,
    /// headless replay: feeds due input events while a Rust routine runs
    /// original code nested (the top-level loop feeds them otherwise)
    pub feeder: Option<Box<dyn FnMut(&mut Machine)>>,
    /// due time of the next replay event while the feeder is active
    /// (slices end there, as the top-level loop's do)
    pub next_input: u64,
    /// the user closed the front end
    pub quit: bool,
    /// state of the routine replacements (the game port's PortState; the
    /// emulator only stores it)
    pub port: Option<Box<dyn std::any::Any>>,
    /// handler for the replacement traps (HLE ids >= hle::ID_PORT and
    /// hle::ID_PORT_RET); None in the plain emulator
    pub trap: Option<fn(&mut Machine, u16) -> Result<(), String>>,
    /// debug callback at each scheduler slice (JAZZ_WATCH)
    pub watch: Option<fn(&mut Machine, &str)>,
    /// add-ons run at program start, logic frames and level loads (mods,
    /// Jazz 2 special moves), in order
    pub exts: Vec<Box<dyn Extension>>,
}

/// An add-on driven by the emulator's checkpoints.
pub trait Extension {
    fn on_start(&mut self, _m: &mut Machine) {}
    fn on_frame(&mut self, _m: &mut Machine) {}
    fn on_level(&mut self, _m: &mut Machine, _world: i64, _level: i64) {}
}

impl Machine {
    /// Run `f` on every extension (taken out while it runs).
    pub fn each_ext(&mut self, mut f: impl FnMut(&mut dyn Extension, &mut Machine)) {
        let mut v = std::mem::take(&mut self.exts);
        for e in v.iter_mut() {
            f(e.as_mut(), self);
        }
        v.append(&mut self.exts);
        self.exts = v;
    }

    /// Run exactly one scheduler slice of one instruction (lockstep use).
    pub fn single_step(&mut self, until: u64) -> Result<(), String> {
        self.run_until(until)
    }

    /// Run until virtual time reaches `until` ns (or the program exits).
    pub fn run_until(&mut self, until: u64) -> Result<(), String> {
        self.probe_stop = false;
        while self.hw.now < until && self.exited.is_none() && !self.probe_stop && !self.quit {
            if crate::dlog::ON.load(std::sync::atomic::Ordering::Relaxed) {
                crate::dlog::slice(self.hw.now, self.cpu.sreg[crate::cpu::CS], self.cpu.eip);
            }
            if let Some(w) = self.watch {
                w(self, "slice");
            }
            if self.pump_due() {
                break;
            }
            if let Some(mut f) = self.feeder.take() {
                f(self);
                self.feeder = Some(f);
            }
            // deliver pending hardware interrupts
            self.service_events();
            if self.cpu.getf(crate::cpu::IF) && !self.cpu.int_shadow {
                self.deliver_irq()?;
            }
            let next = self.next_event().min(until).min(self.next_input);
            if self.hle.idle {
                // BIOS/DOS wait with nothing to do: advance to the next event as
                // if the re-executed trap instruction had spun until then.
                self.hle.idle = false;
                if !self.noskip && next > self.hw.now + nsi() {
                    let k = (next - self.hw.now) / nsi();
                    self.cpu.icount += k;
                    self.hw.now += k * nsi();
                    self.skipped += k;
                    continue;
                }
            }
            self.hw.slice_t0 = self.hw.now;
            self.hw.slice_i0 = self.cpu.icount;
            if !self.noskip && self.poll_skip(next) {
                continue;
            }
            if !self.noskip && self.last_clean && self.spin_skip(next)? {
                continue;
            }
            // re-base the slice (the probe may have executed instructions)
            self.hw.slice_t0 = self.hw.now;
            self.hw.slice_i0 = self.cpu.icount;
            let budget = ((next.saturating_sub(self.hw.now)) / nsi()).clamp(1, 2000) as u32;
            self.slices += 1;
            if let Some(p) = self.profile.as_mut() {
                *p.entry((self.cpu.sreg[crate::cpu::CS], self.cpu.eip)).or_default() += 1;
            }
            let before = self.cpu.icount;
            let (w0, io0) = (self.hw.writes, self.hw.ios);
            let mut left = budget as u64;
            let mut hle_calls = 0;
            loop {
                let exit = match self.trap_at_ip() {
                    Some(id) => id,
                    None => self.cpu.run(&mut self.hw, left as u32),
                };
                let ran = self.cpu.icount - before;
                let is_hle = matches!(exit, Exit::Hle(_) | Exit::Irq | Exit::Probe);
                self.hw.now = self.hw.slice_t0 + ran * nsi();
                self.handle_exit(exit, next)?;
                // a Rust routine may have spent time (busy-wait spin_until)
                self.hw.now = self.hw.time_at(self.cpu.icount);
                // HLE services continue inside the slice (device time stays exact)
                if is_hle && !self.hle.idle && !self.probe_stop && self.exited.is_none() && ran < budget as u64 && hle_calls < 64 {
                    hle_calls += 1;
                    left = budget as u64 - ran;
                    continue;
                }
                break;
            }
            self.last_clean = self.hw.writes == w0 && self.hw.ios == io0;
        }
        Ok(())
    }

    /// With the port attached: CS:IP at an emulator trap (`F1 id`, nothing
    /// else to do before it) is taken as the CPU would take it (one
    /// instruction: EIP past the id, Exit::Hle) without stepping the CPU.
    fn trap_at_ip(&mut self) -> Option<Exit> {
        if self.trap.is_none() || self.cpu.halted || self.cpu.cs_big {
            return None;
        }
        let a = self.cpu.sbase[crate::cpu::CS].wrapping_add(self.cpu.eip);
        if self.cpu.probe != 0 && a == self.cpu.probe {
            return None;
        }
        let a = a as usize;
        if a + 3 > self.hw.ram.len() || self.hw.ram[a] != 0xF1 {
            return None;
        }
        let id = u16::from_le_bytes([self.hw.ram[a + 1], self.hw.ram[a + 2]]);
        self.cpu.int_shadow = false;
        self.cpu.start_eip = self.cpu.eip;
        self.cpu.eip = self.cpu.eip.wrapping_add(3);
        self.cpu.icount += 1;
        Some(Exit::Hle(id))
    }

    /// Fast-forward exact VGA status polling loops (see module docs). Returns
    /// true if time was advanced. Semantically identical to executing the
    /// skipped iterations: they only re-read an unchanging status port.
    fn poll_skip(&mut self, next: u64) -> bool {
        let cs = self.cpu.sbase[crate::cpu::CS];
        if self.cpu.cs_big {
            return false;
        }
        let ip = self.cpu.eip;
        let a = cs.wrapping_add(ip) as usize & crate::machine::RAM_MASK;
        let b = &self.hw.ram[a..a + 8];
        // A: mov dx,3DA; in al,dx; test al,m; jcc -8   (4 insns)
        // B: in al,dx; test al,m; jcc -5              (3 insns, dx==3DA)
        let (mask, jcc, n) = if b[0] == 0xBA && b[1] == 0xDA && b[2] == 0x03 && b[3] == 0xEC && b[4] == 0xA8 && (b[6] == 0x74 || b[6] == 0x75) && b[7] == 0xF8 {
            (b[5], b[6], 4u64)
        } else if b[0] == 0xEC && b[1] == 0xA8 && (b[3] == 0x74 || b[3] == 0x75) && b[4] == 0xFB && self.cpu.dx() == 0x3DA {
            (b[2], b[3], 3u64)
        } else {
            return false;
        };
        let now = self.hw.now;
        let st = self.hw.vga.peek_status(now) & mask;
        // loop continues while (st==0 for JZ) / (st!=0 for JNZ)
        let continues = if jcc == 0x74 { st == 0 } else { st != 0 };
        if !continues {
            return false;
        }
        let change = self.hw.vga.next_status_change(now, mask);
        let limit = change.min(next);
        let iter_ns = n * nsi();
        // keep a margin of 2 iterations so the transition is executed normally
        let k = (limit.saturating_sub(now) / iter_ns).saturating_sub(2);
        if k == 0 {
            return false;
        }
        self.cpu.icount += k * n;
        self.hw.now += k * iter_ns;
        self.skipped += k * n;
        true
    }

    /// Generic exact idle detection: probe one loop iteration; if the CPU comes
    /// back to the same EIP with identical architectural state and performed no
    /// memory writes or I/O, every further iteration is identical until an
    /// external event, so whole iterations can be accounted without executing.
    fn spin_skip(&mut self, next: u64) -> Result<bool, String> {
        if self.hw.now + 64 * nsi() >= next {
            return Ok(false);
        }
        let snap_r = self.cpu.r;
        let snap_f = self.cpu.flags;
        let snap_s = self.cpu.sreg;
        let (w0, io0) = (self.hw.writes, self.hw.ios);
        let start = (self.cpu.sreg[crate::cpu::CS], self.cpu.eip);
        let mut len = 0u64;
        let mut back = false;
        let mut exit = None;
        for _ in 0..12 {
            let r = self.cpu.step(&mut self.hw);
            len += 1;
            match r {
                Ok(None) => {}
                Ok(Some(e)) => {
                    exit = Some(e);
                    break;
                }
                Err(f) => {
                    self.cpu.eip = self.cpu.start_eip;
                    exit = Some(Exit::Fault(f));
                    break;
                }
            }
            if self.cpu.flags & crate::cpu::IF != 0 && !self.cpu.int_shadow && crate::cpu::Bus::irq_line(&self.hw) {
                exit = Some(Exit::Irq);
                break;
            }
            if (self.cpu.sreg[crate::cpu::CS], self.cpu.eip) == start {
                back = true;
                break;
            }
        }
        // the probe really executed these instructions
        self.hw.now += len * nsi();
        if let Some(e) = exit {
            self.handle_exit(e, next)?;
            return Ok(true);
        }
        let same = back
            && self.hw.writes == w0
            && self.hw.ios == io0
            && self.cpu.r == snap_r
            && self.cpu.flags == snap_f
            && self.cpu.sreg == snap_s;
        if !same {
            return Ok(false);
        }
        {
            let iter_ns = len * nsi();
            let k = (next.saturating_sub(self.hw.now) / iter_ns).saturating_sub(1);
            self.cpu.icount += k * len;
            self.hw.now += k * iter_ns;
            self.skipped += k * len;
        }
        Ok(true)
    }

    /// Hash of the complete emulated state (RAM, VGA, CPU, time).
    pub fn state_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        let mut eat = |b: &[u8]| {
            for c in b.chunks(8) {
                let mut w = [0u8; 8];
                w[..c.len()].copy_from_slice(c);
                h = (h ^ u64::from_le_bytes(w)).wrapping_mul(0x100000001b3);
            }
        };
        eat(&self.hw.ram[..]);
        for p in &self.hw.vga.planes {
            eat(p);
        }
        for d in &self.hw.vga.dac {
            eat(d);
        }
        for r in &self.cpu.r {
            eat(&r.to_le_bytes());
        }
        eat(&self.cpu.eip.to_le_bytes());
        eat(&self.cpu.flags.to_le_bytes());
        eat(&self.cpu.icount.to_le_bytes());
        eat(&self.hw.now.to_le_bytes());
        h
    }

    /// Phase 2: the device side of a wait done in Rust (no emulated loop).
    /// Advances virtual time by whole polls of `iter` instructions, up to
    /// the next device event, input or `limit` (the waited condition's own
    /// next change), at least one poll; then feeds input and services the
    /// devices, as run_until does between slices. Returns the vector of an
    /// interrupt to take now (IF set and one pending, acknowledged).
    /// Run the front end's pump (input, real-time pacing, audio, video)
    /// when it is due. Returns true when it asked to quit (`self.quit`).
    /// Called at every slice and from the Rust paths that advance time
    /// without slices (waits, direct routines): with every routine in Rust
    /// the program can run for its whole life inside one slice.
    pub fn pump_due(&mut self) -> bool {
        if self.hw.now >= self.next_pump || (self.pump.is_some() && self.hw.vga.frame_count != self.pump_frame) {
            if let Some(mut p) = self.pump.take() {
                self.next_pump = self.hw.now + self.pump_ns;
                self.pump_frame = self.hw.vga.frame_count;
                if p(self) {
                    self.quit = true;
                }
                self.pump = Some(p);
            }
        }
        self.quit
    }

    pub fn wait_advance(&mut self, iter: u64, limit: u64) -> Option<u8> {
        self.hw.now = self.hw.time_at(self.cpu.icount);
        let next = self.next_event().min(self.next_input).min(limit).min(if self.pump.is_some() { self.next_pump } else { u64::MAX });
        let iter_ns = iter.max(1) * nsi();
        let k = (next.saturating_sub(self.hw.now) / iter_ns).max(1);
        self.cpu.icount += k * iter.max(1);
        self.hw.now = self.hw.time_at(self.cpu.icount);
        if let Some(mut f) = self.feeder.take() {
            f(self);
            self.feeder = Some(f);
        }
        self.service_events();
        self.pump_due();
        if self.cpu.getf(crate::cpu::IF) {
            let v = self.hw.pic.ack();
            if v.is_some() {
                self.irqs += 1;
            }
            v
        } else {
            None
        }
    }

    /// What run_until does at the start of a slice (input feeder, device
    /// servicing), for code that continues in Rust where the CPU path would
    /// have ended a slice (a probe hit). Returns the vector of an interrupt
    /// to take now (IF set, not in an interrupt shadow), acknowledged.
    pub fn slice_boundary(&mut self) -> Option<u8> {
        self.hw.now = self.hw.time_at(self.cpu.icount);
        self.pump_due();
        if let Some(mut f) = self.feeder.take() {
            f(self);
            self.feeder = Some(f);
        }
        self.service_events();
        if self.cpu.getf(crate::cpu::IF) && !self.cpu.int_shadow {
            let v = self.hw.pic.ack();
            if v.is_some() {
                self.irqs += 1;
            }
            v
        } else {
            None
        }
    }

    fn deliver_irq(&mut self) -> Result<(), String> {
        if let Some(vec) = self.hw.pic.ack() {
            self.cpu.halted = false;
            self.irqs += 1;
            if let Some(w) = self.evlog.as_mut() {
                use std::io::Write;
                let _ = writeln!(w, "irq {:02x} ic={} t={} {:04x}:{:04x}", vec, self.cpu.icount, self.hw.time_at(self.cpu.icount), self.cpu.sreg[crate::cpu::CS], self.cpu.eip);
            }
            if let Err(f) = self.cpu.interrupt(&mut self.hw, vec) {
                return Err(format!("fault delivering irq vector {vec:#x}: {f:?}"));
            }
        }
        Ok(())
    }

    /// The logic-frame probe was reached: count the frame, let mods and the
    /// probe callback (logic hashes, pokes, test calls) run.
    pub fn probe_hit(&mut self) {
        self.each_ext(|e, m| e.on_frame(m));
        if let Some(t) = self.hw.wide.as_mut() {
            crate::wide::capture_list(t, &self.hw.ram[..]);
        }
        self.probe_hits += 1;
        // JAZZ_PTRACE=1: per level frame, the gun, its ammo, the player
        // (E184h x px, E188h y, E46Ch/E46Eh speed), E190h (boss dying
        // countdown), energy, every live class-8 and class-1Fh actor and the player's
        // box g3DCCh..g3DD2h, the live map objects of 48 (debug aid)
        static PTRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *PTRACE.get_or_init(|| std::env::var_os("JAZZ_PTRACE").is_some()) && self.hle.seg_bases.len() > 10 {
            let b = self.hle.seg_bases[10] as usize;
            let r = |o: usize| u16::from_le_bytes([self.hw.ram[b + o], self.hw.ram[b + o + 1]]);
            let mut boss = String::new();
            for i in 0..48usize {
                let o = 0xD55C + i * 0x2A;
                if self.hw.ram[b + 0xD52C + i] != 0 && self.hw.ram[b + o + 0x0A] == 8 {
                    boss += &format!(" b{}:hp{}x{}y{}", i, self.hw.ram[b + o + 9] as i8, r(o + 0x26) as i16, r(o + 0x28) as i16);
                }
                // water-level pickups (class 1Fh)
                if self.hw.ram[b + 0xD52C + i] != 0 && self.hw.ram[b + o + 0x0A] == 0x1F {
                    boss += &format!(" w{}:x{}y{}", i, r(o + 0x26) as i16, r(o + 0x28) as i16);
                }
            }
            // the player box g3DCC..g3DD2 (seg4:3b59: x in 4-pixel columns)
            let live = (0..48usize).filter(|&i| self.hw.ram[b + 0xD52C + i] != 0).count();
            let box_ = format!(" box {} {} {} {} live {}", r(0x3DCC) as i16, r(0x3DCE) as i16, r(0x3DD0) as i16, r(0x3DD2) as i16, live);
            eprintln!("PT {} t {} ab {:x} g {} am {} x {} y {} vx {} vy {} e190 {} e1c8 {} lv {} wl {}{}{}", self.probe_hits, self.hw.now / 1_000_000, r(0xE20A), self.hw.ram[b + 0xE42C], r(0xE234 + 2 * self.hw.ram[b + 0xE42C] as usize), r(0xE184) as i16, r(0xE188) as i16, r(0xE46C) as i16, r(0xE46E) as i16, r(0xE190) as i16, r(0xE1C8) as i16, r(0xE1C6) as i16, r(0xE180) as i16, boss, box_);
        }
        self.last_probe_t = self.hw.now;
        self.probe_stop = true;
        if let Some(cb) = self.on_probe.take() {
            let mut cb = cb;
            cb(self);
            self.on_probe = Some(cb);
        }
    }

    fn handle_exit(&mut self, exit: Exit, next: u64) -> Result<(), String> {
        match exit {
            Exit::Ok => {}
            Exit::Probe => self.probe_hit(),
            Exit::Irq => self.deliver_irq()?,
            Exit::Hle(id) => {
                if let Some(w) = self.evlog.as_mut() {
                    use std::io::Write;
                    let _ = writeln!(w, "hle {:04x} ic={} ax={:04x}", id, self.cpu.icount, self.cpu.ax());
                }
                crate::hle::dispatch(self, id)?;
                if let Some((w, l)) = self.hle.level_loaded.take() {
                    self.each_ext(|e, m| e.on_level(m, w, l));
                }
            }
            Exit::Halt => {
                self.hw.now = self.hw.now.max(next);
            }
            Exit::Fault(f) => {
                return Err(format!(
                    "CPU fault {:?} at {:04x}:{:04x}\n{}",
                    f,
                    self.cpu.sreg[crate::cpu::CS],
                    self.cpu.eip,
                    crate::debug::dump_regs(&self.cpu)
                ));
            }
        }
        Ok(())
    }

    fn next_event(&self) -> u64 {
        let mut t = self.hw.pit.next_irq_time(self.hw.now);
        t = t.min(self.hw.vga.next_event(self.hw.now));
        t = t.min(self.hw.sb.next_event());
        if let Some(g) = &self.hw.gus {
            t = t.min(g.next_event());
        }
        t = t.min(self.hw.kbd.next_event());
        t
    }

    fn service_events(&mut self) {
        let now = self.hw.now;
        if self.hw.pit.poll_irq(now) {
            self.hw.pic.raise(0);
        }
        if !self.hw.vga.graphics() && self.hw.vga.frame_due(now) {
            let t = &self.hw.ram[0xB8000..0xC0000];
            self.hw.vga.text.copy_from_slice(t);
        }
        self.hw.vga.update(now);
        self.hw.sb_update(now);
        if let Some(g) = self.hw.gus.as_mut() {
            g.update(now);
        }
        self.hw.sync_irqs();
        let p61 = self.hw.port61;
        self.hw.speaker.update(now, p61, &self.hw.pit);
        if self.hw.kbd.irq_pending(now) {
            self.hw.pic.raise(1);
        }
    }
}
