//! 80386 integer CPU interpreter (protected mode, segmented, no paging).
//!
//! Only what a DPMI ring-3 client can execute is implemented. Segment
//! descriptors are owned by the host (see `Bus::descriptor`). The opcode
//! `F1 lo hi` (ICEBP, unused by the game) is repurposed as a host trap: it
//! stops execution and reports the 16-bit id to the machine (HLE thunks).

pub const CF: u32 = 1 << 0;
pub const PF: u32 = 1 << 2;
pub const AF: u32 = 1 << 4;
pub const ZF: u32 = 1 << 6;
pub const SF: u32 = 1 << 7;
pub const TF: u32 = 1 << 8;
pub const IF: u32 = 1 << 9;
pub const DF: u32 = 1 << 10;
pub const OF: u32 = 1 << 11;
pub const FLAGS_WRITABLE: u32 = 0x0004_7FD5; // incl. IOPL, NT, AC (486)

pub const ES: usize = 0;
pub const CS: usize = 1;
pub const SS: usize = 2;
pub const DS: usize = 3;
pub const FS: usize = 4;
pub const GS: usize = 5;

pub const EAX: usize = 0;
pub const ECX: usize = 1;
pub const EDX: usize = 2;
pub const EBX: usize = 3;
pub const ESP: usize = 4;
pub const EBP: usize = 5;
pub const ESI: usize = 6;
pub const EDI: usize = 7;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Descriptor {
    pub base: u32,
    pub limit: u32,
    pub code: bool,
    pub writable: bool, // data: writable, code: readable
    pub big: bool,
    pub present: bool,
}

pub trait Bus {
    fn rd8(&mut self, a: u32) -> u8;
    fn wr8(&mut self, a: u32, v: u8);
    fn rd16(&mut self, a: u32) -> u16 {
        self.rd8(a) as u16 | (self.rd8(a.wrapping_add(1)) as u16) << 8
    }
    fn wr16(&mut self, a: u32, v: u16) {
        self.wr8(a, v as u8);
        self.wr8(a.wrapping_add(1), (v >> 8) as u8);
    }
    fn rd32(&mut self, a: u32) -> u32 {
        self.rd16(a) as u32 | (self.rd16(a.wrapping_add(2)) as u32) << 16
    }
    fn wr32(&mut self, a: u32, v: u32) {
        self.wr16(a, v as u16);
        self.wr16(a.wrapping_add(2), (v >> 16) as u16);
    }
    /// Instruction fetch (code never lives in device memory).
    fn fetch8(&mut self, a: u32) -> u8 {
        self.rd8(a)
    }
    #[inline(always)]
    fn fetch16(&mut self, a: u32) -> u16 {
        self.rd16(a)
    }
    /// Port I/O. `icount` is the CPU instruction counter (for exact device timing).
    fn port_in(&mut self, port: u16, size: u8, icount: u64) -> u32;
    fn port_out(&mut self, port: u16, v: u32, size: u8, icount: u64);
    /// True if the interrupt controller has a deliverable request.
    fn irq_line(&self) -> bool {
        false
    }
    /// Descriptor lookup for a selector (None => invalid / not present).
    fn descriptor(&self, sel: u16) -> Option<Descriptor>;
    /// Protected-mode interrupt vector (selector, offset) for INT n.
    fn int_vector(&self, n: u8) -> (u16, u32);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Executed the given number of instructions without incident.
    Ok,
    /// Host trap (F1 id) encountered; EIP points after the id.
    Hle(u16),
    /// A maskable interrupt is pending and IF=1 (checked after every instruction).
    Irq,
    /// Execution reached the probe address (instruction not yet executed).
    Probe,
    Halt,
    Fault(Fault),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    DivideError,
    InvalidOpcode(u32),
    GeneralProtection(u16),
    SegmentNotPresent(u16),
    Fpu(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rm {
    Reg(usize),
    Mem(u32), // linear address
}

/// Debug aid: CS:EIP of the instruction being executed (only when JAZZ_GUSLOG/trace is on).
pub static mut LAST_PC: (u16, u32) = (0, 0);

#[derive(Clone, Debug, Default)]
pub struct Cpu {
    pub r: [u32; 8],
    pub eip: u32,
    pub flags: u32,
    pub sreg: [u16; 6],
    pub sbase: [u32; 6],
    pub slimit: [u32; 6],
    pub cs_big: bool,
    pub ss_big: bool,
    pub icount: u64,
    /// instructions really executed (icount also counts skipped / waited time)
    pub executed: u64,
    pub halted: bool,
    /// Set by STI/MOV SS/POP SS: inhibit interrupts for one instruction.
    pub int_shadow: bool,
    /// real-address mode (segment base = selector << 4, IVT at 0)
    pub real: bool,
    /// linear-address probe: step() returns Exit::Probe before executing it
    pub probe: u32,
    pub probe_armed: bool,
    /// optional coverage: bitmap over linear addresses of executed instructions
    pub cov: Option<Vec<u8>>,
    /// optional log of indirect call targets (cs, ip)
    pub icalls: Option<std::collections::BTreeSet<(u16, u32, u16, u32)>>,
    // ---- per-instruction decode state ----
    op32: bool,
    ad32: bool,
    seg_ovr: Option<usize>,
    rep: u8, // 0, 0xF2, 0xF3
    pub start_eip: u32,
    modrm: u8,
    rm: Option<Rm>,
    ea_off: u32,
    ea_seg: usize,
}

#[inline]
fn mask(sz: u32) -> u32 {
    match sz {
        8 => 0xFF,
        16 => 0xFFFF,
        _ => 0xFFFF_FFFF,
    }
}
#[inline]
fn sign(sz: u32) -> u32 {
    1u32 << (sz - 1)
}
#[inline]
fn parity(v: u32) -> bool {
    PARITY[(v & 0xFF) as usize]
}

static PARITY: [bool; 256] = {
    let mut t = [false; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = (i as u8).count_ones() % 2 == 0;
        i += 1;
    }
    t
};

impl Cpu {
    pub fn new() -> Self {
        Cpu { flags: 0x0002 | IF, ..Default::default() }
    }

    // ------------------------------------------------------------------
    // register helpers
    #[inline(always)]
    pub fn get8(&self, i: usize) -> u8 {
        if i < 4 { self.r[i] as u8 } else { (self.r[i - 4] >> 8) as u8 }
    }
    #[inline(always)]
    pub fn set8(&mut self, i: usize, v: u8) {
        if i < 4 {
            self.r[i] = (self.r[i] & !0xFF) | v as u32;
        } else {
            self.r[i - 4] = (self.r[i - 4] & !0xFF00) | (v as u32) << 8;
        }
    }
    #[inline(always)]
    pub fn get16(&self, i: usize) -> u16 {
        self.r[i] as u16
    }
    #[inline(always)]
    pub fn set16(&mut self, i: usize, v: u16) {
        self.r[i] = (self.r[i] & 0xFFFF_0000) | v as u32;
    }
    #[inline(always)]
    pub fn getr(&self, i: usize, sz: u32) -> u32 {
        match sz {
            8 => self.get8(i) as u32,
            16 => self.get16(i) as u32,
            _ => self.r[i],
        }
    }
    #[inline(always)]
    pub fn setr(&mut self, i: usize, sz: u32, v: u32) {
        match sz {
            8 => self.set8(i, v as u8),
            16 => self.set16(i, v as u16),
            _ => self.r[i] = v,
        }
    }
    pub fn ax(&self) -> u16 { self.get16(EAX) }
    pub fn bx(&self) -> u16 { self.get16(EBX) }
    pub fn cx(&self) -> u16 { self.get16(ECX) }
    pub fn dx(&self) -> u16 { self.get16(EDX) }
    pub fn si(&self) -> u16 { self.get16(ESI) }
    pub fn di(&self) -> u16 { self.get16(EDI) }
    pub fn sp(&self) -> u16 { self.get16(ESP) }
    pub fn bp(&self) -> u16 { self.get16(EBP) }
    pub fn set_ax(&mut self, v: u16) { self.set16(EAX, v) }
    pub fn set_bx(&mut self, v: u16) { self.set16(EBX, v) }
    pub fn set_cx(&mut self, v: u16) { self.set16(ECX, v) }
    pub fn set_dx(&mut self, v: u16) { self.set16(EDX, v) }
    pub fn set_si(&mut self, v: u16) { self.set16(ESI, v) }
    pub fn set_di(&mut self, v: u16) { self.set16(EDI, v) }
    pub fn ah(&self) -> u8 { self.get8(4) }
    pub fn al(&self) -> u8 { self.get8(0) }
    pub fn bl(&self) -> u8 { self.get8(3) }
    pub fn bh(&self) -> u8 { self.get8(7) }
    pub fn cl(&self) -> u8 { self.get8(1) }
    pub fn dl(&self) -> u8 { self.get8(2) }
    pub fn set_al(&mut self, v: u8) { self.set8(0, v) }
    pub fn set_ah(&mut self, v: u8) { self.set8(4, v) }
    pub fn set_cf(&mut self, on: bool) { self.setf(CF, on) }
    #[inline(always)]
    pub fn setf(&mut self, f: u32, on: bool) {
        self.flags = (self.flags & !f) | (f & (on as u32).wrapping_neg());
    }
    #[inline(always)]
    pub fn getf(&self, f: u32) -> bool {
        self.flags & f != 0
    }

    /// Load a segment register (protected mode semantics, no privilege checks).
    pub fn load_seg<B: Bus + ?Sized>(&mut self, bus: &mut B, s: usize, sel: u16) -> Result<(), Fault> {
        if self.real {
            self.sreg[s] = sel;
            self.sbase[s] = (sel as u32) << 4;
            self.slimit[s] = 0xFFFF;
            if s == CS {
                self.cs_big = false;
            }
            if s == SS {
                self.ss_big = false;
            }
            return Ok(());
        }
        if sel & !3 == 0 {
            if s == CS || s == SS {
                return Err(Fault::GeneralProtection(sel));
            }
            self.sreg[s] = sel;
            self.sbase[s] = 0;
            self.slimit[s] = 0;
            return Ok(());
        }
        let d = bus.descriptor(sel).ok_or(Fault::GeneralProtection(sel))?;
        if !d.present {
            return Err(Fault::SegmentNotPresent(sel));
        }
        self.sreg[s] = sel;
        self.sbase[s] = d.base;
        self.slimit[s] = d.limit;
        if s == CS {
            self.cs_big = d.big;
        }
        if s == SS {
            self.ss_big = d.big;
        }
        Ok(())
    }

    /// Reload cached descriptors (after the host modifies a descriptor).
    pub fn refresh_segs<B: Bus + ?Sized>(&mut self, bus: &mut B) {
        if self.real {
            return;
        }
        for s in 0..6 {
            let sel = self.sreg[s];
            if sel & !3 != 0 {
                if let Some(d) = bus.descriptor(sel) {
                    self.sbase[s] = d.base;
                    self.slimit[s] = d.limit;
                    if s == CS { self.cs_big = d.big; }
                    if s == SS { self.ss_big = d.big; }
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // fetch
    #[inline(always)]
    fn fetch8<B: Bus + ?Sized>(&mut self, bus: &mut B) -> u8 {
        let v = bus.fetch8(self.sbase[CS].wrapping_add(self.eip));
        self.eip = if self.cs_big { self.eip.wrapping_add(1) } else { (self.eip + 1) & 0xFFFF };
        v
    }
    #[inline(always)]
    fn fetch16<B: Bus + ?Sized>(&mut self, bus: &mut B) -> u16 {
        if !self.cs_big && self.eip < 0xFFFF {
            let v = bus.fetch16(self.sbase[CS].wrapping_add(self.eip));
            self.eip += 2;
            return v;
        }
        let lo = self.fetch8(bus) as u16;
        lo | (self.fetch8(bus) as u16) << 8
    }
    #[inline(always)]
    fn fetch32<B: Bus + ?Sized>(&mut self, bus: &mut B) -> u32 {
        let lo = self.fetch16(bus) as u32;
        lo | (self.fetch16(bus) as u32) << 16
    }
    #[inline(always)]
    fn fetch_sz<B: Bus + ?Sized>(&mut self, bus: &mut B, sz: u32) -> u32 {
        match sz {
            8 => self.fetch8(bus) as u32,
            16 => self.fetch16(bus) as u32,
            _ => self.fetch32(bus),
        }
    }
    #[inline(always)]
    fn osz(&self) -> u32 {
        if self.op32 { 32 } else { 16 }
    }

    // ------------------------------------------------------------------
    // memory through segments
    #[inline(always)]
    pub fn lin(&self, s: usize, off: u32) -> u32 {
        self.sbase[s].wrapping_add(off)
    }
    #[inline(always)]
    fn rdm<B: Bus + ?Sized>(&self, bus: &mut B, a: u32, sz: u32) -> u32 {
        match sz {
            8 => bus.rd8(a) as u32,
            16 => bus.rd16(a) as u32,
            _ => bus.rd32(a),
        }
    }
    #[inline(always)]
    fn wrm<B: Bus + ?Sized>(&self, bus: &mut B, a: u32, sz: u32, v: u32) {
        match sz {
            8 => bus.wr8(a, v as u8),
            16 => bus.wr16(a, v as u16),
            _ => bus.wr32(a, v),
        }
    }

    // ------------------------------------------------------------------
    // stack
    #[inline(always)]
    fn spv(&self) -> u32 {
        if self.ss_big { self.r[ESP] } else { self.r[ESP] & 0xFFFF }
    }
    #[inline(always)]
    fn set_spv(&mut self, v: u32) {
        if self.ss_big { self.r[ESP] = v } else { self.set16(ESP, v as u16) }
    }
    #[inline(always)]
    pub fn push16<B: Bus + ?Sized>(&mut self, bus: &mut B, v: u16) {
        let sp = self.spv().wrapping_sub(2);
        self.set_spv(sp);
        let sp = self.spv();
        bus.wr16(self.lin(SS, sp), v);
    }
    pub fn push32<B: Bus + ?Sized>(&mut self, bus: &mut B, v: u32) {
        let sp = self.spv().wrapping_sub(4);
        self.set_spv(sp);
        let sp = self.spv();
        bus.wr32(self.lin(SS, sp), v);
    }
    #[inline(always)]
    pub fn pop16<B: Bus + ?Sized>(&mut self, bus: &mut B) -> u16 {
        let sp = self.spv();
        let v = bus.rd16(self.lin(SS, sp));
        self.set_spv(sp.wrapping_add(2));
        v
    }
    pub fn pop32<B: Bus + ?Sized>(&mut self, bus: &mut B) -> u32 {
        let sp = self.spv();
        let v = bus.rd32(self.lin(SS, sp));
        self.set_spv(sp.wrapping_add(4));
        v
    }
    #[inline(always)]
    fn push_sz<B: Bus + ?Sized>(&mut self, bus: &mut B, v: u32) {
        if self.op32 { self.push32(bus, v) } else { self.push16(bus, v as u16) }
    }
    #[inline(always)]
    fn pop_sz<B: Bus + ?Sized>(&mut self, bus: &mut B) -> u32 {
        if self.op32 { self.pop32(bus) } else { self.pop16(bus) as u32 }
    }
    /// Read a word at SS:SP+off (for HLE argument access).
    pub fn stack16<B: Bus + ?Sized>(&self, bus: &mut B, off: u32) -> u16 {
        bus.rd16(self.lin(SS, self.spv().wrapping_add(off)))
    }

    // ------------------------------------------------------------------
    // ModRM
    #[inline(always)]
    fn decode_modrm<B: Bus + ?Sized>(&mut self, bus: &mut B) {
        let m = self.fetch8(bus);
        self.modrm = m;
        let md = m >> 6;
        let rm = (m & 7) as usize;
        if md == 3 {
            self.rm = Some(Rm::Reg(rm));
            return;
        }
        let (off, defseg) = if !self.ad32 {
            let (base, seg) = match rm {
                0 => (self.get16(EBX).wrapping_add(self.get16(ESI)), DS),
                1 => (self.get16(EBX).wrapping_add(self.get16(EDI)), DS),
                2 => (self.get16(EBP).wrapping_add(self.get16(ESI)), SS),
                3 => (self.get16(EBP).wrapping_add(self.get16(EDI)), SS),
                4 => (self.get16(ESI), DS),
                5 => (self.get16(EDI), DS),
                6 => {
                    if md == 0 { (self.fetch16(bus), DS) } else { (self.get16(EBP), SS) }
                }
                _ => (self.get16(EBX), DS),
            };
            let disp = match md {
                1 => self.fetch8(bus) as i8 as i16 as u16,
                2 => self.fetch16(bus),
                _ => 0,
            };
            (base.wrapping_add(disp) as u32, seg)
        } else {
            let mut seg = DS;
            let base = if rm == 4 {
                let sib = self.fetch8(bus);
                let ss = sib >> 6;
                let idx = ((sib >> 3) & 7) as usize;
                let b = (sib & 7) as usize;
                let basev = if b == 5 && md == 0 {
                    self.fetch32(bus)
                } else {
                    if b == ESP || b == EBP { seg = SS; }
                    self.r[b]
                };
                let idxv = if idx == 4 { 0 } else { self.r[idx] << ss };
                basev.wrapping_add(idxv)
            } else if rm == 5 && md == 0 {
                self.fetch32(bus)
            } else {
                if rm == EBP { seg = SS; }
                self.r[rm]
            };
            let disp = match md {
                1 => self.fetch8(bus) as i8 as i32 as u32,
                2 => self.fetch32(bus),
                _ => 0,
            };
            (base.wrapping_add(disp), seg)
        };
        let s = self.seg_ovr.unwrap_or(defseg);
        self.ea_off = off;
        self.ea_seg = s;
        self.rm = Some(Rm::Mem(self.sbase[s].wrapping_add(off)));
    }
    #[inline(always)]
    fn reg_field(&self) -> usize {
        ((self.modrm >> 3) & 7) as usize
    }
    #[inline(always)]
    fn rd_rm<B: Bus + ?Sized>(&mut self, bus: &mut B, sz: u32) -> u32 {
        match self.rm.unwrap() {
            Rm::Reg(i) => self.getr(i, sz),
            Rm::Mem(a) => self.rdm(bus, a, sz),
        }
    }
    #[inline(always)]
    fn wr_rm<B: Bus + ?Sized>(&mut self, bus: &mut B, sz: u32, v: u32) {
        match self.rm.unwrap() {
            Rm::Reg(i) => self.setr(i, sz, v),
            Rm::Mem(a) => self.wrm(bus, a, sz, v),
        }
    }
    fn rm_addr(&self) -> Result<u32, Fault> {
        match self.rm.unwrap() {
            Rm::Mem(a) => Ok(a),
            Rm::Reg(_) => Err(Fault::InvalidOpcode(self.start_eip)),
        }
    }

    // ------------------------------------------------------------------
    // ALU with exact flags
    #[inline(always)]
    pub fn szp(&mut self, r: u32, sz: u32) {
        let r = r & mask(sz);
        self.setf(ZF, r == 0);
        self.setf(SF, r & sign(sz) != 0);
        self.setf(PF, parity(r));
    }
    #[inline(always)]
    pub fn add(&mut self, a: u32, b: u32, c: u32, sz: u32) -> u32 {
        let m = mask(sz);
        let full = a as u64 + b as u64 + c as u64;
        let r = (full as u32) & m;
        self.setf(CF, full > m as u64);
        self.setf(OF, ((a ^ r) & (b ^ r) & sign(sz)) != 0);
        self.setf(AF, ((a ^ b ^ r) & 0x10) != 0);
        self.szp(r, sz);
        r
    }
    #[inline(always)]
    /// SUB/CMP with exact flags (public for HLE/port code that must return flags).
    pub fn sub(&mut self, a: u32, b: u32, c: u32, sz: u32) -> u32 {
        let m = mask(sz);
        let r = a.wrapping_sub(b).wrapping_sub(c) & m;
        self.setf(CF, (b as u64 + c as u64) > a as u64);
        self.setf(OF, ((a ^ b) & (a ^ r) & sign(sz)) != 0);
        self.setf(AF, ((a ^ b ^ r) & 0x10) != 0);
        self.szp(r, sz);
        r
    }
    #[inline(always)]
    pub fn logic(&mut self, r: u32, sz: u32) -> u32 {
        let r = r & mask(sz);
        self.flags &= !(CF | OF | AF);
        self.szp(r, sz);
        r
    }
    #[inline(always)]
    pub fn alu(&mut self, op: u8, a: u32, b: u32, sz: u32) -> Option<u32> {
        let c = self.flags & CF;
        Some(match op & 7 {
            0 => self.add(a, b, 0, sz),
            1 => self.logic(a | b, sz),
            2 => self.add(a, b, c, sz),
            3 => self.sub(a, b, c, sz),
            4 => self.logic(a & b, sz),
            5 => self.sub(a, b, 0, sz),
            6 => self.logic(a ^ b, sz),
            _ => {
                self.sub(a, b, 0, sz);
                return None;
            }
        })
    }
    #[inline(always)]
    pub fn inc(&mut self, a: u32, sz: u32) -> u32 {
        let c = self.flags & CF;
        let r = self.add(a, 1, 0, sz);
        self.flags = (self.flags & !CF) | c;
        r
    }
    #[inline(always)]
    pub fn dec(&mut self, a: u32, sz: u32) -> u32 {
        let c = self.flags & CF;
        let r = self.sub(a, 1, 0, sz);
        self.flags = (self.flags & !CF) | c;
        r
    }

    /// Shift/rotate group (op = reg field). Count already read.
    pub fn shift(&mut self, op: usize, v: u32, cnt: u32, sz: u32) -> u32 {
        let cnt = cnt & 31;
        let m = mask(sz);
        let v = v & m;
        if cnt == 0 {
            return v;
        }
        let sb = sign(sz);
        match op {
            0 => {
                // ROL
                let c = cnt % sz;
                let r = if c == 0 { v } else { ((v << c) | (v >> (sz - c))) & m };
                self.setf(CF, r & 1 != 0);
                self.setf(OF, ((r & sb != 0) as u32 ^ (r & 1)) != 0);
                r
            }
            1 => {
                // ROR
                let c = cnt % sz;
                let r = if c == 0 { v } else { ((v >> c) | (v << (sz - c))) & m };
                self.setf(CF, r & sb != 0);
                self.setf(OF, ((r ^ (r << 1)) & sb) != 0);
                r
            }
            2 => {
                // RCL
                let c = cnt % (sz + 1);
                let mut r = v as u64;
                let mut cf = (self.flags & CF) as u64;
                for _ in 0..c {
                    let out = (r >> (sz - 1)) & 1;
                    r = ((r << 1) | cf) & m as u64;
                    cf = out;
                }
                let r = r as u32;
                self.setf(CF, cf != 0);
                self.setf(OF, ((r & sb != 0) as u64 ^ cf) != 0);
                r
            }
            3 => {
                // RCR
                let c = cnt % (sz + 1);
                let mut r = v as u64;
                let mut cf = (self.flags & CF) as u64;
                for _ in 0..c {
                    let out = r & 1;
                    r = (r >> 1) | (cf << (sz - 1));
                    cf = out;
                }
                let r = r as u32;
                self.setf(CF, cf != 0);
                self.setf(OF, ((r ^ (r << 1)) & sb) != 0);
                r
            }
            4 | 6 => {
                // SHL/SAL
                let r = ((v as u64) << cnt) as u64;
                let res = (r as u32) & m;
                self.setf(CF, if cnt <= sz { (r >> sz) & 1 != 0 } else { false });
                self.setf(OF, ((res & sb != 0) as u32 ^ self.flags & CF) != 0);
                self.setf(AF, false);
                self.szp(res, sz);
                res
            }
            5 => {
                // SHR
                let res = if cnt >= 32 { 0 } else { v >> cnt };
                self.setf(CF, if cnt <= sz { (v >> (cnt - 1)) & 1 != 0 } else { false });
                self.setf(OF, cnt == 1 && v & sb != 0);
                self.setf(AF, false);
                self.szp(res, sz);
                res
            }
            _ => {
                // SAR
                let sv = match sz {
                    8 => v as u8 as i8 as i32,
                    16 => v as u16 as i16 as i32,
                    _ => v as i32,
                };
                let c = cnt.min(31);
                let res = ((sv >> c) as u32) & m;
                self.setf(CF, ((sv >> (c - 1).min(31)) & 1) != 0);
                self.setf(OF, false);
                self.setf(AF, false);
                self.szp(res, sz);
                res
            }
        }
    }

    #[inline(always)]
    fn cond(&self, cc: u8) -> bool {
        let f = self.flags;
        let r = match cc >> 1 {
            0 => f & OF != 0,
            1 => f & CF != 0,
            2 => f & ZF != 0,
            3 => f & (CF | ZF) != 0,
            4 => f & SF != 0,
            5 => f & PF != 0,
            6 => ((f & SF) != 0) != ((f & OF) != 0),
            _ => (f & ZF != 0) || (((f & SF) != 0) != ((f & OF) != 0)),
        };
        r ^ (cc & 1 != 0)
    }

    // ------------------------------------------------------------------
    // control transfer helpers
    fn far_jump<B: Bus + ?Sized>(&mut self, bus: &mut B, sel: u16, off: u32) -> Result<(), Fault> {
        self.load_seg(bus, CS, sel)?;
        self.eip = if self.cs_big { off } else { off & 0xFFFF };
        Ok(())
    }

    /// Deliver an interrupt through the host vector table (pushes FLAGS, CS, IP).
    pub fn interrupt<B: Bus + ?Sized>(&mut self, bus: &mut B, n: u8) -> Result<(), Fault> {
        let (sel, off) = if self.real {
            let o = bus.rd16(n as u32 * 4) as u32;
            (bus.rd16(n as u32 * 4 + 2), o)
        } else {
            bus.int_vector(n)
        };
        let fl = self.flags;
        let big = self.cs_big; // 16-bit gate semantics for 16-bit clients
        if big {
            self.push32(bus, fl);
            self.push32(bus, self.sreg[CS] as u32);
            self.push32(bus, self.eip);
        } else {
            self.push16(bus, fl as u16);
            self.push16(bus, self.sreg[CS]);
            self.push16(bus, self.eip as u16);
        }
        self.flags &= !(IF | TF);
        self.far_jump(bus, sel, off)
    }

    fn string_count_reg(&self) -> u32 {
        if self.ad32 { self.r[ECX] } else { self.r[ECX] & 0xFFFF }
    }
    fn set_count_reg(&mut self, v: u32) {
        if self.ad32 { self.r[ECX] = v } else { self.set16(ECX, v as u16) }
    }
    fn idx(&self, r: usize) -> u32 {
        if self.ad32 { self.r[r] } else { self.r[r] & 0xFFFF }
    }
    fn adv(&mut self, r: usize, sz: u32) {
        let d = sz / 8;
        let v = if self.flags & DF != 0 { self.idx(r).wrapping_sub(d) } else { self.idx(r).wrapping_add(d) };
        if self.ad32 { self.r[r] = v } else { self.set16(r, v as u16) }
    }

    // ------------------------------------------------------------------
    /// Execute up to `n` instructions.
    pub fn run<B: Bus + ?Sized>(&mut self, bus: &mut B, n: u32) -> Exit {
        for _ in 0..n {
            if self.halted {
                return Exit::Halt;
            }
            match self.step(bus) {
                Ok(None) => {}
                Ok(Some(e)) => return e,
                Err(f) => {
                    self.eip = self.start_eip;
                    return Exit::Fault(f);
                }
            }
            if self.flags & IF != 0 && !self.int_shadow && bus.irq_line() {
                return Exit::Irq;
            }
        }
        Exit::Ok
    }

    /// Execute one instruction.
    pub fn step<B: Bus + ?Sized>(&mut self, bus: &mut B) -> Result<Option<Exit>, Fault> {
        if self.probe != 0 && self.sbase[CS].wrapping_add(self.eip) == self.probe {
            if self.probe_armed {
                self.probe_armed = false;
                return Ok(Some(Exit::Probe));
            }
            self.probe_armed = true; // pass this arrival, re-arm for the next
        }
        self.int_shadow = false;
        self.start_eip = self.eip;
        unsafe {
            LAST_PC = (self.sreg[CS], self.eip);
        }
        self.op32 = self.cs_big;
        self.ad32 = self.cs_big;
        self.seg_ovr = None;
        self.rep = 0;
        self.icount += 1;
        self.executed += 1;
        if let Some(c) = self.cov.as_mut() {
            let a = self.sbase[CS].wrapping_add(self.eip) as usize;
            if a / 8 < c.len() {
                c[a / 8] |= 1 << (a & 7);
            }
        }
        let mut op;
        loop {
            op = self.fetch8(bus);
            match op {
                0x26 => self.seg_ovr = Some(ES),
                0x2E => self.seg_ovr = Some(CS),
                0x36 => self.seg_ovr = Some(SS),
                0x3E => self.seg_ovr = Some(DS),
                0x64 => self.seg_ovr = Some(FS),
                0x65 => self.seg_ovr = Some(GS),
                0x66 => self.op32 = !self.cs_big,
                0x67 => self.ad32 = !self.cs_big,
                0xF0 => {}
                0xF2 | 0xF3 => self.rep = op,
                _ => break,
            }
        }
        self.exec(bus, op)
    }

    fn exec<B: Bus + ?Sized>(&mut self, bus: &mut B, op: u8) -> Result<Option<Exit>, Fault> {
        let osz = self.osz();
        match op {
            // ALU r/m, reg and reg, r/m and acc, imm
            0x00..=0x3F if op & 7 < 6 => {
                let aop = op >> 3;
                match op & 7 {
                    0 | 1 => {
                        let sz = if op & 1 == 0 { 8 } else { osz };
                        self.decode_modrm(bus);
                        let a = self.rd_rm(bus, sz);
                        let b = self.getr(self.reg_field(), sz);
                        if let Some(r) = self.alu(aop, a, b, sz) {
                            self.wr_rm(bus, sz, r);
                        }
                    }
                    2 | 3 => {
                        let sz = if op & 1 == 0 { 8 } else { osz };
                        self.decode_modrm(bus);
                        let b = self.rd_rm(bus, sz);
                        let reg = self.reg_field();
                        let a = self.getr(reg, sz);
                        if let Some(r) = self.alu(aop, a, b, sz) {
                            self.setr(reg, sz, r);
                        }
                    }
                    4 | 5 => {
                        let sz = if op & 1 == 0 { 8 } else { osz };
                        let b = self.fetch_sz(bus, sz);
                        let a = self.getr(EAX, sz);
                        if let Some(r) = self.alu(aop, a, b, sz) {
                            self.setr(EAX, sz, r);
                        }
                    }
                    _ => unreachable!(),
                }
            }
            0x06 => self.push_sz(bus, self.sreg[ES] as u32),
            0x07 => {
                let v = self.pop_sz(bus) as u16;
                self.load_seg(bus, ES, v)?
            }
            0x0E => self.push_sz(bus, self.sreg[CS] as u32),
            0x16 => self.push_sz(bus, self.sreg[SS] as u32),
            0x17 => {
                let v = self.pop_sz(bus) as u16;
                self.load_seg(bus, SS, v)?;
                self.int_shadow = true;
            }
            0x1E => self.push_sz(bus, self.sreg[DS] as u32),
            0x1F => {
                let v = self.pop_sz(bus) as u16;
                self.load_seg(bus, DS, v)?
            }
            0x0F => return self.exec_0f(bus),
            0x27 | 0x2F => {
                // DAA / DAS
                let old_al = self.al();
                let old_cf = self.getf(CF);
                let mut al = old_al;
                let sub = op == 0x2F;
                if (al & 0xF) > 9 || self.getf(AF) {
                    al = if sub { al.wrapping_sub(6) } else { al.wrapping_add(6) };
                    self.setf(AF, true);
                } else {
                    self.setf(AF, false);
                }
                if old_al > 0x99 || old_cf {
                    al = if sub { al.wrapping_sub(0x60) } else { al.wrapping_add(0x60) };
                    self.setf(CF, true);
                } else {
                    self.setf(CF, false);
                }
                self.set_al(al);
                self.szp(al as u32, 8);
            }
            0x37 | 0x3F => {
                // AAA / AAS
                if (self.al() & 0xF) > 9 || self.getf(AF) {
                    if op == 0x37 {
                        let ax = self.ax().wrapping_add(0x106);
                        self.set_ax(ax);
                    } else {
                        let al = self.al().wrapping_sub(6);
                        self.set_al(al);
                        let ah = self.ah().wrapping_sub(1);
                        self.set_ah(ah);
                    }
                    self.setf(AF, true);
                    self.setf(CF, true);
                } else {
                    self.setf(AF, false);
                    self.setf(CF, false);
                }
                let al = self.al() & 0xF;
                self.set_al(al);
            }
            0x40..=0x47 => {
                let r = (op & 7) as usize;
                let v = self.getr(r, osz);
                let v = self.inc(v, osz);
                self.setr(r, osz, v);
            }
            0x48..=0x4F => {
                let r = (op & 7) as usize;
                let v = self.getr(r, osz);
                let v = self.dec(v, osz);
                self.setr(r, osz, v);
            }
            0x50..=0x57 => {
                let v = self.getr((op & 7) as usize, osz);
                self.push_sz(bus, v);
            }
            0x58..=0x5F => {
                let v = self.pop_sz(bus);
                self.setr((op & 7) as usize, osz, v);
            }
            0x60 => {
                // PUSHA
                let sp = self.r[ESP];
                for i in 0..8 {
                    let v = if i == ESP { sp } else { self.r[i] };
                    self.push_sz(bus, v);
                }
            }
            0x61 => {
                for i in (0..8).rev() {
                    let v = self.pop_sz(bus);
                    if i != ESP {
                        self.setr(i, osz, v);
                    }
                }
            }
            0x62 => {
                // BOUND
                self.decode_modrm(bus);
                let a = self.rm_addr()?;
                let v = self.getr(self.reg_field(), osz);
                let (lo, hi, v) = if osz == 16 {
                    (bus.rd16(a) as i16 as i32, bus.rd16(a + 2) as i16 as i32, v as u16 as i16 as i32)
                } else {
                    (bus.rd32(a) as i32, bus.rd32(a + 4) as i32, v as i32)
                };
                if v < lo || v > hi {
                    return Err(Fault::GeneralProtection(0xB0));
                }
            }
            0x63 => {
                // ARPL
                self.decode_modrm(bus);
                let d = self.rd_rm(bus, 16);
                let s = self.getr(self.reg_field(), 16);
                if (d & 3) < (s & 3) {
                    self.wr_rm(bus, 16, (d & !3) | (s & 3));
                    self.setf(ZF, true);
                } else {
                    self.setf(ZF, false);
                }
            }
            0x68 => {
                let v = self.fetch_sz(bus, osz);
                self.push_sz(bus, v);
            }
            0x6A => {
                let v = self.fetch8(bus) as i8 as i32 as u32;
                self.push_sz(bus, v);
            }
            0x69 | 0x6B => {
                self.decode_modrm(bus);
                let a = self.rd_rm(bus, osz);
                let b = if op == 0x69 { self.fetch_sz(bus, osz) } else { self.fetch8(bus) as i8 as i32 as u32 };
                let r = self.imul2(a, b, osz);
                self.setr(self.reg_field(), osz, r);
            }
            0x6C..=0x6F => return self.string_op(bus, op).map(|_| None),
            0x70..=0x7F => {
                let d = self.fetch8(bus) as i8 as i32 as u32;
                if self.cond(op & 15) {
                    self.jump_rel(d);
                }
            }
            0x80..=0x83 => {
                let sz = if op == 0x80 || op == 0x82 { 8 } else { osz };
                self.decode_modrm(bus);
                let a = self.rd_rm(bus, sz);
                let b = if op == 0x83 { self.fetch8(bus) as i8 as i32 as u32 & mask(sz) } else { self.fetch_sz(bus, sz) };
                if let Some(r) = self.alu(self.reg_field() as u8, a, b, sz) {
                    self.wr_rm(bus, sz, r);
                }
            }
            0x84 | 0x85 => {
                let sz = if op == 0x84 { 8 } else { osz };
                self.decode_modrm(bus);
                let a = self.rd_rm(bus, sz);
                let b = self.getr(self.reg_field(), sz);
                self.logic(a & b, sz);
            }
            0x86 | 0x87 => {
                let sz = if op == 0x86 { 8 } else { osz };
                self.decode_modrm(bus);
                let a = self.rd_rm(bus, sz);
                let reg = self.reg_field();
                let b = self.getr(reg, sz);
                self.wr_rm(bus, sz, b);
                self.setr(reg, sz, a);
            }
            0x88..=0x8B => {
                let sz = if op & 1 == 0 { 8 } else { osz };
                self.decode_modrm(bus);
                let reg = self.reg_field();
                if op & 2 == 0 {
                    let v = self.getr(reg, sz);
                    self.wr_rm(bus, sz, v);
                } else {
                    let v = self.rd_rm(bus, sz);
                    self.setr(reg, sz, v);
                }
            }
            0x8C => {
                self.decode_modrm(bus);
                let v = self.sreg[self.reg_field()] as u32;
                match self.rm.unwrap() {
                    Rm::Reg(i) => self.setr(i, osz, v),
                    Rm::Mem(a) => bus.wr16(a, v as u16),
                }
            }
            0x8D => {
                self.decode_modrm(bus);
                self.rm_addr()?;
                let off = self.ea_off;
                self.setr(self.reg_field(), osz, off);
            }
            0x8E => {
                self.decode_modrm(bus);
                let v = self.rd_rm(bus, 16) as u16;
                let s = self.reg_field();
                if s == CS || s > GS {
                    return Err(Fault::InvalidOpcode(self.start_eip));
                }
                self.load_seg(bus, s, v)?;
                if s == SS {
                    self.int_shadow = true;
                }
            }
            0x8F => {
                // POP r/m: ESP incremented before EA calc
                let v = self.pop_sz(bus);
                self.decode_modrm(bus);
                self.wr_rm(bus, osz, v);
            }
            0x90 => {}
            0x91..=0x97 => {
                let r = (op & 7) as usize;
                let a = self.getr(EAX, osz);
                let b = self.getr(r, osz);
                self.setr(EAX, osz, b);
                self.setr(r, osz, a);
            }
            0x98 => {
                if osz == 16 {
                    let v = self.al() as i8 as i16 as u16;
                    self.set_ax(v);
                } else {
                    self.r[EAX] = self.ax() as i16 as i32 as u32;
                }
            }
            0x99 => {
                if osz == 16 {
                    let v = if self.ax() & 0x8000 != 0 { 0xFFFF } else { 0 };
                    self.set_dx(v);
                } else {
                    self.r[EDX] = if self.r[EAX] & 0x8000_0000 != 0 { 0xFFFF_FFFF } else { 0 };
                }
            }
            0x9A => {
                let off = self.fetch_sz(bus, osz);
                let sel = self.fetch16(bus);
                let (ocs, oip) = (self.sreg[CS], self.eip);
                self.far_jump(bus, sel, off)?;
                self.push_sz(bus, ocs as u32);
                self.push_sz(bus, oip);
            }
            0x9B => {} // FWAIT
            0x9C => {
                let f = (self.flags | 2) & if osz == 32 { 0x00FC_FFFF } else { 0xFFFF };
                self.push_sz(bus, f);
            }
            0x9D => {
                let v = self.pop_sz(bus);
                let mask = if osz == 32 { FLAGS_WRITABLE } else { FLAGS_WRITABLE & 0xFFFF };
                self.flags = (self.flags & !mask) | (v & mask) | 2;
            }
            0x9E => {
                let m = SF | ZF | AF | PF | CF;
                self.flags = (self.flags & !m) | (self.ah() as u32 & m);
            }
            0x9F => {
                let v = (self.flags & 0xD5) | 2;
                self.set_ah(v as u8);
            }
            0xA0..=0xA3 => {
                let sz = if op & 1 == 0 { 8 } else { osz };
                let off = if self.ad32 { self.fetch32(bus) } else { self.fetch16(bus) as u32 };
                let s = self.seg_ovr.unwrap_or(DS);
                let a = self.lin(s, off);
                if op < 0xA2 {
                    let v = self.rdm(bus, a, sz);
                    self.setr(EAX, sz, v);
                } else {
                    let v = self.getr(EAX, sz);
                    self.wrm(bus, a, sz, v);
                }
            }
            0xA4..=0xA7 | 0xAA..=0xAF => return self.string_op(bus, op).map(|_| None),
            0xA8 | 0xA9 => {
                let sz = if op == 0xA8 { 8 } else { osz };
                let b = self.fetch_sz(bus, sz);
                let a = self.getr(EAX, sz);
                self.logic(a & b, sz);
            }
            0xB0..=0xB7 => {
                let v = self.fetch8(bus);
                self.set8((op & 7) as usize, v);
            }
            0xB8..=0xBF => {
                let v = self.fetch_sz(bus, osz);
                self.setr((op & 7) as usize, osz, v);
            }
            0xC0 | 0xC1 | 0xD0..=0xD3 => {
                let sz = if op & 1 == 0 { 8 } else { osz };
                self.decode_modrm(bus);
                let v = self.rd_rm(bus, sz);
                let cnt = match op {
                    0xC0 | 0xC1 => self.fetch8(bus) as u32,
                    0xD0 | 0xD1 => 1,
                    _ => self.cl() as u32,
                };
                let r = self.shift(self.reg_field(), v, cnt, sz);
                self.wr_rm(bus, sz, r);
            }
            0xC2 | 0xC3 => {
                let n = if op == 0xC2 { self.fetch16(bus) as u32 } else { 0 };
                let ip = self.pop_sz(bus);
                self.eip = ip;
                let sp = self.spv().wrapping_add(n);
                self.set_spv(sp);
            }
            0xC4 | 0xC5 => {
                self.decode_modrm(bus);
                let a = self.rm_addr()?;
                let off = self.rdm(bus, a, osz);
                let sel = bus.rd16(a + osz / 8);
                self.load_seg(bus, if op == 0xC4 { ES } else { DS }, sel)?;
                self.setr(self.reg_field(), osz, off);
            }
            0xC6 | 0xC7 => {
                let sz = if op == 0xC6 { 8 } else { osz };
                self.decode_modrm(bus);
                let v = self.fetch_sz(bus, sz);
                self.wr_rm(bus, sz, v);
            }
            0xC8 => {
                // ENTER
                let size = self.fetch16(bus) as u32;
                let level = (self.fetch8(bus) & 31) as u32;
                let bp = self.getr(EBP, osz);
                self.push_sz(bus, bp);
                let frame = self.spv();
                if level > 0 {
                    let mut tbp = if self.ss_big { self.r[EBP] } else { self.r[EBP] & 0xFFFF };
                    for _ in 1..level {
                        tbp = tbp.wrapping_sub(osz / 8);
                        let tb = if self.ss_big { tbp } else { tbp & 0xFFFF };
                        let v = self.rdm(bus, self.lin(SS, tb), osz);
                        self.push_sz(bus, v);
                    }
                    self.push_sz(bus, frame);
                }
                self.setr(EBP, osz, frame);
                let sp = self.spv().wrapping_sub(size);
                self.set_spv(sp);
            }
            0xC9 => {
                let bp = self.r[EBP];
                self.set_spv(bp);
                let v = self.pop_sz(bus);
                self.setr(EBP, osz, v);
            }
            0xCA | 0xCB => {
                let n = if op == 0xCA { self.fetch16(bus) as u32 } else { 0 };
                let ip = self.pop_sz(bus);
                let cs = self.pop_sz(bus) as u16;
                self.far_jump(bus, cs, ip)?;
                let sp = self.spv().wrapping_add(n);
                self.set_spv(sp);
            }
            0xCC => {
                self.interrupt(bus, 3)?;
            }
            0xCD => {
                let n = self.fetch8(bus);
                if (0x34..=0x3E).contains(&n) {
                    return Err(Fault::Fpu(n));
                }
                self.interrupt(bus, n)?;
            }
            0xCE => {
                if self.getf(OF) {
                    self.interrupt(bus, 4)?;
                }
            }
            0xCF => {
                let ip = self.pop_sz(bus);
                let cs = self.pop_sz(bus) as u16;
                let fl = self.pop_sz(bus);
                self.far_jump(bus, cs, ip)?;
                let mask = if osz == 32 { FLAGS_WRITABLE } else { FLAGS_WRITABLE & 0xFFFF };
                self.flags = (self.flags & !mask) | (fl & mask) | 2;
            }
            0xD4 => {
                let b = self.fetch8(bus);
                if b == 0 {
                    return Err(Fault::DivideError);
                }
                let al = self.al();
                self.set_ah(al / b);
                self.set_al(al % b);
                self.szp(self.al() as u32, 8);
            }
            0xD5 => {
                let b = self.fetch8(bus);
                let al = self.al().wrapping_add(self.ah().wrapping_mul(b));
                self.set_ax(al as u16);
                self.szp(al as u32, 8);
            }
            0xD6 => {
                let v = if self.getf(CF) { 0xFF } else { 0 };
                self.set_al(v);
            }
            0xD7 => {
                let s = self.seg_ovr.unwrap_or(DS);
                let off = self.idx(EBX).wrapping_add(self.al() as u32);
                let off = if self.ad32 { off } else { off & 0xFFFF };
                let v = bus.rd8(self.lin(s, off));
                self.set_al(v);
            }
            0xD8..=0xDF => {
                return Err(Fault::Fpu(op));
            }
            0xE0..=0xE3 => {
                let d = self.fetch8(bus) as i8 as i32 as u32;
                let take = if op == 0xE3 {
                    self.string_count_reg() == 0
                } else {
                    let c = self.string_count_reg().wrapping_sub(1);
                    self.set_count_reg(c);
                    let c = if self.ad32 { c } else { c & 0xFFFF };
                    c != 0
                        && match op {
                            0xE0 => !self.getf(ZF),
                            0xE1 => self.getf(ZF),
                            _ => true,
                        }
                };
                if take {
                    self.jump_rel(d);
                }
            }
            0xE4 | 0xE5 | 0xEC | 0xED => {
                let port = if op < 0xEC { self.fetch8(bus) as u16 } else { self.dx() };
                let sz = if op & 1 == 0 { 8 } else { osz };
                let v = bus.port_in(port, sz as u8, self.icount);
                self.setr(EAX, sz, v);
            }
            0xE6 | 0xE7 | 0xEE | 0xEF => {
                let port = if op < 0xEE { self.fetch8(bus) as u16 } else { self.dx() };
                let sz = if op & 1 == 0 { 8 } else { osz };
                let v = self.getr(EAX, sz);
                bus.port_out(port, v, sz as u8, self.icount);
            }
            0xE8 => {
                let d = self.fetch_sz(bus, osz);
                let ip = self.eip;
                self.push_sz(bus, ip);
                self.jump_rel(d);
            }
            0xE9 => {
                let d = self.fetch_sz(bus, osz);
                self.jump_rel(d);
            }
            0xEA => {
                let off = self.fetch_sz(bus, osz);
                let sel = self.fetch16(bus);
                self.far_jump(bus, sel, off)?;
            }
            0xEB => {
                let d = self.fetch8(bus) as i8 as i32 as u32;
                self.jump_rel(d);
            }
            0xF1 => {
                let id = self.fetch16(bus);
                return Ok(Some(Exit::Hle(id)));
            }
            0xF4 => {
                self.halted = true;
                return Ok(Some(Exit::Halt));
            }
            0xF5 => self.flags ^= CF,
            0xF6 | 0xF7 => {
                let sz = if op == 0xF6 { 8 } else { osz };
                self.decode_modrm(bus);
                self.group3(bus, sz)?;
            }
            0xF8 => self.setf(CF, false),
            0xF9 => self.setf(CF, true),
            0xFA => self.setf(IF, false),
            0xFB => {
                if !self.getf(IF) {
                    self.int_shadow = true;
                }
                self.setf(IF, true);
            }
            0xFC => self.setf(DF, false),
            0xFD => self.setf(DF, true),
            0xFE => {
                self.decode_modrm(bus);
                let v = self.rd_rm(bus, 8);
                let r = match self.reg_field() {
                    0 => self.inc(v, 8),
                    1 => self.dec(v, 8),
                    _ => return Err(Fault::InvalidOpcode(self.start_eip)),
                };
                self.wr_rm(bus, 8, r);
            }
            0xFF => {
                self.decode_modrm(bus);
                match self.reg_field() {
                    0 => {
                        let v = self.rd_rm(bus, osz);
                        let r = self.inc(v, osz);
                        self.wr_rm(bus, osz, r);
                    }
                    1 => {
                        let v = self.rd_rm(bus, osz);
                        let r = self.dec(v, osz);
                        self.wr_rm(bus, osz, r);
                    }
                    2 => {
                        let t = self.rd_rm(bus, osz);
                        let ip = self.eip;
                        self.push_sz(bus, ip);
                        self.eip = t;
                        if let Some(s) = self.icalls.as_mut() {
                            s.insert((self.sreg[CS], t, self.sreg[CS], self.start_eip));
                        }
                    }
                    3 => {
                        let a = self.rm_addr()?;
                        let off = self.rdm(bus, a, osz);
                        let sel = bus.rd16(a + osz / 8);
                        if let Some(s) = self.icalls.as_mut() {
                            s.insert((sel, off, self.sreg[CS], self.start_eip));
                        }
                        let (ocs, oip) = (self.sreg[CS], self.eip);
                        self.far_jump(bus, sel, off)?;
                        self.push_sz(bus, ocs as u32);
                        self.push_sz(bus, oip);
                    }
                    4 => {
                        let t = self.rd_rm(bus, osz);
                        self.eip = t;
                    }
                    5 => {
                        let a = self.rm_addr()?;
                        let off = self.rdm(bus, a, osz);
                        let sel = bus.rd16(a + osz / 8);
                        self.far_jump(bus, sel, off)?;
                    }
                    6 => {
                        let v = self.rd_rm(bus, osz);
                        self.push_sz(bus, v);
                    }
                    _ => return Err(Fault::InvalidOpcode(self.start_eip)),
                }
            }
            _ => return Err(Fault::InvalidOpcode(self.start_eip)),
        }
        Ok(None)
    }

    #[inline(always)]
    fn jump_rel(&mut self, d: u32) {
        let t = self.eip.wrapping_add(d);
        self.eip = if self.op32 { t } else { t & 0xFFFF };
    }

    fn imul2(&mut self, a: u32, b: u32, sz: u32) -> u32 {
        let (r, ovf) = if sz == 16 {
            let r = (a as u16 as i16 as i32) * (b as u16 as i16 as i32);
            (r as u32 & 0xFFFF, r != r as i16 as i32)
        } else {
            let r = (a as i32 as i64) * (b as i32 as i64);
            (r as u32, r != r as i32 as i64)
        };
        self.setf(CF, ovf);
        self.setf(OF, ovf);
        // SF/ZF/PF undefined on real hardware; 386 sets them from result
        self.szp(r, sz);
        r
    }

    fn group3<B: Bus + ?Sized>(&mut self, bus: &mut B, sz: u32) -> Result<(), Fault> {
        match self.reg_field() {
            0 | 1 => {
                let a = self.rd_rm(bus, sz);
                let b = self.fetch_sz(bus, sz);
                self.logic(a & b, sz);
            }
            2 => {
                let a = self.rd_rm(bus, sz);
                self.wr_rm(bus, sz, !a & mask(sz));
            }
            3 => {
                let a = self.rd_rm(bus, sz);
                let r = self.sub(0, a, 0, sz);
                self.setf(CF, a & mask(sz) != 0);
                self.wr_rm(bus, sz, r);
            }
            4 => {
                // MUL
                let a = self.rd_rm(bus, sz) as u64;
                let hi_nz = match sz {
                    8 => {
                        let r = a * self.al() as u64;
                        self.set_ax(r as u16);
                        self.szp(r as u32, 8);
                        r > 0xFF
                    }
                    16 => {
                        let r = a * self.ax() as u64;
                        self.set_ax(r as u16);
                        self.set_dx((r >> 16) as u16);
                        self.szp(r as u32, 16);
                        r > 0xFFFF
                    }
                    _ => {
                        let r = a * self.r[EAX] as u64;
                        self.r[EAX] = r as u32;
                        self.r[EDX] = (r >> 32) as u32;
                        self.szp(r as u32, 32);
                        r > 0xFFFF_FFFF
                    }
                };
                self.setf(CF, hi_nz);
                self.setf(OF, hi_nz);
            }
            5 => {
                // IMUL
                let a = self.rd_rm(bus, sz);
                let ovf = match sz {
                    8 => {
                        let r = (a as u8 as i8 as i16) * (self.al() as i8 as i16);
                        self.set_ax(r as u16);
                        self.szp(r as u32, 8);
                        r != r as i8 as i16
                    }
                    16 => {
                        let r = (a as u16 as i16 as i32) * (self.ax() as i16 as i32);
                        self.set_ax(r as u16);
                        self.set_dx((r >> 16) as u16);
                        self.szp(r as u32, 16);
                        r != r as i16 as i32
                    }
                    _ => {
                        let r = (a as i32 as i64) * (self.r[EAX] as i32 as i64);
                        self.r[EAX] = r as u32;
                        self.r[EDX] = (r >> 32) as u32;
                        self.szp(r as u32, 32);
                        r != r as i32 as i64
                    }
                };
                self.setf(CF, ovf);
                self.setf(OF, ovf);
            }
            6 => {
                // DIV
                let d = self.rd_rm(bus, sz) as u64;
                if d == 0 {
                    return Err(Fault::DivideError);
                }
                match sz {
                    8 => {
                        let n = self.ax() as u64;
                        let q = n / d;
                        if q > 0xFF {
                            return Err(Fault::DivideError);
                        }
                        self.set_al(q as u8);
                        self.set_ah((n % d) as u8);
                    }
                    16 => {
                        let n = (self.dx() as u64) << 16 | self.ax() as u64;
                        let q = n / d;
                        if q > 0xFFFF {
                            return Err(Fault::DivideError);
                        }
                        self.set_ax(q as u16);
                        self.set_dx((n % d) as u16);
                    }
                    _ => {
                        let n = (self.r[EDX] as u64) << 32 | self.r[EAX] as u64;
                        let q = n / d;
                        if q > 0xFFFF_FFFF {
                            return Err(Fault::DivideError);
                        }
                        self.r[EAX] = q as u32;
                        self.r[EDX] = (n % d) as u32;
                    }
                }
            }
            _ => {
                // IDIV
                let d = self.rd_rm(bus, sz);
                match sz {
                    8 => {
                        let d = d as u8 as i8 as i32;
                        if d == 0 {
                            return Err(Fault::DivideError);
                        }
                        let n = self.ax() as i16 as i32;
                        let q = n / d;
                        if q != q as i8 as i32 {
                            return Err(Fault::DivideError);
                        }
                        self.set_al(q as u8);
                        self.set_ah((n % d) as u8);
                    }
                    16 => {
                        let d = d as u16 as i16 as i64;
                        if d == 0 {
                            return Err(Fault::DivideError);
                        }
                        let n = (((self.dx() as u32) << 16) | self.ax() as u32) as i32 as i64;
                        let q = n / d;
                        if q != q as i16 as i64 {
                            return Err(Fault::DivideError);
                        }
                        self.set_ax(q as u16);
                        self.set_dx((n % d) as u16);
                    }
                    _ => {
                        let d = d as i32 as i64;
                        if d == 0 {
                            return Err(Fault::DivideError);
                        }
                        let n = (((self.r[EDX] as u64) << 32) | self.r[EAX] as u64) as i64;
                        if n == i64::MIN && d == -1 {
                            return Err(Fault::DivideError);
                        }
                        let q = n / d;
                        if q != q as i32 as i64 {
                            return Err(Fault::DivideError);
                        }
                        self.r[EAX] = q as u32;
                        self.r[EDX] = (n % d) as u32;
                    }
                }
            }
        }
        Ok(())
    }

    fn string_op<B: Bus + ?Sized>(&mut self, bus: &mut B, op: u8) -> Result<(), Fault> {
        let sz = match op {
            0x6C | 0x6E | 0xA4 | 0xA6 | 0xAA | 0xAC | 0xAE => 8,
            _ => self.osz(),
        };
        let src_seg = self.seg_ovr.unwrap_or(DS);
        let rep = self.rep != 0;
        loop {
            if rep && self.string_count_reg() == 0 {
                break;
            }
            match op {
                0x6C | 0x6D => {
                    let v = bus.port_in(self.dx(), sz as u8, self.icount);
                    let a = self.lin(ES, self.idx(EDI));
                    self.wrm(bus, a, sz, v);
                    self.adv(EDI, sz);
                }
                0x6E | 0x6F => {
                    let a = self.lin(src_seg, self.idx(ESI));
                    let v = self.rdm(bus, a, sz);
                    bus.port_out(self.dx(), v, sz as u8, self.icount);
                    self.adv(ESI, sz);
                }
                0xA4 | 0xA5 => {
                    let a = self.lin(src_seg, self.idx(ESI));
                    let v = self.rdm(bus, a, sz);
                    let b = self.lin(ES, self.idx(EDI));
                    self.wrm(bus, b, sz, v);
                    self.adv(ESI, sz);
                    self.adv(EDI, sz);
                }
                0xA6 | 0xA7 => {
                    let a = self.lin(src_seg, self.idx(ESI));
                    let x = self.rdm(bus, a, sz);
                    let b = self.lin(ES, self.idx(EDI));
                    let y = self.rdm(bus, b, sz);
                    self.sub(x, y, 0, sz);
                    self.adv(ESI, sz);
                    self.adv(EDI, sz);
                }
                0xAA | 0xAB => {
                    let b = self.lin(ES, self.idx(EDI));
                    let v = self.getr(EAX, sz);
                    self.wrm(bus, b, sz, v);
                    self.adv(EDI, sz);
                }
                0xAC | 0xAD => {
                    let a = self.lin(src_seg, self.idx(ESI));
                    let v = self.rdm(bus, a, sz);
                    self.setr(EAX, sz, v);
                    self.adv(ESI, sz);
                }
                _ => {
                    // SCAS
                    let b = self.lin(ES, self.idx(EDI));
                    let y = self.rdm(bus, b, sz);
                    let x = self.getr(EAX, sz);
                    self.sub(x, y, 0, sz);
                    self.adv(EDI, sz);
                }
            }
            if !rep {
                break;
            }
            let c = self.string_count_reg().wrapping_sub(1);
            self.set_count_reg(c);
            if matches!(op, 0xA6 | 0xA7 | 0xAE | 0xAF) {
                let z = self.getf(ZF);
                if (self.rep == 0xF3 && !z) || (self.rep == 0xF2 && z) {
                    break;
                }
            }
        }
        Ok(())
    }

    fn exec_0f<B: Bus + ?Sized>(&mut self, bus: &mut B) -> Result<Option<Exit>, Fault> {
        let op = self.fetch8(bus);
        let osz = self.osz();
        match op {
            0x00 => {
                self.decode_modrm(bus);
                match self.reg_field() {
                    0 | 1 => self.wr_rm(bus, 16, 0), // SLDT / STR
                    4 | 5 => {
                        // VERR / VERW
                        let sel = self.rd_rm(bus, 16) as u16;
                        let ok = sel & !3 != 0
                            && bus.descriptor(sel).map_or(false, |d| {
                                d.present && if self.reg_field() == 4 { !d.code || d.writable } else { !d.code && d.writable }
                            });
                        self.setf(ZF, ok);
                    }
                    _ => return Err(Fault::GeneralProtection(0)),
                }
            }
            0x01 => {
                self.decode_modrm(bus);
                match self.reg_field() {
                    4 => self.wr_rm(bus, 16, 0xFFF1), // SMSW: PE set
                    _ => return Err(Fault::GeneralProtection(0)),
                }
            }
            0x02 | 0x03 => {
                // LAR / LSL
                self.decode_modrm(bus);
                let sel = self.rd_rm(bus, 16) as u16;
                match bus.descriptor(sel) {
                    Some(d) if sel & !3 != 0 => {
                        let v = if op == 0x02 {
                            let typ: u32 = if d.code { 0x1A } else if d.writable { 0x12 } else { 0x10 };
                            ((typ | 0x60 | if d.present { 0x80 } else { 0 }) << 8)
                                | if d.big { 0x0040_0000 } else { 0 }
                        } else {
                            d.limit
                        };
                        self.setr(self.reg_field(), osz, v);
                        self.setf(ZF, true);
                    }
                    _ => self.setf(ZF, false),
                }
            }
            0x80..=0x8F => {
                let d = self.fetch_sz(bus, osz);
                if self.cond(op & 15) {
                    self.jump_rel(d);
                }
            }
            0x90..=0x9F => {
                self.decode_modrm(bus);
                let v = self.cond(op & 15) as u32;
                self.wr_rm(bus, 8, v);
            }
            0xA0 => self.push_sz(bus, self.sreg[FS] as u32),
            0xA1 => {
                let v = self.pop_sz(bus) as u16;
                self.load_seg(bus, FS, v)?
            }
            0xA8 => self.push_sz(bus, self.sreg[GS] as u32),
            0xA9 => {
                let v = self.pop_sz(bus) as u16;
                self.load_seg(bus, GS, v)?
            }
            0xA3 | 0xAB | 0xB3 | 0xBB | 0xBA => {
                self.decode_modrm(bus);
                let (bit, kind) = if op == 0xBA {
                    let b = self.fetch8(bus) as u32;
                    let k = self.reg_field();
                    if k < 4 {
                        return Err(Fault::InvalidOpcode(self.start_eip));
                    }
                    (b & (osz - 1), k - 4)
                } else {
                    let b = self.getr(self.reg_field(), osz);
                    let k = match op {
                        0xA3 => 0,
                        0xAB => 1,
                        0xB3 => 2,
                        _ => 3,
                    };
                    // memory operand: bit offset can address beyond the operand
                    if let Some(Rm::Mem(a)) = self.rm {
                        let sb = if osz == 16 { b as u16 as i16 as i32 } else { b as i32 };
                        let wsz = (osz / 8) as i32;
                        let adj = (sb >> (if osz == 16 { 4 } else { 5 })) * wsz;
                        self.rm = Some(Rm::Mem(a.wrapping_add(adj as u32)));
                    }
                    (b & (osz - 1), k)
                };
                let v = self.rd_rm(bus, osz);
                self.setf(CF, (v >> bit) & 1 != 0);
                let nv = match kind {
                    0 => None,
                    1 => Some(v | (1 << bit)),
                    2 => Some(v & !(1 << bit)),
                    _ => Some(v ^ (1 << bit)),
                };
                if let Some(nv) = nv {
                    self.wr_rm(bus, osz, nv);
                }
            }
            0xA4 | 0xA5 | 0xAC | 0xAD => {
                // SHLD / SHRD
                self.decode_modrm(bus);
                let cnt = if op & 1 == 0 { self.fetch8(bus) as u32 } else { self.cl() as u32 } & 31;
                if cnt != 0 {
                    let d = self.rd_rm(bus, osz) as u64;
                    let s = self.getr(self.reg_field(), osz) as u64;
                    let m = mask(osz);
                    let r = if op < 0xAC {
                        let wide = (d << osz) | s;
                        let res = (wide << cnt) >> osz;
                        self.setf(CF, (d >> (osz - cnt)) & 1 != 0);
                        res as u32 & m
                    } else {
                        let wide = (s << osz) | d;
                        let res = wide >> cnt;
                        self.setf(CF, (d >> (cnt - 1)) & 1 != 0);
                        res as u32 & m
                    };
                    self.setf(OF, ((r ^ d as u32) & sign(osz)) != 0);
                    self.szp(r, osz);
                    self.wr_rm(bus, osz, r);
                }
            }
            0xAF => {
                self.decode_modrm(bus);
                let b = self.rd_rm(bus, osz);
                let a = self.getr(self.reg_field(), osz);
                let r = self.imul2(a, b, osz);
                self.setr(self.reg_field(), osz, r);
            }
            0xB2 | 0xB4 | 0xB5 => {
                self.decode_modrm(bus);
                let a = self.rm_addr()?;
                let off = self.rdm(bus, a, osz);
                let sel = bus.rd16(a + osz / 8);
                let s = match op {
                    0xB2 => SS,
                    0xB4 => FS,
                    _ => GS,
                };
                self.load_seg(bus, s, sel)?;
                self.setr(self.reg_field(), osz, off);
            }
            0xB6 | 0xB7 | 0xBE | 0xBF => {
                self.decode_modrm(bus);
                let v = if op & 1 == 0 {
                    let v = self.rd_rm(bus, 8);
                    if op >= 0xBE { v as u8 as i8 as i32 as u32 } else { v }
                } else {
                    let v = self.rd_rm(bus, 16);
                    if op >= 0xBE { v as u16 as i16 as i32 as u32 } else { v }
                };
                self.setr(self.reg_field(), osz, v & mask(osz));
            }
            0xBC | 0xBD => {
                self.decode_modrm(bus);
                let v = self.rd_rm(bus, osz);
                if v == 0 {
                    self.setf(ZF, true);
                } else {
                    self.setf(ZF, false);
                    let b = if op == 0xBC { v.trailing_zeros() } else { 31 - v.leading_zeros() };
                    self.setr(self.reg_field(), osz, b);
                }
            }
            0xC8..=0xCF => {
                let r = (op & 7) as usize;
                self.r[r] = self.r[r].swap_bytes();
            }
            _ => return Err(Fault::InvalidOpcode(self.start_eip)),
        }
        Ok(None)
    }
}
