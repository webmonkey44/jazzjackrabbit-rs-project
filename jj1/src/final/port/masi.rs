//! The MASI sound drivers (MDRV*.MUS), ported towards a native player.
//! Their code is loaded at run time; hooks use the pseudo segments
//! SEG_MLPR / SEG_SB and are installed when seg9:32BD binds the drivers.
//! Driver routines address their data through DS (the driver's own
//! selector, = cs:[4Ch]), so the helpers here are DS-relative.

use super::{ret, Hook, Out, Ret, SEG_SB};
use crate::cpu::{Bus, CS, DS, EAX, EBP, EBX, ECX, EDI, EDX, ES, ESI, IF};
use crate::machine::Machine;

pub fn register(v: &mut Vec<Hook>) {
    v.push(Hook { seg: SEG_SB, off: 0x0BF6, name: "sb_music_volume", ret: Ret::Near(0), out: Out::All, f: sb_music_volume });
    v.push(Hook { seg: SEG_SB, off: 0x0C17, name: "sb_sfx_volume", ret: Ret::Near(0), out: Out::All, f: sb_sfx_volume });
    v.push(Hook { seg: SEG_SB, off: 0x058A, name: "sb_set_tempo", ret: Ret::Near(0), out: Out::All, f: sb_set_tempo });
    v.push(Hook { seg: SEG_SB, off: 0x0C38, name: "sb_silence_class", ret: Ret::Near(0), out: Out::All, f: sb_silence_class });
    v.push(Hook { seg: SEG_SB, off: 0x0413, name: "sb_music_start", ret: Ret::Near(0), out: Out::All, f: sb_music_start });
    v.push(Hook { seg: SEG_SB, off: 0x042B, name: "sb_music_stop", ret: Ret::Near(0), out: Out::All, f: sb_music_stop });
    v.push(Hook { seg: SEG_SB, off: 0x043B, name: "sb_music_pause", ret: Ret::Near(0), out: Out::All, f: sb_music_pause });
    v.push(Hook { seg: SEG_SB, off: 0x044D, name: "sb_music_resume", ret: Ret::Near(0), out: Out::All, f: sb_music_resume });
    v.push(Hook { seg: SEG_SB, off: 0x045E, name: "sb_stop_all", ret: Ret::Near(0), out: Out::All, f: sb_stop_all });
    v.push(Hook { seg: SEG_SB, off: 0x0A9D, name: "sb_voice_start", ret: Ret::Near(0), out: Out::All, f: sb_voice_start });
    v.push(Hook { seg: SEG_SB, off: 0x0AED, name: "sb_voice_stop", ret: Ret::Near(0), out: Out::All, f: sb_voice_stop });
    v.push(Hook { seg: SEG_SB, off: 0x0B06, name: "sb_voice_volume", ret: Ret::Near(0), out: Out::All, f: sb_voice_volume });
    v.push(Hook { seg: SEG_SB, off: 0x0B17, name: "sb_voice_pan", ret: Ret::Near(0), out: Out::All, f: sb_voice_pan });
    v.push(Hook { seg: SEG_SB, off: 0x0B23, name: "sb_sample_sign", ret: Ret::Near(0), out: Out::All, f: sb_sample_sign });
    v.push(Hook { seg: SEG_SB, off: 0x0BA1, name: "sb_voice_playing", ret: Ret::Near(0), out: Out::All, f: sb_voice_playing });
    v.push(Hook { seg: SEG_SB, off: 0x0BAF, name: "sb_voice_freq", ret: Ret::Near(0), out: Out::All, f: sb_voice_freq });
    v.push(Hook { seg: SEG_SB, off: 0x0476, name: "sb_set_voices", ret: Ret::Near(0), out: Out::All, f: sb_set_voices });
    v.push(Hook { seg: SEG_SB, off: 0x20A2, name: "sb_build_volume_table", ret: Ret::Near(0), out: Out::All, f: sb_build_volume_table });
    v.push(Hook { seg: SEG_SB, off: 0x20CD, name: "sb_build_clip_table", ret: Ret::Near(0), out: Out::All, f: sb_build_clip_table });
    v.push(Hook { seg: SEG_SB, off: 0x0DB3, name: "sb_convert", ret: Ret::Near(0), out: Out::All, f: sb_convert });
    v.push(Hook { seg: SEG_SB, off: 0x0FB0, name: "sb_mix_stereo", ret: Ret::Near(0), out: Out::None, f: sb_mix_stereo });
    v.push(Hook { seg: SEG_SB, off: 0x0D5C, name: "sb_mix_mono", ret: Ret::Near(0), out: Out::None, f: sb_mix_mono });
    v.push(Hook { seg: SEG_SB, off: 0x0C7C, name: "sb_poll", ret: Ret::Near(0), out: Out::None, f: sb_poll });
    v.push(Hook { seg: SEG_SB, off: 0x2236, name: "sb_dma_free", ret: Ret::Near(0), out: Out::All, f: sb_dma_free });
    v.push(Hook { seg: SEG_SB, off: 0x2279, name: "sb_clear_buffers", ret: Ret::Near(0), out: Out::All, f: sb_clear_buffers });
    v.push(Hook { seg: SEG_SB, off: 0x02CB, name: "sb_dispatch", ret: Ret::Far(0), out: Out::All, f: sb_dispatch });
    v.push(Hook { seg: SEG_SB, off: 0x02E4, name: "sb_dispatch_2c", ret: Ret::Far(0), out: Out::All, f: sb_dispatch_2c });
    v.push(Hook { seg: SEG_SB, off: 0x26BC, name: "sb_irq", ret: Ret::Iret, out: Out::None, f: sb_irq });
    v.push(Hook { seg: SEG_SB, off: 0x094A, name: "sb_voice_alloc", ret: Ret::Near(0), out: Out::All, f: sb_voice_alloc });
    v.push(Hook { seg: SEG_SB, off: 0x096F, name: "sb_sample_play", ret: Ret::Near(0), out: Out::All, f: sb_sample_play });
    v.push(Hook { seg: SEG_SB, off: 0x0ADB, name: "sb_sample_play_at", ret: Ret::Near(0), out: Out::All, f: sb_sample_play_at });
}

fn dsb(m: &Machine) -> u32 {
    m.hw.sel_base(m.cpu.sreg[DS])
}
pub fn d8(m: &mut Machine, o: u16) -> u8 {
    let a = dsb(m) + o as u32;
    Bus::rd8(&mut m.hw, a)
}
pub fn d16(m: &mut Machine, o: u16) -> u16 {
    let a = dsb(m) + o as u32;
    Bus::rd16(&mut m.hw, a)
}
pub fn sd8(m: &mut Machine, o: u16, v: u8) {
    let a = dsb(m) + o as u32;
    Bus::wr8(&mut m.hw, a, v)
}
/// `les di, [o]`: returns (selector, offset) and loads ES:DI
fn les_di(m: &mut Machine, o: u16) -> Result<(u16, u16), String> {
    let (off, sel) = (d16(m, o), d16(m, o + 2));
    m.cpu.load_seg(&mut m.hw, ES, sel).map_err(|f| format!("{f:?}"))?;
    m.cpu.set16(EDI, off);
    Ok((sel, off))
}
fn far_wr8(m: &mut Machine, sel: u16, off: u16, v: u8) {
    let a = m.hw.sel_base(sel) + off as u32;
    Bus::wr8(&mut m.hw, a, v)
}

/// SB 0BF6 (fn 1Ah) / 0C17 (fn 1Bh)  music / sound-effect volume AL: kept
/// in the line processor's status block (far [2BAh] +1 / +2) and at
/// 2C8h / 2C9h, and given to every voice of that class (908h + v: 2 =
/// music, 1 = effect; volume 928h + v), interrupts off meanwhile
fn class_volume(m: &mut Machine, slot: u16, keep: u16, class: u8) -> Result<(), String> {
    m.cpu.flags &= !IF;
    let al = m.cpu.al();
    let (sel, off) = les_di(m, 0x2BA)?;
    far_wr8(m, sel, off + slot, al);
    sd8(m, keep, al);
    for v in 0..0x20u16 {
        if d8(m, 0x908 + v) == class {
            sd8(m, 0x928 + v, al);
        }
    }
    m.cpu.set16(EBX, 0x20);
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}
fn sb_music_volume(m: &mut Machine) -> Result<(), String> {
    class_volume(m, 1, 0x2C8, 2)
}
fn sb_sfx_volume(m: &mut Machine) -> Result<(), String> {
    class_volume(m, 2, 0x2C9, 1)
}

pub fn sd16(m: &mut Machine, o: u16, v: u16) {
    let a = dsb(m) + o as u32;
    Bus::wr16(&mut m.hw, a, v)
}
pub fn d32(m: &mut Machine, o: u16) -> u32 {
    let a = dsb(m) + o as u32;
    Bus::rd32(&mut m.hw, a)
}
fn far_rd8(m: &mut Machine, sel: u16, off: u16) -> u8 {
    let a = m.hw.sel_base(sel) + off as u32;
    Bus::rd8(&mut m.hw, a)
}
fn sb_near(m: &mut Machine, off: u16) -> Result<(), String> {
    super::call_near_drv(m, SEG_SB, off)
}

/// SB 058A (fn 06)  tempo AX (BPM): samples per sequencer tick 49Eh =
/// rate [492h] / (2 * BPM / 5), the countdown 4A0h restarts
fn sb_set_tempo(m: &mut Machine) -> Result<(), String> {
    let ax = m.cpu.ax().wrapping_shl(1);
    let (q, r) = (ax / 5, ax % 5);
    if q > 0xFF {
        return Err("sb_set_tempo: divide overflow (original: #DE)".into());
    }
    m.cpu.set_ax((r << 8) | q);
    m.cpu.set8(1, 5); // CL
    if q == 0 {
        return Err("sb_set_tempo: divide by zero (original: #DE)".into());
    }
    m.cpu.r[EBX] = q as u32;
    let rate = d32(m, 0x492);
    let (t, rem) = (rate / q as u32, rate % q as u32);
    m.cpu.r[EAX] = t;
    m.cpu.r[EDX] = rem;
    sd16(m, 0x49E, t as u16);
    sd16(m, 0x4A0, 0);
    ret(m, Ret::Near(0))
}

/// SB 0C38  silence every voice of class AH (8A8h flags and 908h class
/// cleared, voices 0..[2C6h]); for music (2) the 32 line-processor channel
/// records (far [[2BAh]+58h], 24h bytes each) also get byte +8 = FFh
fn sb_silence_class(m: &mut Machine) -> Result<(), String> {
    m.cpu.flags &= !IF;
    m.cpu.r[EBX] = 0;
    let n = d16(m, 0x2C6);
    m.cpu.set16(EDX, n);
    let ah = m.cpu.get8(4);
    if ah == 2 {
        let (sel, off) = les_di(m, 0x2BA)?;
        let a = m.hw.sel_base(sel) + off as u32 + 0x58;
        let (co, cs) = (Bus::rd16(&mut m.hw, a), Bus::rd16(&mut m.hw, a + 2));
        m.cpu.load_seg(&mut m.hw, ES, cs).map_err(|f| format!("{f:?}"))?;
        let mut di = co;
        for _ in 0..0x20 {
            far_wr8(m, cs, di.wrapping_add(8), 0xFF);
            di = di.wrapping_add(0x24);
        }
        m.cpu.set16(EDI, di);
        m.cpu.set16(ECX, 0);
    }
    let mut bx = 0u16;
    loop {
        if d8(m, bx.wrapping_add(0x908)) == ah {
            sd8(m, bx.wrapping_add(0x8A8), 0);
            sd8(m, bx.wrapping_add(0x908), 0);
        }
        bx = bx.wrapping_add(1);
        if bx == n {
            break;
        }
    }
    m.cpu.set16(EBX, bx);
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

/// the line processor's status block (far [2BAh]): +0 state (0 playing,
/// 1 stopped, 2 paused), +2Bh the module's tempo
fn status(m: &mut Machine) -> Result<(u16, u16), String> {
    les_di(m, 0x2BA)
}

/// SB 0413 (fn 07)  start the music at tempo 125
fn sb_music_start(m: &mut Machine) -> Result<(), String> {
    m.cpu.flags &= !IF;
    let (sel, off) = status(m)?;
    far_wr8(m, sel, off + 0x2B, 0x7D);
    let t = far_rd8(m, sel, off + 0x2B) as u16;
    m.cpu.set_ax(t);
    sb_near(m, 0x058A)?;
    far_wr8(m, sel, off, 0);
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

/// SB 042B (fn 08)  stop the music and silence its voices
fn sb_music_stop(m: &mut Machine) -> Result<(), String> {
    m.cpu.flags &= !IF;
    let (sel, off) = status(m)?;
    far_wr8(m, sel, off, 1);
    m.cpu.set8(4, 2);
    sb_near(m, 0x0C38)?;
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

/// SB 043B (fn 09)  pause the music; AX != 0 also silences its voices
fn sb_music_pause(m: &mut Machine) -> Result<(), String> {
    let (sel, off) = status(m)?;
    far_wr8(m, sel, off, 2);
    if m.cpu.ax() != 0 {
        m.cpu.set8(4, 2);
        sb_near(m, 0x0C38)?;
    }
    ret(m, Ret::Near(0))
}

/// SB 044D (fn 0Ah)  resume the music at the module's tempo
fn sb_music_resume(m: &mut Machine) -> Result<(), String> {
    let (sel, off) = status(m)?;
    let t = far_rd8(m, sel, off + 0x2B) as u16;
    m.cpu.set_ax(t);
    sb_near(m, 0x058A)?;
    far_wr8(m, sel, off, 0);
    ret(m, Ret::Near(0))
}

/// SB 045E (fn 1Ch)  stop everything: music state stopped, music and
/// effect voices silenced, then 2279h
fn sb_stop_all(m: &mut Machine) -> Result<(), String> {
    m.cpu.flags &= !IF;
    let (sel, off) = status(m)?;
    far_wr8(m, sel, off, 1);
    m.cpu.set8(4, 2);
    sb_near(m, 0x0C38)?;
    m.cpu.set8(4, 1);
    sb_near(m, 0x0C38)?;
    sb_near(m, 0x2279)?;
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

pub fn sd32(m: &mut Machine, o: u16, v: u32) {
    let a = dsb(m) + o as u32;
    Bus::wr32(&mut m.hw, a, v)
}

// Voice tables (32 voices, index v): 5E8h+4v the sample's start (low word
// offset, high word page), 5A8h+2v its page, 668h+4v the play position,
// 828h+4v the step (16.16: 82Ah integer, 828h fraction), 7E8h+2v the
// fraction accumulator, 8A8h+v flags (bit 0 playing), 8C8h+v panning,
// 8E8h+v volume, 908h+v class (1 effect, 2 music).

/// SB 0A9D (fn 0Dh)  start voice AL at offset ECX into its sample
fn sb_voice_start(m: &mut Machine) -> Result<(), String> {
    let v = m.cpu.al();
    if v != 0xFF {
        let v = v as u16;
        m.cpu.r[EBP] = v as u32;
        let s = d32(m, 0x5E8 + 4 * v);
        m.cpu.r[EAX] = s;
        let pos = (s & 0xFFFF).wrapping_add(m.cpu.r[ECX]);
        m.cpu.r[EBX] = pos;
        sd32(m, 0x668 + 4 * v, pos);
        m.cpu.r[EDX] = s >> 16;
        sd16(m, 0x5A8 + 2 * v, (s >> 16) as u16);
        let f = d8(m, 0x8A8 + v) | 1;
        sd8(m, 0x8A8 + v, f);
    }
    ret(m, Ret::Near(0))
}

/// SB 0AED (fn 0Fh)  stop voice AL (class, playing bit, volume cleared)
fn sb_voice_stop(m: &mut Machine) -> Result<(), String> {
    let v = m.cpu.al();
    if v != 0xFF {
        let v = v as u16;
        m.cpu.set16(EBX, v);
        m.cpu.flags &= !IF;
        sd8(m, 0x908 + v, 0);
        let f = d8(m, 0x8A8 + v) & 0xFE;
        sd8(m, 0x8A8 + v, f);
        sd8(m, 0x8E8 + v, 0);
        m.cpu.flags |= IF;
    }
    ret(m, Ret::Near(0))
}

/// SB 0B06 (fn 10h)  voice AL's volume = CL (FFh: neither given)
fn sb_voice_volume(m: &mut Machine) -> Result<(), String> {
    let (v, c) = (m.cpu.al(), m.cpu.cl());
    if c != 0xFF && v != 0xFF {
        m.cpu.set16(EBX, v as u16);
        sd8(m, 0x8E8 + v as u16, c);
    }
    ret(m, Ret::Near(0))
}

/// SB 0B17 (fn 11h)  voice AL's panning = CL
fn sb_voice_pan(m: &mut Machine) -> Result<(), String> {
    let v = m.cpu.al();
    if v != 0xFF {
        m.cpu.set16(EBX, v as u16);
        let c = m.cpu.cl();
        sd8(m, 0x8C8 + v as u16, c);
    }
    ret(m, Ret::Near(0))
}

/// SB 0B23 (fn 12h)  make sample ECX (far record) signed, once: the
/// record's flag bit 3 marks it done; its [+36h] bytes at EAX (far, the
/// selector stepping by cs:[27Ch] when the offset wraps) get bit 7 flipped
fn sb_sample_sign(m: &mut Machine) -> Result<(), String> {
    let ecx = m.cpu.r[ECX];
    m.cpu.r[EBX] = ecx;
    let (rsel, roff) = ((ecx >> 16) as u16, ecx as u16);
    m.cpu.r[ECX] = ecx >> 16;
    m.cpu.load_seg(&mut m.hw, ES, rsel).map_err(|f| format!("{f:?}"))?;
    let rb = m.hw.sel_base(rsel);
    let flags = Bus::rd8(&mut m.hw, rb + roff as u32);
    if flags & 8 == 0 {
        let mut n = Bus::rd32(&mut m.hw, rb + roff.wrapping_add(0x36) as u32);
        if n == 0 {
            return Err("sb_sample_sign: empty sample (original: 4G-byte loop)".into());
        }
        Bus::wr8(&mut m.hw, rb + roff as u32, flags | 8);
        let eax = m.cpu.r[EAX];
        let mut si = eax as u16;
        let mut sel = (eax >> 16) as u16;
        let step = {
            let cb = m.hw.sel_base(m.cpu.sreg[CS]);
            Bus::rd16(&mut m.hw, cb + 0x27C)
        };
        m.cpu.load_seg(&mut m.hw, ES, sel).map_err(|f| format!("{f:?}"))?;
        loop {
            let a = m.hw.sel_base(sel) + si as u32;
            let b = Bus::rd8(&mut m.hw, a) ^ 0x80;
            Bus::wr8(&mut m.hw, a, b);
            let (nsi, carry) = si.overflowing_add(1);
            si = nsi;
            if carry {
                sel = sel.wrapping_add(step);
                m.cpu.load_seg(&mut m.hw, ES, sel).map_err(|f| format!("{f:?}"))?;
            }
            n -= 1;
            if n == 0 {
                break;
            }
        }
        m.cpu.r[EAX] = sel as u32;
        m.cpu.set16(ESI, si);
        m.cpu.r[ECX] = 0;
    }
    ret(m, Ret::Near(0))
}

/// SB 0BA1 (fn 13h)  AL = voice AL playing (bit 0 of its flags)
fn sb_voice_playing(m: &mut Machine) -> Result<(), String> {
    let v = m.cpu.al();
    if v != 0xFF {
        m.cpu.set16(EBX, v as u16);
        let f = d8(m, 0x8A8 + v as u16) & 1;
        m.cpu.set8(0, f);
    }
    ret(m, Ret::Near(0))
}

/// SB 0BAF (fn 14h)  voice AL plays at ECX Hz: step = ECX / rate [492h]
/// as 16.16, the fraction accumulator restarts
fn sb_voice_freq(m: &mut Machine) -> Result<(), String> {
    let (hz, v) = (m.cpu.r[ECX], m.cpu.al());
    if hz != 0 && v != 0xFF {
        let v = v as u16;
        m.cpu.r[EBX] = v as u32;
        let rate = d32(m, 0x492);
        if rate == 0 {
            return Err("sb_voice_freq: rate 0 (original: #DE)".into());
        }
        let (q, r) = (hz / rate, hz % rate);
        m.cpu.flags &= !IF;
        sd16(m, 0x82A + 4 * v, q as u16);
        let num = ((r as u64 & 0xFFFF) << 16) | 0;
        let hi = r >> 16;
        let n64 = ((hi as u64) << 32) | num;
        let (q2, r2) = (n64 / rate as u64, n64 % rate as u64);
        if q2 > 0xFFFF_FFFF {
            return Err("sb_voice_freq: divide overflow (original: #DE)".into());
        }
        m.cpu.r[EAX] = q2 as u32;
        m.cpu.r[EDX] = r2 as u32;
        m.cpu.r[ECX] = rate;
        sd16(m, 0x828 + 4 * v, q2 as u16);
        sd16(m, 0x7E8 + 2 * v, 0);
        m.cpu.flags |= IF;
    }
    ret(m, Ret::Near(0))
}

/// SB 094A (fn 0Bh)  allocate a voice of class DL: the first with class 0,
/// else CH (the sample's previous voice; FFh: none). BL = the voice.
fn sb_voice_alloc(m: &mut Machine) -> Result<(), String> {
    m.cpu.flags &= !IF;
    m.cpu.set8(1, 0); // CL
    let n = d16(m, 0x2C6);
    m.cpu.set_ax(n);
    let mut bx = 0u16;
    let mut ch = m.cpu.get8(5);
    loop {
        if d8(m, 0x908 + bx) == 0 {
            ch = bx as u8;
            break;
        }
        bx = bx.wrapping_add(1);
        if bx == n {
            break;
        }
    }
    m.cpu.set8(5, ch);
    let bx = (bx & 0xFF00) | ch as u16;
    m.cpu.set16(EBX, bx);
    if ch != 0xFF {
        let dl = m.cpu.dl();
        sd8(m, bx.wrapping_add(0x908), dl);
    }
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

/// SB 096F (fn 0Eh)  play the sample record ECX (far) as class DL: a voice
/// (fn 0Bh, the record's last voice +33h as fallback; none, or a sample
/// without data (+2Dh = -1, length +36h = 0): AL = FFh), its volume +44h,
/// the class volume (2C8h music, 2C9h effects), start +2Dh, end start +
/// length - 1, or looped (record bit 7) loop start +3Ah - 1 and end +3Eh -
/// 1, then the rate +45h (fn 14h), flags 4/8 from +42h bits 0/1, pan +43h
/// (fn 11h) and volume (fn 10h). AL = the voice.
fn sb_sample_play(m: &mut Machine) -> Result<(), String> {
    let (es0, di0) = (m.cpu.sreg[ES], m.cpu.get16(EDI));
    m.cpu.push16(&mut m.hw, es0);
    m.cpu.push16(&mut m.hw, di0);
    let rec = m.cpu.r[ECX];
    m.cpu.r[EDI] = rec;
    m.cpu.r[ECX] = rec >> 16;
    let (rs, ro) = ((rec >> 16) as u16, rec as u16);
    m.cpu.load_seg(&mut m.hw, ES, rs).map_err(|f| format!("{f:?}"))?;
    let rb = m.hw.sel_base(rs);
    let r8 = |m: &mut Machine, o: u16| Bus::rd8(&mut m.hw, rb + ro.wrapping_add(o) as u32);
    let r32 = |m: &mut Machine, o: u16| Bus::rd32(&mut m.hw, rb + ro.wrapping_add(o) as u32);
    let done = |m: &mut Machine, al: u8| -> Result<(), String> {
        m.cpu.set8(0, al);
        m.cpu.flags |= IF;
        let di = m.cpu.pop16(&mut m.hw);
        let es = m.cpu.pop16(&mut m.hw);
        m.cpu.set16(EDI, di);
        m.cpu.load_seg(&mut m.hw, ES, es).map_err(|f| format!("{f:?}"))?;
        ret(m, Ret::Near(0))
    };
    if r32(m, 0x2D) == 0xFFFF_FFFF || r32(m, 0x36) == 0 {
        return done(m, 0xFF);
    }
    let last = r8(m, 0x33);
    m.cpu.set8(5, last); // CH
    sb_near(m, 0x094A)?;
    let v = m.cpu.get8(3); // BL
    Bus::wr8(&mut m.hw, rb + ro.wrapping_add(0x33) as u32, v);
    if v == 0xFF {
        return done(m, 0xFF);
    }
    let v = v as u16;
    m.cpu.r[EBP] = v as u32;
    let mut al = r8(m, 0x44);
    if al == 0xFF {
        al = 0;
    }
    sd8(m, 0x8E8 + v, al);
    let al = if m.cpu.dl() == 2 { d8(m, 0x2C8) } else { d8(m, 0x2C9) };
    sd8(m, 0x928 + v, al);
    let start = r32(m, 0x2D);
    sd32(m, 0x5E8 + 4 * v, start);
    let mut eax = start & 0xFFFF;
    sd32(m, 0x668 + 4 * v, eax);
    m.cpu.r[EDX] = start >> 16;
    sd16(m, 0x5A8 + 2 * v, (start >> 16) as u16);
    let ecx;
    if r8(m, 0) & 0x80 == 0 {
        let f = d8(m, 0x8A8 + v) & 0xFD;
        sd8(m, 0x8A8 + v, f);
        ecx = eax.wrapping_add(r32(m, 0x36)).wrapping_sub(1);
        sd32(m, 0x768 + 4 * v, ecx);
    } else {
        let f = d8(m, 0x8A8 + v) | 2;
        sd8(m, 0x8A8 + v, f);
        let mut c = eax.wrapping_add(r32(m, 0x3A));
        if c != 0 {
            c -= 1;
        }
        ecx = c;
        sd32(m, 0x6E8 + 4 * v, c);
        eax = eax.wrapping_add(r32(m, 0x3E)).wrapping_sub(1);
        sd32(m, 0x768 + 4 * v, eax);
    }
    let _ = ecx;
    m.cpu.r[EAX] = eax;
    let a = r8(m, 0x33);
    m.cpu.set8(0, a);
    m.cpu.r[ECX] = r32(m, 0x45);
    sb_near(m, 0x0BAF)?;
    let fl = r8(m, 0x42);
    let mut f = d8(m, 0x8A8 + v);
    f = if fl & 1 != 0 { f | 4 } else { f & 0xFB };
    f = if fl & 2 != 0 { f | 8 } else { f & 0xF7 };
    sd8(m, 0x8A8 + v, f);
    let a = r8(m, 0x33);
    m.cpu.set8(0, a);
    let c = r8(m, 0x43);
    m.cpu.set8(1, c);
    sb_near(m, 0x0B17)?;
    let a = r8(m, 0x33);
    m.cpu.set8(0, a);
    let c = r8(m, 0x44);
    m.cpu.set8(1, c);
    sb_near(m, 0x0B06)?;
    let a = r8(m, 0x33);
    done(m, a)
}

/// SB 0ADB (fn 0Ch)  play sample ECX (fn 0Eh) starting EAX bytes in (fn
/// 0Dh); AL = the voice
fn sb_sample_play_at(m: &mut Machine) -> Result<(), String> {
    let eax = m.cpu.r[EAX];
    sd32(m, 0xAD7, eax);
    sb_near(m, 0x096F)?;
    let ax = m.cpu.ax();
    m.cpu.push16(&mut m.hw, ax);
    m.cpu.r[ECX] = d32(m, 0xAD7);
    sb_near(m, 0x0A9D)?;
    let ax = m.cpu.pop16(&mut m.hw);
    m.cpu.set_ax(ax);
    ret(m, Ret::Near(0))
}

/// SB 0476 (fn 05h)  AX voices (status +6, 2C6h); the output table for an
/// amplification of CX (20CDh)
fn sb_set_voices(m: &mut Machine) -> Result<(), String> {
    m.cpu.flags &= !IF;
    let (sel, off) = status(m)?;
    let ax = m.cpu.ax();
    let a = m.hw.sel_base(sel) + off as u32 + 6;
    Bus::wr16(&mut m.hw, a, ax);
    sd16(m, 0x2C6, ax);
    let cx = m.cpu.cx();
    m.cpu.set16(EBX, cx);
    sb_near(m, 0x20CD)?;
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

/// SB 20A2  the volume table at [26Eh]:0: for volume 0..1Fh and sample
/// byte -80h..7Fh the word (byte * volume) >> 5
fn sb_build_volume_table(m: &mut Machine) -> Result<(), String> {
    let sel = d16(m, 0x26E);
    let b = m.hw.sel_base(sel);
    let mut di = 0u16;
    let mut last = 0u32;
    for vol in 0..0x20i32 {
        for x in -0x80i32..0x80 {
            let p = (x * vol) >> 5;
            Bus::wr16(&mut m.hw, b + di as u32, p as u16);
            di = di.wrapping_add(2);
            last = p as u32;
        }
    }
    m.cpu.r[EAX] = last;
    m.cpu.r[EDX] = 0;
    m.cpu.r[EBX] = 0x80;
    m.cpu.r[ESI] = 0x20;
    m.cpu.set16(ECX, 0);
    m.cpu.set16(EDI, di);
    m.cpu.flags &= !crate::cpu::DF;
    ret(m, Ret::Near(0))
}

/// SB 20CD  the output table at [26Eh]:[490h], 1000h bytes from a mixed
/// sum to the 8-bit sample: amplification BX gives a ramp of 10000h/BX
/// steps (rising 10000h/steps per step, high byte) centred in the table,
/// zeros below it and FFh above
fn sb_build_clip_table(m: &mut Machine) -> Result<(), String> {
    let bx = m.cpu.get16(EBX) as u32;
    if bx <= 1 {
        return Err("sb_build_clip_table: divide overflow (original: #DE)".into());
    }
    let q = (0x10000 / bx) as u16;
    if q <= 1 {
        return Err("sb_build_clip_table: divide overflow (original: #DE)".into());
    }
    let (si, r2) = ((0x10000 / q as u32) as u16, (0x10000 % q as u32) as u16);
    let sel = d16(m, 0x26E);
    let b = m.hw.sel_base(sel);
    let base = d16(m, 0x490);
    let mut di = base;
    let zeros = 0x1000u16.wrapping_sub(q) >> 1;
    for _ in 0..zeros {
        Bus::wr8(&mut m.hw, b + di as u32, 0);
        di = di.wrapping_add(1);
    }
    let mut ax = 0u16;
    for _ in 0..q {
        Bus::wr8(&mut m.hw, b + di as u32, (ax >> 8) as u8);
        di = di.wrapping_add(1);
        ax = ax.wrapping_add(si);
    }
    let n = base.wrapping_add(0x1000).wrapping_sub(di);
    for _ in 0..n {
        Bus::wr8(&mut m.hw, b + di as u32, 0xFF);
        di = di.wrapping_add(1);
    }
    m.cpu.set_ax((ax & 0xFF00) | 0xFF);
    m.cpu.set16(ECX, 0);
    m.cpu.set16(EDX, r2);
    m.cpu.set16(ESI, si);
    m.cpu.set16(EDI, di);
    m.cpu.flags &= !crate::cpu::DF;
    ret(m, Ret::Near(0))
}

/// SB 0DB3 (the output converter [C74h] for this mode)  BP mixed sums
/// (words at [26Eh]:SI) become bytes at [26Eh]:DI through the output
/// table: byte = [26Eh]:[sum + 4800h] (the table at 4000h, zero in its
/// middle). The original unrolls by 32, entering through a jump table for
/// the remainder.
fn sb_convert(m: &mut Machine) -> Result<(), String> {
    let n = m.cpu.get16(EBP);
    if n == 0 {
        return ret(m, Ret::Near(0));
    }
    let n = m.cpu.r[EBP];
    let ds0 = m.cpu.sreg[DS];
    m.cpu.set16(ECX, ds0);
    let sel = d16(m, 0x26E);
    let b = m.hw.sel_base(sel);
    let (mut si, mut di) = (m.cpu.get16(ESI), m.cpu.get16(EDI));
    let rem = n & 0x1F;
    let mut bx = 0x4800u16;
    let mut al = 0u8;
    // rem units first, then blocks of 32: EBP units in all
    for _ in 0..n {
        bx = Bus::rd16(&mut m.hw, b + si as u32);
        al = Bus::rd8(&mut m.hw, b + bx.wrapping_add(0x4800) as u32);
        Bus::wr8(&mut m.hw, b + di as u32, al);
        di = di.wrapping_add(1);
        si = si.wrapping_add(2);
    }
    let cb = m.hw.sel_base(m.cpu.sreg[CS]);
    let target = Bus::rd16(&mut m.hw, cb + 0x0DE4 + 2 * rem);
    m.cpu.set_ax((target & 0xFF00) | al as u16);
    m.cpu.r[EBX] = bx as u32;
    m.cpu.r[EDX] = rem;
    m.cpu.r[EBP] = 0;
    m.cpu.set16(ESI, si);
    m.cpu.set16(EDI, di);
    m.cpu.load_seg(&mut m.hw, ES, sel).map_err(|f| format!("{f:?}"))?;
    m.cpu.load_seg(&mut m.hw, DS, ds0).map_err(|f| format!("{f:?}"))?;
    ret(m, Ret::Near(0))
}

/// Inner loops of the stereo mixer (the jump table address the original
/// patches into 11FDh selects one)
#[derive(Clone, Copy, PartialEq)]
enum MixLoop {
    /// 12C5h: one channel ([di])
    One,
    /// 14F2h: both channels, the same word
    Both,
    /// 177Eh: left + word, right - word
    Inverted,
    /// 1A0Ah: left and right through their own volume rows
    Panned,
}

/// SB 0FB0 (the stereo mixer [C72h])  mix BP frames of every playing voice
/// into the 16-bit stereo sums at [26Eh]:[48Ah] (cleared first). Per
/// voice: volume (8E8h * 928h) >> 8 & 7Fh; flag 4 -> inverted, flag 8 ->
/// both channels, pan 81h / 7Fh -> left / right only, else panned (one
/// side scaled by the pan). A sample byte b at volume row r (= vol >> 2)
/// adds the word [26Eh]:[2 * (r * 256 + b)].
fn sb_mix_stereo(m: &mut Machine) -> Result<(), String> {
    let n = m.cpu.get16(EBP);
    sd16(m, 0x111A, 0x1200);
    sd16(m, 0xFAE, n);
    sd16(m, 0x11FD, 0x12C5);
    let tsel = d16(m, 0x26E);
    let tb = m.hw.sel_base(tsel);
    let out = d16(m, 0x48A);
    for k in 0..n as u32 {
        Bus::wr32(&mut m.hw, tb + (out as u32).wrapping_add(4 * k) as u32 % 0x10000, 0);
    }
    sd16(m, 0x948, 4);
    let voices = d16(m, 0x2C6);
    let mut v = 0u16;
    loop {
        if d8(m, 0x8A8 + v) & 1 != 0 {
            let f = d8(m, 0x8A8 + v);
            let vol = ((d8(m, 0x8E8 + v) as u16 * d8(m, 0x928 + v) as u16) >> 8) as u8 & 0x7F;
            let pan = d8(m, 0x8C8 + v);
            let (kind, chan) = if f & 4 != 0 {
                sd16(m, 0x11FD, 0x177E);
                (MixLoop::Inverted, 0)
            } else if f & 8 != 0 {
                sd16(m, 0x11FD, 0x14F2);
                (MixLoop::Both, 0)
            } else if pan == 0x81 {
                sd16(m, 0x11FD, 0x12C5);
                (MixLoop::One, 0)
            } else if pan == 0x7F {
                sd16(m, 0x11FD, 0x12C5);
                (MixLoop::One, 2)
            } else {
                sd16(m, 0x11FD, 0x1A0A);
                (MixLoop::Panned, 0)
            };
            if kind == MixLoop::Panned {
                let bh = vol;
                let al = pan.wrapping_add(0x7F);
                let (l, r) = if al < 0x80 {
                    (bh, ((al as u16 * bh as u16) >> 7) as u8)
                } else {
                    let s = ((al.wrapping_neg() as u16 * bh as u16) >> 7) as u8;
                    (s, bh)
                };
                sd8(m, 0x1120, r);
                sd8(m, 0x111C, l);
            } else {
                sd8(m, 0x111C, vol);
            }
            if std::env::var_os("JAZZ_MASI_LOG").is_some() {
                use std::sync::atomic::{AtomicU8, Ordering};
                static SEEN: AtomicU8 = AtomicU8::new(0);
                let bit = 1u8 << (kind as u8 * 2 + (chan / 2) as u8);
                if SEEN.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
                    eprintln!("[masi] mixer variant {} chan {chan} first used", kind as u8);
                }
            }
            mix_voice(m, v, chan, n as u32, kind, tb)?;
        }
        v = v.wrapping_add(1);
        if v == voices {
            break;
        }
    }
    m.cpu.set16(EBP, n);
    ret(m, Ret::Near(0))
}

/// SB 0D5C (the mono mixer [C72h], SB 1.x / 2.x)  mix BP samples of every
/// playing voice into the 16-bit sums at [26Eh]:[48Ah] (cleared first),
/// frame 2 bytes (948h), volume (8E8h * 928h) >> 8 & 7Fh, one channel
fn sb_mix_mono(m: &mut Machine) -> Result<(), String> {
    let n = m.cpu.get16(EBP);
    sd16(m, 0x111A, 0x1200);
    sd16(m, 0xFAE, n);
    sd16(m, 0x11FD, 0x12C5);
    let tsel = d16(m, 0x26E);
    let tb = m.hw.sel_base(tsel);
    let out = d16(m, 0x48A);
    for k in 0..n {
        Bus::wr16(&mut m.hw, tb + out.wrapping_add(2 * k) as u32, 0);
    }
    sd16(m, 0x948, 2);
    let voices = d16(m, 0x2C6);
    let mut v = 0u16;
    loop {
        if d8(m, 0x8A8 + v) & 1 != 0 {
            let vol = ((d8(m, 0x8E8 + v) as u16 * d8(m, 0x928 + v) as u16) >> 8) as u8 & 0x7F;
            sd8(m, 0x111C, vol);
            mix_voice(m, v, 0, n as u32, MixLoop::One, tb)?;
        }
        v = v.wrapping_add(1);
        if v == voices {
            break;
        }
    }
    m.cpu.set16(EBP, n);
    ret(m, Ret::Near(0))
}

/// SB 1124 / 1200 and the inner loops: one voice's frames, in runs that
/// end at the sample's end (then the loop start, or the voice stops); the
/// output moves by the frame size 948h (4 stereo, 2 mono)
fn mix_voice(m: &mut Machine, v: u16, chan: u16, mut left: u32, kind: MixLoop, tb: u32) -> Result<(), String> {
    let q = 4 * v;
    let frame = d16(m, 0x948) as u32;
    let mut edi = ((d16(m, 0x7E8 + 2 * v) as u32) << 16) | d16(m, 0x48A).wrapping_add(chan) as u32;
    loop {
        if left == 0 {
            break;
        }
        let end = d32(m, 0x768 + q);
        let pos = d32(m, 0x668 + q);
        let room = end.wrapping_sub(pos);
        let step = d32(m, 0x828 + q);
        let mut run = if (left.wrapping_mul(step) >> 16) < room {
            left
        } else {
            if step == 0 {
                return Err("sb_mix: zero step (original: #DE)".into());
            }
            let num = room << 16;
            let (a, r) = (num / step, num % step);
            if r != 0 { a + 1 } else { a }
        };
        loop {
            if run == 0 {
                // jecxz: the voice is done for this call
                sd16(m, 0x7E8 + 2 * v, (edi >> 16) as u16);
                return Ok(());
            }
            left = left.wrapping_sub(run);
            let flags = d8(m, 0x8A8 + v);
            let vol = d8(m, 0x111C);
            if flags & 1 == 0 {
                // not playing: the output pointer only moves
                edi = (edi & 0xFFFF_0000) | (edi as u16).wrapping_add((frame * run) as u16) as u32;
                break;
            }
            if vol == 0 {
                // silent: the position moves arithmetically (the fraction's
                // carry into the position is lost, as in the original)
                let frac = d16(m, 0x828 + q) as u32;
                let e = frac.wrapping_mul(run);
                edi = edi.wrapping_add(e << 16);
                let adv = (d16(m, 0x82A + q) as u32).wrapping_mul(run).wrapping_add(e >> 16);
                let p = d32(m, 0x668 + q).wrapping_add(adv);
                sd32(m, 0x668 + q, p);
                edi = (edi & 0xFFFF_0000) | (edi as u16).wrapping_add((frame * run) as u16) as u32;
                break;
            }
            // mix `run` frames
            let edx = ((d16(m, 0x828 + q) as u32) << 16) | frame;
            let ebp = d16(m, 0x82A + q) as u32;
            let row = ((vol as u16 >> 2) as u32) << 8;
            let row_r = ((d8(m, 0x1120) as u16 >> 2) as u32) << 8;
            let page = d16(m, 0x66A + q);
            let ssel = d16(m, 0x4A6 + 2 * page).wrapping_add(d16(m, 0x5A8 + 2 * v));
            let sb = m.hw.sel_base(ssel);
            let mut esi = d32(m, 0x668 + q);
            for _ in 0..run {
                let b = Bus::rd8(&mut m.hw, sb + (esi & 0xFFFF)) as u32;
                let w = Bus::rd16(&mut m.hw, tb + ((row | b) * 2) % 0x10000);
                let di = edi as u16;
                let a0 = tb + di as u32;
                let a2 = tb + di.wrapping_add(2) as u32;
                match kind {
                    MixLoop::One => {
                        let x = Bus::rd16(&mut m.hw, a0).wrapping_add(w);
                        Bus::wr16(&mut m.hw, a0, x);
                    }
                    MixLoop::Both => {
                        let x = Bus::rd16(&mut m.hw, a0).wrapping_add(w);
                        Bus::wr16(&mut m.hw, a0, x);
                        let x = Bus::rd16(&mut m.hw, a2).wrapping_add(w);
                        Bus::wr16(&mut m.hw, a2, x);
                    }
                    MixLoop::Inverted => {
                        let x = Bus::rd16(&mut m.hw, a0).wrapping_add(w);
                        Bus::wr16(&mut m.hw, a0, x);
                        let x = Bus::rd16(&mut m.hw, a2).wrapping_sub(w);
                        Bus::wr16(&mut m.hw, a2, x);
                    }
                    MixLoop::Panned => {
                        let x = Bus::rd16(&mut m.hw, a0).wrapping_add(w);
                        Bus::wr16(&mut m.hw, a0, x);
                        let w2 = Bus::rd16(&mut m.hw, tb + ((row_r | b) * 2) % 0x10000);
                        let x = Bus::rd16(&mut m.hw, a2).wrapping_add(w2);
                        Bus::wr16(&mut m.hw, a2, x);
                    }
                }
                let (ne, c) = edi.overflowing_add(edx);
                edi = ne;
                esi = esi.wrapping_add(ebp).wrapping_add(c as u32);
            }
            sd16(m, 0x11F9, 0);
            sd32(m, 0x668 + q, esi);
            if esi < d32(m, 0x768 + q) {
                break;
            }
            if flags & 2 != 0 {
                let ls = d32(m, 0x6E8 + q);
                sd32(m, 0x668 + q, ls);
                break;
            }
            sd8(m, 0x8A8 + v, flags & 0xFE);
            run = left;
        }
    }
    sd16(m, 0x7E8 + 2 * v, (edi >> 16) as u16);
    Ok(())
}

pub fn lseg(m: &mut Machine, r: usize, v: u16) -> Result<(), String> {
    m.cpu.load_seg(&mut m.hw, r, v).map_err(|f| format!("{f:?}"))
}

/// SB 0C7C (fn 04)  the poll: unless already inside (C77h), fill the free
/// part of the DMA ring. The free sample count [49Bh] (2236h on the SB16;
/// at least 80h, halved for stereo 49Ah = 2) is mixed in pieces that end
/// at the sequencer ticks: when the countdown 4A0h runs out the line
/// processor's tick runs (far [2BEh]; a nonzero result = the music ended:
/// its voices are silenced and no more ticks) and the countdown restarts
/// at 49Eh. Each piece is mixed ([C72h]) into the sum buffer from 48Ch
/// (pointer 48Ah, frames << 22F3h bytes); then the converter ([C74h])
/// writes the sums into the DMA ring at [48Eh] + C78h, in two calls when
/// the ring (496h) wraps; C78h = the new write position.
fn sb_poll(m: &mut Machine) -> Result<(), String> {
    if d8(m, 0xC77) != 0 {
        return ret(m, Ret::Near(0));
    }
    sd8(m, 0xC77, 1);
    let fs0 = m.cpu.sreg[crate::cpu::FS];
    let ds = m.cpu.sreg[DS];
    lseg(m, crate::cpu::FS, ds)?;
    let (sel, off) = status(m)?;
    let st = far_rd8(m, sel, off);
    m.cpu.set8(0, st);
    sd8(m, 0xC76, st);
    m.cpu.flags &= !crate::cpu::DF;
    let f = d16(m, 0x49B);
    sb_near(m, f)?;
    let mut ax = m.cpu.ax();
    if ax >= 0x80 {
        if d8(m, 0x49A) == 2 {
            ax >>= 1;
        }
        sd16(m, 0xC7A, ax);
        let saved = ax;
        let p = d16(m, 0x48C);
        sd16(m, 0x48A, p);
        loop {
            let mut cx = 0xFFFF;
            if d8(m, 0xC76) == 0 {
                cx = d16(m, 0x4A0);
                if cx == 0 {
                    let (o, s) = (d16(m, 0x2BE), d16(m, 0x2C0));
                    if std::env::var_os("JAZZ_MASI_LOG").is_some() {
                        use std::sync::atomic::{AtomicBool, Ordering};
                        static ONCE: AtomicBool = AtomicBool::new(false);
                        if !ONCE.swap(true, Ordering::Relaxed) {
                            let b = m.hw.sel_base(s);
                            let a = b + o as u32;
                            eprintln!("[masi] tick entry {s:04x}:{o:04x} = linear {a:x}, byte {:02x}", Bus::rd8(&mut m.hw, a));
                        }
                    }
                    super::call_far(m, s, o)?;
                    let al = m.cpu.al();
                    sd8(m, 0xC76, al);
                    if al != 0 {
                        m.cpu.set8(4, 2);
                        sb_near(m, 0x0C38)?;
                        cx = 0xFFFF;
                    } else {
                        cx = d16(m, 0x49E);
                        sd16(m, 0x4A0, cx);
                    }
                }
            }
            let left = d16(m, 0xC7A);
            if cx > left {
                cx = left;
            }
            m.cpu.set16(ECX, cx);
            m.cpu.r[EBP] = cx as u32;
            sd16(m, 0xC7A, left.wrapping_sub(cx));
            let t = d16(m, 0x4A0).wrapping_sub(cx);
            sd16(m, 0x4A0, t);
            let f = d16(m, 0xC72);
            sb_near(m, f)?;
            let cl = d8(m, 0x22F3);
            m.cpu.set8(1, cl);
            let bp = m.cpu.get16(EBP).wrapping_shl((cl & 31) as u32);
            let bp = if cl & 31 >= 16 { 0 } else { bp };
            m.cpu.set16(EBP, bp);
            let p = d16(m, 0x48A).wrapping_add(bp);
            sd16(m, 0x48A, p);
            if d16(m, 0xC7A) == 0 {
                break;
            }
        }
        let mut bp = saved;
        if d8(m, 0x49A) == 2 {
            bp = bp.wrapping_shl(1);
        }
        let mut dx = d16(m, 0x496);
        let si = d16(m, 0x48C);
        let c78 = d16(m, 0xC78);
        let mut di = d16(m, 0x48E).wrapping_add(c78);
        m.cpu.set16(ESI, si);
        let f = d16(m, 0xC74);
        if c78.wrapping_add(bp) >= dx {
            dx = dx.wrapping_sub(c78);
            m.cpu.set16(EDX, dx);
            m.cpu.set16(EDI, di);
            m.cpu.set16(EBP, dx);
            sb_near(m, f)?;
            bp = bp.wrapping_sub(dx);
            di = d16(m, 0x48E);
        }
        m.cpu.set16(EDI, di);
        m.cpu.set16(EBP, bp);
        sb_near(m, f)?;
        let di = m.cpu.get16(EDI).wrapping_sub(d16(m, 0x48E));
        m.cpu.set16(EDI, di);
        sd16(m, 0xC78, di);
    }
    sd8(m, 0xC77, 0);
    lseg(m, crate::cpu::FS, fs0)?;
    ret(m, Ret::Near(0))
}

/// SB 2236 (SB16 [49Bh])  free bytes in the DMA ring: the DMA channel's
/// count is read (flip-flop reset first) until two reads agree within 40h;
/// the remaining count (words on a 16-bit channel [264h] >= 4) gives the
/// play position (+2174h), minus the write position C78h, mod 800h
fn sb_dma_free(m: &mut Machine) -> Result<(), String> {
    m.cpu.flags &= !IF;
    let ic = m.cpu.icount;
    let (mut ax, mut cx, mut dx);
    loop {
        dx = d8(m, 0x2170) as u16;
        m.hw.port_out(dx, 0xFF, 8, ic);
        dx = d8(m, 0x216A) as u16;
        let a = m.hw.port_in(dx, 8, ic) as u16 & 0xFF;
        let b = m.hw.port_in(dx, 8, ic) as u16 & 0xFF;
        cx = b << 8 | a;
        let a = m.hw.port_in(dx, 8, ic) as u16 & 0xFF;
        let b = m.hw.port_in(dx, 8, ic) as u16 & 0xFF;
        ax = b << 8 | a;
        cx = cx.wrapping_sub(ax);
        if (cx as i16) <= 0x40 && (cx as i16) >= -0x40 {
            break;
        }
    }
    ax = ax.wrapping_neg();
    if d32(m, 0x264) >= 4 {
        ax = ax.wrapping_shl(1);
    }
    ax = ax.wrapping_add(d16(m, 0x2174));
    let (r, _) = (ax as i16).overflowing_sub(d16(m, 0xC78) as i16);
    let ax = if r >= 0 { r as u16 } else { (r as u16).wrapping_add(0x800) };
    m.cpu.set_ax(ax);
    m.cpu.set16(ECX, cx);
    m.cpu.set16(EDX, dx);
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

/// SB 2279  silence: the DMA ring ([26Eh]:[48Eh], 496h bytes) to 80h,
/// the sum buffer at [48Ch] to 800h words
fn sb_clear_buffers(m: &mut Machine) -> Result<(), String> {
    let sel = d16(m, 0x26E);
    lseg(m, ES, sel)?;
    let b = m.hw.sel_base(sel);
    let n = d16(m, 0x496);
    let mut di = d16(m, 0x48E);
    for _ in 0..n >> 1 {
        Bus::wr16(&mut m.hw, b + di as u32, 0x8080);
        di = di.wrapping_add(2);
    }
    di = d16(m, 0x48C);
    for _ in 0..n {
        Bus::wr16(&mut m.hw, b + di as u32, 0x0800);
        di = di.wrapping_add(2);
    }
    m.cpu.set_ax(0x0800);
    m.cpu.set16(EDI, di);
    let hi = d32(m, 0x496) & 0xFFFF_0000;
    m.cpu.r[ECX] = hi;
    ret(m, Ret::Near(0))
}

/// the driver's data selector, cs:[4Ch] (CS = the driver at its entries)
pub fn drv_data(m: &mut Machine) -> u16 {
    let a = m.hw.sel_base(m.cpu.sreg[CS]) + 0x4C;
    Bus::rd16(&mut m.hw, a)
}

/// SB 02CB (far entry, header +28h)  the function dispatch: BX = function,
/// DS = ES = the driver's data; DS, ES and EBP are preserved
fn sb_dispatch(m: &mut Machine) -> Result<(), String> {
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
    let bx = m.cpu.get16(EBX).wrapping_shl(1);
    m.cpu.set16(EBX, bx);
    let f = d16(m, 0x27E_u16.wrapping_add(bx));
    sb_near(m, f)?;
    let v = m.cpu.pop32(&mut m.hw);
    m.cpu.r[EBP] = v;
    let es = m.cpu.pop16(&mut m.hw);
    lseg(m, ES, es)?;
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)?;
    ret(m, Ret::Far(0))
}

/// SB 02E4 (far entry, header +2Ch)  the dispatch the line processor uses
/// (voice calls): only DS switched and preserved
fn sb_dispatch_2c(m: &mut Machine) -> Result<(), String> {
    let ds0 = m.cpu.sreg[DS];
    m.cpu.push16(&mut m.hw, ds0);
    let d = drv_data(m);
    m.cpu.push16(&mut m.hw, d);
    m.cpu.pop16(&mut m.hw);
    lseg(m, DS, d)?;
    let bx = m.cpu.get16(EBX).wrapping_shl(1);
    m.cpu.set16(EBX, bx);
    let f = d16(m, 0x27E_u16.wrapping_add(bx));
    sb_near(m, f)?;
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)?;
    ret(m, Ret::Far(0))
}

/// SB 26BC  the card's interrupt: acknowledge the DSP (read port 26B8h),
/// the card-specific step [22EFh] (a bare ret on the SB16), advance the
/// play position 26BAh by 4A2h mod 800h, EOI to the PIC(s)
fn sb_irq(m: &mut Machine) -> Result<(), String> {
    let (eax, edx, ds0) = (m.cpu.r[EAX], m.cpu.r[EDX], m.cpu.sreg[DS]);
    m.cpu.push32(&mut m.hw, eax);
    m.cpu.push32(&mut m.hw, edx);
    m.cpu.push16(&mut m.hw, ds0);
    let d = drv_data(m);
    m.cpu.set_ax(d);
    lseg(m, DS, d)?;
    let dx = d16(m, 0x26B8);
    m.cpu.set16(EDX, dx);
    let ic = m.cpu.icount;
    let al = m.hw.port_in(dx, 8, ic) as u8;
    m.cpu.set8(0, al);
    let f = d16(m, 0x22EF);
    sb_near(m, f)?;
    let p = d16(m, 0x26BA).wrapping_add(d16(m, 0x4A2)) & 0x7FF;
    sd16(m, 0x26BA, p);
    let ic = m.cpu.icount;
    m.hw.port_out(0x20, 0x20, 8, ic);
    if d32(m, 0x254) > 7 {
        m.hw.port_out(0xA0, 0x20, 8, ic);
    }
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)?;
    m.cpu.r[EDX] = m.cpu.pop32(&mut m.hw);
    m.cpu.r[EAX] = m.cpu.pop32(&mut m.hw);
    ret(m, Ret::Iret)
}
