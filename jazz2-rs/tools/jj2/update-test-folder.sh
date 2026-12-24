#!/bin/sh
# Brings a test operation folder (default jj2/test/appimage) up to date with the newest build, keeping
# everything else in it (the JJ2 data, settings, saves):
#   - the newest installers/jazz2-extended-*-x86_64.AppImage replaces its jazz2-extended.AppImage
#   - Source/jj1* (the converted JJ1 levels) are replaced by the current conversions
#   - the jj1 files the game made from them in Cache/ are removed; the next start imports them again
#
#   jj2/tools/update-test-folder.sh [FOLDER]
set -e
J2=$(cd "$(dirname "$0")/.." && pwd)
TEST=${1:-$J2/test/appimage}
CONV=$HOME/.cache/jazz4sdl/jj1to2
IMG=$(ls -t "$J2"/installers/jazz2-extended-*-x86_64.AppImage | head -1)
[ -d "$TEST/Source" ] || { echo "$TEST: no Source/ there"; exit 1; }
cp "$IMG" "$TEST/jazz2-extended.AppImage"
chmod +x "$TEST/jazz2-extended.AppImage"
rm -f "$TEST"/Source/jj1*
cp "$CONV"/hh/* "$CONV"/hh94/* "$TEST/Source/"
rm -f "$TEST"/Cache/Episodes/jj1*.j2e "$TEST"/Cache/Episodes/unknown/jj1* "$TEST"/Cache/Tilesets/jj1*
echo "$TEST: $(basename "$IMG"), $(ls "$TEST"/Source/jj1*.j2l | wc -l) JJ1 levels; the next start imports them"
