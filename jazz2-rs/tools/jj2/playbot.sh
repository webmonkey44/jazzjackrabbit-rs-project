#!/bin/bash
# Runs the learning playtest bot in the background, round after round. One model (model.txt) is shared by
# every phase and carries over between rounds; it is meant to drive bot runs and AI players in both games later.
#   1. learn-jj2: the original JJ2 campaign levels and the JJ2+ packs' levels in the Rust port's core
#   2. jj1:       the original JJ1 levels in the JJ1 game (jazz14Sdl's `jazz`, LAMEPLAY W L)
#   3. conv:      the JJ1 -> JJ2 conversions played in Jazz2 Resurrection
#   4. compare:   places the original JJ1 reaches that the conversion doesn't (conversion_unreached)
#   5. ports:     the round's JJ2-side routes replayed in the C++ build and the Rust port with all events;
#                 any difference is a port bug (playbot-ports.sh, ROUND_DIR/ports/reports.jsonl)
# Each round gets more time per level. Reports: ROUND_DIR/*/reports.jsonl (one JSON object a line) with repro/
# inputs (JJ2: jazz2-rs --headless --input FILE --frames N EPISODE/LEVEL; JJ1: the cells' ways are bits:frames).
# Env: THREADS (4), LEARN_SECS (300), JJ1_SECS (600), CONV_SECS (600), ROUNDS (0 = forever),
# ROUND_START (1) and SKIP (phases of that first round to leave out: learn,jj1,conv) to resume a round.
# Stop: touch $OUT/STOP (it ends after the current phase), or kill the pid in $OUT/pid and its playbot child.
GAME=~/reverse/jazz14Sdl/jj2/test/linux-dev
JJ1=~/reverse/jazz14Sdl
SRC=~/.cache/jazz4sdl/rs-game/release/playbot
OUT=${OUT:-$HOME/.cache/jazz4sdl/playbot}
THREADS=${THREADS:-4}; LEARN_SECS=${LEARN_SECS:-300}; JJ1_SECS=${JJ1_SECS:-600}; CONV_SECS=${CONV_SECS:-600}; ROUNDS=${ROUNDS:-0}
mkdir -p "$OUT/jj1save"; echo $$ > "$OUT/pid"; rm -f "$OUT/STOP"
# private copies: rebuilding either game mid-run is safe
cp "$SRC" "$OUT/playbot"; BIN="$OUT/playbot"
cp "$(dirname "$SRC")/lockstep" "$OUT/lockstep" 2>/dev/null
cp "$JJ1/target/release/jazz" "$OUT/jazz-jj1"
[ -f "$OUT/jj1save/SOUNDCRD.INF" ] || cp "$JJ1/save/SOUNDCRD.INF" "$OUT/jj1save/"
# the joystick off (CONFIG.000 byte 0 = 0), or the player is pushed left all the time
if [ ! -f "$OUT/jj1save/CONFIG.000" ]; then
  printf '\x00\x00\x4b\x4d\x48\x50\x2d\x2e\x2c\x36\x83\x00\x06\x01\x82\x00\x05\x01\x01\x01\x01\x84\x64\x00\x00\x02\x00\x03\x1c\x00\x00\x00' > "$OUT/jj1save/CONFIG.000"
fi
cd "$GAME" || exit 1
# the original JJ2 campaigns, then the JJ2+ community packs' levels (pk*: JJ2+ scripts and features)
ls Cache/Episodes/{prince,rescue,flash,monk,secretf,xmas99,share}/*.j2l Cache/Episodes/pk*/*.j2l 2>/dev/null | sed 's#^Cache/Episodes/##; s#\.j2l$##' > "$OUT/learn.txt"
ls Cache/Episodes/unknown/jj1w*.j2l 2>/dev/null | sed 's#^Cache/Episodes/##; s#\.j2l$##' > "$OUT/jj1.txt"
# every converted JJ1 release: jj1 = JazzHH (with Holiday Hare '94 in w50-52), jj1x = Holiday Hare '95. The
# original-game phase plays JazzHH only (the JJ1 port's data); the '95 levels are played as conversions.
ls Cache/Episodes/unknown/jj1w*.j2l Cache/Episodes/unknown/jj1xw*.j2l 2>/dev/null | sed 's#^Cache/Episodes/##; s#\.j2l$##' > "$OUT/conv.txt"
run() { [ -f "$OUT/STOP" ] && return 1; nice -n 15 "$BIN" --dir . --model "$OUT/model.txt" --threads $THREADS --rounds 100000000 "$@" >> "$OUT/log.txt" 2>&1; }
r=${ROUND_START:-1}; first=$r
skip() { [ $r = $first ] && case ",$SKIP," in *",$1,"*) return 0 ;; esac; return 1; }
while [ "$ROUNDS" = 0 ] || [ $r -le "$ROUNDS" ]; do
  D="$OUT/round$(printf %03d $r)"; mkdir -p "$D"
  echo "== round $r${SKIP:+ (skip $SKIP)} $(date '+%F %T') learn ${LEARN_SECS}s, jj1 ${JJ1_SECS}s, conv ${CONV_SECS}s a level" >> "$OUT/log.txt"
  skip learn || run --out "$D/learn-jj2" --seconds $LEARN_SECS @"$OUT/learn.txt" || break
  skip jj1 || run --out "$D/play" --game jj1 --jj1-bin "$OUT/jazz-jj1" --jj1-save "$OUT/jj1save" --jj1-dir "$JJ1" --seconds $JJ1_SECS @"$OUT/jj1.txt" || break
  skip conv || run --out "$D/play" --seconds $CONV_SECS @"$OUT/conv.txt" || break
  "$BIN" --compare "$D/play/cells" --out "$D/compare" >> "$OUT/log.txt" 2>&1
  [ -x "$OUT/lockstep" ] && bash "$(dirname "$(realpath "$0")")/playbot-ports.sh" "$D" "$OUT/lockstep" "$GAME" >> "$OUT/log.txt" 2>&1
  cp "$OUT/model.txt" "$D/model.txt" 2>/dev/null
  LEARN_SECS=$((LEARN_SECS * 3 / 2)); JJ1_SECS=$((JJ1_SECS * 3 / 2)); CONV_SECS=$((CONV_SECS * 3 / 2))
  r=$((r + 1))
done
echo "== stopped $(date '+%F %T')" >> "$OUT/log.txt"
