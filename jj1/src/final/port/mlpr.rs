//! The MASI line processor (MDRV000D.MUS): the music sequencer, a tracker
//! player. Each sequencer tick (49Eh output samples, called by the sound
//! card driver's poll through far [2BEh] -> 07DAh) steps the song: every
//! [18Ah] ticks a pattern row (notes, instruments, volumes, effects for
//! [164h] channels), in between the running effects (slides, portamento,
//! vibrato, tremolo, arpeggio, retrigger, note cut / delay). Voices are
//! driven through the card driver's voice calls (far [1BCh], BX =
//! function). Data is DS-relative (the driver's data selector).
//!
//! Data: 160h song ended, 161h volume-ramp flag, 164h channels, 16Ch
//! pattern list, 170h instrument records, 174h instrument map, 178h order
//! commands, 180h row (dword), 184h rows in pattern, 189h tick, 18Ah speed,
//! 18Bh tempo, 18Ch far pattern pointer, 190h far pattern, 194h/195h row
//! delay, 196h pending jump (1 loop, 2 break), 197h loop count, 19Ch break
//! row, 1A0h loop row, 1A4h last row, 1A8h order index (dword), 1B0h row
//! offsets, 1B4h order list, 1BCh card driver entry; 640h sine table,
//! 660h note periods, 678h C4 speeds, 698h row flags, 699h instrument
//! loaded, 69Ah row length, 69Ch the current instrument (60h bytes),
//! 6FCh far pointer to it, 700h new volume (FFh none), 701h new period,
//! 703h effect parameter sizes.
//!
//! Channel records (24h bytes from 1C0h): +0 note (octave << 4 | note),
//! +1 instrument, +2 effect, +3 parameter, +4 flags, +5 volume, +7 volume
//! copy, +8 voice (FFh none), +9 pan, +0Ah channel volume, +0Ch C4 speed,
//! +10h sample offset, +14h saved offset, +18h period, +1Ah portamento
//! target, +1Ch note copy, +1Dh volume-slide memory (bit 7 up), +1Eh
//! portamento speed, +1Fh vibrato speed/depth, +20h vibrato position,
//! +21h tremolo speed/depth, +22h tremolo position, +23h waveforms.

use super::masi::{d16, d32, d8, drv_data, lseg, sd16, sd32, sd8};
use super::{ret, Hook, Out, Ret, SEG_MLPR};
use crate::cpu::{Bus, CS, DS, EAX, EBX, ECX, EDI, EDX, ES, ESI};
use crate::machine::Machine;

type R = Result<(), String>;

/// JAZZ_MASI_LOG: report each effect / order command the first time it runs
fn seen(kind: usize, code: u8) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEEN: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];
    if std::env::var_os("JAZZ_MASI_LOG").is_none() {
        return;
    }
    let (w, b) = (kind * 4 + (code as usize >> 6), 1u64 << (code & 63));
    if SEEN[w].fetch_or(b, Ordering::Relaxed) & b == 0 {
        eprintln!("[mlpr] {} {code:02x} first used", ["row effect", "tick effect", "order command"][kind]);
    }
}

pub fn register(v: &mut Vec<Hook>) {
    v.push(Hook { seg: SEG_MLPR, off: 0x07DA, name: "mlpr_tick", ret: Ret::Far(0), out: Out::Al, f: mlpr_tick });
    v.push(Hook { seg: SEG_MLPR, off: 0x075E, name: "mlpr_dispatch", ret: Ret::Far(0), out: Out::All, f: mlpr_dispatch });
    v.push(Hook { seg: SEG_MLPR, off: 0x0774, name: "mlpr_init", ret: Ret::Near(0), out: Out::All, f: mlpr_init });
    v.push(Hook { seg: SEG_MLPR, off: 0x07AE, name: "mlpr_reset_channels", ret: Ret::Near(0), out: Out::All, f: mlpr_reset_channels });
    v.push(Hook { seg: SEG_MLPR, off: 0x07F8, name: "mlpr_instrument_table", ret: Ret::Near(0), out: Out::All, f: mlpr_instrument_table });
    v.push(Hook { seg: SEG_MLPR, off: 0x09AC, name: "mlpr_find_pattern", ret: Ret::Near(0), out: Out::All, f: mlpr_find_pattern });
    v.push(Hook { seg: SEG_MLPR, off: 0x09E9, name: "mlpr_row_table", ret: Ret::Near(0), out: Out::All, f: mlpr_row_table });
}

const CH0: u16 = 0x1C0;

fn lin(m: &Machine, s: u16, o: u16) -> u32 {
    m.hw.sel_base(s).wrapping_add(o as u32)
}
fn fr8(m: &mut Machine, s: u16, o: u16) -> u8 {
    let a = lin(m, s, o);
    Bus::rd8(&mut m.hw, a)
}
fn fr16(m: &mut Machine, s: u16, o: u16) -> u16 {
    let a = lin(m, s, o);
    Bus::rd16(&mut m.hw, a)
}
fn fr32(m: &mut Machine, s: u16, o: u16) -> u32 {
    let a = lin(m, s, o);
    Bus::rd32(&mut m.hw, a)
}
fn fw16(m: &mut Machine, s: u16, o: u16, v: u16) {
    let a = lin(m, s, o);
    Bus::wr16(&mut m.hw, a, v)
}
/// a far pointer at DS:o -> (selector, offset)
fn far(m: &mut Machine, o: u16) -> (u16, u16) {
    (d16(m, o + 2), d16(m, o))
}

/// a voice call into the card driver (far [1BCh], BX = function)
fn card(m: &mut Machine, bx: u16) -> R {
    m.cpu.set16(EBX, bx);
    let (s, o) = far(m, 0x1BC);
    super::call_far(m, s, o)
}

/// MLPR 07DA (far entry, header +2Ch)  one sequencer tick; AL = 1 once
/// the song has ended
fn mlpr_tick(m: &mut Machine) -> R {
    let ds0 = m.cpu.sreg[DS];
    m.cpu.push16(&mut m.hw, ds0);
    let d = drv_data(m);
    m.cpu.set16(EAX, d);
    lseg(m, DS, d)?;
    tick(m)?;
    let al = d8(m, 0x160);
    m.cpu.set8(0, al);
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)?;
    ret(m, Ret::Far(0))
}

/// 0A52  count the tick; at the row speed step the row (pending jumps,
/// row delay, pattern end -> the next order command), else the effects
fn tick(m: &mut Machine) -> R {
    let t = d8(m, 0x189).wrapping_add(1);
    sd8(m, 0x189, t);
    if t < d8(m, 0x18A) {
        effects_tick(m)?;
        if d8(m, 0x196) > 2 {
            return next_order(m);
        }
        return Ok(());
    }
    sd8(m, 0x189, 0);
    let r = d32(m, 0x180).wrapping_add(1);
    sd32(m, 0x180, r);
    let nd = d8(m, 0x195);
    if nd != 0 {
        sd8(m, 0x194, nd);
        sd8(m, 0x195, 0);
    }
    let dl = d8(m, 0x194);
    if dl != 0 {
        let dl = dl.wrapping_sub(1);
        sd8(m, 0x194, dl);
        if dl != 0 {
            let r = d32(m, 0x180).wrapping_sub(1);
            sd32(m, 0x180, r);
        }
    }
    let j = d8(m, 0x196);
    if j != 0 {
        sd8(m, 0x196, 0);
        if j == 1 {
            let bx = d16(m, 0x1A0);
            goto_row(m, bx);
            return row_or_effects(m);
        }
        if j == 2 {
            return order_end(m);
        }
    }
    let bx = d16(m, 0x180);
    if bx >= d16(m, 0x1A4) {
        return order_end(m);
    }
    goto_row(m, bx);
    if d8(m, 0x196) > 2 {
        return next_order(m);
    }
    row_or_effects(m)
}

/// 0ACE
fn order_end(m: &mut Machine) -> R {
    sd32(m, 0x19C, 0);
    sd8(m, 0x196, 0);
    next_order(m)
}

/// 0ADC  run the order commands up to the next pattern
fn next_order(m: &mut Machine) -> R {
    commands(m)?;
    sd8(m, 0x194, 0);
    if d8(m, 0x160) == 1 {
        return Ok(());
    }
    row_or_effects(m)
}

/// 0AEC
fn row_or_effects(m: &mut Machine) -> R {
    if d8(m, 0x194) == 0 {
        new_row(m)
    } else {
        effects_tick(m)
    }
}

/// 0B06  the effects of every channel between rows
fn effects_tick(m: &mut Machine) -> R {
    let mut n = d16(m, 0x164);
    let mut si = CH0;
    loop {
        sd8(m, 0x700, 0xFF);
        sd16(m, 0x701, 0);
        vol_reset(m, si);
        tick_effect(m, si)?;
        apply(m, si)?;
        si = si.wrapping_add(0x24);
        n = n.wrapping_sub(1);
        if n == 0 {
            return Ok(());
        }
    }
}

/// 0B21 / 0BE4  a new period [701h] -> the voice frequency 0DCB000h /
/// period Hz; a new volume [700h] (unless the channel is muted, flag 1)
/// scaled by the channel volume -> the voice volume (FFh: unchanged)
fn apply(m: &mut Machine, si: u16) -> R {
    let p = d16(m, 0x701);
    if p != 0 {
        let hz = 0xDC_B000u32 / p as u32;
        m.cpu.r[ECX] = hz;
        let v = d8(m, si + 8);
        m.cpu.set8(0, v);
        card(m, 0x14)?;
    }
    let mut cl = 0xFF;
    let nv = d8(m, 0x700);
    if nv != 0xFF && d8(m, si + 4) & 1 == 0 {
        let ax = (nv.wrapping_shl(1)) as u16 * d8(m, si + 0x0A) as u16;
        let mut ah = (ax >> 8) as u8;
        if ah != 0 {
            ah = ah.wrapping_add(1);
        }
        cl = ah >> 1;
    }
    m.cpu.set8(1, cl);
    let v = d8(m, si + 8);
    m.cpu.set8(0, v);
    card(m, 0x10)
}

/// 0A3B  the volume copy +7 steps down by 2 (to 0 unless ramping, 161h)
fn vol_reset(m: &mut Machine, si: u16) {
    if !(d8(m, 0x161) != 0 && d8(m, si + 7) > 1) {
        sd8(m, si + 7, 2);
    }
    let v = d8(m, si + 7).wrapping_sub(2);
    sd8(m, si + 7, v);
}

/// 0B7A  a new row: clear the notes and effects, then the row's entries
/// (word length, then per entry: flags, channel, the fields flagged)
fn new_row(m: &mut Machine) -> R {
    let mut n = d16(m, 0x164);
    let mut s = CH0;
    loop {
        sd8(m, s, 0);
        sd8(m, s + 2, 0);
        s = s.wrapping_add(0x24);
        n = n.wrapping_sub(1);
        if n == 0 {
            break;
        }
    }
    let (es, mut di) = far(m, 0x18C);
    let len = fr16(m, es, di);
    sd16(m, 0x69A, len);
    let start = di;
    di = di.wrapping_add(2);
    while d16(m, 0x69A) != di.wrapping_sub(start) {
        let f = fr8(m, es, di);
        di = di.wrapping_add(1);
        sd8(m, 0x698, f);
        let ch = fr8(m, es, di) as u16;
        di = di.wrapping_add(1);
        let si = CH0.wrapping_add(ch.wrapping_mul(0x24));
        sd8(m, 0x700, 0xFF);
        sd16(m, 0x701, 0);
        vol_reset(m, si);
        if d8(m, si + 8) == 0xFF {
            m.cpu.set16(ECX, 0xFF00 | ch);
            m.cpu.set8(2, 2);
            card(m, 0x0B)?;
            let bl = m.cpu.get16(EBX) as u8;
            sd8(m, si + 8, bl);
        }
        row_note(m, si, es, &mut di)?;
        apply(m, si)?;
    }
    Ok(())
}

/// 0C3B  one row entry for channel SI: note, instrument, volume, effect
/// (as flagged in 698h); a note starts the instrument's sample
fn row_note(m: &mut Machine, si: u16, es: u16, di: &mut u16) -> R {
    sd8(m, 0x699, 0);
    let f = d8(m, 0x698);
    if f & 0x80 != 0 {
        let a = fr8(m, es, *di);
        sd8(m, si, a);
        sd8(m, si + 0x1C, a);
        *di = di.wrapping_add(1);
    }
    if f & 0x40 != 0 {
        let a = fr8(m, es, *di);
        sd8(m, si + 1, a);
        *di = di.wrapping_add(1);
        load_instrument(m, si, 0);
    }
    if f & 0x20 != 0 {
        let a = fr8(m, es, *di).min(0x7F);
        sd8(m, si + 5, a);
        sd8(m, 0x700, a);
        sd8(m, si + 7, a);
        *di = di.wrapping_add(1);
    }
    if f & 0x10 != 0 {
        let b = fr8(m, es, *di);
        sd8(m, si + 2, b);
        let sz = d8(m, 0x703 + b as u16);
        if sz != 0 {
            let p = fr8(m, es, di.wrapping_add(1));
            sd8(m, si + 3, p);
        }
        *di = di.wrapping_add(sz as u16).wrapping_add(1);
    }
    sd16(m, 0x18C, *di);
    let note = d8(m, si);
    if note == 0xFF {
        sd8(m, si, 0);
        sd8(m, si + 0x1C, 0);
        sd8(m, si + 5, 0);
        return row_effect(m, si);
    }
    if note == 0 {
        return row_effect(m, si);
    }
    match d8(m, si + 2) {
        0x48 => {
            let a = d8(m, si + 3);
            set_c4spd(m, si, a);
        }
        0x0F | 0x10 | 0x11 => {
            let n = d8(m, si);
            let p = note_period(m, si, n)?;
            sd16(m, si + 0x1A, p);
            return row_effect(m, si);
        }
        _ => {}
    }
    if d8(m, 0x699) != 1 {
        load_instrument(m, si, 1);
    }
    match d8(m, si + 2) {
        0x2D => restore_offset(m, si),
        0x29 => sample_offset(m, si),
        _ => {}
    }
    let n = d8(m, si);
            let p = note_period(m, si, n)?;
    sd16(m, si + 0x18, p);
    sd16(m, 0x701, p);
    if d8(m, si + 2) == 0x2C {
        let a = d8(m, si + 3);
        return note_delay(m, si, a);
    }
    let w = d8(m, si + 0x23);
    sd8(m, si + 0x20, (w & 4 == 0) as u8);
    sd8(m, si + 0x22, (w & 0x40 == 0) as u8);
    if d8(m, 0x699) == 1 {
        let v = d8(m, si + 8);
        m.cpu.set8(0, v);
        card(m, 0x0F)?;
        let v = d8(m, si + 8);
        sd8(m, 0x6CF, v);
        m.cpu.r[EAX] = d32(m, si + 0x10);
        m.cpu.r[ECX] = d32(m, 0x6FC);
        m.cpu.set8(2, 2);
        card(m, 0x0C)?;
        let al = m.cpu.al();
        sd8(m, si + 8, al);
    }
    row_effect(m, si)
}

/// 0D59  copy the channel's instrument record (through the instrument map
/// 174h and the record table 170h) to 69Ch; its C4 speed to the channel;
/// DL = 0: the instrument's volume (and the slide memory cleared)
fn load_instrument(m: &mut Machine, si: u16, dl: u8) {
    sd8(m, 0x699, 1);
    let bx2 = (d8(m, si + 1) as u16) << 1;
    let (s174, o174) = far(m, 0x174);
    let b = fr8(m, s174, o174.wrapping_add(bx2));
    let bx = ((bx2 & 0xFF00) | b as u16).wrapping_shl(2);
    let (s170, o170) = far(m, 0x170);
    let ro = fr16(m, s170, o170.wrapping_add(bx));
    let rs = fr16(m, s170, o170.wrapping_add(bx).wrapping_add(2));
    for k in 0..0x60u16 {
        let v = fr8(m, rs, ro.wrapping_add(k));
        sd8(m, 0x69C + k, v);
    }
    sd32(m, 0x6E1, 0);
    let p = d8(m, si + 9);
    sd8(m, 0x6DF, p);
    let c = d32(m, 0x6E5);
    sd32(m, si + 0x0C, c);
    let mut al = d8(m, si + 5);
    if dl == 0 {
        sd8(m, si + 0x1D, 0);
        al = d8(m, 0x6E0);
    }
    sd8(m, si + 5, al);
    sd8(m, 0x700, al);
    sd8(m, si + 7, al);
    sd8(m, 0x6E0, 0xFF);
    sd32(m, si + 0x10, 0);
    if d8(m, si + 4) & 2 != 0 {
        let v = d8(m, 0x6DE) | 1;
        sd8(m, 0x6DE, v);
    }
    if d8(m, si + 4) & 4 != 0 {
        let v = d8(m, 0x6DE) | 2;
        sd8(m, 0x6DE, v);
    }
}

/// 0A14  the period of note CL (octave << 4 | note): table 660h * 21000h
/// >> octave / the channel's C4 speed
fn note_period(m: &mut Machine, si: u16, cl: u8) -> Result<u16, String> {
    let b = d16(m, 0x660 + 2 * (cl & 0xF) as u16) as u32;
    let b = b.wrapping_mul(0x21000) >> (cl >> 4);
    let dv = d32(m, si + 0x0C) as i32;
    if dv == 0 {
        return Err("mlpr: C4 speed 0 (original: #DE)".into());
    }
    let q = (b as i32 as i64) / dv as i64;
    if q > i32::MAX as i64 || q < i32::MIN as i64 {
        return Err("mlpr: period overflow (original: #DE)".into());
    }
    Ok(q as u16)
}

/// 0E08  the row effects (tick 0)
fn row_effect(m: &mut Machine, si: u16) -> R {
    let ax = d8(m, si + 3) as u16;
    let al = ax as u8;
    seen(0, d8(m, si + 2));
    match d8(m, si + 2) {
        0x0B => porta_up(m, si, ax),
        0x0D => porta_down(m, si, ax),
        0x01 => vol_up(m, si),
        0x03 => vol_down(m, si),
        0x16 => {
            let v = (d8(m, si + 0x23) & 0xF0) | al;
            sd8(m, si + 0x23, v);
        }
        0x48 => set_c4spd(m, si, al),
        0x20 => {
            let v = (d8(m, si + 0x23) & 0x0F) | al.wrapping_shl(4);
            sd8(m, si + 0x23, v);
        }
        0x2D => restore_offset(m, si),
        0x29 => sample_offset(m, si),
        0x34 => {
            sd16(m, 0x19C, ax);
            sd8(m, 0x196, 2);
        }
        0x3D => {
            if al != 0 {
                sd8(m, 0x189, 0);
                sd8(m, 0x18A, al);
            }
        }
        0x3E => {
            sd8(m, 0x18B, al);
            m.cpu.set16(EAX, ax);
            card(m, 6)?;
        }
        0x35 => pattern_loop(m, al),
        0x49 => sd8(m, si + 9, al),
        0x36 => {
            if d8(m, 0x194) == 0 {
                sd8(m, 0x195, al);
            }
        }
        0x2A => retrigger(m, si, al)?,
        0x2B => note_cut(m, si, al),
        0x2C => note_delay(m, si, al)?,
        _ => {
            let p = d16(m, si + 0x18);
            sd16(m, 0x701, p);
        }
    }
    Ok(())
}

/// 0E94  the effects on the ticks between rows
fn tick_effect(m: &mut Machine, si: u16) -> R {
    let ax = d8(m, si + 3) as u16;
    let al = ax as u8;
    seen(1, d8(m, si + 2));
    match d8(m, si + 2) {
        0x47 => arpeggio(m, si, al)?,
        0x0C => porta_up(m, si, ax),
        0x0E => porta_down(m, si, ax),
        0x0F => tone_porta(m, si, al),
        0x15 => {
            set_speed_depth(m, si + 0x1F, al);
            vibrato(m, si);
        }
        0x10 => {
            tone_porta(m, si, 0);
            vol_up(m, si);
        }
        0x11 => {
            tone_porta(m, si, 0);
            vol_down(m, si);
        }
        0x17 => {
            vibrato(m, si);
            vol_up(m, si);
        }
        0x18 => {
            vibrato(m, si);
            vol_down(m, si);
        }
        0x2A => retrigger(m, si, al)?,
        0x2B => note_cut(m, si, al),
        0x2C => note_delay(m, si, al)?,
        0x1F => {
            set_speed_depth(m, si + 0x21, al);
            tremolo(m, si);
        }
        0x02 | 0x05 => vol_up(m, si),
        0x04 => vol_down(m, si),
        _ => {}
    }
    Ok(())
}

/// 0F06  volume slide up by the parameter (0: the remembered slide, in
/// its direction)
fn vol_up(m: &mut Machine, si: u16) {
    let mut al = d8(m, si + 3);
    if al == 0 {
        let mem = d8(m, si + 0x1D);
        al = mem & 0x7F;
        if mem & 0x80 == 0 {
            return slide_down(m, si, al);
        }
    }
    slide_up(m, si, al)
}
/// 0F38  volume slide down
fn vol_down(m: &mut Machine, si: u16) {
    let mut al = d8(m, si + 3);
    if al == 0 {
        let mem = d8(m, si + 0x1D);
        al = mem & 0x7F;
        if mem & 0x80 != 0 {
            return slide_up(m, si, al);
        }
    }
    slide_down(m, si, al)
}
fn slide_up(m: &mut Machine, si: u16, al: u8) {
    sd8(m, si + 0x1D, al | 0x80);
    let v = d8(m, si + 5).wrapping_add(al);
    sd8(m, si + 5, if v >= 0x7F { 0x7F } else { v });
    set_vol(m, si);
}
fn slide_down(m: &mut Machine, si: u16, al: u8) {
    sd8(m, si + 0x1D, al);
    let v = d8(m, si + 5).wrapping_sub(al);
    sd8(m, si + 5, if v & 0x80 != 0 { 0 } else { v });
    set_vol(m, si);
}
fn set_vol(m: &mut Machine, si: u16) {
    let v = d8(m, si + 5);
    sd8(m, 0x700, v);
    sd8(m, si + 7, v);
}

/// 0F62  period down (pitch up), not below 1C4h
fn porta_up(m: &mut Machine, si: u16, ax: u16) {
    let p = d16(m, si + 0x18).wrapping_sub(ax).max(0x1C4);
    sd16(m, si + 0x18, p);
    sd16(m, 0x701, p);
}
/// 0F7C  period up (pitch down), not above 0D60h
fn porta_down(m: &mut Machine, si: u16, ax: u16) {
    let p = d16(m, si + 0x18).wrapping_add(ax).min(0xD60);
    sd16(m, si + 0x18, p);
    sd16(m, 0x701, p);
}

/// 0F96  tone portamento towards +1Ah at speed AL (0: the last speed)
fn tone_porta(m: &mut Machine, si: u16, al: u8) {
    let mut cx = d8(m, si + 0x1E);
    if al != 0 {
        cx = al;
    }
    sd8(m, si + 0x1E, cx);
    let cx = cx as i16;
    let ax = d16(m, si + 0x18) as i16;
    let bx = d16(m, si + 0x1A) as i16;
    if ax == bx {
        return;
    }
    let r = if ax > bx {
        let r = ax.wrapping_sub(cx);
        if r < bx { bx } else { r }
    } else {
        let r = ax.wrapping_add(cx);
        if r > bx { bx } else { r }
    };
    sd16(m, si + 0x18, r as u16);
    sd16(m, 0x701, r as u16);
}

/// 0FE4 / 107A  a nonzero parameter replaces the nibbles it sets
fn set_speed_depth(m: &mut Machine, at: u16, al: u8) {
    if al == 0 {
        return;
    }
    let mut cl = d8(m, at);
    if al & 0x0F != 0 {
        cl = (cl & 0xF0) | (al & 0x0F);
    }
    if al & 0xF0 != 0 {
        cl = (cl & 0x0F) | (al & 0xF0);
    }
    sd8(m, at, cl);
}

/// the waveform value at position index (0..31): sine table, ramp, square
fn wave(m: &mut Machine, kind: u8, idx: u8, ramp_down: bool) -> u8 {
    if kind == 0 {
        return d8(m, 0x640 + idx as u16);
    }
    let a = idx.wrapping_shl(3);
    if kind != 1 {
        0xFF
    } else if ramp_down {
        0xFF - a
    } else {
        a
    }
}

/// 1003  vibrato: period +- depth * wave >> 7 (to 701h only)
fn vibrato(m: &mut Machine, si: u16) {
    let pos = d8(m, si + 0x20);
    let kind = d8(m, si + 0x23) & 3;
    let cl = wave(m, kind, (pos >> 2) & 0x1F, (pos as i8) < 0);
    let sd = d8(m, si + 0x1F);
    let cx = (((sd & 0xF) << 2) as u16 * cl as u16) >> 7;
    let p = d16(m, si + 0x18);
    let ax = if (pos as i8) >= 0 { p.wrapping_add(cx) } else { p.wrapping_sub(cx) };
    sd16(m, 0x701, ax);
    sd8(m, si + 0x20, pos.wrapping_add((sd >> 2) & 0x3C));
}

/// 1099  tremolo: volume +- depth * wave >> 6 (to 700h only). The ramp
/// wave's direction test reads the vibrato position with an unsigned
/// compare against 0 (always "up"), as in the original.
fn tremolo(m: &mut Machine, si: u16) {
    let pos = d8(m, si + 0x22);
    let kind = (d8(m, si + 0x23) >> 4) & 3;
    let cl = wave(m, kind, (pos >> 2) & 0x1F, false);
    let sd = d8(m, si + 0x21);
    let c = (((sd & 0xF) as u16 * cl as u16) >> 6) as u8;
    let v = d8(m, si + 5);
    let (mut al, carry) = if (pos as i8) >= 0 { v.overflowing_add(c) } else { v.overflowing_sub(c) };
    if carry {
        al = 0;
    }
    if (al as i8) >= 0x7F {
        al = 0x7F;
    }
    sd8(m, 0x700, al);
    sd8(m, si + 0x22, pos.wrapping_add((sd >> 2) & 0x3C));
}

/// 1114  sample offset: the 3 bytes before the row pointer
fn sample_offset(m: &mut Machine, si: u16) {
    let (s, o) = far(m, 0x18C);
    let v = (fr8(m, s, o.wrapping_sub(1)) as u32) << 16 | (fr8(m, s, o.wrapping_sub(2)) as u32) << 8 | fr8(m, s, o.wrapping_sub(3)) as u32;
    sd32(m, si + 0x14, v);
    sd32(m, si + 0x10, v);
}
/// 119A  the saved sample offset again
fn restore_offset(m: &mut Machine, si: u16) {
    let v = d32(m, si + 0x14);
    sd32(m, si + 0x10, v);
}

/// 1138  retrigger every AL ticks (on tick 0 only without a new note)
fn retrigger(m: &mut Machine, si: u16, al: u8) -> R {
    if al == 0 {
        return Ok(());
    }
    let t = d8(m, 0x189);
    if t == 0 && d8(m, si) != 0 {
        return Ok(());
    }
    if t % al != 0 {
        return Ok(());
    }
    m.cpu.r[ECX] = 0;
    let v = d8(m, si + 8);
    m.cpu.set8(0, v);
    card(m, 0x0D)
}

/// 1168  note cut at tick AL
fn note_cut(m: &mut Machine, si: u16, al: u8) {
    if al == d8(m, 0x189) {
        sd8(m, si + 5, 0);
        sd8(m, 0x700, 0);
    }
}

/// 1178  note delay: the voice restarts at tick AL (with the volume)
fn note_delay(m: &mut Machine, si: u16, al: u8) -> R {
    let mut cl = 0xFF;
    if al == d8(m, 0x189) && d8(m, si) != 0 {
        m.cpu.r[ECX] = 0;
        let v = d8(m, si + 8);
        m.cpu.set8(0, v);
        card(m, 0x0D)?;
        cl = d8(m, si + 5);
    }
    sd8(m, 0x700, cl);
    Ok(())
}

/// 11AC  pattern loop: 0 marks the row; else jump back AL times
fn pattern_loop(m: &mut Machine, al: u8) {
    if al == 0 {
        let r = d16(m, 0x180);
        sd16(m, 0x1A0, r);
        return;
    }
    let c = d8(m, 0x197);
    if c == 0 {
        sd8(m, 0x197, al);
    } else {
        let c = c.wrapping_sub(1);
        sd8(m, 0x197, c);
        if c == 0 {
            return;
        }
    }
    let r = d16(m, 0x1A0);
    sd16(m, 0x180, r);
    sd8(m, 0x196, 1);
}

/// 1242  C4 speed from table 678h
fn set_c4spd(m: &mut Machine, si: u16, al: u8) {
    let v = d16(m, 0x678 + 2 * al as u16) as u32;
    sd32(m, si + 0x0C, v);
}

/// 11FC  arpeggio: note + 0 / hi nibble / lo nibble by tick mod 3
fn arpeggio(m: &mut Machine, si: u16, al: u8) -> R {
    let cl = match d8(m, 0x189) % 3 {
        1 => al >> 4,
        2 => al & 0xF,
        _ => 0,
    };
    let n = d8(m, si + 0x1C);
    let mut a = (n & 0xF).wrapping_add(cl);
    let mut bl = 0u8;
    while a >= 0xC {
        bl = bl.wrapping_add(0x10);
        a -= 0xC;
    }
    let c = (n & 0xF0).wrapping_add(a) | bl;
    let p = note_period(m, si, c)?;
    sd16(m, 0x701, p);
    Ok(())
}

/// 0DDD  go to row BX (at most 184h) of the current pattern
fn goto_row(m: &mut Machine, bx: u16) {
    let bx = bx.min(d16(m, 0x184));
    sd16(m, 0x180, bx);
    let (s, o) = far(m, 0x1B0);
    let ax = fr16(m, s, o.wrapping_add(bx.wrapping_shl(2)));
    sd16(m, 0x18C, ax);
    let ps = d16(m, 0x192);
    sd16(m, 0x18E, ps);
}

/// 09AC (fn 02)  find pattern EAX in the list at EDX (else the first):
/// -> its far pointer + 4 and its row count
fn find_pattern(m: &mut Machine, id: u32, head: u32) -> Result<(u32, u16), String> {
    let (mut s, mut o) = ((head >> 16) as u16, head as u16);
    for _ in 0..0x10000 {
        if fr32(m, s, o.wrapping_add(8)) == id {
            return Ok(found(m, s, o));
        }
        if fr32(m, s, o) == 0 {
            let (s, o) = ((head >> 16) as u16, head as u16);
            return Ok(found(m, s, o));
        }
        let no = fr16(m, s, o);
        s = fr16(m, s, o.wrapping_add(2));
        o = no;
    }
    Err("mlpr: pattern list does not end (original hangs)".into())
}
fn found(m: &mut Machine, s: u16, o: u16) -> (u32, u16) {
    let n = fr8(m, s, o.wrapping_add(0xC)) as u16;
    ((s as u32) << 16 | o.wrapping_add(4) as u32, n)
}

/// 09E9 (fn 03)  the row offset table: for each row of the pattern at
/// EAX, its offset (words, 4 bytes apart) to ECX
fn row_table(m: &mut Machine, src: u32, dst: u32) {
    let (ss, mut si) = ((src >> 16) as u16, src as u16);
    let (ds_, mut di) = ((dst >> 16) as u16, dst as u16);
    let mut n = fr8(m, ss, si.wrapping_add(8)) as u16;
    si = si.wrapping_add(0xA);
    loop {
        fw16(m, ds_, di, si);
        di = di.wrapping_add(4);
        si = si.wrapping_add(fr16(m, ss, si));
        n = n.wrapping_sub(1);
        if n == 0 {
            break;
        }
    }
}

/// 0830  the order commands from order index 1A8h, until a pattern
/// starts (1, 2) or the song ends (0)
fn commands(m: &mut Machine) -> R {
    for _ in 0..0x10_0000 {
        let (s1, o1) = far(m, 0x1B4);
        let k = d32(m, 0x1A8);
        let a = lin(m, s1, 0).wrapping_add((o1 as u32).wrapping_add(k.wrapping_mul(4)));
        let ax = Bus::rd16(&mut m.hw, a);
        let (s, _) = far(m, 0x178);
        let mut di = ax;
        sd32(m, 0x1A8, k.wrapping_add(1));
        let op = fr8(m, s, di);
        di = di.wrapping_add(1);
        seen(2, op);
        let chan = |m: &mut Machine| CH0.wrapping_add((fr8(m, s, di) as u16).wrapping_mul(0x24));
        match op {
            0 => {
                sd8(m, 0x160, 1);
                return Ok(());
            }
            1 | 2 => {
                let id = fr32(m, s, di);
                let head = d32(m, 0x16C);
                let (p, n) = find_pattern(m, id, head)?;
                sd32(m, 0x190, p);
                sd16(m, 0x184, n);
                if op == 1 {
                    let rt = d32(m, 0x1B0);
                    row_table(m, p, rt);
                    goto_row(m, 0);
                    let v = d32(m, 0x184);
                    sd32(m, 0x1A4, v);
                } else {
                    let r = fr8(m, s, di.wrapping_add(4)) as u16;
                    goto_row(m, r);
                    let last = (fr8(m, s, di.wrapping_add(5)) as u16).min(d16(m, 0x184));
                    sd16(m, 0x1A4, last);
                }
                return Ok(());
            }
            3 => {
                let ax = fr16(m, s, di);
                let bl = fr8(m, s, di.wrapping_add(2));
                sd16(m, 0x1A8, ax);
                let c = d8(m, 0x198);
                sd8(m, 0x198, if c == 0 { bl } else { c - 1 });
            }
            4 => {
                let ax = fr16(m, s, di);
                sd16(m, 0x1A8, ax);
            }
            5 => {
                let bx = chan(m);
                let al = fr8(m, s, di.wrapping_add(1));
                let v = (d8(m, bx + 4) & 0xFE) | al;
                sd8(m, bx + 4, v);
            }
            6 | 9 | 10 | 11 => {}
            7 => {
                let v = fr8(m, s, di);
                sd8(m, 0x18A, v);
            }
            8 => {
                let v = fr8(m, s, di);
                sd8(m, 0x18B, v);
                m.cpu.set16(EAX, v as u16);
                card(m, 6)?;
            }
            12 => {
                let b = fr8(m, s, di) as u16;
                let mut cx = (fr8(m, s, di.wrapping_add(1)) as u16).wrapping_sub(b);
                let mut bx = b << 1;
                let mut dx = fr16(m, s, di.wrapping_add(2));
                let bp = fr16(m, s, di.wrapping_add(4));
                let (ts, to) = far(m, 0x174);
                loop {
                    fw16(m, ts, to.wrapping_add(bx), dx);
                    dx = dx.wrapping_add(bp);
                    bx = bx.wrapping_add(2);
                    cx = cx.wrapping_sub(1);
                    if cx == 0 {
                        break;
                    }
                }
            }
            13 => {
                let bx = chan(m);
                let p = fr8(m, s, di.wrapping_add(1));
                sd8(m, bx + 9, p);
                let f = fr8(m, s, di.wrapping_add(2));
                let v = (d8(m, bx + 4) & 0xF9) | f;
                sd8(m, bx + 4, v);
            }
            14 => {
                let bx = chan(m);
                let v = fr8(m, s, di.wrapping_add(1));
                sd8(m, bx + 0x0A, v);
            }
            _ => return Err(format!("mlpr: order command {op} (beyond the jump table)")),
        }
    }
    Err("mlpr: order commands loop forever (original hangs)".into())
}

/// MLPR 075E (far entry, header +28h)  the function dispatch: BX =
/// function (table 754h), DS = ES = the driver's data; DS, ES preserved
fn mlpr_dispatch(m: &mut Machine) -> R {
    let (ds0, es0) = (m.cpu.sreg[DS], m.cpu.sreg[ES]);
    m.cpu.push16(&mut m.hw, ds0);
    m.cpu.push16(&mut m.hw, es0);
    let d = drv_data(m);
    lseg(m, DS, d)?;
    lseg(m, ES, d)?;
    let bx = m.cpu.get16(EBX).wrapping_shl(1);
    m.cpu.set16(EBX, bx);
    let f = d16(m, 0x754_u16.wrapping_add(bx));
    super::call_near_drv(m, SEG_MLPR, f)?;
    let es = m.cpu.pop16(&mut m.hw);
    lseg(m, ES, es)?;
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)?;
    ret(m, Ret::Far(0))
}

/// MLPR 0774 (fn 00)  init: the instrument pointer 6FCh -> 69Ch, the song
/// state 160h..1BBh cleared, the row-offset table 1B8h -> 1C0h, the
/// channels reset; the card driver's voice entry (EDX = its far base,
/// entry at +2Ch) -> 1BCh
fn mlpr_init(m: &mut Machine) -> R {
    let ds = m.cpu.sreg[DS];
    sd16(m, 0x6FC, 0x69C);
    sd16(m, 0x6FE, ds);
    for k in 0..0x5C {
        sd8(m, 0x160 + k, 0);
    }
    sd16(m, 0x1B8, 0x1C0);
    sd16(m, 0x1BA, ds);
    sd8(m, 0x188, 0);
    reset_channels(m);
    let edx = m.cpu.r[EDX] >> 16;
    m.cpu.r[EDX] = edx;
    lseg(m, ES, edx as u16)?;
    let a = m.hw.sel_base(edx as u16) + 0x2C;
    let bx = Bus::rd16(&mut m.hw, a);
    m.cpu.set16(EBX, bx);
    sd16(m, 0x1BC, bx);
    sd16(m, 0x1BE, edx as u16);
    ret(m, Ret::Near(0))
}

/// 07AE body (ES = DS): 32 channel records cleared, C4 speed 2100h, no
/// voice, full channel volume
fn reset_channels(m: &mut Machine) {
    for k in 0..0x480 {
        sd8(m, 0x1C0 + k, 0);
    }
    for c in 0..0x20u16 {
        let di = 0x1C0 + c * 0x24;
        sd32(m, di + 0x0C, 0x2100);
        sd8(m, di + 8, 0xFF);
        sd16(m, di + 0x18, 0);
        sd8(m, di + 0x0A, 0xFF);
    }
    m.cpu.set8(0, 0);
    m.cpu.set16(ECX, 0);
    m.cpu.set16(EDI, 0x640);
}

/// MLPR 07AE (fn 04)  reset the channels
fn mlpr_reset_channels(m: &mut Machine) -> R {
    reset_channels(m);
    ret(m, Ret::Near(0))
}

/// MLPR 07F8 (fn 01)  the instrument offsets: song EAX (far; its +16h
/// points at the instrument list: count at +4, records from +6, sized by
/// their type byte through table cs:7E9h) -> words 4 bytes apart at ECX
fn mlpr_instrument_table(m: &mut Machine) -> R {
    let eax = m.cpu.r[EAX];
    let (ss, so) = ((eax >> 16) as u16, eax as u16);
    let lo = fr16(m, ss, so.wrapping_add(0x16));
    let ls = fr16(m, ss, so.wrapping_add(0x18));
    let n = fr16(m, ls, lo.wrapping_add(4));
    m.cpu.r[EAX] = n as u32;
    let mut si = lo.wrapping_add(6);
    let ecx = m.cpu.r[ECX];
    let (es, mut di) = ((ecx >> 16) as u16, ecx as u16);
    let cs = m.cpu.sreg[CS];
    let mut cx = n;
    let (mut bx, mut dx) = (m.cpu.get16(EBX), m.cpu.get16(EDX));
    loop {
        fw16(m, es, di, si);
        di = di.wrapping_add(4);
        bx = fr8(m, ls, si) as u16;
        dx = fr8(m, cs, 0x7E9_u16.wrapping_add(bx)) as u16;
        si = si.wrapping_add(dx);
        cx = cx.wrapping_sub(1);
        if cx == 0 {
            break;
        }
    }
    m.cpu.r[ECX] = 0;
    m.cpu.set16(EBX, bx);
    m.cpu.set16(EDX, dx);
    ret(m, Ret::Near(0))
}

/// MLPR 09AC (fn 02)  find pattern EAX in the list at EDX: EDX = its far
/// pointer + 4, AX = its row count; EBX = the list
fn mlpr_find_pattern(m: &mut Machine) -> R {
    let (id, head) = (m.cpu.r[EAX], m.cpu.r[EDX]);
    let (p, n) = find_pattern(m, id, head)?;
    m.cpu.r[EBX] = head;
    m.cpu.r[EDX] = p;
    m.cpu.set16(EAX, n);
    ret(m, Ret::Near(0))
}

/// MLPR 09E9 (fn 03)  the row offset table of pattern EAX into ECX
fn mlpr_row_table(m: &mut Machine) -> R {
    let (src, dst) = (m.cpu.r[EAX], m.cpu.r[ECX]);
    row_table(m, src, dst);
    m.cpu.r[EAX] = 0;
    m.cpu.r[ECX] = dst >> 16;
    ret(m, Ret::Near(0))
}
