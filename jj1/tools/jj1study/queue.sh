#!/bin/sh
# All pass types over both game sets (original side once; rejj2 re-checks conversions).
cd "$(dirname "$0")"
X=$HOME/reverse/jazz14Sdl/jazz/jj95; H=$HOME/reverse/jazz14Sdl/jazz/hhp94
for s in base move shoot; do ./all.sh $X jj1x 6 $s 0; done
./all.sh $X jj1x 6 base 1
for s in move shoot; do ./all.sh $H jj1 6 $s 0; done
./all.sh $H jj1 6 base 1
echo queue done
