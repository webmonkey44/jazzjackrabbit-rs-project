//! Turbo Pascal 6-byte `Real` arithmetic (System unit, NE segment 10).
//!
//! The originals are hand-written assembler with a register calling
//! convention: operand A in DX:BX:AX, operand B in DI:SI:CX, result in
//! DX:BX:AX, overflow reported in CF. Real48 layout: AL = biased exponent
//! (0 = zero), DH bit 7 = sign, mantissa DH(7 bits):DX low:BX:AH (implicit
//! leading 1).
//!
//! There is no higher-level source for these, so they are *lifted*: the
//! Rust below follows the original instruction sequence exactly, using the
//! CPU core's ALU for flag semantics (labels are the original offsets). The
//! final flags are part of the contract (callers branch on CF / compare
//! results), so a lift is the only bit-exact decompilation.

use super::{ret, Hook, Out, Ret};
use crate::cpu::{Cpu, CF, OF, SF, ZF};
use crate::machine::Machine;

const AX: usize = 0;
const CX: usize = 1;
const DX: usize = 2;
const BX: usize = 3;
const BP: usize = 5;
const SI: usize = 6;
const DI: usize = 7;
const AL: usize = 0;
const CL: usize = 1;
const DL: usize = 2;
const BL: usize = 3;
const AH: usize = 4;
const CH: usize = 5;
const DH: usize = 6;
const BH: usize = 7;

const ADD: u8 = 0;
const OR: u8 = 1;
const ADC: u8 = 2;
const SBB: u8 = 3;
const AND: u8 = 4;
const SUB: u8 = 5;
const XOR: u8 = 6;
const CMP: u8 = 7;

const RCL: usize = 2;
const RCR: usize = 3;
const SHL: usize = 4;
const SHR: usize = 5;

/// Register-level helper over the CPU register file + exact ALU.
pub struct L<'a> {
    pub c: &'a mut Cpu,
}

impl<'a> L<'a> {
    fn w(&self, r: usize) -> u32 {
        self.c.getr(r, 16)
    }
    fn sw(&mut self, r: usize, v: u32) {
        self.c.setr(r, 16, v & 0xFFFF)
    }
    fn b(&self, r: usize) -> u32 {
        self.c.getr(r, 8)
    }
    fn sb(&mut self, r: usize, v: u32) {
        self.c.setr(r, 8, v & 0xFF)
    }
    fn op16(&mut self, op: u8, d: usize, v: u32) {
        let a = self.w(d);
        if let Some(r) = self.c.alu(op, a, v & 0xFFFF, 16) {
            self.sw(d, r);
        }
    }
    fn op8(&mut self, op: u8, d: usize, v: u32) {
        let a = self.b(d);
        if let Some(r) = self.c.alu(op, a, v & 0xFF, 8) {
            self.sb(d, r);
        }
    }
    fn sh16(&mut self, k: usize, d: usize) {
        let a = self.w(d);
        let r = self.c.shift(k, a, 1, 16);
        self.sw(d, r);
    }
    fn sh8(&mut self, k: usize, d: usize) {
        let a = self.b(d);
        let r = self.c.shift(k, a, 1, 8);
        self.sb(d, r);
    }
    fn shl16_cl(&mut self, d: usize, n: u32) {
        let a = self.w(d);
        let r = self.c.shift(SHL, a, n, 16);
        self.sw(d, r);
    }
    fn neg16(&mut self, d: usize) {
        let a = self.w(d);
        let r = self.c.sub(0, a, 0, 16);
        self.c.setf(CF, a != 0);
        self.sw(d, r);
    }
    fn not16(&mut self, d: usize) {
        let a = self.w(d);
        self.sw(d, !a);
    }
    fn inc8(&mut self, d: usize) {
        let a = self.b(d);
        let r = self.c.inc(a, 8);
        self.sb(d, r);
    }
    fn dec8(&mut self, d: usize) {
        let a = self.b(d);
        let r = self.c.dec(a, 8);
        self.sb(d, r);
    }
    fn inc16(&mut self, d: usize) {
        let a = self.w(d);
        let r = self.c.inc(a, 16);
        self.sw(d, r);
    }
    fn dec16(&mut self, d: usize) {
        let a = self.w(d);
        let r = self.c.dec(a, 16);
        self.sw(d, r);
    }
    fn mul16(&mut self, v: u32) {
        let r = self.w(AX) as u64 * (v & 0xFFFF) as u64;
        self.sw(AX, r as u32);
        self.sw(DX, (r >> 16) as u32);
        self.c.szp(r as u32, 16);
        self.c.setf(CF, r > 0xFFFF);
        self.c.setf(OF, r > 0xFFFF);
    }
    fn mul8(&mut self, v: u32) {
        let r = self.b(AL) as u64 * (v & 0xFF) as u64;
        self.sw(AX, r as u32);
        self.c.szp(r as u32, 8);
        self.c.setf(CF, r > 0xFF);
        self.c.setf(OF, r > 0xFF);
    }
    fn xchg16(&mut self, a: usize, b: usize) {
        let (x, y) = (self.w(a), self.w(b));
        self.sw(a, y);
        self.sw(b, x);
    }
    fn xchg8(&mut self, a: usize, b: usize) {
        let (x, y) = (self.b(a), self.b(b));
        self.sb(a, y);
        self.sb(b, x);
    }
    fn test8(&mut self, d: usize, v: u32) {
        let a = self.b(d);
        self.c.logic(a & v, 8);
    }
    fn cf(&self) -> bool {
        self.c.getf(CF)
    }
    fn zf(&self) -> bool {
        self.c.getf(ZF)
    }
    fn sf(&self) -> bool {
        self.c.getf(SF)
    }
}

/// 12fe: result := 0
fn zero(l: &mut L) {
    l.op16(XOR, AX, l.w(AX));
    l.sw(BX, l.w(AX));
    l.sw(DX, l.w(AX));
}

/// 113b: A - B (flip B's sign, then add).
pub fn real_sub(l: &mut L) {
    l.op16(XOR, DI, 0x8000);
    real_add(l);
}

/// 113f: A + B.
pub fn real_add(l: &mut L) {
    // 113f
    l.op8(OR, CL, l.b(CL));
    if l.zf() {
        return; // 11be
    }
    l.op8(OR, AL, l.b(AL));
    if l.zf() {
        // 11bf
        l.sw(AX, l.w(CX));
        l.sw(BX, l.w(SI));
        l.sw(DX, l.w(DI));
        return;
    }
    l.op8(CMP, AL, l.b(CL));
    if !(l.cf() || l.zf()) {
        l.xchg16(CX, AX);
        l.xchg16(SI, BX);
        l.xchg16(DI, DX);
    }
    // 1150
    l.op8(SUB, AL, l.b(CL));
    {
        let a = l.b(AL);
        let r = l.c.sub(0, a, 0, 8);
        l.c.setf(CF, a != 0);
        l.sb(AL, r);
    }
    l.op8(CMP, AL, 0x29);
    if !l.cf() {
        // 11bf
        l.sw(AX, l.w(CX));
        l.sw(BX, l.w(SI));
        l.sw(DX, l.w(DI));
        return;
    }
    // 1158
    l.xchg8(CL, AL);
    let saved_bp = l.w(BP);
    let saved_ax = l.w(AX);
    l.sb(AH, l.b(DH));
    l.op8(AND, AH, 0x80);
    l.sw(BP, l.w(AX));
    l.op16(XOR, AX, l.w(DI));
    l.sw(AX, saved_ax);
    let pushed_flags = l.c.flags;
    l.sb(AL, 0);
    l.op8(OR, DH, 0x80);
    l.op16(OR, DI, 0x8000);
    // 1170
    loop {
        l.op8(CMP, CL, 8);
        if l.cf() {
            break;
        }
        l.sb(AL, l.b(AH));
        l.sb(AH, l.b(BL));
        l.sb(BL, l.b(BH));
        l.sb(BH, l.b(DL));
        l.sb(DL, l.b(DH));
        l.op8(XOR, DH, l.b(DH));
        l.op8(SUB, CL, 8);
    }
    // 1186
    l.op8(OR, CL, l.b(CL));
    if !l.zf() {
        loop {
            // 118a
            l.sh16(SHR, DX);
            l.sh16(RCR, BX);
            l.sh16(RCR, AX);
            l.dec8(CL);
            if l.zf() {
                break;
            }
        }
    }
    // 1194 popf
    l.c.flags = pushed_flags;
    let mut lbl: u16;
    if l.sf() {
        // 11ce
        l.op16(SUB, AX, l.w(CX));
        l.op16(SBB, BX, l.w(SI));
        l.op16(SBB, DX, l.w(DI));
        l.sw(CX, l.w(BP));
        l.sw(BP, saved_bp);
        if l.cf() {
            // 11d9
            l.not16(DX);
            l.not16(BX);
            l.neg16(AX);
            l.c.flags ^= CF; // cmc
            l.op16(ADC, BX, 0);
            l.op16(ADC, DX, 0);
            l.op8(XOR, CH, 0x80);
        }
        // 11e9
        l.sw(DI, l.w(DX));
        l.op16(OR, DI, l.w(BX));
        l.op16(OR, DI, l.w(AX));
        if l.zf() {
            return; // 11be
        }
        lbl = 0x11f1;
    } else {
        // 1197
        l.op16(ADD, AX, l.w(CX));
        l.op16(ADC, BX, l.w(SI));
        l.op16(ADC, DX, l.w(DI));
        l.sw(CX, l.w(BP));
        l.sw(BP, saved_bp);
        if l.cf() {
            // 11a2
            l.sh16(RCR, DX);
            l.sh16(RCR, BX);
            l.sh16(RCR, AX);
            l.inc8(CL);
            if l.zf() {
                l.c.setf(CF, true); // 11cc
                return;
            }
        }
        lbl = 0x11ac;
    }
    loop {
        match lbl {
            0x11f1 => {
                l.op8(OR, DH, l.b(DH));
                if l.sf() {
                    lbl = 0x11ac;
                    continue;
                }
                l.sh16(SHL, AX);
                l.sh16(RCL, BX);
                l.sh16(RCL, DX);
                l.dec8(CL);
                if !l.zf() {
                    lbl = 0x11f1;
                    continue;
                }
                zero(l); // 11ff -> 12fe
                return;
            }
            0x11ac => {
                l.op16(ADD, AX, 0x80);
                l.op16(ADC, BX, 0);
                l.op16(ADC, DX, 0);
                if l.cf() {
                    // 11c6
                    l.sh16(RCR, DX);
                    l.inc8(CL);
                    if l.zf() {
                        l.c.setf(CF, true); // 11cc
                        return;
                    }
                }
                // 11b7
                l.sb(AL, l.b(CL));
                l.op8(AND, DH, 0x7F);
                l.op8(OR, DH, l.b(CH));
                return;
            }
            _ => unreachable!(),
        }
    }
}

/// 12d4..12fd: normalise/round/pack the product or quotient (CX = exponent word).
fn finish_mul(l: &mut L, from_12e3: bool) {
    if !from_12e3 {
        // 12d4
        l.op8(OR, DH, l.b(DH));
        if !l.sf() {
            l.sh16(SHL, AX);
            l.sh16(RCL, BX);
            l.sh16(RCL, DX);
            l.dec16(CX);
        }
        // 12df
        l.op16(SUB, CX, 0x8081);
    }
    // 12e3
    l.op16(ADD, AX, 0x80);
    l.op16(ADC, BX, 0);
    l.op16(ADC, DX, 0);
    if l.cf() {
        l.sh16(RCR, DX);
        l.inc16(CX);
    }
    // 12f1
    l.test8(CH, 0x40);
    if !l.zf() {
        zero(l); // 12fe
        return;
    }
    l.inc16(CX);
    l.sb(AL, l.b(CL));
    l.op8(XOR, DH, l.b(CH));
    l.sh8(SHR, CH);
}

/// 1202: A * B.
pub fn real_mul(l: &mut L) {
    l.op8(OR, AL, l.b(AL));
    if l.zf() {
        zero(l);
        return;
    }
    l.op8(OR, CL, l.b(CL));
    if l.zf() {
        zero(l);
        return;
    }
    // 120a
    let saved_bp = l.w(BP);
    l.sw(BP, l.w(DX));
    l.op16(XOR, DX, l.w(DI));
    l.op16(AND, DX, 0x8000);
    l.xchg8(AL, DL);
    l.op8(ADD, DL, l.b(CL));
    l.op8(ADC, DH, l.b(AL));
    l.sb(CL, l.b(AL));
    l.op16(OR, BP, 0x8000);
    l.op16(OR, DI, 0x8000);
    let pushed_dx = l.w(DX);
    // 1224: short path if one mantissa has only 16 significant bits
    let mut short = false;
    l.op8(OR, AH, l.b(AH));
    if l.zf() {
        l.op16(OR, BX, l.w(BX));
        if l.zf() {
            short = true; // 1239 directly
        }
    }
    if !short {
        // 122c
        l.op8(OR, CH, l.b(CH));
        if l.zf() {
            l.op16(OR, SI, l.w(SI));
            if l.zf() {
                // 1234
                l.xchg16(CX, AX);
                l.xchg16(SI, BX);
                l.xchg16(DI, BP);
                short = true;
            }
        }
    }
    if short {
        // 1239
        l.sw(AX, l.w(CX));
        l.mul16(l.w(BP));
        l.sw(BX, l.w(DX));
        l.sw(AX, l.w(SI));
        l.mul16(l.w(BP));
        l.op16(ADD, BX, l.w(AX));
        l.op16(ADC, DX, 0);
        l.sw(CX, l.w(DX));
        l.sw(AX, l.w(DI));
        l.mul16(l.w(BP));
        l.op16(ADD, AX, l.w(CX));
        l.op16(ADC, DX, 0);
    } else {
        // 1256: full product from a stack frame of the six words
        let fr = [l.w(AX), l.w(BX), l.w(BP), l.w(CX), l.w(SI), l.w(DI)];
        let w = |o: usize| fr[o / 2];
        let b = |o: usize| (fr[o / 2] >> (8 * (o % 2))) & 0xFF;
        l.op16(XOR, CX, l.w(CX));
        l.sb(AL, b(1));
        l.mul8(b(7));
        l.sw(SI, l.w(AX));
        l.sw(DI, l.w(CX));
        l.sw(BX, l.w(CX));
        for (x, y) in [(0, 8), (2, 6)] {
            l.sw(AX, w(x));
            l.mul16(w(y));
            l.op16(ADD, SI, l.w(AX));
            l.op16(ADC, DI, l.w(DX));
            l.op16(ADC, BX, l.w(CX));
        }
        l.sw(SI, l.w(CX));
        for (x, y) in [(0, 0xA), (2, 8), (4, 6)] {
            l.sw(AX, w(x));
            l.mul16(w(y));
            l.op16(ADD, DI, l.w(AX));
            l.op16(ADC, BX, l.w(DX));
            l.op16(ADC, SI, l.w(CX));
        }
        l.sw(DI, l.w(CX));
        for (x, y) in [(2, 0xA), (4, 8)] {
            l.sw(AX, w(x));
            l.mul16(w(y));
            l.op16(ADD, BX, l.w(AX));
            l.op16(ADC, SI, l.w(DX));
            l.op16(ADC, DI, l.w(CX));
        }
        l.sw(AX, w(4));
        l.mul16(w(0xA));
        l.op16(ADD, AX, l.w(SI));
        l.op16(ADC, DX, l.w(DI));
        // add sp,0xc: flags from the add
        let sp = l.w(4);
        let _ = sp;
    }
    // 12d1
    l.xchg16(BX, AX);
    l.sw(CX, pushed_dx);
    l.sw(BP, saved_bp);
    finish_mul(l, false);
}

/// 1305: A / B (B non-zero is checked by the caller stub).
pub fn real_div(l: &mut L) {
    l.op8(OR, AL, l.b(AL));
    if l.zf() {
        zero(l);
        return;
    }
    // 1309
    let saved_bp = l.w(BP);
    l.sw(BP, l.w(DX));
    l.op16(XOR, DX, l.w(DI));
    l.op16(OR, DI, 0x8000);
    l.op16(OR, BP, 0x8000);
    l.op16(AND, DX, 0x8000);
    l.xchg8(DL, AL);
    l.op8(SUB, DL, l.b(CL));
    l.op8(SBB, DH, l.b(AL));
    let mut stack: Vec<u32> = vec![l.w(DX)];
    l.sb(AL, 2);
    l.sw(DX, 1);
    let mut lbl = 0x1326u16;
    loop {
        match lbl {
            0x1326 => {
                l.op16(CMP, BP, l.w(DI));
                if l.zf() {
                    l.op16(CMP, BX, l.w(SI));
                    if l.zf() {
                        l.op8(CMP, AH, l.b(CH));
                    }
                }
                // 1330
                if !l.cf() {
                    l.op8(SUB, AH, l.b(CH));
                    l.op16(SBB, BX, l.w(SI));
                    l.op16(SBB, BP, l.w(DI));
                }
                lbl = 0x1338;
            }
            0x1338 => {
                l.sh16(RCL, DX);
                if l.cf() {
                    // 134d
                    l.dec8(AL);
                    if l.sf() {
                        break; // 135b
                    }
                    stack.push(l.w(DX));
                    let z = l.zf();
                    l.sw(DX, 1);
                    if z {
                        l.sb(DL, 0x40); // 1357
                    }
                    lbl = 0x133c;
                } else {
                    lbl = 0x133c;
                }
            }
            0x133c => {
                l.sh8(SHL, AH);
                l.sh16(RCL, BX);
                l.sh16(RCL, BP);
                if !l.cf() {
                    lbl = 0x1326;
                    continue;
                }
                l.op8(SUB, AH, l.b(CH));
                l.op16(SBB, BX, l.w(SI));
                l.op16(SBB, BP, l.w(DI));
                l.c.setf(CF, false);
                lbl = 0x1338;
            }
            _ => unreachable!(),
        }
    }
    // 135b
    l.sw(AX, l.w(DX));
    l.shl16_cl(AX, 6);
    l.sb(CL, 6);
    l.sw(BX, stack.pop().unwrap());
    l.sw(DX, stack.pop().unwrap());
    l.sw(CX, stack.pop().unwrap());
    l.sw(BP, saved_bp);
    l.not16(AX);
    l.not16(BX);
    l.op16(XOR, DX, 0xFFFF);
    if !l.sf() {
        l.sh16(RCL, AX);
        l.sh16(RCL, BX);
        l.sh16(RCL, DX);
        l.dec16(CX);
    }
    // 1375
    l.op16(ADD, CX, 0x8080);
    finish_mul(l, true);
}

/// 1393: magnitude/equality compare helper.
fn cmp_mag(l: &mut L) {
    l.op8(CMP, AL, l.b(CL));
    if !l.zf() {
        return;
    }
    l.op8(OR, AL, l.b(AL));
    if l.zf() {
        return;
    }
    l.op16(CMP, DX, l.w(DI));
    if !l.zf() {
        return;
    }
    l.op16(CMP, BX, l.w(SI));
    if !l.zf() {
        return;
    }
    l.op8(CMP, AH, l.b(CH));
}

/// 137c: compare A with B; result in flags as for unsigned `cmp`.
pub fn real_cmp(l: &mut L) {
    let dx = l.w(DX);
    l.op16(XOR, DX, l.w(DI));
    l.sw(DX, dx);
    if l.sf() {
        // signs differ
        let dx = l.w(DX);
        l.sh16(RCL, DX);
        l.sw(DX, dx);
        return;
    }
    // 1387
    l.test8(DH, 0x80);
    if l.zf() {
        cmp_mag(l);
        return;
    }
    cmp_mag(l);
    if l.zf() {
        return;
    }
    l.c.flags ^= CF; // cmc
}

/// 13a6: Longint DX:AX -> Real.
pub fn int_to_real(l: &mut L) {
    l.sw(BX, l.w(AX));
    l.op16(OR, BX, l.w(DX));
    if l.zf() {
        return;
    }
    l.sb(CH, l.b(DH));
    l.op16(OR, DX, l.w(DX));
    if l.sf() {
        l.neg16(DX);
        l.neg16(AX);
        l.op16(SBB, DX, 0);
    }
    // 13b9
    l.sw(BX, l.w(AX));
    l.sw(AX, 0xA0);
    l.op16(OR, DX, l.w(DX));
    if l.zf() {
        l.xchg16(BX, DX);
        l.sb(AL, 0x90);
        l.op8(OR, DH, l.b(DH));
        if l.zf() {
            l.xchg8(DL, DH);
            l.sb(AL, 0x88);
        }
    }
    // 13ce
    l.op16(OR, DX, l.w(DX));
    if !l.sf() {
        loop {
            // 13d2
            l.dec8(AL);
            l.op16(ADD, BX, l.w(BX));
            l.op16(ADC, DX, l.w(DX));
            if l.sf() {
                break;
            }
        }
    }
    // 13da
    l.op8(OR, CH, l.b(CH));
    if l.sf() {
        return;
    }
    l.op8(AND, DH, 0x7F);
}

/// 13e2: Real -> Longint in DX:AX; CH=0 truncate, CH=1 round. CF = overflow.
pub fn real_to_int(l: &mut L) {
    l.xchg16(BX, AX);
    l.sb(CL, 0xA0);
    l.op8(SUB, CL, l.b(BL));
    if l.cf() {
        return; // 1444
    }
    l.sb(BL, l.b(DH));
    l.op8(OR, DH, 0x80);
    l.op8(CMP, CL, 0x20);
    let mut lbl;
    if !l.cf() {
        // 1445
        l.sb(BH, l.b(DH));
        l.sw(AX, 0);
        l.sw(DX, 0);
        if !l.zf() {
            return; // 144f
        }
        lbl = 0x1421;
    } else {
        l.op8(CMP, CL, 0x10);
        if !l.cf() {
            l.sb(BH, l.b(AH));
            l.sw(AX, l.w(DX));
            l.op16(XOR, DX, l.w(DX));
            l.op8(SUB, CL, 0x10);
        }
        // 1401
        l.op8(CMP, CL, 8);
        if !l.cf() {
            l.sb(BH, l.b(AL));
            l.sb(AL, l.b(AH));
            l.sb(AH, l.b(DL));
            l.sb(DL, l.b(DH));
            l.op8(XOR, DH, l.b(DH));
            l.op8(SUB, CL, 8);
        }
        // 1413
        l.op8(OR, CL, l.b(CL));
        if !l.zf() {
            loop {
                l.sh16(SHR, DX);
                l.sh16(RCR, AX);
                l.sh8(RCR, BH);
                l.dec8(CL);
                if l.zf() {
                    break;
                }
            }
        }
        lbl = 0x1421;
    }
    let _ = lbl;
    // 1421
    l.op8(OR, CH, l.b(CH));
    if !l.zf() {
        l.op8(ADD, BH, l.b(BH));
        l.op16(ADC, AX, 0);
        l.op16(ADC, DX, 0);
        if l.cf() {
            return;
        }
    }
    // 142f
    l.sw(CX, l.w(AX));
    l.op16(OR, CX, l.w(DX));
    if l.zf() {
        return;
    }
    l.op8(OR, BL, l.b(BL));
    if l.sf() {
        l.neg16(DX);
        l.neg16(AX);
        l.op16(SBB, DX, 0);
    }
    // 1440
    l.op8(XOR, BL, l.b(DH));
    l.op8(ADD, BL, l.b(BL));
    lbl = 0;
    let _ = lbl;
}


// ----------------------------------------------------------------------
// Sin/Cos (seg10:159B/1588), lifted like the arithmetic above.

/// 14c4: Int(A): clear the fraction bits (exponent < 81h: 0; >= A8h: as is)
fn int_part(l: &mut L) {
    l.op8(CMP, AL, 0xA8);
    if !l.cf() {
        return;
    }
    l.sw(CX, l.w(AX));
    l.sw(SI, l.w(BX));
    l.sw(DI, l.w(DX));
    l.sb(AH, 0);
    l.sw(BX, 0);
    l.sw(DX, 0);
    l.op8(SUB, CL, 0x80);
    if l.cf() || l.zf() {
        l.op8(XOR, AL, l.b(AL)); // 1512: xor al, al (flags too)
        return;
    }
    loop {
        l.op8(CMP, CL, 0x10);
        if l.cf() {
            break;
        }
        l.sb(AH, l.b(BH));
        l.sw(BX, l.w(DX));
        l.sw(DX, 0xFFFF);
        l.op8(SUB, CL, 0x10);
    }
    l.op8(CMP, CL, 8);
    if !l.cf() {
        l.sb(AH, l.b(BL));
        l.sb(BL, l.b(BH));
        l.sb(BH, l.b(DL));
        l.sb(DL, l.b(DH));
        l.sb(DH, 0xFF);
        l.op8(SUB, CL, 8);
    }
    l.op8(OR, CL, l.b(CL));
    if !l.zf() {
        loop {
            l.c.setf(CF, true);
            l.sh16(RCR, DX);
            l.sh16(RCR, BX);
            l.sh8(RCR, AH);
            l.dec8(CL);
            if l.zf() {
                break;
            }
        }
    }
    l.op16(AND, DX, l.w(DI));
    l.op16(AND, BX, l.w(SI));
    l.op8(AND, AH, l.b(CH));
}

/// 1515: Frac(A) = A - Int(A)
fn frac(l: &mut L) {
    let (dx, bx, ax) = (l.w(DX), l.w(BX), l.w(AX));
    int_part(l);
    l.sw(CX, l.w(AX));
    l.sw(SI, l.w(BX));
    l.sw(DI, l.w(DX));
    l.sw(AX, ax);
    l.sw(BX, bx);
    l.sw(DX, dx);
    real_sub(l);
}

/// B preserved around an operation (149c/14a6/14b0/14ba)
fn keep_b(l: &mut L, f: fn(&mut L)) {
    let (cx, si, di) = (l.w(CX), l.w(SI), l.w(DI));
    f(l);
    l.sw(CX, cx);
    l.sw(SI, si);
    l.sw(DI, di);
}

fn set_b(l: &mut L, c: [u16; 3]) {
    l.sw(CX, c[0] as u32);
    l.sw(SI, c[1] as u32);
    l.sw(DI, c[2] as u32);
}

/// 18c0: P(A) = 1 + A * (c0 ... Horner over the table): c0 * A, then for
/// each further entry (+ c) * A, then + 1; table entries in CX:SI:DI order
fn poly_inner(l: &mut L, tab: &[[u16; 3]]) {
    let x2 = (l.w(AX), l.w(BX), l.w(DX));
    l.sw(AX, tab[0][0] as u32);
    l.sw(BX, tab[0][1] as u32);
    l.sw(DX, tab[0][2] as u32);
    let mut k = 0usize;
    loop {
        set_b(l, [x2.0 as u16, x2.1 as u16, x2.2 as u16]);
        real_mul(l);
        k += 1;
        if k == tab.len() {
            break;
        }
        set_b(l, tab[k]);
        real_add(l);
    }
    set_b(l, [0x81, 0, 0]);
    real_add(l);
}

/// 18a7: A * P(A^2) (poly_inner); CX, SI, DI end as A
fn poly(l: &mut L, tab: &[[u16; 3]]) {
    let x = (l.w(DX), l.w(BX), l.w(AX));
    l.sw(CX, x.2);
    l.sw(SI, x.1);
    l.sw(DI, x.0);
    real_mul(l);
    poly_inner(l, tab);
    l.sw(CX, x.2);
    l.sw(SI, x.1);
    l.sw(DI, x.0);
    real_mul(l);
}

const TWO_PI: [u16; 3] = [0x2183, 0xDAA2, 0x490F];

/// 159b: Sin(A)
fn sin(l: &mut L, tab: &[[u16; 3]]) {
    l.op8(CMP, AL, 0x6C);
    if l.cf() {
        return;
    }
    set_b(l, TWO_PI);
    let dx = l.w(DX);
    l.op8(AND, DH, 0x7F);
    real_cmp(l);
    l.sw(DX, dx);
    if !l.cf() {
        keep_b(l, real_div);
        let b = (l.w(CX), l.w(SI), l.w(DI));
        frac(l);
        l.sw(CX, b.0);
        l.sw(SI, b.1);
        l.sw(DI, b.2);
        keep_b(l, real_mul);
    }
    l.test8(DH, 0x80);
    if !l.zf() {
        keep_b(l, real_add);
    }
    l.dec8(CL);
    real_cmp(l);
    let saved = l.c.flags;
    if !l.cf() {
        keep_b(l, real_sub);
    }
    l.dec8(CL);
    real_cmp(l);
    if !l.cf() {
        l.inc8(CL);
        l.op8(OR, DH, 0x80);
        real_add(l);
    }
    l.op8(CMP, AL, 0x6C);
    if !l.cf() {
        poly(l, tab);
    }
    l.c.flags = saved;
    if l.cf() {
        return;
    }
    l.op8(OR, AL, l.b(AL));
    if l.zf() {
        return;
    }
    l.op8(XOR, DH, 0x80);
}

/// 1588: Cos(A) = Sin of -(A + pi/2) (negated unless zero)
fn cos(l: &mut L, tab: &[[u16; 3]]) {
    set_b(l, [0x2181, 0xDAA2, 0xC90F]);
    real_add(l);
    l.op8(OR, AL, l.b(AL));
    if !l.zf() {
        l.op8(XOR, DH, 0x80);
    }
    sin(l, tab);
}

/// the 7 polynomial coefficients at cs:15FC (as CX:SI:DI words)
fn sin_table(m: &mut Machine) -> [[u16; 3]; 7] {
    use crate::cpu::Bus;
    let b = m.hle.seg_bases[9] + 0x15FC;
    let mut t = [[0u16; 3]; 7];
    for (k, e) in t.iter_mut().enumerate() {
        for j in 0..3 {
            *e.get_mut(j).unwrap() = Bus::rd16(&mut m.hw, b + (k * 6 + j * 2) as u32);
        }
    }
    t
}

fn trig_stub(m: &mut Machine, f: fn(&mut L, &[[u16; 3]])) -> Result<(), String> {
    let t = sin_table(m);
    {
        let mut l = L { c: &mut m.cpu };
        f(&mut l, &t);
    }
    ret(m, Ret::Far(0))
}

// ----------------------------------------------------------------------
// Far entry stubs (seg10:1450..), as called by compiled code.

fn runerror(code: u16) -> Result<(), String> {
    Err(format!("Pascal runtime error {code} (Real overflow/invalid) – not expected in normal play"))
}

pub fn register(v: &mut Vec<Hook>) {
    let mut h = |off: u16, name: &'static str, f: fn(&mut Machine) -> Result<(), String>| {
        v.push(Hook { seg: 10, off, name, ret: Ret::Far(0), out: Out::AllFlags, f })
    };
    h(0x1450, "real_add", |m| stub(m, real_add, true));
    h(0x1456, "real_sub", |m| stub(m, real_sub, true));
    h(0x1462, "real_mul", |m| stub(m, real_mul, true));
    h(0x1468, "real_div", real_div_stub);
    h(0x1472, "real_cmp", |m| stub(m, real_cmp, false));
    h(0x1476, "real_from_int", |m| stub(m, int_to_real, false));
    h(0x147a, "real_trunc", |m| {
        m.cpu.set8(5, 0);
        stub(m, real_to_int, true)
    });
    h(0x159B, "real_sin", |m| trig_stub(m, sin));
    h(0x1588, "real_cos", |m| trig_stub(m, cos));
    h(0x1482, "real_round", |m| {
        m.cpu.set8(5, 1);
        stub(m, real_to_int, true)
    });
    h(0x14c4, "real_int", |m| far_stub(m, int_part));
    h(0x1515, "real_frac", |m| far_stub(m, frac));
    // the near register-interface routines behind the far entries
    let mut n = |off: u16, name: &'static str, f: fn(&mut Machine) -> Result<(), String>| {
        v.push(Hook { seg: 10, off, name, ret: Ret::Near(0), out: Out::AllFlags, f })
    };
    n(0x113b, "real_sub_n", |m| near_stub(m, real_sub));
    n(0x113f, "real_add_n", |m| near_stub(m, real_add));
    n(0x1202, "real_mul_n", |m| near_stub(m, real_mul));
    n(0x1305, "real_div_n", |m| near_stub(m, real_div));
    n(0x137c, "real_cmp_n", |m| near_stub(m, real_cmp));
    n(0x1393, "real_cmp_mag", |m| near_stub(m, cmp_mag));
    n(0x13a6, "real_from_int_n", |m| near_stub(m, int_to_real));
    n(0x13e2, "real_to_int_n", |m| near_stub(m, real_to_int));
    n(0x149c, "real_add_keep_b", |m| near_stub(m, |l| keep_b(l, real_add)));
    n(0x14a6, "real_sub_keep_b", |m| near_stub(m, |l| keep_b(l, real_sub)));
    n(0x14b0, "real_mul_keep_b", |m| near_stub(m, |l| keep_b(l, real_mul)));
    n(0x14ba, "real_div_keep_b", |m| near_stub(m, |l| keep_b(l, real_div)));
    n(0x18a7, "real_poly_odd", |m| poly_stub(m, poly));
    n(0x18c0, "real_poly", |m| poly_stub(m, poly_inner));
}

fn far_stub(m: &mut Machine, f: fn(&mut L)) -> Result<(), String> {
    {
        let mut l = L { c: &mut m.cpu };
        f(&mut l);
    }
    ret(m, Ret::Far(0))
}

fn near_stub(m: &mut Machine, f: fn(&mut L)) -> Result<(), String> {
    {
        let mut l = L { c: &mut m.cpu };
        f(&mut l);
    }
    ret(m, Ret::Near(0))
}

/// 18a7/18c0 take the table as CX entries at cs:DI (seg10)
fn poly_stub(m: &mut Machine, f: fn(&mut L, &[[u16; 3]])) -> Result<(), String> {
    use crate::cpu::Bus;
    let (n, di) = (m.cpu.cx() as usize, m.cpu.di() as u32);
    let b = m.hle.seg_bases[9];
    let mut t = vec![[0u16; 3]; n];
    for (k, e) in t.iter_mut().enumerate() {
        for (j, w) in e.iter_mut().enumerate() {
            *w = Bus::rd16(&mut m.hw, b + ((di + (k * 6 + j * 2) as u32) & 0xFFFF));
        }
    }
    {
        let mut l = L { c: &mut m.cpu };
        f(&mut l, &t);
    }
    ret(m, Ret::Near(0))
}

fn stub(m: &mut Machine, f: fn(&mut L), check_cf: bool) -> Result<(), String> {
    {
        let mut l = L { c: &mut m.cpu };
        f(&mut l);
    }
    if check_cf && m.cpu.getf(CF) {
        return runerror(205);
    }
    ret(m, Ret::Far(0))
}

fn real_div_stub(m: &mut Machine) -> Result<(), String> {
    {
        let mut l = L { c: &mut m.cpu };
        l.op8(OR, CL, l.b(CL));
        if l.zf() {
            return runerror(200);
        }
        real_div(&mut l);
    }
    if m.cpu.getf(CF) {
        return runerror(205);
    }
    ret(m, Ret::Far(0))
}
