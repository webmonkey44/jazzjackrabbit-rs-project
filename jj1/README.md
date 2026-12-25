# Jazz Jackrabbit (1994, v1.3 incl. Holiday Hare) — SDL / Rust edition

This build runs the original game logic exactly: the original code on a
verified 386 core, being replaced routine by routine with decompiled Rust.
It keeps the original 320x200 view, uses modern displays and controllers,
and needs only SDL (it can run with no GPU, and even with no window system).

## Which JAZZ.EXE

The decompile is the code of one file:

    Jazz Jackrabbit version 1.3, full game with the Holiday Hare '94 levels
    JAZZ.EXE   239,616 bytes   dated 1995-09-28
    SHA-256    0e6a51b590d99d3063d850b83dc114eb0bacf0382fdc65bbe33c1d39ad56e0d4

Put the program in your game folder, or point `--game DIR` at it. No game
data comes with this project; you need your own copy. These builds work
too:

    Build                               File           Bytes    CRC-32
    Holiday Hare 1995 (also GOG "HH95") JAZZ.EXE      239,616   ac6ea9b5
    CD-ROM (GOG main game) and          FILE0001.EXE  239,872   6c91a6ec
    Christmas Edition 1994, 1994-12-03  JAZZ.EXE
    shareware 1.0, 1994-08-10           JAZZ.EXE      227,328   9ca953e4

- Holiday Hare 1995 differs from v1.3 only in a timing loop the port leaves as
  original code.
- The CD build has the same routines at other offsets. At load time they
  are moved into the Holiday Hare layout (src/baseline/relayout.rs, table
  src/baseline/layout/cd.txt, made and checked by tools/relayout.py); the
  ten routines the CD build changed stay its own code. In the GOG release
  JAZZ.EXE is a small launcher; the program then loads FILE0001.EXE.
- The added features work the same on Holiday Hare 1995 and the CD build: with all of
  them on, levels give the same frames as on Holiday Hare.
- The shareware build runs on the v1.3 engine too, with the added
  features. Its levels, tiles, sprites and sounds are the full game's
  files; its JAZZ.EXE is rebuilt in the Holiday Hare layout at load time
  (table src/baseline/layout/sw.txt, made by tools/swlayout.py; the few
  strings it lacks are ours, analysis/sw/standins.txt) and its MENU.000 is
  served in v1.3's layout (src/shared/swdata.rs). It looks like the
  shareware: six episodes in the menu, and one it does not have shows the
  ordering screen (ORDER.0SC). `JAZZ_RELAYOUT=0` runs the original 1.0
  code instead.

The program checks the file at start and lists these when it is none of
them.

## Quick start

    cargo build --release
    ./target/release/jazz --setup      # configure (copy of the original SETUP look)
    ./target/release/jazz              # play
    ./target/release/jazz-baseline     # the original JAZZ.EXE, emulated, nothing replaced

SDL2 is built from source and linked statically by default (the `sdl2`
features `bundled` and `static-link` in src/baseline/Cargo.toml), so the binary needs
no SDL library at run time. Building needs cmake, a C compiler and the
development headers of the backends SDL should support (X11, Wayland,
ALSA, PulseAudio, ...); SDL loads those system libraries at run time.
To link the system SDL2 instead, change the dependency back to
`sdl2 = "0.39.0"`.

The game data is read from `jazz/hhp94` (change it with `--game DIR`) and
is never modified. Settings, saves, high scores and sound-card files go
to `save/` (`--save DIR`).

## Setup (`jazz --setup`, or `--setup-terminal`)

- **Select Sound Card**:
  - Sound Blaster / Pro / 16 / Clone, Gravis Ultrasound and PC Speaker
    are emulated as hardware. The 1994 MASI drivers that drive them are
    ported to Rust too, so the game's `MDRV*.MUS` files are not needed
    (only the emulator oracle, `JAZZ_PORT=none`, still loads them).
  - Pro Audio Spectrum currently falls back to SB16.
  - AdLib is not offered because Jazz has no AdLib driver (all its music is
    digital PSM).
- **Sound Options**:
  - Output rate and volume.
  - Optional period flaws: the card's output filter or a muffled clone,
    analogue hiss, 50/60 Hz mains hum, beige desktop or tiny monitor
    speakers, an 8-bit DAC, and aliased (nearest) resampling.
- **Video Options**:
  - Output: window, exclusive fullscreen, desktop (borderless) fullscreen,
    **terminal** (ANSI art), or **framebuffer** (no X/Wayland: SDL
    KMS/DRM, or raw `/dev/fb0` from a text console).
  - Renderer: software (no GPU), OpenGL, GLES2, Vulkan, Direct3D or Metal.
  - Window scale 1–8x or fit; nearest, linear or integer scaling; 4:3 CRT
    (the default, correct look) or square pixels; vsync; scanlines;
    terminal colour depth.
  - Optional widescreen: the aspect can be stretched to 16:9, 16:10 or
    21:9, and the viewport zoom (fill the window by cropping, or 1.25x /
    1.5x / 2x around the centre) removes the black bars. These only change
    how the picture is shown. The game still draws its original 320x200
    view, and the defaults (4:3, zoom off) give exactly the original
    picture.
  - Optional expanded widescreen view ("Widescreen View"): instead of
    stretching, a separate renderer draws more of the level, scenery and
    sprites, to the left and right of the untouched original picture
    (16:10, 16:9, 21:9). "Expanded + active area" also makes the game
    spawn and keep enemies in those extra columns, so they move there
    instead of popping in late (this changes gameplay slightly; the plain
    expanded view does not change the game at all).
  - Optional see-through walls (exploration aid): the walls and
    foreground you can walk behind, often fake walls hiding secrets, are
    drawn half see-through (a 50% stipple) over sprites, either only over
    Jazz ("when behind") or over every sprite ("always", so hidden items
    and enemies show). Off draws them solid as the original.
- **Input Options**:
  - Automatic (any controller, hot-plug), keyboard only, or one specific
    controller.
  - Buttons press the keys set in the game's own Change Keys menu; or the
    pad can act as an emulated PC joystick.
  - Deadzone, and the per-button mapping.
- **Special Moves** (Input Options, optional, for fun): the Jazz
  Jackrabbit 2 moves with Jazz 2's measured speeds. Jazz: helicopter ears
  (Jump while falling) and the uppercut (Down + Jump). Spaz: double jump
  and the sidekick (Down + Jump). Lori: helicopter ears and her kick.
  Uppercut and kicks destroy enemies they touch. Off (the default) plays
  the original game exactly.
- **Gameplay** (all optional, all off by default; off is the original
  game exactly): fix original bugs (TNT-killed bosses, the Dreempipes 2
  drain softlock, the Orbitus spring pit), keep ammo when a life is lost, unlimited lives or ammo,
  energy regeneration, energy back from kills, jump height, flying
  (airboard everywhere) or underwater (swim everywhere) levels, shooting
  enemy bullets down with a dodge key, and the New Game start level.
  Fixed bugs are listed in `DELIBERATELY INACCURATE BUGS.md`.
- **Accessibility**: colour filters (protanopia, deuteranopia, tritanopia,
  grayscale, black and white), smooth frame rates, a typed cheat box.
- **Mods**: switch installed mods on and off (see `mods/README.md`).

## Command line (overrides setup)

    --scale N  --integer  --linear  --square-pixels  --fullscreen
    --aspect 4:3|square|16:9|16:10|21:9   --zoom off|fill|1.25|1.5|2
    --wide-view stretch|expanded|active
    --see-through off|behind|always       --special-moves off|jazz|spaz|lori
    --fix-bugs  --keep-ammo  --level-mode normal|flying|underwater  ...
    --renderer NAME  --software  --terminal  --framebuffer  --card NAME
    --record FILE    record your inputs (replay with --replay FILE)
    --help           everything else (headless test modes, dumps, ...)

## Terminal mode

`jazz --terminal` plays in the terminal (truecolor half-blocks, 256 or 16
colours, or plain ASCII). Terminals that support the kitty keyboard protocol
(kitty, foot, WezTerm, Ghostty, ...) give proper key releases. On others,
held keys are inferred from key repeat. Ctrl+C quits.

## Fidelity

- `tools/regress.sh` runs the determinism checks, CPU lockstep against
  QEMU's x86 (unicorn), and golden video and logic-frame hashes of the
  attract-mode demos.
- `tools/levels.sh` plays every level with a seeded input bot and compares
  the original code against the decompiled port.

See `NOTES.md` for how the game was reverse engineered and the technical
details, and `analysis/README.md` for the function map.

`JAZZ_ANY_EXE=1` skips the JAZZ.EXE check (for research on other builds;
the port's replaced routines will not match them).
