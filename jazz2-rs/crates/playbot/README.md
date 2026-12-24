# playbot

A bot that learns how levels are played and reports what is broken in them:
crashes, players stuck in walls or out of the level, the exit, and the open
areas it never reached. It plays the headless, deterministic engine on many
threads; how it explores and learns is described at the top of src/main.rs.

`model.txt` is the trained model (snapshot of 2026-12-25, about 71 million
updates): trained on the JJ2 campaign levels and on Jazz 1 (the original,
run through the JJ1 port), then used on the converted Jazz 1 levels. It is
a plain text table, per local situation (the tiles around the player, on
the ground or not), of a preference for each move.

    playbot --dir GAME_DIR --out OUT --model crates/playbot/model.txt \
            --threads 4 --seconds 900 prince/01_castle1

Without `--model` it starts from OUT/model.txt (a new, untrained one when
missing). Training writes back to the model file, so copy it first to keep
this one. Reports go to OUT/reports.jsonl, with an input script that
reproduces each problem: `jazz2-rs --headless --input FILE EPISODE/LEVEL`.
