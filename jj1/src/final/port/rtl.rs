//! Borland Pascal 7 System unit (NE segment 10) runtime routines.
//!
//! Pascal strings are length-prefixed (byte 0 = length, max 255).
//! Pointer arithmetic deliberately wraps at 16 bits within the segment,
//! exactly as the original `rep movsb` loops do.

use super::{ret, Entry, Hook, Out, Ret};
use crate::cpu::DF;
use crate::machine::Machine;

pub fn register(v: &mut Vec<Hook>) {
    let mut h = |off: u16, name: &'static str, r: Ret, out: Out, f: fn(&mut Machine) -> Result<(), String>| {
        v.push(Hook { seg: 10, off, name, ret: r, out, f })
    };
    h(0x058a, "sys_ioresult", Ret::Far(0), Out::Ax, sys_ioresult);
    h(0x0e3d, "sys_str_load", Ret::Far(4), Out::None, sys_str_load);
    h(0x0e57, "sys_str_store", Ret::Far(10), Out::None, sys_str_store);
    h(0x0ebc, "sys_str_concat", Ret::Far(4), Out::None, sys_str_concat);
    h(0x0f59, "sys_char_to_str", Ret::Far(2), Out::None, sys_char_to_str);
    h(0x1b9c, "sys_move", Ret::Far(10), Out::None, sys_move);
    h(0x1bc0, "sys_fillchar", Ret::Far(8), Out::None, sys_fillchar);
    h(0x0f2e, "sys_str_compare", Ret::Far(8), Out::Flags, sys_str_compare);
    h(0x0e7b, "sys_copy", Ret::Far(8), Out::None, sys_copy);
    h(0x1bd4, "sys_upcase", Ret::Far(2), Out::Ax, sys_upcase);
    h(0x0d10, "sys_move_fwd", Ret::Far(10), Out::None, sys_move_fwd);
    h(0x0fe5, "sys_delete", Ret::Far(8), Out::None, sys_delete);
    h(0x0e0b, "sys_long_shr", Ret::Far(0), Out::AllFlags, sys_long_shr);
    h(0x0e24, "sys_long_shl", Ret::Far(0), Out::AllFlags, sys_long_shl);
    h(0x0f6b, "sys_chars_to_str", Ret::Far(6), Out::None, sys_chars_to_str);
    h(0x0591, "sys_io_check", Ret::Far(0), Out::None, sys_io_check);
    h(0x01a2, "int21_hook", Ret::Far(2), Out::None, int21_hook);
    h(0x1054, "dos_text_open", Ret::Far(4), Out::All, dos_text_open);
    h(0x05f2, "sys_assign_text", Ret::Far(8), Out::None, sys_assign_text);
    h(0x0670, "sys_reset_text", Ret::Far(4), Out::None, sys_reset_text);
    h(0x0675, "sys_rewrite_text", Ret::Far(4), Out::None, sys_rewrite_text);
    h(0x067a, "sys_append_text", Ret::Far(4), Out::None, sys_append_text);
    h(0x06c6, "sys_flush_text", Ret::Far(4), Out::None, sys_flush_text);
    h(0x06ca, "sys_close_text", Ret::Far(4), Out::None, sys_close_text);
    h(0x1b42, "sys_eof_file", Ret::Far(4), Out::Al, sys_eof_file);
    h(0x033e, "sys_getmem", Ret::Far(2), Out::AxDx, sys_getmem);
    h(0x0378, "sys_memavail", Ret::Far(0), Out::AxDx, sys_memavail);
    h(0x03a6, "sys_maxavail", Ret::Far(0), Out::AxDx, sys_maxavail);
    h(0x0007, "sys_init", Ret::Far(0), Out::None, sys_init);
    // register-interface helpers (near unless noted)
    h(0x0bab, "file_check_inout", Ret::Near(0), Out::AllFlags, file_check_inout);
    h(0x0925, "text_inout_func", Ret::Near(0), Out::AllFlags, |m| text_call(m, 0x14));
    h(0x0933, "text_flush_func", Ret::Near(0), Out::AllFlags, |m| text_call(m, 0x18));
    h(0x090a, "text_flush_if", Ret::Far(4), Out::AllFlags, text_flush_if);
    h(0x0987, "write_char", Ret::Far(4), Out::AllFlags, write_char);
    h(0x0706, "file_func_call", Ret::Near(0), Out::AllFlags, file_func_call);
    h(0x02e3, "exit_procs", Ret::Near(0), Out::AllFlags, exit_procs);
    h(0x0271, "halt", Ret::Far(0), Out::None, halt);
    h(0x011c, "sys_exit_proc", Ret::Far(0), Out::None, sys_exit_proc);
    h(0x03db, "heap_alloc", Ret::Near(0), Out::AllFlags, |m| {
        heap_alloc(m)?;
        ret(m, Ret::Near(0))
    });
    h(0x0301, "digits_word", Ret::Near(0), Out::AllFlags, digits_word);
    h(0x19cd, "digits_long", Ret::Near(0), Out::AllFlags, |m| {
        digits_long(m)?;
        ret(m, Ret::Near(0))
    });
    h(0x19b1, "str_long_digits", Ret::Near(0), Out::AllFlags, str_long_digits);
    h(0x196c, "rand_next_seed", Ret::Near(0), Out::AllFlags, rand_next_seed);
    h(0x0cde, "param_scan", Ret::Near(0), Out::AllFlags, param_scan);
    h(0x0803, "text_put_spaces", Ret::Near(0), Out::AllFlags, |m| text_put_reg(m, false));
    h(0x0852, "text_put_block", Ret::Near(0), Out::AllFlags, |m| text_put_reg(m, true));
    h(0x1b57, "file_pos_size", Ret::Near(0), Out::AllFlags, file_pos_size);
    h(0x0108, "dpmi_rm_callback", Ret::Near(0), Out::AllFlags, dpmi_rm_callback);
    h(0x0433, "heap_global_alloc", Ret::Near(0), Out::AllFlags, |m| {
        global_alloc(m)?;
        ret(m, Ret::Near(0))
    });
    h(0x04b8, "heap_fit", Ret::Near(0), Out::AllFlags, heap_fit);
    h(0x047c, "heap_new_block", Ret::Near(0), Out::AllFlags, heap_new_block);
    h(0x044e, "heap_sub_alloc", Ret::Near(0), Out::AllFlags, heap_sub_alloc);
}

/// Longint shift right: DX:AX := DX:AX shr CL (386 path: shrd + shr;
/// [1650] is the BP7 Test8086 CPU level, >= 2 on any 386).
fn sys_long_shr(m: &mut Machine) -> Result<(), String> {
    let la = super::ds(m, 0x1650);
    let lvl = crate::cpu::Bus::rd8(&mut m.hw, la);
    let cl = m.cpu.cl() as u32;
    let (ax, dx) = (m.cpu.ax() as u32, m.cpu.dx() as u32);
    if lvl >= 2 {
        let n = cl & 31;
        if n != 0 {
            let wide = (dx << 16) | ax;
            m.cpu.set_ax((wide >> n) as u16);
        }
        let r = m.cpu.shift(5, dx, cl, 16);
        m.cpu.set_dx(r as u16);
    } else {
        let mut v = (dx << 16) | ax;
        let n = cl & 0x1F;
        m.cpu.set_cx(m.cpu.cx() & 0x1F);
        for _ in 0..n {
            v >>= 1;
        }
        m.cpu.set_ax(v as u16);
        m.cpu.set_dx((v >> 16) as u16);
        m.cpu.set_cx(0);
    }
    ret(m, Ret::Far(0))
}

/// Longint shift left: DX:AX := DX:AX shl CL
fn sys_long_shl(m: &mut Machine) -> Result<(), String> {
    let la = super::ds(m, 0x1650);
    let lvl = crate::cpu::Bus::rd8(&mut m.hw, la);
    let cl = m.cpu.cl() as u32;
    let (ax, dx) = (m.cpu.ax() as u32, m.cpu.dx() as u32);
    if lvl >= 2 {
        let n = cl & 31;
        if n != 0 {
            let wide = ((dx << 16) | ax) as u64;
            m.cpu.set_dx(((wide << n) >> 16) as u16);
        }
        let r = m.cpu.shift(4, ax, cl, 16);
        m.cpu.set_ax(r as u16);
    } else {
        let mut v = (dx << 16) | ax;
        let n = cl & 0x1F;
        for _ in 0..n {
            v <<= 1;
        }
        m.cpu.set_ax(v as u16);
        m.cpu.set_dx((v >> 16) as u16);
        m.cpu.set_cx(0);
    }
    ret(m, Ret::Far(0))
}

/// Char array to string: Dest^ := Length byte + Count chars of Src.
fn sys_chars_to_str(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let n = e.w(m, 0);
    let src = e.ptr(m, 2);
    let dst = e.ptr(m, 6);
    dst.wr8(m, 0, n as u8);
    for i in 0..n {
        let c = src.rd8(m, i);
        dst.wr8(m, 1 + i, c);
    }
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(6))
}

/// Compare two strings: flags as `cmp` of the first differing character, or
/// of the lengths when one is a prefix of the other (callers use je/jb/ja).
fn sys_str_compare(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let b = e.ptr(m, 0); // es:di
    let a = e.ptr(m, 4); // ds:si
    let la = a.rd8(m, 0);
    let lb = b.rd8(m, 0);
    let n = la.min(lb) as u16;
    let mut decided = false;
    for i in 0..n {
        let x = a.rd8(m, 1 + i);
        let y = b.rd8(m, 1 + i);
        m.cpu.sub(x as u32, y as u32, 0, 8);
        if x != y {
            decided = true;
            break;
        }
    }
    if !decided {
        m.cpu.sub(la as u32, lb as u32, 0, 8);
    }
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(8))
}

/// function Copy(S: String; Index, Count: Integer): String (result at the
/// temp pointer left on the stack). Signed clamping exactly as the RTL.
fn sys_copy(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let count = e.w(m, 0) as i16;
    let index = e.w(m, 2) as i16;
    let src = e.ptr(m, 4);
    let dst = e.ptr(m, 8);
    let len = src.rd8(m, 0) as u16;
    let idx = if index <= 0 { 1u16 } else { index as u16 };
    let n: u16 = match len.checked_sub(idx) {
        None => 0,
        Some(avail) => {
            let avail = avail + 1;
            let cnt = if count < 0 { 0u16 } else { count as u16 };
            avail.min(cnt)
        }
    };
    dst.wr8(m, 0, n as u8);
    for i in 0..n {
        let c = src.rd8(m, idx.wrapping_add(i));
        dst.wr8(m, 1 + i, c);
    }
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(8))
}

/// function UpCase(Ch: Char): Char — only AL is written.
fn sys_upcase(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let c = e.b(m, 0);
    let r = if (b'a'..=b'z').contains(&c) { c - 0x20 } else { c };
    m.cpu.set_al(r);
    ret(m, Ret::Far(2))
}

/// Forward block copy (no overlap handling): used for record assignment.
fn sys_move_fwd(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let count = e.w(m, 0);
    let dst = e.ptr(m, 2);
    let src = e.ptr(m, 6);
    for i in 0..count {
        let c = src.rd8(m, i);
        dst.wr8(m, i, c);
    }
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(10))
}

/// procedure Delete(var S: String; Index, Count: Integer).
fn sys_delete(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let mut count = e.w(m, 0) as i16;
    let index = e.w(m, 2) as i16;
    let s = e.ptr(m, 4);
    if count > 0 && index > 0 && index <= 0xFF {
        if count > 0xFF {
            count = 0xFF;
        }
        let len = s.rd8(m, 0) as u16;
        let mut buf: Vec<u8> = (0..=len).map(|i| s.rd8(m, i)).collect();
        // S := Copy(S, 1, Index-1) + Copy(S, Index+Count, 255)
        let head = (index as u16 - 1).min(len);
        let from = (index as i32 + count as i32) as u16; // 16-bit as the RTL
        let tail: Vec<u8> = if from as u16 > len || (from as i16) <= 0 && from != 0 {
            Vec::new()
        } else {
            let start = if (from as i16) <= 0 { 1 } else { from };
            if start > len { Vec::new() } else { buf[start as usize..=len as usize].to_vec() }
        };
        let mut out: Vec<u8> = buf[1..=head as usize].to_vec();
        let room = 255 - out.len();
        out.extend_from_slice(&tail[..tail.len().min(room)]);
        buf.clear();
        s.wr8(m, 0, out.len() as u8);
        for (i, c) in out.iter().enumerate() {
            s.wr8(m, 1 + i as u16, *c);
        }
        m.cpu.setf(DF, false);
    }
    ret(m, Ret::Far(8))
}

/// function IOResult: Integer — returns and clears InOutRes (DS:1640).
fn sys_ioresult(m: &mut Machine) -> Result<(), String> {
    let v = super::g16(m, 0x1640);
    super::s16(m, 0x1640, 0);
    m.cpu.set_ax(v);
    ret(m, Ret::Far(0))
}

/// Load string: dst^ := src^ (full copy). Pops only src; dst stays on the
/// stack as the temporary-string pointer for the caller.
fn sys_str_load(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let src = e.ptr(m, 0);
    let dst = e.ptr(m, 4);
    let len = src.rd8(m, 0);
    dst.wr8(m, 0, len);
    for i in 0..len as u16 {
        let c = src.rd8(m, 1 + i);
        dst.wr8(m, 1 + i, c);
    }
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(4))
}

/// Store string with maximum length: dst^ := Copy(src^, 1, max).
fn sys_str_store(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let max = e.w(m, 0);
    let dst = e.ptr(m, 2);
    let src = e.ptr(m, 6);
    let mut len = src.rd8(m, 0);
    if len > max as u8 {
        len = max as u8;
    }
    dst.wr8(m, 0, len);
    for i in 0..len as u16 {
        let c = src.rd8(m, 1 + i);
        dst.wr8(m, 1 + i, c);
    }
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(10))
}

/// Concatenate: dst^ := dst^ + src^, truncated at 255 characters.
fn sys_str_concat(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let src = e.ptr(m, 0);
    let dst = e.ptr(m, 4);
    let old = dst.rd8(m, 0);
    let add = src.rd8(m, 0);
    let (sum, carry) = old.overflowing_add(add);
    let n = if carry {
        dst.wr8(m, 0, 0xFF);
        !old
    } else {
        dst.wr8(m, 0, sum);
        add
    };
    for i in 0..n as u16 {
        let c = src.rd8(m, 1 + i);
        dst.wr8(m, (old as u16) + 1 + i, c);
    }
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(4))
}

/// Char to one-character string at dst.
fn sys_char_to_str(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let ch = e.b(m, 0);
    let dst = e.ptr(m, 2);
    dst.wr8(m, 0, 1);
    dst.wr8(m, 1, ch);
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(2))
}

/// procedure Move(var Source, Dest; Count: Word). Copies backwards when the
/// source *offset* is below the destination offset (segments are not
/// compared, matching the original).
fn sys_move(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let count = e.w(m, 0);
    let dst = e.ptr(m, 2);
    let src = e.ptr(m, 6);
    if src.off < dst.off {
        for i in (0..count).rev() {
            let c = src.rd8(m, i);
            dst.wr8(m, i, c);
        }
    } else {
        for i in 0..count {
            let c = src.rd8(m, i);
            dst.wr8(m, i, c);
        }
    }
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(10))
}

/// procedure FillChar(var X; Count: Word; Value: Byte).
fn sys_fillchar(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let val = e.b(m, 0);
    let count = e.w(m, 2);
    let dst = e.ptr(m, 4);
    for i in 0..count {
        dst.wr8(m, i, val);
    }
    m.cpu.setf(DF, false);
    ret(m, Ret::Far(8))
}

// ---------------------------------------------------------------- text files, IOCheck, heap

use crate::cpu::{Bus, CF, ES};

/// RunError(code): the original's `jmp 026Dh` with AX = code and the stack
/// as at the routine's entry (the far return address is the error address)
fn run_error(m: &mut Machine, code: u16) -> Result<(), String> {
    m.cpu.set_ax(code);
    ret(m, Ret::Join(0x026D))
}

/// seg10:0591  IOCheck ({$I+} after each I/O call): InOutRes (DS:1640) <> 0
/// is a runtime error with that code
fn sys_io_check(m: &mut Machine) -> Result<(), String> {
    let r = super::g16(m, 0x1640);
    if r != 0 {
        return run_error(m, r);
    }
    ret(m, Ret::Far(0))
}

/// seg10:05F2  Assign(var F: Text; Name: String): handle 0, fmClosed
/// (D7B0h), 128-byte buffer inside the record (F+80h), open function
/// seg10:1054, the other function pointers and user data zero, then the
/// name (at most 79 characters, stopping at a #0) as a C string at F+30h
fn sys_assign_text(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let name = e.ptr(m, 0);
    let f = e.ptr(m, 4);
    let fb = m.hw.sel_base(f.sel);
    let at = |o: u16| fb + f.off.wrapping_add(o) as u32;
    let s10 = m.hle.seg_sels[9];
    for (o, v) in [(0u16, 0u16), (2, 0xD7B0), (4, 0x80), (6, 0), (8, 0), (0x0A, 0), (0x0C, f.off.wrapping_add(0x80)), (0x0E, f.sel), (0x10, 0x1054), (0x12, s10)] {
        Bus::wr16(&mut m.hw, at(o), v);
    }
    for k in 0..14u16 {
        Bus::wr16(&mut m.hw, at(0x14 + 2 * k), 0);
    }
    let nb = m.hw.sel_base(name.sel);
    let len = Bus::rd8(&mut m.hw, nb + name.off as u32) as u16;
    let mut di = f.off.wrapping_add(0x30);
    let mut si = name.off.wrapping_add(1);
    let mut cx = if len < 0x4F { len } else { 0x4F };
    while cx > 0 {
        let c = Bus::rd8(&mut m.hw, nb + si as u32);
        si = si.wrapping_add(1);
        if c == 0 {
            break;
        }
        Bus::wr8(&mut m.hw, fb + di as u32, c);
        di = di.wrapping_add(1);
        cx -= 1;
    }
    Bus::wr8(&mut m.hw, fb + di as u32, 0);
    m.cpu.set_ax(0);
    m.cpu.set_dx(0);
    ret(m, Ret::Far(8))
}

/// seg10:0706 (near helper)  call the text record's function at F+bx
/// (Pascal `function(var F): Integer`); a non-zero result goes to InOutRes
fn text_func(m: &mut Machine, f: super::FarPtr, slot: u16) -> Result<u16, String> {
    let fb = m.hw.sel_base(f.sel);
    let off = Bus::rd16(&mut m.hw, fb + f.off.wrapping_add(slot) as u32);
    let sel = Bus::rd16(&mut m.hw, fb + f.off.wrapping_add(slot + 2) as u32);
    // the original keeps ES:DI on the stack around the call
    for v in [f.sel, f.off, f.sel, f.off] {
        m.cpu.push16(&mut m.hw, v);
    }
    super::call_far(m, sel, off)?;
    let r = m.cpu.ax();
    if r != 0 {
        super::s16(m, 0x1640, r);
    }
    m.cpu.pop16(&mut m.hw);
    m.cpu.pop16(&mut m.hw);
    m.cpu.load_seg(&mut m.hw, ES, f.sel).map_err(|e| format!("{e:?}"))?;
    m.cpu.set_di(f.off);
    Ok(r)
}

/// seg10:0670 / 0675 / 067A  Reset / Rewrite / Append(var F: Text): an
/// open file is closed first (06CA); not a text record: InOutRes 102; then
/// the mode (fmInput D7B1h / fmOutput D7B2h / fmInOut D7B3h), empty buffer,
/// and the open function (F+10h); if it fails the file stays closed
fn text_open(m: &mut Machine, mode: u16) -> Result<(), String> {
    let e = Entry::new(m);
    let f = e.ptr(m, 0);
    let fb = m.hw.sel_base(f.sel);
    let cur = Bus::rd16(&mut m.hw, fb + f.off.wrapping_add(2) as u32);
    if cur == 0xD7B1 || cur == 0xD7B2 {
        m.cpu.push16(&mut m.hw, mode);
        let s10 = m.hle.seg_sels[9];
        m.cpu.push16(&mut m.hw, f.sel);
        m.cpu.push16(&mut m.hw, f.off);
        super::call_far(m, s10, 0x06CA)?;
        m.cpu.pop16(&mut m.hw);
    } else if cur != 0xD7B0 {
        super::s16(m, 0x1640, 0x66);
        return ret(m, Ret::Far(4));
    }
    Bus::wr16(&mut m.hw, fb + f.off.wrapping_add(2) as u32, mode);
    Bus::wr16(&mut m.hw, fb + f.off.wrapping_add(8) as u32, 0);
    Bus::wr16(&mut m.hw, fb + f.off.wrapping_add(0x0A) as u32, 0);
    if text_func(m, f, 0x10)? != 0 {
        Bus::wr16(&mut m.hw, fb + f.off.wrapping_add(2) as u32, 0xD7B0);
    }
    m.cpu.set_dx(mode);
    ret(m, Ret::Far(4))
}
fn sys_reset_text(m: &mut Machine) -> Result<(), String> {
    text_open(m, 0xD7B1)
}
fn sys_rewrite_text(m: &mut Machine) -> Result<(), String> {
    text_open(m, 0xD7B2)
}
fn sys_append_text(m: &mut Machine) -> Result<(), String> {
    text_open(m, 0xD7B3)
}

/// seg10:06C6 / 06CA  Flush / Close(var F: Text): output files write their
/// buffer (F+14h); Close also calls F+1Ch and marks the file closed; a file
/// that is not open: InOutRes 103
fn text_close(m: &mut Machine, close: bool) -> Result<(), String> {
    let e = Entry::new(m);
    let f = e.ptr(m, 0);
    let fb = m.hw.sel_base(f.sel);
    let cur = Bus::rd16(&mut m.hw, fb + f.off.wrapping_add(2) as u32);
    if cur != 0xD7B1 && cur != 0xD7B2 {
        super::s16(m, 0x1640, 0x67);
        return ret(m, Ret::Far(4));
    }
    if cur == 0xD7B2 {
        text_func(m, f, 0x14)?;
    }
    m.cpu.set_al(close as u8);
    if close {
        text_func(m, f, 0x1C)?;
        Bus::wr16(&mut m.hw, fb + f.off.wrapping_add(2) as u32, 0xD7B0);
    }
    ret(m, Ret::Far(4))
}
fn sys_flush_text(m: &mut Machine) -> Result<(), String> {
    text_close(m, false)
}
fn sys_close_text(m: &mut Machine) -> Result<(), String> {
    text_close(m, true)
}

/// seg10:1B42  Eof(var F) for typed / untyped files (seg10:1B57: position
/// and size by DOS seeks, the position restored): not fmInOut: InOutRes 103
/// and False
fn sys_eof_file(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let f = e.ptr(m, 0);
    let fb = m.hw.sel_base(f.sel);
    let r = 'r: {
        if Bus::rd16(&mut m.hw, fb + f.off.wrapping_add(2) as u32) != 0xD7B3 {
            super::s16(m, 0x1640, 0x67);
            break 'r false;
        }
        let h = Bus::rd16(&mut m.hw, fb + f.off as u32);
        let seek = |m: &mut Machine, how: u16, hi: u16, lo: u16| -> Result<u32, String> {
            m.cpu.set_cx(hi);
            m.cpu.set_dx(lo);
            m.cpu.set_bx(h);
            m.cpu.set_ax(how);
            super::soft_int(m, 0x21)?;
            Ok((m.cpu.dx() as u32) << 16 | m.cpu.ax() as u32)
        };
        let pos = seek(m, 0x4201, 0, 0)?;
        let size = seek(m, 0x4202, 0, 0)?;
        let p = seek(m, 0x4200, (pos >> 16) as u16, pos as u16)?;
        if m.cpu.getf(CF) {
            break 'r false;
        }
        m.cpu.set_cx(size as u16);
        m.cpu.set_bx((size >> 16) as u16);
        p >= size
    };
    m.cpu.set_al(r as u8);
    ret(m, Ret::Far(4))
}

/// An imported function's far pointer as the loader patched it into the
/// `lcall` at seg10:`at` (operand offset)
fn import_at(m: &mut Machine, at: u16) -> (u16, u16) {
    let b = m.hle.seg_bases[9];
    (Bus::rd16(&mut m.hw, b + at as u32 + 2), Bus::rd16(&mut m.hw, b + at as u32))
}

/// seg10:03DB (near)  allocate AX bytes -> DX:AX (0:0 for 0 bytes), CF on
/// failure: blocks below HeapLimit (DS:162A) come from the sub-allocator
/// (seg10:044E, still the original), larger ones from RTM (seg10:0433,
/// ordinal 5, an allocation with flags 2); when both fail the HeapError
/// function (DS:1630) decides: 1 = fail, 2 = retry
fn heap_alloc(m: &mut Machine) -> Result<(), String> {
    let size = m.cpu.ax();
    if size == 0 {
        m.cpu.set_ax(0);
        m.cpu.set_dx(0);
        m.cpu.logic(0, 16); // xor ax,ax
        return Ok(());
    }
    { let a = m.hle.layout.ds(0xF70A); super::s16(m, a, size) };
    let sub = |m: &mut Machine| -> Result<bool, String> {
        super::call_near(m, 10, 0x044E, &[])?;
        Ok(!m.cpu.getf(CF))
    };
    loop {
        let ax = super::g16(m, m.hle.layout.ds(0xF70A));
        m.cpu.set_ax(ax);
        let ok = if ax < super::g16(m, 0x162A) {
            sub(m)? || {
                { let v = super::g16(m, m.hle.layout.ds(0xF70A)); m.cpu.set_ax(v); }
                global_alloc(m)?
            }
        } else if global_alloc(m)? {
            true
        } else if super::g16(m, 0x162A) != 0 && super::g16(m, m.hle.layout.ds(0xF70A)) <= super::g16(m, 0x162C).wrapping_sub(0x0C) {
            { let v = super::g16(m, m.hle.layout.ds(0xF70A)); m.cpu.set_ax(v); }
            sub(m)?
        } else {
            false
        };
        if ok {
            m.cpu.setf(CF, false);
            return Ok(());
        }
        // HeapError(size): 0 = fail (CF, AX = size), 1 = nil, 2 = retry
        let (ho, hs) = (super::g16(m, 0x1630), super::g16(m, 0x1632));
        let r = if ho | hs != 0 {
            let v = super::g16(m, m.hle.layout.ds(0xF70A));
            m.cpu.push16(&mut m.hw, v);
            super::call_far(m, hs, ho)?;
            m.cpu.ax()
        } else {
            0
        };
        if r > 1 {
            continue;
        }
        if r == 1 {
            m.cpu.set_ax(0);
            m.cpu.set_dx(0);
            m.cpu.logic(0, 16); // xor ax,ax
        } else {
            m.cpu.sub(r as u32, 1, 0, 16); // cmp ax,1 (CF)
            { let v = super::g16(m, m.hle.layout.ds(0xF70A)); m.cpu.set_ax(v); }
        }
        return Ok(());
    }
}

/// seg10:033E  GetMem(Size): Pointer (DX:AX); heap overflow is runtime
/// error 203
fn sys_getmem(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let size = e.w(m, 0);
    m.cpu.set_ax(size);
    heap_alloc(m)?;
    if m.cpu.getf(CF) {
        return run_error(m, 0xCB);
    }
    ret(m, Ret::Far(2))
}

/// seg10:03A6  MaxAvail: the largest free block: RTM ordinal 21 (2, 0) ->
/// DX:AX; below 64K also the largest free sub-heap block (the ring of heap
/// segments from DS:1628, free size at [8], next at [0Ah])
fn sys_maxavail(m: &mut Machine) -> Result<(), String> {
    avail(m, 0x03B0, true)
}

/// seg10:0378  MemAvail: RTM ordinal 21 (2, 0) plus the free bytes of every
/// sub-heap segment
fn sys_memavail(m: &mut Machine) -> Result<(), String> {
    avail(m, 0x0382, false)
}

fn avail(m: &mut Machine, imp: u16, max: bool) -> Result<(), String> {
    m.cpu.push16(&mut m.hw, 2);
    m.cpu.push16(&mut m.hw, 0);
    let (sel, off) = import_at(m, imp);
    super::call_far(m, sel, off)?;
    let first = super::g16(m, 0x1628);
    let (mut ax, mut dx) = (m.cpu.ax(), m.cpu.dx());
    if !max || dx == 0 {
        let mut cx = first;
        while cx != 0 {
            m.cpu.load_seg(&mut m.hw, ES, cx).map_err(|e| format!("{e:?}"))?;
            let b = m.hw.sel_base(cx);
            let free = Bus::rd16(&mut m.hw, b + 8);
            if max {
                if ax < free {
                    ax = free;
                }
            } else {
                let (s, c) = ax.overflowing_add(free);
                ax = s;
                dx = dx.wrapping_add(c as u16);
            }
            cx = Bus::rd16(&mut m.hw, b + 0x0A);
            if cx == first {
                break;
            }
        }
        m.cpu.set_cx(cx);
    }
    m.cpu.set_ax(ax);
    m.cpu.set_dx(dx);
    ret(m, Ret::Far(0))
}

/// seg10:0433 (near)  RTM allocation of AX bytes (ordinal 5: dword size,
/// flags 2, handle out): DX = the block's selector, AX = 0; CF on failure
fn global_alloc(m: &mut Machine) -> Result<bool, String> {
    let size = m.cpu.ax();
    m.cpu.push16(&mut m.hw, 0);
    let dx = m.cpu.sp();
    let ss = m.cpu.sreg[crate::cpu::SS];
    for v in [0, size, 2, 0, 0, ss, dx] {
        m.cpu.push16(&mut m.hw, v);
    }
    let (sel, off) = import_at(m, 0x0443);
    super::call_far(m, sel, off)?;
    let d = m.cpu.pop16(&mut m.hw);
    m.cpu.set_dx(d);
    let ax = m.cpu.ax();
    m.cpu.logic(ax as u32, 16);
    let ok = ax == 0;
    if !ok {
        m.cpu.setf(CF, true);
    }
    Ok(ok)
}

/// seg10:011c  the System unit's exit procedure (ExitProc from sys_init;
/// the last one the exit loop runs): Close(Input), Close(Output), then the
/// 21 interrupt vectors saved at start-up (DS:F684h, offset and selector
/// each) go back through DPMI: per word w of the table cs:0242h, BL = w
/// >> 8 and AX = (200h | (w & FFh)) + 1 (0203h exception handler, 0205h
/// protected-mode vector, 0201h real-mode vector), CX:DX the saved vector
fn sys_exit_proc(m: &mut Machine) -> Result<(), String> {
    let ds = m.cpu.sreg[crate::cpu::DS];
    let s10 = m.hle.seg_sels[9];
    for f in [0xF484u16, 0xF584] {
        m.cpu.set_ax(f);
        m.cpu.push16(&mut m.hw, ds);
        m.cpu.push16(&mut m.hw, f);
        super::call_far(m, s10, 0x06CA)?;
    }
    let (mut di, mut si) = (0xF684u16, 0x0242u16);
    m.cpu.setf(DF, false);
    for k in (1..=0x15u16).rev() {
        m.cpu.push16(&mut m.hw, k);
        let w = code16(m, si);
        si = si.wrapping_add(2);
        m.cpu.set8(3, (w >> 8) as u8); // BL
        m.cpu.set_ax((0x0200 | (w & 0xFF)).wrapping_add(1));
        let (dx, cx) = (super::g16(m, di), super::g16(m, di.wrapping_add(2)));
        m.cpu.set_dx(dx);
        m.cpu.set_cx(cx);
        m.cpu.set16(crate::cpu::ESI, si);
        m.cpu.set16(crate::cpu::EDI, di);
        super::soft_int(m, 0x31)?;
        di = di.wrapping_add(4);
        m.cpu.set16(crate::cpu::EDI, di);
        m.cpu.pop16(&mut m.hw);
        m.cpu.set_cx(k - 1);
    }
    ret(m, Ret::Far(0))
}

/// A word of seg10's code bytes (patched relocation operands, tables)
fn code16(m: &mut Machine, off: u16) -> u16 {
    let b = m.hle.seg_bases[9];
    Bus::rd16(&mut m.hw, b + off as u32)
}

/// seg10:0007  System unit start-up (first call of the program): DS =
/// DGROUP; PrefixSeg (DS:163E) = ES, DS:1626 = DI; stack limits at SS:0A..0E
/// (bottom 10h, top = SP before the call); DPMI 0400h -> Test8086 (DS:1650,
/// CPU type - 1); the selectors Seg0040.. (DS:1646..164E, imported
/// constants); the 21 real-mode vectors of the table at cs:0242 saved at
/// DS:F684 (DPMI 0200h); vector 5's copy into the code alias (cs + AHINCR,
/// [2]/[4]); exception handlers 0 -> cs:014F, and unless INT 2Fh FB43h
/// answers, 0Ch -> 0155 / 0Dh -> 015B (DPMI 0203h); INT 21h -> cs:01A2
/// (0205h); real-mode callbacks for vectors 23h / 24h (seg10:0108: 0303h
/// with the PM code at cs:01C8 / cs:01D8, regs at DS:F6D8, then 0201h);
/// Assign + Reset(Input), Assign + Rewrite(Output) with the empty name at
/// cs:026C; ExitProc (DS:1634) = cs:011C
fn sys_init(m: &mut Machine) -> Result<(), String> {
    use crate::cpu::{DS, SS};
    let cs = m.hle.seg_sels[9];
    // (the operand at cs:0008 is under the hook's trap)
    let dg = m.hle.seg_sels[10];
    let (es0, di0) = (m.cpu.sreg[ES], m.cpu.di());
    m.cpu.load_seg(&mut m.hw, DS, dg).map_err(|e| format!("{e:?}"))?;
    m.cpu.set16(crate::cpu::EBP, 0);
    super::s16(m, 0x163E, es0);
    super::s16(m, 0x1626, di0);
    let top = m.cpu.sp().wrapping_add(4);
    let ssb = m.hw.sel_base(m.cpu.sreg[SS]);
    Bus::wr16(&mut m.hw, ssb + 0x0A, 0x10);
    Bus::wr16(&mut m.hw, ssb + 0x0C, top);
    Bus::wr16(&mut m.hw, ssb + 0x0E, top);
    m.cpu.set_ax(0x0400);
    super::soft_int(m, 0x31)?;
    let cl = m.cpu.cl().wrapping_sub(1);
    m.cpu.set8(1, cl);
    super::s8(m, 0x1650, cl);
    for (k, at) in [0x39u16, 0x3F, 0x45, 0x4B, 0x51].iter().enumerate() {
        let v = code16(m, *at);
        super::s16(m, 0x1646 + 2 * k as u16, v);
    }
    for k in 0..0x15u16 {
        let w = code16(m, 0x0242 + 2 * k);
        m.cpu.set8(3, (w >> 8) as u8);
        m.cpu.set_ax(0x0200 | (w & 0xFF));
        super::soft_int(m, 0x31)?;
        let (dx, cx) = (m.cpu.dx(), m.cpu.cx());
        super::s16(m, 0xF684 + 4 * k, dx);
        super::s16(m, 0xF686 + 4 * k, cx);
    }
    m.cpu.set_cx(0);
    m.cpu.set_si(0x0242 + 0x2A);
    m.cpu.set_di(0xF684 + 0x54);
    let alias = cs.wrapping_add(code16(m, 0x0075));
    m.cpu.set_ax(alias);
    m.cpu.load_seg(&mut m.hw, ES, alias).map_err(|e| format!("{e:?}"))?;
    let ab = m.hw.sel_base(alias);
    let (v0, v1) = (super::g16(m, 0xF698), super::g16(m, 0xF69A));
    Bus::wr16(&mut m.hw, ab + 2, v0);
    Bus::wr16(&mut m.hw, ab + 4, v1);
    let dpmi = |m: &mut Machine, ax: u16, bl: u8, dx: u16| -> Result<(), String> {
        m.cpu.set_ax(ax);
        m.cpu.set8(3, bl);
        m.cpu.set_dx(dx);
        m.cpu.set_cx(cs);
        super::soft_int(m, 0x31)
    };
    dpmi(m, 0x0203, 0, 0x014F)?;
    m.cpu.set_ax(0xFB43);
    m.cpu.set_bx(0x0100);
    super::soft_int(m, 0x2F)?;
    if m.cpu.bx() != 0xFB43 {
        dpmi(m, 0x0203, 0x0C, 0x0155)?;
        dpmi(m, 0x0203, 0x0D, 0x015B)?;
    }
    dpmi(m, 0x0205, 0x21, 0x01A2)?;
    for (bl, si) in [(0x23u8, 0x01C8u16), (0x24, 0x01D8)] {
        m.cpu.set8(3, bl);
        m.cpu.set_si(si);
        super::call_near(m, 10, 0x0108, &[])?;
    }
    for (f, open) in [(0xF484u16, 0x0670u16), (0xF584, 0x0675)] {
        for v in [dg, f, dg, f, cs, 0x026C] {
            m.cpu.push16(&mut m.hw, v);
        }
        super::call_far(m, cs, 0x05F2)?;
        super::call_far(m, cs, open)?;
    }
    super::s16(m, 0x1634, 0x011C);
    super::s16(m, 0x1636, cs);
    ret(m, Ret::Far(0))
}


// ------------------------------------------------------------------
// Register-interface helpers of the System unit, flag-exact (callers
// branch on the flags these leave).

fn seg_base(m: &mut Machine, r: usize) -> u32 {
    let sel = m.cpu.sreg[r];
    m.hw.sel_base(sel)
}

fn load(m: &mut Machine, r: usize, v: u16) -> Result<(), String> {
    m.cpu.load_seg(&mut m.hw, r, v).map_err(|e| format!("{e:?}"))
}

fn bx(m: &Machine) -> u16 {
    m.cpu.get16(crate::cpu::EBX)
}

fn set_bx(m: &mut Machine, v: u16) {
    m.cpu.set16(crate::cpu::EBX, v)
}

fn si(m: &Machine) -> u16 {
    m.cpu.get16(crate::cpu::ESI)
}

fn set_si(m: &mut Machine, v: u16) {
    m.cpu.set16(crate::cpu::ESI, v)
}

/// seg10:0bab  ES:DI = a file: Mode <> fmInOut (D7B3h): InOutRes := 67h
/// (flags: the compare)
fn file_check_inout(m: &mut Machine) -> Result<(), String> {
    let b = seg_base(m, ES);
    let v = Bus::rd16(&mut m.hw, b + m.cpu.di().wrapping_add(2) as u32);
    m.cpu.sub(v as u32, 0xD7B3, 0, 16);
    if v != 0xD7B3 {
        super::s16(m, 0x1640, 0x67);
    }
    ret(m, Ret::Near(0))
}

/// seg10:0925 / 0933  ES:BX = a TextRec: its InOutFunc (+14h) / FlushFunc
/// (+18h) called with F; a nonzero result goes to InOutRes
fn text_call(m: &mut Machine, at: u16) -> Result<(), String> {
    let (es, b0) = (m.cpu.sreg[ES], bx(m));
    let b = seg_base(m, ES);
    let off = Bus::rd16(&mut m.hw, b + b0.wrapping_add(at) as u32);
    let sel = Bus::rd16(&mut m.hw, b + b0.wrapping_add(at + 2) as u32);
    m.cpu.push16(&mut m.hw, es);
    m.cpu.push16(&mut m.hw, b0);
    super::call_far(m, sel, off)?;
    let ax = m.cpu.ax();
    m.cpu.logic(ax as u32, 16);
    if ax != 0 {
        super::s16(m, 0x1640, ax);
    }
    ret(m, Ret::Near(0))
}

/// seg10:090a (far)  Flush(var F: Text) after a Write: FlushFunc (0933)
/// when its segment word (+1Ah) is nonzero and InOutRes is 0. ES:BX = F
fn text_flush_if(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let f = e.ptr(m, 0);
    load(m, ES, f.sel)?;
    set_bx(m, f.off);
    let v = f.rd16(m, 0x1A);
    m.cpu.sub(v as u32, 0, 0, 16);
    if v != 0 {
        let r = super::g16(m, 0x1640);
        m.cpu.sub(r as u32, 0, 0, 16);
        if r == 0 {
            super::call_near(m, 10, 0x0933, &[])?;
        }
    }
    ret(m, Ret::Far(4))
}

/// seg10:0987  Write(var f: Text; c: Char; width) (far, the file stays
/// on the stack for the flush): width-1 spaces first (seg10:0803), then
/// with InOutRes clear and the file open for output (D7B2h, else
/// InOutRes := 69h) the char goes to the buffer at ++BufPos; a full
/// buffer runs InOutFunc (seg10:0925)
fn write_char(m: &mut Machine) -> Result<(), String> {
    let e = Entry::new(m);
    let f = e.ptr(m, 4);
    let c = e.b(m, 2);
    load(m, ES, f.sel)?;
    set_bx(m, f.off);
    let w = e.w(m, 0);
    let dx = m.cpu.dec(w as u32, 16) as u16;
    m.cpu.set_dx(dx);
    if !(m.cpu.getf(crate::cpu::ZF) || m.cpu.getf(crate::cpu::SF) != m.cpu.getf(crate::cpu::OF)) {
        super::call_near(m, 10, 0x0803, &[])?;
    }
    let r = super::g16(m, 0x1640);
    m.cpu.sub(r as u32, 0, 0, 16);
    if r != 0 {
        return ret(m, Ret::Far(4));
    }
    let t = super::FarPtr { sel: m.cpu.sreg[ES], off: bx(m) };
    let mode = t.rd16(m, 2);
    m.cpu.sub(mode as u32, 0xD7B2, 0, 16);
    if mode != 0xD7B2 {
        super::s16(m, 0x1640, 0x69);
        return ret(m, Ret::Far(4));
    }
    let p0 = t.rd16(m, 8);
    let pos = m.cpu.inc(p0 as u32, 16) as u16;
    t.wr16(m, 8, pos);
    m.cpu.set_di(pos);
    let size = t.rd16(m, 4);
    m.cpu.set_dx(size);
    let buf = super::FarPtr { off: t.rd16(m, 0x0C), sel: t.rd16(m, 0x0E) };
    load(m, ES, buf.sel)?;
    set_bx(m, buf.off);
    m.cpu.set_al(c);
    buf.wr8(m, pos.wrapping_sub(1), c);
    m.cpu.sub(pos as u32, size as u32, 0, 16);
    if pos == size {
        load(m, ES, f.sel)?;
        set_bx(m, f.off);
        super::call_near(m, 10, 0x0925, &[])?;
    }
    ret(m, Ret::Far(4))
}

/// one digit: DL + '0' (+ 7 above '9')
fn digit(m: &mut Machine, r: u16) -> u8 {
    let dl = m.cpu.add((r & 0xFF) as u32, 0x30, 0, 8);
    m.cpu.sub(dl, 0x3A, 0, 8);
    let dl = if dl < 0x3A { dl } else { m.cpu.add(dl, 7, 0, 8) };
    m.cpu.set_dx((r & 0xFF00) | dl as u16);
    dl as u8
}

/// seg10:0301  AX in base CX as digits stored backwards before DS:BX
/// (BX ends at the first digit)
fn digits_word(m: &mut Machine) -> Result<(), String> {
    let cx = m.cpu.cx();
    if cx == 0 {
        return Err("digits_word: divide by zero".into());
    }
    let b = seg_base(m, crate::cpu::DS);
    loop {
        let ax = m.cpu.ax();
        m.cpu.set_ax(ax / cx);
        let dl = digit(m, ax % cx);
        let p = m.cpu.dec(bx(m) as u32, 16) as u16;
        set_bx(m, p);
        Bus::wr8(&mut m.hw, b + p as u32, dl);
        let ax = m.cpu.ax();
        m.cpu.logic(ax as u32, 16);
        if ax == 0 {
            break;
        }
    }
    ret(m, Ret::Near(0))
}

/// seg10:19cd  BX:AX (unsigned) in base SI as digits stored backwards
/// before ES:DI; CX := CX - DI (the length when CX was the end)
fn digits_long(m: &mut Machine) -> Result<(), String> {
    let s = si(m);
    if s == 0 {
        return Err("digits_long: divide by zero".into());
    }
    let b = seg_base(m, ES);
    loop {
        let (hi, lo) = (bx(m), m.cpu.ax());
        let (q1, r1) = (hi / s, hi % s);
        let n = (r1 as u32) << 16 | lo as u32;
        let (q2, r2) = ((n / s as u32) as u16, (n % s as u32) as u16);
        set_bx(m, q1);
        m.cpu.set_ax(q2);
        let dl = digit(m, r2);
        let di = m.cpu.dec(m.cpu.di() as u32, 16) as u16;
        m.cpu.set_di(di);
        Bus::wr8(&mut m.hw, b + di as u32, dl);
        let dx = m.cpu.logic((q2 | q1) as u32, 16) as u16;
        m.cpu.set_dx(dx);
        if dx == 0 {
            break;
        }
    }
    let (cx, di) = (m.cpu.cx(), m.cpu.di());
    let r = m.cpu.sub(cx as u32, di as u32, 0, 16) as u16;
    m.cpu.set_cx(r);
    Ok(())
}

/// seg10:19b1  Str of the Longint DX:AX in decimal, stored backwards
/// before ES:DI ('-' first when negative); CX := length
fn str_long_digits(m: &mut Machine) -> Result<(), String> {
    let di = m.cpu.di();
    m.cpu.set_cx(di);
    set_si(m, 10);
    let hi = m.cpu.dx();
    set_bx(m, hi);
    m.cpu.logic(hi as u32, 16);
    if hi & 0x8000 == 0 {
        digits_long(m)?;
        return ret(m, Ret::Near(0));
    }
    let h = m.cpu.sub(0, hi as u32, 0, 16);
    let ax = m.cpu.ax();
    let a = m.cpu.sub(0, ax as u32, 0, 16);
    m.cpu.set_ax(a as u16);
    let c = m.cpu.getf(CF) as u32;
    let h = m.cpu.sub(h, 0, c, 16);
    set_bx(m, h as u16);
    digits_long(m)?;
    let di = m.cpu.dec(m.cpu.di() as u32, 16) as u16;
    m.cpu.set_di(di);
    let b = seg_base(m, ES);
    Bus::wr8(&mut m.hw, b + di as u32, b'-');
    let cx = m.cpu.inc(m.cpu.cx() as u32, 16) as u16;
    m.cpu.set_cx(cx);
    ret(m, Ret::Near(0))
}

/// seg10:196c  RandSeed (1642h) := RandSeed * 08088405h + 1, by the
/// original's shifts and adds (the low multiplier word at cs:19A2);
/// DX:AX = the new seed
fn rand_next_seed(m: &mut Machine) -> Result<(), String> {
    let ax = super::g16(m, 0x1642);
    let bx0 = super::g16(m, 0x1644);
    let mw = code16(m, 0x19A2);
    let c = &mut m.cpu;
    let p = ax as u32 * mw as u32;
    let (mut lo, mut dx) = (p as u16, (p >> 16) as u16);
    c.szp(lo as u32, 16);
    c.setf(CF, dx != 0);
    c.setf(crate::cpu::OF, dx != 0);
    let mut cx = ax;
    for _ in 0..3 {
        cx = c.shift(4, cx as u32, 1, 16) as u16;
    }
    let ch = c.add((cx >> 8) as u32, (cx & 0xFF) as u32, 0, 8) as u16;
    cx = ch << 8 | (cx & 0xFF);
    dx = c.add(dx as u32, cx as u32, 0, 16) as u16;
    dx = c.add(dx as u32, bx0 as u32, 0, 16) as u16;
    let mut bx = bx0;
    for _ in 0..2 {
        bx = c.shift(4, bx as u32, 1, 16) as u16;
    }
    dx = c.add(dx as u32, bx as u32, 0, 16) as u16;
    let dh = c.add((dx >> 8) as u32, (bx & 0xFF) as u32, 0, 8) as u16;
    dx = dh << 8 | (dx & 0xFF);
    cx = (cx & 0xFF00) | 5;
    bx = c.shift(4, bx as u32, 5, 16) as u16;
    let dh = c.add((dx >> 8) as u32, (bx & 0xFF) as u32, 0, 8) as u16;
    dx = dh << 8 | (dx & 0xFF);
    lo = c.add(lo as u32, 1, 0, 16) as u16;
    let cf = c.getf(CF) as u32;
    dx = c.add(dx as u32, 0, cf, 16) as u16;
    c.set_ax(lo);
    c.set_dx(dx);
    c.set_cx(cx);
    c.set16(crate::cpu::EBX, bx);
    super::s16(m, 0x1642, lo);
    super::s16(m, 0x1644, dx);
    ret(m, Ret::Near(0))
}

/// seg10:0cde  scan the PSP command tail (ES := PrefixSeg 163Eh, from
/// 81h, length at 80h) for word DX (DX = 0: all): BX = words counted,
/// SI = the last word's start, AX = its length (0: no such word)
fn param_scan(m: &mut Machine) -> Result<(), String> {
    let psp = super::g16(m, 0x163E);
    load(m, ES, psp)?;
    let b = seg_base(m, ES);
    let rd = |m: &mut Machine, o: u16| Bus::rd8(&mut m.hw, b + o as u32) as u32;
    let mut cx = rd(m, 0x80) as u16;
    let mut di = 0x81u16;
    let mut bxv = 0u16;
    let mut dx = m.cpu.dx();
    loop {
        while cx != 0 {
            let c = rd(m, di);
            m.cpu.sub(c, 0x20, 0, 8);
            if c > 0x20 {
                break;
            }
            di = di.wrapping_add(1);
            cx -= 1;
        }
        let s = di;
        while cx != 0 {
            let c = rd(m, di);
            m.cpu.sub(c, 0x20, 0, 8);
            if c <= 0x20 {
                break;
            }
            di = di.wrapping_add(1);
            cx -= 1;
        }
        let len = m.cpu.sub(di as u32, s as u32, 0, 16) as u16;
        m.cpu.set_ax(len);
        set_si(m, s);
        if len == 0 {
            break;
        }
        bxv = m.cpu.inc(bxv as u32, 16) as u16;
        dx = m.cpu.dec(dx as u32, 16) as u16;
        if dx == 0 {
            break;
        }
    }
    m.cpu.set_cx(cx);
    m.cpu.set_di(di);
    set_bx(m, bxv);
    m.cpu.set_dx(dx);
    ret(m, Ret::Near(0))
}

/// seg10:0803 / 0852  ES:BX = a TextRec open for output: DX spaces (0803)
/// or AX bytes from DX:SI (0852) into its buffer, InOutFunc (0925) each
/// time it fills. InOutRes set: nothing; not fmOutput: InOutRes := 69h
fn text_put_reg(m: &mut Machine, block: bool) -> Result<(), String> {
    let r = super::g16(m, 0x1640);
    m.cpu.sub(r as u32, 0, 0, 16);
    if r != 0 {
        return ret(m, Ret::Near(0));
    }
    let (fs, fo) = (m.cpu.sreg[ES], bx(m));
    let f = super::FarPtr { sel: fs, off: fo };
    let mode = f.rd16(m, 2);
    m.cpu.sub(mode as u32, 0xD7B2, 0, 16);
    if mode != 0xD7B2 {
        super::s16(m, 0x1640, 0x69);
        return ret(m, Ret::Near(0));
    }
    let src_sel = m.cpu.dx();
    loop {
        let size = f.rd16(m, 4);
        let pos = f.rd16(m, 8);
        let mut cx = m.cpu.sub(size as u32, pos as u32, 0, 16) as u16;
        let left = if block { m.cpu.ax() } else { m.cpu.dx() };
        let mut rest = m.cpu.sub(left as u32, cx as u32, 0, 16) as u16;
        if m.cpu.getf(CF) {
            cx = m.cpu.add(cx as u32, rest as u32, 0, 16) as u16;
            rest = m.cpu.logic(0, 16) as u16;
        }
        if block {
            m.cpu.set_ax(rest);
            for v in [m.cpu.sreg[crate::cpu::DS], fs, fo] {
                m.cpu.push16(&mut m.hw, v);
            }
        } else {
            m.cpu.set_dx(rest);
            m.cpu.push16(&mut m.hw, fs);
        }
        let buf = super::FarPtr { off: f.rd16(m, 0x0C), sel: f.rd16(m, 0x0E) };
        let bb = m.hw.sel_base(buf.sel);
        let mut di = m.cpu.add(pos as u32, buf.off as u32, 0, 16) as u16;
        let sb = m.hw.sel_base(src_sel);
        let mut s = si(m);
        for _ in 0..cx {
            let c = if block { Bus::rd8(&mut m.hw, sb + s as u32) } else { b' ' };
            Bus::wr8(&mut m.hw, bb + di as u32, c);
            di = di.wrapping_add(1);
            s = s.wrapping_add(1);
        }
        m.cpu.setf(DF, false);
        m.cpu.set_cx(0);
        let di = m.cpu.sub(di as u32, buf.off as u32, 0, 16) as u16;
        m.cpu.set_di(di);
        if block {
            set_si(m, s);
            set_bx(m, buf.off);
            let v = m.cpu.pop16(&mut m.hw);
            set_bx(m, v);
            m.cpu.pop16(&mut m.hw);
            let ds = m.cpu.pop16(&mut m.hw);
            load(m, crate::cpu::DS, ds)?;
        } else {
            m.cpu.set_al(0x20);
            set_si(m, buf.off);
            m.cpu.pop16(&mut m.hw);
        }
        load(m, ES, fs)?;
        f.wr16(m, 8, di);
        let size = f.rd16(m, 4);
        m.cpu.sub(di as u32, size as u32, 0, 16);
        if di == size {
            let regs: Vec<u16> = if block {
                vec![m.cpu.ax(), m.cpu.dx(), si(m), fs, fo]
            } else {
                vec![m.cpu.dx(), fs, fo]
            };
            for &v in &regs {
                m.cpu.push16(&mut m.hw, v);
            }
            super::call_near(m, 10, 0x0925, &[])?;
            let mut back = Vec::new();
            for _ in 0..regs.len() {
                back.push(m.cpu.pop16(&mut m.hw));
            }
            set_bx(m, back[0]);
            load(m, ES, back[1])?;
            if block {
                set_si(m, back[2]);
                m.cpu.set_dx(back[3]);
                m.cpu.set_ax(back[4]);
            } else {
                m.cpu.set_dx(back[2]);
            }
        }
        let left = if block { m.cpu.ax() } else { m.cpu.dx() };
        m.cpu.logic(left as u32, 16);
        if left == 0 {
            break;
        }
    }
    ret(m, Ret::Near(0))
}

/// seg10:1b57  the file at [SP+6] (ES:DI): its position and size by DOS
/// seeks (4201h, 4202h, back with 4200h): DX:AX = the position, BX:CX =
/// the size. Not fmInOut: InOutRes := 67h, DX:AX = 0, CF
fn file_pos_size(m: &mut Machine) -> Result<(), String> {
    let sp = m.cpu.sp();
    let ssb = seg_base(m, crate::cpu::SS);
    let o = Bus::rd16(&mut m.hw, ssb + sp.wrapping_add(6) as u32);
    let s = Bus::rd16(&mut m.hw, ssb + sp.wrapping_add(8) as u32);
    set_bx(m, sp);
    load(m, ES, s)?;
    m.cpu.set_di(o);
    let f = super::FarPtr { sel: s, off: o };
    let mode = f.rd16(m, 2);
    m.cpu.sub(mode as u32, 0xD7B3, 0, 16);
    if mode != 0xD7B3 {
        super::s16(m, 0x1640, 0x67);
        m.cpu.logic(0, 16);
        m.cpu.set_ax(0);
        m.cpu.set_dx(0);
        m.cpu.setf(CF, true);
        return ret(m, Ret::Near(0));
    }
    m.cpu.logic(0, 16);
    let seek = |m: &mut Machine, how: u16, cx: u16, dx: u16| -> Result<(), String> {
        m.cpu.set_cx(cx);
        m.cpu.set_dx(dx);
        let h = f.rd16(m, 0);
        set_bx(m, h);
        m.cpu.set_ax(how);
        super::soft_int(m, 0x21)
    };
    seek(m, 0x4201, 0, 0)?;
    let (pdx, pax) = (m.cpu.dx(), m.cpu.ax());
    m.cpu.push16(&mut m.hw, pdx);
    m.cpu.push16(&mut m.hw, pax);
    m.cpu.logic(0, 16);
    seek(m, 0x4202, 0, 0)?;
    let lo = m.cpu.pop16(&mut m.hw);
    let hi = m.cpu.pop16(&mut m.hw);
    let (sdx, sax) = (m.cpu.dx(), m.cpu.ax());
    m.cpu.push16(&mut m.hw, sdx);
    m.cpu.push16(&mut m.hw, sax);
    seek(m, 0x4200, hi, lo)?;
    let c = m.cpu.pop16(&mut m.hw);
    m.cpu.set_cx(c);
    let b = m.cpu.pop16(&mut m.hw);
    set_bx(m, b);
    ret(m, Ret::Near(0))
}

/// seg10:0108  DPMI 0303h: a real-mode callback to cs:SI with the
/// register structure DS:F6D8, then 0201h: real-mode vector BL := it
fn dpmi_rm_callback(m: &mut Machine) -> Result<(), String> {
    use crate::cpu::DS;
    m.cpu.set_ax(0x0303);
    m.cpu.set_di(0xF6D8);
    let ds = m.cpu.sreg[DS];
    load(m, ES, ds)?;
    let cs = m.hle.seg_sels[9];
    load(m, DS, cs)?;
    super::soft_int(m, 0x31)?;
    let es = m.cpu.sreg[ES];
    load(m, DS, es)?;
    m.cpu.set_ax(0x0201);
    super::soft_int(m, 0x31)?;
    ret(m, Ret::Near(0))
}

/// seg10:04b8  first fit of AX bytes in the free list of heap block ES
/// (links at +4.., each free entry: next, size): the entry is split or
/// unlinked, ES:[8] (free bytes) -= AX; BX = the block found, CF clear.
/// None: CF set
fn heap_fit(m: &mut Machine) -> Result<(), String> {
    let b = seg_base(m, ES);
    let ax = m.cpu.ax();
    let rd = |m: &mut Machine, o: u16| Bus::rd16(&mut m.hw, b + o as u32);
    let mut bxv = 4u16;
    loop {
        set_si(m, bxv);
        bxv = rd(m, bxv);
        set_bx(m, bxv);
        m.cpu.sub(bxv as u32, 1, 0, 16);
        if bxv < 1 {
            return ret(m, Ret::Near(0));
        }
        let sz = rd(m, bxv.wrapping_add(2));
        let dx = m.cpu.sub(sz as u32, ax as u32, 0, 16) as u16;
        m.cpu.set_dx(dx);
        if m.cpu.getf(CF) {
            continue;
        }
        let mut cx = rd(m, bxv);
        if dx != 0 {
            let di = m.cpu.add(bxv as u32, ax as u32, 0, 16) as u16;
            m.cpu.set_di(di);
            Bus::wr16(&mut m.hw, b + di as u32, cx);
            Bus::wr16(&mut m.hw, b + di.wrapping_add(2) as u32, dx);
            cx = di;
        }
        m.cpu.set_cx(cx);
        let s = si(m);
        Bus::wr16(&mut m.hw, b + s as u32, cx);
        let free = rd(m, 8);
        let v = m.cpu.sub(free as u32, ax as u32, 0, 16) as u16;
        Bus::wr16(&mut m.hw, b + 8, v);
        m.cpu.setf(CF, false);
        return ret(m, Ret::Near(0));
    }
}

/// seg10:047c  a new sub-allocator block of HeapBlock (162Ch) bytes from
/// RTM (0433): header "TP", 0, 0Ch (first free), 0, free bytes, the ring
/// link (the current block's +0Ah exchanged), 0, then the one free entry's
/// size. ES = the block; AX preserved; CF on failure
fn heap_new_block(m: &mut Machine) -> Result<(), String> {
    let ax0 = m.cpu.ax();
    m.cpu.push16(&mut m.hw, ax0);
    let hb = super::g16(m, 0x162C);
    m.cpu.set_ax(hb);
    super::call_near(m, 10, 0x0433, &[])?;
    if m.cpu.getf(CF) {
        let a = m.cpu.pop16(&mut m.hw);
        m.cpu.set_ax(a);
        return ret(m, Ret::Near(0));
    }
    let dx = m.cpu.dx();
    load(m, ES, dx)?;
    let b = seg_base(m, ES);
    m.cpu.setf(DF, false);
    let free = m.cpu.sub(hb as u32, 0x0C, 0, 16) as u16;
    for (k, v) in [0x5054u16, 0, 0x0C, 0, free].into_iter().enumerate() {
        Bus::wr16(&mut m.hw, b + 2 * k as u32, v);
    }
    let cur = super::g16(m, 0x1628);
    m.cpu.set_cx(cur);
    let mut link = dx;
    if cur != 0 {
        let cb = m.hw.sel_base(cur);
        link = Bus::rd16(&mut m.hw, cb + 0x0A);
        Bus::wr16(&mut m.hw, cb + 0x0A, dx);
    }
    for (k, v) in [link, 0, free].into_iter().enumerate() {
        Bus::wr16(&mut m.hw, b + 0x0A + 2 * k as u32, v);
    }
    m.cpu.set_di(0x10);
    let a = m.cpu.pop16(&mut m.hw);
    m.cpu.set_ax(a);
    ret(m, Ret::Near(0))
}

/// seg10:044e  sub-allocate AX bytes (rounded up to 4): first fit in the
/// ring of blocks from HeapList (1628h), else a new block; DX:AX = the
/// pointer and HeapList := its block; CF when out of memory
fn heap_sub_alloc(m: &mut Machine) -> Result<(), String> {
    let ax = m.cpu.add(m.cpu.ax() as u32, 3, 0, 16) as u16;
    let al = m.cpu.logic((ax & 0xFC) as u32, 8) as u16;
    m.cpu.set_ax((ax & 0xFF00) | al);
    let head = super::g16(m, 0x1628);
    m.cpu.set_cx(head);
    let mut found = false;
    if head != 0 {
        let mut cx = head;
        loop {
            load(m, ES, cx)?;
            super::call_near(m, 10, 0x04B8, &[])?;
            if !m.cpu.getf(CF) {
                found = true;
                break;
            }
            let b = seg_base(m, ES);
            cx = Bus::rd16(&mut m.hw, b + 0x0A);
            m.cpu.set_cx(cx);
            let h = super::g16(m, 0x1628);
            m.cpu.sub(cx as u32, h as u32, 0, 16);
            if cx == h {
                break;
            }
        }
    }
    if !found {
        super::call_near(m, 10, 0x047C, &[])?;
        if m.cpu.getf(CF) {
            return ret(m, Ret::Near(0));
        }
        super::call_near(m, 10, 0x04B8, &[])?;
    }
    let es = m.cpu.sreg[ES];
    super::s16(m, 0x1628, es);
    let b = bx(m);
    m.cpu.set_ax(b);
    m.cpu.set_dx(es);
    ret(m, Ret::Near(0))
}

fn set_reg(m: &mut Machine, r: usize, v: u16) {
    m.cpu.set16(r, v);
}

/// seg10:0706  ES:DI = a file record, BX = the slot of one of its
/// functions (TextRec OpenFunc 10h / InOutFunc 14h / ...): called far
/// with F; a nonzero result goes to InOutRes. ES:DI preserved
fn file_func_call(m: &mut Machine) -> Result<(), String> {
    use crate::cpu::EDI;
    let (es, di0, b0) = (m.cpu.sreg[ES], m.cpu.get16(EDI), bx(m));
    let b = seg_base(m, ES);
    let a = di0.wrapping_add(b0);
    let off = Bus::rd16(&mut m.hw, b + a as u32);
    let sel = Bus::rd16(&mut m.hw, b + a.wrapping_add(2) as u32);
    m.cpu.push16(&mut m.hw, es);
    m.cpu.push16(&mut m.hw, di0);
    m.cpu.push16(&mut m.hw, es);
    m.cpu.push16(&mut m.hw, di0);
    super::call_far(m, sel, off)?;
    let ax = m.cpu.ax();
    m.cpu.logic(ax as u32, 16);
    if ax != 0 {
        super::s16(m, 0x1640, ax);
    }
    let d = m.cpu.pop16(&mut m.hw);
    set_reg(m, EDI, d);
    let e = m.cpu.pop16(&mut m.hw);
    load(m, ES, e)?;
    ret(m, Ret::Near(0))
}

/// seg10:02E3 (near, from Halt)  the ExitProc chain: while ExitProc
/// (1634h) is set, clear it and InOutRes and run it (AX = 2E3h, ES:BX =
/// the procedure; the original "returns" into it with cs:02E3 pushed, so
/// each one comes back to this loop)
fn exit_procs(m: &mut Machine) -> Result<(), String> {
    use super::{g16, s16};
    loop {
        let (off, sel) = (g16(m, 0x1634), g16(m, 0x1636));
        load(m, ES, sel)?;
        set_bx(m, off);
        m.cpu.set_ax(sel);
        m.cpu.logic((sel | off) as u32, 16);
        if sel | off == 0 {
            break;
        }
        s16(m, 0x1634, 0);
        s16(m, 0x1636, 0);
        s16(m, 0x1640, 0);
        m.cpu.set_ax(0x2E3);
        super::call_far(m, sel, off)?;
    }
    ret(m, Ret::Near(0))
}

/// seg10:0271 (far)  Halt(AX = exit code): ExitCode 1638h, ErrorAddr
/// 163Ah/163Ch := nil, DS = DGROUP, interrupts on; the ExitProc chain
/// (02E3) when PrefixSeg 163Eh is set; "Runtime error nnn at ssss:oooo."
/// (0301 digits, INT 21h/09h at DS:1654) if an ExitProc left an
/// ErrorAddr; then INT 21h/4Ch with the exit code
fn halt(m: &mut Machine) -> Result<(), String> {
    use super::{g16, s16};
    use crate::cpu::{ECX, EDX, IF};
    let dg = m.hle.seg_sels[10];
    let code = m.cpu.ax();
    set_reg(m, ECX, 0);
    set_bx(m, 0);
    set_reg(m, EDX, dg);
    load(m, crate::cpu::DS, dg)?;
    m.cpu.flags |= IF;
    s16(m, 0x1638, code);
    m.cpu.set_ax(0);
    m.cpu.logic(0, 16);
    s16(m, 0x163A, 0);
    s16(m, 0x163C, 0);
    if g16(m, 0x163E) != 0 {
        super::call_near(m, 10, 0x02E3, &[])?;
    }
    if g16(m, 0x163A) | g16(m, 0x163C) != 0 {
        let digits = |m: &mut Machine, cx: u16, ax: u16, bx: u16| -> Result<(), String> {
            set_reg(m, ECX, cx);
            m.cpu.set_ax(ax);
            set_bx(m, bx);
            super::call_near(m, 10, 0x0301, &[])
        };
        let c = g16(m, 0x1638) & 0xFF;
        digits(m, 0x0A, c, 0x1665)?;
        let s = g16(m, 0x163C);
        digits(m, 0x10, s, 0x166D)?;
        let o = g16(m, 0x163A);
        digits(m, 0x10, o, 0x1672)?;
        m.cpu.set_ax(0x0900 | (m.cpu.ax() & 0xFF));
        set_reg(m, EDX, 0x1654);
        super::soft_int(m, 0x21)?;
    }
    let c = g16(m, 0x1638) & 0xFF;
    m.cpu.set_ax(0x4C00 | c);
    super::soft_int(m, 0x21)?;
    Err("Halt: INT 21h/4Ch returned".into())
}

/// seg10:01A2  the protected-mode INT 21h handler: interrupts on, the
/// previous handler (far pointer at seg10:0002, called as an interrupt),
/// then back with DOS's flags (`retf 2`). A Ctrl-Break seen meanwhile
/// (byte seg10:0006, set by the INT 23h handler 01C8) is cleared and ends
/// the program: Halt(255) (0271).
fn int21_hook(m: &mut Machine) -> Result<(), String> {
    m.cpu.flags |= crate::cpu::IF;
    let base = m.hle.seg_bases[9];
    let off = Bus::rd16(&mut m.hw, base + 2);
    let sel = Bus::rd16(&mut m.hw, base + 4);
    let fl = m.cpu.flags as u16;
    m.cpu.push16(&mut m.hw, fl);
    super::call_far(m, sel, off)?;
    let fl = m.cpu.flags as u16;
    m.cpu.push16(&mut m.hw, fl);
    if Bus::rd8(&mut m.hw, base + 6) == 0 {
        m.cpu.pop16(&mut m.hw);
        return ret(m, Ret::Far(2));
    }
    let alias = m.cpu.sreg[crate::cpu::CS].wrapping_add(8);
    load(m, crate::cpu::DS, alias)?;
    Bus::wr8(&mut m.hw, base + 6, 0);
    m.cpu.set_ax(0xFF);
    ret(m, Ret::Join(0x0271))
}

/// seg10:1054  Open function of a DOS text file (OpenFunc of Assign):
/// fmInput opens read-only (3D00h), fmOutput creates (3C02h), fmInOut
/// (Append) opens read/write (3D02h); an empty name is standard input or
/// output (handle 0 / 1). Input reads through 0717h with no flush; output
/// to a character device writes and flushes through 076Ch, to a file
/// through 0747h with no flush (Append first seeks to the end, 10E1h, and
/// the mode becomes fmOutput). CloseFunc is 078Ch. AX = 0 or the DOS error.
fn dos_text_open(m: &mut Machine) -> Result<(), String> {
    let sp = m.cpu.sp();
    let e = Entry::new(m);
    let f = e.ptr(m, 0);
    let ds0 = m.cpu.sreg[crate::cpu::DS];
    let s10 = m.hle.seg_sels[9];
    set_bx(m, sp);
    load(m, crate::cpu::DS, f.sel)?;
    m.cpu.set_di(f.off);
    let fb = m.hw.sel_base(f.sel);
    let at = |o: u16| fb + f.off.wrapping_add(o) as u32;
    let mode = Bus::rd16(&mut m.hw, at(2));
    let mut handle = 0u16;
    let mut ax = 0x3D00u16;
    if mode != 0xD7B1 {
        ax = 0x3D02;
        handle = 1;
        if mode != 0xD7B3 {
            ax = 0x3C02;
        }
    }
    Bus::wr16(&mut m.hw, at(0), handle);
    m.cpu.set_cx(0);
    m.cpu.set_ax(ax);
    if Bus::rd8(&mut m.hw, at(0x30)) != 0 {
        m.cpu.set_dx(f.off.wrapping_add(0x30));
        super::soft_int(m, 0x21)?;
        if m.cpu.flags & crate::cpu::CF != 0 {
            load(m, crate::cpu::DS, ds0)?;
            return ret(m, Ret::Far(4));
        }
        let h = m.cpu.ax();
        Bus::wr16(&mut m.hw, at(0), h);
    }
    let (mut ax, mut cx, mut bx) = (0x0717u16, 0u16, 0u16);
    if mode != 0xD7B1 {
        let h = Bus::rd16(&mut m.hw, at(0));
        set_bx(m, h);
        m.cpu.set_ax(0x4400);
        super::soft_int(m, 0x21)?;
        let device = m.cpu.dl() & 0x80 != 0;
        ax = 0x076C;
        cx = ax;
        bx = s10;
        if !device {
            if mode == 0xD7B3 {
                m.cpu.set_di(f.off);
                super::call_near(m, 10, 0x10E1, &[])?;
            }
            ax = 0x0747;
            cx = 0;
            bx = 0;
        }
        Bus::wr16(&mut m.hw, at(2), 0xD7B2);
    }
    for (o, v) in [(0x14, ax), (0x16, s10), (0x18, cx), (0x1A, bx), (0x1C, 0x078C), (0x1E, s10)] {
        Bus::wr16(&mut m.hw, at(o), v);
    }
    m.cpu.set_ax(0);
    m.cpu.set_cx(cx);
    set_bx(m, bx);
    m.cpu.set_dx(s10);
    m.cpu.set_di(f.off);
    load(m, crate::cpu::DS, ds0)?;
    ret(m, Ret::Far(4))
}
