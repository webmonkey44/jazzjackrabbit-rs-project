//! The "PC speaker" MASI driver (MDRV002D, "MASIPCSPEAKR" v1.01), chosen
//! for "no sound card": a stub. Init copies the caller's card set-up
//! through its own copy and reports no card (SI = 0); every other function
//! clears the registers. The game's PC speaker effects are its own code.
//!
//! Data: F8h..13Bh the card set-up copy (44h bytes), 13Ch the function
//! table (00h..1Dh).

use super::masi::{d32, d8, drv_data, lseg, sd32, sd8};
use super::{ret, Hook, Out, Ret, SEG_SPK};
use crate::cpu::{Bus, DF, DS, EAX, EBP, EBX, ECX, EDI, EDX, ES, ESI};
use crate::machine::Machine;

type R = Result<(), String>;

pub fn register(v: &mut Vec<Hook>) {
    v.push(Hook { seg: SEG_SPK, off: 0x0178, name: "spk_init", ret: Ret::Near(0), out: Out::All, f: |m: &mut Machine| { init(m)?; ret(m, Ret::Near(0)) } });
    v.push(Hook { seg: SEG_SPK, off: 0x01C2, name: "spk_nothing", ret: Ret::Near(0), out: Out::All, f: |m: &mut Machine| { nothing(m); ret(m, Ret::Near(0)) } });
    v.push(Hook { seg: SEG_SPK, off: 0x01D5, name: "spk_dispatch", ret: Ret::Far(0), out: Out::All, f: dispatch });
    v.push(Hook { seg: SEG_SPK, off: 0x01EE, name: "spk_dispatch_2c", ret: Ret::Far(0), out: Out::All, f: dispatch_2c });
}

/// `rep movsb` of 44h bytes, DS:SI -> ES:DI
fn copy44(m: &mut Machine) {
    let (sb, db) = (m.hw.sel_base(m.cpu.sreg[DS]), m.hw.sel_base(m.cpu.sreg[ES]));
    let (mut si, mut di) = (m.cpu.si(), m.cpu.di());
    for _ in 0..0x44 {
        let v = Bus::rd8(&mut m.hw, sb + si as u32);
        Bus::wr8(&mut m.hw, db + di as u32, v);
        si = si.wrapping_add(1);
        di = di.wrapping_add(1);
    }
    m.cpu.set_si(si);
    m.cpu.set_di(di);
    m.cpu.set_cx(0);
}

/// 0178 (fn 00)  init: the set-up (far ESI) in and back out; SI = 0 (no
/// card), AX = 0
fn init(m: &mut Machine) -> R {
    let esi = m.cpu.r[ESI];
    m.cpu.flags &= !DF;
    let ds0 = m.cpu.sreg[DS];
    m.cpu.r[ECX] = esi >> 16;
    lseg(m, DS, (esi >> 16) as u16)?;
    m.cpu.set_di(0xF8);
    copy44(m);
    lseg(m, DS, ds0)?;
    let v = d32(m, 0x34);
    sd32(m, 0xFC, v);
    let v = d32(m, 0x38);
    sd32(m, 0x100, v);
    m.cpu.r[EAX] = v;
    let v = d8(m, 0x16);
    sd8(m, 0x104, v);
    let v = d8(m, 0x17);
    sd8(m, 0x105, v);
    m.cpu.set8(0, v);
    m.cpu.set_di(esi as u16);
    m.cpu.r[ESI] = esi >> 16;
    lseg(m, ES, (esi >> 16) as u16)?;
    m.cpu.set_si(0xF8);
    copy44(m);
    m.cpu.set_si(0);
    m.cpu.set_ax(0);
    Ok(())
}

/// 01C2 (fn 01..1Dh)  nothing: EAX, EBX, ECX, EDX, ESI, EDI = 0
fn nothing(m: &mut Machine) {
    for r in [EAX, EBX, ECX, EDX, ESI, EDI] {
        m.cpu.r[r] = 0;
    }
}

/// 01D5 (far entry, header +28h)  dispatch BX; DS = ES = the driver's
/// data; DS, ES, EBP preserved
fn dispatch(m: &mut Machine) -> R {
    let (ds0, es0, ebp0) = (m.cpu.sreg[DS], m.cpu.sreg[ES], m.cpu.r[EBP]);
    m.cpu.push16(&mut m.hw, ds0);
    m.cpu.push16(&mut m.hw, es0);
    m.cpu.push32(&mut m.hw, ebp0);
    let ax = m.cpu.ax();
    m.cpu.push16(&mut m.hw, ax);
    let d = drv_data(m);
    lseg(m, DS, d)?;
    lseg(m, ES, d)?;
    m.cpu.pop16(&mut m.hw);
    let b = m.cpu.get16(EBX).wrapping_shl(1);
    m.cpu.set16(EBX, b);
    let f = super::masi::d16(m, 0x13C_u16.wrapping_add(b));
    super::call_near_drv(m, SEG_SPK, f)?;
    m.cpu.r[EBP] = m.cpu.pop32(&mut m.hw);
    let es = m.cpu.pop16(&mut m.hw);
    lseg(m, ES, es)?;
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)?;
    ret(m, Ret::Far(0))
}

/// 01EE (far entry, header +2Ch)  dispatch with only DS switched
fn dispatch_2c(m: &mut Machine) -> R {
    let ds0 = m.cpu.sreg[DS];
    m.cpu.push16(&mut m.hw, ds0);
    let d = drv_data(m);
    m.cpu.push16(&mut m.hw, d);
    m.cpu.pop16(&mut m.hw);
    lseg(m, DS, d)?;
    let b = m.cpu.get16(EBX).wrapping_shl(1);
    m.cpu.set16(EBX, b);
    let f = super::masi::d16(m, 0x13C_u16.wrapping_add(b));
    super::call_near_drv(m, SEG_SPK, f)?;
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)?;
    ret(m, Ret::Far(0))
}
