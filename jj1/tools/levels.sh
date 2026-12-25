#!/bin/bash
# Level sweep: for every level and bonus stage, run the bot on the ORIGINAL
# code and on the PORT (decompiled routines active, shadow-verified) and
# compare logic frames.   tools/levels.sh [SECONDS] [filter-regex]
# Filter matches "W L" for levels, "B n" for bonus stages.
# Levels run in parallel: JOBS (default: cores - 1).
# Port run knobs: PORT_VERIFY (calls verified per routine, default 20),
# PORT_ARGS (extra arguments, e.g. "--data jazz.dat"), READMAP_DIR (one
# JAZZ_READMAP file per run there).
# Other builds: GAME (game folder, default jazz/hhp94), EXE (its program
# file, e.g. FILE0001.EXE), JAZZBIN (the binary, default target/release/jazz),
# CARD (sound card, default sb16).
# The original-code run can use another build (ORACLE_GAME / ORACLE_EXE,
# e.g. v1.3's exe with shareware data against the rebuilt shareware exe);
# MASK adds a logic mask file (JAZZ_MASK_EXTRA format) to every run.
# A rebuilt build (shareware) or PORT_ARGS="--data jazz.dat" has no
# original code to verify against:
# use PORT_VERIFY=0 with it.
cd "$(dirname "$0")/.."
SECS=${1:-25}; FILTER=${2:-.}
JOBS=${JOBS:-$(( $(nproc) > 1 ? $(nproc) - 1 : 1 ))}
# memory cap: ~400 MB per job, keep 3 GB free for the desktop
memjobs=$(awk '/MemAvailable/{j=int(($2/1024-3000)/400); print j<1?1:j}' /proc/meminfo)
[ "$memjobs" -lt "$JOBS" ] && JOBS=$memjobs
JT=${JAZZ_TMPDIR:-$HOME/.cache/jazz4sdl/tmp}; mkdir -p "$JT"   # on disk: /tmp is RAM here
T=$(mktemp -d -p "$JT"); trap 'rm -rf "$T"' EXIT
GAME=${GAME:-jazz/hhp94}; GA="--game $GAME ${EXE:+--exe $EXE}"
OGA="--game ${ORACLE_GAME:-$GAME} ${ORACLE_EXE:+--exe $ORACLE_EXE}"; [ -z "${ORACLE_GAME:-}" ] && OGA=$GA
cp "${JAZZBIN:-./target/release/jazz}" "$T/jazz"; BIN="$T/jazz"   # private copy: rebuilding mid-run is safe

one() {  # one W L (level) | one B n (bonus stage) | one D W L (death) -> $T/r.*
  PK=
  if [ "$1" = D ]; then PK=200:e1c8=ffff; shift; DEATH=1; else DEATH=; fi
  W=$1; L=$2; D="$T/w$W.$L$DEATH"; mkdir -p "$D/save"; cp save/SOUNDCRD.INF "$D/save/"
  if [ "$W" = B ]; then
    A="LAMEPLAY B $L"; P=seg3:3dd3; MX=tests/bonus_mask.txt; seed=$((900 + L)); tag="bonus    $(printf %2s $L)  "; key="b.$(printf %02d $L)"
  else
    A="$( [ $((W % 2)) = 1 ] && echo /)LAMEPLAY $W $L"; P=; MX=; seed=$((W*10+L))
    tag="world $(printf %2s $W) level $L"; key="$(printf %02d $W).$L"
    [ -n "$DEATH" ] && { tag="death $(printf %2s $W) level $L"; key="d.$(printf %02d $W).$L"; }
  fi
  if [ -n "${MASK:-}" ]; then cat $MX "$MASK" > "$D/mask"; MX="$D/mask"; fi
  python3 tools/mkbot.py $SECS $seed > "$D/in.log"
  JAZZ_POKES=$PK JAZZ_MASK_EXTRA=$MX JAZZ_PROBE=$P JAZZ_PORT=none $BIN $OGA --save "$D/save" --card ${CARD:-sb16} --args "$A" --replay "$D/in.log" --logic-hashes "$D/o.lh" >/dev/null 2>&1
  r=$(env JAZZ_POKES=$PK JAZZ_MASK_EXTRA=$MX JAZZ_PROBE=$P JAZZ_PORT=all JAZZ_PORT_VERIFY=${PORT_VERIFY:-20} ${READMAP_DIR:+JAZZ_READMAP=$READMAP_DIR/$key.txt} $BIN $GA $PORT_ARGS --save "$D/save" --card ${CARD:-sb16} --args "$A" --replay "$D/in.log" --logic-hashes "$D/p.lh" 2>&1 | grep -o 'mismatches [0-9]*' | head -1)
  no=$(wc -l < "$D/o.lh"); np=$(wc -l < "$D/p.lh"); n=$(( no < np ? no : np ))
  head -n $n "$D/o.lh" > "$D/o2"; head -n $n "$D/p.lh" > "$D/p2"
  if [ $no -gt 0 ] && [ $n -gt $((no * 9 / 10)) ] && cmp -s "$D/o2" "$D/p2" && [ "${r:-mismatches 0}" = "mismatches 0" ]; then s=PASS; else s=FAIL; fi
  printf "  %s %s  %5d logic frames  %s\n" $s "$tag" $n "$r" > "$T/r.$key"
  rm -rf "$D"
}

running=0
for f in $(ls "$GAME" | grep -E '^LEVEL[0-2]\.0[0-9][0-9]$' | sort); do
  L=$(echo $f | sed 's/LEVEL\([0-9]\).*/\1/'); W=$(echo $f | sed 's/.*\.0*\([0-9]*\)$/\1/'); [ -z "$W" ] && W=0
  echo "$W $L" | grep -Eq "$FILTER" || continue
  # throttle: `wait -n` returns when any job ends (counting via $(jobs) in a
  # subshell sees no jobs under dash, which once launched all 77 at once)
  if [ $running -ge $JOBS ]; then wait -n; running=$((running - 1)); fi
  one $W $L &
  running=$((running + 1))
done
for n in $(ls "$GAME" | grep -E '^BONUSMAP\.0[0-9][0-9]$' | sed 's/.*\.0*\([0-9]*\)$/\1/' | sed 's/^$/0/' | sort -n); do
  echo "B $n" | grep -Eq "$FILTER" || continue
  if [ $running -ge $JOBS ]; then wait -n; running=$((running - 1)); fi
  one B $n &
  running=$((running + 1))
done
# deaths (energy below zero at frame 200): death animation, respawn,
# map reload, actor reset
for wl in "0 1" "7 2" "16 0" "31 1"; do
  echo "D $wl" | grep -Eq "$FILTER" || continue
  set -- $wl; [ -f "$GAME/LEVEL$2.$(printf %03d $1)" ] || continue   # not in this game (shareware)
  if [ $running -ge $JOBS ]; then wait -n; running=$((running - 1)); fi
  one D $wl &
  running=$((running + 1))
done
wait
cat "$T"/r.* 2>/dev/null
pass=$(cat "$T"/r.* 2>/dev/null | grep -c PASS); fail=$(cat "$T"/r.* 2>/dev/null | grep -c FAIL)
echo "levels + bonus stages + deaths: $pass pass, $fail fail"
[ $fail = 0 ]
