#!/bin/sh
# Packages JJ2 Resurrection Extended for Linux x86-64 and makes the test operation folder.
#
#   jj2/tools/package-extended.sh
#
# Needs: the build-appimage/ build of jazz2-resurrection-extended (see jj2/NOTES.md), appimagetool
# (~/.local/bin), the converted JJ1 levels in ~/.cache/jazz4sdl/jj1to2/{hh,hh94} and the JJ2 data in
# jazz2-re/"Jazz Jackrabbit 2".
#
# Writes:
#   jj2/installers/jazz2-extended-DATE-x86_64.AppImage
#   jj2/installers/jj1-levels-DATE.zip         the converted levels alone (any JJ2+, Resurrection or Extended)
#   jj2/test/appimage/                         the test operation folder: the AppImage, Source/ (JJ2 data +
#                                              the JJ1 levels), start scripts and README-TEST.txt
# The AppImage is built against this machine's glibc, so it runs on distributions as new as this one.
set -e
J2=$(cd "$(dirname "$0")/.." && pwd)
EXT=$J2/jazz2-resurrection-extended
BIN=$EXT/build-appimage/jazz2
LIBS=$J2/jazz2-re/resurrection/build/_deps/ncine_libraries-src/Linux/x86_64
DATA="$J2/jazz2-re/Jazz Jackrabbit 2"
CONV=$HOME/.cache/jazz4sdl/jj1to2
VER=$(date +%Y%m%d)
OUT=$J2/installers
TEST=$J2/test/appimage
APPDIR=$HOME/.cache/jazz4sdl/extended-appdir

[ -x "$BIN" ] || { echo "no $BIN: build build-appimage first"; exit 1; }
mkdir -p "$OUT"

# --- AppDir ---
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/lib"
cp "$BIN" "$APPDIR/usr/bin/jazz2"
strip "$APPDIR/usr/bin/jazz2"
cp -r "$EXT/Content" "$APPDIR/Content"
# the nCine libraries the binary takes from the bundled set (libmpg123 stays out: the system libopenmpt
# needs the system one)
for lib in $(LD_LIBRARY_PATH=$LIBS ldd "$BIN" | awk -v d="$LIBS/" 'index($3, d) == 1 {print $3}'); do
	case "$(basename "$lib")" in libmpg123*) continue ;; esac
	cp -L "$lib" "$APPDIR/usr/lib/"
done
cp "$EXT/Sources/Icons/256px.png" "$APPDIR/jazz2-extended.png"
cat > "$APPDIR/jazz2-extended.desktop" <<'E'
[Desktop Entry]
Version=1.0
Name=Jazz² Resurrection Extended
Comment=Jazz Jackrabbit 2 with the JJ1 levels, enemies and bosses
Exec=jazz2
Icon=jazz2-extended
Terminal=false
Type=Application
Categories=Game;
E
cat > "$APPDIR/AppRun" <<'E'
#!/bin/sh
# Jazz² Resurrection Extended. Source/ and Cache/ are next to the .AppImage when a Source/ with the
# JJ2 data (Anims.j2a) is there, else in ~/.local/share/jazz2-extended. Content/ is inside.
HERE="$(dirname "$(readlink -f "$0")")"
cd "$HERE"
LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" exec "$HERE/usr/bin/jazz2" "$@"
E
chmod +x "$APPDIR/AppRun"
IMG=$OUT/jazz2-extended-$VER-x86_64.AppImage
ARCH=x86_64 appimagetool --no-appstream "$APPDIR" "$IMG" > "$APPDIR.log" 2>&1 || { cat "$APPDIR.log"; exit 1; }
echo "$IMG"

# --- the converted levels alone ---
ZIP=$OUT/jj1-levels-$VER.zip
rm -f "$ZIP"
(cd "$CONV" && zip -qr "$ZIP" hh hh94)
echo "$ZIP"

# --- test operation folder ---
# (the user tests in it: never replace one that exists; FORCE_TEST=1 to rebuild it anyway)
if [ -e "$TEST" ] && [ "$FORCE_TEST" != 1 ]; then
	echo "$TEST exists: left as it is (FORCE_TEST=1 replaces it)"
	exit 0
fi
rm -rf "$TEST"
mkdir -p "$TEST/Source"
cp "$IMG" "$TEST/jazz2-extended.AppImage"
cp -r "$DATA"/. "$TEST/Source/"
cp "$CONV"/hh/* "$CONV"/hh94/* "$TEST/Source/"
cat > "$TEST/play.sh" <<'E'
#!/bin/sh
# Starts the game. The first start imports Source/ into Cache/ (a minute or so).
cd "$(dirname "$0")"
exec ./jazz2-extended.AppImage "$@"
E
cat > "$TEST/play-jj1-level.sh" <<'E'
#!/bin/sh
# Starts a converted JJ1 level directly:  ./play-jj1-level.sh jj1w11l0   (see README-TEST.txt for names)
cd "$(dirname "$0")"
exec ./jazz2-extended.AppImage /level "unknown/${1:-jj1w00l0}"
E
chmod +x "$TEST"/*.sh "$TEST/jazz2-extended.AppImage"
cat > "$TEST/README-TEST.txt" <<E
Jazz² Resurrection Extended - test folder ($VER)

  ./play.sh                       the game; the JJ1 episodes are in the episode list
  ./play-jj1-level.sh jj1w11l0    a JJ1 level directly
  ./jazz2-extended.AppImage /windowed /mute ...   any Resurrection option

Everything stays in this folder: Source/ (the JJ2 data and the converted JJ1 levels), Cache/ (made on
the first start). Settings and saves: ~/.config/jazz2-extended (not your normal Resurrection).

JJ1 levels (Holiday Hare): jj1wWWlN = JJ1 world WW, level N; jj1x... = Holiday Hare '94.
Episodes (each ends with a boss):
  jj1ep01  w00 w01 w02 -> boss w18      jj1ep06  w15 w16 w17 -> boss w23
  jj1ep02  w03 w04 w05 -> boss w19      jj1ep07  w30 w31 w32 -> boss w39
  jj1ep03  w06 w07 w08 -> boss w20      jj1ep08  w33 w34 w35 -> boss w40
  jj1ep04  w09 w10 w11 -> boss w21      jj1ep09  w36 w37 w38 -> boss w41
  jj1ep05  w12 w13 w14 -> boss w22      jj1ep10  w50 w51 w52 (Holiday Hare '94)
  jj1xep01 Holiday Hare '95: xw50 xw51
Boss levels to try directly: jj1w18l0 jj1w19l0 jj1w20l0 jj1w21l0 jj1w22l0 jj1w23l0 jj1w39l0 jj1w40l0 jj1w41l0

What Extended does with them: the JJ1 enemies and bosses run as in JJ1 (their own sprites, moves, hit
points; the boss bar shows the boss's energy). In stock Resurrection or stock JJ2+ the same levels play
with JJ2 stand-in enemies instead (jj1-levels zip in jj2/installers).

Known: the w22 boss cannot be hurt while it still carries its eggs (as in JJ1); the w40 machine is hit
only on its small weak spot (also as in JJ1). JJ1 screen shake is not converted.

Testing (no window):  JAZZ2_SEED=1 JAZZ2_FIXED_STEP=1 JAZZ2_FRAMES=1200 JAZZ2_TRACE=t.txt \\
  ./jazz2-extended.AppImage /headless /level unknown/jj1w11l0
E
echo "$TEST"
