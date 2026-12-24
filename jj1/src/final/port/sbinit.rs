//! The SB driver's (MDRV004D) card set-up: detection (DSP reset, version,
//! the mixer's IRQ / DMA registers), the play buffers, the sample rate,
//! the DMA channel and the DSP's auto-init output; shutdown. Port I/O goes
//! straight to the emulated card; the busy-waits poll its status ports.
//!
//! Data (DS = the driver): 248h flags (2 stereo, 20h no detection, 40h
//! position from the DMA count), 250h DSP base + 0Ch, 254h IRQ, 264h DMA
//! channel, 268h rate, 26Ch buffer paragraph, 278h ticks per second,
//! 27Ch __AHINCR, 2C2h the old IRQ vector, 2CAh running, 492h output rate,
//! 496h DMA ring bytes, 49Ah 2 = stereo, 4A2h samples per interrupt,
//! 4A6h 16 selectors of the buffer, 2169h..2173h the DMA channel's ports
//! (from table 2111h), 2174h ring size, 2178h page, 2179h address,
//! 22E9h output mode (0 SB, 1 SB Pro, 2 SB16), 22EBh, 22EDh DSP version,
//! 22EFh per-interrupt step, 22F1h block length, 22F4h SB Pro mixer.

use super::masi::{d16, d32, d8, lseg, sd16, sd32, sd8};
use super::{ret, Hook, Out, Ret, SEG_SB};
use crate::cpu::{Bus, CF, CS, DS, EAX, EBX, ECX, EDI, EDX, ES, ESI, IF};
use crate::machine::Machine;

type R = Result<(), String>;

pub fn register(v: &mut Vec<Hook>) {
    let mut h = |off: u16, name: &'static str, f: fn(&mut Machine) -> R| {
        v.push(Hook { seg: SEG_SB, off, name, ret: Ret::Near(0), out: Out::All, f });
    };
    h(0x22F5, "sb_dsp_write", sb_dsp_write);
    h(0x2309, "sb_dsp_read", sb_dsp_read);
    h(0x232A, "sb_mixer_write", sb_mixer_write);
    h(0x2342, "sb_mixer_read", sb_mixer_read);
    h(0x2358, "sb_dsp_reset", sb_dsp_reset);
    h(0x238E, "sb_detect", sb_detect);
    h(0x248F, "sb_probe_mixer", sb_probe_mixer);
    h(0x24B2, "sb_dsp_version", sb_dsp_version);
    h(0x24CF, "sb_pick_mode", sb_pick_mode);
    h(0x2506, "sb_speaker_on", sb_speaker_on);
    h(0x250C, "sb_speaker_off", sb_speaker_off);
    h(0x2512, "sb_mixer_stereo", sb_mixer_stereo);
    h(0x252B, "sb_zero_ecx", sb_zero_ecx);
    h(0x252F, "sb_set_rate", sb_set_rate);
    h(0x25C2, "sb_start_dsp", sb_start_dsp);
    h(0x263C, "sb_irq_restart", sb_irq_restart);
    h(0x2661, "sb_dsp_91", sb_dsp_91);
    h(0x2668, "sb_start", sb_start);
    h(0x26A5, "sb_stop", sb_stop);
    h(0x0533, "sb_rate_setup", sb_rate_setup);
    h(0x057D, "sb_irq_free", sb_irq_free);
    h(0x217B, "sb_dma_regs", sb_dma_regs);
    h(0x21C3, "sb_dma_program", sb_dma_program);
    h(0x221F, "sb_dma_stop", sb_dma_stop);
    h(0x229D, "sb_buffer_layout", sb_buffer_layout);
    h(0x04C6, "sb_setup", sb_setup);
    h(0x052C, "sb_halt", sb_halt);
    h(0x02F4, "sb_set_irq_vector", sb_set_irq_vector);
    h(0x0335, "sb_init", sb_init);
    h(0x03F4, "sb_shutdown", sb_shutdown);
}

fn inb(m: &mut Machine, port: u16) -> u8 {
    let ic = m.cpu.icount;
    m.hw.port_in(port, 8, ic) as u8
}
fn outb(m: &mut Machine, port: u16, v: u8) {
    let ic = m.cpu.icount;
    m.hw.port_out(port, v as u32, 8, ic)
}
fn near(m: &mut Machine, off: u16) -> R {
    super::call_near_drv(m, SEG_SB, off)
}
/// `mov edx, [250h]`: EDX's high word comes from the variable too
fn edx_250(m: &mut Machine) -> u32 {
    d32(m, 0x250)
}
fn keep_dx_hi(m: &mut Machine) {
    let hi = edx_250(m) & 0xFFFF_0000;
    m.cpu.r[EDX] = hi | (m.cpu.r[EDX] & 0xFFFF);
}
fn dsp(m: &mut Machine, al: u8) -> R {
    m.cpu.set8(0, al);
    near(m, 0x22F5)
}
fn cf(m: &Machine) -> bool {
    m.cpu.getf(CF)
}

/// 22F5  DSP write AL (after the write buffer frees: port +0Ch bit 7)
fn sb_dsp_write(m: &mut Machine) -> R {
    let port = edx_250(m) as u16;
    let mut n = 0u32;
    while inb(m, port) & 0x80 != 0 {
        n += 1;
        if n > 1 << 24 {
            return Err("sb_dsp_write: DSP never ready (original hangs)".into());
        }
    }
    let al = m.cpu.al();
    outb(m, port, al);
    keep_dx_hi(m);
    ret(m, Ret::Near(0))
}

/// 2309  DSP read -> AL, CF set when no byte came (FFFFh polls of +0Eh)
fn sb_dsp_read(m: &mut Machine) -> R {
    let base = edx_250(m) as u16;
    let st = (base & 0xFF00) | ((base as u8).wrapping_add(2) as u16);
    let mut got = None;
    let mut al = m.cpu.al();
    for _ in 0..0xFFFF {
        al = inb(m, st);
        if al & 0x80 != 0 {
            let rd = (st & 0xFF00) | ((st as u8).wrapping_sub(4) as u16);
            got = Some(inb(m, rd));
            break;
        }
    }
    match got {
        Some(v) => {
            m.cpu.set8(0, v);
            m.cpu.setf(CF, false);
        }
        None => {
            m.cpu.set8(0, al);
            m.cpu.setf(CF, true);
        }
    }
    keep_dx_hi(m);
    ret(m, Ret::Near(0))
}

/// 232A  mixer register AH = AL (index port base + 4, data + 5)
fn sb_mixer_write(m: &mut Machine) -> R {
    let base = edx_250(m) as u16;
    let ix = (base & 0xFF00) | ((base as u8).wrapping_sub(8) as u16);
    let (reg, val) = (m.cpu.ah(), m.cpu.al());
    outb(m, ix, reg);
    outb(m, ix.wrapping_add(1), val);
    keep_dx_hi(m);
    ret(m, Ret::Near(0))
}

/// 2342  mixer register AH -> AL
fn sb_mixer_read(m: &mut Machine) -> R {
    let base = edx_250(m) as u16;
    let ix = (base & 0xFF00) | ((base as u8).wrapping_sub(8) as u16);
    let reg = m.cpu.ah();
    outb(m, ix, reg);
    let v = inb(m, ix.wrapping_add(1));
    m.cpu.set8(0, v);
    keep_dx_hi(m);
    ret(m, Ret::Near(0))
}

/// 2358  DSP reset (port base + 6: 1, eight reads' delay, 0), then wait
/// for AAh at +0Ah (FA00h tries); CF = not found. 250h = base + 0Ch.
fn sb_dsp_reset(m: &mut Machine) -> R {
    let v = (d32(m, 0x250) & 0xFF0).wrapping_add(0x0C);
    sd32(m, 0x250, v);
    m.cpu.r[EDX] = v;
    let rp = (v as u16 & 0xFF00) | ((v as u8).wrapping_sub(6) as u16);
    outb(m, rp, 1);
    for _ in 0..8 {
        inb(m, rp);
    }
    outb(m, rp, 0);
    let dp = (rp & 0xFF00) | ((rp as u8).wrapping_add(4) as u16);
    m.cpu.set16(EDX, dp);
    let mut cx: u16 = 0xFA00;
    let mut al;
    let found = loop {
        al = inb(m, dp);
        if al == 0xAA {
            break true;
        }
        cx = cx.wrapping_sub(1);
        if cx == 0 {
            break false;
        }
    };
    m.cpu.set8(0, al);
    m.cpu.set16(ECX, cx);
    m.cpu.setf(CF, !found);
    ret(m, Ret::Near(0))
}

/// 238E  detect the card: reset, the SB Pro mixer probe, the DSP version;
/// the IRQ / DMA from the SB16 mixer (80h / 81h) when they are "auto"
/// (-2); then the output mode, the interrupt status port 26B8h, the bits
/// per sample 22F3h, the mixer / converter, a rate above 22222 halved on
/// a DSP 2.0- (the SB 1.x restart step), speaker on. CF = no card.
fn sb_detect(m: &mut Machine) -> R {
    near(m, 0x2358)?;
    if cf(m) {
        return ret(m, Ret::Near(0));
    }
    if d32(m, 0x248) & 0x20 != 0 {
        sd16(m, 0x22ED, 0x100);
        sd8(m, 0x22F4, 0);
    } else {
        near(m, 0x248F)?;
        near(m, 0x24B2)?;
        if d32(m, 0x254) == 0xFFFF_FFFE {
            m.cpu.set8(4, 0x80);
            near(m, 0x2342)?;
            let al = m.cpu.al();
            let bx = if al & 1 != 0 { 2 } else if al & 2 != 0 { 5 } else if al & 4 != 0 { 7 } else { 0x0A };
            m.cpu.set16(EBX, bx);
            sd16(m, 0x254, bx);
        }
        if d32(m, 0x264) == 0xFFFF_FFFE {
            m.cpu.set8(4, 0x81);
            near(m, 0x2342)?;
            let al = m.cpu.al();
            let bx = if al & 1 != 0 {
                0
            } else if al & 2 != 0 {
                1
            } else if al & 8 != 0 {
                3
            } else if al & 0x20 != 0 {
                5
            } else if al & 0x40 != 0 {
                6
            } else {
                7
            };
            m.cpu.set16(EBX, bx);
            sd16(m, 0x264, bx);
        }
    }
    near(m, 0x24CF)?;
    let e = edx_250(m);
    let mut dx = (e as u16 & 0xFF00) | ((e as u8).wrapping_add(2) as u16);
    m.cpu.r[EDX] = (e & 0xFFFF_0000) | dx as u32;
    sd16(m, 0x26B8, dx);
    if d32(m, 0x264) >= 4 {
        dx = (dx & 0xFF00) | ((dx as u8).wrapping_add(1) as u16);
        m.cpu.set16(EDX, dx);
        sd16(m, 0x26B8, dx);
    }
    let mode = d8(m, 0x22E9) as u16;
    let st = d8(m, 0x49A) != 0;
    let bits = d8(m, if st { 0x22E5 } else { 0x22E1 } + mode);
    sd8(m, 0x22F3, bits);
    let mixer = d16(m, if st { 0x22D1 } else { 0x22C9 } + 2 * mode);
    sd16(m, 0xC72, mixer);
    let conv = d16(m, 0x22D9 + 2 * mode);
    m.cpu.set16(EAX, conv);
    m.cpu.set16(EBX, 2 * mode);
    sd16(m, 0xC74, conv);
    if d16(m, 0x22ED) <= 0x200 && d32(m, 0x268) > 0x56CE {
        let r = d32(m, 0x268) >> 1;
        sd32(m, 0x268, r);
        sd16(m, 0x22EF, 0x263C);
    }
    dsp(m, 0xD1)?;
    m.cpu.setf(CF, false);
    ret(m, Ret::Near(0))
}

/// 248F  SB Pro mixer probe: register 22h survives writing F3h -> 22F4h
fn sb_probe_mixer(m: &mut Machine) -> R {
    m.cpu.set8(4, 0x22);
    near(m, 0x2342)?;
    let bx = m.cpu.ax();
    m.cpu.set16(EBX, bx);
    m.cpu.set8(0, 0xF3);
    near(m, 0x232A)?;
    m.cpu.set8(0, 0);
    near(m, 0x2342)?;
    let cl = (m.cpu.al() == 0xF3) as u8;
    m.cpu.set8(1, cl);
    m.cpu.set16(EAX, bx);
    near(m, 0x232A)?;
    sd8(m, 0x22F4, cl);
    ret(m, Ret::Near(0))
}

/// 24B2  DSP version (command E1h; 200h when unreadable or above 5.00)
fn sb_dsp_version(m: &mut Machine) -> R {
    dsp(m, 0xE1)?;
    near(m, 0x2309)?;
    let mut ax = 0x200;
    if !cf(m) {
        let hi = m.cpu.al();
        m.cpu.set8(4, hi);
        near(m, 0x2309)?;
        if !cf(m) {
            let v = m.cpu.ax();
            ax = if v > 0x500 { 0x200 } else { v };
        }
    }
    m.cpu.set16(EAX, ax);
    sd16(m, 0x22ED, ax);
    ret(m, Ret::Near(0))
}

/// 24CF  output mode 22E9h: 2 on a DSP 4.00+, 1 stereo on an SB Pro
/// mixer, else 0 (mono)
fn sb_pick_mode(m: &mut Machine) -> R {
    let cl = d8(m, 0x22F4);
    m.cpu.set8(1, cl);
    let ax = d16(m, 0x22ED);
    m.cpu.set16(EAX, ax);
    sd16(m, 0x22EB, 0);
    let bx = if ax >= 0x400 {
        2
    } else if cl != 0 && d8(m, 0x49A) != 0 {
        1
    } else {
        0
    };
    m.cpu.set16(EBX, bx);
    sd16(m, 0x22E9, bx);
    if bx == 0 {
        sd8(m, 0x49A, 0);
    }
    ret(m, Ret::Near(0))
}

/// 2506 (fn 02) / 250C (fn 03)  speaker on / off
fn sb_speaker_on(m: &mut Machine) -> R {
    dsp(m, 0xD1)?;
    ret(m, Ret::Near(0))
}
fn sb_speaker_off(m: &mut Machine) -> R {
    dsp(m, 0xD3)?;
    ret(m, Ret::Near(0))
}

/// 2512  SB Pro mixer: output stereo (register 0Eh bit 1) when BL != 0
fn sb_mixer_stereo(m: &mut Machine) -> R {
    if d8(m, 0x22F4) == 1 {
        let bl = m.cpu.get16(EBX) as u8;
        m.cpu.set8(4, 0x0E);
        near(m, 0x2342)?;
        let mut al = m.cpu.al() & 0xFD;
        if bl != 0 {
            al |= 2;
        }
        m.cpu.set8(0, al);
        near(m, 0x232A)?;
    }
    ret(m, Ret::Near(0))
}

/// 252B
fn sb_zero_ecx(m: &mut Machine) -> R {
    m.cpu.r[ECX] = 0;
    ret(m, Ret::Near(0))
}

/// 252F  the sample rate: DSP 4.00+ command 41h (rate 268h / 2, big
/// endian; 492h = it); older cards the time constant (40h): stereo
/// 65536 - 256000000 / rate (high byte), else 256 - 1000000 / rate, and
/// the rate the constant really gives
fn sb_set_rate(m: &mut Machine) -> R {
    if d16(m, 0x22ED) >= 0x400 {
        dsp(m, 0x41)?;
        let ecx = d32(m, 0x268) >> 1;
        m.cpu.r[ECX] = ecx;
        dsp(m, (ecx >> 8) as u8)?;
        dsp(m, ecx as u8)?;
        sd32(m, 0x492, ecx);
        return ret(m, Ret::Near(0));
    }
    let ebx = d32(m, 0x268);
    if ebx == 0 {
        return Err("sb_set_rate: rate 0 (original: #DE)".into());
    }
    let cl;
    if d16(m, 0x22E9) != 0 {
        let q = 0x0F42_4000u32 / ebx;
        let cx = (q as u16).wrapping_neg();
        cl = (cx >> 8) as u8;
        m.cpu.set16(ECX, (cx & 0xFF00) | cl as u16);
        let b = q & 0xFFFF;
        if b == 0 {
            return Err("sb_set_rate: divide by 0 (original: #DE)".into());
        }
        let r = 0x0F42_4000u32 / b;
        m.cpu.r[EBX] = b;
        sd32(m, 0x268, r);
        sd32(m, 0x492, r >> 1);
        m.cpu.r[EAX] = r >> 1;
        m.cpu.r[EDX] = 0x0F42_4000u32 % b;
    } else {
        let q = 0x000F_4240u32 / ebx;
        cl = (q as u8).wrapping_neg();
        m.cpu.set8(1, cl);
        let b = q & 0xFF;
        if b == 0 {
            return Err("sb_set_rate: divide by 0 (original: #DE)".into());
        }
        let r = 0x000F_4240u32 / b;
        m.cpu.r[EBX] = b;
        sd32(m, 0x268, r);
        sd32(m, 0x492, r);
        m.cpu.r[EAX] = r;
        m.cpu.r[EDX] = 0x000F_4240u32 % b;
    }
    dsp(m, 0x40)?;
    dsp(m, cl)?;
    ret(m, Ret::Near(0))
}

/// 25C2  start the DSP's auto-init output by mode (block length 22F1h - 1)
fn sb_start_dsp(m: &mut Machine) -> R {
    sd16(m, 0x22EF, 0x2667);
    let mode = d16(m, 0x22E9);
    m.cpu.r[EBX] = mode as u32;
    let len = d16(m, 0x22F1).wrapping_sub(1);
    match mode {
        0 => {
            if d16(m, 0x22ED) <= 0x200 {
                sd16(m, 0x22EF, 0x263C);
                return ret(m, Ret::Near(0));
            }
            dsp(m, 0x1C)?;
        }
        1 => {
            dsp(m, 0x48)?;
        }
        2 | 3 => {
            let bx = d16(m, 0x22EB);
            m.cpu.set16(EBX, bx);
            let c = d8(m, 0x25C0_u16.wrapping_add(bx));
            dsp(m, c)?;
            let f = if d8(m, 0x49A) != 0 { 0x20 } else { 0 };
            dsp(m, f)?;
        }
        _ => return Err(format!("sb_start_dsp: mode {mode} (beyond the jump table)")),
    }
    m.cpu.set16(EAX, len);
    dsp(m, len as u8)?;
    m.cpu.set16(EAX, (len & 0xFF00) | (len >> 8));
    dsp(m, (len >> 8) as u8)?;
    if mode == 1 {
        dsp(m, 0x90)?;
    }
    ret(m, Ret::Near(0))
}

/// 263C  (22EFh on an SB 1.x) restart the single-cycle output each
/// interrupt: command 14h, block length - 1
fn sb_irq_restart(m: &mut Machine) -> R {
    let e = edx_250(m);
    m.cpu.r[EDX] = e;
    let port = e as u16;
    let cx = d16(m, 0x22F1).wrapping_sub(1);
    for v in [0x14, cx as u8, (cx >> 8) as u8] {
        let mut n = 0u32;
        while inb(m, port) & 0x80 != 0 {
            n += 1;
            if n > 1 << 24 {
                return Err("sb_irq_restart: DSP never ready (original hangs)".into());
            }
        }
        outb(m, port, v);
        m.cpu.set8(0, v);
    }
    ret(m, Ret::Near(0))
}

/// 2661
fn sb_dsp_91(m: &mut Machine) -> R {
    dsp(m, 0x91)?;
    ret(m, Ret::Near(0))
}

/// 2668  start the card: detect, rate; on the SB Pro a silent 8-bit
/// single-cycle block first; stereo mixer, the interrupt rate, the DMA
/// channel, the DSP
fn sb_start(m: &mut Machine) -> R {
    near(m, 0x238E)?;
    near(m, 0x252F)?;
    if d16(m, 0x22E9) == 1 {
        sd16(m, 0x22EF, 0x2667);
        sd16(m, 0x4A2, 0);
        dsp(m, 0x14)?;
        dsp(m, 0)?;
        dsp(m, 0)?;
        m.cpu.set16(ECX, 0);
    }
    let bl = d8(m, 0x49A);
    m.cpu.set16(EBX, (m.cpu.get16(EBX) & 0xFF00) | bl as u16);
    near(m, 0x2512)?;
    near(m, 0x0533)?;
    near(m, 0x21C3)?;
    near(m, 0x25C2)?;
    ret(m, Ret::Near(0))
}

/// 26A5  stop the card: DSP reset, acknowledge, mixer mono, DMA off
fn sb_stop(m: &mut Machine) -> R {
    m.cpu.flags &= !IF;
    near(m, 0x2358)?;
    let dx = d16(m, 0x26B8);
    m.cpu.set16(EDX, dx);
    let al = inb(m, dx);
    m.cpu.set8(0, al);
    m.cpu.set16(EBX, m.cpu.get16(EBX) & 0xFF00);
    near(m, 0x2512)?;
    near(m, 0x221F)?;
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

/// 0533  ring size 2174h; samples per interrupt 4A2h = rate / 278h (70
/// when unset); block length and the free-space function 49Bh: the DMA
/// count (2236h, 800h blocks) or the interrupt count (057Dh)
fn sb_rate_setup(m: &mut Machine) -> R {
    let r = d32(m, 0x496);
    sd32(m, 0x2174, r);
    if d32(m, 0x278) == 0 {
        sd32(m, 0x278, 0x46);
    }
    let (n, dv) = (d32(m, 0x492), d32(m, 0x278));
    let q = n / dv;
    if q > 0xFFFF_FFFF {
        return Err("sb_rate_setup: overflow".into());
    }
    m.cpu.r[EAX] = q;
    m.cpu.r[EDX] = n % dv;
    sd16(m, 0x4A2, q as u16);
    if d32(m, 0x248) & 0x40 == 0 {
        sd16(m, 0x22F1, q as u16);
        sd16(m, 0x49B, 0x057D);
    } else {
        m.cpu.set16(EAX, 0x800);
        sd16(m, 0x22F1, 0x800);
        sd16(m, 0x49B, 0x2236);
    }
    ret(m, Ret::Near(0))
}

/// 057D  ([49Bh] without DMA-count positions) free bytes from the
/// interrupt count 26BAh
fn sb_irq_free(m: &mut Machine) -> R {
    let r = (d16(m, 0x26BA) as i16).wrapping_sub(d16(m, 0xC78) as i16);
    let ax = if r >= 0 { r as u16 } else { (r as u16).wrapping_add(0x800) };
    m.cpu.set16(EAX, ax);
    ret(m, Ret::Near(0))
}

/// 217B  the DMA channel's ports (11 bytes of table 2111h -> 2169h) and
/// the ring's page 2178h / address 2179h (words on a 16-bit channel)
fn sb_dma_regs(m: &mut Machine) -> R {
    let ch = d32(m, 0x264) as u16;
    let si = ch.wrapping_mul(11).wrapping_add(0x2111);
    for k in 0..11 {
        let v = d8(m, si.wrapping_add(k));
        sd8(m, 0x2169 + k, v);
    }
    let ds = m.cpu.sreg[DS];
    let es0 = m.cpu.sreg[ES];
    lseg(m, ES, ds)?;
    lseg(m, ES, es0)?;
    m.cpu.set16(ESI, si.wrapping_add(11));
    m.cpu.set16(EDI, 0x2174);
    m.cpu.set16(ECX, 0);
    let mut eax = ((d16(m, 0x4A4) as u32) << 4).wrapping_add(d16(m, 0x48E) as u32);
    let ebx = eax >> 16;
    sd8(m, 0x2178, ebx as u8);
    let mut bl = ebx as u8;
    if d32(m, 0x264) >= 4 {
        let c = bl & 1;
        bl >>= 1;
        eax = (eax & 0xFFFF_0000) | ((c as u32) << 15) | ((eax & 0xFFFF) >> 1);
    }
    m.cpu.r[EBX] = (ebx & 0xFFFF_FF00) | bl as u32;
    m.cpu.r[EAX] = eax;
    sd16(m, 0x2179, eax as u16);
    ret(m, Ret::Near(0))
}

/// 21C3  program the DMA channel: masked, flip-flop reset, auto-init
/// read (58h | channel), address, page, count (the ring, in words on a
/// 16-bit channel) - 1, unmasked
fn sb_dma_program(m: &mut Machine) -> R {
    near(m, 0x217B)?;
    m.cpu.flags &= !IF;
    let ch = d32(m, 0x264);
    let p = |m: &mut Machine, o: u16| d8(m, o) as u16;
    let mask = p(m, 0x216E);
    outb(m, mask, ch as u8 | 4);
    let ff = p(m, 0x2170);
    outb(m, ff, 0xFF);
    let mode = p(m, 0x216F);
    outb(m, mode, (ch as u8 & 3) | 0x58);
    let ap = p(m, 0x2169);
    let a = d16(m, 0x2179);
    outb(m, ap, a as u8);
    outb(m, ap, (a >> 8) as u8);
    let pp = p(m, 0x216B);
    let pg = d8(m, 0x2178);
    outb(m, pp, pg);
    let cp = p(m, 0x216A);
    let mut eax = d32(m, 0x2174);
    if ch >= 4 {
        eax = (eax & 0xFFFF_0000) | ((eax & 0xFFFF) >> 1);
    }
    let ax = (eax as u16).wrapping_sub(1);
    outb(m, cp, ax as u8);
    outb(m, cp, (ax >> 8) as u8);
    outb(m, mask, ch as u8 & 3);
    m.cpu.r[EAX] = (ch & 0xFFFF_FF00) | (ch & 3);
    m.cpu.set16(EDX, mask);
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

/// 221F  DMA channel masked, flip-flop reset
fn sb_dma_stop(m: &mut Machine) -> R {
    m.cpu.flags &= !IF;
    let mask = d8(m, 0x216E) as u16;
    let ch = d32(m, 0x264);
    outb(m, mask, ch as u8 | 4);
    let ff = d8(m, 0x2170) as u16;
    outb(m, ff, 0);
    m.cpu.r[EAX] = (ch & 0xFFFF_FF00) | 0;
    m.cpu.set16(EDX, ff);
    m.cpu.flags |= IF;
    ret(m, Ret::Near(0))
}

/// 229D  the sum buffer after the DMA ring (48Ah = 48Ch = 48Eh + 2 *
/// 496h); the ring moves past a 64K DMA page boundary
fn sb_buffer_layout(m: &mut Machine) -> R {
    let ecx = d32(m, 0x496);
    m.cpu.r[ECX] = ecx;
    let cx = ecx as u16;
    let r = d16(m, 0x48E);
    let s = r.wrapping_add(cx).wrapping_add(cx);
    sd16(m, 0x48A, s);
    sd16(m, 0x48C, s);
    let mut bx = r;
    let a = (d16(m, 0x4A4) << 4).wrapping_add(bx);
    let (ax, c) = a.overflowing_add(cx);
    if c {
        bx = bx.wrapping_add(cx);
    }
    m.cpu.set16(EAX, ax);
    m.cpu.set16(EBX, bx);
    sd16(m, 0x48E, bx);
    ret(m, Ret::Near(0))
}

/// 04C6  the play buffers (paragraph 26Ch -> 4A4h, 16 selectors), 800h
/// ring, stereo by flag 2; layout, silence, the volume and clip tables,
/// full volumes; start the card; one interrupt step; EOI
fn sb_setup(m: &mut Machine) -> R {
    let p = d16(m, 0x26C);
    sd16(m, 0x4A4, p);
    sd16(m, 0x26C, 0);
    let dx = d16(m, 0x27C);
    let mut ax = 0u16;
    for k in 0..16 {
        sd16(m, 0x4A6 + 2 * k, ax);
        ax = ax.wrapping_add(dx);
    }
    m.cpu.set16(EAX, ax);
    m.cpu.set16(EDX, dx);
    m.cpu.set16(ECX, 0);
    m.cpu.set16(EBX, 0x4C6);
    sd32(m, 0x496, 0x800);
    let st = if d32(m, 0x248) & 2 != 0 { 2 } else { 0 };
    sd8(m, 0x49A, st);
    near(m, 0x229D)?;
    near(m, 0x2279)?;
    near(m, 0x20A2)?;
    m.cpu.set16(EBX, 0x7F);
    near(m, 0x20CD)?;
    m.cpu.set8(0, 0xFF);
    near(m, 0x0BF6)?;
    m.cpu.set8(0, 0xFF);
    near(m, 0x0C17)?;
    near(m, 0x2668)?;
    let f = d16(m, 0x22EF);
    near(m, f)?;
    m.cpu.set8(0, 0x20);
    outb(m, 0x20, 0x20);
    outb(m, 0xA0, 0x20);
    ret(m, Ret::Near(0))
}

/// 052C  stop the card, reset the DSP
fn sb_halt(m: &mut Machine) -> R {
    near(m, 0x26A5)?;
    near(m, 0x2358)?;
    ret(m, Ret::Near(0))
}

/// 02F4  unmask IRQ BL at the PIC(s) and set its vector to ESI (far);
/// ECX = the old vector (segment << 16 | offset)
fn sb_set_irq_vector(m: &mut Machine) -> R {
    let hi = inb(m, 0xA1);
    let lo = inb(m, 0x21);
    let bl = m.cpu.get16(EBX) as u8;
    let dx = 0xFFFEu16.rotate_left((bl & 0x1F) as u32 % 16);
    let ax = (((hi as u16) << 8) | lo as u16) & dx;
    outb(m, 0x21, ax as u8);
    outb(m, 0xA1, (ax >> 8) as u8);
    let mut v = bl;
    if (bl as i8) > 7 {
        v = v.wrapping_add(0x60);
    }
    v = v.wrapping_add(8);
    let bx0 = m.cpu.get16(EBX);
    let bxv = (bx0 & 0xFF00) | v as u16;
    m.cpu.set16(EBX, bxv);
    m.cpu.set16(EAX, 0x3500 | v as u16);
    super::soft_int(m, 0x21)?;
    let (es, bxo) = (m.cpu.sreg[ES], m.cpu.get16(EBX));
    m.cpu.r[ECX] = (es as u32) << 16 | bxo as u32;
    m.cpu.set16(EBX, bxv);
    m.cpu.set16(EAX, 0x2500 | v as u16);
    let esi = m.cpu.r[ESI];
    m.cpu.set16(EDX, esi as u16);
    m.cpu.r[ESI] = esi >> 16;
    let ds0 = m.cpu.sreg[DS];
    lseg(m, DS, (esi >> 16) as u16)?;
    super::soft_int(m, 0x21)?;
    lseg(m, DS, ds0)?;
    ret(m, Ret::Near(0))
}

/// copy 44h bytes of the caller's card set-up (far ESI) <-> 238h
fn copy_cfg(m: &mut Machine, esi: u32, to_driver: bool) {
    let (s, o) = ((esi >> 16) as u16, esi as u16);
    let b = m.hw.sel_base(s);
    let db = m.hw.sel_base(m.cpu.sreg[DS]);
    for k in 0..0x44u16 {
        let (ca, da) = (b + o.wrapping_add(k) as u32, db + 0x238 + k as u32);
        if to_driver {
            let v = Bus::rd8(&mut m.hw, ca);
            Bus::wr8(&mut m.hw, da, v);
        } else {
            let v = Bus::rd8(&mut m.hw, da);
            Bus::wr8(&mut m.hw, ca, v);
        }
    }
}

/// 0335 (fn 00)  init: the line processor's tick EAX (far) -> 2BEh, its
/// status block ECX -> 2BAh; the caller's card set-up (far ESI, 44h
/// bytes) -> 238h; 32 voices; with a card (250h, detected): the
/// interrupt handler 26BCh installed, the buffers and the card started,
/// 2CAh = 1, EAX = the result of the start, EDI = it, SI = 1, AX = the
/// DSP version; else SI = FFFFh. The set-up goes back to the caller.
fn sb_init(m: &mut Machine) -> R {
    let (eax, ecx, esi) = (m.cpu.r[EAX], m.cpu.r[ECX], m.cpu.r[ESI]);
    sd32(m, 0x2BE, eax);
    sd32(m, 0x2BA, ecx);
    m.cpu.flags &= !crate::cpu::DF;
    copy_cfg(m, esi, true);
    m.cpu.r[ECX] = (esi >> 16) & 0xFFFF_0000 | 0;
    m.cpu.set16(EDI, 0x238 + 0x44);
    m.cpu.set16(ESI, (esi as u16).wrapping_add(0x44));
    let v = d32(m, 0x34);
    sd32(m, 0x23C, v);
    let v = d32(m, 0x38);
    sd32(m, 0x240, v);
    m.cpu.r[EAX] = v;
    let v = d8(m, 0x16);
    sd8(m, 0x244, v);
    let v = d8(m, 0x17);
    sd8(m, 0x245, v);
    m.cpu.set8(0, v);
    let (so, ss) = (d16(m, 0x2BA), d16(m, 0x2BC));
    lseg(m, ES, ss)?;
    m.cpu.set16(EDI, so);
    let sb = m.hw.sel_base(ss);
    Bus::wr8(&mut m.hw, sb + so as u32, 1);
    Bus::wr16(&mut m.hw, sb + so.wrapping_add(6) as u32, 0x20);
    Bus::wr16(&mut m.hw, sb + so.wrapping_add(4) as u32, 0);
    sd16(m, 0x2C6, 0x20);
    let mut ok = false;
    if d32(m, 0x250) != 0 {
        near(m, 0x238E)?;
        ok = !cf(m);
    }
    if ok {
        let ebx = d32(m, 0x254);
        m.cpu.r[EBX] = ebx;
        let cs = m.cpu.sreg[CS];
        m.cpu.r[ESI] = (cs as u32) << 16 | 0x26BC;
        near(m, 0x02F4)?;
        let old = m.cpu.r[ECX];
        sd32(m, 0x2C2, old);
        m.cpu.set8(0, 0x20);
        outb(m, 0x20, 0x20);
        outb(m, 0xA0, 0x20);
        near(m, 0x04C6)?;
        let r = m.cpu.r[ECX];
        m.cpu.r[EAX] = r;
        sd8(m, 0x2CA, 1);
    }
    let ds = m.cpu.sreg[DS];
    lseg(m, ES, (esi >> 16) as u16)?;
    copy_cfg(m, esi, false);
    m.cpu.r[ESI] = 0x238 + 0x44;
    m.cpu.set16(EDI, (esi as u16).wrapping_add(0x44));
    m.cpu.set16(ECX, 0);
    let _ = ds;
    if ok {
        near(m, 0x252B)?;
        let eax = m.cpu.r[EAX];
        m.cpu.r[EDI] = eax;
        m.cpu.set16(ESI, 1);
        let v = d16(m, 0x22ED);
        m.cpu.set16(EAX, v);
    } else {
        m.cpu.set16(ESI, 0xFFFF);
    }
    ret(m, Ret::Near(0))
}

/// 03F4 (fn 01)  shutdown: stop everything, stop the card, the old IRQ
/// vector back, EOI, 2CAh = 0
fn sb_shutdown(m: &mut Machine) -> R {
    near(m, 0x045E)?;
    near(m, 0x052C)?;
    let ebx = d32(m, 0x254);
    m.cpu.r[EBX] = ebx;
    let esi = d32(m, 0x2C2);
    m.cpu.r[ESI] = esi;
    near(m, 0x02F4)?;
    m.cpu.set8(0, 0x20);
    outb(m, 0x20, 0x20);
    outb(m, 0xA0, 0x20);
    sd8(m, 0x2CA, 0);
    ret(m, Ret::Near(0))
}
