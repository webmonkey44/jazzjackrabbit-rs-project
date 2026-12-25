//! Interrupt handlers the game installs itself (reached through the
//! interrupt vectors, so the function analysis did not list them).

use super::{g16, g8, ret, s16, Hook, Out, Ret};
use crate::cpu::{Bus, DS, EAX, EBX, ECX, EDI, EDX, ES, ESI};
use crate::machine::Machine;

pub fn register(v: &mut Vec<Hook>) {
    v.push(Hook { seg: 1, off: 0x3E8E, name: "timer_isr", ret: Ret::Iret, out: Out::None, f: timer_isr });
    v.push(Hook { seg: 7, off: 0x329E, name: "kbd_isr", ret: Ret::Iret, out: Out::None, f: kbd_isr });
    v.push(Hook { seg: 7, off: 0x32F5, name: "demo_kbd_isr", ret: Ret::Iret, out: Out::None, f: demo_kbd_isr });
}

/// the handler prologue: push ax bx cx dx si di ds es, push bp / mov bp,sp
/// with `locals` bytes below, and DS = DGROUP
fn isr_enter(m: &mut Machine, locals: u16) -> Result<(), String> {
    for r in [EAX, EBX, ECX, EDX, ESI, EDI] {
        let v = m.cpu.get16(r);
        m.cpu.push16(&mut m.hw, v);
    }
    for s in [DS, ES] {
        let v = m.cpu.sreg[s];
        m.cpu.push16(&mut m.hw, v);
    }
    let bp = m.cpu.bp();
    m.cpu.push16(&mut m.hw, bp);
    let sp = m.cpu.sp();
    m.cpu.set16(crate::cpu::EBP, sp);
    m.cpu.set16(crate::cpu::ESP, sp.wrapping_sub(locals));
    let dg = m.hle.seg_sels[10];
    m.cpu.load_seg(&mut m.hw, DS, dg).map_err(|f| format!("{f:?}"))
}

/// leave, pop the registers, iret
fn isr_leave(m: &mut Machine) -> Result<(), String> {
    let bp = m.cpu.bp();
    m.cpu.set16(crate::cpu::ESP, bp);
    let v = m.cpu.pop16(&mut m.hw);
    m.cpu.set16(crate::cpu::EBP, v);
    for s in [ES, DS] {
        let v = m.cpu.pop16(&mut m.hw);
        m.cpu.load_seg(&mut m.hw, s, v).map_err(|f| format!("{f:?}"))?;
    }
    for r in [EDI, ESI, EDX, ECX, EBX, EAX] {
        let v = m.cpu.pop16(&mut m.hw);
        m.cpu.set16(r, v);
    }
    ret(m, Ret::Iret)
}

/// seg1:3E8E  the timer interrupt (INT 8; the PIT is reprogrammed to
/// 1000 / 3E54h times the BIOS rate). Counts the 32-bit tick 3E42h; steps
/// the PC-speaker effect (seg9:364A) while sound is on (A54h) and one is
/// playing (E1FEh); counts the level clock (3E48h ticks of 45h = a second
/// off 3E4Ah). It adds 1000 to the accumulator 3E50h and, each time that
/// reaches 3E54h, counts 3E46h and chains to the old handler (far 3E58h,
/// as an interrupt), which acknowledges the PIC; otherwise it sends the
/// EOI itself.
fn timer_isr(m: &mut Machine) -> Result<(), String> {
    isr_enter(m, 2)?;
    let t = (g16(m, 0x3E44) as u32) << 16 | g16(m, 0x3E42) as u32;
    let t = t.wrapping_add(1);
    s16(m, 0x3E42, t as u16);
    s16(m, 0x3E44, (t >> 16) as u16);
    if g8(m, 0x0A54) != 0 && g8(m, 0xE1FE) != 0 {
        super::game::pcall(m, 9, 0x364A, &[])?;
    }
    let c = g16(m, 0x3E48).wrapping_sub(1);
    s16(m, 0x3E48, c);
    if (c as i16) <= 0 {
        let s = g16(m, 0x3E4A).wrapping_sub(1);
        s16(m, 0x3E4A, s);
        s16(m, 0x3E48, 0x45);
    }
    let acc = ((g16(m, 0x3E52) as u32) << 16 | g16(m, 0x3E50) as u32).wrapping_add(1000);
    s16(m, 0x3E50, acc as u16);
    s16(m, 0x3E52, (acc >> 16) as u16);
    let div = (g16(m, 0x3E56) as u32) << 16 | g16(m, 0x3E54) as u32;
    if acc as i32 >= div as i32 {
        let v = g16(m, 0x3E46).wrapping_add(1);
        s16(m, 0x3E46, v);
        let acc = acc.wrapping_sub(div);
        s16(m, 0x3E50, acc as u16);
        s16(m, 0x3E52, (acc >> 16) as u16);
        let (off, sel) = (g16(m, 0x3E58), g16(m, 0x3E5A));
        let fl = m.cpu.flags as u16;
        m.cpu.push16(&mut m.hw, fl);
        super::call_far(m, sel, off)?;
    } else {
        let ic = m.cpu.icount;
        m.hw.port_out(0x20, 0x20, 8, ic);
    }
    isr_leave(m)
}

/// seg7:32F5  the keyboard interrupt during a demo (installed by
/// seg7:332E): a key ends the demo (4274h = 0) unless E666h is set, then
/// E666h = 46h; the scan code is read (port 60h) and dropped, the PIC
/// acknowledged
fn demo_kbd_isr(m: &mut Machine) -> Result<(), String> {
    isr_enter(m, 0)?;
    if g16(m, 0x4274) != 0 && g8(m, 0xE666) == 0 {
        s16(m, 0x4274, 0);
    }
    super::s8(m, 0xE666, 0x46);
    let ic = m.cpu.icount;
    let _ = m.hw.port_in(0x60, 8, ic);
    m.cpu.set16(EAX, 0x20);
    let ic = m.cpu.icount;
    m.hw.port_out(0x20, 0x20, 8, ic);
    isr_leave(m)
}

/// seg7:329E  the keyboard interrupt (INT 9): reads the scan code (port
/// 60h); E0h prefixes are skipped; a make code sets its byte in the key
/// map 3DDEh, the last key 3DD4h and the any-key flag 796h, a break code
/// clears its byte. With 798h = 1 it chains to the old handler (far 3E3Eh,
/// as an interrupt, interrupts off), else it acknowledges the PIC itself.
fn kbd_isr(m: &mut Machine) -> Result<(), String> {
    isr_enter(m, 0)?;
    m.cpu.flags &= !crate::cpu::IF;
    let ic = m.cpu.icount;
    let al = m.hw.port_in(0x60, 8, ic) as u8;
    m.cpu.set16(EAX, al as u16);
    if al != 0xE0 {
        if al & 0x80 == 0 {
            m.cpu.set16(EBX, al as u16);
            super::s8(m, 0x3DD4, al);
            super::s8(m, 0x3DDE + al as u16, 1);
            super::s8(m, 0x0796, 1);
        } else {
            let k = al & 0x7F;
            m.cpu.set16(EAX, k as u16);
            m.cpu.set16(EBX, k as u16);
            super::s8(m, 0x3DDE + k as u16, 0);
        }
    }
    if g8(m, 0x0798) == 1 {
        let (off, sel) = (g16(m, 0x3E3E), g16(m, 0x3E40));
        let fl = m.cpu.flags as u16;
        m.cpu.push16(&mut m.hw, fl);
        super::call_far(m, sel, off)?;
    } else {
        m.cpu.flags |= crate::cpu::IF;
        let ic = m.cpu.icount;
        m.hw.port_out(0x20, 0x20, 8, ic);
    }
    isr_leave(m)
}
