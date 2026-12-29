#!/bin/sh
# 2026-12-29: the actor pass keeps the JJ1 airboard (the JJ2 side takes it at the start too);
# rerun the actor pass of the levels that start on one.
cd "$(dirname "$0")"
export JJ1STUDY_LOCK=${JJ1STUDY_LOCK:-$HOME/.cache/jazz4sdl/scale-target/release/lockstep}
OUT=$HOME/.cache/jazz4sdl/jj1study/results
X=$HOME/reverse/jazz14Sdl/jazz/jj95; H=$HOME/reverse/jazz14Sdl/jazz/hhp94
mkdir -p "$OUT/old-airboard-actors"
for n in jj1w02l0 jj1w05l0 jj1w17l0 jj1w07l1 jj1w09l1 jj1w15l1 jj1w17l1 jj1w33l1 jj1w00l2 jj1w17l2 jj1xw51l0; do
  [ -f "$OUT/$n.actors.json" ] && mv "$OUT/$n.actors.json" "$OUT/old-airboard-actors/"
done
./all.sh $X jj1x 6 base 1
./all.sh $H jj1 6 base 1
echo queue3 done
