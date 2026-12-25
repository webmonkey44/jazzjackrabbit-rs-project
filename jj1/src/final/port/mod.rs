//! The decompiled game, function by function.
//!
//! Each `Hook` replaces one original routine (NE segment:offset). The Rust
//! code operates on the game's real memory layout (DGROUP globals, far
//! pointers, VGA through the same bus semantics) so it can be swapped in one
//! routine at a time and verified:
//!
//! * `JAZZ_PORT=all|none|name,name|-name,name` selects active hooks (default: all;
//!   a leading '-' means all except the listed ones).
//! * `JAZZ_PORT_STRICT=1` verifies every register and flag of every hook (audit).
//! * `JAZZ_PORT_VERIFY=N` shadow-verifies the first N calls of every hook:
//!   the machine is snapshotted, the ORIGINAL code runs to its return, the
//!   result is set aside, the snapshot restored, the Rust version runs, and
//!   all RAM + VGA + registers are compared.
//! * Globally, tools/regress.sh logic-frame goldens must still pass.

pub mod game;
pub mod jj2moves;
pub mod gameplay;
pub mod cheatui;
pub mod real48;
pub mod rtl;
pub mod isr;
pub mod crt;
pub mod masi;
pub mod mlpr;
pub mod sbinit;
pub mod gusdrv;
pub mod spkdrv;
pub mod scroll;

use crate::cpu::*;
use crate::machine::{Hw, Machine};


#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ret {
    /// far return popping this many argument bytes
    Far(u16),
    /// near return popping this many argument bytes
    Near(u16),
    /// a hook on a label inside a routine (a `case` of a jump table): the
    /// Rust code ends by jumping to this offset in the same segment (the
    /// code after the switch), with SP as at the label; the shadow original
    /// runs from the label until it gets there
    Join(u16),
    /// like `Join`, with several possible continuations (the Rust code
    /// picks one with `join_to`)
    Joins(&'static [u16]),
    /// an interrupt handler's `iret` (IP, CS, FLAGS)
    Iret,
}

/// Which registers the original leaves defined for its caller.
#[derive(Clone, Copy)]
pub enum Out {
    None,
    /// Pascal Boolean/Byte function: only AL is the result
    Al,
    Ax,
    AxDx,
    /// all general registers must match (asm helpers with register results)
    All,
    /// only the arithmetic flags are the result (comparisons)
    Flags,
    /// all general registers and arithmetic flags
    AllFlags,
}

/// Pseudo segments for hooks in the MASI drivers, which are loaded at run
/// time: installed by `install_driver` once seg9:32BD binds them.
pub const SEG_MLPR: u8 = 0x40;
pub const SEG_SB: u8 = 0x41;
pub const SEG_GUS: u8 = 0x42;
pub const SEG_SPK: u8 = 0x43;

pub struct Hook {
    pub seg: u8,
    pub off: u16,
    pub name: &'static str,
    pub ret: Ret,
    pub out: Out,
    pub f: fn(&mut Machine) -> Result<(), String>,
}

pub fn hooks() -> Vec<Hook> {
    let mut v = Vec::new();
    rtl::register(&mut v);
    real48::register(&mut v);
    game::register(&mut v);
    scroll::register(&mut v);
    isr::register(&mut v);
    crt::register(&mut v);
    masi::register(&mut v);
    mlpr::register(&mut v);
    sbinit::register(&mut v);
    gusdrv::register(&mut v);
    spkdrv::register(&mut v);
    v
}

/// Hooks whose original cannot run under shadow verification: they wait
/// for the timer interrupt, which is masked while verifying, or never
/// return (fatal_error ends in Halt). They are still covered by the
/// logic-frame and video-frame hash tests.
/// Ported routines that no test (demos, 77 levels, 30 bonus stages with bot
/// input) reaches, so their translation is unverified: level-end statistics,
/// debris spawning, map-cell redraw.  They stay original code by default.
pub const UNTESTED: &[&str] = &[
    // (MASI fn 09h / 0Ah / 13h / 02h / 03h / 01h: no game run calls them;
    // JAZZ_MASI_SELFTEST verifies them at the end of a test run)
    // SB hardware layer: the DSP <= 2.00 IRQ restart (263C), DSP 91h, and
    // the IRQ release are reached by no card the emulator offers (2.01 /
    // 3.02 / 4.05) in play or at quit
    "sb_irq_restart", "sb_dsp_91", "sb_irq_free",
    // GUS fn 1Dh (DRAM -> memory) and the PC speaker stub's sequencer
    // entry: nothing calls them
    "gus_sample_download", "gus_download", "spk_dispatch_2c",
    // CRT Delay (seg9:3A23): nothing in the game calls it
    "crt_delay",
    // MLPR fn 02 / 03 through the dispatch: the game never calls them (their
    // code runs, verified, inside mlpr_tick)
    "mlpr_find_pattern", "mlpr_row_table",
    "level_end_stats", "spawn_debris", "set_cell_queued",
    // reached from the demo recorder (seg7:363D, save_macro) and the screenshot code
    "block_write_checked",
    // seg8:118b never returns with interrupts masked (shadow original); the
    // case itself is a plain call
    "actor_b41",
    // with forced (garbage) fields seg9:0a48 divides by zero in the original
    "actor_steer",
    // intro/cutscene RLE decoders: no test run reaches seg7:0202/0585
    "rle_decode_buf", "rle_delta_screen",
    // System unit routines the game never calls
    "sys_append_text", "sys_flush_text", "sys_memavail",
];

/// Routines whose original busy-waits across many timer ticks (fades). A
/// verified call runs both halves with interrupts masked, so its live
/// (Rust) half would lose those ticks. For these the verification is a
/// sandbox: afterwards the entry state is restored and the Rust version
/// runs again, unverified, as the live call.
const LIVE_RERUN: &[&str] = &[
    "fade_in", "fade_out", "palette_fade_tick", "wait_vretrace", "beep_frame", "set_display_start",
    "set_palette_retrace", "set_split_line", "setup_split_screen", "level_page_flip", "bonus_frame_end",
    "bonus_message", "level_exit", "level_frame_end", "level_setup_intro", "cut_fade_out", "cut_show_page", "menu_wipe",
];

/// Step limit of a shadow original run (see LONG_SHADOW)
static SHADOW_CAP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(50_000_000);
/// Routines whose original legitimately runs past the usual 50M-step
/// shadow limit (hundreds of retrace polls): they get 2G steps
const LONG_SHADOW: &[&str] = &["dissolve", "text_sweep"];

/// Key waits: a shadow original that reaches one of these (as a nested
/// call, with interrupts masked) can never return, so the verification of
/// the outer call is inconclusive, not a mismatch (it runs live instead).
const INPUT_LOOPS: &[&str] = &["menu_wait", "menu_wait_key", "pause_until_key", "hs_cursor", "hiscore_enter", "yes_no", "menu_input", "read_key_code", "joystick_calibrate", "keys_setup_menu", "quit_program", "save_slot_menu", "options_menu", "planet_approach", "ingame_menu", "save_load_menu", "cheat_entry", "episode_menu"];

const NO_VERIFY: &[&str] = &["program_entry", "difficulty_menu", "menu_wait", "menu_wait_key", "pause_until_key", "hs_cursor", "hiscore_enter", "yes_no", "menu_input", "read_key_code", "cut_play", "menu_select", "main_menu", "game_loop", "play_stage", "menu_screen_pause", "quit_screen", "bonus_pause", "bonus_message_end", "menu_present", "crt_init_io", "menu_draw_selection", "fatal_error", "setup_required", "crt_check_break", "joystick_calibrate", "keys_setup_menu", "save_slot_menu", "options_menu", "ingame_menu", "save_load_menu", "cheat_entry", "episode_menu", "play_level", "bonus_stage", "bonus_marathon", "halt", "exit_procs", "crt_calibrate", "crt_delay", "cut_page_wait", "cut_page_enter",
    // reads the DMA count, which moves while the slower original runs: its
    // AX/CX differ by a few bytes on every card (timing, not logic)
    "sb_dma_free"];

/// Routines whose original spins on a timer-interrupt variable can only be
/// compared (interrupts masked) on calls where that spin is not taken
fn verifiable_now(m: &mut Machine, name: &str) -> bool {
    match name {
        // seg2:0641: waits while the tick 3E48h equals the last drawn 167Ah
        "menu_frame" => g16(m, 0x3E48) != g16(m, 0x167A),
        _ => true,
    }
}

/// Debug aid: `JAZZ_WATCH=off` (hex DGROUP offset) logs every change of
/// that byte with the virtual time and where it was seen (hook or CS:IP).
pub fn watch(m: &mut Machine, ctx: &str) {
    static W: std::sync::OnceLock<Option<u16>> = std::sync::OnceLock::new();
    static LAST: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
    let Some(off) = *W.get_or_init(|| std::env::var("JAZZ_WATCH").ok().and_then(|v| u16::from_str_radix(&v, 16).ok())) else { return };
    if m.hle.seg_bases.len() < 11 {
        return;
    }
    let v = m.hw.ram[(m.hle.seg_bases[10] + off as u32) as usize] as i32;
    let last = LAST.swap(v, std::sync::atomic::Ordering::Relaxed);
    if v != last {
        let t = m.hw.time_at(m.cpu.icount) as f64 / 1e9;
        let at = m.hle.describe(m.cpu.sreg[CS], m.cpu.eip);
        eprintln!("[watch {off:04x}] {:.4}s {} -> {}  {ctx} @ {at}", t, last, v);
    }
}

/// Hooks that service the MASI music driver while busy-waiting (seg9:364a
/// once per frame): the driver's mixing state follows the DMA position, i.e.
/// emulated time, and Rust routines take none, so the driver's segments are
/// left out of their RAM compare (everything else is still compared).
// timer_isr: its chain to the old INT 8 handler (about 1 call in 2000)
// runs the driver, whose mixing state depends on the DMA position at that
// instruction count
const DRIVER_TIMED: &[&str] = &["bonus_frame_end", "level_exit", "fade_in", "fade_out", "level_frame_update", "bonus_draw", "cut_fade_out", "cut_show_page", "menu_wipe", "cut_page_ops", "timer_isr"];

/// Linear ranges of the MASI driver's data and code segments (selectors kept
/// in seg9 at 3273h / 325Bh by the game).
fn driver_ranges(m: &Machine) -> Vec<std::ops::RangeInclusive<usize>> {
    let s9 = m.hle.seg_bases[8] as usize;
    let w = |o: usize| u16::from_le_bytes([m.hw.ram[s9 + o], m.hw.ram[s9 + o + 1]]);
    [w(0x3273), w(0x325B)]
        .iter()
        .filter_map(|&sel| m.hw.ldt.get((sel >> 3) as usize).and_then(|d| d.as_ref()).filter(|d| d.present && sel != 0).map(|d| d.base as usize..=(d.base + d.limit) as usize))
        .collect()
}

pub struct PortState {
    pub hooks: Vec<Hook>,
    /// driver hooks waiting for their driver to be bound
    pub pending: Vec<Hook>,
    /// drivers bound during a verification: patched at the next dispatch
    /// outside it (both halves of the comparison see the original bytes)
    pub deferred: Vec<(u8, u32)>,
    pub orig: Vec<[u8; 3]>,
    pub entry: Vec<u32>, // linear entry address
    pub calls: Vec<u64>,
    pub verify_n: u64,
    pub verified: Vec<u64>,
    pub failures: Vec<String>,
    /// inside shadow verification (nested calls run with interrupts masked)
    pub verifying: bool,
    /// hook index whose next call skips verification (an inconclusive one
    /// rolled back to the entry and is re-dispatched)
    pub skip_verify: Option<usize>,
    /// the Rust half of a sandboxed (LIVE_RERUN) verification: logic-frame
    /// probes it reaches don't count (the live rerun reports them)
    pub sandbox: bool,
    pub ret_hit: u32,
    pub call_depth: u32,
    /// pending `call_near` returns: (linear address of the hook entry used
    /// as return target, SP after the callee's `ret n`)
    pub near_rets: Vec<(u32, u16)>,
    /// per hook: the original's prologue frame (None, or bytes below the
    /// saved BP for `enter n` / `push bp; mov bp,sp; sub sp,n`)
    pub frames: Vec<Option<u16>>,
    /// running Rust hooks (innermost last): entry SP and whether the
    /// original's frame was built for it
    pub active: Vec<(u16, bool)>,
    /// hook index by linear entry address
    pub entry_map: std::collections::HashMap<u32, usize>,
    /// direct dispatch (default; JAZZ_DIRECT=0 off): a ported routine entered from Rust runs without
    /// executing its entry trap and the return thunk (towards no CPU)
    pub direct: bool,
    /// calls taken that way
    pub direct_calls: u64,
    /// the sound driver images are the program's own (hle.vfiles): driver
    /// routines are all Rust, never verified (no original to compare), and
    /// a shadow original reaching one runs the Rust routine
    pub own_drivers: bool,
}

/// a hook that returns into original code inside a moved routine's slot
fn join_blocked(m: &Machine, h: &Hook) -> bool {
    match h.ret {
        Ret::Join(o) => m.hle.layout.blocked(h.seg, o),
        Ret::Joins(v) => v.iter().any(|&o| m.hle.layout.blocked(h.seg, o)),
        _ => false,
    }
}

pub fn install(m: &mut Machine) {
    if m.hle.seg_bases.len() < 11 {
        return; // not JAZZ.EXE
    }
    if m.hle.build.is_some_and(|b| !b.ported()) {
        return; // a build the port does not fit: original code
    }
    let sel = std::env::var("JAZZ_PORT").unwrap_or_else(|_| "all".into());
    let verify_n = std::env::var("JAZZ_PORT_VERIFY").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let all = hooks();
    // return trap for Rust -> original calls (created up front: RAM stays comparable)
    let _ = m.hle.thunk(&mut m.hw, ID_PORT_RET, &[]);
    game::create_stubs(m);
    let mut st = PortState { hooks: Vec::new(), pending: Vec::new(), deferred: Vec::new(), orig: Vec::new(), entry: Vec::new(), calls: Vec::new(), verify_n, verified: Vec::new(), failures: Vec::new(), verifying: false, skip_verify: None, sandbox: false, ret_hit: 0, call_depth: 0, near_rets: Vec::new(), frames: Vec::new(), active: Vec::new(), entry_map: Default::default(), direct: std::env::var("JAZZ_DIRECT").map_or(true, |v| v != "0"), direct_calls: 0, own_drivers: m.hle.vfiles.keys().any(|k| k.starts_with("MDRV")) };
    let strict = std::env::var("JAZZ_PORT_STRICT").is_ok();
    let untested_on = std::env::var("JAZZ_PORT_UNTESTED").is_ok();
    for mut h in all {
        // ports no test run exercises yet: original code unless asked for
        // (by name, or JAZZ_PORT_UNTESTED=1)
        if UNTESTED.contains(&h.name) && !untested_on && !sel.split(',').any(|n| n == h.name) && !(st.own_drivers && h.seg >= SEG_MLPR) {
            continue;
        }
        if strict {
            h.out = Out::AllFlags; // audit: which hooks leave registers exactly like the original
        }
        let on = if let Some(ex) = sel.strip_prefix('-') {
            !ex.split(',').any(|n| n == h.name)
        } else {
            sel == "all" || sel.split(',').any(|n| n == h.name)
        };
        if !on || sel == "none" {
            continue;
        }
        if h.seg >= SEG_MLPR {
            st.pending.push(h);
            continue;
        }
        // another build: routines it changed stay its own code
        if m.hle.layout.blocked(h.seg, h.off) || join_blocked(m, &h) {
            continue;
        }
        let lin = m.hle.seg_bases[h.seg as usize - 1] + h.off as u32;
        patch_hook(m, &mut st, h, lin);
    }
    if !st.hooks.is_empty() {
        eprintln!("[port] {} routines replaced by Rust{}", st.hooks.len(), if verify_n > 0 { format!(" (verifying first {verify_n} calls each)") } else { String::new() });
    }
    if let Ok(p) = std::env::var("JAZZ_STRIP_CODE") {
        strip_code(m, &st, &p);
    }
    // the hook traps are written: the rest of the removed code is guarded
    crate::extract::mark_removed(m);
    m.port = Some(Box::new(st));
}

fn patch_hook(m: &mut Machine, st: &mut PortState, h: Hook, lin: u32) {
    let a = lin as usize;
    let id = ID_PORT + st.hooks.len() as u16;
    st.orig.push([m.hw.ram[a], m.hw.ram[a + 1], m.hw.ram[a + 2]]);
    st.frames.push(if matches!(h.ret, Ret::Join(_) | Ret::Joins(_)) { None } else { prologue(&m.hw.ram[a..a + 9]) });
    m.hw.ram[a] = 0xF1;
    m.hw.ram[a + 1] = id as u8;
    m.hw.ram[a + 2] = (id >> 8) as u8;
    st.entry_map.insert(lin, st.hooks.len());
    st.entry.push(lin);
    st.calls.push(0);
    st.verified.push(0);
    st.hooks.push(h);
}

/// Install the hooks of a MASI driver (SEG_MLPR / SEG_SB) now loaded at
/// linear `base` (its image starts with the PMOD16 header).
pub fn install_driver(m: &mut Machine, seg: u8, base: u32) {
    if let Some(st) = state_mut(m) {
        if st.verifying {
            if !st.deferred.contains(&(seg, base)) {
                st.deferred.push((seg, base));
            }
            return;
        }
    }
    let Some(mut st) = m.port.take().and_then(|p| p.downcast::<PortState>().ok()) else { return };
    let (now, rest): (Vec<Hook>, Vec<Hook>) = std::mem::take(&mut st.pending).into_iter().partition(|h| h.seg == seg);
    st.pending = rest;
    if std::env::var_os("JAZZ_MASI_LOG").is_some() {
        eprintln!("[masi] driver seg{seg} at linear {base:x}");
    }
    let magic = &m.hw.ram[base as usize..base as usize + 7];
    if magic != b"\xfePMOD16" {
        eprintln!("[port] driver hooks not installed: no PMOD16 header at {base:#x}");
        st.pending.extend(now);
    } else {
        for h in now {
            let lin = base + h.off as u32;
            patch_hook(m, &mut st, h, lin);
        }
    }
    m.port = Some(st as Box<dyn std::any::Any>);
}

/// The original's prologue: `enter n,0` -> Some(n); `push bp; mov bp,sp`
/// [`sub sp,n`] -> Some(n) (0 without the sub); anything else -> None.
fn prologue(c: &[u8]) -> Option<u16> {
    match c {
        [0xC8, lo, hi, 0, ..] => Some(u16::from_le_bytes([*lo, *hi])),
        [0x55, 0x8B, 0xEC, 0x83, 0xEC, n, ..] => Some(*n as u16),
        [0x55, 0x8B, 0xEC, 0x81, 0xEC, lo, hi, ..] => Some(u16::from_le_bytes([*lo, *hi])),
        [0x55, 0x89, 0xE5, ..] | [0x55, 0x8B, 0xEC, ..] => Some(0),
        _ => None,
    }
}

/// Run a Rust hook body with the original's stack frame: the routine's
/// prologue (push bp / mov bp,sp / reserve locals) is performed here and
/// undone by `ret()`, so BP, SP and the stack contents seen by any code the
/// routine calls are exactly the original's. (Original code reads stale
/// stack: uninitialised locals pick up earlier frames' leftovers.)
fn run_hook(m: &mut Machine, i: usize, f: fn(&mut Machine) -> Result<(), String>) -> Result<(), String> {
    let frame = state(m).unwrap().frames[i];
    let sp0 = m.cpu.sp();
    state_mut(m).unwrap().active.push((sp0, frame.is_some()));
    if let Some(n) = frame {
        let bp = m.cpu.bp();
        m.cpu.push16(&mut m.hw, bp);
        let nbp = m.cpu.sp();
        m.cpu.set16(EBP, nbp);
        m.cpu.set16(ESP, nbp.wrapping_sub(n));
    }
    let depth = state(m).unwrap().active.len();
    let r = f(m);
    if r.is_err() {
        state_mut(m).unwrap().active.truncate(depth - 1);
    }
    r
}

/// Inside a Rust hook: (entry SP, frame built) of the innermost one.
pub fn hook_entry(m: &Machine) -> Option<(u16, bool)> {
    state(m).and_then(|p| p.active.last().copied())
}

fn set_trap(hw: &mut Hw, lin: u32, bytes: [u8; 3]) {
    let a = lin as usize;
    hw.ram[a..a + 3].copy_from_slice(&bytes);
}

/// Called from the HLE dispatcher for ids >= ID_PORT. The trap's EIP points
/// after the 3-byte trap; the stack is as at function entry.
pub use crate::hle::{ID_PORT, ID_PORT_RET};

/// The emulator's port-state slot, as this port's PortState.
pub fn state(m: &Machine) -> Option<&PortState> {
    m.port.as_ref().and_then(|p| p.downcast_ref::<PortState>())
}
pub fn state_mut(m: &mut Machine) -> Option<&mut PortState> {
    m.port.as_mut().and_then(|p| p.downcast_mut::<PortState>())
}

/// `Machine::trap`: a replaced routine's entry, or the return trap of
/// `call_far`
pub fn trap(m: &mut Machine, id: u16) -> Result<(), String> {
    if id == ID_PORT_RET {
        ret_trap(m);
        Ok(())
    } else {
        dispatch(m, id)
    }
}

pub fn dispatch(m: &mut Machine, id: u16) -> Result<(), String> {
    if near_ret_hit(m) {
        ret_trap(m);
        return Ok(());
    }
    if let Some(st) = state_mut(m) {
        if !st.verifying && !st.deferred.is_empty() {
            for (seg, base) in std::mem::take(&mut st.deferred) {
                install_driver(m, seg, base);
            }
        }
    }
    let i = (id - ID_PORT) as usize;
    let mut st = m.port.take().and_then(|p| p.downcast::<PortState>().ok()).ok_or("port state missing")?;
    st.calls[i] += 1;
    let entry = st.entry[i];
    // restore EIP to the function entry (as if just called)
    m.cpu.eip = m.cpu.eip.wrapping_sub(3);
    // never verify inside a verification (the outer compare covers the nested
    // call, and the inner one would end the outer's interrupt masking)
    let skip = st.skip_verify == Some(i);
    if skip {
        st.skip_verify = None;
    }
    let do_verify = !st.verifying
        && !skip
        && st.verified[i] < st.verify_n
        && !NO_VERIFY.contains(&st.hooks[i].name)
        && !(st.own_drivers && (st.hooks[i].seg >= SEG_MLPR || st.hooks[i].name == "masi_bind_driver"))
        && verifiable_now(m, st.hooks[i].name)
        && !std::env::var("JAZZ_PORT_NOVERIFY").map_or(false, |v| v.split(',').any(|n| n == st.hooks[i].name))
        // JAZZ_PORT_VERIFY_ONLY=a,b: verify just these (their callers run
        // unverified, so calls nested in them are checked themselves)
        && std::env::var("JAZZ_PORT_VERIFY_ONLY").map_or(true, |v| v.split(',').any(|n| n == st.hooks[i].name));
    let f = st.hooks[i].f;
    let out = st.hooks[i].out;
    let name = st.hooks[i].name;
    crate::dlog::routine(name);
    let orig = st.orig[i];
    m.port = Some(st as Box<dyn std::any::Any>);
    if do_verify {
        if std::env::var_os("JAZZ_PORT_LOG").is_some() {
            eprintln!("[port log] frame {} verify {name}", m.probe_hits);
        }
        state_mut(m).unwrap().verifying = true;
        let r = verify(m, i, entry, orig, f, out);
        state_mut(m).unwrap().verifying = false;
        let st = state_mut(m).unwrap();
        if let Err(e) = &r {
            if e.starts_with("inconclusive") {
                // rolled back to the entry: the re-dispatch runs it live
                st.skip_verify = Some(i);
                if std::env::var_os("JAZZ_PORT_LOG").is_some() {
                    eprintln!("[port log] {name}: {e}");
                }
                return Ok(());
            }
        }
        st.verified[i] += 1;
        if let Err(e) = r {
            if e.contains("did not return") {
                // the original waits for something masked during verification
                // (timer IRQ): don't retry; the state was rolled back to the
                // entry, so this call re-dispatches and runs the Rust version
                st.verified[i] = st.verify_n;
            }
            let msg = format!("{name}: {e}");
            eprintln!("[port verify] MISMATCH {msg}");
            st.failures.push(msg);
        }
        Ok(())
    } else {
        watch(m, &format!("before {name}"));
        let r = run_hook(m, i, f).map_err(|e| format!("{name}: {e}"));
        watch(m, &format!("after {name}"));
        r
    }
}

/// Run the join piece hooked at `seg:off` from Rust, exactly as when the
/// original's code reaches it: dispatched through the trap (verified while
/// its verification budget lasts, else the Rust body). A verification that
/// rolls back to the entry (inconclusive, or the original did not return)
/// is followed by the live dispatch, as the re-executed trap would do.
/// Returns the continuation the piece chose (its join offset).
pub fn dispatch_at(m: &mut Machine, seg: usize, off: u16) -> Result<u16, String> {
    let lin = m.hle.seg_bases[seg - 1] + off as u32;
    let i = state(m).ok_or("port state missing")?.entry.iter().position(|&e| e == lin).ok_or_else(|| format!("no hook at seg{seg}:{off:04x} (a piece excluded from JAZZ_PORT needs its wrapper excluded too)"))?;
    for _ in 0..3 {
        m.cpu.eip = off as u32 + 3;
        dispatch(m, ID_PORT + i as u16)?;
        if m.cpu.eip as u16 != off {
            return Ok(m.cpu.eip as u16);
        }
    }
    Err(format!("seg{seg}:{off:04x}: piece did not leave its entry"))
}

/// Linear addresses a `Ret::Join(s)` hook's original code ends at.
fn join_lin(m: &Machine, i: usize) -> Vec<u32> {
    let Some(st) = state(m) else { return Vec::new() };
    let base = st.entry[i].wrapping_sub(st.hooks[i].off as u32);
    match st.hooks[i].ret {
        Ret::Join(off) => vec![base + off as u32],
        Ret::Joins(offs) => offs.iter().map(|&o| base + o as u32).collect(),
        _ => Vec::new(),
    }
}

/// End a `Ret::Joins` hook at continuation `off` (same segment).
pub fn join_to(m: &mut Machine, off: u16) -> Result<(), String> {
    ret(m, Ret::Join(off))
}

/// Run the original routine from the current state until it returns (or,
/// for a `case` hook, until it reaches the join point at the same SP).
fn run_original(m: &mut Machine, entry: u32, orig: [u8; 3], join: Vec<u32>) -> Result<(), String> {
    let ret_sp = m.cpu.r[ESP] & 0xFFFF;
    let own_drivers = state(m).map_or(false, |st| st.own_drivers);
    set_trap(&mut m.hw, entry, orig);
    let saved_if = m.cpu.flags & IF;
    m.cpu.flags &= !IF; // no asynchronous interrupts inside the comparison window
    let mut steps = 0u64;
    let res = loop {
        // the routine has returned once SP rises above the entry SP
        if (m.cpu.r[ESP] & 0xFFFF) > ret_sp {
            break Ok(());
        }
        if !join.is_empty() && (m.cpu.r[ESP] & 0xFFFF) == ret_sp && join.contains(&m.cpu.lin(CS, m.cpu.eip)) {
            break Ok(());
        }
        // the program's own driver images have no code: an original that
        // runs driver code it has just loaded (no hook traps there yet)
        // cannot be compared
        if own_drivers {
            let pc = m.cpu.lin(CS, m.cpu.eip);
            if m.hle.drivers.iter().any(|&(_, b)| pc >= b && pc < b + 0x3000) && m.hw.ram[pc as usize] != 0xF1 {
                break Err("inconclusive: the original runs sound driver code".into());
            }
        }
        match m.cpu.step(&mut m.hw) {
            Ok(None) => {}
            Ok(Some(crate::cpu::Exit::Hle(id))) => {
                if id >= ID_PORT {
                    // nested replaced routine: run its original too (keeps the comparison pure)
                    let j = (id - ID_PORT) as usize;
                    let (e2, o2, n2) = {
                        let st = state(m).unwrap();
                        (st.entry[j], st.orig[j], st.hooks[j].name)
                    };
                    let (own, f2) = {
                        let st = state(m).unwrap();
                        (st.own_drivers && st.hooks[j].seg >= SEG_MLPR, st.hooks[j].f)
                    };
                    if own {
                        // the program's own driver image has no original code
                        if let Err(e) = run_hook(m, j, f2) {
                            break Err(e);
                        }
                        continue;
                    }
                    if own_drivers && n2 == "masi_bind_driver" {
                        // it would load a driver image without code
                        m.cpu.eip = m.cpu.eip.wrapping_sub(3);
                        break Err("inconclusive: the original binds a sound driver".into());
                    }
                    if INPUT_LOOPS.contains(&n2) {
                        m.cpu.eip = m.cpu.eip.wrapping_sub(3);
                        break Err(format!("inconclusive: the original enters {n2}"));
                    }
                    m.cpu.eip = m.cpu.eip.wrapping_sub(3);
                    let trap2 = [m.hw.ram[e2 as usize], m.hw.ram[e2 as usize + 1], m.hw.ram[e2 as usize + 2]];
                    let j2 = join_lin(m, j);
                    let r2 = run_original(m, e2, o2, j2);
                    set_trap(&mut m.hw, e2, trap2);
                    if let Err(e) = r2 {
                        break Err(e);
                    }
                } else {
                    crate::hle::dispatch(m, id)?;
                }
            }
            // the logic-frame probe may sit on this routine's entry
            // (JAZZ_PROBE=seg3:3dd3): a shadow run passes it silently, the
            // live run already reported this arrival
            Ok(Some(crate::cpu::Exit::Probe)) => {}
            Ok(Some(e)) => break Err(format!("original exited with {e:?}")),
            Err(f) => break Err(format!("original faulted {f:?} at {:04x}:{:x} (linear {:x})", m.cpu.sreg[CS], m.cpu.eip, m.cpu.lin(CS, m.cpu.eip))),
        }
        steps += 1;
        if steps > SHADOW_CAP.load(std::sync::atomic::Ordering::Relaxed) {
            if std::env::var_os("JAZZ_PORT_WHERE").is_some() {
                eprintln!("[port] original stuck at {:04x}:{:x} sp {:x} (want sp {:x})", m.cpu.sreg[CS], m.cpu.eip, m.cpu.r[ESP] & 0xFFFF, ret_sp);
            }
            break Err("original did not return".into());
        }
    };
    let id = ID_PORT; // re-install trap bytes (id is recomputed from entry index)
    let _ = id;
    m.cpu.flags = (m.cpu.flags & !IF) | saved_if;
    res
}

/// End of the RAM that can hold data: the highest bus write and the top of
/// the extended-memory allocations (HLE file reads copy straight into
/// allocated buffers), page aligned
fn live_top(m: &Machine) -> usize {
    let alloc_top = m.hle.ext.used.iter().map(|(b, s)| b + s).max().unwrap_or(0);
    let t = (m.hw.write_hi as usize + 1).max(alloc_top as usize).max(0x20_0000);
    ((t + 4095) & !4095).min(m.hw.ram.len())
}

fn verify(m: &mut Machine, i: usize, entry: u32, orig: [u8; 3], f: fn(&mut Machine) -> Result<(), String>, out: Out) -> Result<(), String> {
    let trap = [m.hw.ram[entry as usize], m.hw.ram[entry as usize + 1], m.hw.ram[entry as usize + 2]];
    let cpu0 = m.cpu.clone();
    // RAM above the live top is untouched (zero or never written): snapshot
    // and compare only up to it (the full 64 MB made verification slow)
    let top0 = live_top(m);
    let ram0: Vec<u8> = m.hw.ram[..top0].to_vec();
    let vga0 = m.hw.vga.snapshot();
    // host-side state the original may change (allocations, selectors, files)
    let hle0 = m.hle.clone();
    let ldt0 = m.hw.ldt.clone();
    let vec0 = (m.hw.pm_vec, m.hw.rm_vec, m.hw.exc_vec);
    let dev0 = (m.hw.pic.clone(), m.hw.pit.clone(), m.hw.kbd.clone(), m.hw.speaker.clone(), m.hw.sb.dsp_io());
    let gus0 = m.hw.gus.clone();
    let icount0 = m.cpu.icount;
    let rerun_name = state(m).map(|p| p.hooks[i].name).unwrap_or("");
    let keep = if LIVE_RERUN.contains(&rerun_name) {
        Some((cpu0.clone(), ram0.clone(), m.hw.vga.snapshot(), m.hle.clone(), m.hw.ldt.clone(), vec0, dev0.clone()))
    } else {
        None
    };
    // A: original
    let cap = if LONG_SHADOW.contains(&rerun_name) { 2_000_000_000 } else { 50_000_000 };
    SHADOW_CAP.store(cap, std::sync::atomic::Ordering::Relaxed);
    let ra = run_original(m, entry, orig, join_lin(m, i));
    set_trap(&mut m.hw, entry, trap);
    let cpu_a = m.cpu.clone();
    let top_a = live_top(m).max(top0);
    let ram_a: Vec<u8> = m.hw.ram[..top_a].to_vec();
    m.hw.ram[..top0].copy_from_slice(&ram0);
    m.hw.ram[top0..top_a].fill(0);
    let vga_a = m.hw.vga.snapshot();
    m.hw.vga.restore(&vga0);
    m.cpu = cpu0;
    let ldt_a = std::mem::replace(&mut m.hw.ldt, ldt0);
    let vec_a = (m.hw.pm_vec, m.hw.rm_vec, m.hw.exc_vec);
    (m.hw.pm_vec, m.hw.rm_vec, m.hw.exc_vec) = vec0;
    let dev_a = (m.hw.pic.config(), m.hw.pit.config());
    let gus_a = m.hw.gus.as_ref().map(|g| g.config());
    m.hw.gus = gus0.clone();
    let dsp0;
    (m.hw.pic, m.hw.pit, m.hw.kbd, m.hw.speaker, dsp0) = dev0;
    m.hw.sb.set_dsp_io(dsp0);
    let globals_a = m.hle.globals.clone();
    m.hle = hle0;
    ra?;
    // B: Rust
    state_mut(m).unwrap().sandbox = keep.is_some();
    let rb = run_hook(m, i, f);
    state_mut(m).unwrap().sandbox = false;
    rb?;
    // compare
    let mut diffs = Vec::new();
    let ram_b = &m.hw.ram;
    let mut ndiff = 0;
    // bytes below the final SP in the stack segment are dead temporaries
    let ss_base = m.hw.sel_base(cpu_a.sreg[SS]) as usize;
    let dead = ss_base..ss_base + (cpu_a.r[ESP] & 0xFFFF) as usize;
    let hook_name = state(m).map(|p| p.hooks[i].name).unwrap_or("");
    let driver = if DRIVER_TIMED.contains(&hook_name) || hook_name.starts_with("masi_") { driver_ranges(m) } else { Vec::new() };
    let top_b = live_top(m).max(top_a);
    let zero = [0u8; 4096];
    for c in (0..top_b).step_by(4096) {
        let pa: &[u8] = if c + 4096 <= ram_a.len() { &ram_a[c..c + 4096] } else { &zero };
        if pa != &ram_b[c..c + 4096] {
            for k in c..c + 4096 {
                let av = pa[k - c];
                if av != ram_b[k] && !(k >= entry as usize && k < entry as usize + 3) && !dead.contains(&k) && !driver.iter().any(|r| r.contains(&k)) {
                    ndiff += 1;
                    if diffs.len() < 8 {
                        let dg = m.hle.seg_bases[10] as usize;
                        let wh = if k >= ss_base && k < ss_base + 0x10000 {
                            format!(" (ss:{:04x}, sp {:04x})", k - ss_base, cpu_a.r[ESP] & 0xFFFF)
                        } else if k >= dg && k < dg + 0x10000 {
                            format!(" (ds:{:04x})", k - dg)
                        } else {
                            // smallest LDT segment covering it
                            m.hw.ldt.iter().enumerate().filter_map(|(i, d)| d.as_ref().map(|d| (i, d))).filter(|(_, d)| d.present && (k as u32) >= d.base && (k as u32) - d.base <= d.limit).min_by_key(|(_, d)| d.limit).map(|(i, d)| format!(" (sel {:04x}:{:04x})", (i << 3) | 7, k as u32 - d.base)).unwrap_or_default()
                        };
                        diffs.push(format!("ram[{:x}]{wh} orig {:02x} rust {:02x}", k, av, ram_b[k]));
                    }
                }
            }
        }
    }
    if vec_a != (m.hw.pm_vec, m.hw.rm_vec, m.hw.exc_vec) {
        diffs.push("interrupt vectors differ".into());
    }
    let dev_b = (m.hw.pic.config(), m.hw.pit.config());
    let gus_b = m.hw.gus.as_ref().map(|g| g.config());
    if gus_a != gus_b {
        let (a, b) = (gus_a.unwrap_or_default(), gus_b.unwrap_or_default());
        let k = a.split(' ').zip(b.split(' ')).find(|(x, y)| x != y).map(|(x, y)| format!("{x} vs {y}")).unwrap_or_default();
        diffs.push(format!("GUS {k}"));
    }
    if dev_a.0 != dev_b.0 {
        diffs.push(format!("PIC {} vs {}", dev_a.0, dev_b.0));
    }
    if dev_a.1 != dev_b.1 {
        diffs.push(format!("PIT {} vs {}", dev_a.1, dev_b.1));
    }
    let mut vga_b = m.hw.vga.snapshot();
    let mut vga_a = vga_a;
    vga_a.normalize_for_compare(); // time-derived bookkeeping only
    vga_b.normalize_for_compare();
    if vga_a != vga_b {
        diffs.push(format!("VGA state differs: {}", vga_a.diff(&vga_b)));
    }
    if ldt_a != m.hw.ldt {
        diffs.push("descriptor table differs".into());
    }
    if globals_a != m.hle.globals {
        diffs.push("heap allocations differ".into());
    }
    let b = &m.cpu;
    let a = &cpu_a;
    if (a.flags ^ b.flags) & DF != 0 {
        diffs.push("DF differs".into());
    }
    if a.eip != b.eip || a.sreg[CS] != b.sreg[CS] {
        diffs.push(format!("return to {:04x}:{:04x} vs {:04x}:{:04x}", a.sreg[CS], a.eip, b.sreg[CS], b.eip));
    }
    for (k, nm) in [(ESP, "sp"), (EBP, "bp")] {
        if a.r[k] as u16 != b.r[k] as u16 {
            diffs.push(format!("{nm} {:04x} vs {:04x}", a.r[k] as u16, b.r[k] as u16));
        }
    }
    for s in [DS, SS] {
        if a.sreg[s] != b.sreg[s] {
            diffs.push(format!("sreg{s} {:04x} vs {:04x}", a.sreg[s], b.sreg[s]));
        }
    }
    let regs: &[(usize, &str)] = match out {
        Out::None | Out::Al => &[],
        Out::Ax => &[(EAX, "ax")],
        Out::AxDx => &[(EAX, "ax"), (EDX, "dx")],
        Out::All | Out::AllFlags => &[(EAX, "ax"), (EBX, "bx"), (ECX, "cx"), (EDX, "dx"), (ESI, "si"), (EDI, "di")],
        Out::Flags => &[],
    };
    if matches!(out, Out::Flags | Out::AllFlags) {
        let fm = CF | ZF | SF | OF | PF;
        if (a.flags ^ b.flags) & fm != 0 {
            diffs.push(format!("flags {:03x} vs {:03x}", a.flags & 0xFFF, b.flags & 0xFFF));
        }
    }
    if matches!(out, Out::Al) && a.r[EAX] as u8 != b.r[EAX] as u8 {
        diffs.push(format!("al {:02x} vs {:02x}", a.r[EAX] as u8, b.r[EAX] as u8));
    }
    for &(k, nm) in regs {
        if a.r[k] as u16 != b.r[k] as u16 {
            diffs.push(format!("{nm} {:04x} vs {:04x}", a.r[k] as u16, b.r[k] as u16));
        }
    }
    // keep the Rust half's instruction count (its nested original code and
    // busy-waits), exactly as an unverified call would leave it
    let _ = icount0;
    if ndiff > 8 {
        diffs.push(format!("... {ndiff} bytes differ"));
    }
    let _ = i;
    let res = if diffs.is_empty() { Ok(()) } else { Err(diffs.join("; ")) };
    if let Some((cpu_k, ram_k, vga_k, hle_k, ldt_k, vec_k, dev_k)) = keep {
        // sandboxed verification: back to the entry, then the live call
        let top_now = live_top(m).max(ram_k.len());
        m.hw.ram[..ram_k.len()].copy_from_slice(&ram_k);
        m.hw.ram[ram_k.len()..top_now].fill(0);
        m.hw.vga.restore(&vga_k);
        m.cpu = cpu_k;
        m.hw.ldt = ldt_k;
        (m.hw.pm_vec, m.hw.rm_vec, m.hw.exc_vec) = vec_k;
        let dsp_k;
        (m.hw.pic, m.hw.pit, m.hw.kbd, m.hw.speaker, dsp_k) = dev_k;
        m.hw.sb.set_dsp_io(dsp_k);
        m.hle = hle_k;
        state_mut(m).unwrap().verifying = false;
        let r = run_hook(m, i, f);
        state_mut(m).unwrap().verifying = true;
        r?;
    }
    res
}

/// JAZZ_READMAP=file: per EXE segment, the offset ranges read as data
fn write_readmap(m: &Machine) {
    let (Some(path), Some(r)) = (std::env::var_os("JAZZ_READMAP"), m.hw.rmap.as_ref()) else { return };
    // the union with what the file already lists (runs accumulate)
    let old = std::fs::read_to_string(&path).map(|t| parse_ranges(&t)).unwrap_or_default();
    let mut out = String::new();
    for (k, &sel) in m.hle.seg_sels.iter().enumerate() {
        let base = m.hw.sel_base(sel) as usize;
        let code = m.hw.descriptor(sel).map_or(false, |d| d.code);
        let prev = old.get(k).cloned().unwrap_or_default();
        let bit = |o: usize| r[(base + o) / 8] >> ((base + o) & 7) & 1 != 0 || prev.iter().any(|&(a, b)| (a..=b).contains(&o));
        let mut ranges = Vec::new();
        let mut o = 0;
        while o < 0x10000 {
            if bit(o) {
                let s = o;
                while o < 0x10000 && bit(o) {
                    o += 1;
                }
                ranges.push(format!("{s:04x}-{:04x}", o - 1));
            } else {
                o += 1;
            }
        }
        out += &format!("seg{} {} {}\n", k + 1, if code { "code" } else { "data" }, ranges.join(" "));
    }
    // the sound driver images (this run's only: their bases change)
    for (name, base) in &m.hle.drivers {
        let b = *base as usize;
        let bit = |o: usize| r[(b + o) / 8] >> ((b + o) & 7) & 1 != 0;
        let mut ranges = Vec::new();
        let mut o = 0;
        while o < 0x3000 {
            if bit(o) {
                let s = o;
                while o < 0x3000 && bit(o) {
                    o += 1;
                }
                ranges.push(format!("{s:04x}-{:04x}", o - 1));
            } else {
                o += 1;
            }
        }
        out += &format!("drv {name} {}\n", ranges.join(" "));
    }
    let _ = std::fs::write(path, out);
}

/// a JAZZ_READMAP file: per segment (index 0 = seg1) its offset ranges
fn parse_ranges(t: &str) -> Vec<Vec<(usize, usize)>> {
    t.lines()
        .map(|l| {
            l.split_whitespace()
                .skip(2)
                .filter_map(|r| {
                    let (a, b) = r.split_once('-')?;
                    Some((usize::from_str_radix(a, 16).ok()?, usize::from_str_radix(b, 16).ok()?))
                })
                .collect()
        })
        .collect()
}

/// JAZZ_STRIP_CODE=readmap (experiment): fill the EXE's code segments with
/// CCh except the ranges the read map lists and the hook traps, to show
/// which original bytes a port run still needs
fn strip_code(m: &mut Machine, st: &PortState, path: &str) {
    let keep = parse_ranges(&std::fs::read_to_string(path).unwrap_or_default());
    let mut n = 0usize;
    for (k, &sel) in m.hle.seg_sels.clone().iter().enumerate() {
        if !m.hw.descriptor(sel).map_or(false, |d| d.code) {
            continue;
        }
        let base = m.hw.sel_base(sel) as usize;
        let ranges = keep.get(k).cloned().unwrap_or_default();
        for o in 0..0x10000usize {
            let lin = base + o;
            if ranges.iter().any(|&(a, b)| (a..=b).contains(&o)) || st.entry.iter().any(|&e| (e as usize..e as usize + 3).contains(&lin)) {
                continue;
            }
            m.hw.ram[lin] = 0xCC;
            n += 1;
        }
    }
    eprintln!("[port] stripped {n} code bytes");
}

pub fn report(m: &mut Machine) {
    if std::env::var_os("JAZZ_MASI_SELFTEST").is_some() {
        if let Err(e) = game::masi_selftest(m) {
            eprintln!("[masi] self-test: {e}");
        }
    }
    write_readmap(m);
    if let Some(st) = state(m) {
        let total: u64 = st.calls.iter().sum();
        if total == 0 {
            return;
        }
        eprintln!("[port] calls into Rust routines: {total}; verified {}; mismatches {}", st.verified.iter().sum::<u64>(), st.failures.len());
        if st.direct {
            eprintln!("[port] direct (no trap) calls: {}; x86 instructions executed: {} (virtual time: {} instructions)", st.direct_calls, m.cpu.executed, m.cpu.icount);
        }
        if std::env::var("JAZZ_PORT_REPORT").is_ok() {
            for (i, h) in st.hooks.iter().enumerate() {
                eprintln!("    {:>9} calls {:>5} verified  {} (seg{}:{:04x}){}", st.calls[i], st.verified[i], h.name, h.seg, h.off, if st.calls[i] == 0 { "  <-- NOT EXERCISED" } else { "" });
            }
        }
    }
}

// ----------------------------------------------------------------------
// Helpers for decompiled code operating on the game's memory.

/// Stack-frame view at function entry (before the callee's prologue).
pub struct Entry {
    sp_lin: u32,
}

impl Entry {
    pub fn new(m: &Machine) -> Self {
        let sp = hook_entry(m).map_or(m.cpu.r[ESP] & 0xFFFF, |(sp, _)| sp as u32);
        Entry { sp_lin: m.cpu.lin(SS, sp) }
    }
    /// Pascal argument word at byte offset `o` above the far return address.
    pub fn w(&self, m: &mut Machine, o: u32) -> u16 {
        Bus::rd16(&mut m.hw, self.sp_lin + 4 + o)
    }
    pub fn b(&self, m: &mut Machine, o: u32) -> u8 {
        Bus::rd8(&mut m.hw, self.sp_lin + 4 + o)
    }
    /// Argument byte of a *near* routine.
    pub fn nb(&self, m: &mut Machine, o: u32) -> u8 {
        Bus::rd8(&mut m.hw, self.sp_lin + 2 + o)
    }
    /// Argument word of a *near* routine (only the return IP is on the stack).
    pub fn nw(&self, m: &mut Machine, o: u32) -> u16 {
        Bus::rd16(&mut m.hw, self.sp_lin + 2 + o)
    }
    /// Linear address of the stack word `o` bytes above the (near) return IP.
    pub fn sp_lin_plus(&self, o: u32) -> u32 {
        self.sp_lin + 2 + o
    }
    /// Far pointer argument (offset at o, selector at o+2).
    pub fn ptr(&self, m: &mut Machine, o: u32) -> FarPtr {
        FarPtr { off: self.w(m, o), sel: self.w(m, o + 2) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FarPtr {
    pub sel: u16,
    pub off: u16,
}

impl FarPtr {
    pub fn base(&self, m: &Machine) -> u32 {
        m.hw.sel_base(self.sel)
    }
    /// Linear address of byte `i` (16-bit offset wrap within the segment).
    pub fn at(&self, m: &Machine, i: u16) -> u32 {
        self.base(m).wrapping_add(self.off.wrapping_add(i) as u32)
    }
    pub fn rd8(&self, m: &mut Machine, i: u16) -> u8 {
        let a = self.at(m, i);
        Bus::rd8(&mut m.hw, a)
    }
    pub fn wr8(&self, m: &mut Machine, i: u16, v: u8) {
        let a = self.at(m, i);
        Bus::wr8(&mut m.hw, a, v)
    }
    /// Word at offset `i` (each byte wraps within the segment).
    pub fn rd16(&self, m: &mut Machine, i: u16) -> u16 {
        self.rd8(m, i) as u16 | (self.rd8(m, i.wrapping_add(1)) as u16) << 8
    }
    pub fn wr16(&self, m: &mut Machine, i: u16, v: u16) {
        self.wr8(m, i, v as u8);
        self.wr8(m, i.wrapping_add(1), (v >> 8) as u8);
    }
}

/// Perform the routine's return (pop return address and arguments).
pub fn ret(m: &mut Machine, r: Ret) -> Result<(), String> {
    if let Some((_, framed)) = state_mut(m).and_then(|p| p.active.pop()) {
        if framed {
            // leave
            let bp = m.cpu.bp();
            m.cpu.set16(ESP, bp);
            let v = m.cpu.pop16(&mut m.hw);
            m.cpu.set16(EBP, v);
        }
    }
    match r {
        Ret::Far(n) => {
            let ip = m.cpu.pop16(&mut m.hw) as u32;
            let cs = m.cpu.pop16(&mut m.hw);
            m.cpu.load_seg(&mut m.hw, CS, cs).map_err(|f| format!("{f:?}"))?;
            m.cpu.eip = ip;
            let sp = (m.cpu.r[ESP] as u16).wrapping_add(n);
            m.cpu.set16(ESP, sp);
        }
        Ret::Near(n) => {
            let ip = m.cpu.pop16(&mut m.hw) as u32;
            m.cpu.eip = ip;
            let sp = (m.cpu.r[ESP] as u16).wrapping_add(n);
            m.cpu.set16(ESP, sp);
        }
        Ret::Join(off) => m.cpu.eip = off as u32,
        Ret::Joins(_) => return Err("a Ret::Joins hook ends with join_to".into()),
        Ret::Iret => {
            let ip = m.cpu.pop16(&mut m.hw) as u32;
            let cs = m.cpu.pop16(&mut m.hw);
            let fl = m.cpu.pop16(&mut m.hw) as u32;
            m.cpu.load_seg(&mut m.hw, CS, cs).map_err(|f| format!("{f:?}"))?;
            m.cpu.eip = ip;
            let mask = crate::cpu::FLAGS_WRITABLE & 0xFFFF;
            m.cpu.flags = (m.cpu.flags & !mask) | (fl & mask) | 2;
        }
    }
    Ok(())
}

/// DGROUP (autodata) linear address of a global at offset `o`.
pub fn ds(m: &Machine, o: u16) -> u32 {
    m.hle.seg_bases[10] + o as u32
}
pub fn g8(m: &mut Machine, o: u16) -> u8 {
    let a = ds(m, o);
    Bus::rd8(&mut m.hw, a)
}
pub fn s8(m: &mut Machine, o: u16, v: u8) {
    let a = ds(m, o);
    Bus::wr8(&mut m.hw, a, v)
}
pub fn g16(m: &mut Machine, o: u16) -> u16 {
    let a = ds(m, o);
    Bus::rd16(&mut m.hw, a)
}
pub fn s16(m: &mut Machine, o: u16, v: u16) {
    let a = ds(m, o);
    Bus::wr16(&mut m.hw, a, v)
}

/// Far-call `sel:off` on the emulated CPU from Rust and run until it returns
/// (registers/arguments are set up by the caller, pascal convention).
/// Used for code that is not decompiled (yet) and for the MASI sound drivers.
pub fn call_far(m: &mut Machine, sel: u16, off: u16) -> Result<(), String> {
    let (ts, to) = m.hle.thunk(&mut m.hw, ID_PORT_RET, &[]);
    m.cpu.push16(&mut m.hw, ts);
    m.cpu.push16(&mut m.hw, to as u16);
    enter_nested(m, sel, off)
}

/// Waits run in Rust (`wait_until`) instead of the emulated stub loops
/// (default; JAZZ_RUST_WAIT=0 keeps the stubs)
pub fn rust_wait() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("JAZZ_RUST_WAIT").map_or(true, |v| v != "0"))
}

/// Rust waits are used outside shadow verification only: there the code
/// runs without interrupts or device servicing, as the stub loop does
pub fn rust_wait_now(m: &Machine) -> bool {
    rust_wait() && state(m).map_or(true, |p| !p.verifying && !p.sandbox)
}

/// Phase 2: wait in Rust until `done` holds. Each poll costs `iter`
/// instructions of virtual time; whole polls are skipped up to the next
/// event (device, input, or `limit(m)`, the condition's own next change).
/// A hardware interrupt arriving while IF is set is taken between polls:
/// its handler is called as the CPU would (flags pushed, far call, IRET).
pub fn wait_until(
    m: &mut Machine,
    iter: u64,
    limit: impl Fn(&Machine) -> u64,
    done: impl FnMut(&mut Machine) -> bool,
) -> Result<(), String> {
    as_nested(m, |m| wait_until_body(m, iter, limit, done))
}

/// Run `f` as nested code: the replay feeder feeds input only while a Rust
/// routine runs code nested (call_depth > 0), as it does inside the stub
/// loops these waits replace (an interrupt's input would otherwise wait
/// until the hook returns to the top level)
fn as_nested<T>(m: &mut Machine, f: impl FnOnce(&mut Machine) -> T) -> T {
    if let Some(p) = state_mut(m) {
        p.call_depth += 1;
    }
    let r = f(m);
    if let Some(p) = state_mut(m) {
        p.call_depth -= 1;
    }
    r
}

fn wait_until_body(
    m: &mut Machine,
    iter: u64,
    limit: impl Fn(&Machine) -> u64,
    mut done: impl FnMut(&mut Machine) -> bool,
) -> Result<(), String> {
    loop {
        if done(m) {
            return Ok(());
        }
        if m.exited.is_some() {
            return Err("program exited inside a wait".into());
        }
        if m.quit {
            return Err("quit inside a wait".into());
        }
        if m.hw.now >= m.deadline {
            return Err("run time limit reached inside a wait".into());
        }
        let lim = limit(m);
        if let Some(vec) = m.wait_advance(iter, lim) {
            take_interrupt(m, vec)?;
        }
    }
}

/// Phase 2: wait in Rust until a hardware interrupt has been taken (for
/// loops whose every pass is the same until an interrupt changes state);
/// each pass costs `iter` instructions of virtual time
pub fn wait_interrupt(m: &mut Machine, iter: u64) -> Result<(), String> {
    as_nested(m, |m| wait_interrupt_body(m, iter))
}

fn wait_interrupt_body(m: &mut Machine, iter: u64) -> Result<(), String> {
    loop {
        if m.exited.is_some() {
            return Err("program exited inside a wait".into());
        }
        if m.quit {
            return Err("quit inside a wait".into());
        }
        if m.hw.now >= m.deadline {
            return Err("run time limit reached inside a wait".into());
        }
        if let Some(vec) = m.wait_advance(iter, u64::MAX) {
            return take_interrupt(m, vec);
        }
    }
}

/// Call the protected-mode handler of interrupt `vec` from Rust
fn take_interrupt(m: &mut Machine, vec: u8) -> Result<(), String> {
    let (sel, off) = m.hw.pm_vec[vec as usize];
    let fl = m.cpu.flags as u16;
    m.cpu.push16(&mut m.hw, fl);
    m.cpu.flags &= !(IF | TF);
    m.cpu.halted = false;
    call_far(m, sel, off as u16)?;
    // the handler's IRET restored the flags
    Ok(())
}

/// A plain `retf` byte inside each code segment (an instruction of an
/// ordinary function, never a hook entry). `call_near` returns through it.
const SEG_RETF: [u16; 10] = [0x018b, 0x79c7, 0x550b, 0x12cd, 0x8f78, 0x05dc, 0x329d, 0x3d2a, 0x01c1, 0x0107];

/// Near-call an original routine in code segment `seg` (1-based) from Rust:
/// the far return to the trap is pushed below the pascal arguments, and the
/// near return address points at a `retf` in that segment, so the callee's
/// `ret n` drops its arguments and the `retf` lands in the trap.
pub fn call_near(m: &mut Machine, seg: usize, off: u16, args: &[u16]) -> Result<(), String> {
    call_near_pre(m, seg, off, 0, args)
}

/// `call_near` when the first `pre` argument words were already pushed by
/// the caller (Pascal argument lists that span another call): the far
/// return to the trap is slid underneath them.
/// Near-call original code at `off` in the running driver (`seg` =
/// SEG_MLPR / SEG_SB; CS is the driver's code selector), returning
/// through the entry trap of one of that driver's hooks, as `call_near`.
pub fn call_near_drv(m: &mut Machine, seg: u8, off: u16) -> Result<(), String> {
    let (target, hoff) = {
        let st = state(m).ok_or("port state missing")?;
        st.hooks.iter().zip(&st.entry).find(|(h, _)| h.seg == seg).map(|(h, &e)| (e, h.off)).ok_or("no hook in that driver")?
    };
    let sp_after = m.cpu.sp();
    m.cpu.push16(&mut m.hw, hoff);
    let sel = m.cpu.sreg[CS];
    // a routine that is a lone `ret` (the drivers' no-op table entries,
    // e.g. SB 02F3h, 2667h): the call leaves only its pushed return
    // address below SP, so do just that
    if m.hw.read_bytes(m.hw.sel_base(sel).wrapping_add(off as u32), 1)[0] == 0xC3 {
        m.cpu.pop16(&mut m.hw);
        return Ok(());
    }
    state_mut(m).unwrap().near_rets.push((target, sp_after));
    let depth0 = state(m).unwrap().near_rets.len();
    let r = enter_nested(m, sel, off);
    state_mut(m).unwrap().near_rets.truncate(depth0 - 1);
    r
}

pub fn call_near_pre(m: &mut Machine, seg: usize, off: u16, pre: usize, args: &[u16]) -> Result<(), String> {
    // Return target: the entry of a ported routine in the callee's segment
    // (always a trap). Arriving there with exactly the SP the callee's
    // `ret n` leaves is the return; a real call to that routine arrives
    // deeper. This keeps the stack exactly as with a real near call, which
    // matters: original code reads uninitialised locals (stale frames).
    let base = m.hle.seg_bases[seg - 1];
    let target = {
        let st = state(m).ok_or("port state missing")?;
        st.hooks.iter().zip(&st.entry).find(|(h, _)| h.seg as usize == seg).map(|(_, &e)| e)
    };
    let Some(target) = target else {
        // no hook in that segment: fall back to the retf bounce (4 bytes deeper)
        let mut held = Vec::with_capacity(pre);
        for _ in 0..pre {
            held.push(m.cpu.pop16(&mut m.hw));
        }
        let (ts, to) = m.hle.thunk(&mut m.hw, ID_PORT_RET, &[]);
        m.cpu.push16(&mut m.hw, ts);
        m.cpu.push16(&mut m.hw, to as u16);
        for &a in held.iter().rev() {
            m.cpu.push16(&mut m.hw, a);
        }
        for &a in args {
            m.cpu.push16(&mut m.hw, a);
        }
        m.cpu.push16(&mut m.hw, SEG_RETF[seg - 1]);
        let sel = m.hle.seg_sels[seg - 1];
        return enter_nested(m, sel, off);
    };
    let sp_after = m.cpu.sp().wrapping_add(2 * pre as u16);
    for &a in args {
        m.cpu.push16(&mut m.hw, a);
    }
    m.cpu.push16(&mut m.hw, (target - base) as u16);
    state_mut(m).unwrap().near_rets.push((target, sp_after));
    let sel = m.hle.seg_sels[seg - 1];
    let depth0 = state(m).unwrap().near_rets.len();
    let r = enter_nested(m, sel, off);
    // on an error path the entry may still be pending
    state_mut(m).unwrap().near_rets.truncate(depth0 - 1);
    r
}

/// Is the trap just hit (EIP after it) the pending `call_near` return?
fn near_ret_hit(m: &mut Machine) -> bool {
    let Some(p) = state(m) else { return false };
    let Some(&(lin, sp)) = p.near_rets.last() else { return false };
    let here = m.cpu.lin(CS, m.cpu.eip.wrapping_sub(3));
    if here == lin && m.cpu.sp() == sp {
        state_mut(m).unwrap().near_rets.pop();
        true
    } else {
        false
    }
}

fn enter_nested(m: &mut Machine, sel: u16, off: u16) -> Result<(), String> {
    let (cs0, ip0) = (m.cpu.sreg[CS], m.cpu.eip);
    m.cpu.load_seg(&mut m.hw, CS, sel).map_err(|f| format!("call_far {sel:04x}:{off:04x}: {f:?}"))?;
    m.cpu.eip = off as u32;
    if direct_run(m)? {
        m.cpu.load_seg(&mut m.hw, CS, cs0).map_err(|f| format!("{f:?}"))?;
        m.cpu.eip = ip0;
        return Ok(());
    }
    let if0 = m.cpu.flags & IF;
    let r = run_nested(m, if0);
    // back in the Rust routine's own context (it performs the return itself)
    m.cpu.load_seg(&mut m.hw, CS, cs0).map_err(|f| format!("{f:?}"))?;
    m.cpu.eip = ip0;
    r
}

/// An HLE service thunk at CS:IP (DOS / BIOS / DPMI / KERNEL: `F1 id`
/// then `iret`, `retf`, `retf n`, or INT 8's `int 1Ch / F1 EOI / iret`):
/// dispatch it and carry out its tail as the CPU would (one instruction
/// each). False (nothing done) for anything else, and when a service
/// blocks (hle.idle: the CPU path re-runs its trap and skips time).
fn direct_thunk(m: &mut Machine) -> Result<bool, String> {
    if m.cpu.sreg[CS] != m.hw.thunk_sel {
        return Ok(false);
    }
    let lin = m.cpu.lin(CS, m.cpu.eip) as usize;
    if lin + 3 > m.hw.ram.len() || m.hw.ram[lin] != 0xF1 {
        return Ok(false);
    }
    let id = u16::from_le_bytes([m.hw.ram[lin + 1], m.hw.ram[lin + 2]]);
    if id >= ID_PORT || id == ID_PORT_RET {
        return Ok(false);
    }
    // only thunks whose tail this handles
    let tail = m.hw.ram[lin + 3];
    if !matches!(tail, 0xCF | 0xCB | 0xCA | 0xCD) {
        return Ok(false);
    }
    m.cpu.eip = m.cpu.eip.wrapping_add(3);
    m.cpu.icount += 1;
    crate::hle::dispatch(m, id)?;
    if let Some((w, l)) = m.hle.level_loaded.take() {
        m.each_ext(|e, m| e.on_level(m, w, l));
    }
    if m.hle.idle || m.exited.is_some() || m.quit {
        return Ok(false);
    }
    loop {
        if m.cpu.sreg[CS] != m.hw.thunk_sel {
            return Ok(true); // the service moved control itself
        }
        let a = m.cpu.lin(CS, m.cpu.eip) as usize;
        let op = m.hw.ram[a];
        m.cpu.icount += 1;
        match op {
            0xCF | 0xCB | 0xCA => {
                let ip = m.cpu.pop16(&mut m.hw);
                let cs = m.cpu.pop16(&mut m.hw);
                if op == 0xCF {
                    let fl = m.cpu.pop16(&mut m.hw);
                    m.cpu.flags = (m.cpu.flags & 0xFFFF_0000) | fl as u32 | 2;
                } else if op == 0xCA {
                    let n = u16::from_le_bytes([m.hw.ram[a + 1], m.hw.ram[a + 2]]);
                    let sp = m.cpu.sp().wrapping_add(n);
                    m.cpu.set16(ESP, sp);
                }
                m.cpu.load_seg(&mut m.hw, CS, cs).map_err(|f| format!("{f:?}"))?;
                m.cpu.eip = ip as u32;
                return Ok(true);
            }
            0xCD => {
                let n = m.hw.ram[a + 1];
                m.cpu.eip = m.cpu.eip.wrapping_add(2);
                m.cpu.interrupt(&mut m.hw, n).map_err(|f| format!("int {n:02x}: {f:?}"))?;
                // the handler: a thunk or a ported routine (the caller's
                // loop continues there); its iret comes back here
                if direct_thunk(m)? {
                    continue;
                }
                return Ok(true);
            }
            0xF1 => {
                let id = u16::from_le_bytes([m.hw.ram[a + 1], m.hw.ram[a + 2]]);
                m.cpu.eip = m.cpu.eip.wrapping_add(3);
                crate::hle::dispatch(m, id)?;
                if m.hle.idle || m.exited.is_some() || m.quit {
                    return Ok(false);
                }
            }
            _ => return Ok(true), // anything else: the caller decides
        }
    }
}

/// One instruction of the game's generated sprite code (see direct_compiled).
#[derive(Clone, Copy)]
enum Sop {
    MovB(u16, u8),   // mov byte [si+d], ib
    MovW(u16, u16),  // mov word [si+d], iw
    RolAl,           // rol al,1
    AdcSi,           // adc si,0
    AdcDi,           // adc di,0
    MovSiDi,         // mov si,di
    Out,             // out dx,al
    Add(usize, u32), // add reg,imm
    AddR(usize, usize),
    Inc(usize),
    Movsb,
    MovSi(u16),
    Retf,
}

/// Decode generated code from `a` up to its `retf`; None at anything outside
/// the emitters' instruction set (the CPU runs it then).
fn decode_compiled(ram: &[u8], mut a: usize, out: &mut Vec<Sop>) -> bool {
    out.clear();
    let b = |i: usize| ram.get(i).copied();
    let w = |i: usize| Some(u16::from_le_bytes([ram.get(i).copied()?, ram.get(i + 1).copied()?]));
    while out.len() < 65536 {
        let Some(op) = b(a) else { return false };
        let (s, n) = match (op, b(a + 1)) {
            (0xC6, Some(0x44)) => match (b(a + 2), b(a + 3)) {
                (Some(d), Some(v)) => (Sop::MovB(d as i8 as i16 as u16, v), 4),
                _ => return false,
            },
            (0xC6, Some(0x84)) => match (w(a + 2), b(a + 4)) {
                (Some(d), Some(v)) => (Sop::MovB(d, v), 5),
                _ => return false,
            },
            (0xC7, Some(0x44)) => match (b(a + 2), w(a + 3)) {
                (Some(d), Some(v)) => (Sop::MovW(d as i8 as i16 as u16, v), 5),
                _ => return false,
            },
            (0xC7, Some(0x84)) => match (w(a + 2), w(a + 4)) {
                (Some(d), Some(v)) => (Sop::MovW(d, v), 6),
                _ => return false,
            },
            (0xD0, Some(0xC0)) => (Sop::RolAl, 2),
            (0x83, Some(0xD6)) if b(a + 2) == Some(0) => (Sop::AdcSi, 3),
            (0x83, Some(0xD7)) if b(a + 2) == Some(0) => (Sop::AdcDi, 3),
            (0x8B, Some(0xF7)) => (Sop::MovSiDi, 2),
            (0xEE, _) => (Sop::Out, 1),
            (0x81, Some(m @ (0xC6 | 0xC7))) => match w(a + 2) {
                Some(v) => (Sop::Add(if m == 0xC6 { ESI } else { EDI }, v as u32), 4),
                None => return false,
            },
            (0x83, Some(m @ (0xC6 | 0xC7))) => match b(a + 2) {
                Some(v) => (Sop::Add(if m == 0xC6 { ESI } else { EDI }, v as i8 as i16 as u16 as u32), 3),
                None => return false,
            },
            (0x03, Some(0xF9)) => (Sop::AddR(EDI, ECX), 2),
            (0x03, Some(0xF8)) => (Sop::AddR(EDI, EAX), 2),
            (0x03, Some(0xF0)) => (Sop::AddR(ESI, EAX), 2),
            (0x47, _) => (Sop::Inc(EDI), 1),
            (0x46, _) => (Sop::Inc(ESI), 1),
            (0x40, _) => (Sop::Inc(EAX), 1),
            (0x05, _) => match w(a + 1) {
                Some(v) => (Sop::Add(EAX, v as u32), 3),
                None => return false,
            },
            (0xBE, _) => match w(a + 1) {
                Some(v) => (Sop::MovSi(v), 3),
                None => return false,
            },
            (0xA4, _) => (Sop::Movsb, 1),
            (0xCB, _) => {
                out.push(Sop::Retf);
                return true;
            }
            _ => return false,
        };
        out.push(s);
        a += n;
    }
    false
}

/// The game's compiled sprites: x86 it generates into heap blocks at run
/// time (three emitters in game.rs) and calls with DS=ES=A000h, DX=3C5h.
/// Straight-line code from a small instruction set ending in `retf`:
/// interpreted here instruction for instruction (same bus accesses, flags
/// and virtual time), so no CPU is needed for it. False (nothing done) for
/// anything else.
fn direct_compiled(m: &mut Machine) -> Result<bool, String> {
    let cs = m.cpu.sreg[CS];
    if cs == m.hw.thunk_sel || m.cpu.cs_big || m.cpu.getf(DF) || m.hle.seg_sels.iter().any(|&s| s == cs || s + 8 == cs) {
        return Ok(false);
    }
    thread_local!(static OPS: std::cell::RefCell<Vec<Sop>> = Default::default());
    let mut ops = OPS.with(|o| std::mem::take(&mut *o.borrow_mut()));
    let ok = decode_compiled(&m.hw.ram[..], m.cpu.lin(CS, m.cpu.eip) as usize, &mut ops);
    let r = if ok { Ok(run_compiled(m, &ops)?) } else { Ok(false) };
    OPS.with(|o| *o.borrow_mut() = ops);
    r
}

fn run_compiled(m: &mut Machine, ops: &[Sop]) -> Result<bool, String> {
    let (ds, es) = (m.cpu.sbase[DS], m.cpu.sbase[ES]);
    let r16 = |m: &Machine, r: usize| m.cpu.r[r] & 0xFFFF;
    for &op in ops {
        m.cpu.icount += 1;
        match op {
            Sop::MovB(d, v) => {
                let a = ds.wrapping_add(r16(m, ESI).wrapping_add(d as u32) & 0xFFFF);
                m.hw.wr8(a, v);
            }
            Sop::MovW(d, v) => {
                let a = ds.wrapping_add(r16(m, ESI).wrapping_add(d as u32) & 0xFFFF);
                m.hw.wr16(a, v);
            }
            Sop::RolAl => {
                let al = m.cpu.r[EAX] as u8;
                let r = al.rotate_left(1);
                m.cpu.r[EAX] = (m.cpu.r[EAX] & !0xFF) | r as u32;
                m.cpu.setf(CF, r & 1 != 0);
                m.cpu.setf(OF, ((r >> 7) ^ (r & 1)) != 0);
            }
            Sop::AdcSi | Sop::AdcDi => {
                let reg = if matches!(op, Sop::AdcSi) { ESI } else { EDI };
                let c = m.cpu.flags & CF;
                let v = m.cpu.add(r16(m, reg), 0, c, 16);
                m.cpu.set16(reg, v as u16);
            }
            Sop::MovSiDi => {
                let v = r16(m, EDI);
                m.cpu.set16(ESI, v as u16);
            }
            Sop::Out => {
                let (dx, al) = (r16(m, EDX) as u16, m.cpu.r[EAX] & 0xFF);
                m.hw.port_out(dx, al, 8, m.cpu.icount);
            }
            Sop::Add(reg, v) => {
                let r = m.cpu.add(r16(m, reg), v, 0, 16);
                m.cpu.set16(reg, r as u16);
            }
            Sop::AddR(d, s) => {
                let r = m.cpu.add(r16(m, d), r16(m, s), 0, 16);
                m.cpu.set16(d, r as u16);
            }
            Sop::Inc(reg) => {
                let r = m.cpu.inc(r16(m, reg), 16);
                m.cpu.set16(reg, r as u16);
            }
            Sop::MovSi(v) => m.cpu.set16(ESI, v),
            Sop::Movsb => {
                let (si, di) = (r16(m, ESI), r16(m, EDI));
                let v = m.hw.rd8(ds.wrapping_add(si));
                m.hw.wr8(es.wrapping_add(di), v);
                m.cpu.set16(ESI, si.wrapping_add(1) as u16);
                m.cpu.set16(EDI, di.wrapping_add(1) as u16);
            }
            Sop::Retf => {
                let ip = m.cpu.pop16(&mut m.hw);
                let cs = m.cpu.pop16(&mut m.hw);
                m.cpu.load_seg(&mut m.hw, CS, cs).map_err(|f| format!("{f:?}"))?;
                m.cpu.eip = ip as u32;
            }
        }
    }
    Ok(true)
}

/// JAZZ_DIRECT_SKIP=a,b: those routines always take the CPU path (debug)
fn direct_skip() -> &'static [String] {
    static V: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    V.get_or_init(|| std::env::var("JAZZ_DIRECT_SKIP").map(|v| v.split(',').map(String::from).collect()).unwrap_or_default())
}

/// JAZZ_DIRECT: while CS:IP is the entry of a ported routine, dispatch it
/// straight away (what its trap would do); true once the call has returned
/// (the `call_far` return thunk, or this `call_near`'s return trap).
/// Anything else (original code, a verification) continues on the CPU.
fn direct_run(m: &mut Machine) -> Result<bool, String> {
    let ret_thunk = [0xF1, ID_PORT_RET as u8, (ID_PORT_RET >> 8) as u8];
    loop {
        let Some(st) = state(m) else { return Ok(false) };
        if !st.direct || st.verifying || st.sandbox {
            return Ok(false);
        }
        let lin = m.cpu.lin(CS, m.cpu.eip);
        let a = lin as usize;
        if a + 3 <= m.hw.ram.len() && m.hw.ram[a..a + 3] == ret_thunk {
            return Ok(true);
        }
        let Some(&i) = st.entry_map.get(&lin) else {
            if direct_thunk(m)? || direct_compiled(m)? {
                continue;
            }
            return Ok(false);
        };
        if direct_skip().iter().any(|n| *n == st.hooks[i].name) {
            return Ok(false);
        }
        if let Some(&(nl, sp)) = st.near_rets.last() {
            if nl == lin && m.cpu.sp() == sp {
                state_mut(m).unwrap().near_rets.pop();
                return Ok(true);
            }
        }
        if lin == m.cpu.probe {
            m.probe_hit();
            // the CPU path ends its slice here: the next one feeds input,
            // services devices and takes a pending interrupt before the
            // routine's trap runs
            m.probe_stop = false;
            if let Some(vec) = m.slice_boundary() {
                take_interrupt(m, vec)?;
            }
        }
        if std::env::var_os("JAZZ_DIRECT_LOG").is_some() {
            thread_local!(static SEEN: std::cell::RefCell<std::collections::HashSet<usize>> = Default::default());
            if SEEN.with(|v| v.borrow_mut().insert(i)) {
                eprintln!("[direct] {} frame {}", state(m).unwrap().hooks[i].name, m.probe_hits);
            }
        }
        state_mut(m).unwrap().direct_calls += 1;
        m.cpu.eip = m.cpu.eip.wrapping_add(3);
        // nested like a call through run_nested (call_depth + 1): the
        // replay feeder feeds input only inside nested code
        as_nested(m, |m| dispatch(m, ID_PORT + i as u16))?;
        if m.exited.is_some() || m.quit {
            return Ok(false);
        }
    }
}

/// Execute `INT n` from Rust through the installed handler chain (e.g.
/// BP7's INT 21h hook, then DOS), as the original `int` instruction would.
pub fn soft_int(m: &mut Machine, n: u8) -> Result<(), String> {
    let (cs0, ip0) = (m.cpu.sreg[CS], m.cpu.eip);
    let (ts, to) = m.hle.thunk(&mut m.hw, ID_PORT_RET, &[]);
    m.cpu.load_seg(&mut m.hw, CS, ts).map_err(|f| format!("{f:?}"))?;
    m.cpu.eip = to;
    let if0 = m.cpu.flags & IF; // before INT clears it
    m.cpu.interrupt(&mut m.hw, n).map_err(|f| format!("int {n:02x}: {f:?}"))?;
    // a ported handler (e.g. the RTL's INT 21h hook) runs without its trap
    if direct_run(m)? {
        m.cpu.load_seg(&mut m.hw, CS, cs0).map_err(|f| format!("{f:?}"))?;
        m.cpu.eip = ip0;
        return Ok(());
    }
    let r = run_nested(m, if0);
    m.cpu.load_seg(&mut m.hw, CS, cs0).map_err(|f| format!("{f:?}"))?;
    m.cpu.eip = ip0;
    r
}

/// `if_after`: IF value the nested code would leave were no interrupts
/// masked (restored after a verifying run, which masks them).
fn run_nested(m: &mut Machine, if_after: u32) -> Result<(), String> {
    let verifying = state(m).map_or(false, |p| p.verifying);
    let depth = {
        let p = state_mut(m).unwrap();
        p.call_depth += 1;
        p.call_depth
    };
    let result = if verifying {
        // pure: same conditions as the shadow original (no async interrupts)
        let _ = if_after;
        m.cpu.flags &= !IF;
        let r = loop {
            match m.cpu.step(&mut m.hw) {
                Ok(None) => {}
                Ok(Some(crate::cpu::Exit::Hle(id))) if id == ID_PORT_RET => break Ok(()),
                Ok(Some(crate::cpu::Exit::Hle(id))) if id >= ID_PORT && near_ret_hit(m) => break Ok(()),
                Ok(Some(crate::cpu::Exit::Hle(id))) => {
                    if let Err(e) = crate::hle::dispatch(m, id) {
                        break Err(e);
                    }
                }
                // the Rust half of a verification is the live run: a logic
                // frame reached inside its nested original code counts
                Ok(Some(crate::cpu::Exit::Probe)) => {
                    if !state(m).map_or(false, |p| p.sandbox) {
                        m.probe_hit();
                    }
                }
                Ok(Some(e)) => break Err(format!("call_far: {e:?}")),
                Err(f) => break Err(format!("call_far fault {f:?}")),
            }
        };
        // the shadow original is treated the same way (IF restored on return)
        m.cpu.flags = (m.cpu.flags & !IF) | if_after;
        r
    } else {
        let saved_i0 = m.hw.slice_i0;
        // nested slices start at the *current* time: the outer slice has
        // already run (icount - slice_i0) instructions. Starting at the stale slice-start
        // `now` would roll virtual time back.
        m.hw.now = m.hw.time_at(m.cpu.icount);
        let r = loop {
            m.run_until(m.deadline.min(u64::MAX / 2))?;
            if m.hw.now >= m.deadline {
                break Err("run time limit reached inside a nested call".into());
            }
            let p = state_mut(m).unwrap();
            if p.ret_hit == depth {
                p.ret_hit = 0; // consumed: only this depth's own return counts
                break Ok(());
            }
            if m.exited.is_some() {
                break Err("program exited inside call_far".into());
            }
            if m.quit {
                break Err("quit inside a nested call".into());
            }
        };
        // restore the outer slice invariant: now == t0 + (icount - i0) * ns
        m.hw.slice_i0 = saved_i0;
        m.hw.slice_t0 = m.hw.now - (m.cpu.icount - saved_i0) * crate::machine::nsi();
        r
    };
    state_mut(m).unwrap().call_depth -= 1;
    result
}

/// HLE dispatch target for ID_PORT_RET (non-verifying path).
pub fn ret_trap(m: &mut Machine) {
    if let Some(p) = state_mut(m) {
        p.ret_hit = p.call_depth;
    }
    m.probe_stop = true; // make run_until return to call_far
}

/// A byte of code segment `seg` (1-based) as the program shipped it: where
/// a hook's 3-byte trap covers it, the saved original byte (relocation
/// operands patched by the loader are kept)
pub fn orig_code8(m: &mut Machine, seg: usize, off: u16) -> u8 {
    let lin = m.hle.seg_bases[seg - 1] + off as u32;
    if let Some(st) = state(m) {
        for (i, h) in st.hooks.iter().enumerate() {
            if h.seg as usize == seg && st.entry[i] != 0 && lin >= st.entry[i] && lin < st.entry[i] + 3 {
                return st.orig[i][(lin - st.entry[i]) as usize];
            }
        }
    }
    crate::cpu::Bus::rd8(&mut m.hw, lin)
}
pub fn orig_code16(m: &mut Machine, seg: usize, off: u16) -> u16 {
    orig_code8(m, seg, off) as u16 | (orig_code8(m, seg, off.wrapping_add(1)) as u16) << 8
}
