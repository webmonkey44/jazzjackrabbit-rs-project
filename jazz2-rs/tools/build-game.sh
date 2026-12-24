#!/bin/sh
# Builds the windowed game (crates/jazz2, binary jazz2-rs) for this Linux machine.
#
# SDL2 is built from its bundled source and linked statically. glibc stays dynamic here: SDL loads X11, ALSA,
# PulseAudio... at run time (dlopen), which a static glibc cannot do, and with +crt-static CMake's feature
# checks link with -static and fail (no static libX11), leaving SDL's X11 backend broken. The headers SDL's
# backends need come from ~/.cache/jazz4sdl/zig-inc (the JJ1 port's tools/zigroot.sh), as the host has few
# of them.
#   tools/build-game.sh [--release]
set -e
cd "$(dirname "$0")/.."
# Elsewhere: install cmake, a C compiler and the X11/Wayland/ALSA/PulseAudio development packages.
Z=$HOME/.cache/jazz4sdl/zig-inc
[ -d "$Z" ] && export CFLAGS="-isystem $Z"
[ -d "$HOME/.cache/jazz4sdl" ] && export CARGO_TARGET_DIR=$HOME/.cache/jazz4sdl/rs-game
RUSTFLAGS="-C target-feature=-crt-static" cargo build -p jazz2 "$@"
