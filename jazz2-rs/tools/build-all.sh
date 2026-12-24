#!/bin/sh
# Builds the workspace for every supported target and runs the tests:
#   Linux x86-64 (current Rust), Windows x64 (current Rust, x86_64-pc-windows-gnu),
#   Windows XP x64 / x86 (rust9x: ~/tools/rust9x, `cargo +rust9x`, build-std, mingw-w64)
# Outputs go to ~/.cache/jazz4sdl/target-j2rs (current Rust) and target-j2rs-9x (rust9x).
set -e
cd "$(dirname "$0")/.."
T=$HOME/.cache/jazz4sdl/target-j2rs
# Linux: the logic and lockstep fully static; the game (SDL) through build-game.sh (dynamic glibc, see there)
CARGO_TARGET_DIR=$T cargo test --release --workspace --exclude jazz2
tools/build-game.sh --release
# Windows: SDL2's bundled build needs the cross C++ compiler too
env CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++ AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar \
	CARGO_TARGET_DIR=$T cargo build --release --target x86_64-pc-windows-gnu
for spec in "x86_64-rust9x-windows-gnu x86_64-w64-mingw32" "i686-rust9x-windows-gnu i686-w64-mingw32"; do
	set -- $spec
	u=$(echo "$1" | tr - _); U=$(echo "$u" | tr a-z A-Z)
	flags='-C target-feature=+crt-static --cfg getrandom_backend="windows_legacy"'
	extra=""
	if [ "$1" = i686-rust9x-windows-gnu ]; then
		flags="$flags -L $HOME/tools/rust9x/i686-gnu-extra"
		# sdl2-sys's bindings assert 64-bit layouts: the JJ1 port's patched copy (tools/package.sh makes it)
		extra="--config patch.crates-io.sdl2-sys.path=\"$HOME/.cache/jazz4sdl/sdl2-sys-32\""
	fi
	env CC_$u=$2-gcc CXX_$u=$2-g++ AR_$u=$2-ar CARGO_TARGET_${U}_LINKER=$2-gcc RUSTFLAGS="$flags" \
		CARGO_TARGET_DIR=$HOME/.cache/jazz4sdl/target-j2rs-9x \
		cargo +rust9x build --release -Z build-std=std,panic_abort --target "$1" $extra
done
echo "all targets built"
