# jj1geom

Makes the tunnel mouth model the JJ1 -> JJ2 converter ships
(crates/jj1to2/src/geom-model.txt, used by src/geom.rs).

Every tunnel mouth gets a fixed bevel. The model says where JJ2 needs a
bigger one to get in the way JJ1 does. Two passes: a detector picks the
bevel, then a safety model per bigger bevel steps it back where it would
break an entry the fixed bevel has. It never goes below the fixed one.

## Labels

    geomodel label --jj1 JJ1_DIR --jj2 JJ2_DIR --base GAME --work WORK \
        [--prefix jj1] [--threads 2] > labels.txt

Converts the JJ1 levels once per bevel (`JJ1_BEVEL=k`), each into
WORK/vK (own Source and Cache; Content and the packed animations come
from GAME, read only). Then tries every mouth in each: walk in, two
entries from below the floor's edge in the air, one under the ceiling's
edge, a jump from the floor outside, and the walk back out. Enemies are
removed before each try, so a try depends on the geometry only. Runs the
Rust port in-process (the same as the C++, lockstep).

## Training

    geomodel train labels.txt --balanced --safe-threshold 0.55 --out geom-model.txt

A mouth's label is the smallest bevel that keeps every try the fixed one
passes and passes the most. Held-out levels (every fifth) give the
confusion tables; the written model is trained on all of them. Copy it
to crates/jj1to2/src/geom-model.txt and rebuild.

## Checking a model

    geomodel label ... --model > eval.txt

The same tries on the converter's own conversion. Compare with the
labels' bevel 0. An empty geom-model.txt means the fixed bevel only.

## The shipped model (2026-12-25)

hhp94 and jj95 sets, 2678 mouths. Tries passed: fixed bevel 5032, with
the model 5513 (+9.6%; 576 mouths better, 89 worse); the best possible
choice per mouth would give 5675 (+12.8%). Held-out levels: detector
77.5%, safety models 88.7% / 71.4% / 66.8%.

## Survey

    geomodel survey --game DIR [--levels a,b] [--threads N] > sv.txt

Checks a converted game in JJ2 (Rust port) beyond the mouths:

- walks and runs both ways along floors 64 columns long that rise or
  fall (pass: ends within 12 pixels of the far end); paths over JJ1
  hurt cells are left out, tries where health drops are counted apart;
- shoots each shootable tile from beside its row, then with jumps, then
  walking in (pass: the tile is destroyed, or was before).

Failures are listed with the step heights and the tiles in the way.
SURVEY_PROFILE=1 prints each path, SURVEY_TILE=x,y traces one shot.

2026-12-25, both sets: walks 4277 (711 failed before the step ramps,
111 after: 51 moved off by springs, warps or platforms, 57 stopped at
steps of 4 pixels or less, mostly objects, 3 at steps of 5..12),
runs 4272 (97 failed), shots 273 (11 failed before the shot-tile strip
fix, 6 after: all one row in jj1w03l0 the test reaches only from a
blocked side).

After the step ramps the shipped model gives 5380 tries against the
fixed bevel's 5048 (+6.6%; ideal 5737). Retrained on new labels it gave
only +1.0% (more bevel-2 labels, held-out detector 73%), so the old
model stays.

## Headroom

    geomodel headroom --game DIR [--levels a,b] [--opened]

Lists the cells with a floor that has 24..55 free pixels above it (a JJ1
player fits there, JJ2's drawn player does not clear). `--opened` (also
for `survey`) breaks every destructible tile first, as TNT would, so the
check sees the passages behind shootable walls.

2026-12-26, both sets, opened: 0 in jj1w00l0; 690 cells elsewhere, in
filler areas inside walls the player can't reach (slope patterns), and
10331 in the Gene Machine boss arena's patterned floor.

## One-way cells

    geomodel oneway --game DIR [--levels a,b] [--opened]

Throws the player up into every one-way tile that can be reached from
below, as a spring would: through, back (fell back down) or stuck
(inside solid pixels there). 2026-12-26, opened: 3545 tried, 3539
through, 6 back, 0 stuck.

## Watching actors

    geomodel actors --game DIR --level NAME --at X,Y --area X0,Y0,X1,Y1

Keeps the player at X,Y and prints the actors in the area every 35
frames: how the enemies move (the branch turtles stood still).
