#!/bin/sh
# After the engine changes of 2026-12-28: rerun the levels that start on an airboard (study.py now clears
# E20Ah at each drop), then re-check every result's JJ2 side with the new lockstep (rejj2).
cd "$(dirname "$0")"
export JJ1STUDY_LOCK=${JJ1STUDY_LOCK:-$HOME/.cache/jazz4sdl/scale-target/release/lockstep}
OUT=$HOME/.cache/jazz4sdl/jj1study/results
X=$HOME/reverse/jazz14Sdl/jazz/jj95; H=$HOME/reverse/jazz14Sdl/jazz/hhp94
[ -d "$OUT/../results-before-1228" ] || cp -a "$OUT" "$OUT/../results-before-1228"
mkdir -p "$OUT/old-airboard"
for n in jj1w02l0 jj1w05l0 jj1w17l0 jj1w07l1 jj1w09l1 jj1w15l1 jj1w17l1 jj1w33l1 jj1w00l2 jj1w17l2 jj1xw51l0; do
  for f in "$OUT/$n".json "$OUT/$n".*.json; do [ -f "$f" ] && mv "$f" "$OUT/old-airboard/"; done
done
echo "== airboard reruns"
for s in base move shoot; do ./all.sh $X jj1x 6 $s 0; done
./all.sh $X jj1x 6 base 1
for s in base move shoot; do ./all.sh $H jj1 6 $s 0; done
./all.sh $H jj1 6 base 1
echo "== rejj2"
for s in base move shoot; do ./all.sh $X jj1x 6 $s 0 rejj2; ./all.sh $H jj1 6 $s 0 rejj2; done
./all.sh $X jj1x 6 base 1 rejj2; ./all.sh $H jj1 6 base 1 rejj2
echo queue2 done
