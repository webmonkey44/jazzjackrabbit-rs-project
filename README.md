# Jazz Jackrabbit in Rust

Rust versions of Jazz Jackrabbit (1994) and Jazz Jackrabbit 2 (1998), the
tools around them, and the C++ code they were checked against.

No game data is included. You need your own copy of the games.

Version 0.5.1.


Contents
--------

  jj1/        Jazz Jackrabbit 1. Runs the original JAZZ.EXE (v1.3, and
              the other PC builds, see below) on an emulated 386 PC,
              with its routines replaced one by one by decompiled Rust.
              jj1/README.md.

  jazz2-rs/   Jazz Jackrabbit 2: a Rust port of Jazz² Resurrection
              Extended (the C++ in reference/). jazz2-rs/README.md.
              crates/jazz2       the game (SDL2), with the JJ1 level
                                 converter built in (--convert-jj1, or
                                 the converter window)
              crates/jj1to2      the JJ1 to JJ2 converter (WORK IN
                                 PROGRESS: the levels convert and run,
                                 but do not yet play exactly like Jazz 1)
              crates/jj1geom     tests the converted levels' geometry in
                                 JJ2 (tunnels, steps, slopes, shootable
                                 walls, one-way platforms) and trains the
                                 converter's small tunnel mouth model
              crates/jazz2-core  the engine: levels, actors, physics,
                                 the JJ2+ AngelScript engine
              crates/jj2net      the original JJ2 / JJ2+ network protocol
              crates/resnet      the Resurrection network protocol
              crates/resbridge   lets JJ2+ and Resurrection players share
                                 one game ("both" servers)
              crates/jjadmin     server supervisor with web and SSH console
              crates/playbot     a bot that learns to play levels and
                                 reports broken ones; model.txt is its
                                 trained model
              crates/lockstep    compares the Rust port with the C++ build
              crates/modplay     IT/S3M/MOD/XM music
              docs/              network, protocol and server notes

  reference/jazz2-resurrection-extended/
              The C++ base: Jazz² Resurrection by Dan R. (deathkiller),
              with this project's changes (Extended). Every change against
              upstream is listed in its DELIBERATELY INACCURATE BUGS.md.


Which Jazz 1 builds work
------------------------

The decompile is the code of one file:

    Jazz Jackrabbit version 1.3, full game with the Holiday Hare '94 levels
    JAZZ.EXE   239,616 bytes   dated 1995-09-28
    SHA-256    0e6a51b590d99d3063d850b83dc114eb0bacf0382fdc65bbe33c1d39ad56e0d4

These run too (jj1/README.md has the details):

    Holiday Hare 1995 (also GOG "HH95")   JAZZ.EXE      CRC-32 ac6ea9b5
    CD-ROM (GOG main game), and the       FILE0001.EXE  CRC-32 6c91a6ec
      Christmas Edition 1994 shareware
    shareware 1.0                         JAZZ.EXE      CRC-32 9ca953e4

The CD build's routines are moved into the v1.3 layout at load time; the
shareware build is rebuilt onto the v1.3 engine and keeps the shareware's
look and episode menu. Any other file is refused at start with a message
listing these.

Jazz 2 needs the game's data files; the game imports them on first start,
as Jazz² Resurrection does.


Added features
--------------

All are optional and off by default. Off plays the original game exactly.
Multiplayer servers only allow what their mode allows: no cheats or debug
switches online.

Jazz 1:
  - widescreen: stretched, or an expanded view that draws more of the level
    at the sides (optionally with enemies active there)
  - Jazz 2's special moves for Jazz, Spaz or Lori
  - fixes for bugs of the original (TNT-killed bosses, the Dreempipes 2
    drain softlock)
  - gameplay options: keep ammo, unlimited lives or ammo, energy
    regeneration, jump height, flying or underwater levels, shooting enemy
    bullets down
  - see-through walk-behind walls, colour filters, smooth frame rates
  - emulated Sound Blaster / Gravis Ultrasound / PC speaker; the sound
    drivers are ported to Rust, so no driver files have to be extracted;
    optional period sound flaws
  - window, fullscreen, terminal (ANSI art) and framebuffer output;
    software rendering with no GPU
  - Linux and Windows; runs on big-endian machines too (tested on s390x)

Jazz 2:
  - JJ2+ levels and scripts: an AngelScript engine written in Rust
  - online play on the original JJ2 protocol (join JJ2 and JJ2+ servers)
    and on Resurrection's; servers for both, and "both" servers where
    either client can join the same game
  - jjadmin: run and watch servers from a browser or over SSH
  - the Jazz 1 levels converted and playable, with Jazz 1 music (work in
    progress, see jazz2-rs/crates/jj1to2). The geometry is adapted to the
    JJ2 player: 56 pixels of headroom in every tunnel (also behind
    shootable walls), bevelled tunnel mouths, ramps on steps, shot walls
    that open fully, and one-way platforms and bridges you can jump up
    through; the enemies still walk Jazz 1's own masks
  - gameplay modes: underwater, fly everywhere, keep ammo, deflect bullets
  - the original (non-Reforged) movement, measured from the original game,
    for JJ2+ mode, and Resurrection's Reforged movement


How it was built
----------------

The slow way: nothing was rewritten from memory or guessed from how the
game looks. Every piece was checked against the original, step by step.

Jazz 1:
  1. A PC emulator in Rust: 386 CPU, DOS extender (DPMI), VGA, keyboard,
     timer, Sound Blaster and Gravis Ultrasound. The CPU was run in
     lockstep against QEMU's x86 core (unicorn) until every instruction
     matched.
  2. The original JAZZ.EXE runs on it unchanged. That run is the
     reference: golden hashes of every frame and of the game state.
  3. The game's routines were disassembled and rewritten in Rust one at a
     time (692 so far). Each one is run beside the original routine on the
     same input and must leave the same memory and registers. A bot plays
     every level with both and the results are compared.
  4. Only then came the extras, each behind an option that is off by
     default.

Jazz 2:
  1. Jazz² Resurrection (C++) is the reference. A headless test mode was
     added to it: fixed time step, fixed random seed, scripted input, and
     a trace of the game state every frame.
  2. The Rust port was written file by file from the C++. After each step
     both run the same levels with the same input and the traces must be
     identical, frame by frame. Separate dumps compare collisions,
     movement, scene order, events, tile destruction and animation data on
     every level.
  3. The physics probe (from upstream) compares the movement with the
     original JJ2; the Rust port matches the C++ frame by frame in both
     movement models, Reforged and non-Reforged.
  4. The JJ2+ AngelScript engine is new Rust code, checked by running the
     same scripts in the C++ (real AngelScript) and the Rust at once.
  5. The network code was checked against captures of the original game
     and of JJ2+, and against Resurrection's own client and server.

The playbot plays every level of the campaign and of the conversions to
find places that cannot be reached, softlocks and crashes.


Changes in 0.5.1
----------------

  - Jazz 1: the Holiday Hare 1995, CD (GOG) and shareware builds run;
    sound drivers ported, no extraction step.
  - Converter: 56 pixel headroom, tunnel mouth bevels picked by a small
    geometry model (crates/jj1geom makes it), step ramps, shot tiles
    without blocking strips, one-way cells decided by the room above
    them, bridges solid only from above (as JJ2's own), turtles walking
    the tree branches again, a softlock under a one-way plank fixed.
  - Jazz 2: window title shows the level and the player's position.


Building
--------

Each directory is a Cargo workspace (jj1/, jazz2-rs/). Rust
stable. SDL2 is built from source and linked statically, so building needs
cmake, a C compiler and the development packages of the backends SDL
should use (X11, Wayland, ALSA, PulseAudio...). See each README.

    cd jj1 && cargo build --release
    cd jazz2-rs && tools/build-game.sh --release      # the game, jazz2-rs
    cd jazz2-rs && cargo build --release -p jjadmin -p playbot -p jj1to2 -p jj1geom

The C++ reference builds with CMake as upstream does.


Licences
--------

jazz2-rs/ and reference/ are GPL-3.0 (from Jazz² Resurrection); modplay is
BSD-3-Clause. Jazz Jackrabbit and Jazz Jackrabbit 2 are trademarks of their
owners; this project is not affiliated with them.
