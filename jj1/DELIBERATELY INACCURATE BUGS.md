# Deliberately inaccurate bugs

Bugs of the original JAZZ.EXE (v1.3) that this port can fix on purpose. With a fix on, the port does **not** behave like the original there, so that difference is intended.

All fixes are behind one setting, **off by default**, so that the port plays exactly like the original: setup > Gameplay > Fix Original Bugs, `fix_bugs` in the configuration file, or `--fix-bugs`. In the source it is `FIX_BUGS` in `src/final/port/game.rs`.

When a bug is fixed, add it here in the same change: what happened, what happens now, and where.

| Original behaviour | With the fix | Where |
|---|---|---|
| Killing a boss with TNT started its dying countdown at 0. The countdown wrapped around, so the level ended only after about 31 minutes. | The boss dies as if shot, and the level ends after about 250 frames. | `screen_bomb` (original code: segment 5, 2CF9h), `src/final/port/game.rs` |
| Dreempipes 2 (LEVEL1.014): from the hidden pipe at the bottom you can swim up into column 37 and take the drain pickup at cell (37,53) from below. After the shaft at column 95 has been climbed, its pickups are used up, so the drained shaft cannot be climbed again and the level cannot be finished. | The top of the bottom pipe is closed to a player rising into column 37. Going down that column, and the rest of the pipe, are unchanged. | `drain_gate` in `src/final/port/gameplay.rs` |

The bugs fixed in the JJ2 engine are listed next to its sources, in `jj2/jazz2-resurrection-extended` and `jj2/jazz2-extended-rs`.
