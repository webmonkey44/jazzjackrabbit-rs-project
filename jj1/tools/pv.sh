#!/bin/sh
# Quick port verification: shadow-verify every Rust routine in the attract
# demos and in two real levels (bot input). Prints mismatches + coverage of
# the named routines.   tools/pv.sh [name-regex]
cd "$(dirname "$0")/.."
PAT=${1:-^$}
JT=${JAZZ_TMPDIR:-$HOME/.cache/jazz4sdl/tmp}; mkdir -p "$JT"   # on disk: /tmp is RAM here
T=$(mktemp -d -p "$JT"); trap 'rm -rf "$T"' EXIT
cp ./target/release/jazz "$T/jazz"; mkdir -p "$T/save"; cp save/SOUNDCRD.INF "$T/save/"
run() { JAZZ_PORT_VERIFY=300 JAZZ_PORT_REPORT=1 timeout 900 "$T/jazz" --save "$T/save" --card sb16 "$@" 2>&1; }
run --headless --seconds 240 --key 3:01 > "$T/demo" &
python3 tools/mkbot.py 25 1 > "$T/b1"; run --args "LAMEPLAY 0 1" --replay "$T/b1" > "$T/l1" &
python3 tools/mkbot.py 25 31 > "$T/b2"; run --args "/LAMEPLAY 3 1" --replay "$T/b2" > "$T/l2" &
wait
for f in demo l1 l2; do
  echo "== $f: $(grep -o 'verified [0-9]*; mismatches [0-9]*' $T/$f)"
  grep MISMATCH $T/$f | sort | uniq -c | head -5
  grep -E "$PAT" $T/$f | grep -v "^\[port\]"
done
