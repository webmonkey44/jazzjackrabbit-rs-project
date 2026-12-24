#!/bin/bash
# Deep shadow verification over every level and bonus stage: each run
# verifies up to N calls per Rust routine (JAZZ_PORT_VERIFY=N, default 300)
# and reports per routine; the summary lists mismatches and the routines no
# stage exercised.   tools/verifyall.sh [N] [filter-regex]
cd "$(dirname "$0")/.."
N=${1:-300}; FILTER=${2:-.}
JOBS=${JOBS:-$(( $(nproc) > 1 ? $(nproc) - 1 : 1 ))}
memjobs=$(awk '/MemAvailable/{j=int(($2/1024-3000)/400); print j<1?1:j}' /proc/meminfo)
[ "$memjobs" -lt "$JOBS" ] && JOBS=$memjobs
JT=${JAZZ_TMPDIR:-$HOME/.cache/jazz4sdl/tmp}; mkdir -p "$JT"
T=$(mktemp -d -p "$JT"); trap 'rm -rf "$T"' EXIT
cp ./target/release/jazz "$T/jazz"; BIN="$T/jazz"
one() {  # tag args seed probe
  D="$T/$1"; mkdir -p "$D"; cp save/SOUNDCRD.INF "$D/"
  python3 tools/mkbot.py 25 $3 > "$D/in.log"
  JAZZ_PROBE=$4 JAZZ_PORT=all JAZZ_PORT_VERIFY=$N JAZZ_PORT_REPORT=1 timeout 1800 $BIN --save "$D" --card sb16 --args "$2" --replay "$D/in.log" > "$T/$1.rep" 2>&1
  rm -rf "$D"
}
running=0
for f in $(ls jazz/JazzHH | grep -E '^LEVEL[0-2]\.0[0-9][0-9]$' | sort); do
  L=$(echo $f | sed 's/LEVEL\([0-9]\).*/\1/'); W=$(echo $f | sed 's/.*\.0*\([0-9]*\)$/\1/'); [ -z "$W" ] && W=0
  echo "$W $L" | grep -Eq "$FILTER" || continue
  if [ $running -ge $JOBS ]; then wait -n; running=$((running - 1)); fi
  one w$W.$L "$( [ $((W % 2)) = 1 ] && echo /)LAMEPLAY $W $L" $((W*10+L)) "" & running=$((running + 1))
done
for b in $(seq 0 29); do
  echo "B $b" | grep -Eq "$FILTER" || continue
  if [ $running -ge $JOBS ]; then wait -n; running=$((running - 1)); fi
  one b$b "LAMEPLAY B $b" $((900+b)) seg3:3dd3 & running=$((running + 1))
done
# the attract mode (intro, menus, three demos) covers start-up and menu code
if echo "demo" | grep -Eq "$FILTER"; then
  if [ $running -ge $JOBS ]; then wait -n; running=$((running - 1)); fi
  ( D="$T/demo"; mkdir -p "$D"; cp save/SOUNDCRD.INF "$D/"
    JAZZ_PORT=all JAZZ_PORT_VERIFY=$N JAZZ_PORT_REPORT=1 timeout 1800 $BIN --headless --save "$D" --card sb16 --seconds 240 --key 3:01 > "$T/demo.rep" 2>&1 ) &
  running=$((running + 1))
fi
wait
echo "== mismatches"
grep -h "MISMATCH" "$T"/*.rep | sed 's/: .*//' | sort | uniq -c | sort -rn | head -20
echo "== totals"
grep -ho 'verified [0-9]*; mismatches [0-9]*' "$T"/*.rep | awk '{v+=$2; mm+=$4} END{print "verified", v, "mismatches", mm, "runs", NR}'
echo "== routines verified in no stage"
grep -hE "^ +[0-9]+ calls +[0-9]+ verified" "$T"/*.rep | awk '{name=$5; v[name]+=$3} END{for (n in v) if (v[n]==0) print n}' | sort | tr '\n' ' '; echo
