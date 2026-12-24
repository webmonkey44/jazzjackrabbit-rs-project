#!/bin/bash
# jj2capset.sh OUTDIR [SECONDS]: the standard capture set (needs a private X server, e.g. "Xwayland :7 -geometry 1300x520"
# on DISPLAY, so key presses reach the client): plain 1.24 and JJ2+ on both sides, every pairing, Battle1, with
# moves, jumps, shots and chat by the client.
OUT=$(realpath -m "$1"); T=${2:-45}; mkdir -p "$OUT"; TOOLS=$(dirname "$(realpath "$0")")
V=$HOME/.cache/jazz4sdl/jj2-124; P=$HOME/.cache/jazz4sdl/jj2plus-real/game
KEYS='shot $OUT.k0.png; down Right; wait 1.2; tap space; wait 0.4; up Right; tap Control_L; wait 0.2; tap Control_L; wait 0.2; tap Control_L; down Left; wait 1.0; tap space; up Left; tap Control_L; wait 0.5; tap t; wait 0.3; text hello one; tap Return; wait 1; down Down; wait 0.5; up Down; tap Control_L; wait 1; tap t; wait 0.3; text bye; shot $OUT.k1.png; tap Return'
export INPUT='python3 -I $TOOLS/xkeys.py --newest "Jazz Jackrabbit 2" "'"$KEYS"'" 2>&1 | tail -2'
for pair in "v124-v124 $V $V" "plus-plus $P $P" "plus-v124 $P $V" "v124-plus $V $P"; do
  set -- $pair
  echo "== $1 (server-client)"
  SDIR=$2 CDIR=$3 "$TOOLS/jj2capture.sh" $T "$OUT/$1.jsonl"
done
