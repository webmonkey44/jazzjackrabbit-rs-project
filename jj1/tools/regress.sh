#!/bin/sh
# Regression / fidelity suite for the jazz runtime.
#   tools/regress.sh            run all checks
#   tools/regress.sh --bless    (re)generate golden frame hashes
set -u
cd "$(dirname "$0")/.."
BIN=./target/release/jazz
JT=${JAZZ_TMPDIR:-$HOME/.cache/jazz4sdl/tmp}; mkdir -p "$JT"   # on disk: /tmp is RAM here
T=$(mktemp -d -p "$JT")
trap 'rm -rf "$T"' EXIT
cp ./target/release/jazz "$T/jazz"; BIN="$T/jazz"   # private copy: rebuilding mid-run is safe
fail=0
ok()   { echo "  PASS $1"; }
bad()  { echo "  FAIL $1"; fail=1; }
hash() { JAZZ_PORT=none "$BIN" --headless --save "$T/save$$" --card sb16 "$@" 2>&1 | sed -n 's/^state hash: //p'; }
mkdir -p "$T/save$$"; cp save/SOUNDCRD.INF "$T/save$$/" 2>/dev/null

echo "[1] host step-size independence (8s, key at 3s)"
h1=$(hash --seconds 8 --key 3:1c --step-us 14286)
h2=$(hash --seconds 8 --key 3:1c --step-us 997)
h3=$(hash --seconds 8 --key 3:1c --step-us 123457)
[ -n "$h1" ] && [ "$h1" = "$h2" ] && [ "$h2" = "$h3" ] && ok "$h1" || bad "$h1 $h2 $h3"

echo "[2] exact idle/poll skipping (skip == no-skip, 20s into gameplay)"
K="--key 3:01 --key 5:48 --key 5.4:48 --key 5.8:48 --key 6.2:48 --key 6.6:48 --key 7.5:1c --key 9.5:1c --key 11.5:1c"
a=$(hash --seconds 20 $K)
b=$(JAZZ_NOSKIP=1 hash --seconds 20 $K)
[ -n "$a" ] && [ "$a" = "$b" ] && ok "$a" || bad "$a vs $b"

echo "[3] CPU lockstep vs unicorn (QEMU x86) in intro, menu, 3 demos"
out=$(JAZZ_PORT=none "$BIN" --headless --save "$T/save$$" --card sb16 --seconds 181 --key 3:01 --lockstep 1:500000 --lockstep 14:500000 --lockstep 30:1000000 --lockstep 100:1000000 --lockstep 175:1000000 2>&1 | grep '^\[lockstep')
echo "$out" | sed 's/^/      /'
if echo "$out" | grep -q 'error'; then echo "  SKIP (unicorn not available)";
elif [ "$(echo "$out" | grep -c 'mismatching opcodes: 0')" = 5 ]; then ok "0 mismatches"; else bad "mismatches"; fi

echo "[4] golden frame hashes: intro + menu + 3 attract-mode demos (240s)"
JAZZ_PORT=none "$BIN" --headless --save "$T/save$$" --card sb16 --seconds 240 --key 3:01 --frame-hashes "$T/fh.txt" >/dev/null 2>&1
if [ "${1:-}" = "--bless" ]; then cp "$T/fh.txt" tests/golden/demos.fh; ok "blessed $(wc -l < tests/golden/demos.fh) frames";
elif cmp -s "$T/fh.txt" tests/golden/demos.fh; then ok "$(wc -l < "$T/fh.txt") frames identical";
else bad "first diff: $(diff "$T/fh.txt" tests/golden/demos.fh | head -2 | tr '\n' ' ')"; fi

echo "[5] golden logic-frame hashes (DGROUP per game frame, timing bytes masked), 3 demos — original code"
JAZZ_PORT=none "$BIN" --headless --save "$T/save$$" --card sb16 --seconds 240 --key 3:01 --logic-hashes "$T/lh.txt" >/dev/null 2>&1
if [ "${1:-}" = "--bless" ]; then cp "$T/lh.txt" tests/golden/demos.lh; ok "blessed $(wc -l < tests/golden/demos.lh) logic frames";
elif cmp -s "$T/lh.txt" tests/golden/demos.lh; then ok "$(wc -l < "$T/lh.txt") logic frames identical";
else bad "first diff: $(diff "$T/lh.txt" tests/golden/demos.lh | head -2 | tr '\n' ' ')"; fi

echo "[7] PORT: same logic frames with all decompiled Rust routines active (+ shadow verify)"
out=$(JAZZ_PORT=all JAZZ_PORT_VERIFY=50 "$BIN" --headless --save "$T/save$$" --card sb16 --seconds 240 --key 3:01 --logic-hashes "$T/lp.txt" 2>&1 | grep '^\[port\]' | head -2)
echo "$out" | sed 's/^/      /'
if cmp -s "$T/lp.txt" tests/golden/demos.lh && echo "$out" | grep -q 'mismatches 0'; then ok "$(wc -l < "$T/lp.txt") logic frames identical, 0 verify mismatches";
else bad "first diff: $(diff "$T/lp.txt" tests/golden/demos.lh | head -2 | tr '\n' ' ') / $out"; fi

echo "[6] logic is CPU-speed independent (same logic frames at 20 and 45 ns/insn)"
JAZZ_PORT=none JAZZ_NS_PER_INSN=20 "$BIN" --headless --save "$T/save$$" --card sb16 --seconds 240 --key 3:01 --logic-hashes "$T/l20.txt" >/dev/null 2>&1
JAZZ_PORT=none JAZZ_NS_PER_INSN=45 "$BIN" --headless --save "$T/save$$" --card sb16 --seconds 240 --key 3:01 --logic-hashes "$T/l45.txt" >/dev/null 2>&1
n=$(wc -l < "$T/l45.txt"); head -n "$n" "$T/l20.txt" > "$T/l20h.txt"
cmp -s "$T/l20h.txt" "$T/l45.txt" && ok "$n frames identical" || bad "$(diff "$T/l20h.txt" "$T/l45.txt" | head -2 | tr '\n' ' ')"

[ $fail = 0 ] && echo "ALL PASS" || echo "FAILURES"
exit $fail
