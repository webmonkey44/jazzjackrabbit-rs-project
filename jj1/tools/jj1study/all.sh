#!/bin/sh
# Run the study on every level of a game whose conversion is installed.
# usage: all.sh [GAME_DIR] [PREFIX] [JOBS]
G=${1:-$HOME/reverse/jazz14Sdl/jazz/hhp94}; P=${2:-jj1}; J=${3:-6}
SRC=$HOME/reverse/jazz14Sdl/jj2/test/linux-dev/Source
OUT=$HOME/.cache/jazz4sdl/jj1study/results
cd "$(dirname "$0")"
for f in $(ls "$G" | grep -E '^LEVEL[0-2]\.0[0-9][0-9]$' | sort -t. -k2,2n -k1,1); do
  L=${f#LEVEL}; L=${L%%.*}; W=$(echo ${f#*.} | sed 's/^0*//'); W=${W:-0}
  n=$(printf '%sw%02dl%d' $P $W $L)
  [ -f "$SRC/$n.j2l" ] || { echo "$n: no conversion"; continue; }
  [ -f "$OUT/$n.json" ] && { echo "$n: done"; continue; }
  python3 study.py run $W $L --game "$G" --prefix $P --jobs $J 2>&1 | head -1
done
