# The JJ1 level simulation

`src/jj1/sim` contains the rules of Jazz Jackrabbit 1 levels: a native reimplementation of what DOS version 1.3 does,
derived from a reconstruction of its source code. It reproduces the original pass for pass, including the random numbers.

## Structure

| File | Contents |
|---|---|
| `jj1leveldata` | `LevelData`: the level file, its sprites and tables |
| `jj1sim` | `Sim`: levels, passes, time, camera, status panel numbers, messages, tally |
| `jj1simhero` | The player: input, movement, injury, pickups, bird, shields |
| `jj1simactors` | Enemies, platforms, bridges, scenery: everything made by map events |
| `jj1simbosses` | Bosses |
| `jj1simshots` | Animations, collisions, shots, debris, explosions |
| `jj1simtrace` | Playing a recording without display, for comparisons with the original |

`Sim` knows nothing about SDL, real time, drawing or sound. Whoever uses it calls `pass()` `PASS_RATE` times per second,
implements `SimOutput` (sounds, fades), and draws what `Sim`'s public members describe, above all `drawQueue`. Drawing must
not change the simulation, and nothing may change the simulation but `pass()` and the functions for starting levels.

## Conventions

- One *pass* is one frame of the original's display, 25175000 / (800 * 527) = 59.7 per second. All times and speeds are in
  passes, except for the remaining time, which is measured by a 70 Hz clock and 69 ticks of it per "second". That clock
  is derived from the passes.
- At turbo difficulty there are 70.09 passes per second, because the original's display then has fewer lines.
- Positions of sprites are in *columns* (4 pixels) horizontally and in pixels vertically. The player and the camera are
  positioned in pixels.
- Variables have the original's width and signedness where values can wrap or be truncated. Sines are rounded down.
- `random()` is the original's generator. The number of calls and their order are part of the rules, so even things like
  the sparkling weapon icon are part of the simulation.
- `frameParity` decides in which of two passes many things happen. It alternates, except for passes in which the original's
  view wraps around in video memory. That depends on the camera, so the camera belongs to the simulation, and its view is
  always 320 pixels wide. A wider display merely shows more.
- `Sim` is used for a whole game, because some of its state survives from one level to the next.
- Data read from the level file has the file's layout. Bad references within it lead to harmless defaults.

## Bonus stages

`BonusSim` and `JJ1BonusView` do the same for bonus stages, which have nothing in common with levels except for the sine
table, the input and the way output is announced. As in the original, a stage is drawn on two screens in turn, because some
things that are visible for a moment (the message leaving the view, objects in front of the sky) result from that. The
original draws at its own pace, so a picture it displays may be incomplete. Here, all of it is drawn in every pass.

An episode has got three stages. The next one is remembered by the simulation of the levels, as `bonusMap`.

## Scenes

`JJ1Scene` plays a script as the original does: it reads the file while it is shown, so commands take effect in their
order, and animations are read frame by frame. Commands which no scene of any version contains, and the transitions that
go with them, are left out. `JJ1Planet` is the approach to a planet. Both draw to a `JJ1Movie`, a picture of the original's
size that is shown 70 times per second.

## Views

`JJ1LevelView` and `JJ1BonusView` draw what a simulation describes, once per pass, using the original's palette effects and
order. `src/jj1/level/jj1levelpanel` is the status panel. Views keep state of their own only for what is visible (palette
animations, fades), and the simulations never ask them anything.

## Sound

There are four voices, which are used in turn, whatever is playing. Where a sound comes from determines its panning. Each
episode may have its own `SOUNDS.00n`: an offset below zero in it refers to a sound in `SOUNDS.000`. Music slows down and
speeds up with the tempo of the song, and music and sounds fade while a level ends.

## Compatibility decisions

Reproduced, because players notice: enemies' reappearance depending on distance and number of actors, the actor limit and
its slots, the first 47 of 48 actors only being removed after a death, shots hitting the first actor once more when they
leave the view, hit effects chosen by the victim's kind, warps that count their score in every pass of contact, shields
that hurt enemies, platforms tested before their frame is limited, ice that only slides in one mode, negative time bonuses
that are shown but not paid.

Not reproduced: crashes and memory corruption (a 17th destructible tile in the view, more than 32 planks, broken links of
animations), timing that depends on the speed of the computer or the disk, and effects that only a keyboard driver had
(one-shot keys act when pressed).

Different on purpose:
- A loaded game shows the number of worlds that has been saved. The original adds one, unless the same world was being
  played already.
- The original's detail setting is replaced by OpenJazz's setup options.
- Two setup options change the rules, and are off by default. With "extra items: leave", pickups that would be of no use
  can be neither taken nor shot (what has been shot is taken from any distance, so it could not be left). With
  "bird limit: four", the player can have more birds. The last one gets hit first.
- Keys which the player uses to control the game don't save, load, or change the volume at the same time.
- Bonus stages that are missing are skipped.
- In the menus, snow goes on falling when another difficulty or episode is chosen. The original starts it anew.
- Starting a new game asks for the kind of game (alone or over the network) first.
- Turbo difficulty is faster in every level. In the original, the first level of a world has got the normal speed after the
  approach to its planet, and a loaded game keeps the speed of the game before it.

Saved games and `HISCORES` have the original's format. As in the original, a loaded level starts from its beginning, with
three lives and no score, and leaving a bonus stage does not end the game.

## Verification

`OpenJazz --macro <recording> --trace <file> <game directory>` plays a recording in the format of the original's `MACRO.n`
files and writes the state after every pass as CSV. The columns carry the names of the original's variables. Recordings made
with the original, 78 levels and some special situations, are the reference: every column of every pass has to agree.

Pictures have been compared, too: at the same pass of the same recording, views of levels match those of the original except
for one or two pixels at the water's surface in some levels.

The same goes for recordings of bonus stages, of which there are nine. Their score and random seed never change, and are
left out.
