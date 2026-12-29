# Jazz Jackrabbit 1 (v1.3) — SDL/Rust port: project notes

Goal: a Jazz Jackrabbit 1 port whose game logic matches the original exactly.
It should run every level including Holiday Hare and keep the original 320x200
view (no OpenJazz-style enlarged view). Output is scaled, input is modern
(keyboard and gamepad), and it is SDL2-based with a software-render path.
The end product is readable decompiled Rust, checked against an oracle that
runs the original code.

## Plan

1. **Oracle runtime (done, working):** runs the unmodified JAZZ.EXE on a
   386 interpreter. KERNEL/RTM/DPMI/DOS/BIOS are emulated at the API level
   (HLE); VGA, PIT, PIC, the keyboard controller, SB16 and DMA are emulated as
   hardware. It is fully deterministic.
2. **Decompile** routine by routine into readable Rust. Each routine is
   differentially tested against the oracle: same input state, compare all
   memory and register output.
3. **Whole-game checks:** the game's own demo recordings (`MACRO.*`) and
   recorded input logs on real levels, with per-frame and state hashes,
   compared between the oracle and the port.

## Source layout (2026-12-07)

A Cargo workspace with three trees. The test scripts still use
`target/release/jazz`.

- `src/shared` (crate `shared`): code both sides use, with no emulator
  dependency. It has the VGA display model (`vga`), fonts, PNG output,
  config, the setup utility and its terminal UI, the widescreen view
  (`wide`) and logic hashing (`logic`).
- `src/baseline` (crate `baseline`, binary `jazz-baseline`): the
  emulator. It contains the CPU, the RTM/DPMI/DOS HLE, the PC hardware
  (PIT/PIC/KBC, SB, GUS), the NE loader, the unicorn lockstep, and the
  SDL and terminal front ends, which still read the emulated machine.
  `app.rs` is the run harness: options, replay, hashes, pokes and
  JAZZ_CALLS.
  - `jazz-baseline` runs the original alone. It produces the same frames
    as `jazz` with JAZZ_PORT=none (2529 frame hashes identical).
  - It has no reference to the port. Replacements plug in through
    `Machine.trap` (HLE ids >= ID_PORT and ID_PORT_RET), `Machine.port`
    (a `Box<dyn Any>` slot holding the port's PortState), `Machine.watch`,
    and `Machine.exts` (the `Extension` trait: on_start, on_frame,
    on_level). The harness gets the program's additions as an
    `app::Integration` of function pointers: list, configure, install,
    report, call_near/call_far for JAZZ_CALLS, and nested.
- `src/final` (binary `jazz`): the Rust game. It has `port/` (all ported
  routines), mods (Rhai) and the Jazz 2 moves. Mods and the moves are
  Extensions, pushed in that order, so the per-frame order is unchanged.
  `port::state()` / `state_mut()` downcast the port-state slot.
  - It still links baseline. Shadow verification and the remaining
    emulated code need the emulator in the same process.
  - End goal (user, 2026-12-07): `jazz` runs with no original binary and
    no emulator. baseline then becomes only the test oracle.
- The pre-split sources are kept in
  `~/.cache/jazz4sdl/scratch/pre-split-src.tar.gz`.

## Phase 1: what still runs as original code (2026-12-07)

Measured with every port enabled and JAZZ_PORT_VERIFY=0 (shadow
verification runs the original itself, so it is off here). Two runs: a 60 s
intro and menu run (`--headless --key 3:01`), and a 25 s LAMEPLAY 0 1
mkbot run. Tools: JAZZ_COVERAGE (which addresses ran) and JAZZ_PROFILE
(where emulated time goes; slice-start samples).

ready.py's 97.7% only counts functions in analysis/v13/functions.json.
That list misses code reached only by interrupts or by function pointers.
Original JAZZ.EXE code that still executes:

- seg1:3E8E..3F18: the timer ISR (INT 8, installed through seg7:3B7E).
  (Done since, with the keyboard ISR: port/isr.rs.)
- seg7:329E..32F4: the keyboard ISR (INT 9: key map 3DDEh, last key 3DD4h,
  flag 796h, chain via 3E3Eh when 798h = 1).
- seg6:13DE..1AE5: the per-level-type sky and row drawers, called through
  the pointer table at E49Eh, which seg5's level setup fills per sky type
  (sets 11B0/1168/135D/1395, 0CA1/0C59/0F68/0FA0, 1761/1719/1A51/1A91,
  ...). They run every frame and are among the busiest code left.
  (Done since: port/scroll.rs, see Progress below.)
- seg9:3AE2 / 3BC7: the CRT unit's text-device Open and InOutFunc
  (AssignCrt, write through BIOS or direct video), reached through the
  TextRec function pointers. (Done since: port/crt.rs.)
- seg10:1054..10DE: the System unit's DOS text-file Open function
  (TextRec pointer). (Done since: rtl.rs dos_text_open; Append's seek to
  the end, 10E1, is still called as original code, and the game never
  appends.)
- seg10:01A2: the System unit's protected-mode INT 21h hook. (Done since:
  rtl.rs int21_hook, Ret::Far(2); verified 1000 of 3.9 million calls in a
  30 s intro.)
- Kept on purpose until now: 7:223D (cut-scene wait loop), 9:379C and
  9:3A41 (CRT init and the Delay counting loop, which also runs whenever
  the game calls Delay).
- A few seg10 multi-entry stubs: 0670, 1450..1468, 1588.

Emulated code outside JAZZ.EXE:

- The port's own x86 stubs (create_stubs, selector 0087 in these runs):
  retrace waits, key-flag wait, tick32, the cheat idle loop. They exist
  so that waiting takes emulated time. In the standalone game they become
  real-time waits.
- The music and sound driver (MASI `MDRV*.MUS`, loaded as code) and its
  interrupt-time work. The profile shows non-EXE selectors 02DFh and
  0257h; check that these are the driver.

Order of work: (1) the ISRs and the seg6 row drawers (straight ports, each
verifiable); (2) the text-device functions; (3) the wait loops and stubs,
which become real-time waits once the CPU is gone; (4) the sound driver,
replaced by a native player, which is the largest single piece.

The two coverage runs above missed one more group: the seg8 behaviour
helpers. The Rust behaviour cases (`actor_bN`) call them with
`actor_call` / `actor_call_args`, but 18 of the 19 targets had no hook
(only 2E8E boss did), so any level with those objects ran them as
original code. Found by listing every `call_near`/`pcall` target in the
port that has no hook (JAZZ_PORT_LIST against the call sites).

### Progress (2026-12-07)

Scroll drawers: `port/scroll.rs` covers all 16 (four sets: Plain for
level types 0/8/9/10, Flag for type 1, Sky for type 2, Water for 6/11),
with one column and one row routine taking a `Mode`. Water: the column
counts the word 36ACh (water line - camera row) down per pixel and adds
80h below it; the row ORs every pixel with the byte 36ADh. No HH level
uses type 1 (Flag), so that set is only checked by reading.

seg8 helpers now in Rust (shadow-verified with the test levels below):
0F25 actor_chain (7), 029F actor_bridge (28), 0987/0C60
actor_spin_chain / actor_swing_chain (29/30), 059B actor_orbit (31), 07D9
actor_pendulum (32, no HH level uses it), 118B actor_stomp_boss (41),
1554 actor_swoop_boss (44), 17DB actor_pull_boss (46), 1F2F
actor_carry_boss (48), 2364 actor_blink_walker (49), 2481 actor_leap_boss
(52), 279E actor_gun_boss (59), 3481 actor_sea_boss (62), 3A3C
actor_sea_part (63, the sea boss's segments, w41), 1BC2 actor_pod (51) and
31F0 actor_homing (61). No HH level has 51 or 61; they were verified by
poking obj[4] of the first 60 object slots at frame 300 (`drawp.sh`, a
drawr.sh copy taking POKES= and TAG=): pod 1555 calls on w0.0, homing 5322
calls on w2.0 (with obj[1Bh] = 0 so its setup branch runs), no
mismatches.

Interrupt handlers: `port/isr.rs` has timer_isr (1:3E8E) and kbd_isr
(7:329E), with `Ret::Iret` (pops IP, CS, FLAGS). Shadow-verified on
LAMEPLAY 0 1 (timer 2000 of 3492 calls, keyboard 50 of 50) and
hash-identical against the original handlers. In the intro and menu the
timer ISR reports a few mismatches in selector 02BFh: that is the MASI
driver's data, reached through masi_04 (9:364A), which reads time
(the Rust ISR gets there after fewer emulated instructions). A 30 s intro
hash comparison (`JAZZ_PORT=all` vs `-timer_isr`) is identical, so it is a
verification artifact like the page-flip one.

CRT text device: `port/crt.rs` has 3AE2 crt_open, 3BC7 crt_write, 3C8C
crt_direct_write, 3D27 crt_direct_flush and 3D8F crt_bios_video (INT 10h
with SI/DI/BP/ES kept). DirectVideo (F472h) is on from CRT init until
init_video_mode, so the 11 start-up Writelns go through the direct-video
path. The writes are nested in verified sys_writeln calls; with
`JAZZ_PORT_NOVERIFY=program_start,sys_reset_text,sys_rewrite_text,sys_writeln`
crt_write verifies 11 of 11 and crt_open 2 of 2. The CheckSnow wait
(F473h, CGA only) is not reproduced: a Rust loop cannot watch the
retrace bit, and VGA never selects it.

Fresh coverage (2026-12-07, 60 s menu + 25 s LAMEPLAY 0 1, all ports):
the only EXE code still executing beyond hook traps is the cut-scene page
wait loop (7:2DC7..3014, the tail of 7:223D after cut_page_ops), the CRT
delay calibration and Delay loop (9:379C..380F, 9:3A41..3A4F). All three
poll values changed by interrupts and race them instruction by
instruction; they become real-time waits with phase 2. Outside the EXE:
the port's x86 wait stubs and the MASI sound driver.

Test aids: `~/.cache/jazz4sdl/scratch/setstart.py IN OUT X Y` copies a
level with the start cell moved (the --save dir is searched before the
game dir, so a copy there overrides the level). `drawr.sh "W L" ...`
shadow-verifies with right held and then left held, with jumps, the
3E5Ch poke (keys on), and the outer frame routines excluded from
verification so the inner ones get checked. Find object kinds with
`jj1to2 census` (~/reverse/jj1to2). With JAZZ_PORT_VERIFY above the
frame count, level_animate (which calls update_actors) is verified every
frame, and its comparison covers the behaviours nested in it; they then
show 0 verified calls of their own.

## Binaries / data

- Target: `jazz/hhp94/JAZZ.EXE` v1.3 (md5 6ec7554fe657515e0db9785cc00e99bf).
  This is the full CD release with Holiday Hare. `hhp94-saves` has an
  identical EXE. `jj95` and `shareware` are shareware builds (shareware is 1994).
- The Heroic folder has only Jazz 2, so it is not useful here.
- Format: NE executable built with Borland Pascal 7, DOS protected mode
  (16-bit RTM/DPMI16BI: `RTM.000`, `DPMI.000`).
  - 10 code segments plus autodata seg 11 (DGROUP, minalloc F70C) and stack
    seg 12 (SP 4000). Entry is seg1:0002.
  - seg10 is the BP7 System unit. seg1 is the main program: unit inits, then
    seg1:003e main, which calls seg1:2647 and seg2:75d9.
  - Imports (KERNEL ordinals, Windows numbering): 15 GlobalAlloc,
    17 GlobalFree, 18 GlobalLock, 19 GlobalUnlock, 21 GlobalHandle,
    91 InitTask, 114 __AHINCR(=8), 132 GetWinFlags, 171 AllocDStoCSAlias,
    174 __A000H, 175 AllocSelector, 176 FreeSelector,
    177 PrestoChangoSelector, 181 __B000H, 182 __B800H, 184 GlobalDOSAlloc,
    185 GlobalDOSFree, 193 __0040H.
  - RTM imports (pascal calling convention, arg bytes in parentheses):
    5 = MemAllocateBlock(size:long, attr, eventproc:ptr, var sel) (14),
    6 = MemFreeBlock(sel) (2), 21 = MemQueryFreeMem (4, returns DX:AX).
  - RTM gives every segment selector a data alias at `sel+8`. BP7 System
    writes through `CS+__AHINCR`, so the loader allocates selector pairs.
  - BP7 init saves 21 vectors with DPMI 0202/0204/0200 (table at
    seg10:0242), hooks PM INT 21h to seg10:01a2, and allocates real-mode
    callbacks for 23h/24h.
- Sound: Joshua Jensen's MASI 16-bit PM drivers (`MDRV*.MUS`, "PMOD16"
  header), loaded as code at runtime. 000=line-processing/mixer,
  002=PC speaker, 003=GUS, 004=SB series v2.90, 005=PAS.
  - `SOUNDCRD.INF` = first 0x18 bytes of the chosen driver, then a
    length byte (12), the driver filename, and NUL. Port/IRQ/DMA come from
    the `BLASTER`/`ULTRASND` env vars, which our PSP environment provides.
  - The four `MDRV004D.MUS` copies differ by 1 byte (offset 585);
    otherwise they are the same v2.90 driver.
  - The runtime writes `save/SOUNDCRD.INF` selecting MDRV004D (SB16).
- `CONFIG.000` (32 bytes): bytes 2..9 hold key scancodes
  (left, right, up, down, then 4 action keys). hhp94: 4B 4D 48 50 2D 2E 2C 36.
  Shareware: 4B 4D 48 50 38 39 1D 36 (Alt, Space, Ctrl, RShift).
- Video: mode 13h is set via BIOS, then Mode X style unchained writes
  (GC read map select reads from A000 seen at seg1:0053).
- **Frame pacing:** the game is driven by the PIT timer, not vsync.
  seg2:0634 spins until `[3E48]` (the IRQ0 tick counter) changes,
  comparing it with `[167A]`.
- The intro streams `STARTUP.0SC` with heavy LSEEK use (Eof/FileSize
  pattern, about 40k calls/s).

## Oracle architecture (src/)

| file | role |
|---|---|
| cpu.rs | 386 integer interpreter. PM segmentation with host-owned descriptors, exact flags, 16/32-bit operands and addresses. `F1 lo hi` = HLE trap. IRQs are checked after every instruction. |
| machine.rs | `Hw` (RAM 64MB, LDT, vectors, devices; implements `Bus`), `Machine` scheduler, exact skip logic, state hash |
| ne.rs | NE loader with relocation chains and selector pairs |
| hle.rs | KERNEL/RTM thunks, DPMI 0.9 host, DOS INT 21h (case-insensitive files, write overlay in `save/`), BIOS INT 10h/16h/1Ah/09h/08h, DPMI 0300 real-mode call HLE |
| vga.rs | Planar VGA: latches, write modes 0-3, chain4, CRTC start/offset/line compare, pel panning, DAC. Timing (retrace and display enable) is derived from the CRTC and misc registers. A frame is rendered at each vretrace start. |
| pc.rs | 8259 pair, 8254 (modes, latch/readback of count), 8042 keyboard (1ms per byte) |
| sb.rs | SB16 DSP 4.05 (8/16-bit, SBPro stereo, auto-init, F2 force IRQ, mixer 80/81/82), 8237 DMA (both controllers). Samples are pulled lazily; an IRQ fires at the exact block end. |
| frontend.rs | SDL2 window: 4:3 aspect or square pixels, integer scaling, software renderer fallback, keyboard → set-1 scancodes, gamepad → the game's configured keys, audio resampling to 44.1k, input recording |
| main.rs | CLI: play mode (default) or headless, replay, frame hashes, PNG dumps |

### Determinism rules (all verified)

- Virtual time = instruction count × `NS_PER_INSN` (30 ns ≈ 33 MIPS,
  486DX2-66 class), plus exact skips. Nothing reads the host clock. The DOS
  date/time is a fixed epoch headless (811000000) and is recorded in input
  logs.
- Device time is exact per instruction: `Hw::time_at(icount)`.
- IRQs are raised at exact event times. Slices end at the next event; the
  PIT, SB block end, keyboard and VGA all schedule events.
- **Poll-loop skip:** exact `mov dx,3DA/in/test/jcc` patterns are skipped in
  whole iterations, capped before the status change or next event.
- **Spin skip:** probe one iteration. If it returns to the same EIP with the
  same regs/flags/sregs and made no writes and no I/O, skip whole iterations
  to just before the next event. The probe must check IRQs per instruction
  and must re-base the slice afterwards (both were bugs, now fixed).
- Tests passed: state hash identical across host step sizes
  (997us…123ms), and identical with and without skips (`JAZZ_NOSKIP=1`).

## Usage

```
cargo build --release
./target/release/jazz                      # play (window, sound, gamepad)
./target/release/jazz --software --integer # pure software rendering
./target/release/jazz --record run.log     # record inputs
./target/release/jazz --replay run.log --frame-hashes fh.txt   # headless replay
./target/release/jazz --headless --seconds 20 --key 3:1c --dump /tmp/f
```
Debug env vars: `JAZZ_PROFILE=1` (slice EIP histogram), `JAZZ_EVLOG=file`
(IRQ/HLE event log for diffing runs), `JAZZ_NOSKIP=1`,
`JAZZ_DUMPSTATE=file`.

Tools: `tools/nedump.py` (NE layout), `tools/nedis.py EXE seg [start len]`
(disassembly annotated with relocations), `tools/sheet.py` (PNG contact
sheet), `tools/backup.sh` (Dropbox backup; systemd user timer
`jazz4sdl-backup.timer` runs it every 10 min).
Full listings: `analysis/v13/seg*.asm`.


## Findings (session 2)

- **Attract-mode demos:** `MACRO.1` is the bonus stage (it reaches 30/30
  gems), `MACRO.2` is Diamondus 1 (score 7860, no deaths), `MACRO.3` is
  Tubelectric 1. They start about 10 s after the menu is shown; loads happen
  at t≈13s, 89s and 170s headless.
- **Score:** dword `DS:E18C` holds the score divided by 10; `E45C` is the
  displayed copy. It is reset at seg1:1fd4 and added to in seg5/seg8/seg9.
- **Timer ISR:** seg1:3ebc runs at 70 Hz (PIT reload 17045). It decrements
  `[3E48]` and reloads it with 69. The level time `[3E4A]` (seconds) is ISR
  driven.
- **Compiled sprites:** the game generates code into nine ~64KB heap blocks,
  executed through `AllocDStoCSAlias` aliases. Callers are seg5:1ab4, seg5:1b6a,
  seg3:12ed, seg3:138c and seg3:0c21; they call with `DS=ES=A000` and the
  plane mask set.
- **Logic is CPU-speed independent:** DGROUP is identical at every logic
  frame across 20/30/45/90 ns per instruction, except the timing bytes listed
  in `tests/logic_mask.txt` (ISR counters, MASI voice handles, sample
  "playing" flags, the HUD's last displayed second).
- **Per-logic-frame checkpoint:** seg4:329d (panel/HUD update, ~60 per second,
  called from the level loop `seg5_6828`, which the main loop seg2_13dc
  calls).
- **Debug start:** `JAZZ LAMEPLAY <world> <level>` (the password is stored
  offset-encoded at DS:01B2), then New Game and a difficulty, starts that
  level directly. `LAMEPLAY B <n>` (separate word; n = 0..29, BONUSMAP.0nn) starts
  a bonus stage. Bonus logic frames need `JAZZ_PROBE=seg3:3dd3` (the
  palette cycle, once per bonus frame); seg4:329d never runs there.
  Arguments have any leading `-/:\` stripped and are uppercased.
  The other options are `PATH=`, `VGA`, `CONFIG`, `SETUP`/`C`.
- **Input for tests must be frame-synchronous in levels:** level loading is
  CPU-bound, so time-stamped input lands on different game frames when the
  speed differs (the port is faster). Replay files support `f FRAME OFF_NS SC`
  lines (relative to the checkpoint of logic frame FRAME) as well as
  `T_NS SC` lines.

## Verification stack

1. `tools/regress.sh`:
   - Oracle invariants: host step-size independence; skip == no-skip;
     unicorn lockstep with 0 mismatches.
   - Goldens: 14,794 video-frame hashes and 8,292 logic-frame hashes.
   - The port must give the same logic frames, with shadow verify on.
   - The original's logic must be CPU-speed independent.
2. `tools/levels.sh [secs] [regex]`: every LEVELn.www file is started via
   LAMEPLAY and driven by a seeded bot (`tools/mkbot.py`). The original and
   the port must produce identical logic frames.
3. Per-routine shadow verify (`JAZZ_PORT_VERIFY=N`): the original runs on a
   snapshot and the Rust version runs live. All RAM, VGA, regs and DF are
   compared.

## Decompilation workflow

- Function map: `tools/funcs.py` → `analysis/v13/functions.json`
  (539 functions, 63k instructions). Runtime coverage: `JAZZ_COVERAGE=file`,
  then `tools/covreport.py file [--seg N]`. The demos cover 46% of
  instructions.
- Port code lives in `src/port/`, one module per area. A `Hook` gives
  seg/off, name, return kind and which registers the original defines for
  the caller.
- Done so far: the BP7 RTL routines IOResult, StrLoad, StrStore,
  StrConcat, CharToStr, Move and FillChar.


## Setup utility, outputs, sound cards (session 3)

- `jazz --setup` (SDL window) and `jazz --setup-terminal` replace
  SETUP.EXE. The look is a cell-for-cell copy of the original: attributes
  were read from the original's text memory while it ran in our real-mode
  path (`jazz --exe SETUP.EXE`). Backdrop ▒ 0x17, bars 0x70, box frame 0x1B,
  title 0x1E, items 0x1F, selection 0x70, help panel 0x70 with █/▀/▄ edges
  0x7F/0x78.
  `JAZZ_SETUP_KEYS=down,enter,... JAZZ_SETUP_PNG=f.png jazz --setup` makes a
  scripted screenshot.
- Settings live in `save/jazz.cfg` (src/config.rs). CLI flags override them:
  `--renderer`, `--terminal`, `--framebuffer`, `--card`, `--scale`,
  `--integer`, `--linear`, `--square-pixels`, `--fullscreen`.
- What the original setup writes: `SOUNDCRD.INF` = driver header (0x18
  bytes) + len + name + NUL, plus a patched copy of the driver.
  For MDRV004D (SB): 0x248 = card type (0x40 for SB/clone, 0x42 for
  Pro/16), 0x250 = port (220h), 0x254 = IRQ. "No sound card" selects
  MDRV002D (PC speaker).
- Emulated cards: SB (DSP 2.01, mono, ~20.4 kHz from the driver),
  SB Pro (3.02, legacy stereo with the time constant covering both channels,
  10 kHz per channel), SB16 (4.05, cmd 41h + C6h, 10.05 kHz stereo), and the
  PC speaker (PIT ch2 modes 0-3 and port 61h, integrated into 44.1k).
  GUS: GF1 emulation in src/gus.rs, configured as ULTRASND=240,1,1,11,7.
  The driver patch matches SETUP.EXE: MDRV003D 0x15A=IRQ 11, 0x15E=MIDI IRQ 7,
  0x166/0x16A=DMA 1. MASI uploads samples by DRAM poke (port 3x7), runs
  16 voices (38587 Hz), and sequences on GUS timer 2 (AdLib-style ports
  2x8/2x9 + reg 45h).
  Detection quirk: port 3x3 must read back the last byte written to 3x3 or 3x5
  (MASI writes reg 0Eh=CEh and checks it).
  The demo-2 score is 7860 on SB16/GUS/SB alike. PAS falls back to SB16. AdLib is not
  an option: Jazz has no AdLib driver, since all its sound is digital (PSM).
- Period FX (frontend::AudioFx): card low-pass, hiss, 50/60 Hz hum, desktop
  or tiny speakers, 8-bit DAC, nearest resampling. `--wav out.wav`
  (headless) writes the audio through the FX.
- Outputs:
  - window, fullscreen (exclusive) and desktop fullscreen;
  - SDL renderer by name, including software and vulkan (via sdl2-compat on
    SDL3);
  - terminal: half-block truecolor/256/16/ASCII art; text screens are drawn
    as real CP437 characters; kitty keyboard protocol for key releases, with
    repeat-timeout releases on other terminals; Ctrl+C quits;
  - framebuffer: SDL kmsdrm without X/Wayland, falling back to raw /dev/fb0.
- Text mode: VGA 720x400, 9-dot characters, from the system PSF fonts
  (Uni2-VGA16) mapped to CP437. Block and shade glyphs use VGA ROM
  patterns.
- Real mode: Cpu.real, an MZ loader (hle::setup_mz), the IVT at 0, DOS
  48h/49h/4Ah, INT 10h text services, and the DOS 07h extended-key
  two-step.
- Gotcha that cost a bisect: JAZZ.EXE calls INT 10h/08h (read char/attr) at
  start-up and keeps the result. The DOS text screen must contain 0x0720
  cells. Source snapshots are now kept hourly in Dropbox/src/jazz4sdl/snapshots.
- Mods: `mods/<id>/mod.cfg` (name=, description=) and `mods/<id>/files/`
  (overrides game files when enabled). They are toggled in setup and stored
  as `mods = a,b` in jazz.cfg. A scripting API is planned.

## Rust -> original calls (port::call_far / soft_int)

Top-down porting needs Rust to call code that isn't ported yet, plus the
MASI drivers, which stay emulated as "sound card firmware". `call_far(sel,off)`
pushes a return trap (ID_PORT_RET thunk) and runs the machine until that
trap fires. `soft_int(n)` goes through the installed vector chain.
Pitfalls found and fixed:
- Restore the caller's CS:EIP afterwards, or near routines return into the
  thunk segment.
- The scheduler must end the slice right after the return trap
  (`probe_stop`); otherwise it executes past the trap.
- Match return traps to the exact nesting depth. An IRQ handler can make its
  own nested call while an outer one is in flight.
- In verify mode nested runs are pure (IF masked, like the shadow original).
  Capture IF *before* the INT, which clears it.
- Create the return-trap thunk at install time, so RAM stays comparable.
- Reading port 3DAh resets the attribute flip-flop, so a ported retrace wait
  must do a real final read.
- Register side effects matter: e.g. the MASI wrappers leave AX = driver DS.
  Verify with `Out::All` for asm helpers.

## Verifier hardening and porting helpers (session 4)

- The verify snapshot now also covers the PM, real-mode and exception
  vector tables, and PIC/PIT/keyboard/speaker. Programmed PIC masks/bases
  and PIT reload/mode/access are compared. Before this, a routine that
  installs a vector read the *new* vector during its Rust half.
- No nested verification: a hooked routine called from inside a verifying
  run is not verified itself. Verifying it reset the `verifying` flag, which
  let the scheduler deliver IRQs for the rest of the outer Rust run (an
  extra timer tick showed up in g3E42/g3E48/g3E50).
- `NO_VERIFY` (src/port/mod.rs): routines whose original waits for the
  timer, which shadow runs mask. These are `menu_present` (seg2:0634 waits
  on TickDown70) and `crt_init_io` (CRT Delay calibration on BIOS 0040:6C).
  The logic- and video-frame hashes still cover them.
- The VGA timing epoch is normalised before compares (`normalize_for_compare`).
  Rust routines take no emulated time, so a lazily recomputed epoch can start
  at another instant. That is time bookkeeping, not state. Mismatch reports
  name the VGA field and give ds:/ss: offsets for RAM differences.
- Function results: `Out::Ax/AxDx` for real functions (`result_regs()` in
  game.rs). `JAZZ_PORT_STRICT=1` audits every register of every hook. The
  differences it shows are scratch registers.
- `call_near(seg, off, args)` (alias `ncall`): calls an original *near*
  routine. The far return to the trap goes below the args. The near return
  IP points at a plain `retf` in that segment (`SEG_RETF`).
- `enter_frame(n)` / `leave_frame()` and `fr8/fr16/fw8/fw16`: a real BP7
  frame. Use it when a routine passes stack buffers to original code, or
  calls Pascal nested procedures (which take the parent's BP as static link
  and read its locals and arguments).
- Pascal argument lists that span calls (e.g. `Seek(f, FilePos(f)+n)`,
  `StrLoad`/`StrConcat` temporaries) are pushed in the original order. The
  RTL routine pops only its own arguments.
- `JAZZ_PORT_LIST=1 jazz` prints the hook table. `tools/ready.py` lists
  unported routines whose callees are all ported. `tools/pv.sh [regex]`
  verifies the demos plus two bot-played levels in parallel.
- **Stale-stack reads (important).** Original code reads uninitialised
  locals, so it sees leftovers of earlier frames. Example: the sample
  loader seg6:2f30. A Rust port must therefore keep the stack *exactly* as
  the original had it whenever it calls original code:
  - `run_hook` (src/port/mod.rs) builds the original's prologue frame for
    every hook before its Rust body runs. The frame is parsed from the
    binary at install time: `enter n`, or `push bp; mov bp,sp [sub sp,n]`.
    `ret()` undoes it. So BP, SP and the saved-BP slot match the original.
    `Entry` reads arguments relative to the recorded entry SP. The
    `enter_frame`/`leave_frame` calls inside hooks now only check the size
    and return the dispatcher-built BP.
  - `call_near` returns through the entry trap of a ported routine in the
    callee's segment. That trap is recognised as the return by matching the
    exact SP the callee's `ret n` leaves. A first version pushed a far
    return under the arguments, which made callee frames 4 bytes deeper.
    seg2:64ca → seg6:3696 then built all 32 sample records with a 4-byte
    shifted name field.
  - `call_near_pre(…, pre, …)`: for arguments pushed before an inner call
    (Pascal `f(a, g(b))`).
  - Diagnosis recipe: `--logic-dump` both runs (JAZZ_PORT=none vs the port)
    and diff a frame under tests/logic_mask.txt. `JAZZ_PORT=-a,b` excludes
    hooks.
  - Still not mirrored: locals the original writes into its own frame, and
    the deeper frames of tail recursions ported as loops (seg4:3a01/3beb/
    3756). Their dead-stack contents differ. No reader of those is known.
- `DRIVER_TIMED` (src/port/mod.rs): hooks that call the music poll
  (seg9:364a) while busy-waiting, i.e. `fade_in` and `fade_out`. The
  MASI driver's segments (selectors at seg9:3273/325B) are left out of
  their RAM compare. The driver's mixing state follows the DMA position,
  which is emulated time, and Rust routines take none. Everything else is
  still compared. Mismatch reports name the covering LDT selector for
  addresses outside DGROUP/SS.
- Unverifiable originals ("did not return" under masked IRQs) are now
  tried once. The rolled-back call then re-dispatches to Rust. Examples:
  `sound_config_init` (sound-card DMA uploads) and `open_or_die` on its
  error path (seg6:3a7c waits for a key).
- **Virtual-time fixes (scheduler).** Both were latent. They surfaced once
  fades (busy-waits plus music polls) were ported, and the intro animation
  player then never finished. Found with `JAZZ_WATCH=e1fe`.
  - Nested runs (`call_far`/`call_near` from Rust) started their slices at
    the stale `hw.now` of the *outer slice start*. That rolled time back by
    the instructions already run in the slice and by any `spin_until`.
    Fixed by setting `now = time_at(icount)` first.
  - `run_until` computed `now` before `handle_exit`, which is where hooks
    run. When the slice ended right after a hook, that hook's busy-wait
    time was lost. `now` is now recomputed after `handle_exit`.
  - Golden video and logic hashes run with JAZZ_PORT=none, so they are
    unaffected.
- `JAZZ_WATCH=<hex DGROUP off>` logs every change of a byte, with the
  time, the hook before or after which it changed, or the slice CS:IP.
- `Out::Al` is for Boolean functions: AH is whatever the body left there.
- **Front ends are pumped from inside the machine.** `Machine::pump` is
  a closure that owns all UI state: input, real-time pacing, audio and
  video. `run_until` calls it every 4 ms of virtual time. Rust routines run
  long original code nested (fades, waits for a key), and before this
  change the window froze during such a call, then jumped. Both the SDL
  and the terminal/framebuffer front ends work this way now. Their outer
  loop only runs the machine.
  - SDL does not `present` while behind real time. With vsync, present
    blocks until the display refreshes, which throttled the 70 Hz game to
    60 Hz. Those frames are skipped instead, as the old loop did.
  - `JAZZ_QUIT_AFTER=<s>` quits after s seconds of wall time (testing).
    The SDL front end then prints its pump statistics. Use it with
    SDL_VIDEODRIVER=dummy.
  - `Machine::deadline`: headless runs stop nested calls at the run's end
    time. An original routine waiting for a key inside a Rust routine used
    to hang the run.
  - Host speed: busy original scenes (the animated menu backdrop) run at
    about real time on this host, so the lazy-flags performance work still
    matters.
- Verify keeps the Rust half's icount. It used to reset icount to the
  value before the call, which discarded Rust busy-waits and nested
  original code. The verified timeline then differed from a normal run,
  and the intro animation never ended under verify.
- `masi_*` wrappers are driver-timed too: driver memory is exempt from
  their RAM compare. The driver's per-sample voice/playing field (sample
  record +33h) is in tests/logic_mask.txt for all 64 slots. Slot 0 was
  missing.
- Gameplay target list: the unported functions executed in a real level
  (from `JAZZ_COVERAGE` in a LAMEPLAY bot run). That was 146 functions /
  29.3k instructions at the start of session 4.

### Translation pitfalls found in session 5
- Capstone prints 98h/99h as `cwde`/`cdq` even in 16-bit code; there they
  are `CBW`/`CWD` (sign-extend AL into AX, AX into DX). `tools/fn.py` now
  prints `cbw`/`cwd`. Any `mov al,..; cbw` is a signed byte.
- `dec cl` / `dec ch` / `loop` counters: a zero count means 256 (or
  65536) iterations, not zero. compile_mask_sprite got this wrong for a
  sprite whose width byte is 0. Levels never hit it, the demos do, and
  the demo port gate caught it.
- Near routines: read pointer arguments with `e.nw(m, 0)`/`e.nw(m, 2)`.
  `Entry::ptr` assumes a far return address.
- `tools/levels.sh` runs levels in parallel (`JOBS`, default cores - 1).
  The full sweep takes about a third of the time it used to. JOBS is also
  capped by free memory (about 400 MB per job, 3 GB kept free).
- Host memory: 14 GB RAM, under 1 GB swap, tmpfs /tmp. Two OOM incidents
  on 2026-12-01 had one cause: the first parallel `levels.sh` throttled
  with `$(jobs -p | wc -l)` under dash. That subshell sees no jobs, so all
  77 levels started at once (71 emulators, 7.8 GB), and the OOM killer
  took desktop apps. Now bash `wait -n`, tested at max = JOBS. One
  emulator uses 75-150 MB and doesn't grow; the build peaks at about 640 MB.
- Test temp dirs (regress/levels/pv) live on disk in
  ~/.cache/jazz4sdl/tmp (override: JAZZ_TMPDIR), not RAM-backed /tmp.
- `tools/memguard.sh [LOW_MB] [LOG] [MAXP]`: when available memory drops
  below LOW_MB (1500) it stops the newest test emulator (then rustc);
  it also stops extras beyond MAXP (2 x cores) test emulators.
- Self-match trap: `pgrep -f`/`pkill -f` with a pattern that also appears
  in the calling shell's own command line matches that shell (killed it:
  exit 144) or never sees the job end. Kill emulators by name
  (`pkill -x jazz`) or use a `[t]rick` pattern that the launch line lacks.

- Bot input (`tools/mkbot.py`) now lands at the frame checkpoint (offset
  0). Offsets are virtual time, which only original instructions advance.
  With a Rust routine between the probe and the keyboard read, a 0-7 ms
  offset falls later in the frame and the key is seen a frame late. Bonus
  0 showed exactly that: identical until a jump key, then one frame
  behind. `MKBOT_OFFSETS=1` restores the old offsets.
- Bonus stages: `LAMEPLAY B <n>`, n = 0..29, with
  `JAZZ_PROBE=seg3:3dd3`. `tools/levels.sh` sweeps all 30 after the 77
  levels (filter "B n"). The verifier passes the probe silently when it
  sits on a routine's entry (it used to report "original exited with
  Probe"). An empty JAZZ_PROBE is ignored.
- Mask: DS:2F20-2F33, the bonus time string built from the timer-driven
  LevelTimeSec [3E4A]. Over a whole bonus stage it was the only
  difference. Goldens re-blessed from the original code afterwards.

- Bonus stages are partly timing-dependent even in the original: seg3:13a4
  advances the per-type animation counters (16-byte records at C54Ch,
  +6) by gE200. Which type gets the first tick, before the first bonus
  frame, depends on CPU speed (original at 20 vs 45 ns/insn: C632h vs
  C622h; port: C612h). The visible-object list at 2CA0h keeps stale
  entries past its count. `tests/bonus_mask.txt` masks both, via
  `JAZZ_MASK_EXTRA`, for bonus comparisons only. Mask lines may now be
  `a-b/step`. With it, the 13 bonus stages that differed match in every
  frame.
- `JAZZ_WATCHW=<DGROUP offset>`: precise write watchpoint. Logs each
  write with the CS:EIP of the writing instruction (one compare per
  write; off by default). `JAZZ_WATCH` only checks per slice.
- Verify runs need generous timeouts when the gates run at the same time.
  10 emulators on 8 cores made a 25-minute level verify look like a hang.

- Verify speed: each shadow verification used to clone and compare the
  whole 64 MB of emulated RAM (~25 ms). With many per-frame hooks (the bonus
  stage has about 25), start-up alone ran thousands of them, and a 25 s
  bonus verify took over 15 minutes, which looked like a hang. Verify now
  snapshots and compares only up to `live_top()`: the higher of the bus
  write high-water mark (`Hw::write_hi`, one compare per write) and the top
  of the extended-memory allocations (HLE file reads copy straight into
  allocated buffers; thunks and DOS memory are below the 2 MB floor). The
  same verify now takes 20 s. Planted bugs (VGA and RAM) are still caught.

- `tools/verifyall.sh [N]` runs deep shadow verification: up to N calls
  per routine (default 300) across all 107 stages plus the attract demo.
  It prints any mismatches and the routines no stage exercised. First run:
  1.48 million verified calls, 0 mismatches, 35 minutes.
- `tools/levels.sh` also runs four death scenarios ("D W L": energy
  E1C8=FFFF at frame 200, so the death animation, respawn, map reload and
  actor reset all run), compared against the original like the other
  stages. Note that death needs energy below zero; 0 is still alive.
- `JAZZ_POKES="frame:off=val,..."` writes DGROUP values at a logic frame,
  identically in original and port runs, to reach code a bot doesn't (for
  example E1C8=0 sets energy to 0, E666=1 starts the level-exit
  sequence). The level-end statistics (seg8:0002) still aren't reached:
  they come from touching the exit sign.
- `port::UNTESTED`: ported routines that no test exercises. They aren't
  installed unless `JAZZ_PORT_UNTESTED=1` (or named in JAZZ_PORT), so
  normal play runs the original code there. `JAZZ_PORT_LIST` marks them.
  Currently: level_end_stats, spawn_debris, set_cell_queued.

- Nested routines are verified through their callers. While a verified
  routine's original runs, every routine it calls also runs as original
  code. So a Rust routine called inside a verified one is compared as part
  of that caller, even though the per-routine report shows it with 0
  calls verified. verifyall's "verified in no stage" list therefore means
  "never the outermost verified routine", not "untested". Truly
  unexercised routines show up as absent from the original-code coverage
  instead (`port::UNTESTED`). Deep sweep 2 (with the demo): 1.51 million
  calls, 0 mismatches.

- Don't port thin wrappers around long-running or timing-bound code yet
  (the stage runner seg2:1752 around PlayLevel, the menu helper
  seg7:20f2 around music fades). Their shadow original can't finish (the
  whole level would replay) or its driver state is timing-dependent.
  Port them after their callees.

## Case hooks (Ret::Join)

A huge routine built around a jump table can be ported one `case` at a
time. A hook on a case label with `Ret::Join(off)`:

- runs the Rust body when the original's `jmp cs:[bx+table]` lands on
  the label (F1 trap, no frame built);
- ends by setting IP to the code after the switch (`ret(m,
  Ret::Join(off))`), with SP as at the label;
- is verified by running the original from the label until it reaches
  that offset at the same SP (`run_original`'s join check), then
  comparing as usual.

Nested and outer verifications handle these hooks like any other.

UpdateActors (seg8:3d2b) was ported this way: 51 behaviour cases at
seg8:490a..63b9 (join 63BF), then the post-switch tail at 63BF (join
6CBB), then the per-object prelude at 3D69 (`Ret::Joins(&[0x6CBB,
0x6CC4])`: the boss ending leaves the loop), and finally the whole routine
(`update_actors`), which calls the case bodies and the tail inline
(`ACTOR_INLINE` makes their join a no-op). The case and step hooks stay
registered: verifying them separately pins a bug to one behaviour.
Behaviours the bot never reaches are tested by forcing them:
~/.cache/jazz4sdl/scratch/kindtest.sh pokes D52Ch+i = 1 and the
behaviour byte of objects 0..7 every 10 frames, then verifies the case
hook. That is invalid for behaviour 8: with garbage fields seg9:0A48
divides by zero in the original too, so actor_steer stays UNTESTED.
Behaviour 41's callee seg8:118b doesn't return with interrupts masked.

## PlayLevel in pieces

PlayLevel (seg5:6828) never returns inside a verification, so it is
ported as join pieces of its frame loop (6BDAh..8E93h).
~/.cache/jazz4sdl/scratch/regions.py finds the single-entry regions whose
every exit lands on the region's end, which are the candidate pieces. Done so far:

- 6BDA level_frame_top (respawn and warp countdowns, water level), join
  6D3B;
- 6D3B level_input (demo playback and recording, keyboard), joins 6FBA
  and 7B9E;
- 6FBA level_walk (crouch, left/right acceleration), join 72BF;
- 8CB5 level_frame_update (page flip, scroll, player, collisions, bullets,
  effects, panel, music, render), join 8DA7. The retrace wait and the
  palette/sound handling after it stay original.

Further pieces, each verified on all levels plus forced pokes:

- 74AB level_look (cheat shields, the up key, look offset), join 75FA;
- 75FA level_jump, join 77E1;
- 77E1 level_weapons (short jumps, weapon cycling), join 7902;
- 7902 level_bird_fire, join 79A1;
- 79A1 level_shoot, join 7B9E;
- 7B9E level_idle_wind (idle animation, wind), join 7D09.

- 7D09 level_move_x (walls, slopes, speed caps), join 806F;
- 806F level_gravity, join 8144;
- 8144 level_move_y (ceilings, floors, falling out of the map), join 82D1;
- 82D1 level_animate (UpdateActors, then the player animation), join
  876F;
- 876F level_platform (carry on moving platforms, shake), join 8948. No
  bot run rides a platform, and pokes at the usual probe don't survive
  UpdateActors. The carry is tested with the probe on the piece's own
  entry (`JAZZ_PROBE=seg5:876f`): pokes E1DEh=1 and E1E6h/E1E8h then land
  just before it runs. All directions verify, and a planted bug showed up;
- 8948 level_camera (scroll request, death camera), join 8CB5.

Level start, menus and the loop end:

- 6850 level_start_handlers (row colour table 78E6h and the four scroll
  draw handlers per level type), join 69E0;
- 69E0 level_start_reset (music volumes, player state, seg4:3133, 4A82),
  join 6A6D. It can't stop at 6A65: an argument is pushed at 6A64, so SP
  differs there;
- 6A6D level_start_state (difficulty: scroll speed, energy, time limit;
  the demo label), join 6BDA;
- 72BF level_menu_keys (pause, Esc menu, save/load menus, help), joins
  74AB and 8E96. The menus wait for keys, so those branches can't be
  shadow-verified ("did not return"; then tried once and left to Rust);
- 8DD8 level_frame_end (sound/timer service, music fade, level skip,
  pause), joins 6BDA and 8E96. Its level-skip path waits on the tick
  (seg6:23DB);
- 8E96 level_exit (palette and music fade out), join 8F77. It is in
  DRIVER_TIMED because of the music polls.

Branches that wait on the tick or for keys are checked by a whole-run
logic-hash compare, original vs port, with the same pokes:
~/.cache/jazz4sdl/scratch/lhcmp.sh BIN HOOKS POKES "W L"... (SECS,
VN). E.g. `300:e666=50` forces the exit fade (level_exit), `300:3df7=01`
the level skip (ends the program in LAMEPLAY mode). `JAZZ_PORT_WHERE=1`
prints where a shadow original was stuck.

Cheats: the prompt seg5:6271 (opened by 3654h == 1; key flag 3DF7h)
waits for typed scan codes, so it stays original. Its effect switch is
the join piece 63A3 cheat_apply (join 6802), for the 16 codes at ds:0682
(Pascal strings of scan codes): gunhed, bouf, sable, cstrike, darcy,
doom, ken, hooker, mark, bad, lamer, hocus, check, arjan, greetz, tim.
~/.cache/jazz4sdl/scratch/cheattest.sh BIN HOOKS "W L" cheat... types
each cheat into the real prompt (poke 3DF7 at frame 300, then Backspace
and the letters as frame-300 events with growing offsets; these land
even though frames stop while the prompt waits) and compares the whole
run, original vs port. XP=... adds pokes (toggle states at frame 299). A
second prompt in the same run aborts (a stray key arrives before
Backspace), so toggles are tested with pokes. `ken` (Halt) faults
inside a shadow run and `greetz` (seg4:20A7) waits for a key; both runs
still match. A planted bug in `bad` showed up in both checks.

- 8DA7 level_page_flip (retrace, CRTC start 8E52h, pel panning 3C0h,
  STI), join 8DD8.

PlayLevel, LoadLevel and the bonus stage are now whole Rust routines
(play_level 5:6828, level_load 1:2F6A, bonus_stage 3:44F7). They chain
the join pieces with `port::dispatch_at(seg, off)`, which enters a
piece through its trap exactly as the original's code would. That keeps
the per-piece shadow verification (and the inconclusive / "did not
return" fallbacks, by dispatching again) and the hook stack. It returns
the continuation the piece chose. A first try called the piece bodies
directly: their `ret(Join)` then popped the wrapper's own framed
active-hook entry, ran its `leave` early and faulted, and the pieces
went unverified. A piece excluded from JAZZ_PORT has no trap, so its
wrapper must be excluded as well (dispatch_at says so). play_level and
bonus_stage never return inside a verification (NO_VERIFY); level_load
is shadow-verified. In port runs the level load ends a few emulated
instructions sooner, so frame hashes can run one VGA frame early from
the load on; logic frames are identical (levels.sh, regress [7]).
bonus_stage's own code: the prologue (buffers, music, both pages
cleared planar, sprites and stage), the gap 4785..48CE (the 4274h text,
16.16 start position via seg10:0D28, lap time string, sample volumes),
the turn skip at 48BB (289Ah), and the tail 5434 (fade loops with
emulated retrace waits, music stop, text mode with 1622h).

Found while wrapping the bonus loop: bonus_start (join 4785) skipped
the `cmp word [4274h],0` at 4780. The `jle` at 4785 then read the flags
of the last call. Fixed: the piece sets those flags, and its hook now
compares flags (Out::Flags). A scan of all join targets found no other
join that lands on a flag-reading instruction.

Bonus loop: 53CA bonus_frame_end (page flip, logic probe, pause,
frame count), joins 48BB and 5434 (DRIVER_TIMED: the pause polls the
music). Level setup: 3978 level_setup_music (join 39C4) and 3A68
level_setup_intro (world intro or fade, join 3AD7).

Bonus Esc pause and message: 4D8D bonus_message (key 3DF7h: a bouncing
text drawn on both pages, one retrace per step), joins 4EA4/4E6E; 4E6E
bonus_message_end (seg7:3250 waits for a key) and 4F7D bonus_pause (Esc:
waits for any key, flag 796h; Y quits) are NO_VERIFY, since their originals
wait for keys. Without music the pause loop has no call to take
interrupts in, so it runs the stub `cmp byte [796h],0 / je / retf` (ID
7FF2h). Tested with ~/.cache/jazz4sdl/scratch/keyat.py (bot log plus keys
at frame N with time offsets) and a whole-run compare.

Replay input in nested runs: a headless replay used to push input
events only from the top-level loop. A Rust routine waiting for a key
inside a nested run (the pause) never got one and hung until the
deadline. `Machine::feeder` now feeds due events from `run_until` while
a port call is active (call_depth > 0). The interactive frontends
already pumped input there.

### Retrace waits run as emulated code

Rust busy-waits used to jump virtual time to the status change
(`spin_until`). Every IRQ that fell due during the wait was then
delivered at most once, after the routine. The original takes each timer
tick inside its polling loop. With the in-level page flip ported that
way, the logic diverged on 2 of 4 levels (lost ticks), although every call
verified. Now all retrace waits (`wait_retrace_bit`, `wait_status`;
wait_vretrace, beep_frame, set_display_start, set_palette_retrace,
set_split_line, fades, page flips) call a tiny stub of the original
instructions (`mov dx,3DAh / in al,dx / test al,8 / jnz|jz / retf`). It
sits in an HLE thunk (IDs 7FF0h/7FF1h, created at install so RAM stays
comparable) and is entered past its trap. Live runs take IRQs in it as the
scheduler does for any code. Shadow runs mask them, as for the
original.

### Sandboxed verification (LIVE_RERUN)

A verified call runs both halves with interrupts masked, and its Rust
half is the live call. For a routine that waits, the live run then takes
the timer ticks late: after the routine, not inside its wait. A fade
(~0.5 s) even lost them. A verified bonus page flip took its tick
after the logic frame instead of before. With every hook verified 20
times, bonus stages 20/29 diverged at frame 884, while the same hooks
unverified matched the original over all 944 frames. Hooks in
`LIVE_RERUN` (fades, retrace waits, page flips, the bonus message,
level_exit, level_frame_end, level_setup_intro) are verified in a
sandbox: original, then Rust, compare, then restore the entry state and
run the Rust version again unverified as the live call. Logic-frame
probes reached in the sandbox's Rust half don't count
(`PortState::sandbox`).

Debug aids: `JAZZ_PORT_LOG=1` logs each verified call with its frame;
`JAZZ_PORT_NOVERIFY=a,b` keeps those hooks unverified (bisecting);
`JAZZ_PROBE_REGS=1` prints the registers at each JAZZ_PROBE arrival.
~/.cache/jazz4sdl/scratch/nvtest.sh LIST runs bonus 20 with all hooks
except LIST verified.

The logic-frame probe (panel_update) is called inside level_frame_update.
The Rust half of a verification is the live run, so a probe reached in
its nested original code must count. run_nested's verifying loop now
calls `Machine::probe_hit()`; before that the first 20 verified frames
were dropped from the logic hashes. The music step makes driver memory
timing-dependent, so level_frame_update is in DRIVER_TIMED.

## Bonus stage loop in pieces

The bonus loop (seg3:44f7, frame loop 48BBh..5431h) is split the same way:

- 48CE bonus_input (demo playback and recording, keys), join 4AA7;
- 4AA7 bonus_controls (turning, boost, accelerate, brake, jump), joins
  4D8D and 5012;
- 4EA4 bonus_keys (debug keys, the pause text), joins 4F7D and 5012.

- 5012 bonus_motion (boost, jump arc, exit run, player move), join 50D8;
- 52C9 bonus_draw (map stream, floor, sky, wipe, objects, music, volume),
  join 53CA. It is in DRIVER_TIMED because of the music step.

- 50D8 bonus_clock (M:SS built in Pascal string temporaries), join 51F4;
- 51F4 bonus_gem_counter (Str() + '/' + Str()), join 52C9. Turbo
  Pascal's string helpers leave the destination temporary on the stack
  between calls. The Rust side pushes it by hand (push16 ss, offset), then
  calls each helper with only its own arguments; a helper that takes no
  new arguments (StrConcat of the temporary just built) is a bare
  call_far.

Left original: 4D8D..4EA4 (a message that loops on the retrace), the
pause loop at 4F95, and from 53CA on (retrace wait, palette, frame
count).

## Level setup and bonus start pieces

Join pieces of the level setup (seg1:2F6A), each verified once per level:

- 2F79 level_setup_palettes, join 371C (sky and water tables, the
  per-type underwater palette; in the 100h..1FFh water-level branch the
  original refills 4B7Ch twice);
- 371C level_setup_cycles, join 383B;
- 383B level_setup_water_cycles, join 3978;
- 39C4 level_setup_clear, join 3A68;
- 3AD7 level_setup_start (panel art, start position, fade in), join 3C83.

Left original: the sound start (3978..39C4) and the loading screen /
retrace part (3A68..3AD7). Bonus: 45A0 bonus_start, join 4785.

## Start-up, save and load

- seg1:2647 program_start: banner, CPU check, Windows checks (imports via
  `kcall` at the original call sites: GetWinFlags, GlobalDosAlloc and the
  selector import at 2ECA), the ten data files, the command line, the
  MemAvail check, 17 buffers. Arguments: a leading - / : \ is dropped,
  then uppercased; PATH=, VGA, CONFIG/SETUP/C, else -40h per byte vs
  ds:01B2 (LAMEPLAY) then "W L [seed]" or "B n [seed]"; anything else
  prints the usage and calls Halt(0). Verified for no arguments, LAMEPLAY W L / B n
  / seeds, /LAMEPLAY, -vga, PATH= with and without a trailing \, C, config.
  The usage path waits in seg9:3A95, so its shadow run can't finish.
  E668h is the holiday flag (November, December, or January 1..14).
- seg4:12D6 save_game(Slot; Name) and seg4:1663 load_saved_game(Slot)
  (seg7:3546 is an older loader, `load_game`). The file is the name
  padded to 16 bytes, then 1Ah, then RandSeed, then Random junk and the
  state words XORed with Random bytes. Load restores RandSeed, so the
  same sequence decodes them. Tested with JAZZ_CALLS
  (`300,4,12d6,f,2,sb,b+0=02,b+1=4a,b+2=4a;320,4,1663,f,2`): the save
  files are byte-identical, and a missing slot and missing level files
  return -1. Writes always land in the save overlay by name, so the I/O
  error branch of SaveGame can't be forced.

- seg2:4388 load_config (CONFIG.000: the size check, keys, joystick,
  volumes, the CPU byte; defaults via the nested seg2:4338 =
  `config_defaults`), checked on every run; the failure cases (short,
  long, wrong CPU byte, config mode, no file) use copies in the save
  overlay. seg2:30E8 key_name (63 scan code names) is checked with
  JAZZ_CALLS for codes 0..5Fh.
- seg2:0DD5 show_loading_title(Kind): "loading <planet> level <n>" (the
  name from PLANET.<world> at offset 2), "boss level", "secret level"
  (exit code E41Ah = 5), "bonus level <n>" + "collect all gems", "skipping
  level" (E41Ah = 6, the lamer cheat). Verified on all levels and bonus
  stages. Kinds 1/3 are tested by poking E41Ah with an exit fade
  (`300:e41a=05,300:e666=50`); a planted bug showed up for both.
- Game loop (seg2:13DC) after PlayLevel, as join pieces: 14B7
  game_over_check (lives < 0: scene cs:1396, continue via 39ECh), 1526
  game_level_result (exit code E41Ah: 2/4 next level + planet scene
  E5FCh, 5/6 jump, 9 bonus warp with the bonus stage), 167D game_continue
  (loop, or the ending / game-over scenes). Tested with level exits
  forced by pokes (`300:e41a=0N,300:e666=50`, `300:e1c6=ffff`): logic
  matches. The scene calls (seg7:301E) wait for keys, so those calls
  can't be shadow-verified ("did not return", then tried once).
- seg1:3CB2 screenshot (help key: 3DECh with 3E1Ah) and its nested
  seg1:3C85 read_plane: SCREEN-n.LBM with the header, DAC (INT 10h 1017h),
  the playfield and the status bar. Tested by poking 3DECh/3E1Ah: the
  first file is byte-identical. Later files differ in the panel clock
  only, because the Rust screenshot takes no emulated time (the original
  takes ~2.5M instructions).
- Menu animation (seg2:57D4) and the world intro (seg4:0E0E) wait on the
  tick counter or the retrace between frames: not shadow-verifiable, so
  they are still to do.

- RTL: seg10:1A94 sys_str_long (Str(Longint)) with the digits built below
  BP as the original leaves them, and seg10:1ADF sys_val (Val) with the
  parser seg10:19ED as `rtl_parse_long`, including its two exits
  (decimal: guard + sign check; hex run to the end: no sign check).

- RTL files (FileRec: +0 handle, +2 mode D7B0h/D7B3h, +4 RecSize, +30h
  name; errors to InOutRes 1640h): Assign 0ACA, Reset 0B05 / Rewrite
  0B0E (`file_open`: closes an open file first, 66h for a bad mode, no
  name = handle 0/1), Close 0B86 (DOS close only above handle 4),
  BlockRead/BlockWrite 0BF0/0BF7 (`block_io`: Result pointer or a short
  transfer as error 64h/65h), Seek 0C58, FilePos/FileSize 1B10/1B27
  (4201h/4202h then back with 4200h, divided by RecSize). DOS calls go
  through `dos21` (soft_int 21h, DS set for the name/buffer). Verified on
  all levels (33k calls) and by the save/load test.

- RTL Random 190F (RandSeed 1642h := RandSeed * 08088405h + 1, result
  (RandSeed * N) >> 32) and Randomize 19A4 (RandSeed := DOS time CX:DX);
  verified on all levels and in the save test.

- RTL long multiply/divide 0D28/0D65 (register interface DX:AX op BX:CX,
  Out::All): the 386 path (1650h >= 2: EAX/ECX, upper halves as the
  original) and the 16-bit path (SI/DI side effects). Both were tested with
  60 random JAZZ_CALLS cases each, at CPU types 1 and 3 (`199:1650=01`).
  JAZZ_CALLS register tokens: `ax=HEX bx= cx= dx= si= di=`.

- RTL ParamCount 0CD7 / ParamStr 0C88 (`rtl_scan_params`: words of the
  PSP command tail separated by bytes <= 20h; ParamStr(0) = the program
  path after the environment, DOS 3+). Tested with odd spacing, index 0
  and out of range.

- RTL text output: Write(string) 0A0D, Write(Longint) 0A95, WriteLn 08E9
  over `text_put` (0852 block / 0803 spaces into the TextRec buffer,
  InOutFunc when full) and `text_func` (InOutFunc +14h / FlushFunc +18h;
  errors to InOutRes). Checked at every start-up (banner) and with the
  usage text.

- RTL Pos 0EE8 (1-based, 0 if absent or Substr empty), tested with
  JAZZ_CALLS (`sb` / `sb+40` strings).

- Real48 Sin 159B / Cos 1588 lifted in real48.rs like the arithmetic:
  Int 14C4, Frac 1515, the Horner polynomial 18A7/18C0 over the 7
  coefficients at cs:15FC, range reduction by 2*pi and the folds by pi,
  pi/2 (with the pushf/popf sign logic). Verified with Out::AllFlags on
  all levels and on 48 values each via JAZZ_CALLS register tokens.
- seg2:064A menu_plasma (join 08A6): the menu background after 0634's
  tick wait (the wait stays original). Two texture offsets come from
  Real48 sin/cos formulas of the frame count 1678h, then 100 interlaced
  rows are blended where the mask is <= 0F0Fh. A misread constant (06CC
  multiplies by DI=4000h) showed up as an off-by-one offset in every
  call.

- seg2:2B99 menu_select_step (joins 2B92/2E69): the menu selection loop
  body after the frame wait (joystick, cursor keys, home/end, Esc, Enter,
  the main-menu timeout BBEh, the highlight redraw). Tested with timed
  menu keys: ~/.cache/jazz4sdl/scratch/menukeys.py SECS SEED "t:sc,..."
  DELAY (bot log plus key presses at seconds t, the bot's Enters delayed).
  A planted bug in the down key showed up.

- Code that contains whole levels stays original: the game loop's top
  part (13E0..14B7: level start, PlayLevel) and similar callers. A Rust
  piece would run the whole level as a nested call. Logic still matched,
  but the top-level loop's duties stop (the video frame log ended at
  frame 331 of 944) and the replay deadline hits inside the nested call.
  game_level_result's bonus warp (exit 9) nests one bonus stage, which
  is acceptable because it ends.

- Scene (.0SC) frame decoders: seg7:0002 scene_decode_delta (skip/run
  delta frames into 39D0h) and seg7:0117 scene_decode_full (fills,
  copies from the line above, literals with FFh = above). The intro
  (STARTUP.0SC, reached from a menu start, not LAMEPLAY) verifies all
  calls. Video: the same frames, but the original's partly decoded
  intermediate images (decoding while the display scans) are gone and
  new frames appear one display frame earlier. Rust takes no emulated
  time; logic is unaffected. seg7:007E/00E2 (rle_delta_screen,
  rle_decode_buf) are still unreached, even by the intro.

- seg7:08EC scene_tick_channels (nested in the scene player): the 8
  animation channels advance when |tick - last| > period. Verified on
  100k intro calls. As with the decoders, only the mid-decode intermediate
  images differ in the video (8 of 238 distinct images in the intro).

- Scene channels (nested in the player, static link passed on):
  seg7:0202 scene_channel_open (header chunks AN, MX music, SL sound
  list, ST, and the first frame 11/1L/FF) and seg7:0585
  scene_channel_frame (per-tick chunks ST, _E, RB/PB, RC/FF, RL, 11/RN,
  1L/][, RR, NUL NUL; others skipped). Record 3B00h + 16K: +2 file
  position, +6 delta start, +8 period (70/rate), +0Ah loop, +0Ch
  restart, +0Eh active, +0Fh last tick. Verified on the intro.

- seg2:4732 save_config (CONFIG.000: the LoadConfig fields, the CPU
  byte, the size marker; error boxes via seg2:2E6D). JAZZ_CALLS
  `300,2,4732,n`: the file is byte-identical (to the original's and the
  shipped one).

- Menu drawing: seg2:2031 draw_menu, seg2:2248 redraw_menu_items (the
  shared `menu_items` loop; the 245h-byte menu record is copied as the
  value parameter) and seg2:1785 menu_draw_bar (12-row volume bars).
  Tested by navigating the main menu with menukeys.py: Down x1 + Enter
  opens the submenu at seg2:4F4A, Down x3 + Enter the options menu at
  6164. In the video only the partly drawn transition images differ, as
  for the scenes.

- seg2:61A0 options_menu_result (join 6329): music / sound volume
  steps, the control submenus, detail and 1D54h cycling, exit. It starts
  after the redraw + menu_present (seg2:1AED, which waits on the tick)
  and ends before the next one, so it can be shadow-verified. Tested by
  navigating the options menu; a planted bug in the volume step showed
  up.

- seg2:4F4E load_menu_slots (join 50E0): the load menu's save-file scan
  (FindFirst/Next, the 16-byte names, the 1Ah marker and character check,
  trailing spaces trimmed). Tested with saves made by JAZZ_CALLS SaveGame
  (one name lowercase = bad) plus a garbage SAVE.3, opening the menu with
  menukeys.py (Down, Enter). seg2:50E0 load_menu_setup (join 516D):
  the menu record 1B08h from the slots (the loop copies a 5th "slot" of
  local garbage that item 4 then overwrites, as the original), then
  DrawMenu. seg2:518E load_menu_choice (joins 51CB/51DD) and 51DD
  load_menu_end (join 51F8, result slot or -1) complete the menu apart
  from the select/redraw calls between them.

- seg2:0AFB quit_screen (NO_VERIFY: it ends in Halt): text mode,
  ENDING.000 decoded into text VRAM ((b - c) xor c, c = the count's low
  byte), the PROMPT=$P$G fake prompt from ParamStr(0)'s directory, cursor,
  Halt(0). Checked by quitting from the menu (Down x5, Enter): identical
  image sequence and console. main.rs now also writes the frame-hash log
  after the run loop. A program end inside a nested Rust call had lost
  the frames logged since the last slice.

- seg2:4D44 keys_menu_setup (join 4E2C): the Change Keys menu record
  and DrawMenu. The key-name list (nested 49B4) waits through menu_present,
  so the piece stops before it. seg2:4E53 keys_menu_choice (join 4EF8):
  Esc/item 8 leave (nested 4C56), item 0 defaults (seg7:3503), items
  1..7 read a key (nested 4BAC, waits: those branches can't be
  shadow-verified). Esc and item 0 are verified via menukeys.py.

## Display options (presentation only)

`aspect` (config/setup/`--aspect`): 4:3 (default), square, 16:9, 16:10,
21:9. It is the display width/height of the picture
(`Config::display_ratio`). `zoom` (`--zoom`): off (default), fill
(cover the window, crop), 1.25/1.5/2 (centred crop; the status bar can
be cut off). `frontend::fit_rect(ow, oh, w, h, ratio, integer, zoom)`
can return a rectangle larger than the output (negative x/y; SDL clips,
and the framebuffer blit clips explicitly); integer scaling applies only
without zoom. The unit tests in frontend.rs (`fit_tests`) check that 4:3
and square give exactly the old rectangles over a grid of output sizes.
The game's own view stays 320x200.

### Expanded widescreen view (src/wide.rs)

`wide_view` (`--wide-view`): stretch (default) | expanded | active. With
a widescreen aspect, expanded shows a wider picture (16:10 384, 16:9 426,
21:9 568 pixels wide, 4:3-CRT pixel shape) built by a second,
presentation-only renderer, `wide::compose`:

- The stock 320x200 frame is copied in unchanged (the level view where
  the camera puts it, the status panel always centred; the panel is
  below a CRTC split line in the game, line compare 14Dh).
- Beside the status panel (lines 167..198, in levels only) the sides are
  filled with metal plates (wide.rs `hud_plates`) instead of black: one
  big plate per side, both panel rows tall (2026-12-25, user request: the
  repeated small plates and their 17-column streak loop looked off). Its
  pieces come from the panel's empty plate (panel x 150..215, lines
  167..182), in the shown frame's palette: the seam, the light top and
  dark bottom lines, base grey and streak colour (the two most used), and
  the rivet (4 x 5 at x 208, line 169). The diagonal streaks come from a
  smooth field along x + y (four sine waves of unrelated lengths, about a
  fifth streak), so they never repeat and run on through the whole plate.
  Rivets along the top and bottom edges, at both ends and about 32 px
  apart. Presentation only, like the rest of compose.
- The side columns are drawn from the level data the way seg6:07b4 does:
  tile map far DS:8DF0 (cell = word at (tx<<7)+(ty<<1), low byte tile,
  8000h flag), 32x32 linear tile images far DS:89E6+4t. Pixel 7Fh = the
  row shade DS:78E6[y] (1Fh with the flag). FFh on planes 1..3 repeats
  the group's plane-0 pixel (the game writes plane 0 to all four planes
  first); FFh on plane 0 leaves the old screen, shown here as the shade.
- Sprites from the draw list (DS:E66A, 8 bytes: x in 4-px columns, y,
  sprite s, mode, colour; bit 7 of byte 7 = second pass) the way
  seg5:18c3 draws clipped ones: type DS:9E54[s] 1/3 = four FEh-keyed byte
  planes (w*h+1 bytes each, first plane = mode & 3) at far DS:92E8[s];
  other types = plane-mask bytes at DS:92E8[s] with the pixels packed in
  the off-screen VRAM cache at offset DS:9E54[s] (one 4-plane address per
  non-zero mask). Solid/ghost colours and modes 80h+ are skipped.
- Which frame is shown: `Hw::wide` (a `wide::Tap`, None unless the view
  is on) is filled in `Hw::port_out` when the level page flip
  (seg3:8DA7) writes attribute register 13h (pel panning): camera C544
  / C548 and the display start. The draw list is cleared at the end of
  the frame (seg6:269F on E66A after seg4:329d), so a copy is taken at
  the logic-frame probe (seg4:329d, `Machine::probe_hit`) and handed to
  the next flip. Frames not shown by a level flip (menus, bonus stages)
  get side bars in the palette's darkest colour (colour 0 is white in
  some levels).
- Checks: with JAZZ_WIDE_ALLSPR=1 the sprites are drawn over the middle
  too; against the stock frame they match except overlap order inside
  linked actors (the render adds the player and its trail after the
  probe copy). JAZZ_WIDE_STATS=1 logs sprites drawn wholly in the sides.
  `--frame-hashes` / `--logic-hashes` / state hash of a 25 s level run
  are identical with expanded on and off (the frame hash is of the stock
  frame; the dumps from `--dump` show the wide picture).

`active` is expanded plus a wider active area (`port::game::ACTIVE_MARGIN`,
tiles per side = ceil(side pixels / 32): 1 / 2 / 4). It changes game
logic, only in Rust ports, so it needs the ports on (the default):

- spawning from the object map: update_tile_window (seg5:4a82) and the
  scroll strips of scroll_update_tiles (seg5:4af6), originally tile
  columns cx-4..cx+12 (cx = C546 >> 3; the 320 view is cx..cx+10), so at
  21:9 objects appeared inside the visible right side;
- the keep-alive window of actor_tail (seg8:63BF, + 8 columns per tile on
  both sides, after the crowding bands of E4AE);
- the vanish edges of fliers (behaviour 16) and of player bullets.

With the margin 0 every changed expression is the original one; logic
hashes of `expanded` equal the default. A sweep of the bot over all 77
level runs at 21:9 with `active` ended with no errors
(~/.cache/jazz4sdl/scratch/activesweep.sh).

## Optional extras (off by default; golden mode untouched)

- See-through walls (`see_through`, game.rs `SEE_THROUGH`): in
  redraw_foreground (seg5:1499), when on, each foreground blit is wrapped
  by `stipple_blit`. It snapshots the planar rectangle, lets the original
  blitter draw, then puts back the pixels where (x + y) is odd. "behind"
  does this only for the sprite rectangle holding the player's centre;
  "always" for every sprite. Only VRAM pixels change. A clipped-away
  rectangle (negative w/h) is passed straight to the blitter.
  "always" also shows the walls themselves half see-through
  (wide.rs `reveal`, at presentation): on a level-fixed checkerboard,
  every foreground pixel (`foreground`: 7Dh / kind 25h, masked 7Ch / 26h
  28h 2Dh) that still equals the tile pixel (no sprite over it) becomes
  the backdrop: the row shade 78E6h on sky/water levels (E428h 2..7,
  0Bh), else the palette's darkest colour (7Fh is not the sky in every
  palette: pink in 8-1). Plain view: app::shown -> reveal_front (the tap
  is created when see_through = always). The expanded view's side columns
  now hide sprites behind the foreground as the game does (they were drawn
  over it) and stipple them for behind/always (wide::SEE_THROUGH, set in
  final main.rs). The smooth view is unchanged.
- Jazz 2 special moves (`special_moves`, src/port/jj2moves.rs): ticked
  from `Machine::probe_hit` (the HUD probe, once per level frame) only
  when on. Numbers are the original Jazz 2's (Resurrection's measured
  "Legacy" constants in ~/reverse/jazz2/resurrection/Sources/Jazz2/Actors/
  Player.h, cross-checked with ~/reverse/jazz2's decompilation). Units
  learned on the way: E184h = player x in pixels (E186h = 4-px columns
  for map probes), walk cap 6 px/frame. A vertical speed of n moves n + 1
  px (level_move_y), and next frame's gravity +1 is predictable from
  (E18Ah & 1) == (3646h & 1), since E18Ah advances before the probe.
  Wind-ups and kicks hold the player with a gravity-cancelling impulse
  and clear the jump/left/right key states, so the game neither jumps nor
  walks. Attacks borrow the one-hit shield state (E20Ch = 457h, E456h = 0)
  so ObjectCollisions destroys touched enemies; the real values are put
  back after. JAZZ_JJ2_TRACE=1 prints the player each tick.
- Keep ammo on death (`keep_ammo`, game.rs `KEEP_AMMO`): the respawn
  branch of the per-frame player routine (lives - 1 >= 0) normally clears
  the 8 ammo words DS:E234 (seg10:1BC0, 10h bytes) and the gun E42Ch; when
  on, both are skipped. Checked with JAZZ_POKES
  "t95:E236=0020,t95:E42C=01,t96:E1C8=FFFF" in the demo (energy < 0 is
  what kills, not 0): off 32 -> 0 at the respawn, on 32 kept.

- Fix original bugs (`fix_bugs`, setup Input: Fix Original Bugs,
  `--fix-bugs`, game.rs `FIX_BUGS`, off by default). So far one fix:
  screen_bomb (TNT, seg5:2CF9) killing a boss (class 8) takes the
  plain-enemy path (hp 9Dh, cell cleared) and never sets E190h = 7Eh as a
  gun kill does (update_bullets; the contact path skips class 8 on
  purpose). The dying countdown then starts at 0 and wraps: 65536 steps
  at one per two frames, ~31 minutes, before the level ends (reported on
  the Jungrock guardian, LEVEL0.021, behaviour 52). Verified in the
  original (JAZZ_PORT=none, same trace). On: a killed boss keeps its slot
  and E190h = 7Eh (E198h as for guns); the level ends after ~250 frames.
- See-through, revised (2026-12-13, user report "always doesn't do
  always correct", floor bug, x-ray panels): the stipple and `reveal`
  now apply only to passable walls: foreground 7Ch / 7Dh / kinds 25h 26h
  whose tile has an empty collision mask ([8DFCh] + 8 * tile) and with
  more such foreground above or below (game.rs `occluder_cell`, wide.rs
  `wall`). Solid platforms drawn in front (Technoir's cylinders),
  floors and one-row walkway lips keep their look. The colour-effect
  foreground is never stippled or revealed: kind 28h (seg5:1252, AND
  with 8Fh: the x-ray look, Letni's white panels) and 2Dh (seg5:134E).
- Technoir's reflective floor (2026-12-15, user report "still moving
  incorrectly", act 1 = LEVEL0.004 around x 128..416, y 1792): the floor
  cells (tile 06, type 21h) have kind 2Ah, an actor (behaviour 42, also 43)
  that queues sprite mode FAh (F9h), drawn by sprite_ripple seg5:0811: an
  8-column x 16-row block where row i copies the screen 4i rows up (the
  row 3i above the block) recoloured to 20h (30h) + low nibble. The game's
  own picture is right (measured: fence and reflection shift alike while
  scrolling). The expanded view's side columns skipped all special modes,
  so they showed the bare floor and the reflection ended at the side
  column's edge, which moves with the camera. wide.rs sprites_occ now
  draws the ripple (from the composed picture, in list order); with
  JAZZ_WIDE_ALLSPR=1 it matches the game's over the middle (8..39 px a
  frame differ, from sprites). The smooth view gets it too (render_view).
- Show Coordinates (setup Video, `show_coords`, `--show-coords`, off by
  default; the user's suggestion for finding where a screenshot is from):
  a faint label "L0.004 X412 Y65" (level file LEVELl.0ww from E1D6h /
  E1D4h, player pixel x / y E184h / E188h) top-left of level frames,
  blended into the texture at presentation (frontend.rs; wide.rs
  coords_label / label_pixels, a 3x5 font) over a half-dark box. Needs
  the wide::Tap (created when on), so not in menus or bonus stages.
- Lagunicus act 1 (LEVEL0.038, user report 2026-12-14): the expanded
  view's side columns showed bars of colour where the game shows flat sky.
  wide.rs level_px drew the unflagged tile pixel 7Fh as the row colour
  78E6h on every level; only sky-row levels (E428h = 2) draw it so (their
  scroll drawers). Water types (3..7, 0Bh) fill 78E6h with a gradient
  above E17Ch, but only a full redraw there (seg6:07b4) uses it; their
  scroll drawers (seg6:1AE6) and seg6:05dd draw 7Fh raw. Now `sky()`:
  the row colour on type 2, else 7Fh (also the see-through backdrop).
  JAZZ_WIDE_CHECK on worlds 0 1 12 14 30 36 37 50: identical to the old
  build; on 38 the 7Fh mismatches are gone.
- Lagunicus Light (`lagunicus_light`, `--lagunicus-light`, setup
  Gameplay, off by default; user request 2026-12-29): skips palette
  effect 0Bh (seg6:0002), which fades colours 80h..EFh to black by the
  camera's depth below the water line. The Extended conversion has both
  looks as separate levels and episodes (JJ1_DARK).
- Health Regeneration (`health_regen` off | slow | fast,
  `--health-regen`) and Kill Heal (`kill_heal`, `--kill-heal`), setup
  Gameplay, off by default (user suggestion, "like Freedom Planet"):
  gameplay.rs health_tick. Energy E1C8h (hit -8, carrot +8, maximum
  E1C2h). Regen: after 360 / 180 frames without losing energy (and not
  dying / leaving), +1 every 60 / 20 frames (tested with a poke to 8:
  slow 8 -> 22 in 1200 frames, fast back to 24 in 500). Kill heal: each
  rise of the kill count E178h and each bullet shot down
  (game::SHOT_DOWNS, counted in shoot_down_bullets) has a 1 in 4 chance
  (xorshift32, fixed seed) of +8 up to the maximum (12 poked kills: 2
  heals).
- Aspect "window" (setup "Fit window (dynamic)", user suggestion: no
  unused black bars): with the expanded view, frontend.rs computes the
  picture width per frame from the output size (wide::window_width: 240
  * ow / oh, even, 320..568 = the 21:9 width, which also sizes the
  active-area margin and the headless dumps); display_ratio keeps the
  5:6 pixel shape. With Stretch the picture is stretched to the window.
  Menus and text mode keep 4:3; the status panel stays 320 wide (the
  game's own). Checked in a 1500x700 window: the level view fills it.
- Original behaviours seen in reports (not bugs): T (key flag 3DF2h)
  toggles SLOW MOTION (E210h, an extra retrace wait per frame, kept into
  the score count; also in the options menu). P (3DF7h) asks for the
  cheat prompt, which takes Backspace first; any other first key closes
  it and the rest of the typed word reaches the game, so typing a cheat
  containing T can switch slow motion on.
- JAZZ_PTRACE=1 (machine.rs probe_hit): one line per level frame with
  virtual ms, E20Ah (airboard), gun, ammo, player x/y/speed, E190h,
  energy and every live class-8 actor. For movement tests use a save
  folder with CONFIG.000 byte 0 = 0 (see below); action keys are
  CONFIG.000 bytes 6..9 (2D X jump, 2E C, 2C Z, 36 RShift); C fired the
  TNT test (LAMEPLAY 21 0, pokes e23e=63, e42c=05). Since then it also
  prints lives (E1C6h) and the water line (E180h; 8A6h = no water;
  of LEVEL0.0ww only Dreempipes, world 14, has water).
- Setup now has a Gameplay Options page (config section [gameplay]; the
  loader ignores sections, so older jazz.cfg files still load). Special
  moves, keep ammo and fix bugs moved there. New, all off by default:
  - `unlimited_lives` (`--unlimited-lives`, game.rs UNLIMITED_LIVES): the
    respawn branch skips the E1C6h decrement. Tested by poking E188h =
    7F8h (a fall off the level): off 3 -> 2 -> 1, on stays 3.
  - `unlimited_ammo` (`--unlimited-ammo`, port/gameplay.rs): each frame
    guns 1..3 and TNT (the gunhed set) at 99; gun 4 (E23Ch, items 39/40)
    only once given. E240h (items 14/21) is not touched: its meaning is
    not known yet.
  - `jump_height` percent (`--jump-height`, 25..300, game.rs scale_jump):
    the rising speed is capped at 5 (3 in water; |speed|+1 px a frame)
    and E1FCh rises 1 every 2nd frame, so sqrt scaling was wrong (200%
    gave 160 px of 101). It now picks the impulse whose modelled height
    2 * sum(min(cap, i) + 1) is nearest p%: measured 25/50/100/200/300%
    = 19/41/101/208/290 px (LAMEPLAY 0 0, jump held 80 frames).
  - `level_mode` normal | flying | underwater (`--level-mode`): flying
    puts the airboard back (E20Ah = 457h) every frame it is 0 (not over
    the spaceship 8AEh); underwater makes the player's own water tests
    use a water line of -40h (game.rs player_water, in level_walk,
    level_jump, level_weapons, level_move_x, level_move_y and the
    animation pick) and on water levels (E428h 3..7, 0Bh) also raises
    E182h / 363Ch, so the shading and the fish follow. The jump from
    ground needs y < water, so underwater Jazz swims (as in water).
    Bug fixed 2026-12-22 (the user's report "swimming jazz is invisible
    on the final boss except for his ammunition"): a level's sprite file
    header marks the common sprites it never shows (A2EAh[i] and A410h[i]
    both FFh) and load_sprites skips them, so on a level without water or
    airboard (the final boss, world 23) the swimming and board frames
    pointed at sprites that were never loaded. With a level mode on,
    load_sprites now ends with a second pass over the common file
    (level_mode_sprites: every sprite of the animations in the player
    table E254h, linked parts followed, and flying the board's
    E470h/E471h) that loads the skipped ones, after everything the
    original loads (which stays where it was), hot spot offsets 0 (the
    levels that load them have 0 or 1). World 23 fills the game's sprite
    blocks up to block 15 (the first try, loading them in the first pass,
    left no room for the boss: "Too much sprite mem alloc"), so what does
    not fit goes into a 64K block of our own (DPMI memory, a data
    selector, kept in Hle::extra_sprite_block and reused every level);
    VRAM copies only where VRAM has room. Normal mode loads nothing extra.
  - `projectile_combat` (`--projectile-combat`): after update_bullets, a
    player bullet (flag 20h, class <= 40h) overlapping an enemy bullet
    (flag 20h clear) removes both with the enemy bullet's effect and
    sound (game.rs shoot_down_bullets; x and widths in 4-px columns).
    Tested by poking a still enemy bullet (slot 15, DE42h..) in front of
    the blaster. Dodge (port/gameplay.rs): game key 4 (3DDDh, loaded
    from CONFIG but unused by the game, default Right Shift): 10 frames
    x 5 px the way Jazz faces (both probe rows free), E204h >= 16 (the
    after-hit invulnerability), 40-frame cooldown.
  - `start_at` "W L" (`--start-at W,L`): with no --args, app.rs passes
    the LAMEPLAY start ("/LAMEPLAY" for odd worlds as levels.sh does).
    LAMEPLAY only sets the level, E214h = 2 (never read) and E248h (no
    intro); completing a level goes on along the normal chain. The setup
    list is built from the LEVELl.0ww files present (guardian worlds
    left out), names from PLANET.0ww (length byte 2, name from 3).
  - `cheat_entry` menu (default, as the user asked) | box | original
    (`--cheat-entry`, port/cheatui.rs): cheat_entry seg5:6271 skips its
    key-collection loop and takes the code from a menu of the 16 codes
    (read from DS:0682h, labelled with the code) or a visible typing box;
    the game's own effect switch then runs. Drawn into the shown VGA
    page (vga.rs px_slot, the render addressing; 8x8 letters = the 8x16
    font's row pairs OR-ed), every pixel put back after. Keys: make codes
    from 3DD4h, waited for with port::wait_until. The cheat test script
    (~/.cache/jazz4sdl/scratch/cheattest.sh) types into the original
    prompt, so it needs `--cheat-entry original`.
  - Bug fixed 2026-12-13 (the user's report): in Gameplay Options, the
    rows Cheat Entry (8) and Fix Original Bugs (9) read and wrote each
    other's setting in setup.rs get()/set(). Choosing Fix Original Bugs
    "Off" stored cheat_entry "off" (= original, typed blind). The unit
    test `options_round_trip` now sets every choice of every option and
    reads it back.
- Option setup lists scroll now (16 rows, PgUp/PgDn/Home/End).
- `bad` (cheat 9) is the helper bird: E208h, its 32-point trail at
  [5ACCh]:F000h (draw_bird seg5:524C, queued in the draw list via
  seg4:3892 -> 3756).

Wide view fixes (2026-12-13, user reports):
- Black line in the side columns (line.png, "all sorts of levels", the
  user's config: 16:10, active, see-through always): the bars' colour
  is a palette entry the picture does not use, blackened in the output
  palette. It was picked from the middle picture only; when a platform
  covers a whole row of the middle, that row's sky colour (78E6h gives
  every 2 rows their own gradient colour) is unused there and got taken,
  so the same row of sky in the side columns turned black. The bar
  colour is now chosen after the side columns are drawn (wide.rs
  finish_bars). JAZZ_WIDE_CHECK=1 compares the renderer's level pixels
  with the game's middle picture (outside listed sprites) and prints the
  mismatching rows: only the sun (an overlay, not listed) differs.
- Save / load menus (seg4:2769) and the cheat prompt (seg5:6271) are
  wrapped like the Esc menu (game.rs wide_hold: Tap.hold), so the side
  areas stay while they are up.
- Sprites with a colour byte (E66Ah entry byte 7) were skipped at the
  sides: the hit flash (enemies flickered differently each side of the
  divide) and the helper bird with sneakers (E418h = FA00h tints it 35h:
  "running fast" made it vanish there). They are drawn as seg5:18C3
  does: 35h on byte images = XOR ghost (GC function XOR, bit mask 0Fh:
  latch byte read from VRAM 52h, low nibble XOR the sprite's: a
  textured red, checked by drawing the side sprites over the middle with
  JAZZ_WIDE_ALLSPR=1: 7 of 2437 frames differ, by 1-7 pixels); another colour paints
  the shape (plane-mask images always, byte images in modes 0..3); byte
  images in modes 4+ keep their pixels.
- Water (Dreempipes): side pixels at or below E180h get +80h as the game
  draws them (redraw_view `water <= line`, sprites via seg5:01B5).
- FFh tile pixels: the game leaves the screen as it was, so they show
  stale pixels of an older page that shimmer while scrolling (Dreempipes'
  see-through panels and crosshatch: the "flicker" report, the game's
  own look, same in the original code). The side columns showed the
  row's 78E6h colour there (gradient bars in Dreempipes); now colour 0.

## No stick on the game port (fixed 2026-12-25)

The shipped CONFIG.000 has the joystick on (byte 0 = 3E5Ch = 1), and
LoadConfig keeps that flag without probing. Port 201h used to read as a
stick at count 0 (fully left/up, 3E62h = -1), so the player was held left:
in bot runs, and for players whose game folder has such a CONFIG.000
(user report, HH folder "locked into going left"). Now port 201h reads FFh
unless a controller is in pad mode "joystick" (machine.rs `joy_present`),
as on a PC with no stick: the stick read (seg7:3702) times out and clears
3E5Ch, so the game turns the joystick off itself. Gates that ran with a
joystick-on CONFIG.000 now move the player as the bot's keys say.

## Stale stack: verified but still different

Shadow verification treats memory below SP as dead after a call. Some
original code reads uninitialised locals, though: stack memory left by
whatever ran before. Two places leave that memory different from the
original: the frames of Rust routines, and `call_near` from Rust, whose far
return thunk sits under the arguments and moves the callee 4 bytes down.
If a later routine copies such garbage into DGROUP, every call still
verifies but the logic hashes diverge. That happened with load_level_all
(seg1:1D87): ds:6A66 got a different byte through a later runtime Move
(found with JAZZ_WATCHW=6a66). The source: seg6:2F30 copies a sample
name into a local, then Moves a fixed 13 bytes of it into the channel
table, so the bytes past the name come from older stack contents. At
ss:3DB4 the original's load_level_all leaves DS from `push ds / pop es`
in its object loop (seg1:1EFB). The Rust version now makes the same
stack write (`push_pop`) and matches on all 77 levels; it is no longer
UNTESTED. Tools: JAZZ_WATCHL=<linear> (a watch on any address, e.g. the
stack), JAZZ_PROBE_REGS (prints SS base, SP, BP at a probe). levels.sh and
regress [7] are what catch this, so run them for every batch.

## Test calls (JAZZ_CALLS)

Bots rarely reach a routine's rare cases (a pickup kind, a sprite mode).
`JAZZ_CALLS="frame,S,O,n|f,arg,...;..."` calls routine S:O (near `n` or
far `f`, arguments hex in push order) at that logic frame, from the probe
callback, with the registers put back afterwards. A hooked Rust routine
called this way is shadow-verified like any other call. Argument `sb`
pushes a far pointer (SS, then offset) to a zeroed 128-byte stack buffer;
`b+OFF=VAL` tokens fill it first (a VAL wider than 2 digits writes a
word). Combine with `JAZZ_POKES` (applied first, same frame) to set up
globals or draw-list entries. Examples:

- all pickup kinds: `100,5,31b8,n,sb,b+a=05,b+b=07,b+15=02,...`
  (`b+a` = kind).
- sprite modes: poke draw-list entries 60h..6Fh (E66Ah + 8n: x, y,
  sprite, mode, colour) and the camera (C546/C548), then call
  `5,18c3,n,<n>`; ~/.cache/jazz4sdl/scratch/spr_test.env generates them.
- `|` in the argument list: arguments before it stay on the stack after
  the call. A near string function's `ret n` leaves its result pointer,
  and `call_near` finds its return by SP. Example:
  `200,2,30e8,n,sb,|,1e` (KeyName(1Eh) into the buffer).
- `sb+N`: a far pointer N bytes into the buffer (for a second var
  parameter). Val was tested this way: `...,f,sb,sb+40,b+0=03,b+1=31,...`
  with 25 edge cases (signs, `$` hex, overflow at +/-2^31, trailing
  garbage, empty and blank strings).
- `JAZZ_PORT_WHERE=1` prints where a shadow original was stuck when it
  "did not return".
- A planted bug in the path under test must show up as a mismatch;
  otherwise the test didn't reach it (DrawSprite's unclipped VRAM-cache
  variant is still unreached).

## Decompile status

- As of 2026-12-02 (end of session 5): 295 of 539 functions are ported,
  23.6k of 63k instructions (37.4%), up from 205 / 13.5% at the start of
  session 5. Ported this session, among others:
  - Gameplay: player environment probe, actor spawning from map cells,
    trail/orbit effects, debris, player hit, camera scroll stepping, the
    level loader, the tileset and font loaders, palette effects, and the
    per-frame panel update (the logic probe's routine).
  - The bonus stage, nearly whole: tables, map streaming, player movement,
    the per-frame object update, 3D projection, sprite sorting and drawing,
    the perspective floor, radar, sky, palette cycling, text and the stage
    loader.
  - Startup and menu code: Intr, VGA detect, EXE stamp check, RLE picture
    decoders, image scaling, framed boxes, save-game load, the MASI
    module/driver binding, and the fatal-error path.
- Gates: regression ALL PASS, plus 107/107 (77 levels and 30 bonus
  stages) through the panel_update build.
- Since then: the bullet update (seg9:1442), weapon fire, the music module
  loader, the bonus sprite loader, player drawing with death and respawn
  (seg5:3da6), the water line, and actor spawn and cleanup helpers.
- Also ported in session 6: level_tally (seg5:547A, the end-of-level
  count; forced with E212h = 2), queue_text_right (seg5:2705; its x is
  LongShr (C544h + x) by 2, seg10:0E0B, not a division), draw_bird
  (seg5:524C, the helper bird's trail), screen_bomb (seg5:2CF9, weapons
  5/7; a planted bug in the kill path is caught), the effect spawners
  (seg9:02A4/02F3/0401), aim (seg9:0A48, divide-by-zero kinds excluded
  from tests), boss (seg8:2E8E), darken_block / blit_behind (seg5:1252 /
  134E), the two other bonus floor styles bonus_floor_flat (seg3:1A0D)
  and bonus_floor_fine (seg3:26EC), tested by poking 2852h = 0 / 2; the
  special sprite modes sprite_ripple (FAh/F9h, seg5:0811),
  sprite_tile_behind (FBh, 0B1B), sprite_tile_front (FDh, 0CE7),
  sprite_tile_masked (FEh, 0E91), tested with poked draw-list entries;
  the tally screen pieces tally_skip (5791), tally_labels (585E),
  text_direct_ltr/rtl (2903/2A2A: in 2903 every digit is glyph 23h),
  draw_compiled_at (284B); blit_glyph_solid (seg7:0A5A, text shadows).
  The intro RLE decoders seg7:00E2/007E are ported but UNTESTED.
- Level loading: load_level_all (seg1:1D87) and load_sprites (seg1:01BA,
  1.6k instructions: the two sprite files, the bump allocator over the
  64K blocks, VRAM sprite copies, the compiled sprites, the font remap
  and compiled glyphs) are verified once per level on all 77 levels.
  tools/ready.py: 329/539 functions, 56.2% (about 63% with the join
  pieces).
- Session 6 totals (2026-12-02): about 54% of instructions in Rust
  (35.4k of 65.5k, counting UpdateActors' 2.3k-instruction case block that
  functions.json misses, and the join pieces: 2.7k of PlayLevel's 3.3k,
  0.8k of the bonus loop's 1.4k). tools/ready.py counts whole functions
  only: 312/539, 46.8%.
- Session 6 (2026-12-02): the per-frame level renderer is now Rust from
  the top: RenderFrame seg5:5988, DrawSprite seg5:18c3 (compiled sprites,
  four planar blitters with clipping, the 35h XOR ghost, the VRAM-cache
  masked copy), RedrawForeground seg5:1499, plus ObjectCollisions
  seg5:369d, ApplyPickup seg5:31b8 (all 42 pickup kinds) and DrawText
  seg7:1659. 301 functions, about 40% of instructions.
- Then UpdateActors (seg8:3d2b) complete: all 64 behaviours (about 12 KB
  of case code), dying objects, the boss ending, the shooting animation,
  the activity window. It passes 91.7k verified calls over all levels,
  forced-kind and forced-field tests for the behaviours the bot never
  meets, and the gates.
- Still large and unported: PlayLevel seg5_6828 (3.3k instructions), init
  seg1_01ba, start-up seg1_2647, the bonus main loop seg3_44f7, menus
  seg7_223d.
- Skipped on purpose (timing-bound, like run_stage and menu_leave):
  the CRT unit's seg9_379c / seg9_38c9 / seg9_3a41.
- Session 7 (2026-12-06): 393/539 functions, 69.9% of instructions
  (tools/ready.py). The whole program runs under program_entry (seg1:0002)
  and the main menu, game loop, play_stage, menu_select and cut_play
  (seg7:301E) are Rust. Then:
  - menu_frame (seg2:0634): the 70 Hz tick spin at 0641h is an emulated
    stub (thunk 7FF3h, `tick_stub`), so the timer IRQ is taken while it
    spins. Verification masks interrupts, so `verifiable_now` in
    port/mod.rs only compares the calls whose spin is not taken
    (3E48h != 167Ah). A routine whose original spins on an IRQ-fed
    variable needs an entry there.
  - hiscore_table (seg2:38A1). It is tested with a crafted HISCORES
    (millions, ".", short, zero, negative and extreme scores). "HACKED"
    prints as "HAC.KED": the original formats it like any 6-digit score.
  - menu_wipe (seg2:57D4, LIVE_RERUN + DRIVER_TIMED: 32 retraces) and
    difficulty_menu (seg2:5AF0, NO_VERIFY). The latter is checked by
    whole-run logic hashes against JAZZ_PORT=-difficulty_menu, with a
    replay that moves the selection.
  - HLE fix: DOS treats "NAME." as NAME. The game opens its table as
    ".\HISCORES.", which used to fail and silently fall back to the
    default table (all 10.000). The shipped JOSH table now loads.
    Goldens were re-blessed for it. The old ones are kept in
    ~/.cache/jazz4sdl/scratch/golden-before-hiscores. Only the frames
    while the table is on show (4936-5702) and the DGROUP table differ.
  - menu_wait (seg2:096C, NO_VERIFY): waits N seconds of the clock 3E4Ah
    or until a key, with a menu frame every 59h polls.
  - High score entry: hiscore_enter (seg2:3C84, NO_VERIFY), its nested
    hs_text / hs_rect / hs_cursor (3B68/3BC2/3C06, the cursor NO_VERIFY:
    it waits for ticks), and save_hiscores (seg2:37EE). Scenario:
    `JAZZ_CALLS="600,2,3c84,n" JAZZ_POKES=600:e1d8=0002,600:e18c=ffff,
    600:e18e=00ff` on `LAMEPLAY 0 1`, with typed keys as frame-600
    offsets ("f 600 <ns> <scancode>"; ~/.cache/jazz4sdl/scratch/hs/
    hs_enter.log, hs_esc.log; the run must last past the 30 s closing
    wait). Results: identical HISCORES, 0 verify mismatches (about 1850
    verified calls). Afterwards only the timer bytes and E460h (the
    level-time copy) differ, by one second. The keys come in real time
    and the clock's sub-second phase differs between the runs, as with
    every Rust routine (they take no emulated time). Note that the
    original's nested call hits the run deadline inside the wait if the
    run is too short ("run time limit reached inside a nested call").
  - Static linking: SDL2 is now bundled and linked statically by default
    (Cargo.toml features "bundled", "static-link"; needs cmake). glibc
    stays dynamic, because SDL dlopens its X11/Wayland/audio backends and
    lockstep.rs dlopens unicorn.
  - Small routines, all verified by JAZZ_CALLS on `LAMEPLAY 0 1` (none
    is reached by the bot or the attract mode): key_pressed (seg9:3A83),
    music_stop / music_play_file (seg7:01E2 / 019D), default_options
    (seg2:4338), joystick_detect (seg7:386F), table_pair_reset
    (seg4:0886), copy_block_134x110 (seg2:65CE), free_slot16 (seg9:0A13),
    title_reset (seg2:634D) and vga_fill_rect (seg2:3F56).
    block_write_checked (seg6:3B3B, BlockWrite; first misnamed as a read).
  - Pitfall: a routine that starts with `push bp / mov bp,sp` gets its
    frame from the dispatcher. Its port must use enter_frame / fr16 /
    leave_frame, not Entry::nw + ret. Otherwise the return address is
    read from the wrong slot ("return to ... vs ...; sp ... vs ...").
  - JAZZ_CALLS for a nested routine: pass a plain SS offset as the static
    link (e.g. `9,0a13,n,3000`). `sb` pushes SS too, and the original then
    faults the same way, so it is no test.
    Far arguments go in push order: segment first, then offset.
  - Next batch (22 routines, 0 mismatches by JAZZ_CALLS, none reached by
    the bot or the attract mode): page_bytes_shift (4:0DB1),
    vga_copy_word (6:245B), mark_pixel / erase_marks (2:01E0 / 08AA),
    shade_item_box (2:6A63), dissolve (6:240D), speaker_step (6:3297),
    planes_save / planes_restore (1:0053 / 00B9), difficulty_box
    (2:3ED2), mode_x (7:39D7), wipe_left (6:25F6), text_sweep (2:09EB),
    fade_to (6:2972), ring_to_screen (4:1A1D), wipe_pick_a / _b
    (2:55F6 / 56A2), menu_move_highlight (2:2800), panel_bar (4:1F90).
    The key waits pause_until_key (7:3250, emulated stub 7FF4h for its
    key-or-button spin) and menu_wait_key (2:090D) are NO_VERIFY.
  - planes_save/restore copy 4E20h bytes from BB08h, which wraps past
    FFFFh: offsets must wrap at 16 bits like SI/DI.
  - LONG_SHADOW (port/mod.rs): dissolve (up to 256 retraces) and
    text_sweep (90) need more than the 50M-step shadow limit. They get
    2G steps instead of being left unverified.
  - Next batch (13, 0 mismatches by JAZZ_CALLS): draw_image (7:09B0;
    its top clipping uses x for y and an unset local as the pitch, kept),
    cross_fade (2:64F0), draw_glyph_text (7:1893; returns the unset local
    bp-2), zoom_blit / zoom_framed (4:0513 / 05DC), save_macro (7:363D,
    writes MACRO.n, the demo recorder), font_unload (7:1D8D), panel_box
    (4:1C5C; when light < dark it outs a mask to port 3xxh, kept),
    draw_star / erase_star (4:08B1 / 0A37), joy_grid (2:3F92) and
    star_new (4:06D9).
  - This range (the list from session 7) is done apart from seg9:3A41.
  - Done since: episode_start (seg2:67F5: E1D8 wrapped to 0..9, the
    E1D4/E44A table, then both level files must exist; 10 E1D8 values,
    0 mismatches), keys_list (seg2:49B4, the Change Keys list, nested;
    4 calls incl. the menu-id 457h highlight, 0 mismatches) and yes_no
    (seg2:28B6, the Yes/No box, NO_VERIFY input loop; its only caller is
    the joystick calibration). yes_no scenario: `JAZZ_POKES=300:3e5c=00`
    `JAZZ_CALLS="300,2,28b6,n,sb,b+0=03,b+1=41,b+2=42,b+3=43"` on
    `LAMEPLAY 0 1` with keys "f 300 <ns> <sc>" (Right+Enter, Esc,
    Right+Left+N, Z), `--seconds 40`: logic and frame hashes identical
    to `JAZZ_PORT=-yes_no` in all four.
  - Next batch: the CRT/DOS register helpers crt_get_cursor /
    crt_set_cursor (seg9:3C7E/3C85, tail jumps into bios_video),
    crt_set_mode (seg9:3810, the near calls' return addresses rewritten
    below SP as the original leaves them), fsplit_part (seg7:3BE3) and
    find_tail (seg7:3B42, ASCIIZ name to Pascal in place / DosError),
    plus static_noise (seg5:2B54, 65536 LCG pixels in all four pages;
    called from PlayLevel). All registered with Out::AllFlags and
    verified by ~/.cache/jazz4sdl/scratch/crt_test.sh (FSplit 7:3B91 and
    FindFirst 7:3AEA with several paths/patterns, both cursor calls, modes
    13h/0103h/7, three seeds): 24 calls, 0 mismatches.
  - menu_input (seg4:1E58, NO_VERIFY): the in-game menu's poll. The idle
    spin is the emulated stub 7FF5 (waits for one of the routine's key
    flags, or returns at once while the joystick is on); Rust does the
    decisions. Two Esc-menu replays (Down/Up/Esc, Down/Enter/Enter/Esc):
    logic and frame hashes identical to `JAZZ_PORT=-menu_input`.
  - glyph_text (seg4:1AA8): text in the compiled-sprite font (glyph code
    called far with DS = VGA, SI = destination; XOR-through-latches mode
    when arg mode > 0). 38 and 41 verified calls in the Esc-menu replays.
  - Verification: INPUT_LOOPS (port/mod.rs). A shadow original that
    reaches a key wait (menu_input, yes_no, menu_wait, ...) as a nested
    call can never return with interrupts masked; that verification is
    now "inconclusive" (logged with JAZZ_PORT_LOG), not a mismatch: the
    state rolls back to the entry and the call runs live (skip_verify).
    This was the "level_menu_keys: original did not return" report on
    any run that opens the in-game menu.
  - Replay keys given at absolute times can land on a different logic
    frame with the port than with the original (Rust takes no emulated
    time), so port-vs-original hash comparisons need frame-relative keys
    ("f N ns sc") and a fresh save directory per run (parallel runs that
    share one write each other's files). Compare the common prefix:
    the original reaches fewer frames in the same time.
  - Text and view: write_text (seg7:196D, text at the pen with
    right/centre alignment g3AFE and the (-1,+2) shadow), write_line
    (seg7:1D11, + newline), map_markup (seg7:0B6F, the help-text glyph
    map with @NPAGE/@CPAGE/@SCORE/@PICK1-4 codes and in-place upper-casing
    when DS:702 is set; its for loop ends on index = length exactly) and
    redraw_view (seg6:05DD, the full level view below the sky split, with
    the water line palette shift; sibling of redraw_level_view 07B4).
    Tests: ~/.cache/jazz4sdl/scratch/wt_test.sh (fonts 0-2, alignments
    0/1/2/5, shadow, colour; 14 markup strings) and the level gates.
  - Dos unit: dos_fsplit (seg7:3B91), dos_find_first (3AEA, path as
    ASCIIZ on the stack, int 21h/1Ah + 4Eh) and dos_find_next (3B28),
    driving fsplit_part / find_tail with the original's registers
    (crt_test.sh: 4 + 3 + 1 calls, 0 mismatches).
  - Gates for the CRT helpers, static_noise, menu_input, glyph_text and
    INPUT_LOOPS: regress ALL PASS, levels 111/111.
  - Text/view/Dos batch gates: regress ALL PASS, levels 111/111.
  - Next batch (gates pending at the time of writing):
    - Crt: crt_where_y (9:39D2), crt_goto_xy (9:399A), crt_put_char
      (9:3C04: bell, BS, CR, LF, else AH=09h + advance/wrap),
      crt_newline (9:3BFD, CR then falls into 3C04 with LF); MASI
      dword calls masi_fn17/18 (9:36BD/36DF).
    - Palettes: palette_restore_fade (2:6A3E), palette_grey_fade (2:69A7;
      Move(4E7C -> 5CF8), Move(4E7C -> 457C), luminance 30/59/11).
    - Menus: read_key_code (2:4BAC, INPUT_LOOPS), menu_cursor_blink
      (4:2681, nested), zoom_box (4:1D61), message_box (2:2E6D),
      greetz_screen (4:20A7, "arjan greetz:"), keys_unique_check (2:4C56,
      the 7 key bindings must differ, else "key setup error"),
      setup_required (2:63BF, NO_VERIFY: message then Halt).
    - circle (6:249A) is CircleReveal(src, x, y, r): its points copy
      words of the buffer src to the screen (the nested 6:245B loads DS
      from src), so a JAZZ_CALLS test needs a valid selector there (1FFh
      used), not a colour; circle_wipe (6:25A0) = radii 0..DBh at
      (A0h, 64h), three per retrace. stars_update (4:0BBD, title
      starfield; idiv overflow returns an Err).
    - Tests in ~/.cache/jazz4sdl/scratch: crt2_test.sh, new5_test.sh
      (JAZZ_CALLS, all verified, 0 mismatches); mb_test.sh, kuc_test.sh
      (duplicate keys poked), gz_test.sh, sr_test.sh, and the
      read_key_code half of crt2_test.sh (hash comparisons against
      `JAZZ_PORT=-name`: logic and frame hashes identical).
    - JAZZ_POKES needs `frame:` on every entry
      (`300:3e5c=00,300:3dd8=1e`).
    - Gates: regress ALL PASS, levels 111/111.
  - RTL internals (gates: regress ALL PASS, levels 111/111):
    - Real48: the near register routines behind the far entries are now
      hooks of their own (real48.rs: real_add_n 113F, real_sub_n 113B,
      real_mul_n 1202, real_div_n 1305, real_cmp_n 137C, real_cmp_mag
      1393, real_from_int_n 13A6, real_to_int_n 13E2, the B-preserving
      149C/14A6/14B0/14BA, Int 14C4 and Frac 1515 (far), and the
      polynomials 18A7 (A * P(A^2)) / 18C0 (P(A), CX entries at cs:DI),
      split as `poly` / `poly_inner`). Found by the new hook: Int's
      `xor al, al` exit (1512) set AL without the flags. Test:
      scratch/r48_test.sh (r48gen.py: 90 random register cases).
    - rtl.rs register helpers, flag-exact: file_check_inout 0BAB,
      text_inout_func / text_flush_func 0925/0933, text_flush_if 090A,
      digits_word 0301, digits_long 19CD, str_long_digits 19B1,
      rand_next_seed 196C (the original shifts and adds), param_scan
      0CDE, text_put_spaces / text_put_block 0803/0852 (the pushes around
      the InOutFunc call are real stack writes), file_pos_size 1B57
      (reads its file from [SP+6]), dpmi_rm_callback 0108 (sys_init now
      calls it, as the original does), and the heap sub-allocator:
      heap_global_alloc 0433 (global_alloc now sets the flags of
      `or ax, ax`), heap_fit 04B8, heap_new_block 047C, heap_sub_alloc
      044E. This game's GetMem never reaches the sub-allocator
      (HeapLimit 0), so those are tested by JAZZ_CALLS only.
      Tests: scratch/rtl_test.sh, rtl2_test.sh, fps_test.sh.
    - JAZZ_CALLS: register tokens take `ds`, `ss` or `sb+N` as values,
      `es=` sets ES, and a bare `ds` argument pushes DS.
  - Game routines unblocked by the RTL work: crt_check_break (9:38C9;
    "^C", then the jmp to 9:375F = Halt(255)), joystick_calibrate
    (2:41A2), message_box4 (2:65F2, nested: the static link is pushed
    last, at bp+4), expand_score_codes (7:1496, codes 8Ah..90h),
    keys_setup_menu (2:4D40), quit_program (2:0A90: ENDING.000 decoded
    to the text screen, and the PROMPT=$P$G fake prompt), save_slot_menu
    (2:4F4A), snow_update (2:022E, the Holiday Hare snow).
    - Input loops and the two Halt paths are NO_VERIFY; tested by
      scratch/hc.sh (port vs `JAZZ_PORT=-name`, frame-relative keys, a
      fresh save dir per run; `SAVES=` copies save files in) from
      batch1.sh / batch2.sh: all logic and frame hashes identical.
      snow_update and expand_score_codes are shadow-verified
      (v3_test.sh: 40 + 1 calls).
    - Test pitfalls: the scripts' `hexs` takes decimal offsets; pokes
      at frame 300 land in the verified frame routine (spurious
      level_frame_update mismatch): poke at 305.
    - ready.py: 520/539 functions, 83.1% of instructions.
  - Menus and the cheat entry: options_menu (2:6164; its join at 61A0
    is now `options_result_body`, shared with options_menu_result),
    planet_approach (4:0E0E), ingame_menu (4:21EE), save_load_menu
    (4:2769), cheat_entry (5:6271). save_slot_menu's slot scan is
    `scan_save_slots` with a `SlotScan` descriptor (both menus use it).
    All NO_VERIFY + INPUT_LOOPS, tested by hc.sh (batch3/4/5.sh).
    - planet_approach: logic hashes identical; frame hashes differ only
      at frames 873-874 (a DAC/clear transient the port does at once),
      accepted as for the earlier scene ports.
    - New idle stubs: 7FF6 tick32_stub (wait for the 32-bit tick
      3E42/3E44 to advance) and 7FF7 cheat_idle_stub.
    - cheat_entry: Backspace (0Eh) starts it, then scancodes are
      collected and compared with 16 codes at DS:0682 (8 bytes each):
      GUNHED, BOUF, SABLE, CSTRIKE, DARCY, DOOM, KEN (Halt 0), HOOKER,
      MARK, BAD, LAMER, HOCUS, CHECK, ARJAN, GREETZ, TIM. All 16
      match the original (logic + frame hashes).
    - **The original's cheat loop races the keyboard IRQ**: while not
      started it reads 3DD4 twice (`cmp 0Eh`, then `cmp 0`). A key that
      lands between the two reads counts as "another key" and ends the
      entry, so whether Backspace starts the entry depends on the
      instruction phase. In these runs about half of the press offsets
      hit the window. The stub is therefore the original loop
      (62CF..6397) read for read, with the three state changes (start,
      append, leave) handed back to Rust through CL. The port has the
      same race, but at a different phase: its prologue runs no emulated
      instructions. Tests press Backspace at +1.000377 s, which avoids
      the window on both sides. Once started, the race has no
      observable effect.
    - JAZZ_CALLS_LOG=1 prints each injected call's virtual duration and
      the frames it spanned. JAZZ_WATCHW=off logs emulated writes to a
      DGROUP byte (Rust s8 writes show the last emulated PC).
  - episode_menu (2:6B36, the new-game episode list with the picture
    cross-fade; NO_VERIFY + INPUT_LOOPS): batch6.sh, 6 cases identical
    (Esc, Down/Up with wrap, digit jump, 0, the 3E0Ah key). Quirk kept:
    the 3E0Ah key's branch clears 3DE9h, so that key stays pressed.
    - ready.py: 526/539 functions, 87.5% of instructions. Left: RTL 0706, 02E3, 0987, 03DB,
      0271 (Halt), 19ED; game 1:2F6A, 7:223D, 3:44F7, 5:6828;
      seg9:3A41 (kept, below).
  - Cut-scene pages: cut_page_ops (7:2241, `Ret::Join(0x2DC7)`), the
    command interpreter of seg7:223D. 223D's key and timer wait loop
    (2DC7..2FCB) and its finish stay emulated: they poll keys and
    scene_tick_channels takes no time, so a Rust loop would spin
    without time passing. DRIVER_TIMED: while the shadow original reads
    the file, the music driver runs on elapsed time.
    - Scene format (*.0SC): "Digital Dimensions" + 1Ah; dword at 13h =
      resource table (word count, then dwords); word at 17h = page
      count; page table at 19h (dwords). Opcodes are the bytes at
      DS:0748..0766 (P E L * ( - A X F R S ? G @ ^ T W J ] DB B1 A6 A7
      Q > space _ | " H #). scratch/scene.py lists a file's pages.
    - Quirk kept: op 74Ch ('(') reads its music name into link-12Ah but
      plays the frame's bp-116h (the last name read). No shipped scene
      uses it.
    - Op 766h ('#') switches the page wait to Y/Z (next) and N/Esc (end).
    - Tests: the intro (41 calls) and ORDER, INSTRUCT, END, ENDE1..9,
      CHEAT, STARTUP through JAZZ_CALLS (`305,7,301e,f,<name>,sb+40,
      g:5ad2,g:5ad0,g:5ace`; `g:OFF` is a new token that pushes a DGROUP
      word). All shadow-verified with 0 mismatches. These cover 22
      opcodes; scratch/mkscene.py builds TEST.0SC (ORDER with two pages
      that use the other 9; it goes in the save dir), so all 31 are
      verified. Logic hashes are identical in batch7.sh. Frame hashes
      show the same images, shifted by 1..5 frames (the
      interpreter takes no emulated time and music start moves the
      frame pacing). The original is not stable here either: at
      JAZZ_NS_PER_INSN=21 its own frame hashes differ from the 30 ns
      run, with identical logic.
    - JAZZ_CUT_OPS=1 prints each executed opcode.
    - ready.py still lists 7:223D (it counts whole functions; the wait
      loop stays emulated).
  - RTL write_char (seg10:0987, Write(f, Char) with width; `Ret::Far(4)`,
    flag-exact): width-1 spaces first (seg10:0803), then, with InOutRes
    clear and the record open for output (mode D7B2h, else InOutRes :=
    105), the char at ++BufPos; a full buffer runs InOutFunc (0925). JAZZ_CALLS on Output (DS:F584) with widths 1, 3, 0, FFFFh,
    plus InOutRes poked to 5 and a closed record (DS:0020): 8/8 verified.
  - bonus_marathon (2:24B0, NO_VERIFY): the episode menu's 11th entry
    (shown when BONUS.000 exists; E1D8h := 3E7h). Plays BONUSMAP.000..060
    in turn from E44Ah = 0 (a missing map is skipped). A stage only
    counts as finished when it ends with E41Ah = 0 (the exit; a time-out
    sets 3 and replays the same map, Esc+Y sets 8 and ends the run).
    Finished stages store the time left in a word array at bp-4Ch with
    no bound (sic): past 27 entries it runs into the name buffer at
    bp-16h. The statistics screen shows the count, the total of 78E4h
    and the truncated mean time as m:ss.
    - Tests (hc.sh, JAZZ_CALLS `305,2,24b0,n` from LAMEPLAY 0 1): Esc+Y
      in stage 0; a time-out then Esc+Y; and two stages ended by timed
      pokes of E666h (`t25:e666=01,t45:e666=01`) then Esc+Y, giving 2
      finished, average 1:44. All have identical frame hashes (up to
      10038 frames).
    - JAZZ_POKES now takes `tSECONDS:off=val`: the poke happens at that
      emulated time, from the run loop and the nested-run feeder. The
      frame-based pokes run in the probe callback, which is not active
      during a call made from JAZZ_CALLS (the callback is taken out
      while it runs), and the bonus loop is not a logic frame anyway.
    - hc.sh takes ARGS= (default "LAMEPLAY 0 1").
  - RTL exit and file-function calls:
    - halt (seg10:0271, NO_VERIFY): ExitCode 1638h, ErrorAddr := nil, DS
      = DGROUP, STI; the ExitProc chain when PrefixSeg (163Eh) is set;
      the "Runtime error" message if an ExitProc left an ErrorAddr; then
      INT 21h/4Ch through soft_int.
    - exit_procs (02E3, NO_VERIFY): while ExitProc (1634h) is set, clear
      it and InOutRes and call it far (AX = 2E3h, ES:BX = the proc). The
      original jumps there with retf and cs:02E3 pushed as the return.
    - file_func_call (0706): ES:DI = record, BX = slot; calls the
      function, a nonzero AX goes to InOutRes, ES:DI restored. Only
      reached when the text Reset/Rewrite/Close ports are excluded (they
      inline it): 2 calls, 1 verified.
    - Test: quit from the main menu with `--headless --key 3:01 --key
      8:1c --key 12:01 --key 16:01 --key 20:39 --key 24:1c` and
      JAZZ_POKES=t7:3e5c=00, which turns the joystick off so the credits
      take the key. Exit 0, 965 frame hashes identical, identical save
      dir. (state_hash includes icount, so it differs in any port run.)
    - heap_alloc (03DB, Out::AllFlags): the Rust helper sys_getmem
      already used, now also a hook. Its exits set the original's flags:
      `xor ax,ax` for size 0 and for HeapError = 1, `cmp ax,1` on
      failure. Tested with sys_getmem excluded and JAZZ_CALLS GetMem of
      10h, 100h, 2000h, F000h, 0, 4, 1FF0h: 7/7 verified. (A poke at a
      frame inside the JAZZ_PORT_VERIFY window shows up as a spurious
      level_frame_update mismatch; keep the window below the poke frame.)
  - ready.py: 535/539 functions, 97.7% of instructions. What remains
    emulated, and why:
    - 7:223D: the cut-scene key/timer wait loop.
    - 9:379C, the CRT init's video setup plus Delay calibration (once
      at startup): it spins on the BIOS tick (0040:006C) until it
      changes, then counts in 3A41 until the next tick. Both loops
      measure emulated time, and Rust loops advance none.
    - 9:3A41: the counting loop itself.
    - 10:19ED: inlined in sys_val, its only caller, so it never runs in
      port mode.
    Everything else in JAZZ.EXE runs as Rust.
  - verifyall.sh (2026-12-07, after the RTL batch): 108 runs,
    2,158,693 verified calls, 0 mismatches. Its "verified in no stage"
    list grew from 98 (2026-12-02) to 412 names, all accounting:
    - Routines that now run inside a ported caller are not called through
      their own hooks, and are verified as part of that caller. Examples:
      the actor cases inside update_actors (ACTOR_INLINE, 300 verified
      per run) and blit_sprite.
    - Routines under the NO_VERIFY wrappers (play_level, bonus_stage)
      are verified only through their own nested hooks.
    - Menu, cut-scene and RTL paths are covered by the hc.sh tests
      instead.
  - Kept on purpose: seg9:3A41, the counting loop of the CRT Delay
    calibration (its iteration count is the measurement; a Rust loop
    takes no emulated time).
    - Phase 2 analysis (2026-12-07): both loops are pure functions of
      virtual time. Delay(ms) (3A23) runs ms x (F47Ch + 1) passes of the
      4-instruction loop 3A41 (sub / sbb / jb / cmp-je): its exit test
      compares with the byte at BIOS 0040:0000 (COM1's port, never
      changes), so it always counts out. The calibration (379C) spins
      until the BIOS tick 0040:006C changes, then counts until the next
      tick: F47Ch = (FFFFFFFFh - remaining) / 37h, determined by the tick
      period and the ns/instruction model. A CPU-free version needs only
      the time model (advance icount by the pass count) plus interrupt
      delivery at the same instruction counts inside the wait, which is
      the phase-2 interrupt scheduler.
  - Test-harness pitfalls found here:
    - The exclusion syntax is `JAZZ_PORT=-name1,name2` (leading minus).
      `all,-name` enables only hooks literally named "all" / "-name",
      i.e. none: such a run is the whole original, not "all but one".
    - LAMEPLAY needs the title screens skipped (Enter at 2 s and 4 s, as
      mkbot's logs do), and a replay run needs `--seconds`, or it runs
      until the outer timeout.
    - DS:3E5C (joystick on) is 1 in these runs and the absent stick
      reads as "left", so input loops that poll the stick never see keys:
      poke it to 0.
    - A JAZZ_CALLS call made at a frame whose frame routine is being
      shadow-verified is not verified itself, and the frame routine then
      reports a (spurious) mismatch: use frames past JAZZ_PORT_VERIFY.
    - New token `so+N`: pushes only the SS offset of the buffer (+N), the
      static link of a nested routine (`sb+N` pushes SS too and leaves it
      on the stack after a near `ret 2`, which hangs the call).
- Helpers for porting (src/port):
  - `Entry::w/b/ptr` (far args) and `Entry::nw` (near args);
    `g8/g16/s8/s16` (DGROUP); `FarPtr`; `ret(Ret::Far/Near)`;
    `fr8/fr16/fw8/fw16` for frame locals.
  - `pcall(seg, off, args)` for far calls; `call_near` / `call_near_pre`
    for near calls (exact stack depth); `call_far` for far pointers;
    `soft_int`.
  - `wait_status` / `spin_until` for VGA and timer waits; `inb/outb/outw`
    port helpers; `dac_write` for palette uploads.

## Status / next steps

- [x] Boots, intro, menu, credits; SB16 music/SFX driver initializes and streams.
- [x] In-game: New Game → difficulty → episode list (1-6, A-C, X Holiday Hare) → planet → Diamondus level 1 plays.
  Headless key script: Esc@3s (skip intro; cursor goes to Exit), Up x5, Enter x3.
- [ ] Verify all episodes and HH levels.
- [ ] Demo playback (MACRO.*) as the first whole-game determinism test.
- [ ] CPU cross-check vs unicorn (QEMU x86) in lockstep, plus the
      SingleStepTests 80386 suite.
- [ ] Performance: lazy flags (host ~40-110 MIPS; needs > 33 for real time).
- [ ] Begin decompilation: map units/segments, then the game loop, physics,
      enemies, level loader, renderer.
- DOSBox (GPL) is reference only. No code is copied into the port.

## Sound driver: towards a native player (2026-12-07)

Listings: `tools/drvdis.py DRIVER.MUS` -> analysis/drivers/mdrv000d.asm
(MLPR) and mdrv004d.asm (SB v2.90). A PMOD16 image is one segment: header
at 0 (+28h dispatch entry `shl bx,1 / call [bx+T]`, +2Ch second entry,
+4Ch the driver's own data selector, patched at bind), code and data
through the same selector.

Binding (seg9:32BD, masi_bind_driver(w0, w1, w2, w3, param)): w0/w1 =
MLPR ("MASI Line Processor", the module sequencer) data/code, w2/w3 = the
card driver. Game call table in seg9: 3259h = card dispatch (all `masi_*`
calls, BX = function), 325Dh = MLPR dispatch (table at 0754h: 0 init 0774,
1 07F8, 2 09AC, 3 09E9, 4 07AE; setup_module uses 1 and 4), 3255h =
MLPR +50h (the voice record area 160h), 326Dh = MLPR +58h (1C0h: 32
channel records of 24h bytes). The card driver calls MLPR's tick through
far [2BEh] (= MLPR entry +2Ch, 07DA: `call 0A52h`, AL = status 160h).

SB driver functions (table 027Eh, 00h..1Dh; 15h..19h are a common stub
02F3): 00 0335, 01 03F4, 02 2506, 03 250C, 04 0C7C, 05 0476, 06 058A,
07 0413, 08 042B, 09 043B, 0A 044D, 0B 094A, 0C 0ADB, 0D 0A9D, 0E 096F,
0F 0AED, 10 0B06, 11 0B17, 12 0B23, 13 0BA1, 14 0BAF, 1A 0BF6, 1B 0C17,
1C 045E, 1D 0B58. Used by the game (JAZZ_MASI_LOG=1 logs every call with
registers, from masi_with): 04 (the poll, from the timer ISR and the
fades; ~60/s), 12 and 0C (music/sample setup and position), 0F, 05, 06,
08, 15, 1A, 1B, 1C, plus 01, 07, 17, 18 through their own wrappers.

fn_04, the poll: guard byte C77h; [49Bh] = samples the DMA position says
are free (>= 80h or nothing happens); loop: every [49Eh] samples call the
MLPR tick (far [2BEh]), mix up to that many through [C72h] into the
16-bit buffer at [48Ah]; then [C74h] converts into the DMA ring (wrap at
[496h]). Only [49Bh] touches hardware time; mixing and sequencing are
pure computation.

Plan: (1) late hooks for driver code, installed from masi_bind_driver
(pseudo segments for MLPR and the card driver, base = the selectors
bound), so driver routines can be ported and shadow-verified like EXE
code; (2) port MLPR (card independent); (3) port the SB driver's API and
mixer ([C72h]/[C74h]); (4) the native build runs fn_04's loop from the
audio callback instead of the DMA position, and needs no card emulation.
With other cards chosen the native player still mixes like the SB
driver. Game logic reads driver state (fn 0C results, masi_state_word);
check which of those depend on time before (4).

Progress (2026-12-07, later):
- Late driver hooks work: `install_driver(m, SEG_MLPR|SEG_SB, base)` from
  masi_bind_driver (the SB hooks only when the card header says
  "MASISBSERIES"); a bind inside a verification is deferred to the next
  dispatch outside it (`deferred`), so both halves compare unpatched.
  Reports name them seg64/seg65.
- `port/masi.rs`: SB fn 1Ah/1Bh (0BF6/0C17, music / effect volume) ported;
  verified 2/2 each with `JAZZ_PORT_VERIFY_ONLY=sb_music_volume,sb_sfx_volume`.
- `JAZZ_PORT_VERIFY_ONLY=a,b` (new): verify only the named hooks. Needed
  for driver ports, which otherwise sit inside verified callers (and the
  `masi_*` wrappers exempt driver memory from their compare).
- `JAZZ_MASI_LOG=1` also prints the SB driver's mixer state (through its
  own data selector, header +4Ch). SB16 run: mixer [C72h] = 0FB0h,
  converter [C74h] = 0DB3h, DMA position [49Bh] = 2236h, 49Ah = 2
  (stereo), mode 22E9h = 2, shift 22F3h = 2, 49Eh = C5h samples per MLPR
  tick, DMA ring 496h = 800h. The pointers come from tables 22C9h/22D1h
  (mixer, by mode and stereo) and 22D9h (converter).
- The mixer (0D5Ch.. for mono, 0FB0h.. stereo) is self-modifying: per
  voice it patches immediates at 111Ah..1120h (volume table bytes from
  928h, panning 8C8h) and the inner-loop call target at 11FDh (12C5h,
  14F2h, 177Eh, 1A0Ah: the loop variants by voice flags 8A8h bits 1/4/8).
  A Rust port picks the variant instead of patching. Voice tables are
  per voice (32): 8A8h flags, 8C8h panning, 8E8h, 908h class (1 effect,
  2 music), 928h volume; 768h/668h/828h dwords and 7E8h words per voice
  (position / step / end, to be confirmed).
- More SB ports (masi.rs), verified with VERIFY_ONLY in the 40 s menu and
  the LAMEPLAY 0 1 run, 0 mismatches: 058A sb_set_tempo (fn 06: 49Eh =
  [492h] / (2*BPM/5); rate 10050 Hz on SB16), 0C38 sb_silence_class
  (covered by its callers), 0413 sb_music_start (fn 07, tempo 125), 042B
  sb_music_stop (fn 08), 045E sb_stop_all (fn 1Ch, still calls the
  original 2279h). 043B sb_music_pause / 044D sb_music_resume (fn 09/0Ah)
  are UNTESTED (no run pauses the music). Status block far [2BAh]: +0
  state (0 play, 1 stop, 2 pause), +1/+2 music/effect volume, +2Bh tempo,
  +58h far pointer to the 32 MLPR channel records.
- `call_near_drv(m, seg, off)`: near call into driver code from a driver
  port (returns through one of that driver's hook entries).
- SB voice functions (masi.rs), VERIFY_ONLY in menu + LAMEPLAY, 0
  mismatches (200 calls each, thousands run): 0A9D sb_voice_start (fn 0Dh),
  0AED sb_voice_stop (0Fh), 0B06 sb_voice_volume (10h), 0B17 sb_voice_pan
  (11h), 0B23 sb_sample_sign (12h: bytes ^ 80h once, record flag bit 3,
  count at record +36h), 0BAF sb_voice_freq (14h: 16.16 step = Hz/rate).
  0BA1 sb_voice_playing (13h) is UNTESTED. Voice tables: 5E8h+4v sample
  start (offset | page << 16), 5A8h+2v page, 668h+4v position, 6E8h+4v
  loop start, 768h+4v end, 828h+4v step, 7E8h+2v fraction, 8A8h+v flags
  (bit 0 playing, bit 1 looped), 8C8h pan, 8E8h volume, 908h class.
- 094A sb_voice_alloc (fn 0Bh), 096F sb_sample_play (0Eh: sample record
  +0 flags (bit 7 looped, bit 3 signed), +2Dh data (offset | page << 16,
  -1 none), +33h last voice, +36h length, +3Ah/+3Eh loop start/end, +42h
  flags (bits 0/1 -> voice flags 4/8), +43h pan, +44h volume, +45h rate),
  0ADB sb_sample_play_at (0Ch): verified, 0 mismatches. tools/drvdis.py
  now restarts the sweep at every label (data before 094Ah had hidden it).
- 0476 sb_set_voices (fn 05h), 20A2 sb_build_volume_table (words
  (byte*vol)>>5, vol 0..31, at [26Eh]:0), 20CD sb_build_clip_table (1000h
  bytes at [26Eh]:[490h]: zeros, a ramp of 10000h/BX steps, FFh):
  verified, 0 mismatches.
- 0DB3 sb_convert (the SB16 converter [C74h]: sums -> clip table -> DMA
  ring bytes), 0FB0 sb_mix_stereo (the mixer [C72h] with 1124h/1200h and
  the four inner loops as one Rust loop: one channel (pan 81h/7Fh), both
  channels (voice flag 8), inverted right (flag 4), panned (two volume
  rows); a sample byte b at volume row r adds word [26Eh]:2*(r*256+b)):
  verified, 0 mismatches (3000 mixer calls in LAMEPLAY). The one-channel
  variant never ran (no effect is panned hard left/right): UNTESTED.
- 0C7C sb_poll (fn 04: free DMA space [49Bh] -> mix pieces ending at the
  sequencer ticks (far [2BEh] = MLPR 07DAh every 49Eh samples) -> convert
  into the ring at C78h, two pieces when it wraps), 2236 sb_dma_free (DMA
  count read until stable, mod 800h), 2279 sb_clear_buffers, 02CB
  sb_dispatch / 02E4 sb_dispatch_2c (the far entries), 26BC sb_irq (the
  card interrupt; [22EFh] is a bare ret on the SB16): all verified, 0
  mismatches. After init no SB driver instruction runs as x86 (coverage:
  only init / detection code, 04C6..058A, 217B.., 22F5.., 2E5E..).
- JAZZ_COVLIN=base,base with JAZZ_COVERAGE: 64K coverage lines ("linNNNN")
  for code loaded at run time; JAZZ_MASI_LOG prints the drivers' linear
  bases (MLPR 42C00h, SB 40500h in the headless runs).
- MLPR (src/final/port/mlpr.rs): 07DA mlpr_tick, the whole sequencer tick
  (0A52h: rows, effects, order commands 0830h, pattern lookup 09ACh, row
  table 09E9h) in Rust; the voice calls go to the SB driver through far
  [1BCh] (its 02E4h entry; the SB voice functions keep SI, DI and ES, so
  the row pointer stays in locals). A MOD/S3M-style player: period =
  table 660h * 21000h >> octave / C4 speed, frequency 0DCB000h / period;
  effects (row / tick): 01-05 volume slides, 0B-0E period slides (1C4h..
  0D60h), 0F tone portamento, 10/11 portamento + slide, 15/17/18 vibrato
  (+ slide), 1F tremolo (its ramp-direction test is an unsigned compare
  with 0, always "up", as in the original), 16/20 waveforms, 29/2D sample
  offset, 2A retrigger, 2B cut, 2C delay, 34 break, 35 loop, 36 row delay,
  3D speed, 3E tempo (card fn 06), 47 arpeggio, 48 C4 speed, 49 pan. Order
  commands 0..14 (0 end, 1/2 pattern, 3/4 jump, 5/13/14 channel flags, pan,
  volume, 7 speed, 8 tempo, 12 instrument map fill). Verified: 5008 ticks
  in the menu and LAMEPLAY 0 1, 0 mismatches.
- MLPR set-up hooks (mlpr.rs): 075E mlpr_dispatch, 0774 mlpr_init (fn
  00), 07AE mlpr_reset_channels (fn 04), 07F8 mlpr_instrument_table (fn
  01): verified, 0 mismatches. 09AC / 09E9 (fn 02 / 03) as hooks are
  UNTESTED (the game never calls them; their code runs inside mlpr_tick).
  A world sweep (bot replays of every world's level 0 + a bonus stage,
  every mlpr call verified): 18 level songs + bonus + menu, 36393 ticks,
  0 mismatches. The songs use few effects: 04 volume slide, 0C/0E period
  slides, 15 vibrato, 34 break, 3D speed; order commands 01, 07, 08, 0C,
  0D, 0E. Without --replay the game ignores LAMEPLAY's level and plays its
  demo (MACRO.1, a bonus stage).
- JAZZ_LOG_OPEN=1 prints every file the game opens.
- SB card set-up (sbinit.rs): 22F5 dsp_write, 2309 dsp_read (CF), 232A /
  2342 mixer write / read, 2358 dsp_reset (CF), 238E detect, 248F SB Pro
  mixer probe, 24B2 DSP version, 24CF output mode (22E9h: 0 SB, 1 SB Pro,
  2 SB16), 2506 / 250C speaker on / off (fn 02 / 03), 2512 mixer stereo,
  252F rate (SB16 command 41h; older: time constant 40h), 25C2 start
  (by mode: 1Ch / 48h+90h / C6h|B6h), 263C SB 1.x restart per interrupt,
  2668 start, 26A5 stop, 0533 interrupt rate / free-space function, 057D
  free space from the interrupt count, 217B / 21C3 / 221F DMA ports /
  program / stop, 229D buffer layout, 04C6 buffers + start, 052C halt,
  02F4 IRQ unmask + vector (INT 21h 35h / 25h), 0335 init (fn 00), 03F4
  shutdown (fn 01). The emulated card answers independently of time, so
  the busy-waits poll the same way. sb_init verified on sb16, sbpro and
  sb (0 mismatches).
  - Per-hook sweep (each hook alone with JAZZ_PORT_VERIFY_ONLY, 3 cards):
    all verify. Two fixes came out of it: sb_set_rate left EAX as the
    second quotient (AH visible after the DSP writes: 4Fh vs 0Dh), and
    the verifier now restores the DSP's I/O state (read queue, pending
    command / arguments, reset latch, mixer index: SoundBlaster::dsp_io)
    between the original and the Rust run. Without it sb_dsp_read
    reading the version's major byte in the original left the minor one
    for the Rust run (AL 02 vs 01). Only that state: restoring the whole
    card rewinds the DMA position behind the clock, and timer_isr then
    mismatched.
  - timer_isr is in DRIVER_TIMED: when it chains to the old INT 8 handler
    (about 1 call in 2000) the driver's mixing state depends on the DMA
    position at that instruction count (1 mismatch in 2092 before the
    DSP change too).
  - Shutdown: quitting from the menu (the quit_screen test below, with
    quit_program not verified: its original run halts the program)
    verifies sb_shutdown on all 3 cards, with sb_stop / sb_dma_stop /
    sb_halt running nested. UNTESTED: sb_speaker_on / off, sb_irq_restart
    (DSP <= 2.00 only), sb_dsp_91, sb_irq_free: no emulated card reaches
    them.
- Converter (jj1to2, side project): exact sine table (the game builds
  round(32767 sin(2 pi i / 1024)) at start-up), platform carrying
  (class 6: seg5:369D stand test, seg8:63BF motion, seg5:876F ride),
  behaviours 39 / 53 / 57, the water line (types 3..7, 0Bh).
  Then: water-level pickups (class 1Fh, object_collisions: touched while
  E182h < 7FFh the target 363Ch becomes the pickup's y = obj[28h]; on
  respawn E182h = 363Ch = E17Eh), script-drawn since JJ2 has no such event;
  behaviours 42 / 43 (sprite_ripple, seg5:0811) approximated by a
  translucent 32x16 block. Behaviour 8 needs Aim (seg9:0A48) and the
  enemy bullets (DDACh): not converted.

- JAZZ_DIRECT=1 (port/mod.rs direct_run, called at the start of
  enter_nested): while CS:IP is a hook entry, the hook is dispatched from
  Rust without executing its trap. It stops at the ret thunk, at a near
  return to a hook entry with matching SP, or at anything else (then the
  CPU continues). regress.sh with it on: ALL PASS, port stage 0 verify
  mismatches (2026-12-07). Speed: 60 s headless 9.41 s vs 9.57 s (about 4M
  direct calls). The trap was never the cost; the remaining emulated
  waits and the driver are. Rust call counts differ (11.1M vs 10.2M)
  because fewer trap instructions change instruction counts, so the
  timing-polled loops make a different number of passes; the masked
  logic hashes stay identical. Kept off by default; it is the dispatch
  path a CPU-free build (phase 2) needs.

- Phase 2, step 1: waits in Rust (JAZZ_RUST_WAIT; default on, =0 keeps
  the stubs; JAZZ_DIRECT likewise default on).
  - Machine::wait_advance(iter, limit): advances whole polls of `iter`
    instructions up to the next device event / input / limit (at least
    one), feeds input, services devices like run_until between slices,
    and returns an acknowledged vector when IF is set.
  - port::wait_until(m, iter, limit, done): loops on that; a returned
    vector is taken by take_interrupt (flags pushed, IF/TF cleared,
    call_far to pm_vec[vec]; the handler's IRET returns to the port's
    return thunk). With JAZZ_DIRECT the handler (timer_isr, kbd_isr,
    sb_irq) dispatches without CPU instructions.
  - Converted: wait_retrace_bit (limit = the VGA status change, 4
    instructions a poll; AL = a real final `in` of 3DAh, DX = 3DAh),
    key_flag (796h), tick (3E48h vs 167Ah), tick32 (3E42h|3E44h),
    menu_input (3E5Ch or seven key flags, 17 a poll). AX left as the stubs
    left it.
  - Not converted: key_or_button and the cheat idle loop, which call game
    code (seg7:37B6 joystick buttons) every pass.
  - Shadow verification keeps the stubs (rust_wait_now): its pure run has
    no interrupts and no device servicing, and a Rust wait servicing
    devices there made the port stage hang (794M calls, 5 mismatches,
    no logic frames).
  - Gates: regress ALL PASS and levels 111/0 with JAZZ_RUST_WAIT=1 (and
    separately with JAZZ_DIRECT=1). Display check, the menu quit test
    (joystick off, 965 frame hashes): RUST_WAIT alone and DIRECT alone give
    the same distinct-image sequence as the stub port; both together
    differ in 32 images around the credits star field (deterministic,
    same at 25 / 30 ns). The stub port itself differs from the original
    there (38 images; combined vs original 39): that stretch draws
    as fast as it can between ticks, so its images follow instruction
    timing (direct dispatch makes the ISRs cost no instructions). Logic
    frames are unaffected.
  - Waits count as nested code (as_nested: call_depth + 1 while waiting).
    The replay feeder feeds input only while call_depth > 0
    (main.rs integ.nested). A Rust wait inside a hook called from the
    top level therefore held due input back until the hook returned; with
    JAZZ_DIRECT the timer handler taken from the wait ran without
    run_nested, so nothing fed it either. Levels failed 58/111 that way
    (logic diverged around frame 620; each switch alone passed, as did
    the demos without bot input). Found by running the handlers of single
    vectors through the CPU: only vector 08 mattered.
- Phase 2, step 2: the last EXE code that ran.
  - seg9:379C crt_calibrate (crt.rs, NO_VERIFY): the video set-up through
    its ported callees, then both calibration loops as Rust waits (2 / 5
    instructions a pass), F47Ch from the pass count, the DPMI 0303h /
    0201h calls through soft_int. Demos: logic frames identical.
  - seg9:3A23 crt_delay: ported, UNTESTED (nothing in the game calls
    Delay).
  - seg7:2DC7 cut_page_wait (NO_VERIFY, the join target of cut_page_ops):
    the cut-scene page loop and its finish (to `ret 4`). Every pass
    repeats until an interrupt changes the keys / ticks it reads
    (TickChannels acts only on a new tick; its FilePos / Seek / 3B82h
    stores repeat the same values), so a pass that does not finish waits
    for the next interrupt (port::wait_interrupt, 40 instructions a pass).
    Demos: logic identical; intro + menu, 60 s: the same 708 distinct
    images, 30 of them shown one frame later. Rust calls in 240 s of
    demos: 14.3M -> 2.5M (the loop no longer spins through 08ECh).
- JAZZ_DIRECT in the levels sweep (first run 2026-12-07): all 30 bonus
  stages failed (logic from frame 114). Bisected with JAZZ_DIRECT_SKIP
  (names that keep the CPU path; JAZZ_DIRECT_LOG prints each routine's
  first direct dispatch): main_menu. Dispatched directly, the whole game
  ran inside it at call_depth 0, so the replay feeder (input only at
  call_depth > 0) fed nothing until frame boundaries of the top loop,
  which a game running inside main_menu never reaches. Direct dispatch
  now counts as nested (as_nested around dispatch), as run_nested does.
  Also at a probe hit inside direct_run the slice-boundary work runs
  (Machine::slice_boundary: feeder, devices, a pending interrupt), as the
  CPU path's next slice would before the routine's trap.
- Coverage 2026-12-07 with every change above (60 s menu + 25 s LAMEPLAY
  0 1, JAZZ_COVERAGE + JAZZ_COVLIN=40500,42c00): no original EXE or driver
  instruction executes. What the CPU still runs:
  - hook traps: seg1:0002 program_entry (the program's first
    instruction), and the timer (seg1:3E8E) and SB (26BCh) handlers when
    an interrupt arrives while the CPU is in an HLE thunk;
  - HLE thunks (DOS / BIOS / DPMI services, return thunks).
  Removed on the way:
  - seg7:223D's `enter 118h,0` (new hook cut_page_enter, join 2241h);
  - the SB driver's lone-`ret` table entries 02F3h / 2667h
    (call_near_drv only pushes / drops the return address);
  - the INT 21h hook's trap (soft_int now tries direct_run first).
  Phase 1 (0 original instructions) holds for these runs. Phase 2 left:
  start the program and take interrupts without the CPU (dispatch the
  entry and ISR hooks directly), and HLE services called from Rust
  instead of through thunks.
  - cut_page_enter is NO_VERIFY: it joins straight into another hook's
    entry (cut_page_ops, 2241h), where the shadow original does not stop
    ("original did not return"). It is the `enter` alone.
  - Gates with all of this (default JAZZ_DIRECT + JAZZ_RUST_WAIT): regress
    ALL PASS (0 mismatches), levels 111 pass / 0 fail.
- Phase 2, step 3: HLE service thunks without the CPU (direct_thunk,
  called by direct_run when CS:IP is not a hook entry): in the thunk
  selector, `F1 id` (an HLE service, id below ID_PORT) is dispatched and
  its tail carried out as the CPU would, one instruction of time each:
  iret / retf / retf n, and INT 8's `int 1Ch / F1 EOI / iret` (the INT 1Ch
  handler entered through cpu.interrupt, recursively). A blocking service
  (hle.idle) falls back to the CPU path, which re-runs its trap and skips
  time. Gates: regress ALL PASS, levels 111 / 0. Speed: 60 s of headless
  game in 1.8 s (was about 9 s).
- Phase 2, step 4: the compiled sprites without the CPU. What the CPU
  still executed (19.6M instructions in the 240 s demo run) was the code
  the game generates into heap blocks at run time (selectors such as
  0287h / 0207h; emitters in game.rs). direct_compiled (port/mod.rs),
  called by direct_run when CS:IP is neither a hook entry nor a thunk,
  decodes from CS:IP to the `retf`, accepting only the emitters'
  instructions (mov [si+d8/d16] imm8/imm16, rol al,1, adc si/di,0,
  mov si,di, out dx,al, add si/di/ax imm, add di,cx / di,ax / si,ax,
  inc si/di/ax, mov si,imm, movsb, retf), and then runs them on the same
  bus (VGA latches, sequencer writes at the instruction's icount) with the
  same flags and one instruction of virtual time each. Anything else (or
  DF set, 32-bit code) is left to the CPU. Result: 240 s demo run 1 x86
  instruction (was 19,568,688), logic hashes = golden, display frames
  identical to the previous build; 60 s headless run in 0.47 s. Gates:
  regress ALL PASS, levels 111 pass / 0 fail.
  The count includes F1 traps (cpu.rs counts every step), so the one
  instruction left is the CPU's single step into the program's entry
  trap; everything after it (main program, interrupts, HLE services,
  waits, generated code) is dispatched from Rust. Left for phase 2:
  dispatch that first entry without cpu.run, then the CPU is only a
  register file plus the oracle.
- Phase 2, step 5: the entry trap without the CPU. Machine::trap_at_ip
  (machine.rs): with the port attached, run_until takes an `F1 id` at CS:IP
  as the CPU would (EIP past it, one instruction of time, Exit::Hle)
  instead of stepping the CPU. 240 s demo run: 0 x86 instructions
  executed, virtual time unchanged (8000114092), logic = golden. Gates:
  regress ALL PASS, levels 111 / 0. In non-verifying runs the CPU is now
  only a register file; the original code runs only as the oracle.
- Phase 3: the game data without JAZZ.EXE. `jazz --extract JAZZ.EXE OUT`
  (src/final/extract.rs) writes OUT (jazz.dat, 239616 bytes) as a copy of
  the NE file with the original code removed: code-segment bytes become
  CCh except the ones the Rust game reads as data (tests/exe_keep.txt:
  offsets only, ~2.5 KB in all), the first 9 bytes of each hook (the
  frame parse at install) and the relocation chains' link words. 189849
  bytes of code are removed; data segments, headers and relocation records
  stay, so the NE loader reads it unchanged. `--data FILE` loads it in
  place of JAZZ.EXE; without --data, SAVE/jazz.dat is used when the game
  directory has no JAZZ.EXE. The oracle (JAZZ_PORT=none, verification)
  still needs the real EXE.
  - Guard: with the data file, every removed byte is marked (Hw::gone);
    reading or executing one stops the game with a message saying that
    part still needs JAZZ.EXE (writes clear the mark). No silent CCh.
  - exe_keep.txt = union of JAZZ_READMAP maps (Hw::rmap: one bit per byte
    read through the bus; written per EXE segment as ranges by the port's
    report) over the 240 s demo run and the 111 level / bonus / death runs
    (tools/levels.sh with READMAP_DIR=dir PORT_VERIFY=0), plus the Pascal
    strings the port's source names as `csN, 0xOFF` (tools/csrefs.py);
    merged by tools/readmap_merge.py. Paths no test reaches (rare menus,
    save/load screens, cut-scenes) may still read a removed byte: the
    guard names it, then it goes into exe_keep.txt.
  - levels.sh knobs: PORT_VERIFY, PORT_ARGS (e.g. "--data jazz.dat"),
    READMAP_DIR.
  - Checks: 240 s demo run from a game directory without JAZZ.EXE (jazz.dat
    in the save directory): logic = golden, 0 x86 instructions.
  - The exit path, ported (no test reached it before; bonus 20 / 29
    end with the program exiting): seg1:1c81 exit_proc (the game's
    ExitProc, only reachable through the pointer, so not in the function
    list), seg10:011c sys_exit_proc (the System unit's: close Input /
    Output, restore 21 vectors through DPMI from the table cs10:0242h),
    seg9:3bf8 crt_close (`xor ax,ax; retf 4`). Each verified (0
    mismatches) on the bonus-20 replay; sound_off and sound_driver_off,
    now reached, verified too and out of UNTESTED.
  - Gates: regress ALL PASS, levels 111 / 0, and levels from jazz.dat
    (PORT_VERIFY=0 PORT_ARGS="--data jazz.dat") 111 / 0.
- Release packages (tools/package.sh -> installers/ and
  ~/Dropbox/src/jazz4sdl/installers): jazz-DATE-win7-x64.zip (nightly
  Rust, tier-3 x86_64-win7-windows-gnu with -Z build-std, mingw-w64 GCC,
  SDL2 bundled + static), win10-x64.zip (stable x86_64-pc-windows-gnu),
  linux-x64.tar.gz (built here: glibc 2.43+). Stripped, ~3 MB each, with
  tools/README-RELEASE.txt; no game data. The exe imports only system
  DLLs; Windows 7 is the floor (SRW locks, SetThreadErrorMode,
  CreateWaitableTimerExW). XP x64 would need the rust9x toolchain. An
  AppImage and an old-glibc Linux build need zig / cargo-zigbuild /
  appimagetool (downloads not yet allowed). frontend_term's framebuffer
  writes now use seek + write (std::os::unix was the only Unix-only code).
  The packaged Linux binary: demo logic = golden.

## Windowed hang with every routine in Rust (2026-12-08)
- Symptom: black window, "not responding", SB16 only (GUS still ran some
  original code). Cause: the front end's pump ran only at slice starts in
  run_until; with 0 original instructions the whole program runs inside one
  slice (Rust waits advance time themselves), so the window was never
  serviced. Headless never showed it (no pump; waits stop at the deadline).
- Fix: Machine::pump_due() called from run_until, wait_advance (whose skip
  also stops at next_pump) and slice_boundary. JAZZ_TEST_PUMP=1 installs a
  counting pump in headless runs: demo 59998 calls / 240 s, logic = golden.
- Also: Windows has no DISPLAY (terminal setup fallback is Linux-only now);
  built-in CP437 font (src/shared/vga16.bin, tools/mkfont.py); game dir
  defaults to cwd / own folder; first windowed start opens setup;
  --debug-log FILE (src/baseline/dlog.rs), auto-on when the program's file
  name contains "-debug" (log next to it: jazzsdl-debug-log.txt).
- Test areas: ~/Dropbox/src/jazz4sdl test area (Windows),
  ~/reverse/jazzsdlLinuxTest (AppImage). Not default packaging behaviour.
- Frame presentation (after "semi-transparent halos" on the Diamondus sun
  when scrolling fast; DOSBox fine): as DOSBox Staging's dos-rate mode,
  vsync now defaults to off and the pump runs at each new VGA frame
  (Machine.pump_frame; wait_advance pumps after servicing devices), so a
  frame is shown at its emulated retrace (the pacing sleeps until then).
  Frames are skipped only when 40 ms behind (vsync on keeps the 8 ms rule).
  Demo with JAZZ_TEST_PUMP: 70817 pump calls, logic and frames unchanged.
- Note: all-Rust frame hashes differ from the original's (demo: 8894 of
  14810 pictures never in the original, from frame 742; menu frames differ
  in palette-cycle phase, Rust runs ~8 frames ahead) while logic frames
  are identical. Not yet explained for gameplay frames - to look into.
- Hitches on Windows: every DOS open listed the game folder (find_ci,
  ~400 entries, ~20 ms each in the Dropbox folder). hle.rs now caches the
  listing per directory (cleared after writes, deletes, renames).
- The halos' real cause: games set the start address, wait for the
  retrace, then write the pel panning (attr 13h). The emulator renders at
  retrace start, so frames used the previous panning (1-3 px jitter). A
  pel panning write in the blank after the render now re-renders the
  frame (vga.rs rerender; golden demos.fh re-blessed: 4663 of 14798
  frames changed, logic identical).
- Wide view showed side bars in play (shown only while paused, e.g. Esc):
  compose compared the tap's start with the current CRTC start, not the
  shown frame's (vga.shown_start); with frames now shown at their retrace
  the game has often already set the next page. Fixed, and the front end
  waits (at most 12 ms) for the game's level capture before showing a
  level frame; JAZZ_WIDE_LAG=1 measures it: always < 2 ms after the
  retrace (demo, 240 s).
- dlog: runs are appended ("===== new run =====", moved to *.old.txt past
  4 MB); no stall warnings before the game starts (setup screen).

## Smooth frame rate (setup Video: Frame Rate) (2026-12-08)
- src/baseline/smooth.rs, presentation only. Each level page flip (wide::Tap
  at the pel panning write: camera DS:C544/C548, sprite list DS:E66A count
  E21C) is a step: time, camera, list, stock frame, tile map copy (animated
  tiles), and the residual (pixels where wide::render_view of the step
  differs from the stock frame). Pictures are drawn one step behind:
  camera lerp between steps A and B, sprites of B shifted back towards
  their A position (wide::match_lists, greedy within 48 px), rendered with
  foreground occlusion as seg5:1499 (high byte t of the cell: solid if
  t = 7Dh or kind C550h[t*32] = 25h; masked if 7Ch or kind 26/28/2Dh;
  late sprites, mode >= FDh and image type 3 exempt).
- Residual: screen-fixed overlay (same pixel same colour two steps running:
  the sky's sun, "DEMO") remembered per pixel for 16 steps, cleared where
  the plain sky shows; drawn behind sprites and tiles (only over sky
  pixels, render_view_mask) unless once seen over a tile or sprite (text:
  in front). Other residual moves with the level (see-through effects).
- Menus, bonus stage, cut scenes: stock frames. Vsync forced on for
  "smooth" (3/4 of the monitor rate as the period floor); a rate in Hz
  paces with the timer. The game's logic is untouched (pump 1 ms).
- Test hooks: JAZZ_SMOOTH_SIM=HZ:DIR:FROM:TO (headless PNGs),
  JAZZ_SMOOTH_CHECK (+ _WORST/_EACH/_DX/_PREV/_AT), JAZZ_SMOOTH_LOG/_LIST.
  Demo windows: Diamondus 88-120 s (sun 89-96 s), Tubelectric ~200-240 s
  (with --key 3:01).
- Rare 0.3-1 s freezes on Windows (picture stops, the game catches up):
  the debug log's "slow:" lines put them all in the events phase - one
  pump spent 1016 ms in SDL's event poll, others 100-370 ms, also with
  the window unfocused and no keys or log writes. SDL now gets
  SDL_JOYSTICK_THREAD=1 and SDL_JOYSTICK_WGI=0 before init (Windows.Gaming
  .Input polling is a known stall source); Input Device "keyboard" skips
  the controller subsystem. dlog writes moved to a writer thread (beat()
  used to take the file's lock every pump), flushed on exit / panic; slow
  lines show time inside the poll itself, and slips are logged.
- Smaller stalls (80-140 ms "of emulation between pumps", ~19000 routines,
  game time +4 ms) are level loads (decompression, all files read).
- Esc menu: game.rs ingame_menu sets wide::Tap.hold while it runs, so the
  wide view keeps its side areas (Tap::fresh); smooth shows stock frames.
- Optional colour filters (src/shared/filter.rs, setup Video: Color
  Filter): palette-only; daltonize assists for protanopia / deuteranopia
  / tritanopia, grayscale, hard black & white.
- Preload (config `preload`, default on; setup Video: Preload Game Files;
  --no-preload): hle::preload reads the game folder (19.8 MB, 26 ms here)
  into memory on a background thread; DOS opens of game-folder files are
  served from it (read_file), so a level start reads no files. Off in
  headless runs unless JAZZ_PRELOAD=1; the demo's state hash is the same
  either way. JAZZ_PUMP_WALL=MS prints wall-clock pump gaps (headless):
  level loads hold the pump ~25 ms here (the game's own unpacking).
- Game key 4 in setup (2026-12-13, user report: no way to set it): the game's Change Keys menu sets seven keys, not game key 4 (scan code 3DDDh, read from CONFIG.000; Right Shift by default), which only the Projectile Combat dodge uses. Setup's Input Options now has "Keyboard Key 4" (config `game_key4`, a scan code; 0 = the game's own). The dodge (`gameplay.rs`) and the controller's "Game key 4" mapping (`frontend.rs` `game_keys`) use it.

## Own sound driver images (2026-12-25)

All MASI driver code is Rust: mlpr.rs (MDRV000D), masi.rs + sbinit.rs
(MDRV004D, now with the mono mixer 0D5Ch for the SB 2.01), gusdrv.rs
(MDRV003D, pseudo segment 0x42) and spkdrv.rs (MDRV002D, 0x43). The game
still loads a driver and binds it, so the Rust game hands it an image
built by src/shared/drivers.rs instead of the file (Hle.vfiles, checked
by DOS open 3Dh). The game folder's MDRV*.MUS files are not read.

- An image has the PMOD16 header, the card set-up as SETUP.EXE writes it
  (SB: 220h, IRQ 5, DMA 1, 20100 Hz, type 40h/42h; GUS:
  ULTRASND=240,1,1,11,7), the function tables (the offsets the hooks sit
  at), the constant tables and the non-zero initial variables. All else
  is zero. Table bytes that have a formula are computed: MLPR sine and
  finetune speeds, SB16 converter entries, GUS log volumes and rate
  divisors. Two lone `ret`s (SB 02F3h, 2667h; GUS 01F7h, 03CFh) are C3h.
- What to keep came from JAZZ_READMAP runs with the Rust drivers only
  (the map now has `drv NAME ranges` lines), minus the hook entry bytes.
  The one byte this missed at first was SB 25C0h/25C1h (SB16 DSP play
  command C6h/B6h, read by index next to the 25C2h hook): SB16 then
  mixed nothing. Found by bisecting real-file bytes into the image.
- Used when the whole port runs (JAZZ_PORT unset or "all") on a build
  the port fits. JAZZ_PORT=none (the oracle), a partial port, or
  JAZZ_REAL_DRIVERS=1 read the real files. write_sound_setup still makes
  the patched copy for the oracle when the game folder has the file;
  SOUNDCRD.INF comes from the image header (same first 18h bytes).
- Every version mixes at HH's 20100 Hz now, so GOG's 44.1 kHz driver
  setting (see the jj1 build notes) only applies to the oracle. GOG's
  MDRV003D (all-zero set-up, base 0) needs nothing either.
- Verify with own images: driver hooks are not verified (no original
  code); a shadow original that reaches masi_bind_driver is inconclusive
  (it would load an image without traps and run its zeros); a shadow that
  calls a driver routine runs the Rust one. Faults now name CS:EIP.
- Check: `JAZZ_DRIVER_DIR=/abs/game/dir cargo test -p jazz-shared drivers`
  compares each image with the real file: every non-zero byte outside the
  set-up block is equal (HH, HH95, GOG, jj95, shareware files).
- Results: 90 s demo per card (sb16, sb, sbpro, gus, none): the --wav
  output is byte-identical to the run with the real files, 0 x86
  instructions. Masked timing difference in verify with real files:
  GUS volume_ramp reads the live volume, so ramp_end can differ
  (free_all_sounds, bonus 20/29 on GUS).

## Shareware on the v1.3 engine (2026-12-25)

The shareware 1.0 (shareware, 1994-08-10) runs on the port, with the added
features, and looks like the shareware.

Data files. Levels, BLOCKS, SPRITES (all but MAINCHAR.000), sounds and
songs are byte-equal to v1.3's. MENU.000 differs in layout (12 RLE blocks
against 20) and is served rebuilt (src/shared/swdata.rs). MAINCHAR.000,
the .0SC scenes, ENDING.000 and CONFIG.000 differ in content only and are
read as they are. The shareware's driver MDRV004D mixes at 12100 Hz (v1.3:
20100); our own driver images are used, so this does not matter.

JAZZ.EXE. relayout.rs `rebuild` makes a v1.3-layout image from the table
src/baseline/layout/sw.txt (tools/swlayout.py HH.EXE SW.EXE HOOKS):
- every byte of tests/exe_keep.txt is taken from the shareware exe (whole
  strings or runs of at least 8 bytes) or from analysis/sw/standins.txt
  (our text, for strings the shareware lacks);
- DGROUP is matched run by run; the cheat codes are converted (shareware:
  10-byte records with a "DD" prefix; v1.3: 8-byte records);
- replaced routines get only their frame (`C8 lo hi 00`), the rest of each
  code segment is CCh; relocations are those of the kept bytes.
Per-frame DGROUP dumps of LAMEPLAY 0 0 (193 frames) are equal to v1.3's
exe on the same data outside the intended ranges (episode names, the
cheat table, the start-up text).

Shareware look (game.rs `shareware()`, from the build name): the episode
menu lists 6 entries (keys, wrap, list); choosing a missing episode plays
ORDER.0SC (cs2:13C9h, as at the episode end) and goes back to the main
menu; on leaving the menu the cursor goes back to episode 1 when it is on
a missing one (the attract demos load "SOUNDS." + episode).

Found on the way (all builds):
- tests/exe_keep.txt lacked strings the port reads on paths the READMAP
  runs never took: the episode menu's MENU.000 and LEVEL0./SPRITES. names
  (every episode showed as missing), the in-game menu labels, key names,
  cheat words, joystick and save menu text, and two KERNEL call targets
  of the exit procedure. A jazz.dat made with the old list had these
  blank. tools/csrefs.py now also follows plain `cs` selectors and
  kcall/lcall_target sites; tools/csscan.py finds offsets passed through
  variables and tables (its FALSE list holds the checked non-strings).
- seg7:32F5, the keyboard handler during a demo (a key ends it), was
  original code: now ported (isr.rs demo_kbd_isr, verified 8/8).
- JAZZ_RELAYOUT=0 installed the Rust hooks on the unmoved image:
  Build::ported() now covers both places.
- The Load/Save Game lists were always "EMPTY": the game searches
  ".\SAVE.?" and the DOS FindFirst (hle.rs find_ci) took "." as a
  directory name. find_ci now skips "." as `resolve` does. The
  shareware's sample saves (SAVE.0-2, same format) list and load.
