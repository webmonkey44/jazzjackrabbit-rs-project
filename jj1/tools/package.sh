#!/bin/bash
# Release packages into installers/ (and the Dropbox copy):
#   jazzsdl-win7-x64.zip   Windows 7 x64 and later (nightly Rust, tier-3 target
#                       x86_64-win7-windows-gnu with build-std; mingw-w64)
#   jazzsdl-win10-x64.zip  Windows 10 x64 and later (stable Rust)
#   jazzsdl-xp-x64.zip / jazzsdl-xp-x86.zip  Windows XP (64 / 32-bit) and
#                       later (ONLY=xp: the rust9x toolchain, see xp_build)
#   jazzsdl-linux-x64.tar.gz  Linux x86-64 (built here: needs this glibc or newer)
#   jazzsdl-x86_64.AppImage   Linux x86-64, glibc 2.17+ (zig)
# The game data is not included: the player points --game at their own
# Jazz Jackrabbit 1.3 folder (see README-RELEASE.txt).
set -e
cd "$(dirname "$0")/.."
OUT=installers; mkdir -p "$OUT"
B=$HOME/.cache/jazz4sdl/target-pkg
VER=$(date +%Y%m%d)
stage() {  # stage DIR BINARY NAME : the binary (released as NAME) + readme
  rm -rf "$1"; mkdir -p "$1"
  cp "$2" "$1/$3"
  case "$3" in *.exe) ;; *) strip "$1/$3";; esac  # .exe: stripped by the linker
  cp tools/README-RELEASE.txt "$1/README.txt"
}
mingw_env() {  # cross C/C++ for the cc / cmake crates (SDL2 bundled)
  local t=$1 u=${1//-/_}
  export CC_$u=x86_64-w64-mingw32-gcc CXX_$u=x86_64-w64-mingw32-g++ AR_$u=x86_64-w64-mingw32-ar
  export CARGO_TARGET_$(echo "$u" | tr a-z A-Z)_LINKER=x86_64-w64-mingw32-gcc
}

if [ -z "$ONLY" ] || [ "$ONLY" = win7 ]; then
  mingw_env x86_64-win7-windows-gnu
  CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_TARGET_DIR=$B cargo +nightly build --release -p jazz -Z build-std=std,panic_abort --target x86_64-win7-windows-gnu
  S=$B/stage/jazzsdl-win7-x64; stage "$S" "$B/x86_64-win7-windows-gnu/release/jazz.exe" jazzsdl.exe
  (cd "$B/stage" && rm -f jazzsdl-win7-x64.zip && zip -qr jazzsdl-win7-x64.zip jazzsdl-win7-x64)
  cp "$B/stage/jazzsdl-win7-x64.zip" "$OUT/jazzsdl-$VER-win7-x64.zip"
fi
# Windows XP builds with rust9x (https://github.com/rust9x/rust), linked
# as the rustup toolchain `rust9x` from ~/tools/rust9x, with its library
# source at lib/rustlib/src/rust/library for build-std. Its GNU targets
# use mingw-w64 as the other Windows builds do. XP adjustments:
# getrandom's RtlGenRandom backend (ProcessPrng is Windows 10+),
# libloading left out (lockstep only; SetThreadErrorMode is Windows 7+).
# 32-bit only: sdl2-sys ships 64-bit bindings, so a copy with its layout
# assertions limited to 64-bit is patched in (the types themselves are
# width-neutral), and ~/tools/rust9x/i686-gnu-extra holds rsbegin.o /
# rsend.o (built from library/rtstartup) and an empty libunicows.a (the
# 9x Unicode layer, which NT does not need).
xp_build() {  # xp_build TARGET MINGW_PREFIX STAGE_NAME
  local t=$1 u=${1//-/_} U; U=$(echo "${1//-/_}" | tr a-z A-Z)
  export CC_$u=$2-gcc CXX_$u=$2-g++ AR_$u=$2-ar CARGO_TARGET_${U}_LINKER=$2-gcc
  local flags='--cfg getrandom_backend="windows_legacy"' extra=()
  if [ "$t" = i686-rust9x-windows-gnu ]; then
    local P=$HOME/.cache/jazz4sdl/sdl2-sys-32
    if [ ! -f "$P/.gated" ]; then
      rm -rf "$P"; cp -r "$(ls -d "$HOME"/.cargo/registry/src/*/sdl2-sys-0.39.0 | head -1)" "$P"
      sed -i 's/^const _: () = {/#[cfg(target_pointer_width = "64")]\nconst _: () = {/' "$P/sdl_bindings.rs"
      touch "$P/.gated"
    fi
    extra=(--config "patch.crates-io.sdl2-sys.path=\"$P\"")
    flags="$flags -L $HOME/tools/rust9x/i686-gnu-extra"
  fi
  cp Cargo.lock "$B/Cargo.lock.keep"  # the patch rewrites the lock: put it back
  RUSTFLAGS="$flags" CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_TARGET_DIR=$HOME/.cache/jazz4sdl/target-9x \
    cargo +rust9x build --release -p jazz -Z build-std=std,panic_abort --target "$t" "${extra[@]}" || { cp "$B/Cargo.lock.keep" Cargo.lock; return 1; }
  cp "$B/Cargo.lock.keep" Cargo.lock
  stage "$B/stage/$3" "$HOME/.cache/jazz4sdl/target-9x/$t/release/jazz.exe" jazzsdl.exe
  (cd "$B/stage" && rm -f "$3.zip" && zip -qr "$3.zip" "$3")
  cp "$B/stage/$3.zip" "$OUT/${3/jazzsdl-/jazzsdl-$VER-}.zip"
}
if [ "$ONLY" = xp ]; then
  xp_build x86_64-rust9x-windows-gnu x86_64-w64-mingw32 jazzsdl-xp-x64
  xp_build i686-rust9x-windows-gnu i686-w64-mingw32 jazzsdl-xp-x86
fi
if [ -z "$ONLY" ] || [ "$ONLY" = win10 ]; then
  mingw_env x86_64-pc-windows-gnu
  CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_TARGET_DIR=$B cargo build --release -p jazz --target x86_64-pc-windows-gnu
  S=$B/stage/jazzsdl-win10-x64; stage "$S" "$B/x86_64-pc-windows-gnu/release/jazz.exe" jazzsdl.exe
  (cd "$B/stage" && rm -f jazzsdl-win10-x64.zip && zip -qr jazzsdl-win10-x64.zip jazzsdl-win10-x64)
  cp "$B/stage/jazzsdl-win10-x64.zip" "$OUT/jazzsdl-$VER-win10-x64.zip"
fi
if [ -z "$ONLY" ] || [ "$ONLY" = appimage ]; then
  # Linux for glibc 2.17+ (zig, cargo-zigbuild) as an AppImage. SDL2 is
  # built in; its X11 / ALSA / ... backends are compiled against headers
  # and libraries from a find root holding only those (never the host's
  # glibc): ~/.cache/jazz4sdl/zig-root (tools/zigroot.sh)
  tools/zigroot.sh
  TC=$(ls -d "$HOME"/.cache/cargo-zigbuild/*/wrappers/*/cmake/x86_64-unknown-linux-gnu-toolchain.cmake 2>/dev/null | head -1)
  ZT=$HOME/.cache/jazz4sdl/zig-toolchain.cmake
  if [ -n "$TC" ]; then printf 'include(%s)\nset(CMAKE_FIND_ROOT_PATH %s)\nset(CMAKE_LIBRARY_ARCHITECTURE x86_64-linux-gnu)\n' "$TC" "$HOME/.cache/jazz4sdl/zig-root" > "$ZT"; fi
  ZB=$HOME/.cache/jazz4sdl/target-zig
  env "CMAKE_TOOLCHAIN_FILE_x86_64-unknown-linux-gnu=$ZT" CFLAGS="-isystem $HOME/.cache/jazz4sdl/zig-inc" CARGO_TARGET_DIR=$ZB cargo zigbuild --release -p jazz --target x86_64-unknown-linux-gnu.2.17
  A=$B/stage/Jazz.AppDir; rm -rf "$A"; mkdir -p "$A/usr/bin"
  cp "$ZB/x86_64-unknown-linux-gnu/release/jazz" "$A/usr/bin/jazzsdl"; strip "$A/usr/bin/jazzsdl"
  cp tools/appimage/AppRun tools/appimage/jazz.desktop tools/appimage/jazz.png "$A/"; chmod +x "$A/AppRun"
  ARCH=x86_64 appimagetool --no-appstream "$A" "$OUT/jazzsdl-$VER-x86_64.AppImage"
fi
if [ -z "$ONLY" ] || [ "$ONLY" = linux ]; then
  CARGO_TARGET_DIR=$B cargo build --release -p jazz
  S=$B/stage/jazzsdl-linux-x64; stage "$S" "$B/release/jazz" jazzsdl
  (cd "$B/stage" && tar czf jazzsdl-linux-x64.tar.gz jazzsdl-linux-x64)
  cp "$B/stage/jazzsdl-linux-x64.tar.gz" "$OUT/jazzsdl-$VER-linux-x64.tar.gz"
fi
# -debug variants: the same binaries named *-debug*, which write
# jazzsdl-debug-log.txt next to themselves (see dlog.rs) - for testing
dbg() {  # dbg STAGE_DIR_NAME BINARY_NAME DEBUG_NAME ARCHIVE_CMD...
  local s=$B/stage/$1 d=$B/stage/$1-debug
  [ -d "$s" ] || return 0
  rm -rf "$d"; cp -r "$s" "$d"; mv "$d/$2" "$d/$3"
}
if [ -z "$ONLY" ] || [ "$ONLY" = win7 ]; then
  dbg jazzsdl-win7-x64 jazzsdl.exe jazzsdl-debug.exe
  (cd "$B/stage" && rm -f jazzsdl-win7-x64-debug.zip && zip -qr jazzsdl-win7-x64-debug.zip jazzsdl-win7-x64-debug)
  cp "$B/stage/jazzsdl-win7-x64-debug.zip" "$OUT/jazzsdl-$VER-win7-x64-debug.zip"
fi
if [ -z "$ONLY" ] || [ "$ONLY" = win10 ]; then
  dbg jazzsdl-win10-x64 jazzsdl.exe jazzsdl-debug.exe
  (cd "$B/stage" && rm -f jazzsdl-win10-x64-debug.zip && zip -qr jazzsdl-win10-x64-debug.zip jazzsdl-win10-x64-debug)
  cp "$B/stage/jazzsdl-win10-x64-debug.zip" "$OUT/jazzsdl-$VER-win10-x64-debug.zip"
fi
if [ "$ONLY" = xp ]; then
  for a in x64 x86; do
    dbg jazzsdl-xp-$a jazzsdl.exe jazzsdl-debug.exe
    (cd "$B/stage" && rm -f jazzsdl-xp-$a-debug.zip && zip -qr jazzsdl-xp-$a-debug.zip jazzsdl-xp-$a-debug)
    cp "$B/stage/jazzsdl-xp-$a-debug.zip" "$OUT/jazzsdl-$VER-xp-$a-debug.zip"
  done
fi
if [ -z "$ONLY" ] || [ "$ONLY" = linux ]; then
  dbg jazzsdl-linux-x64 jazzsdl jazzsdl-debug
  (cd "$B/stage" && tar czf jazzsdl-linux-x64-debug.tar.gz jazzsdl-linux-x64-debug)
  cp "$B/stage/jazzsdl-linux-x64-debug.tar.gz" "$OUT/jazzsdl-$VER-linux-x64-debug.tar.gz"
fi
if [ -z "$ONLY" ] || [ "$ONLY" = appimage ]; then
  cp "$OUT/jazzsdl-$VER-x86_64.AppImage" "$OUT/jazzsdl-$VER-x86_64-debug.AppImage"
fi
D=$HOME/Dropbox/src/jazz4sdl/installers; mkdir -p "$D"; cp "$OUT"/* "$D/"
ls -la "$OUT"
