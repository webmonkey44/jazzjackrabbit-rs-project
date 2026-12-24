# Mods

Each folder in `mods/` is one mod. Turn mods on and off in `jazz --setup`, under Mods.
They are saved as `mods = a,b` in `save/jazz.cfg`.

    mods/<id>/mod.cfg       name = ..., description = ...
    mods/<id>/files/        files here replace the game's files (LEVEL0.000, SPRITES.003, *.PSM ...)
    mods/<id>/script.rhai   optional script (Rhai language)

Script hooks: `on_start()`, `on_frame(n)` (once per game-logic frame), `on_level(world, level)`.
Script API: `get(name)` and `set(name, v)` for named variables (`score`, `level_time`, with more as
the decompilation names them), `peek8/16/32(off)` and `poke8/16/32(off, v)` on the game's data
segment, and `log(text)`.

Mods change the game, so the fidelity tests (tools/regress.sh, tools/levels.sh) always run with mods off.
