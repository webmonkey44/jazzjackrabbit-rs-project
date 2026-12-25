//! The Gravis Ultrasound driver (MDRV003D, "MASIULTRASND" v2.70): the card
//! does the mixing itself, so the driver only programs GF1 voices, keeps a
//! free list of the card's DRAM and runs the sequencer from GF1 timer 2.
//! Port I/O goes straight to the emulated card (src/baseline/gus.rs). The
//! routines are kept register-exact, as the shadow verifier compares them
//! with the original.
//!
//! Data (DS = the driver, also reached through CS):
//!   13Eh..181h the caller's card set-up (44h bytes): 156h base port,
//!     15Ah GF1 IRQ, 15Eh MIDI IRQ, 166h play DMA, 16Ah record DMA,
//!     16Eh rate
//!   182h function table (00h..1Dh)
//!   1BEh the line processor's status block (far), 1C2h its tick (far),
//!   1C6h the old IRQ vector, 1CAh active voices, 1CCh / 1CDh music /
//!   effect volume, 1CEh running
//!   per voice v: 3D0h+v age (counts timer ticks, stops at FFh), 3F0h+v
//!   class (0 free, 1 effect, 2 music), 410h+4v sample start in DRAM,
//!   490h+v volume, 4B0h+v voice mode (8 = looped), 4D0h+v flags (4, 8)
//!   68Bh scratch, 748h __AHINCR, B49h DRAM size, CE8h..CF4h the GF1
//!   ports (voice, register, data low / high, IRQ status, timer control /
//!   data), CF6h register 45h, CF7h timer mask, D8Ah IRQ status, E5Eh
//!   volume table (65 GF1 log volumes, linear level i/64), F46h the rate
//!   divisor, F48h divisors for 14..32 voices (617400 / n), FB1h DRAM free
//!   list, FB5h its start, FB9h its size, 1129h done flag
//!   806h (code) timer 2 values for tempo 20h..FFh
//! DRAM free list nodes: +0 next, +4 previous, +8 size.

use super::masi::{d16, d32, d8, drv_data, lseg, sd16, sd32, sd8};
use super::{ret, Hook, Out, Ret, SEG_GUS};
use crate::cpu::{Bus, CF, CS, DF, DS, EAX, EBP, EBX, ECX, EDI, EDX, ES, ESI, IF};
use crate::machine::Machine;

type R = Result<(), String>;

macro_rules! hooks {
    ($v:ident; $($off:literal $name:literal $f:ident $r:expr;)*) => {
        $(
            $v.push(Hook { seg: SEG_GUS, off: $off, name: $name, ret: $r, out: Out::All, f: |m: &mut Machine| { $f(m)?; ret(m, $r) } });
        )*
    };
}

pub fn register(v: &mut Vec<Hook>) {
    hooks! { v;
        0x01F8 "gus_set_irq_vector" set_irq_vector Ret::Near(0);
        0x0239 "gus_init" init Ret::Near(0);
        0x02F8 "gus_shutdown" shutdown Ret::Near(0);
        0x0317 "gus_music_start" music_start Ret::Near(0);
        0x032F "gus_music_stop" music_stop Ret::Near(0);
        0x0344 "gus_music_pause" music_pause Ret::Near(0);
        0x0356 "gus_music_resume" music_resume Ret::Near(0);
        0x0367 "gus_stop_all" stop_all Ret::Near(0);
        0x0384 "gus_set_voices" set_voices Ret::Near(0);
        0x0397 "gus_start" start Ret::Near(0);
        0x03B6 "gus_stop" stop Ret::Near(0);
        0x03BD "gus_output_on" output_on Ret::Near(0);
        0x03C6 "gus_output_off" output_off Ret::Near(0);
        0x04F0 "gus_voice_alloc" voice_alloc Ret::Near(0);
        0x0528 "gus_voice_start" voice_start Ret::Near(0);
        0x0567 "gus_sample_play" sample_play Ret::Near(0);
        0x068F "gus_sample_play_at" sample_play_at Ret::Near(0);
        0x06A3 "gus_voice_stop" voice_stop Ret::Near(0);
        0x06D0 "gus_voice_volume" voice_volume Ret::Near(0);
        0x071E "gus_voice_pan" voice_pan Ret::Near(0);
        0x074A "gus_sample_upload" sample_upload Ret::Near(0);
        0x07A8 "gus_sample_download" sample_download Ret::Near(0);
        0x07C9 "gus_voice_playing" voice_playing Ret::Near(0);
        0x07E1 "gus_voice_freq" voice_freq Ret::Near(0);
        0x08E6 "gus_set_tempo" set_tempo Ret::Near(0);
        0x08F4 "gus_music_volume" music_volume Ret::Near(0);
        0x091C "gus_sfx_volume" sfx_volume Ret::Near(0);
        0x0946 "gus_delay" delay Ret::Near(0);
        0x0957 "gus_reset" reset Ret::Near(0);
        0x0A2E "gus_active_voices" active_voices Ret::Near(0);
        0x0A65 "gus_clear_irqs" clear_irqs Ret::Near(0);
        0x0A9B "gus_latches" latches Ret::Near(0);
        0x0B4D "gus_dram_size" dram_size Ret::Near(0);
        0x0BA2 "gus_dram_hi" dram_hi Ret::Near(0);
        0x0BB1 "gus_dram_lo" dram_lo Ret::Near(0);
        0x0BC1 "gus_poke32" poke32 Ret::Near(0);
        0x0BF0 "gus_peek32" peek32 Ret::Near(0);
        0x0C22 "gus_poke8" poke8 Ret::Near(0);
        0x0C39 "gus_peek8" peek8 Ret::Near(0);
        0x0C4B "gus_upload" upload Ret::Far(0);
        0x0C95 "gus_download" download Ret::Far(0);
        0x0CF8 "gus_detect" detect Ret::Near(0);
        0x0D34 "gus_timer_start" timer_start Ret::Near(0);
        0x0D6F "gus_timer_stop" timer_stop Ret::Near(0);
        0x0D8C "gus_irq" irq Ret::Iret;
        0x0E11 "gus_silence_class" silence_class Ret::Near(0);
        0x0EE0 "gus_volume_ramp" volume_ramp Ret::Near(0);
        0x0F6E "gus_freq_control" freq_control Ret::Near(0);
        0x0F90 "gus_set_address" set_address Ret::Near(0);
        0x0FBD "gus_heap_init" heap_init Ret::Near(0);
        0x1059 "gus_heap_largest" heap_largest Ret::Near(0);
        0x1082 "gus_heap_total" heap_total Ret::Near(0);
        0x10A6 "gus_heap_alloc" heap_alloc Ret::Near(0);
        0x112B "gus_heap_free" heap_free Ret::Near(0);
        0x1223 "gus_heap_merge" heap_merge Ret::Near(0);
    }
    v.push(Hook { seg: SEG_GUS, off: 0x01CF, name: "gus_dispatch", ret: Ret::Far(0), out: Out::All, f: dispatch });
    v.push(Hook { seg: SEG_GUS, off: 0x01E8, name: "gus_dispatch_2c", ret: Ret::Far(0), out: Out::All, f: dispatch_2c });
}

// ---------------------------------------------------------------- helpers

fn inb(m: &mut Machine, port: u16) -> u8 {
    let ic = m.cpu.icount;
    m.hw.port_in(port, 8, ic) as u8
}
fn outb(m: &mut Machine, port: u16, v: u8) {
    let ic = m.cpu.icount;
    m.hw.port_out(port, v as u32, 8, ic)
}
fn dx(m: &Machine) -> u16 {
    m.cpu.get16(EDX)
}
fn al(m: &Machine) -> u8 {
    m.cpu.al()
}
fn set_al(m: &mut Machine, v: u8) {
    m.cpu.set8(0, v)
}
/// `out dx, al`
fn out_al(m: &mut Machine) {
    let (p, v) = (dx(m), al(m));
    outb(m, p, v)
}
/// `mov al, v` / `out dx, al`
fn out_v(m: &mut Machine, v: u8) {
    set_al(m, v);
    out_al(m)
}
/// `out dx, ax`
fn out_ax(m: &mut Machine) {
    let (p, v) = (dx(m), m.cpu.ax());
    let ic = m.cpu.icount;
    m.hw.port_out(p, v as u32, 16, ic)
}
/// `in al, dx`
fn in_al(m: &mut Machine) {
    let p = dx(m);
    let v = inb(m, p);
    set_al(m, v)
}
/// `add dl, n` (DL only)
fn dl_add(m: &mut Machine, n: u8) {
    let d = dx(m);
    m.cpu.set_dx((d & 0xFF00) | (d as u8).wrapping_add(n) as u16)
}
fn dl_sub(m: &mut Machine, n: u8) {
    let d = dx(m);
    m.cpu.set_dx((d & 0xFF00) | (d as u8).wrapping_sub(n) as u16)
}
/// with DX at the register select port: `mov al, reg / out / add dl, 2 /
/// mov al, val / out / sub dl, 2` (the data high port)
fn gf1(m: &mut Machine, reg: u8, val: u8) {
    out_v(m, reg);
    dl_add(m, 2);
    out_v(m, val);
    dl_sub(m, 2);
}
fn cli(m: &mut Machine) {
    m.cpu.flags &= !IF;
}
fn sti(m: &mut Machine) {
    m.cpu.flags |= IF;
}
/// `les di, [o]` (DS-relative): ES:DI and the pair
fn les_di(m: &mut Machine, o: u16) -> Result<(u16, u16), String> {
    let (off, sel) = (d16(m, o), d16(m, o + 2));
    lseg(m, ES, sel)?;
    m.cpu.set_di(off);
    Ok((sel, off))
}
fn es_rd8(m: &mut Machine, o: u16) -> u8 {
    let a = m.hw.sel_base(m.cpu.sreg[ES]) + o as u32;
    Bus::rd8(&mut m.hw, a)
}
fn es_rd16(m: &mut Machine, o: u16) -> u16 {
    let a = m.hw.sel_base(m.cpu.sreg[ES]) + o as u32;
    Bus::rd16(&mut m.hw, a)
}
fn es_rd32(m: &mut Machine, o: u16) -> u32 {
    let a = m.hw.sel_base(m.cpu.sreg[ES]) + o as u32;
    Bus::rd32(&mut m.hw, a)
}
fn es_wr8(m: &mut Machine, o: u16, v: u8) {
    let a = m.hw.sel_base(m.cpu.sreg[ES]) + o as u32;
    Bus::wr8(&mut m.hw, a, v)
}
fn es_wr16(m: &mut Machine, o: u16, v: u16) {
    let a = m.hw.sel_base(m.cpu.sreg[ES]) + o as u32;
    Bus::wr16(&mut m.hw, a, v)
}
/// `cs:[o]`
fn c16(m: &mut Machine, o: u16) -> u16 {
    let a = m.hw.sel_base(m.cpu.sreg[CS]) + o as u32;
    Bus::rd16(&mut m.hw, a)
}
fn c8(m: &mut Machine, o: u16) -> u8 {
    let a = m.hw.sel_base(m.cpu.sreg[CS]) + o as u32;
    Bus::rd8(&mut m.hw, a)
}
/// `rep movsb` DS:SI -> ES:DI, CX bytes (16-bit addressing, DF clear)
fn rep_movsb(m: &mut Machine) {
    let (sb, db) = (m.hw.sel_base(m.cpu.sreg[DS]), m.hw.sel_base(m.cpu.sreg[ES]));
    let (mut si, mut di) = (m.cpu.si(), m.cpu.di());
    for _ in 0..m.cpu.get16(ECX) {
        let v = Bus::rd8(&mut m.hw, sb + si as u32);
        Bus::wr8(&mut m.hw, db + di as u32, v);
        si = si.wrapping_add(1);
        di = di.wrapping_add(1);
    }
    m.cpu.set_si(si);
    m.cpu.set_di(di);
    m.cpu.set_cx(0);
}
fn bx(m: &Machine) -> u16 {
    m.cpu.get16(EBX)
}
fn set_bl(m: &mut Machine, v: u8) {
    m.cpu.set8(3, v)
}

// ---------------------------------------------------------------- entries

/// 01CF (far entry, header +28h)  the function dispatch: BX = function,
/// DS = ES = the driver's data; DS, ES and EBP preserved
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
    let b = bx(m).wrapping_shl(1);
    m.cpu.set16(EBX, b);
    let f = d16(m, 0x182_u16.wrapping_add(b));
    super::call_near_drv(m, SEG_GUS, f)?;
    m.cpu.r[EBP] = m.cpu.pop32(&mut m.hw);
    let es = m.cpu.pop16(&mut m.hw);
    lseg(m, ES, es)?;
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)?;
    ret(m, Ret::Far(0))
}

/// 01E8 (far entry, header +2Ch)  the dispatch the line processor uses:
/// only DS switched and preserved
fn dispatch_2c(m: &mut Machine) -> R {
    let ds0 = m.cpu.sreg[DS];
    m.cpu.push16(&mut m.hw, ds0);
    let d = drv_data(m);
    m.cpu.push16(&mut m.hw, d);
    m.cpu.pop16(&mut m.hw);
    lseg(m, DS, d)?;
    let b = bx(m).wrapping_shl(1);
    m.cpu.set16(EBX, b);
    let f = d16(m, 0x182_u16.wrapping_add(b));
    super::call_near_drv(m, SEG_GUS, f)?;
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)?;
    ret(m, Ret::Far(0))
}

/// 01F8  unmask IRQ BL at the PIC(s) and set its vector to ESI (far);
/// ECX = the old vector (segment << 16 | offset)
fn set_irq_vector(m: &mut Machine) -> R {
    let hi = inb(m, 0xA1);
    let lo = inb(m, 0x21);
    let bl = bx(m) as u8;
    m.cpu.set8(1, bl);
    let dxv = 0xFFFEu16.rotate_left((bl & 0x1F) as u32 % 16);
    m.cpu.set_dx(dxv);
    let ax = (((hi as u16) << 8) | lo as u16) & dxv;
    outb(m, 0x21, ax as u8);
    outb(m, 0xA1, (ax >> 8) as u8);
    let mut v = bl;
    if (bl as i8) > 7 {
        v = v.wrapping_add(0x60);
    }
    v = v.wrapping_add(8);
    let bxv = (bx(m) & 0xFF00) | v as u16;
    m.cpu.set16(EBX, bxv);
    m.cpu.set_ax(0x3500 | v as u16);
    super::soft_int(m, 0x21)?;
    let (es, bxo) = (m.cpu.sreg[ES], bx(m));
    m.cpu.r[ECX] = (es as u32) << 16 | bxo as u32;
    m.cpu.set16(EBX, bxv);
    m.cpu.set_ax(0x2500 | v as u16);
    let esi = m.cpu.r[ESI];
    m.cpu.set_dx(esi as u16);
    m.cpu.r[ESI] = esi >> 16;
    let ds0 = m.cpu.sreg[DS];
    lseg(m, DS, (esi >> 16) as u16)?;
    super::soft_int(m, 0x21)?;
    lseg(m, DS, ds0)?;
    Ok(())
}

/// copy the 44h-byte card set-up: far ESI -> 13Eh (to_driver) or back
fn copy_cfg(m: &mut Machine, esi: u32, to_driver: bool) -> R {
    m.cpu.flags &= !DF;
    if to_driver {
        let ds0 = m.cpu.sreg[DS];
        lseg(m, DS, (esi >> 16) as u16)?;
        m.cpu.set_si(esi as u16);
        m.cpu.set_di(0x13E);
        m.cpu.set_cx(0x44);
        rep_movsb(m);
        lseg(m, DS, ds0)?;
    } else {
        m.cpu.set_di(esi as u16);
        m.cpu.r[ESI] = esi >> 16;
        lseg(m, ES, (esi >> 16) as u16)?;
        m.cpu.set_si(0x13E);
        m.cpu.set_cx(0x44);
        rep_movsb(m);
    }
    Ok(())
}

/// 0239 (fn 00)  init: the line processor's tick EAX and status block ECX
/// (far) kept; the caller's set-up (far ESI) copied in; 32 voices; with a
/// card at [156h] that answers: the interrupt handler installed, the card
/// reset and started (44100 Hz noted), the set-up copied back, DRAM sized:
/// EAX = EDI = [B49h]-derived ECX of the start, SI = 2, AX = [944h];
/// else the set-up copied back and SI = FFFFh
fn init(m: &mut Machine) -> R {
    let (eax, ecx, esi) = (m.cpu.r[EAX], m.cpu.r[ECX], m.cpu.r[ESI]);
    sd32(m, 0x1C2, eax);
    sd32(m, 0x1BE, ecx);
    copy_cfg(m, esi, true)?;
    m.cpu.r[ECX] = 0;
    let v = d32(m, 0x34);
    sd32(m, 0x142, v);
    let v = d32(m, 0x38);
    sd32(m, 0x146, v);
    m.cpu.r[EAX] = v;
    let v = d8(m, 0x16);
    sd8(m, 0x14A, v);
    let v = d8(m, 0x17);
    sd8(m, 0x14B, v);
    set_al(m, v);
    les_di(m, 0x1BE)?;
    let di = m.cpu.di();
    es_wr8(m, di, 1);
    es_wr16(m, di.wrapping_add(6), 0x20);
    es_wr16(m, di.wrapping_add(4), 0);
    sd16(m, 0x1CA, 0x20);
    let mut ok = false;
    if d32(m, 0x156) != 0 {
        detect(m)?;
        ok = !m.cpu.getf(CF);
    }
    if !ok {
        copy_cfg(m, esi, false)?;
        m.cpu.set_si(0xFFFF);
        return Ok(());
    }
    let ebx = d32(m, 0x15A);
    m.cpu.r[EBX] = ebx;
    let cs = m.cpu.sreg[CS];
    m.cpu.r[ESI] = (cs as u32) << 16 | 0x0D8C;
    set_irq_vector(m)?;
    let old = m.cpu.r[ECX];
    sd32(m, 0x1C6, old);
    set_al(m, 0x20);
    outb(m, 0x20, 0x20);
    outb(m, 0xA0, 0x20);
    start(m)?;
    m.cpu.r[EAX] = m.cpu.r[ECX];
    sd8(m, 0x1CE, 1);
    copy_cfg(m, esi, false)?;
    dram_size(m)?;
    m.cpu.r[EDI] = m.cpu.r[EAX];
    m.cpu.set_si(2);
    let v = d16(m, 0x944);
    m.cpu.set_ax(v);
    Ok(())
}

/// 02F8 (fn 01)  shutdown: everything stopped, the card halted, the old
/// IRQ vector back, EOI, not running
fn shutdown(m: &mut Machine) -> R {
    stop_all(m)?;
    stop(m)?;
    let ebx = d32(m, 0x15A);
    m.cpu.r[EBX] = ebx;
    let esi = d32(m, 0x1C6);
    m.cpu.r[ESI] = esi;
    set_irq_vector(m)?;
    set_al(m, 0x20);
    outb(m, 0x20, 0x20);
    outb(m, 0xA0, 0x20);
    sd8(m, 0x1CE, 0);
    Ok(())
}

/// 0317 (fn 07)  start the music at tempo 125
fn music_start(m: &mut Machine) -> R {
    cli(m);
    les_di(m, 0x1BE)?;
    let di = m.cpu.di();
    es_wr8(m, di.wrapping_add(0x2B), 0x7D);
    let t = es_rd8(m, di.wrapping_add(0x2B)) as u16;
    m.cpu.set_ax(t);
    set_tempo(m)?;
    let di = m.cpu.di();
    es_wr8(m, di, 0);
    sti(m);
    Ok(())
}

/// 032F (fn 08)  stop the music: state stopped, its voices silenced, the
/// timer at tempo value FAh
fn music_stop(m: &mut Machine) -> R {
    cli(m);
    les_di(m, 0x1BE)?;
    let di = m.cpu.di();
    es_wr8(m, di, 1);
    m.cpu.set8(4, 2);
    silence_class(m)?;
    set_bl(m, 0xFA);
    timer_start(m)?;
    sti(m);
    Ok(())
}

/// 0344 (fn 09)  pause the music; AX != 0 also silences its voices
fn music_pause(m: &mut Machine) -> R {
    les_di(m, 0x1BE)?;
    let di = m.cpu.di();
    es_wr8(m, di, 2);
    if m.cpu.ax() != 0 {
        m.cpu.set8(4, 2);
        silence_class(m)?;
    }
    Ok(())
}

/// 0356 (fn 0Ah)  resume the music at the module's tempo
fn music_resume(m: &mut Machine) -> R {
    les_di(m, 0x1BE)?;
    let di = m.cpu.di();
    let t = es_rd8(m, di.wrapping_add(0x2B)) as u16;
    m.cpu.set_ax(t);
    set_tempo(m)?;
    let di = m.cpu.di();
    es_wr8(m, di, 0);
    Ok(())
}

/// 0367 (fn 1Ch)  stop everything: music stopped, music and effect voices
/// silenced, the timer at FAh
fn stop_all(m: &mut Machine) -> R {
    cli(m);
    les_di(m, 0x1BE)?;
    let di = m.cpu.di();
    es_wr8(m, di, 1);
    m.cpu.set8(4, 2);
    silence_class(m)?;
    m.cpu.set8(4, 1);
    silence_class(m)?;
    set_bl(m, 0xFA);
    timer_start(m)?;
    sti(m);
    Ok(())
}

/// 0384 (fn 05)  AX voices (status block +6, 1CAh), the GF1 told
fn set_voices(m: &mut Machine) -> R {
    cli(m);
    les_di(m, 0x1BE)?;
    let (di, ax) = (m.cpu.di(), m.cpu.ax());
    es_wr16(m, di.wrapping_add(6), ax);
    sd16(m, 0x1CA, ax);
    let cx = m.cpu.get16(ECX);
    m.cpu.set16(EBX, cx);
    active_voices(m)?;
    sti(m);
    Ok(())
}

/// 0397  start the card: reset, IRQ / DMA latches, full music and effect
/// volume, the timer at FAh, rate 44100 noted
fn start(m: &mut Machine) -> R {
    reset(m)?;
    latches(m)?;
    set_al(m, 0xFF);
    music_volume(m)?;
    set_al(m, 0xFF);
    sfx_volume(m)?;
    set_bl(m, 0xFA);
    timer_start(m)?;
    sd32(m, 0x16E, 0xAC44);
    Ok(())
}

/// 03B6  timer off, card reset
fn stop(m: &mut Machine) -> R {
    timer_stop(m)?;
    reset(m)
}

/// 03BD (fn 02) / 03C6 (fn 03)  mix control: line out on / off
fn output_on(m: &mut Machine) -> R {
    { let t = d32(m, 0x156); m.cpu.r[EDX] = t; }
    out_v(m, 0);
    Ok(())
}
fn output_off(m: &mut Machine) -> R {
    { let t = d32(m, 0x156); m.cpu.r[EDX] = t; }
    out_v(m, 2);
    Ok(())
}

// ---------------------------------------------------------------- voices

/// 04F0 (fn 0Bh)  a voice for class DL: of the free voices the one idle
/// longest (3D0h; the later one on a tie; FFh = idle for good, taken at
/// once). None free: CH as given (the caller's last voice). BL = the voice
/// (FFh none), marked busy with age 0.
fn voice_alloc(m: &mut Machine) -> R {
    cli(m);
    let mut cl = 0u8;
    let mut ch = m.cpu.get8(5);
    let n = d16(m, 0x1CA);
    m.cpu.set_ax(n);
    let mut b = 0u16;
    loop {
        if d8(m, b.wrapping_add(0x3F0)) == 0 && cl <= d8(m, b.wrapping_add(0x3D0)) {
            ch = b as u8;
            cl = d8(m, b.wrapping_add(0x3D0));
            if cl == 0xFF {
                break;
            }
        }
        b = b.wrapping_add(1);
        if b == n {
            break;
        }
    }
    m.cpu.set8(1, cl);
    m.cpu.set8(5, ch);
    m.cpu.r[EBX] = (b & 0xFF00) as u32 | ch as u32;
    if ch != 0xFF {
        let bxv = bx(m);
        let dl = m.cpu.get8(2);
        sd8(m, bxv.wrapping_add(0x3F0), dl);
        sd8(m, bxv.wrapping_add(0x3D0), 0);
    }
    sti(m);
    Ok(())
}

/// 0528 (fn 0Dh)  start voice AL at offset ECX into its sample: position
/// = start + ECX, then the voice mode (4B0h) written
fn voice_start(m: &mut Machine) -> R {
    let v = al(m);
    if v == 0xFF {
        return Ok(());
    }
    let ebp0 = m.cpu.r[EBP];
    m.cpu.r[EBP] = v as u32;
    cli(m);
    { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
    out_al(m);
    set_al(m, 0x0A);
    let s = d32(m, 0x410 + 4 * v as u16);
    m.cpu.r[EBX] = s.wrapping_add(m.cpu.r[ECX]);
    set_address(m)?;
    m.cpu.set_cx(1);
    delay(m)?;
    { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
    let mode = d8(m, 0x4B0 + v as u16);
    gf1(m, 0, mode);
    sti(m);
    m.cpu.r[EBP] = ebp0;
    Ok(())
}

/// 0567 (fn 0Eh)  play sample ECX (far record: +0 flags (bit 7 looped),
/// +2Dh DRAM address (-1 none), +33h last voice, +36h length, +3Ah / +3Eh
/// loop start / end, +42h flags (bits 0/1 -> voice flags 4/8), +43h pan,
/// +44h volume, +45h rate) on a voice of class DL: EAX = the voice or -1
fn sample_play(m: &mut Machine) -> R {
    let (es0, di0) = (m.cpu.sreg[ES], m.cpu.di());
    m.cpu.push16(&mut m.hw, es0);
    m.cpu.push16(&mut m.hw, di0);
    let ecx = m.cpu.r[ECX];
    m.cpu.r[EDI] = ecx;
    m.cpu.r[ECX] = ecx >> 16;
    lseg(m, ES, (ecx >> 16) as u16)?;
    let di = ecx as u16;
    let r = (|| -> R {
        if es_rd32(m, di.wrapping_add(0x2D)) == 0xFFFF_FFFF || es_rd32(m, di.wrapping_add(0x36)) == 0 {
            return Err(String::new());
        }
        let last = es_rd8(m, di.wrapping_add(0x33));
        m.cpu.set8(5, last);
        voice_alloc(m)?;
        cli(m);
        let v = m.cpu.get8(3);
        es_wr8(m, di.wrapping_add(0x33), v);
        if v == 0xFF {
            return Err(String::new());
        }
        m.cpu.r[EBX] = v as u32;
        let a = es_rd32(m, di.wrapping_add(0x2D));
        m.cpu.r[EAX] = a;
        sd32(m, 0x410 + 4 * v as u16, a);
        { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
        out_v(m, v);
        { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
        gf1(m, 0, 3);
        gf1(m, 0x0D, 3);
        // position, loop start, end
        set_al(m, 0x0A);
        { let t = es_rd32(m, di.wrapping_add(0x2D)); m.cpu.r[EBX] = t; }
        set_address(m)?;
        m.cpu.set_cx(1);
        delay(m)?;
        set_al(m, 2);
        { let t = es_rd32(m, di.wrapping_add(0x2D)).wrapping_add(es_rd32(m, di.wrapping_add(0x3A))); m.cpu.r[EBX] = t; }
        set_address(m)?;
        m.cpu.set_cx(1);
        delay(m)?;
        set_al(m, 4);
        let mut e = es_rd32(m, di.wrapping_add(0x2D)).wrapping_sub(1);
        e = e.wrapping_add(if es_rd8(m, di) & 0x80 == 0 { es_rd32(m, di.wrapping_add(0x36)) } else { es_rd32(m, di.wrapping_add(0x3E)) });
        m.cpu.r[EBX] = e;
        set_address(m)?;
        m.cpu.set_cx(1);
        delay(m)?;
        let v = es_rd8(m, di.wrapping_add(0x33));
        set_al(m, v);
        { let t = es_rd32(m, di.wrapping_add(0x45)); m.cpu.r[ECX] = t; }
        voice_freq(m)?;
        cli(m);
        let v = es_rd8(m, di.wrapping_add(0x33)) as u16;
        m.cpu.set16(EBX, v);
        let f42 = es_rd8(m, di.wrapping_add(0x42));
        let mut fl = d8(m, v + 0x4D0);
        fl = if f42 & 1 == 0 { fl & 0xFB } else { fl | 4 };
        sd8(m, v + 0x4D0, fl);
        fl = if f42 & 2 == 0 { fl & 0xF7 } else { fl | 8 };
        sd8(m, v + 0x4D0, fl);
        set_al(m, v as u8);
        let pan = es_rd8(m, di.wrapping_add(0x43));
        m.cpu.set8(1, pan);
        voice_pan(m)?;
        cli(m);
        let mode = if es_rd8(m, di) & 0x80 != 0 { 8 } else { 0 };
        set_al(m, mode);
        let v = es_rd8(m, di.wrapping_add(0x33)) as u16;
        m.cpu.set16(EBX, v);
        sd8(m, v + 0x4B0, mode);
        set_al(m, v as u8);
        let vol = es_rd8(m, di.wrapping_add(0x44));
        m.cpu.set8(1, vol);
        voice_volume(m)?;
        m.cpu.r[EAX] = es_rd8(m, di.wrapping_add(0x33)) as u32;
        Ok(())
    })();
    match r {
        Ok(()) => {}
        Err(e) if e.is_empty() => m.cpu.r[EAX] = 0xFFFF_FFFF,
        Err(e) => return Err(e),
    }
    sti(m);
    let d = m.cpu.pop16(&mut m.hw);
    m.cpu.set_di(d);
    let es = m.cpu.pop16(&mut m.hw);
    lseg(m, ES, es)
}

/// 068F (fn 0Ch)  play sample ECX and start it at offset EAX
fn sample_play_at(m: &mut Machine) -> R {
    let off = m.cpu.r[EAX];
    sd32(m, 0x68B, off);
    sample_play(m)?;
    let v = m.cpu.r[EAX];
    { let t = d32(m, 0x68B); m.cpu.r[ECX] = t; }
    voice_start(m)?;
    m.cpu.r[EAX] = v;
    Ok(())
}

/// 06A3 (fn 0Fh)  stop voice AL: free, volume ramped to silence, voice
/// stopped
fn voice_stop(m: &mut Machine) -> R {
    let v = al(m);
    if v == 0xFF {
        return Ok(());
    }
    m.cpu.set16(EBX, v as u16);
    sd8(m, 0x3F0 + v as u16, 0);
    sd8(m, 0x3D0 + v as u16, 0);
    cli(m);
    { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
    out_al(m);
    m.cpu.set_ax(0x400);
    volume_ramp(m)?;
    cli(m);
    { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
    out_v(m, 0);
    dl_add(m, 2);
    out_v(m, 3);
    sti(m);
    Ok(())
}

/// 06D0 (fn 10h)  voice AL's volume = CL, scaled by its class's volume
/// (1CCh music, 1CDh effects) and ramped to through the volume table
fn voice_volume(m: &mut Machine) -> R {
    let (v, c) = (al(m), m.cpu.cl());
    if c == 0xFF || v == 0xFF {
        return Ok(());
    }
    m.cpu.set16(EBP, v as u16);
    sd8(m, 0x490 + v as u16, c);
    m.cpu.set8(1, v);
    let scale = if d8(m, 0x3F0 + v as u16) == 2 { d8(m, 0x1CC) } else { d8(m, 0x1CD) };
    let mut ax = c as u16 * scale as u16;
    ax &= 0x7FFF;
    m.cpu.set_ax(ax);
    cli(m);
    let cx = m.cpu.get16(ECX);
    m.cpu.set_cx(1);
    delay(m)?;
    m.cpu.set_cx(cx);
    { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
    set_al(m, v);
    out_al(m);
    let ah = (((ax >> 8) as u8).wrapping_add(1)) >> 1;
    m.cpu.set8(4, ah);
    m.cpu.r[EBP] = ah as u32;
    let t = d16(m, 0xE5E + 2 * ah as u16);
    m.cpu.set_ax(t);
    volume_ramp(m)?;
    sti(m);
    Ok(())
}

/// 071E (fn 11h)  voice AL's panning from CL (signed, >> 4, + 8), or 7
/// (centre) when its flag 8 is set
fn voice_pan(m: &mut Machine) -> R {
    let v = al(m);
    if v == 0xFF {
        return Ok(());
    }
    cli(m);
    m.cpu.set16(EBX, v as u16);
    { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
    out_al(m);
    dl_add(m, 1);
    out_v(m, 0x0C);
    dl_add(m, 2);
    let p = if d8(m, 0x4D0 + v as u16) & 8 != 0 { 7 } else { ((m.cpu.cl() as i8) >> 4).wrapping_add(8) as u8 };
    out_v(m, p);
    sti(m);
    Ok(())
}

/// 074A (fn 12h)  upload sample ECX (far record) from EAX (far) into the
/// card's DRAM at its +2Dh: a record with flag bit 3 is converted first
/// (bytes ^ 80h, the bit cleared)
fn sample_upload(m: &mut Machine) -> R {
    let ecx0 = m.cpu.r[ECX];
    m.cpu.push32(&mut m.hw, ecx0);
    m.cpu.r[EBX] = ecx0;
    m.cpu.r[ECX] = ecx0 >> 16;
    lseg(m, ES, (ecx0 >> 16) as u16)?;
    let rb = ecx0 as u16;
    if es_rd8(m, rb) & 8 != 0 {
        let eax = m.cpu.r[EAX];
        m.cpu.push32(&mut m.hw, eax);
        let mut n = es_rd32(m, rb.wrapping_add(0x36));
        if n == 0 {
            return Err("gus_sample_upload: empty sample (original: 4G-byte loop)".into());
        }
        let f = es_rd8(m, rb) & 0xF7;
        es_wr8(m, rb, f);
        let mut si = eax as u16;
        let mut ax = (eax >> 16) as u16;
        lseg(m, ES, ax)?;
        loop {
            let b = es_rd8(m, si) ^ 0x80;
            es_wr8(m, si, b);
            let (s, c) = si.overflowing_add(1);
            si = s;
            if c {
                ax = ax.wrapping_add(d16(m, 0x748));
                lseg(m, ES, ax)?;
            }
            n = n.wrapping_sub(1);
            if n == 0 {
                break;
            }
        }
        m.cpu.r[ECX] = 0;
        m.cpu.set_si(si);
        m.cpu.r[EAX] = m.cpu.pop32(&mut m.hw);
    }
    let ecx = m.cpu.pop32(&mut m.hw);
    m.cpu.r[EBX] = ecx;
    m.cpu.r[ECX] = ecx >> 16;
    lseg(m, ES, (ecx >> 16) as u16)?;
    let rb = ecx as u16;
    { let t = es_rd32(m, rb.wrapping_add(0x36)); m.cpu.r[ECX] = t; }
    let si = es_rd16(m, rb.wrapping_add(0x2F));
    m.cpu.set_si(si);
    let di = es_rd16(m, rb.wrapping_add(0x2D));
    m.cpu.set_di(di);
    let eax = m.cpu.r[EAX];
    m.cpu.set16(EBX, eax as u16);
    m.cpu.r[EAX] = eax >> 16;
    lseg(m, ES, (eax >> 16) as u16)?;
    upload(m)
}

/// 07A8 (fn 1Dh)  read EDI bytes of sample ECX (far record) at offset EDX
/// from DRAM into EAX (far; the original also adds the selector to the
/// DRAM address)
fn sample_download(m: &mut Machine) -> R {
    let ecx = m.cpu.r[ECX];
    m.cpu.r[EBX] = ecx;
    m.cpu.r[ECX] = ecx >> 16;
    lseg(m, ES, (ecx >> 16) as u16)?;
    let a = es_rd32(m, ecx as u16 + 0x2D).wrapping_add(m.cpu.r[EDX]);
    m.cpu.r[ESI] = a;
    m.cpu.r[ECX] = m.cpu.r[EDI];
    let eax = m.cpu.r[EAX];
    m.cpu.set16(EBX, eax as u16);
    m.cpu.r[EAX] = eax >> 16;
    lseg(m, ES, (eax >> 16) as u16)?;
    download(m)
}

/// 07C9 (fn 13h)  AL = 1 while voice AL plays (control bit 0 clear)
fn voice_playing(m: &mut Machine) -> R {
    let v = al(m);
    if v == 0xFF {
        return Ok(());
    }
    cli(m);
    { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
    out_al(m);
    let d = dx(m).wrapping_add(1);
    m.cpu.set_dx(d);
    out_v(m, 0x80);
    dl_add(m, 2);
    in_al(m);
    sti(m);
    let r = (al(m) & 1) ^ 1;
    set_al(m, r);
    Ok(())
}

/// 07E1 (fn 14h)  voice AL plays at ECX Hz (frequency control register)
fn voice_freq(m: &mut Machine) -> R {
    if m.cpu.r[ECX] == 0 || al(m) == 0xFF {
        return Ok(());
    }
    cli(m);
    { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
    out_al(m);
    let d = dx(m).wrapping_add(1);
    m.cpu.set_dx(d);
    let cx = m.cpu.get16(ECX);
    m.cpu.set_ax(cx);
    freq_control(m)?;
    let fc = m.cpu.ax();
    m.cpu.set16(EBX, fc);
    { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
    out_v(m, 1);
    dl_add(m, 1);
    m.cpu.set_ax(fc);
    out_ax(m);
    sti(m);
    Ok(())
}

/// 08E6 (fn 06)  tempo AX (BPM, 20h..FFh): timer 2 value from the table
fn set_tempo(m: &mut Machine) -> R {
    let ax = m.cpu.ax().wrapping_sub(0x20);
    m.cpu.set_ax(ax);
    m.cpu.set16(EBX, ax);
    let t = c8(m, ax.wrapping_add(0x806));
    set_bl(m, t);
    timer_start(m)
}

/// 08F4 (fn 1Ah) / 091C (fn 1Bh)  music / effect volume AL: status block
/// +1 / +2, 1CCh / 1CDh, and every voice of that class re-set
fn class_volume(m: &mut Machine, slot: u16, keep: u16, class: u8) -> R {
    cli(m);
    les_di(m, 0x1BE)?;
    let (di, a) = (m.cpu.di(), al(m));
    es_wr8(m, di.wrapping_add(slot), a);
    sd8(m, keep, a);
    for b in 0..0x20u16 {
        m.cpu.set16(EBX, b);
        if d8(m, b + 0x3F0) == class {
            set_al(m, b as u8);
            let c = d8(m, b + 0x490);
            m.cpu.set8(1, c);
            voice_volume(m)?;
        }
    }
    m.cpu.set16(EBX, 0x20);
    sti(m);
    Ok(())
}
fn music_volume(m: &mut Machine) -> R {
    class_volume(m, 1, 0x1CC, 2)
}
fn sfx_volume(m: &mut Machine) -> R {
    class_volume(m, 2, 0x1CD, 1)
}

// ---------------------------------------------------------------- card

/// 0946  settle delay: 7 reads of port 300h per CX (nothing there; the
/// emulated card needs no settling), CX = 0
fn delay(m: &mut Machine) -> R {
    m.cpu.set_cx(0);
    Ok(())
}

/// 0957  reset the GF1 and check it (register 0Eh = CEh reads back at the
/// select port; CF set if not), clear DMA / timer / sampling control, set
/// the active voices, clear pending IRQs, stop every voice (and its
/// ramp, rate 3Fh, volume 0), run with DAC and IRQs on; interrupts off
fn reset(m: &mut Machine) -> R {
    cli(m);
    let p = d16(m, 0xCEA);
    m.cpu.set16(EBX, p);
    m.cpu.set_dx(p);
    gf1(m, 0x4C, 0);
    m.cpu.set_cx(10);
    delay(m)?;
    gf1(m, 0x4C, 1);
    m.cpu.set_cx(10);
    delay(m)?;
    gf1(m, 0x0E, 0xCE);
    in_al(m);
    if al(m) != 0xCE {
        m.cpu.setf(CF, true);
        return Ok(());
    }
    let c = d16(m, 0xCEE);
    m.cpu.set_cx(c);
    gf1(m, 0x41, 0);
    gf1(m, 0x45, 0);
    gf1(m, 0x49, 0);
    active_voices(m)?;
    cli(m);
    let (p, c) = (d16(m, 0xCEA), d16(m, 0xCEE));
    m.cpu.set16(EBX, p);
    m.cpu.set_cx(c);
    clear_irqs(m)?;
    m.cpu.set_cx(0x20);
    let mut b = 0u16;
    let mut cx = 0x20u16;
    loop {
        { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
        out_v(m, b as u8);
        let d = dx(m).wrapping_add(1);
        m.cpu.set_dx(d);
        gf1(m, 0, 3);
        gf1(m, 0x0D, 3);
        gf1(m, 0x06, 0x3F);
        m.cpu.set_si(cx);
        out_v(m, 9);
        dl_add(m, 1);
        m.cpu.set_ax(0);
        out_ax(m);
        dl_sub(m, 1);
        b = b.wrapping_add(1);
        cx = cx.wrapping_sub(1);
        if cx == 0 {
            break;
        }
    }
    m.cpu.set_cx(0);
    let (p, c) = (d16(m, 0xCEA), d16(m, 0xCEE));
    m.cpu.set16(EBX, p);
    m.cpu.set_cx(c);
    clear_irqs(m)?;
    m.cpu.set_dx(p);
    out_v(m, 0x4C);
    m.cpu.set_dx(c);
    out_v(m, 7);
    m.cpu.setf(CF, false);
    cli(m);
    Ok(())
}

/// 0A2E  the GF1's active voices = [1CAh] (at least 14), and the rate
/// divisor F46h for that count
fn active_voices(m: &mut Machine) -> R {
    let mut n = d16(m, 0x1CA) as u32;
    if n < 0x0E {
        n = 0x0E;
    }
    cli(m);
    { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
    out_v(m, 0x0E);
    dl_add(m, 2);
    out_v(m, (n as u8).wrapping_sub(1) | 0xC0);
    let i = (n & 0xFF00) | (n as u8).wrapping_sub(0x0E) as u32;
    let d = d16(m, (i * 2 + 0xF48) as u16);
    m.cpu.r[EBX] = d as u32;
    sd16(m, 0xF46, d);
    sti(m);
    Ok(())
}

/// 0A65  read away pending IRQs: status port, DMA control (41h),
/// sampling control (49h), IRQ source (8Fh); BX = select, CX = data high
fn clear_irqs(m: &mut Machine) -> R {
    { let t = d16(m, 0xCF0); m.cpu.set_dx(t); }
    in_al(m);
    let (b, c) = (bx(m), m.cpu.get16(ECX));
    for r in [0x41u8, 0x49, 0x8F] {
        m.cpu.set_dx(b);
        out_v(m, r);
        m.cpu.set_dx(c);
        in_al(m);
    }
    Ok(())
}

/// 0A9B  IRQ and DMA latches from the set-up (tables A83h by IRQ, A93h by
/// DMA channel; the same number for both -> bit 40h), as the GUS SDK
/// sequence: mix control, then the DMA and IRQ control registers twice
fn latches(m: &mut Machine) -> R {
    cli(m);
    let irq = d32(m, 0x15A);
    m.cpu.r[EBX] = irq;
    let mut cl = d8(m, (irq as u16).wrapping_add(0xA83));
    if irq == d32(m, 0x15E) {
        cl |= 0x40;
    } else {
        let midi = d32(m, 0x15E);
        m.cpu.r[EBX] = midi;
        let dl = d8(m, (midi as u16).wrapping_add(0xA83)) << 3;
        m.cpu.set8(2, dl);
        cl |= dl;
    }
    m.cpu.set8(1, cl);
    let dma = d32(m, 0x16A);
    m.cpu.r[EBX] = dma;
    let mut a = d8(m, (dma as u16).wrapping_add(0xA93));
    if dma == d32(m, 0x166) {
        a |= 0x40;
    } else {
        let p = d32(m, 0x166);
        m.cpu.r[EBX] = p;
        let dl = d8(m, (p as u16).wrapping_add(0xA93)) << 3;
        m.cpu.set8(2, dl);
        a |= dl;
    }
    set_bl(m, a);
    { let t = d32(m, 0x156); m.cpu.r[EDX] = t; }
    dl_add(m, 0x0F);
    out_v(m, 5);
    dl_sub(m, 0x0F);
    out_v(m, 0);
    dl_add(m, 0x0B);
    out_al(m);
    dl_add(m, 4);
    out_al(m);
    dl_sub(m, 0x0F);
    out_v(m, 0);
    dl_add(m, 0x0B);
    out_v(m, a | 0x80);
    dl_sub(m, 0x0B);
    out_v(m, 0x40);
    dl_add(m, 0x0B);
    out_v(m, cl);
    dl_sub(m, 0x0B);
    out_v(m, 0);
    dl_add(m, 0x0B);
    out_v(m, a);
    dl_sub(m, 0x0B);
    out_v(m, 0x40);
    dl_add(m, 0x0B);
    out_v(m, cl);
    dl_sub(m, 0x0B);
    { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
    out_v(m, 0);
    { let t = d32(m, 0x156); m.cpu.r[EDX] = t; }
    out_v(m, 9);
    { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
    out_v(m, 0);
    sti(m);
    Ok(())
}

/// 0B4D  size the DRAM in 1K steps (AAh written and read back, until the
/// write shows at 0 or does not stick; at most 1 MB): ECX and B49h = the
/// size; ECX = 0 (B49h untouched) when the first byte does not answer
fn dram_size(m: &mut Machine) -> R {
    cli(m);
    m.cpu.r[ESI] = 0;
    set_al(m, 0xAA);
    poke8(m)?;
    peek8(m)?;
    if al(m) != 0xAA {
        m.cpu.r[ECX] = 0;
        sti(m);
        return Ok(());
    }
    set_al(m, 0);
    poke8(m)?;
    let mut n: u32 = 1;
    loop {
        if (n as i32) >= 0x400 {
            break;
        }
        m.cpu.r[ECX] = n;
        m.cpu.r[ESI] = 0;
        peek8(m)?;
        if al(m) != 0 {
            break;
        }
        m.cpu.r[ESI] = n << 10;
        set_al(m, 0xAA);
        poke8(m)?;
        peek8(m)?;
        if al(m) != 0xAA {
            break;
        }
        n += 1;
    }
    sti(m);
    m.cpu.r[ECX] = n << 10;
    sd32(m, 0xB49, n << 10);
    Ok(())
}

/// 0BA2  DRAM address bits 16..19 = SI (register 44h)
fn dram_hi(m: &mut Machine) -> R {
    { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
    out_v(m, 0x44);
    dl_add(m, 2);
    let si = m.cpu.si();
    m.cpu.set_ax(si);
    out_al(m);
    Ok(())
}

/// 0BB1  DRAM address bits 0..15 = DI (register 43h); DX = the DRAM port
fn dram_lo(m: &mut Machine) -> R {
    { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
    out_v(m, 0x43);
    dl_add(m, 1);
    let di = m.cpu.di();
    m.cpu.set_ax(di);
    out_ax(m);
    dl_add(m, 3);
    Ok(())
}

/// 0BC1  DRAM dword at ESI = EBX (EBX ends 0; the address steps in DI only)
fn poke32(m: &mut Machine) -> R {
    let saved = [m.cpu.r[EDX], m.cpu.r[ECX], m.cpu.r[EAX], m.cpu.r[ESI], m.cpu.r[EDI]];
    for &v in &saved {
        m.cpu.push32(&mut m.hw, v);
    }
    let esi = m.cpu.r[ESI];
    m.cpu.set_di(esi as u16);
    m.cpu.r[ESI] = esi >> 16;
    dram_hi(m)?;
    for _ in 0..4 {
        dram_lo(m)?;
        let b = bx(m) as u8;
        out_v(m, b);
        let di = m.cpu.di().wrapping_add(1);
        m.cpu.set_di(di);
        m.cpu.r[EBX] >>= 8;
    }
    m.cpu.set_cx(0);
    sti(m);
    for _ in 0..5 {
        m.cpu.pop32(&mut m.hw);
    }
    m.cpu.r[EDX] = saved[0];
    m.cpu.r[ECX] = saved[1];
    m.cpu.r[EAX] = saved[2];
    m.cpu.r[ESI] = saved[3];
    m.cpu.r[EDI] = saved[4];
    Ok(())
}

/// 0BF0  EBX = the DRAM dword at ESI
fn peek32(m: &mut Machine) -> R {
    let saved = [m.cpu.r[EDX], m.cpu.r[ECX], m.cpu.r[EAX], m.cpu.r[ESI], m.cpu.r[EDI]];
    for &v in &saved {
        m.cpu.push32(&mut m.hw, v);
    }
    let esi = m.cpu.r[ESI];
    m.cpu.set_di(esi as u16);
    m.cpu.r[ESI] = esi >> 16;
    dram_hi(m)?;
    let di = m.cpu.di().wrapping_add(3);
    m.cpu.set_di(di);
    for _ in 0..4 {
        dram_lo(m)?;
        in_al(m);
        let b = al(m);
        m.cpu.r[EBX] = m.cpu.r[EBX] << 8 | b as u32;
        let di = m.cpu.di().wrapping_sub(1);
        m.cpu.set_di(di);
    }
    sti(m);
    for _ in 0..5 {
        m.cpu.pop32(&mut m.hw);
    }
    m.cpu.r[EDX] = saved[0];
    m.cpu.r[ECX] = saved[1];
    m.cpu.r[EAX] = saved[2];
    m.cpu.r[ESI] = saved[3];
    m.cpu.r[EDI] = saved[4];
    Ok(())
}

/// 0C22  DRAM byte at ESI = AL (interrupts on after)
fn poke8(m: &mut Machine) -> R {
    let esi = m.cpu.r[ESI];
    m.cpu.push32(&mut m.hw, esi);
    m.cpu.set_di(esi as u16);
    m.cpu.r[ESI] = esi >> 16;
    let v = al(m);
    set_bl(m, v);
    dram_hi(m)?;
    dram_lo(m)?;
    out_v(m, v);
    m.cpu.r[ESI] = m.cpu.pop32(&mut m.hw);
    sti(m);
    Ok(())
}

/// 0C39  AL = the DRAM byte at ESI
fn peek8(m: &mut Machine) -> R {
    let esi = m.cpu.r[ESI];
    m.cpu.push32(&mut m.hw, esi);
    m.cpu.set_di(esi as u16);
    m.cpu.r[ESI] = esi >> 16;
    dram_hi(m)?;
    dram_lo(m)?;
    in_al(m);
    m.cpu.r[ESI] = m.cpu.pop32(&mut m.hw);
    Ok(())
}

/// 0C4B (far)  ECX bytes from ES:BX (the selector stepping by [748h] when
/// the offset wraps) into DRAM at SI:DI
fn upload(m: &mut Machine) -> R {
    cli(m);
    { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
    out_v(m, 0x44);
    dl_add(m, 2);
    let si = m.cpu.si();
    m.cpu.set_ax(si);
    out_al(m);
    dl_sub(m, 2);
    loop {
        out_v(m, 0x43);
        dl_add(m, 1);
        let di = m.cpu.di();
        m.cpu.set_ax(di);
        out_ax(m);
        dl_sub(m, 1);
        dl_add(m, 4);
        let b = es_rd8(m, bx(m));
        set_al(m, b);
        out_al(m);
        dl_sub(m, 4);
        let (nb, c) = bx(m).overflowing_add(1);
        m.cpu.set16(EBX, nb);
        if c {
            let a = m.cpu.sreg[ES].wrapping_add(d16(m, 0x748));
            m.cpu.set_ax(a);
            lseg(m, ES, a)?;
        }
        let (nd, c) = m.cpu.di().overflowing_add(1);
        m.cpu.set_di(nd);
        if c {
            let s = m.cpu.si().wrapping_add(1);
            m.cpu.set_si(s);
            out_v(m, 0x44);
            dl_add(m, 2);
            m.cpu.set_ax(s);
            out_al(m);
            dl_sub(m, 2);
        }
        m.cpu.r[ECX] = m.cpu.r[ECX].wrapping_sub(1);
        if m.cpu.r[ECX] == 0 {
            break;
        }
    }
    sti(m);
    Ok(())
}

/// 0C95 (far)  ECX bytes from DRAM at ESI + EAX into ES:BX
fn download(m: &mut Machine) -> R {
    cli(m);
    let esi = m.cpu.r[ESI].wrapping_add(m.cpu.r[EAX]);
    m.cpu.set_di(esi as u16);
    m.cpu.r[ESI] = esi >> 16;
    { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
    out_v(m, 0x44);
    dl_add(m, 2);
    let si = m.cpu.si();
    m.cpu.set_ax(si);
    out_al(m);
    dl_sub(m, 2);
    loop {
        out_v(m, 0x43);
        dl_add(m, 1);
        let di = m.cpu.di();
        m.cpu.set_ax(di);
        out_ax(m);
        dl_sub(m, 1);
        dl_add(m, 4);
        in_al(m);
        let (b, v) = (bx(m), al(m));
        es_wr8(m, b, v);
        dl_sub(m, 4);
        let (nb, c) = b.overflowing_add(1);
        m.cpu.set16(EBX, nb);
        if c {
            let a = m.cpu.sreg[ES].wrapping_add(d16(m, 0x748));
            m.cpu.set_ax(a);
            lseg(m, ES, a)?;
        }
        let (nd, c) = m.cpu.di().overflowing_add(1);
        m.cpu.set_di(nd);
        if c {
            let s = m.cpu.si().wrapping_add(1);
            m.cpu.set_si(s);
            out_v(m, 0x44);
            dl_add(m, 2);
            m.cpu.set_ax(s);
            out_al(m);
            dl_sub(m, 2);
        }
        m.cpu.r[ECX] = m.cpu.r[ECX].wrapping_sub(1);
        if m.cpu.r[ECX] == 0 {
            break;
        }
    }
    sti(m);
    Ok(())
}

/// 0CF8  the GF1 port addresses from the base [156h], then reset (CF set:
/// no card)
fn detect(m: &mut Machine) -> R {
    let base = d32(m, 0x156);
    m.cpu.r[EDX] = base;
    let p = (base as u16).wrapping_add(0x102);
    m.cpu.set_dx(p);
    sd16(m, 0xCE8, p);
    dl_add(m, 1);
    let p = dx(m);
    sd16(m, 0xCEA, p);
    dl_add(m, 1);
    let p = dx(m);
    sd16(m, 0xCEC, p);
    dl_add(m, 1);
    let p = dx(m);
    sd16(m, 0xCEE, p);
    m.cpu.r[EDX] = base;
    dl_add(m, 6);
    let p = dx(m);
    sd16(m, 0xCF0, p);
    dl_add(m, 2);
    let p = dx(m);
    sd16(m, 0xCF2, p);
    dl_add(m, 1);
    let p = dx(m);
    sd16(m, 0xCF4, p);
    reset(m)
}

/// 0D34  timer 2 = BL and running with its IRQ (register 45h bit 3, the
/// AdLib-style mask bit 1)
fn timer_start(m: &mut Machine) -> R {
    let ds0 = m.cpu.sreg[DS];
    let d = drv_data(m);
    m.cpu.set_ax(d);
    lseg(m, DS, d)?;
    cli(m);
    let v = d8(m, 0xCF6) | 8;
    sd8(m, 0xCF6, v);
    let w = d8(m, 0xCF7) | 2;
    sd8(m, 0xCF7, w);
    let p = d16(m, 0xCEA);
    m.cpu.set_dx(p);
    out_v(m, 0x47);
    m.cpu.set_dx(p.wrapping_add(2));
    let b = bx(m) as u8;
    out_v(m, b);
    m.cpu.set_dx(p);
    out_v(m, 0x45);
    m.cpu.set_dx(p.wrapping_add(2));
    out_v(m, v);
    let t = d16(m, 0xCF2);
    m.cpu.set_dx(t);
    out_v(m, 4);
    m.cpu.set_dx(t.wrapping_add(1));
    out_v(m, w);
    sti(m);
    lseg(m, DS, ds0)
}

/// 0D6F  timer 2 IRQ off (register 45h bit 3; the mask bit cleared in the
/// copy only)
fn timer_stop(m: &mut Machine) -> R {
    cli(m);
    let v = d8(m, 0xCF6) & 0xF7;
    sd8(m, 0xCF6, v);
    let w = d8(m, 0xCF7) & 0xFD;
    sd8(m, 0xCF7, w);
    { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
    out_v(m, 0x45);
    dl_add(m, 2);
    out_v(m, v);
    sti(m);
    Ok(())
}

/// 0D8C  the card's interrupt: EOI first; then while the status port
/// shows anything: on timer 2 (bit 3) re-arm it, age every voice (3D0h,
/// up to FFh) and, unless the music is stopped or paused, run the line
/// processor's tick (far [1C2h]); a tick that ends the song (AL != 0)
/// silences the music voices
fn irq(m: &mut Machine) -> R {
    let ds0 = m.cpu.sreg[DS];
    m.cpu.push16(&mut m.hw, ds0);
    let ax0 = m.cpu.ax();
    m.cpu.push16(&mut m.hw, ax0);
    let d = drv_data(m);
    m.cpu.set_ax(d);
    lseg(m, DS, d)?;
    set_al(m, 0x20);
    outb(m, 0x20, 0x20);
    if c16(m, 0x15A) as u32 | (c16(m, 0x15C) as u32) << 16 > 7 {
        outb(m, 0xA0, 0x20);
    }
    m.cpu.pop16(&mut m.hw);
    m.cpu.set_ax(ax0);
    let regs: [u32; 8] = std::array::from_fn(|i| m.cpu.r[i]);
    for v in regs {
        m.cpu.push32(&mut m.hw, v);
    }
    let es0 = m.cpu.sreg[ES];
    m.cpu.push16(&mut m.hw, es0);
    loop {
        { let t = d16(m, 0xCF0); m.cpu.set_dx(t); }
        in_al(m);
        let s = al(m);
        if s == 0 {
            break;
        }
        sd8(m, 0xD8A, s);
        if s & 8 == 0 {
            continue;
        }
        cli(m);
        { let t = d16(m, 0xCEA); m.cpu.set_dx(t); }
        let r = d8(m, 0xCF6);
        gf1(m, 0x45, r & 0xF7);
        out_v(m, 0x45);
        dl_add(m, 2);
        out_v(m, r);
        let n = d16(m, 0x1CA);
        let end = n.wrapping_add(0x3D0);
        m.cpu.set_cx(end);
        let mut di = 0x3D0u16;
        loop {
            let a = d8(m, di);
            if a != 0xFF {
                sd8(m, di, a.wrapping_add(1));
            }
            di = di.wrapping_add(1);
            if di == end {
                break;
            }
        }
        m.cpu.set_di(di);
        let (bo, bs) = (d16(m, 0x1BE), d16(m, 0x1C0));
        lseg(m, ES, bs)?;
        m.cpu.set16(EBX, bo);
        let st = es_rd8(m, bo);
        if st == 1 || st == 2 {
            continue;
        }
        let (to, ts) = (d16(m, 0x1C2), d16(m, 0x1C4));
        super::call_far(m, ts, to)?;
        if al(m) != 0 {
            m.cpu.set8(4, 2);
            silence_class(m)?;
        }
    }
    let es = m.cpu.pop16(&mut m.hw);
    lseg(m, ES, es)?;
    let mut v = [0u32; 8];
    for i in (0..8).rev() {
        v[i] = m.cpu.pop32(&mut m.hw);
    }
    for i in 0..8 {
        if i != 4 {
            m.cpu.r[i] = v[i];
        }
    }
    let ds = m.cpu.pop16(&mut m.hw);
    lseg(m, DS, ds)
}

/// 0E11  silence every voice of class AH (free, age 0, volume ramped to
/// silence); for music (2) the line processor's channel records (status
/// block +4 of them, far [+58h], 24h bytes each) also get byte +8 = FFh
fn silence_class(m: &mut Machine) -> R {
    cli(m);
    m.cpu.set16(EBX, 0);
    les_di(m, 0x1BE)?;
    let di = m.cpu.di();
    let n = es_rd16(m, di.wrapping_add(4));
    m.cpu.set_cx(n);
    if n == 0 {
        sti(m);
        return Ok(());
    }
    let ah = m.cpu.ah();
    if ah == 2 {
        let (co, cs) = (es_rd16(m, di.wrapping_add(0x58)), es_rd16(m, di.wrapping_add(0x5A)));
        lseg(m, ES, cs)?;
        let mut d = co;
        for _ in 0..n {
            es_wr8(m, d.wrapping_add(8), 0xFF);
            d = d.wrapping_add(0x24);
        }
        m.cpu.set_di(d);
        m.cpu.set_cx(0);
    }
    let mut b = 0u16;
    loop {
        if d8(m, b.wrapping_add(0x3F0)) == ah {
            sd8(m, b.wrapping_add(0x3D0), 0);
            sd8(m, b.wrapping_add(0x3F0), 0);
            { let t = d16(m, 0xCE8); m.cpu.set_dx(t); }
            set_al(m, b as u8);
            out_al(m);
            let ax = m.cpu.ax();
            m.cpu.set_ax(0x400);
            volume_ramp(m)?;
            m.cpu.set_ax(ax);
        }
        b = b.wrapping_add(1);
        m.cpu.set16(EBX, b);
        if b == d16(m, 0x1CA) {
            break;
        }
    }
    sti(m);
    Ok(())
}

/// 0EE0  ramp the selected voice's volume to AX (high byte compared): the
/// ramp stopped, the current volume read; if the high bytes differ, a ramp
/// from the lower to the higher (direction bit 40h when going down) is
/// started, twice
fn volume_ramp(m: &mut Machine) -> R {
    cli(m);
    let t = m.cpu.ax();
    m.cpu.set16(EBX, t);
    let p = c16(m, 0xCEA);
    m.cpu.set_dx(p);
    gf1(m, 0x0D, 3);
    out_v(m, 0x89);
    dl_add(m, 1);
    let ic = m.cpu.icount;
    let cur = m.hw.port_in(dx(m), 16, ic) as u16;
    m.cpu.set_ax(cur);
    m.cpu.set8(1, 0);
    if (cur >> 8) as u8 == (t >> 8) as u8 {
        sti(m);
        return Ok(());
    }
    let mut cl = 0u8;
    let (mut a, mut b) = (cur, t);
    if (cur >> 8) as u8 > (t >> 8) as u8 {
        std::mem::swap(&mut a, &mut b);
        cl = 0x40;
    }
    m.cpu.set_ax(a);
    m.cpu.set16(EBX, b);
    m.cpu.set8(1, cl);
    let p = c16(m, 0xCEA);
    m.cpu.set_dx(p);
    gf1(m, 7, (a >> 8) as u8);
    gf1(m, 8, (b >> 8) as u8);
    set_bl(m, cl);
    gf1(m, 0x0D, cl);
    m.cpu.set_cx(1);
    delay(m)?;
    gf1(m, 0x0D, cl);
    sti(m);
    Ok(())
}

/// 0F6E  AX = the GF1 frequency control for AX Hz at the current rate
/// divisor F46h: ((Hz << 9) + div / 2) / div, << 1
fn freq_control(m: &mut Machine) -> R {
    let hz = m.cpu.ax() as u32;
    let div = c16(m, 0xF46) as u32;
    m.cpu.r[EBX] = div;
    m.cpu.r[ECX] = div >> 1;
    let eax = (hz << 9).wrapping_add(div >> 1);
    m.cpu.r[EDX] = m.cpu.r[EDX] << 16 | eax >> 16;
    if div == 0 {
        return Err("gus_freq_control: divide by zero (original: #DE)".into());
    }
    let q = eax / div;
    if q > 0xFFFF {
        return Err("gus_freq_control: divide overflow (original: #DE)".into());
    }
    let r = eax % div;
    m.cpu.set_dx(r as u16);
    m.cpu.r[EAX] = (eax & 0xFFFF_0000) | ((q as u16) << 1) as u32;
    Ok(())
}

/// 0F90  voice address register pair AL / AL+1 = EBX (DRAM address: bits
/// 7.. in the first, << 9 in the second); interrupts stay off
fn set_address(m: &mut Machine) -> R {
    cli(m);
    let ebx = m.cpu.r[EBX];
    m.cpu.r[ECX] = ebx;
    let p = c16(m, 0xCEA);
    m.cpu.set_dx(p);
    let r = al(m);
    out_al(m);
    m.cpu.set_dx(p.wrapping_add(1));
    m.cpu.r[EBX] = ebx >> 7;
    m.cpu.set_ax((ebx >> 7) as u16);
    out_ax(m);
    m.cpu.set_dx(p);
    m.cpu.set_ax(m.cpu.ax() & 0xFF00 | r as u16);
    set_al(m, r.wrapping_add(1));
    out_al(m);
    m.cpu.set_dx(p.wrapping_add(1));
    m.cpu.r[ECX] = ebx << 9;
    m.cpu.set_ax((ebx << 9) as u16);
    out_ax(m);
    Ok(())
}

// ---------------------------------------------------------------- DRAM heap

fn peek_at(m: &mut Machine, a: u32) -> R {
    m.cpu.r[ESI] = a;
    peek32(m)
}
fn poke_at(m: &mut Machine, a: u32, v: u32) -> R {
    m.cpu.r[ESI] = a;
    m.cpu.r[EBX] = v;
    poke32(m)
}
/// `add si, n` on ESI
fn si_add(m: &mut Machine, n: u16) {
    let s = m.cpu.si().wrapping_add(n);
    m.cpu.set_si(s);
}

/// 0FBD (fn 15h)  the DRAM free list: one node from FB5h to the end (32
/// bytes kept), cut at the 256K banks (a voice cannot cross one): all of
/// it allocated, then given back bank by bank
fn heap_init(m: &mut Machine) -> R {
    let size = d32(m, 0xB49).wrapping_sub(0x20).wrapping_sub(d32(m, 0xFB5));
    m.cpu.r[EAX] = size;
    sd32(m, 0xFB9, size);
    let s = d32(m, 0xFB5);
    m.cpu.r[EAX] = s;
    sd32(m, 0xFB1, s);
    m.cpu.r[ESI] = s;
    m.cpu.r[EBX] = 0;
    poke32(m)?;
    si_add(m, 4);
    poke32(m)?;
    si_add(m, 4);
    { let t = d32(m, 0xFB9); m.cpu.r[EBX] = t; }
    poke32(m)?;
    if d32(m, 0xFB9) <= 0x40000 {
        return Ok(());
    }
    { let t = d32(m, 0xFB9); m.cpu.r[ECX] = t; }
    heap_alloc(m)?;
    for bank in [0xC0000u32, 0x80000] {
        if d32(m, 0xFB9) > bank {
            m.cpu.r[EAX] = bank + 0x20;
            m.cpu.r[ECX] = 0x3FFE0;
            heap_free(m)?;
        }
    }
    m.cpu.r[EAX] = 0x40020;
    m.cpu.r[ECX] = 0x3FFE0;
    heap_free(m)?;
    let s = d32(m, 0xFB5);
    m.cpu.r[EAX] = s;
    m.cpu.r[ECX] = 0x40000u32.wrapping_sub(s);
    heap_free(m)
}

/// 1059 (fn 16h)  ECX = the largest free block
fn heap_largest(m: &mut Machine) -> R {
    m.cpu.r[ECX] = 0;
    let mut a = d32(m, 0xFB1);
    m.cpu.r[EAX] = a;
    while a != 0 {
        m.cpu.r[ESI] = a;
        si_add(m, 8);
        peek32(m)?;
        if m.cpu.r[EBX] > m.cpu.r[ECX] {
            m.cpu.r[ECX] = m.cpu.r[EBX];
        }
        peek_at(m, a)?;
        a = m.cpu.r[EBX];
        m.cpu.r[EAX] = a;
    }
    Ok(())
}

/// 1082 (fn 19h)  ECX = the free DRAM in all
fn heap_total(m: &mut Machine) -> R {
    m.cpu.r[ECX] = 0;
    let mut a = d32(m, 0xFB1);
    m.cpu.r[EAX] = a;
    while a != 0 {
        m.cpu.r[ESI] = a;
        si_add(m, 8);
        peek32(m)?;
        m.cpu.r[ECX] = m.cpu.r[ECX].wrapping_add(m.cpu.r[EBX]);
        peek_at(m, a)?;
        a = m.cpu.r[EBX];
        m.cpu.r[EAX] = a;
    }
    Ok(())
}

/// 10A6 (fn 17h)  allocate ECX bytes (rounded up to 32) first fit: EAX =
/// the DRAM address or -1. The block is cut from the end of the node;
/// a node that would keep less than 12 bytes is unlinked whole.
fn heap_alloc(m: &mut Machine) -> R {
    let need = m.cpu.r[ECX].wrapping_add(0x1F) & 0xFFFF_FFE0;
    m.cpu.r[ECX] = need;
    let mut a = d32(m, 0xFB1);
    m.cpu.r[EAX] = a;
    loop {
        if a == 0 {
            m.cpu.r[EAX] = 0xFFFF_FFFF;
            return Ok(());
        }
        m.cpu.r[ESI] = a;
        si_add(m, 8);
        peek32(m)?;
        let size = m.cpu.r[EBX];
        if size >= need {
            let rest = size - need;
            m.cpu.r[EBX] = rest;
            m.cpu.r[EDX] = rest;
            if rest >= 0x0C {
                m.cpu.r[ESI] = a;
                si_add(m, 8);
                poke32(m)?;
                m.cpu.r[EAX] = a.wrapping_add(rest);
                return Ok(());
            }
            peek_at(m, a)?;
            let next = m.cpu.r[EBX];
            m.cpu.r[EDI] = next;
            si_add(m, 4);
            peek32(m)?;
            let prev = m.cpu.r[EBX];
            m.cpu.r[EBP] = prev;
            if next != 0 {
                m.cpu.r[ESI] = next;
                si_add(m, 4);
                m.cpu.r[EBX] = prev;
                poke32(m)?;
            }
            if prev != 0 {
                poke_at(m, prev, next)?;
            } else {
                sd32(m, 0xFB1, next);
            }
            return Ok(());
        }
        peek_at(m, a)?;
        a = m.cpu.r[EBX];
        m.cpu.r[EAX] = a;
    }
}

/// 112B (fn 18h)  free ECX bytes (rounded up to 32) at EAX: linked in
/// address order (before the first node above it, or after the last),
/// then neighbours merged. AX = 1, or 3 when it found no place.
fn heap_free(m: &mut Machine) -> R {
    let new = m.cpu.r[EAX];
    m.cpu.r[EDX] = new;
    sd16(m, 0x1129, 0);
    let size = m.cpu.r[ECX].wrapping_add(0x1F) & 0xFFFF_FFE0;
    m.cpu.r[ECX] = size;
    let mut a = d32(m, 0xFB1);
    m.cpu.r[EAX] = a;
    if a == 0 {
        sd32(m, 0xFB1, new);
        m.cpu.r[ESI] = new;
        m.cpu.r[EBX] = 0;
        poke32(m)?;
        si_add(m, 4);
        poke32(m)?;
        si_add(m, 4);
        m.cpu.r[EBX] = size;
        poke32(m)?;
        sd16(m, 0x1129, 1);
    } else {
        while a != 0 && d16(m, 0x1129) == 0 {
            peek_at(m, a)?;
            let next = m.cpu.r[EBX];
            m.cpu.r[EDI] = next;
            si_add(m, 4);
            peek32(m)?;
            let prev = m.cpu.r[EBX];
            m.cpu.r[EBP] = prev;
            if new < a {
                if prev == 0 {
                    sd32(m, 0xFB1, new);
                } else {
                    poke_at(m, prev, new)?;
                }
                poke_at(m, new, a)?;
                si_add(m, 4);
                m.cpu.r[EBX] = prev;
                poke32(m)?;
                si_add(m, 4);
                m.cpu.r[EBX] = size;
                poke32(m)?;
                m.cpu.r[ESI] = a;
                si_add(m, 4);
                m.cpu.r[EBX] = new;
                poke32(m)?;
                sd16(m, 0x1129, 1);
            } else if next == 0 {
                poke_at(m, a, new)?;
                poke_at(m, new, 0)?;
                si_add(m, 4);
                m.cpu.r[EBX] = a;
                poke32(m)?;
                si_add(m, 4);
                m.cpu.r[EBX] = size;
                poke32(m)?;
                sd16(m, 0x1129, 1);
            }
            peek_at(m, a)?;
            a = m.cpu.r[EBX];
            m.cpu.r[EAX] = a;
        }
    }
    if d16(m, 0x1129) == 1 {
        heap_merge(m)?;
        m.cpu.set_ax(1);
    } else {
        m.cpu.set_ax(3);
    }
    Ok(())
}

/// 1223  merge free nodes that touch (node + size = next)
fn heap_merge(m: &mut Machine) -> R {
    let mut a = d32(m, 0xFB1);
    m.cpu.r[EAX] = a;
    while a != 0 {
        peek_at(m, a)?;
        let next = m.cpu.r[EBX];
        m.cpu.r[ECX] = next;
        si_add(m, 8);
        peek32(m)?;
        let size = m.cpu.r[EBX];
        m.cpu.r[EDX] = size;
        let end = size.wrapping_add(a);
        m.cpu.r[EBX] = end;
        if end != next {
            peek_at(m, a)?;
            a = m.cpu.r[EBX];
            m.cpu.r[EAX] = a;
            continue;
        }
        peek_at(m, next)?;
        let nn = m.cpu.r[EBX];
        m.cpu.r[EDI] = nn;
        si_add(m, 8);
        peek32(m)?;
        let sum = size.wrapping_add(m.cpu.r[EBX]);
        m.cpu.r[EDX] = sum;
        poke_at(m, a, nn)?;
        si_add(m, 8);
        m.cpu.r[EBX] = sum;
        poke32(m)?;
        if nn == 0 {
            return Ok(());
        }
        m.cpu.r[ESI] = nn;
        si_add(m, 4);
        m.cpu.r[EBX] = a;
        poke32(m)?;
    }
    Ok(())
}
