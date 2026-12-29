Queued after the study setup (user reports, 2026-12-27)
- Ammo crate replacements can exceed the game's max ammo setting: cap them.
  Done 2026-12-28, script first, engine last:
  - script: jj1AmmoMax(w) = jjWeapons[w].maximum, else the engine's
    jjP.max_ammunition[w] (#if MAX_AMMUNITION), else JJ2+'s -1 rule (99
    single player / coop, else 50). Pickups stop there (more is kept).
  - crates: at jj1AmmoMax the crate lets shots through and stays.
  - engine (C++ + Rust): set_ammo never raises past GetAmmoLimit()
    (99 / 999 option); new jjPLAYER::max_ammunition[w], #if symbol
    MAX_AMMUNITION. Real JJ2+ 6.66d skips the #if block (tested).
  Tests: ~/.cache/jazz4sdl/ammo-dev (ammotest: crate full -> stays, then
  breaks at 50 -> 65; ammoset: 90+15 -> 99), same in C++ and Rust.
- Spinning carrot: the aura circles it creates last too long in JJ1
  conversions. Done 2026-12-28: JJ1 class 26 sets E418h = obj[16h] * 3Ch
  frames; obj[16h] is 20 in all 17 levels, so 1200 frames (17 s at 70 Hz).
  The stand-in (JJ2's invincibility carrot) gives 30 s; jj1BlinkStep /
  blink_step cut a fresh one to 1200. Not ported: E418h also changes JJ1's
  acceleration (E200h a step) and top speed (14C8h) while it runs.

Scaled levels (user suggestion 2026-12-27: whole design 1.5x so JJ2's
higher jump keeps JJ1's gaps and head room; measured JJ1 jump 88 px
typical, conversion 126 px = 1.43x; JJ2 walks 9% slower than JJ1).
Done:
- j2.rs: TSF writers (4096 tiles, 256 anims) behind Level.tsf; normal
  output byte-identical (90 levels checked).
- scale.rs + `jj1to2 convert --scale 3/2`: post-pass over the finished
  conversion (layers resampled, composites deduped, animated tiles composed,
  area events on every covered cell, point events at floor(1.5c+0.75));
  over 4096 tiles: sprite layer keeps masks (and animated tiles), art on
  layers 5..7 by source cell parity. All 77 HH levels fit (max 3664).
- Scratch game dir ~/.cache/jazz4sdl/scaled-dev (links to linux-dev data,
  own Cache copies); jj1sw00l0 loads and looks right.
Engine boundary (2026-12-27, engine.asc + script/jj1.rs, same changes):
- jj1ScaleInit(JJ1_SCALE, JJ1_SCALE_TILES) first in a scaled level's
  onLevelLoad (scale::script); helpers jj1Len/jj1Pt/jj1Cell/jj1ToPX/
  jj1ToPY/jj1Place/jj1CamX/jj1ViewW; at 1/1 each is the old expression.
- player read/write, start, restart, spring nudge, riding, pulls, bridge
  clamp + platform, camera/view (bullets, margin, floaters), water line,
  spawn cell (floor(c*2/3)), rules (jj1Pt), mapFree (JJ1 masks unless the
  cell was edited, else the scaled pixel), actor objects anchored by frame
  middle/bottom (stand-in frames: the point).
- checks: unscaled traces byte-identical old vs new on all 78 levels x2
  inputs + 20 boss runs (4000 frames); scaled: native vs AngelScript.
Left:
- boss tile edits on scaled maps: done 2026-12-27 (scale::boss_edits +
  edit_table: per scaled cell its tile for each combination of edited
  JJ1 cells, JJ1_SCALE_EDITS; jj1SetCell redraws). Only w18l0 and w40l0
  have them. Checked by forcing edits (clean, collision follows); a real
  boss smash in play not yet reached by a test input. Split-layer levels
  get none (no boss level needs the split).
- sounds keep JJ1 positions (pan/volume only). Done 2026-12-28: the
  JJ1-pixel callers go through jj1Len / s_len (identity at 1/1).
- study the scaled levels: spikes avoidable, gaps and ledges reachable.

Hazard rest (2026-12-28, engine.asc jj1RestY + jj1.rs rest_y):
- JJ1 falls only while columns 3 and 5 are free at y+1Fh (seg5:5D30,
  once a frame); seg5:8144's early stop (columns 3 and 6 at y+20h) only
  ends a frame's move. The old rest used the 3-and-6 landing, so over a
  spike gap (column 6 free) it sank 6 px deeper and hurt where JJ1 does
  not. Now: the shallowest rest, where column 3 or 5 meets the ground.
- w31l1 (1:1): hurt mismatches 528 + 697 -> 79 + 10.
- spike-heavy levels at 1.5x before the fix (hurt-jj1 + hurt-jj2):
  w02l1 65 -> 77, w31l1 1225 -> 1242, w07l0 480 -> 488: scaling alone
  did not change hurts in the fixed-input probes; the rest bug did.
Study notes:
- w17l0 has always been 0% agree: JJ1 side sits 13-15 px above the
  conversion's floor everywhere. Cause (2026-12-28): both w17 levels have
  the airboard (class 35) on the start cell, so the JJ1 side hovers on it
  at every spot; the JJ2 side has no events in the no-actor passes. Fix
  ready in scratchpad study.py.airboard (E20Ah cleared at each drop with
  the other resets): w17l0 first 48 spots 0% -> 70.8%. Apply after the
  queue, then rerun the 10 airboard levels (class 35).
- study.py rescale --out FILE writes the results elsewhere (A/B runs).
- Native vs AngelScript after the rest fix + jj1PlayerX fix (2026-12-28):
  310/312 same (all scaled levels same). Left: jj1w20l3 and jj1w32l0, input
  in2: a hazard hurt at the same frame in both, but only AngelScript gets
  JJ2's upward knockback (ySpeed -6.2 vs 0.3). Fixed 2026-12-28: the hit
  came from an enemy while on a bridge; the native bridge's clearPlatform
  cleared only the object, AngelScript's binding also lets the players on
  it go (release_script_platform), so native kept the player on it.
- Scaled native vs AngelScript mismatch fixed: jj1PlayerX used x >> 2 on a
  scaled x below 0 at the left edge; AngelScript's >> is logical. Both now
  int(x * SD / SN) / 4 - 3 (the 1:1 form).

JJ1-only hurts on w7l0 (2026-12-28, gategate-w7l0.json: right 137, left 91,
drop 90, jump 42). Example spots (504..528, 752): both slide into the pit
at cell 21 row 27 (mask .......#) next to spikes (cells 22..25, mask
.#######, 7Eh). Walking right, JJ1's wall test (seg5:7D09, both heights
y+6 and y+12h) fails because the spikes' top 4 px are free at y+6, so JJ1
walks on into them and is hurt; JJ2's mask stops the player at the edge
and the hurt points (x+0Ah, x+14h) stay in cell 21. The conversion is the
safer side here. Fix idea: in jj1WallX, when JJ2 is held by a mask wall
that JJ1 would not stop at, test the hazard where JJ1 would be. Measure
how far JJ1 goes in (truth run at this spot) before choosing the offset.
Measured (truth, spot 512,752, drop then right): JJ1 walks to x 681,
steps 4 px up into the spike tile (y 861 -> 857) and is hurt at x 684
(x+14h = 704, cell 22); the conversion stops at 681. Left as is: matching
it makes the conversion hurt more, where the user asked for fewer hurts.

## After the queue (user, 2026-12-28)
Done 2026-12-28 23:40: fresh conversions (~/.cache/jazz4sdl/jj1to2/new-hh, new-jj95 = sky fix +
today's engine) in linux-dev Source (old files and Cache imports in
~/.cache/jazz4sdl/linuxdev-before-1228) and the test area jazz2/Source (208 files, old ones in
~/.cache/jazz4sdl/testarea-before-1228); jj1hands left alone, test-area Cache not touched.
New binaries: linux-dev jazz2 (C++) + jazz2-rs-debug, test area jazz2-rs(-debug)(.exe).
Running: queue2.sh (airboard study.py fix applied; 11 airboard levels rerun, then rejj2 of all
results with the scale-target lockstep; old results in results-before-1228). Left after it: the
report old vs new, and the 1.5x hurt comparison.

Scaled sets in the test area (2026-12-29): jj1s (hhp94) and jj1xs (jj95), --scale 3/2, from
~/.cache/jazz4sdl/jj1to2/new-scaled{,95}. Episode names get " x1.5" and positions +50
(lib.rs, scaled sets only; unscaled output byte-identical).
- Springs on scaled levels fixed 2026-12-29: jj1SpringTouch scaled the 4 px nudge but not the
  rise (JJ1 pixels), so springs threw 2/3 as high. Now rise = jj1Len(jj1SpringRise(k)) in
  engine.asc and script/jj1.rs. w00l0 spring 0x16: 379 -> 580 px (target 582); native = script;
  unscaled traces unchanged. Test area *engine.asc updated (old in testarea-before-1229).
- 2026-12-29 user playtest of the scaled sets, fixed:
  - signs (classes 10/27/41) keep their tile art at 1x on scaled maps
    (scale::sign_cells, the rest of the cell in the tile's corner colour);
  - destructible cells (JJ1_SCALE_SHOT, jj1ShotStep): one broken JJ2 cell
    breaks its JJ1 cell everywhere via the edit table; rollback undoes it;
  - straight tubes on the pipe centre line only (JJ2 snaps across the tube);
  - tube "open" test: a neighbouring tube cell, or a one-way 7Ah cell above,
    counts as open (pipes were dead but for the last cell, w17 elevators);
  - boss rush copies of a scaled set are scaled (they used the scaled
    tileset on an unscaled map);
  - hourglass -> JJ2 shields; spinning carrot (class 26, hp 1: shoot it)
    -> sugar rush at once; buttstomp / sugar rush break signs, crates,
    boxes, the carrot and destructible cells (getObjectHitForce > 0).
  - open, old: up-funnels with an open middle column (w05l0 52-54,
    w05l1 ~99,20): JJ2 pushes the player +-10 sideways and catches him
    under the ceiling; JJ1 rises through the gap.

2026-12-29 later: deployed to the test area (backups in ~/.cache/jazz4sdl/testarea-before-1229b, 336 files + 4 binaries):
- tube corner pass (free corner cell a tube runs into gets the side tube; LEVEL0.001 127,1).
- melee: buttstomp, sugar rush and special moves (uppercut, side kicks) break signs, crates, boxes and shootable cells;
  a stomp breaks the floor it lands on (reach = fall speed + 2 px), sugar rush on foot does not (+19).
- checks: native = AngelScript 332/332; tube sweep 177/190 flagged-free, real traps only w05 funnel (old);
  rest are warps into slope walls or resting on pipe exits.
- linux-dev not updated yet (queue2 running).

2026-12-29 funnels (deployed, backups ~/.cache/jazz4sdl/testarea-before-1229c, 18 levels):
- funnel middles get the push up (gap up to 4, top row from the row below, airboard triggers taken, one-sided foot);
- split two-wide lift (W05L1 99/100, 93/94): the walled half gets the open half's push;
- tubes across with solid in the cell middle (px 12..19, rows 8..23) left out (W05L1 (100,16) held the player; w21l0's are in solid cells);
- belts (class 1Ch) are JJ2 wind at x/8 (JJ2 belt never ran at 1x; 35 px/frame at 1.5x). Original: 5 px/f standing, ~2 net walking against.
- original JJ1 also holds the player in W05L1 col 99's top (warped only; unreachable there). Sweep: only warps into solid walls flagged.

2026-12-29 queue2 done. All spots (721344, scaled files left out): 53.5% -> 56.8% agree.
base hh 63.4 -> 72.2, move 42.0 -> 45.2, shoot 66.5 -> 71.3, actors 38.6 -> 36.0;
jj95 base 75.7 -> 76.8, actors 48.3 -> 47.9. Biggest drops: floor 356k -> 279k, ceiling-jj1 14.7k -> 6.8k.
- actors drop = w17l0/l1/l2 only: the JJ2 side takes the airboard at the start (events on) and
  keeps it, the JJ1 side had it cleared at each drop. study.py keeps E20Ah in the actor pass now;
  queue3.sh reruns the actor pass of the 11 airboard levels (w17l2 first 48: 0 -> 24 agree).
- linux-dev Source: 101 changed jj1/jj1x files copied from the test area (old in
  ~/.cache/jazz4sdl/linuxdev-before-1229); jj1hands left alone.
- 1.5x hurt comparison (base set, hurt-jj1 + hurt-jj2; 1x / old 1.5x / new 1.5x):
  w00l0 0/0/0, w02l1 57/77/75, w07l0 453/488/458, w31l1 89/1242/103.
  Scaled hurts are now near 1x (the old 1.5x results predate the rest fix). Overall agree at 1.5x
  is 5-12 points below 1x (w31l1 65.9 vs 54.3%), mostly floor/wall offsets. Results in scratchpad ab/.
- queue3 done: actors hh 38.8%, jj95 48.4%; all spots 53.5% -> 57.4%.
- 2026-12-29 user report: jj1w50l0 tiles wrong (rock bands, blue squares) in the test area. Cause: the
  test-area Cache kept the 12-26 tile set after the 12-28 sky fix. Cache cleared (old in
  ~/.cache/jazz4sdl/testarea-cache-1229). Importer fix (content/import/convert.rs): a cached tile set
  older than its Source file is converted again even when no level using it is. Deployed.
- 2026-12-29 later: Rust builds Cache/Source.pak itself (content/import/anims.rs + anim_map.rs, the
  C++ JJ2Anims/JJ2Data/PakWriter port; 1243 files, 1208 byte-equal to C++, 35 sprite sheets with
  equal-size frames placed elsewhere, same pixels). Cache/import.list replaces the mtime rule
  (size + whole-second time, exact; converter code hash; outputs must exist; atomic writes).
  Menu tile sets always kept. Player shields drawn (CPU port of SwGeneratedShaders ShieldFire/Lightning).
- JJ1 episode order fixed: ep01-09, HH94 (109), HH95 (110), boss rush (120); x1.5 +50.
- Two-ball shield on a worn four-ball one: +2 balls up to 4 (engine.asc + jj1.rs).
- Queued (user): JJ1 ammo mode (hold weapon change a few s; single player; base game too; JJ1 sprites
  from a JJ1 folder), JJ1 Jazz sprite model option.
