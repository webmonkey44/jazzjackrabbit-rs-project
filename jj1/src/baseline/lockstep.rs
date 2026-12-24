//! Lockstep CPU verification against Unicorn (QEMU's x86 TCG core).
//!
//! Our machine executes one instruction; if it was a pure CPU instruction
//! (no I/O, HLE trap, interrupt or device memory access) Unicorn executes the
//! same instruction from the same state and all registers, flags and written
//! memory are compared. Otherwise Unicorn is re-synchronised from our state.

use crate::cpu::*;
use crate::machine::{Machine, nsi};
#[cfg(not(target_family = "rust9x"))]
use libloading::{Library, Symbol};
#[cfg(target_family = "rust9x")]
type Library = ();
use std::collections::BTreeMap;
use std::ffi::c_void;

type UcEngine = *mut c_void;
const UC_ARCH_X86: i32 = 4;
const UC_MODE_32: i32 = 4;
const UC_PROT_ALL: u32 = 7;
const UC_HOOK_MEM_WRITE: i32 = 2048;
const R_EAX: i32 = 19;
const R_EBP: i32 = 20;
const R_EBX: i32 = 21;
const R_ECX: i32 = 22;
const R_EDI: i32 = 23;
const R_EDX: i32 = 24;
const R_EFLAGS: i32 = 25;
const R_EIP: i32 = 26;
const R_ESI: i32 = 29;
const R_ESP: i32 = 30;
const R_CS: i32 = 11;
const R_DS: i32 = 17;
const R_ES: i32 = 28;
const R_FS: i32 = 32;
const R_GS: i32 = 33;
const R_SS: i32 = 49;
const R_CR0: i32 = 50;
const R_GDTR: i32 = 243;
const R_LDTR: i32 = 244;

const SEG_REGS: [i32; 6] = [R_ES, R_CS, R_SS, R_DS, R_FS, R_GS];
const GP_REGS: [i32; 8] = [R_EAX, R_ECX, R_EDX, R_EBX, R_ESP, R_EBP, R_ESI, R_EDI];

const TABLE_BASE: u64 = 0xF000_0000; // GDT, then LDT
const MEM_SIZE: usize = 32 << 20; // guest RAM mirrored into unicorn

#[repr(C)]
struct Mmr {
    selector: u16,
    base: u64,
    limit: u32,
    flags: u32,
}

struct Uc {
    _lib: Library,
    uc: UcEngine,
    reg_write: unsafe extern "C" fn(UcEngine, i32, *const c_void) -> i32,
    reg_read: unsafe extern "C" fn(UcEngine, i32, *mut c_void) -> i32,
    mem_write: unsafe extern "C" fn(UcEngine, u64, *const c_void, usize) -> i32,
    mem_read: unsafe extern "C" fn(UcEngine, u64, *mut c_void, usize) -> i32,
    emu_start: unsafe extern "C" fn(UcEngine, u64, u64, u64, usize) -> i32,
}

static mut UC_WRITES: Vec<(u64, i32)> = Vec::new();

extern "C" fn on_write(_uc: UcEngine, _ty: i32, addr: u64, size: i32, _val: i64, _ud: *mut c_void) {
    unsafe {
        #[allow(static_mut_refs)]
        UC_WRITES.push((addr, size));
    }
}

impl Uc {
    #[cfg(target_family = "rust9x")]
    fn new() -> Result<Self, String> {
        Err("lockstep: not available in the rust9x (XP) build".into())
    }
    #[cfg(not(target_family = "rust9x"))]
    fn new() -> Result<Self, String> {
        let path = std::env::var("JAZZ_UNICORN").unwrap_or_else(|_| {
            format!("{}/.local/lib/python3.14/site-packages/unicorn/lib/libunicorn.so.2", std::env::var("HOME").unwrap_or_default())
        });
        unsafe {
            let lib = Library::new(&path).map_err(|e| format!("{path}: {e}"))?;
            let open: Symbol<unsafe extern "C" fn(i32, i32, *mut UcEngine) -> i32> = lib.get(b"uc_open").map_err(|e| e.to_string())?;
            let mut uc: UcEngine = std::ptr::null_mut();
            let r = open(UC_ARCH_X86, UC_MODE_32, &mut uc);
            if r != 0 {
                return Err(format!("uc_open failed {r}"));
            }
            let map: Symbol<unsafe extern "C" fn(UcEngine, u64, usize, u32) -> i32> = lib.get(b"uc_mem_map").unwrap();
            map(uc, 0, MEM_SIZE, UC_PROT_ALL);
            map(uc, TABLE_BASE, 0x20000, UC_PROT_ALL);
            let hook_add: Symbol<unsafe extern "C" fn(UcEngine, *mut usize, i32, *mut c_void, *mut c_void, u64, u64, ...) -> i32> =
                lib.get(b"uc_hook_add").unwrap();
            let mut h: usize = 0;
            hook_add(uc, &mut h, UC_HOOK_MEM_WRITE, on_write as *mut c_void, std::ptr::null_mut(), 1u64, 0u64);
            let s = Uc {
                reg_write: *lib.get(b"uc_reg_write").unwrap(),
                reg_read: *lib.get(b"uc_reg_read").unwrap(),
                mem_write: *lib.get(b"uc_mem_write").unwrap(),
                mem_read: *lib.get(b"uc_mem_read").unwrap(),
                emu_start: *lib.get(b"uc_emu_start").unwrap(),
                uc,
                _lib: lib,
            };
            Ok(s)
        }
    }
    fn wr(&self, reg: i32, v: u64) {
        unsafe {
            (self.reg_write)(self.uc, reg, &v as *const u64 as *const c_void);
        }
    }
    fn rd(&self, reg: i32) -> u64 {
        let mut v: u64 = 0;
        unsafe {
            (self.reg_read)(self.uc, reg, &mut v as *mut u64 as *mut c_void);
        }
        v
    }
    fn mem_w(&self, a: u64, d: &[u8]) {
        unsafe {
            (self.mem_write)(self.uc, a, d.as_ptr() as *const c_void, d.len());
        }
    }
    fn mem_r(&self, a: u64, n: usize) -> Vec<u8> {
        let mut v = vec![0u8; n];
        unsafe {
            (self.mem_read)(self.uc, a, v.as_mut_ptr() as *mut c_void, n);
        }
        v
    }
}

fn encode_desc(d: &Descriptor) -> [u8; 8] {
    let (lim, g) = if d.limit > 0xFFFFF { (d.limit >> 12, 0x80u8) } else { (d.limit, 0) };
    let access: u8 = 0x80 * d.present as u8 | 0x60 | 0x10 | if d.code { 0x0A } else if d.writable { 0x02 } else { 0 } | 1;
    [
        lim as u8,
        (lim >> 8) as u8,
        d.base as u8,
        (d.base >> 8) as u8,
        (d.base >> 16) as u8,
        access,
        ((lim >> 16) as u8 & 0x0F) | g | if d.big { 0x40 } else { 0 },
        (d.base >> 24) as u8,
    ]
}

pub struct Report {
    pub compared: u64,
    pub synced: u64,
    pub mismatches: BTreeMap<String, (u64, String)>,
}

pub struct Lockstep {
    uc: Uc,
}

impl Lockstep {
    pub fn new(m: &mut Machine) -> Result<Self, String> {
        let uc = Uc::new()?;
        let ls = Lockstep { uc };
        // GDT: entry 1 = LDT descriptor
        let ldt_base = TABLE_BASE + 0x100;
        let mut gdt = [0u8; 32];
        let lim = 8 * 8192 - 1u32;
        gdt[8..16].copy_from_slice(&[lim as u8, (lim >> 8) as u8, ldt_base as u8, (ldt_base >> 8) as u8, (ldt_base >> 16) as u8, 0x82, 0, (ldt_base >> 24) as u8]);
        // ring-0 16-bit code (0x10) and stack (0x18) at TABLE_BASE+0x18000
        let r0 = TABLE_BASE + 0x18000;
        gdt[16..24].copy_from_slice(&[0xFF, 0xFF, r0 as u8, (r0 >> 8) as u8, (r0 >> 16) as u8, 0x9A, 0, (r0 >> 24) as u8]);
        gdt[24..32].copy_from_slice(&[0xFF, 0xFF, r0 as u8, (r0 >> 8) as u8, (r0 >> 16) as u8, 0x92, 0, (r0 >> 24) as u8]);
        ls.uc.mem_w(TABLE_BASE, &gdt);
        let g = Mmr { selector: 0, base: TABLE_BASE, limit: 31, flags: 0 };
        unsafe {
            (ls.uc.reg_write)(ls.uc.uc, R_GDTR, &g as *const Mmr as *const c_void);
        }
        let cr0 = ls.uc.rd(R_CR0);
        ls.uc.wr(R_CR0, cr0 | 1);
        let l = Mmr { selector: 8, base: ldt_base, limit: lim, flags: 0x82 };
        unsafe {
            (ls.uc.reg_write)(ls.uc.uc, R_LDTR, &l as *const Mmr as *const c_void);
        }
        // full memory copy
        ls.uc.mem_w(0, &m.hw.ram[..MEM_SIZE]);
        m.hw.ldt_dirty = true;
        ls.sync_ldt(m);
        // drop to ring 3 with a real RETF (unicorn keeps CPL otherwise)
        let c = &m.cpu;
        let mut frame = Vec::new();
        for w in [c.eip as u16, c.sreg[CS], c.r[ESP] as u16, c.sreg[SS]] {
            frame.extend_from_slice(&w.to_le_bytes());
        }
        ls.uc.mem_w(r0 + 0x100, &frame);
        ls.uc.mem_w(r0, &[0xCB]);
        ls.uc.wr(R_SS, 0x18);
        ls.uc.wr(R_ESP, 0x100);
        ls.uc.wr(R_CS, 0x10);
        let rc = unsafe { (ls.uc.emu_start)(ls.uc.uc, 0, 0xFFFF_FFFF, 0, 1) };
        if rc != 0 || ls.uc.rd(R_CS) as u16 != c.sreg[CS] {
            return Err(format!("ring-3 transition failed rc={rc} cs={:x}", ls.uc.rd(R_CS)));
        }
        ls.sync_regs(m);
        Ok(ls)
    }

    fn sync_ldt(&self, m: &mut Machine) {
        if !m.hw.ldt_dirty {
            return;
        }
        m.hw.ldt_dirty = false;
        let mut t = vec![0u8; 8 * 8192];
        for (i, d) in m.hw.ldt.iter().enumerate() {
            if let Some(d) = d {
                t[i * 8..i * 8 + 8].copy_from_slice(&encode_desc(d));
            }
        }
        self.uc.mem_w(TABLE_BASE + 0x100, &t);
    }

    fn sync_regs(&self, m: &Machine) {
        let c = &m.cpu;
        for (i, r) in GP_REGS.iter().enumerate() {
            self.uc.wr(*r, c.r[i] as u64);
        }
        self.uc.wr(R_EFLAGS, c.flags as u64);
        for (i, r) in SEG_REGS.iter().enumerate() {
            self.uc.wr(*r, c.sreg[i] as u64);
        }
        self.uc.wr(R_EIP, c.eip as u64);
    }

    fn sync_mem(&self, m: &Machine, log: &[(u32, u32)]) {
        for &(a, n) in log {
            let a = a as usize;
            if a + n as usize <= MEM_SIZE {
                self.uc.mem_w(a as u64, &m.hw.ram[a..a + n as usize]);
            }
        }
    }

    /// Run `n` instructions in lockstep. Uses the same scheduler semantics as
    /// `run_until` with one-instruction slices (results are chunk-independent).
    pub fn run(&mut self, m: &mut Machine, n: u64) -> Result<Report, String> {
        let mut rep = Report { compared: 0, synced: 0, mismatches: BTreeMap::new() };
        m.hw.wlog = Some(Vec::new());
        let saved_noskip = m.noskip;
        for _ in 0..n {
            if m.exited.is_some() {
                break;
            }
            m.hw.wlog.as_mut().unwrap().clear();
            m.hw.dev_touch = false;
            let ios0 = m.hw.ios;
            let irq0 = m.irqs;
            // one-instruction slice through the normal machinery
            let pre = m.cpu.clone();
            let code = m.hw.read_bytes(m.hw.lin(pre.sreg[CS], pre.eip), 8);
            let target = m.hw.now + nsi();
            m.noskip = true;
            m.single_step(target)?;
            let mut k = 0;
            while k < 4 && matches!(code[k], 0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0x66 | 0x67 | 0xF2 | 0xF3 | 0xF0) {
                k += 1;
            }
            let swint = matches!(code[k], 0xCC | 0xCD | 0xCE | 0xF4 | 0xFA | 0xFB | 0x9D | 0xCF);
            let special = swint || m.hw.dev_touch || m.hw.ios != ios0 || m.irqs != irq0 || code[0] == 0xF1 || m.cpu.icount != pre.icount + 1;
            let log = m.hw.wlog.as_ref().unwrap().clone();
            if special {
                rep.synced += 1;
                self.sync_ldt(m);
                self.sync_mem(m, &log);
                self.sync_regs(m);
                continue;
            }
            // unicorn executes the same instruction from the pre-state
            unsafe {
                #[allow(static_mut_refs)]
                UC_WRITES.clear();
            }
            // REP string instructions are one iteration per unicorn step
            let mut r = 0;
            for _ in 0..0x20000 {
                let cur = self.uc.rd(R_EIP);
                r = unsafe { (self.uc.emu_start)(self.uc.uc, cur, 0xFFFF_FFFF, 0, 1) };
                if r != 0 || self.uc.rd(R_EIP) as u32 != pre.eip {
                    break;
                }
            }
            rep.compared += 1;
            let mut diffs = Vec::new();
            if r != 0 {
                diffs.push(format!("unicorn error {r}"));
            }
            for (i, reg) in GP_REGS.iter().enumerate() {
                let u = self.uc.rd(*reg) as u32;
                if u != m.cpu.r[i] {
                    diffs.push(format!("{}: ours {:08x} uc {:08x}", ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"][i], m.cpu.r[i], u));
                }
            }
            let ueip = self.uc.rd(R_EIP) as u32;
            if ueip != m.cpu.eip {
                diffs.push(format!("eip: ours {:04x} uc {:04x}", m.cpu.eip, ueip));
            }
            for (i, reg) in SEG_REGS.iter().enumerate() {
                let u = self.uc.rd(*reg) as u16;
                if u != m.cpu.sreg[i] {
                    diffs.push(format!("sreg{}: ours {:04x} uc {:04x}", i, m.cpu.sreg[i], u));
                }
            }
            let uf = self.uc.rd(R_EFLAGS) as u32;
            let fmask = flag_mask(&code);
            if (uf ^ m.cpu.flags) & fmask != 0 {
                diffs.push(format!("flags: ours {:04x} uc {:04x} (mask {:04x})", m.cpu.flags & 0xFFF, uf & 0xFFF, fmask));
            }
            // memory: compare every byte written by either side
            #[allow(static_mut_refs)]
            let uw: Vec<(u64, i32)> = unsafe { UC_WRITES.clone() };
            let mut addrs: Vec<(u32, u32)> = log.clone();
            for (a, n) in uw {
                addrs.push((a as u32, n as u32));
            }
            for (a, n) in &addrs {
                if (*a as usize) + (*n as usize) > MEM_SIZE {
                    continue;
                }
                let ours = &m.hw.ram[*a as usize..(*a + *n) as usize];
                let theirs = self.uc.mem_r(*a as u64, *n as usize);
                if ours != &theirs[..] {
                    diffs.push(format!("mem {:08x}: ours {:02x?} uc {:02x?}", a, ours, theirs));
                }
            }
            // undefined flag bits must not propagate into later comparisons
            self.uc.wr(R_EFLAGS, m.cpu.flags as u64);
            if !diffs.is_empty() {
                let key = format!("{:02x}{}", code[0], if code[0] == 0x0F || code[0] == 0x66 || code[0] == 0x67 || (code[0] & 0xE7) == 0x26 { format!("{:02x}", code[1]) } else { String::new() });
                let e = rep.mismatches.entry(key).or_insert((0, String::new()));
                e.0 += 1;
                if e.1.is_empty() {
                    e.1 = format!("at {} bytes {:02x?}\n    pre: {}\n    {}", m.hle.describe(pre.sreg[CS], pre.eip), &code, crate::debug::dump_regs(&pre).replace('\n', "\n         "), diffs.join("\n    "));
                }
                // resync to ours and continue
                self.sync_mem(m, &addrs);
                self.sync_regs(m);
            }
        }
        m.hw.wlog = None;
        m.noskip = saved_noskip;
        Ok(rep)
    }
}

/// Flags whose values are architecturally defined for this instruction.
fn flag_mask(code: &[u8]) -> u32 {
    let all = CF | PF | AF | ZF | SF | OF | DF | IF;
    let mut i = 0;
    while i < 4 && matches!(code[i], 0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0x66 | 0x67 | 0xF2 | 0xF3) {
        i += 1;
    }
    let op = code[i];
    let reg = (code.get(i + 1).copied().unwrap_or(0) >> 3) & 7;
    match op {
        // logic ops: AF undefined
        0x08..=0x0D | 0x20..=0x25 | 0x30..=0x35 | 0x84 | 0x85 | 0xA8 | 0xA9 => all & !AF,
        0x80..=0x83 if matches!(reg, 1 | 4 | 6) => all & !AF,
        0xF6 | 0xF7 if reg <= 1 => all & !AF,
        // shifts/rotates: OF undefined for count != 1, AF undefined
        0xC0 | 0xC1 | 0xD2 | 0xD3 => all & !(OF | AF),
        0xD0 | 0xD1 => all & !AF,
        // mul/imul: only CF/OF defined
        0xF6 | 0xF7 if reg == 4 || reg == 5 => CF | OF | DF | IF,
        0x69 | 0x6B => CF | OF | DF | IF,
        // div: all flags undefined
        0xF6 | 0xF7 => DF | IF,
        0x0F => match code[i + 1] {
            0xAF => CF | OF | DF | IF,
            0xA4 | 0xA5 | 0xAC | 0xAD => all & !(OF | AF),
            0xBC | 0xBD => ZF | DF | IF,
            0xA3 | 0xAB | 0xB3 | 0xBB | 0xBA => CF | DF | IF,
            _ => all,
        },
        0x27 | 0x2F => all & !OF,
        0x37 | 0x3F => CF | AF | DF | IF,
        0xD4 | 0xD5 => SF | ZF | PF | DF | IF,
        _ => all,
    }
}
