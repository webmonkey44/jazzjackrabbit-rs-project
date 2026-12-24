//! The CRT unit's text device (AssignCrt): Open and the output function,
//! reached through the TextRec function pointers, and the direct-video
//! writer they use while DirectVideo (F472h) is on (from CRT init until the
//! game switches to mode 13h).

use super::{g16, g8, ret, Entry, Hook, Out, Ret};
use crate::cpu::{Bus, DS, EBX, ECX, EDI, EDX, ES, ESI, IF};
use crate::machine::Machine;

pub fn register(v: &mut Vec<Hook>) {
    v.push(Hook { seg: 9, off: 0x3AE2, name: "crt_open", ret: Ret::Far(4), out: Out::All, f: crt_open });
    v.push(Hook { seg: 9, off: 0x3BF8, name: "crt_close", ret: Ret::Far(4), out: Out::All, f: crt_close });
    v.push(Hook { seg: 9, off: 0x3BC7, name: "crt_write", ret: Ret::Far(4), out: Out::All, f: crt_write });
    v.push(Hook { seg: 9, off: 0x3C8C, name: "crt_direct_write", ret: Ret::Near(0), out: Out::All, f: crt_direct_write });
    v.push(Hook { seg: 9, off: 0x3D27, name: "crt_direct_flush", ret: Ret::Near(0), out: Out::All, f: crt_direct_flush });
    v.push(Hook { seg: 9, off: 0x3D8F, name: "crt_bios_video", ret: Ret::Near(0), out: Out::All, f: crt_bios_video });
    v.push(Hook { seg: 9, off: 0x379C, name: "crt_calibrate", ret: Ret::Near(0), out: Out::All, f: crt_calibrate });
    v.push(Hook { seg: 9, off: 0x3A23, name: "crt_delay", ret: Ret::Far(2), out: Out::All, f: crt_delay });
}

fn lin(m: &Machine, sel: u16, off: u16) -> u32 {
    m.hw.sel_base(sel).wrapping_add(off as u32)
}
fn rd8(m: &mut Machine, sel: u16, off: u16) -> u8 {
    let a = lin(m, sel, off);
    Bus::rd8(&mut m.hw, a)
}
fn rd16(m: &mut Machine, sel: u16, off: u16) -> u16 {
    let a = lin(m, sel, off);
    Bus::rd16(&mut m.hw, a)
}
fn wr16(m: &mut Machine, sel: u16, off: u16, v: u16) {
    let a = lin(m, sel, off);
    Bus::wr16(&mut m.hw, a, v)
}
fn load(m: &mut Machine, r: usize, v: u16) -> Result<(), String> {
    m.cpu.load_seg(&mut m.hw, r, v).map_err(|f| format!("{f:?}"))
}
fn near(m: &mut Machine, off: u16) -> Result<(), String> {
    super::call_near(m, 9, off, &[])
}

/// seg9:3AE2  Open(var t: TextRec) of a CRT file: input mode (D7B1h) gets
/// the line-reading InOutFunc 3B1Ah, anything else becomes output (D7B2h)
/// with InOutFunc and FlushFunc 3BC7h; CloseFunc is the no-op 3BF8h.
fn crt_open(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let (off, sel) = (e.w(m, 0), e.w(m, 2));
    let cs = m.cpu.sreg[crate::cpu::CS];
    let (mut ax, mut bx) = (0x3B1A, 0x3BF8);
    let cx = bx;
    if rd16(m, sel, off + 2) != 0xD7B1 {
        wr16(m, sel, off + 2, 0xD7B2);
        ax = 0x3BC7;
        bx = ax;
    }
    for (k, v) in [(0x14, ax), (0x16, cs), (0x18, bx), (0x1A, cs), (0x1C, cx), (0x1E, cs)] {
        wr16(m, sel, off + k, v);
    }
    m.cpu.set_ax(0);
    m.cpu.set16(EBX, bx);
    m.cpu.set16(ECX, cx);
    m.cpu.set16(EDI, off);
    ret(m, Ret::Far(4))
}

/// seg9:3BC7  InOutFunc of a CRT output file: writes the BufPos bytes of
/// the buffer (BIOS teletype per char, or the direct-video writer) and
/// empties it; then the pending Ctrl-Break check.
/// seg9:3bf8  the CRT text device's Close (and Flush) function
/// (TextRec pointer): nothing to do, result 0 (`xor ax,ax`)
fn crt_close(m: &mut Machine) -> Result<(), String> {
    m.cpu.set_ax(0);
    m.cpu.logic(0, 16);
    ret(m, Ret::Far(4))
}

fn crt_write(m: &mut Machine) -> Result<(), String> {
    let sp = m.cpu.sp();
    let e = Entry::new(m);
    let (off, sel) = (e.w(m, 0), e.w(m, 2));
    m.cpu.set16(EBX, sp);
    load(m, ES, sel)?;
    m.cpu.set16(EDI, off);
    let n = rd16(m, sel, off + 8);
    wr16(m, sel, off + 8, 0);
    m.cpu.set16(ECX, n);
    if n != 0 {
        let (bo, bs) = (rd16(m, sel, off + 0x0C), rd16(m, sel, off + 0x0E));
        load(m, ES, bs)?;
        m.cpu.set16(EDI, bo);
        if g8(m, 0xF472) == 0 {
            for _ in 0..n {
                let di = m.cpu.get16(EDI);
                let c = rd8(m, bs, di);
                m.cpu.set8(0, c);
                near(m, 0x3C04)?;
                m.cpu.set16(EDI, di.wrapping_add(1));
            }
            m.cpu.set16(ECX, 0);
        } else {
            near(m, 0x3C8C)?;
        }
    }
    near(m, 0x38C9)?;
    m.cpu.set_ax(0);
    ret(m, Ret::Far(4))
}

/// seg9:3C8C (near; ES:DI buffer, CX count)  direct-video write: runs of
/// plain characters go to video memory in one flush (3D27h); BEL rings via
/// the BIOS, BS/CR move the cursor, LF and wrapping past the window's
/// right edge advance the line (scrolling the window at its bottom). The
/// final cursor goes to the BIOS data area and the CRTC.
fn crt_direct_write(m: &mut Machine) -> Result<(), String> {
    let bios = g16(m, 0x1648);
    let mut dx = rd16(m, bios, 0x50);
    m.cpu.set16(EDX, dx);
    m.cpu.set16(EBX, dx);
    let mut di = m.cpu.get16(EDI);
    m.cpu.set16(ESI, di);
    let es = m.cpu.sreg[ES];
    // after a control character or a wrap: the next run starts here
    let restart = |m: &mut Machine, di: u16| {
        m.cpu.set16(ESI, di);
        let dx = m.cpu.dx();
        m.cpu.set16(EBX, dx);
    };
    loop {
        let al = rd8(m, es, di);
        m.cpu.set8(0, al);
        let left = g8(m, 0xF478);
        match al {
            7 | 8 | 0x0A | 0x0D => {
                near(m, 0x3D27)?;
                match al {
                    7 => {
                        let (cx, d) = (m.cpu.cx(), m.cpu.dx());
                        m.cpu.push16(&mut m.hw, cx);
                        m.cpu.push16(&mut m.hw, d);
                        m.cpu.set_ax(0x0E07);
                        near(m, 0x3D8F)?;
                        let d = m.cpu.pop16(&mut m.hw);
                        let cx = m.cpu.pop16(&mut m.hw);
                        m.cpu.set16(EDX, d);
                        m.cpu.set16(ECX, cx);
                    }
                    8 => {
                        let dl = m.cpu.dl();
                        if dl != left {
                            m.cpu.set8(2, dl.wrapping_sub(1));
                        }
                    }
                    0x0A => near(m, 0x3C5D)?,
                    _ => m.cpu.set8(2, left),
                }
                di = di.wrapping_add(1);
                m.cpu.set16(EDI, di);
                restart(m, di);
            }
            _ => {
                di = di.wrapping_add(1);
                m.cpu.set16(EDI, di);
                let dl = m.cpu.dl().wrapping_add(1);
                m.cpu.set8(2, dl);
                if dl > g8(m, 0xF47A) {
                    near(m, 0x3D27)?;
                    near(m, 0x3C5D)?;
                    m.cpu.set8(2, left);
                    restart(m, di);
                }
            }
        }
        let cx = m.cpu.cx().wrapping_sub(1);
        m.cpu.set16(ECX, cx);
        if cx == 0 {
            break;
        }
    }
    near(m, 0x3D27)?;
    dx = m.cpu.dx();
    wr16(m, bios, 0x50, dx);
    let cols = rd8(m, bios, 0x4A);
    let pos = ((dx >> 8) as u8 as u16 * cols as u16).wrapping_add(dx & 0xFF);
    m.cpu.set16(ECX, pos);
    let port = rd16(m, bios, 0x63);
    let ic = m.cpu.icount;
    m.hw.port_out(port, 0x0E, 8, ic);
    m.hw.port_out(port + 1, (pos >> 8) as u32, 8, ic);
    m.hw.port_out(port, 0x0F, 8, ic);
    m.hw.port_out(port + 1, (pos & 0xFF) as u32, 8, ic);
    m.cpu.set_ax(pos);
    m.cpu.set16(EDX, port.wrapping_add(1));
    ret(m, Ret::Near(0))
}

/// seg9:3D27 (near)  flush the run SI..DI of the buffer (ES) to video
/// memory at the run's cursor BX (BL column, BH row) in TextAttr (F476h).
/// With CheckSnow (F473h, only chosen on CGA) each word waits for
/// horizontal retrace; VGA never takes that path, and here it writes at
/// once (a Rust loop cannot see the retrace bit move).
fn crt_direct_flush(m: &mut Machine) -> Result<(), String> {
    let (si, di) = (m.cpu.get16(ESI), m.cpu.get16(EDI));
    if si == di {
        return ret(m, Ret::Near(0));
    }
    let (cx0, dx0, ds0, es0) = (m.cpu.cx(), m.cpu.dx(), m.cpu.sreg[DS], m.cpu.sreg[ES]);
    for v in [cx0, dx0, di, ds0, es0] {
        m.cpu.push16(&mut m.hw, v);
    }
    let n = di.wrapping_sub(si);
    let bios = g16(m, 0x1648);
    let bx = m.cpu.get16(EBX);
    let cols = rd8(m, bios, 0x4A);
    let mut vo = (((bx >> 8) as u8 as u16 * cols as u16).wrapping_add(bx & 0xFF)) << 1;
    let vo_sel = if rd8(m, bios, 0x49) == 7 { 0x164C } else { 0x164E };
    let vsel = g16(m, vo_sel);
    let snow = g8(m, 0xF473);
    let attr = g8(m, 0xF476);
    let mut s = si;
    let mut last = 0u8;
    for _ in 0..n {
        last = rd8(m, es0, s);
        s = s.wrapping_add(1);
        wr16(m, vsel, vo, (attr as u16) << 8 | last as u16);
        vo = vo.wrapping_add(2);
    }
    if snow != 0 {
        m.cpu.flags |= IF;
        m.cpu.set16(EBX, (attr as u16) << 8 | last as u16);
        m.cpu.set_ax((attr as u16) << 8 | last as u16);
    } else {
        m.cpu.set16(EBX, (attr as u16) << 8 | snow as u16);
        m.cpu.set_ax((attr as u16) << 8 | last as u16);
    }
    m.cpu.set16(ESI, s);
    for _ in 0..5 {
        m.cpu.pop16(&mut m.hw);
    }
    m.cpu.set16(ECX, cx0);
    m.cpu.set16(EDX, dx0);
    m.cpu.set16(EDI, di);
    load(m, DS, ds0)?;
    load(m, ES, es0)?;
    ret(m, Ret::Near(0))
}

/// seg9:3D8F (near)  INT 10h with SI, DI, BP and ES preserved
fn crt_bios_video(m: &mut Machine) -> Result<(), String> {
    let (si, di, bp, es) = (m.cpu.get16(ESI), m.cpu.get16(EDI), m.cpu.bp(), m.cpu.sreg[ES]);
    for v in [si, di, bp, es] {
        m.cpu.push16(&mut m.hw, v);
    }
    super::soft_int(m, 0x10)?;
    for _ in 0..4 {
        m.cpu.pop16(&mut m.hw);
    }
    load(m, ES, es)?;
    m.cpu.set16(crate::cpu::EBP, bp);
    m.cpu.set16(EDI, di);
    m.cpu.set16(ESI, si);
    ret(m, Ret::Near(0))
}

/// seg9:379C (near)  CRT init's video part and the Delay calibration: a
/// text mode other than 0..3 / 7 goes to mode 3 (3810h), the window
/// (385Dh), TextAttr F476h / F480h from the attribute at the cursor
/// (INT 10h 08h), F481h = 0, F470h = 1. Then it spins until the BIOS tick
/// (0040:006C) changes and counts passes of the 3A41h loop (5
/// instructions) through the next tick: F47Ch = count / 37h (FFFFh when
/// that overflows), the passes per millisecond. Last, a DPMI real-mode
/// callback (0303h, DS:SI = cs:38A5h, ES:DI = F6D8h) becomes the real-mode
/// INT 1Bh vector (0201h).
/// Both waits run in Rust (wait_until): virtual time passes as in the
/// loops and the timer interrupt that moves the tick is taken.
fn crt_calibrate(m: &mut Machine) -> Result<(), String> {
    use super::s16;
    m.cpu.set_ax(0x0F00);
    near(m, 0x3D8F)?;
    let al = m.cpu.al();
    if al != 7 && al > 3 {
        m.cpu.set_ax(3);
        near(m, 0x3810)?;
    }
    near(m, 0x385D)?;
    m.cpu.set_ax(0x0800);
    let bx = m.cpu.get16(EBX) & 0x00FF;
    m.cpu.set16(EBX, bx);
    near(m, 0x3D8F)?;
    let attr = m.cpu.ah() & 0x7F;
    super::s8(m, 0xF480, attr);
    super::s8(m, 0xF476, attr);
    s16(m, 0xF481, 0);
    s16(m, 0xF470, 1);
    let bios = g16(m, 0x1648);
    load(m, ES, bios)?;
    m.cpu.set16(EDI, 0x6C);
    let t0 = rd16(m, bios, 0x6C);
    // 37D6: cmp bx,es:[di] / je (2 instructions a pass)
    super::wait_until(m, 2, |_| u64::MAX, |m| rd16(m, bios, 0x6C) != t0)?;
    let bl = (t0.wrapping_add(1)) as u8;
    // 3A41: sub ax,1 / sbb dx,0 / jb / cmp bl,es:[di] / je (5 a pass)
    let i0 = m.cpu.icount;
    super::wait_until(m, 5, |_| u64::MAX, |m| rd8(m, bios, 0x6C) != bl)?;
    let passes = ((m.cpu.icount - i0) / 5).max(1).min(0xFFFF_FFFE) as u32;
    let count = passes.wrapping_add(1); // not(FFFFFFFEh - passes)
    let (hi, lo) = ((count >> 16) as u16, count as u16);
    let per_ms = if hi >= 0x37 { 0xFFFF } else { (count / 0x37) as u16 };
    m.cpu.set16(EDX, if hi >= 0x37 { hi } else { (count % 0x37) as u16 });
    let _ = lo;
    m.cpu.set16(EBX, (t0.wrapping_add(1) & 0xFF00) | bl as u16);
    m.cpu.set16(ECX, 0x37);
    s16(m, 0xF47C, per_ms);
    // DPMI 0303h: allocate the real-mode callback (DS = CS, ES = DGROUP)
    let (ds, cs) = (m.cpu.sreg[DS], m.cpu.sreg[crate::cpu::CS]);
    m.cpu.set_ax(0x0303);
    m.cpu.set16(ESI, 0x38A5);
    m.cpu.set16(EDI, 0xF6D8);
    load(m, ES, ds)?;
    load(m, DS, cs)?;
    super::soft_int(m, 0x31)?;
    let es = m.cpu.sreg[ES];
    load(m, DS, es)?;
    m.cpu.set_ax(0x0201);
    m.cpu.set8(3, 0x1B);
    super::soft_int(m, 0x31)?;
    ret(m, Ret::Near(0))
}

/// seg9:3A23  Delay(ms): per millisecond F47Ch passes of the 3A41h loop,
/// whose exit test compares with the byte at BIOS 0040:0000 (COM1's port,
/// unchanging), so each counts out. Runs as a Rust wait of the same
/// virtual time (5 instructions a pass), interrupts taken.
fn crt_delay(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let ms = e.w(m, 0);
    if ms != 0 {
        let bios = g16(m, 0x1648);
        load(m, ES, bios)?;
        m.cpu.set16(EDI, 0);
        let bl = rd8(m, bios, 0);
        let per = g16(m, 0xF47C) as u64 + 1;
        let end = m.cpu.icount + ms as u64 * (per * 5 + 3);
        super::wait_until(m, 5, |m| m.hw.time_at(end.max(m.cpu.icount)), |m| m.cpu.icount >= end)?;
        m.cpu.icount = m.cpu.icount.max(end);
        let bx = m.cpu.get16(EBX);
        m.cpu.set16(EBX, (bx & 0xFF00) | bl as u16);
        m.cpu.set_ax(0xFFFF);
        m.cpu.set16(EDX, 0xFFFF);
    }
    m.cpu.set16(ECX, 0);
    ret(m, Ret::Far(2))
}
