# jj1to2

**Work in progress.** All 83 levels convert and run, but some areas are not
yet reachable the way they are in Jazz 1, a few objects only look or act
roughly like the original, and bosses and sounds are not finished (see
"Not yet converted" at the end). Expect differences from the original game.

Converts Jazz Jackrabbit 1 levels (v1.3 / Holiday Hare) to Jazz Jackrabbit 2
files: `.j2l` levels, `.j2t` tilesets and `.j2e` episodes. The output works in
JJ2 and in Jazz² Resurrection.

The JJ1 formats are read the way the game's own loaders read them. See the
JJ1 decompile (jj1/ in the published repo): seg1:1370 LoadLevel, seg1:19C9 LoadTileset and seg6:225B
the RLE reader.

## Usage

    jj1to2 convert JJ1_DIR OUT_DIR --jj2 JJ2_DIR [--prefix jj1]
    jj1to2 census JJ1_DIR     object classes / behaviours used
    jj1to2 info JJ1_DIR       level headers

- Output names are `<prefix>wWWlN.j2l/.j2t` and `<prefix>epNN.j2e`.
- `<prefix>bossrush.j2e` ("Jazz 1: Boss Rush") chains every level with a
  boss (class 8, 10+ hit points, a behaviour) as copies
  `<prefix>bossWWlN.j2l/.j2as`, in the order a player meets them; they use
  the level's own tile set, sprites and music. Battleships' still class 8
  objects (behaviour 0) are no boss.
- `<prefix>planetWW.j2e` ("Jazz 1: <planet>") plays one planet's two
  levels, as copies `<prefix>planetWWlN.j2l/.j2as`. The planet's secret
  level comes along; a warp to anywhere else ends the level instead.
- With `--jj2`, the converter refuses to write a name that the JJ2 folder
  already uses.
- Each JJ1 release needs its own prefix so the sets can be installed side by
  side. For example, `jj1` for hhp94 and `jj1x` for the jj95 Christmas
  levels, whose worlds 50/51 differ from hhp94's.
- Copy the outputs into the JJ2 (or Resurrection Source/) folder. The
  episodes then appear in the episode list.

## What is converted

- The 256×64 tile map, with flagged-cell tile variants.
- Tiles and masks, 1:1, with JJ1 tile t as JJ2 tile t+1. Three mask changes,
  because JJ2 walks differently:
  - Slopes. A JJ1 slope is a staircase of 4-pixel steps, and JJ2 climbs at
    most 3 pixels a frame from a standstill, so the player stopped on every
    step with the wall-push animation. Slope tiles get a pixel slope through
    the middle of each step (at most 2 pixels off).
  - A one-way platform's end cell over a slope that rises out from under
    it has no mask. JJ2 treats a one-way tile as solid for the whole body
    while walking, so the player's head stopped there.
  - Low ceilings. JJ1 tests walls only 8 and 18 pixels below the top of
    the player, so its head goes into the ceiling tiles of a tunnel 24
    pixels high. Where 24..55 pixels are free above a floor, the ceiling's
    lowest pixels lose their mask until 56 are free (if 4 or more pixels of
    the ceiling stay): a hard minimum that clears JJ2's drawn player
    (Lori's ears reach about 47 pixels above her feet). A second scan
    takes shootable cells as open, so the passages behind them get the
    same room once shot. The graphics do not change (moving the art per
    pixel column broke ledges into steps).
  - Tunnel mouths. JJ1 enters a tunnel from a jump while the points 8 and
    18 pixels below the player's top are in the opening; JJ2 needs the
    whole body in it. Where a tunnel (24..40 high, the same height for 13
    pixels in) ends in a wall face, its ceiling's edge loses 8 pixels and
    its floor's 13, sloping back to nothing 13 pixels in. Slopes rising
    into a tunnel are left alone. That is the fixed bevel; a small model
    (src/geom.rs, weights in src/geom-model.txt) may give a mouth a
    bigger one where JJ2 still can't get in, never a smaller one. Its
    first pass picks the bevel, its second (one model per bigger bevel)
    steps it back where it would lose an entry the fixed one has. Made
    with crates/jj1geom (see there to make a new one).
  - A tunnel whose ceiling is too thin to raise gets the rest of its 56
    pixels from the floor below (if 4 pixels of that stay).
  - Steps of 4..13 pixels. JJ1 walks onto them (feet test 13 pixels
    above the floor); JJ2 on the ground climbs only about 3 pixels a
    substep, so it stopped at most. The lower floor gets a ramp up to
    the step at 1:1, or 3:2 when 1:1 does not fit, if it keeps 56
    pixels of headroom and meets the floor within 24 columns; otherwise
    the step's top corner is cut back. All or nothing per step.
    `JJ1_NO_STEP_FIX=1` converts without.
  The actors still see JJ1's masks: the script gets the changed cells'
  JJ1 masks (JJ1_MASKS) for its wall and ledge tests.
- Shootable tiles (behaviour 15h) become JJ2 Destruct Scenery over an
  animated tile [tile, shot tile, tile]: one hit, then the shot tile.
  A shot tile that keeps a strip of up to 8 pixels along its top gets a
  copy without it: JJ1's bullets fly under it, JJ2's gun is higher and
  stopped there, so tiles behind the first could not be hit.
- In-front cells (event 7Dh or kind 25h, event 7Ch or kind 26h) go to
  the front layer as copies with JJ1's see-through colour (7Fh, FFh)
  cleared, so the player shows through their black parts. In a flagged
  cell (8000h) the 7Fh pixels show as black (1Fh) but stay behind the
  sprites, as in JJ1 (seg5:1403 skips them). Darkening and
  tinting cells (kinds 28h, 2Dh) stay out of it: JJ1 draws the sprite
  there.
- The palette. JJ1 colours go into entries 96..245, and entries 0..95 and
  246..255 keep JJ2's sprite colours.
- The raster sky gradient, as a parallax layer.
- Start position, pickups, ammo, gems, warps and secret level links.
- Bird cages are not solid, as in JJ1 (Extended: the bird cage event's
  second parameter bit), so a player who has a bird is never shut in one.
- Checkpoint signs, exit signs and ammo crates (JJ2+ script): JJ1's own
  sprites and rules. They are not solid and do nothing on touch while they
  have hit points; shot, the checkpoint sets the restart point, the exit
  ends the level and a crate gives 15 rounds (JJ1 weapons 1..3 are JJ2's
  toaster, RF and bouncer, as JJ1's HUD pictures show them). Without the script (plain Jazz2 Resurrection)
  they are moth stand-ins, so such a level has no exit there.
  They take every bullet, as JJ1's do: JJ2's ice only freezes, so they are
  freezable and a freeze counts as a hit (`jj1IceHit`).
  Extended: a buttstomp, sugar rush or special move (Jazz's uppercut,
  Spaz's and Lori's side kicks) breaks them, the shield boxes and the
  shootable tiles as a shot does (JJ1 has none of these moves). A stomp
  breaks the floor it lands on; a sugar rush on foot leaves it.
- Hourglasses (+1 minute) become JJ2 shields (fire, water, lightning,
  laser by place): the conversions have no time limit. The spinning
  carrot (JJ1 runs fast for obj[16h] seconds) gives JJ2's sugar rush for
  as long, at once.
- The next-level chains, written as episodes, with JJ1's own names (JAZZ.EXE) and episode pictures
  (MENU.000). The pictures are in JJ2 menu colours, plus a true-colour trailer that Extended uses.
- Level titles as JJ1 shows them, from PLANET.www: "Diamondus Level 1", "Medivo Secret Level",
  "Boss Level: Turtle Terror".
- Each level's song (.psm), copied next to the level.
- Enemies, in JJ2+ only. Each level gets a `.j2as` script and a `.j2a`
  with its 128 JJ1 animations (plus animation 128: every raw sprite, for
  the parts drawn straight from the sprite list). The shared `<prefix>engine.asc` is a
  translation of JJ1's actor code: it keeps the original 42-byte actor
  record, so it can be checked against the JJ1 decompile (jj1/ in the published repo) line by
  line. Behaviours translated so far: 0, 1, 2, 3, 4, 6 (path), 7 (chain
  along a path; a kill with body parts left drops one instead, seg9:1442), 8 (aiming shooter, seg9:0A48), 11 (fall), 12, 13 (climb), 15, 16, 20, 21/25 (in front),
  26, 27 (floater), 28 (sagging bridge), 29/30 (turning / swinging
  chain), 31 (loop), 32 (pendulum), 33, 34, 35, 36, 39 (falling
  block), 53 (swimmer), 57 (lurker). Others animate in place.
  Platforms (class 6) carry the player as JJ1 does: the stand test of
  seg5:369D, the motion of seg8:63BF and the pixel-by-pixel ride of
  seg5:876F (`jj1Player`, called from each level's `onPlayer`); unlike
  JJ1, the player can jump off (the test applies only while not moving
  up). Extended: the platform is a JJ2 platform too (`platformBox`), as
  wide as JJ1's test reaches less the JJ2 hitbox, its top where JJ1 holds
  the feet; JJ2 carries the player up and down and sees it standing (no
  falling pose), JJ1's ride moves it along. Scaled, the test takes the
  frame as drawn. A rider stays on through a 4-pixel dip of the frame.
  SineMul/CosMul use the game's own sine table.
  Jazz² Resurrection does not load custom animation sets from scripts,
  so there the JJ2 stand-in enemies placed in the map stay.
- Water (level types 3..7, 0Bh): the level's water line, moving towards
  its target and bobbing by SineMul(0Fh, tick * 8) as in seg5:0292,
  through `jjSetWaterLevel`. JJ1's darkened rows below the line are left
  to JJ2's own water look. On death the water goes back to its start
  height (E17Eh).
- Water-level pickups (class 1Fh, in LEVEL0/1.014 and .038): no JJ2 event;
  the script spawns, animates and draws them, and touching one while the
  level has water sets the water's target (363Ch) to the pickup's height.
  A pickup is used up, as in JJ1 (reusable ones let an old pickup move
  Lagunicus' water back: a softlock). Not as JJ1: a death brings them all
  back with the water's start height. In JJ1, Dreempipes 2's drain pickup
  can be taken from the hidden bottom pipe after the shaft's pickups,
  leaving a dry shaft and a softlock.
  A shot presses one as a touch does (an invisible object per pickup
  takes the shot, onObjectHit). JJ1 takes the pickup's hit point instead.
  On a scaled map the tile's own copy of the pickup (JJ1 draws the
  sprite over it) is painted over with the background beside it, so the
  1x sprite shows alone.
  The touch is a rectangle test (the original tests the sprite), and the
  sound is JJ2's weapon pick-up. Without the script (Jazz2 Resurrection)
  they are not there.
- Palette parallax (level type 8): JJ1 shows an 8 x 8 block of colours
  80h..BFh through pixels of those colours, moving at 3/4 of the camera's
  speed by rewriting the palette each frame (seg6:0002). The pixels'
  colours encode their map position (80h + (y & 7) * 8 + (x & 7)), so the
  converter makes them transparent and puts the 8 x 8 block, tiled, in
  layer 8 at speed 0.75. Layer 5, at the main layer's speed, keeps the sky
  colour (7Fh) behind the tiles' clear pixels.
- Enemy and water-pickup sounds (JJ2+ script): each level names 32
  sound slots (sample names at DS:E4B2, playback rates at DS:DD6C), and a
  template's byte 15h is the slot played when its object is killed
  (seg5:369D, seg9:1442) or picked up. The converter reads the samples
  from the episode's SOUNDS.00e (the episode starting world 0, 3, 6, 9,
  12, 15, 30, 33, 36 or 50, followed along the level links; a negative
  directory offset is in SOUNDS.000), drops the 80-byte header some
  carry, and writes each (episode, name, rate) once as an 8-bit .wav
  (`<prefix>s<e>_<name>_<rate>.wav`). The script loads them with
  jjSampleLoad over JJ2's intro sounds (INTRO_BLOW and the 31 after it)
  and plays them at the object.
- Ripple overlays (behaviours 42 / 43; class 7 in LEVEL0/1.004): the
  original copies screen rows from above into a 32 x 16 block, recoloured
  into colours 20h / 30h. A script cannot read the screen, so the script
  draws a translucent 32 x 16 block of colour 28h / 38h in its place.

- Enemy shots (JJ2+ script): the level's 32 weapon records (DE4Ch) go
  into the script. Enemies with a shooting animation fire every obj[0Dh]
  frames (seg8:3D69), through FireWeapon (seg9:0D72): its modes, facing
  rules and gravity shots. The 16 bullets move as seg9:1442 moves
  enemy bullets, hurt the player, and burst at walls (tested one pixel
  in from the leading edge) into the weapon's
  effect animation with its sound. Two approximations: the hit test is the
  sprites' boxes (the original tests pixels), and mode-4 drift uses
  JJ2's player speed. Kind 4 projectiles spawn their actor.
  A shot enemy (class 0, 6 or kind 15h) dies in its own animation,
  obj[1Ch] facing left, obj[1Dh] right (seg9:1442); others burst.
  `tools/ascheck` compile-checks the generated scripts against the
  JJ2+ API (see below).

- Palette cycles (JJ2+ script), as seg6:0002 PaletteEffects: the 70h..7Eh
  cycles of every level (8 steps every second frame, seg1:371C's tables:
  4, 8 and 3 colours), their underwater twins F0h..FEh while the water
  line is in view, and the rotating 32-colour bands of types 8 (C0h),
  9 (A0h, C0h; 80h placed by the camera) and 10 (80h, A0h, C0h). Every
  cycled colour a level uses gets a JJ2 palette entry of its own, and the
  script rewrites those entries through jjPalette. The formulas were
  checked against the decompile's working palette (5CF8h) in a type 8, 9
  and 10 level. Type 11 (Lagunicus) fades colours 80h..EFh by the
  camera's depth below the water line (k = FFh - depth / 2, black from
  1FEh): its sky rows. The conversion has both looks: the levels as
  named are light (no fade), copies named <level>d are dark (`JJ1_DARK`,
  `jj1Dark`). JJ2's darkness (jjPLAYER::lighting) follows JJ1's k, so
  the player's light stays as a spotlight. Extended leaves the cycled
  colours' entries (JJ1_SLOT, JJ1's F0h..FEh under water) out of the
  darkness: they glow in the dark as in JJ1, with no light sources (plain
  JJ2+ darkens them too).
  Their episode gets a dark version (<episode>d, "(Dark)") made of copies
  up to the last dark level, then the shared levels; so does the
  planet's episode. JJ2's view is taller: its middle stands for JJ1's.

- Bosses (JJ2+ script): class 8 objects are script enemies (stand-in
  turtle, made the JJ2 boss so its energy bar shows). Behaviours 41, 44,
  46, 48, 49, 52, 59, 60, 61, 62 and 63 are translated from seg8, with the
  actors they spawn (seg9:01C2 / seg8:2DA0) and the falling debris
  (seg9:045C). A hit flashes the boss. The last hit starts the dying
  sequence (seg8:3D69): 7Eh page frames of blinking, sparks and falling,
  then the boss's sound and the level's end (jjNxt in place of the score
  screen). Boss 48's hits only clear its guard while it still carries
  things. Approximations: no screen shake (JJ2's camera follows the
  player); the pulls of 46 and 62 move the player a pixel a frame; the
  machine boss (60) ends with the generic dying sequence, not its own;
  spawned actors keep their template in obj[14h] (the original puts the
  slot number there). The behaviours only spawned children use are in
  too: 47 (roller), 50 (bouncing shell), 51 (the egg boss 48 carries:
  falls, hatches, follows and then circles the boss) and 58 (bubble);
  42/43 (a special draw mode) draw normally. Behaviours 51 and 58 spread
  their copies by slot number; the JJ2 object number stands in for it.
  Played in Jazz² Resurrection Extended with scripted input: all nine
  bosses show the boss bar and take hits; w20 and w39 were beaten to the
  level's end.
- Score items become JJ2 food from a table of 14 food events (JJ2's
  event numbers between the foods hold other objects: 0x97 is the Queen
  boss).
- Springs (object classes 1Dh and 2Bh, 879 in hhp94) become JJ2
  red/green/blue springs by the height of the JJ1 bounce (template byte 8
  is the impulse; the rise is 2 * sum(min(i, 12) + 1) px). The script runs
  the JJ1 springs: it pushes the player to the JJ1 height, holding the
  push for rises above what jjPLAYER.spring() gives (630 px). Class 1Dh
  springs with byte 1Bh = 1 go after one use. Plain Resurrection, without
  the script, drops floating springs to the ground.
- Jump pickups (class 5, 96 in hhp94; they were gems) are run by the
  script on a silver-coin stand-in: score, sound and jjPLAYER.jumpStrength
  one stronger until the player dies, as JJ1's ApplyPickup.
- Harmless objects (class 7, about 1300 in hhp94; they were left out)
  are run by the script on a moth stand-in: drawn and moving as in JJ1,
  neither hurting nor shootable. Those with hit points below 0 are left
  out: JJ1 counts them as touching and clears them at once.
- Template byte 14h is set to the template's number, as JJ1's level init
  does (the file's byte is stale in some levels).
- Platforms (class 6, about 280 in hhp94; they were not placed) are run
  and ridden by the script on a moth stand-in. Those with hit points can
  be shot.
- The hurt-blink pickup (class 1, 140; left out before) is run by the
  script on a silver coin: score, sound, and the blink (E204h) for obj[16h]
  seconds as a negative jjPLAYER.invincibility, with obj[15h] played as
  the warning at 2 and 1 seconds left.
- Shields (class 33, 40; they were airboards, and class 36, 28; they were
  blaster power-ups): boxes to shoot, on a silver coin. A shot box gives
  its shield at once, as JJ1 counts its hit points of 9Dh as touching.
  The two-ball shield takes one hit, the four-ball one four; while not
  blinking an enemy touched loses a hit point a frame, does not hurt and
  takes a ball when it dies; enemy shots take a ball and start the blink
  (seg9:0056). The balls turn on JJ1's circle table (DS:05D8) with the
  animations the level header names (E454h, E20Eh). Left out: the bird
  goes before the shields in JJ1, after them here; JJ2's own hurts
  (spikes) skip the shields; the balls ignore the push back (E46Ch).
  Extended: a two-ball shield taken on a worn four-ball one gives it two
  balls back, up to four (JJ1 drops it, the four-ball one goes first).
- Airboard pickups (class 35) are JJ2 airboards; class 38 takes the
  airboard away (the script; JJ1's falling board is not drawn).
- Cells that hurt (map value 7Eh, 1648 in hhp94; they did nothing): the
  script tests them as seg5:4AF6 does, four points of the player against
  the hazard cells, and hurts through the shields. It runs even where the
  JJ1 animations did not load. Cells of value 7Ah (3420), which the player
  rises through (3618h / 3642h), are JJ2's one-way event, except where
  less than 30 pixels of room are over the cell's mask (after the
  headroom pass): a JJ2 player that rises into the tile there stops
  inside it and is stuck (LEVEL0.003). The log lists per level how many
  are one way and which stay solid. The actors test JJ1's mask on them
  (JJ2's mask test takes one-way tiles as empty).
  Cells with a checkerboard mask (Raneforus' ropes) are one way too:
  JJ1 blocks only where both probes are solid, which a checkerboard never
  is going up.
- The player starts where JJ1 puts him (E184h = x * 32, E188h = y * 32 +
  2 of the start cell; JJ2 places him 12 pixels left and 20 higher), so a
  start under a hazard does not hurt. JJ1's E188h is JJ2's yPos less 10
  (measured at rest in both games; it was taken as 13h before).
- Class 0 objects without hit points are collected for their score
  (seg5:369D's default): food. Every object class in hhp94 and Holiday
  Hare '95 is now converted.
- Currents (seg5:5d30): cells of behaviour 25h / 26h (tubes, 1775 in
  hhp94), class 20h (wind, 1422) and class 1Ch (belts, 255) push the
  player by template bytes 8 (x) and 16h / 17h (y). They were front
  tiles only, and 20h / 1Ch cells were food. Forced speeds (byte 18h)
  are JJ2 tubes at JJ1's speeds (x at most 10, up 13, down 9 pixels a
  frame; 6 up with jump held is not done), without the axis that points
  into a solid cell (JJ1 pushes the rider into the pipe wall to no
  effect and he falls on; a JJ2 tube holds him). Class 1Ch are belts, class 20h wind.
  Belts are JJ2 wind (read at the player's box, as JJ1's belt cells sit in
  his own row) at speed x / 8: JJ2's belt is read under his feet, so it
  never ran, and scaled it pushed at JJ1's raw speed (35 px a frame).
  Rising class 20h cells are left out: JJ2's float-up pins the player
  at the top of the column and JJ1's way out there is often too low for
  him (LEVEL0.003 lost half its area with it). The pipe ways out of LEVEL0.001 / LEVEL1.001 work again.
  A neighbour that is more tube counts as open: pipe tiles carry the
  pipe's walls in their masks, so only a pipe's last cell pushed before
  (LEVEL0.017's pipes were dead most of their length). A free corner
  cell that a tube runs into, with one tube running on out of its side,
  gets that tube (LEVEL0.001 (127,1): JJ2 stopped the player there).
  Funnels (LEVEL0.005, LEVEL1.005): tubes either side of up to 4 free
  cells push in and up; JJ1's box touches both sides, so the pushes across
  cancel and he rises up the middle. The middle cells get the push up
  (the top row's from the row below), pickups stay. A two-wide lift whose
  halves push apart, one into its wall, gets the open side's push on both
  halves. A tube across with solid in its middle (pixels 12..19, rows
  8..23) is left out: JJ2 holds the rider there and he could not leave.
  JJ1's steering against wind (seg5:7B9E) is JJ2's own.
- Touches (pickups, springs) are seg4:3beb's sprite test: the frame at
  its offsets and its linked parts against the player's box, 6 columns
  from E186h + 1 and 34 pixels from E188h (measured; it was 8 x 20h from
  E186h). Level init's sprite FEh (8 x 20h, no pixels) is the frame of
  invisible springs (class 1Dh, behaviour 1Ah); it was 1 x 1, so the
  spring under LEVEL1.001's first pipe never threw.

## Not yet converted

- The bosses' fine details (see Bosses above).
- The knock-off when a rising platform pushes the player into a ceiling
  is approximated (a push back and 0Dh pixels down; no stun or sound).
- Other sounds the actor code plays itself (for example behaviour 34's
  leap) and the player's sounds (JJ2's own play instead).
- Areas the playbot cannot reach yet in some levels (w07l0, w07l1, w07l2,
  w31l0); the falling boards (class 38h) look wrong; shields against
  non-hazard hurts; where the player is put back after a death.
- Deaths roll back as in Jazz2 Resurrection, not as in JJ1: what was
  killed or taken since the level start comes back (the checkpoint sign
  only moves the restart point), and so do shot and stomped blocks.
  JJ1 brings nothing back. On scaled levels the cells two boss actors
  change (seg8 behaviours at jj1SetCell's other callers) stay changed.
- Side contact with spikes: JJ1's overlap with a wall depends on the
  speed it hit at; the script takes half the last speed (seg5:7D09).
- JJ2 events have easy-only and hard-only; JJ1's other difficulty rules
  (medium and up, medium only, easy or medium) are applied by the
  script at level load (JJ1_RULES).

`tools/ascheck/`: a compile-only checker for the level scripts. `gen.py`
turns Jazz2 Resurrection's LevelScriptLoader.cpp into `api.cpp` (the
JJ2+ API registered against dummies); build it with `check.cpp`, the
AngelScript SDK and its add-ons, then `ascheck OUT/*.j2as`.

`tools/render.py LEVEL.j2l OUT.png X Y W H` renders a converted level from the
files alone, as a check.
