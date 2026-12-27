winjazz64-sim
=============

A headless runner for the JJ1 level simulation of WinJazz64
(https://github.com/pleban21/WinJazz64), itself a fork of the OpenJazz
fidelity branch by missingno7. Used by tools/jj1study as a fast second
reference for how JJ1 levels play.

Licence: GNU GPL version 2 (COPYING). This folder is a separate program;
nothing else in this project links it. See licenses.txt for the authors
and for miniz (ext/miniz).

Changes from WinJazz64 (2026-12-27):
- io/file.*: image and palette loaders left out with JJ1SIM_ONLY (no SDL).
- jj1/sim/jj1sim.h: declares Sim::runScript.
- jj1/sim/jj1simscript.cpp, main.cpp: new; the script runner.

Build (C++17, no other libraries):

	make            # binary in ~/.cache/jazz4sdl/winjazz64-sim
	make OUT=dir

Use:

	winjazz64-sim GAME_DIR LEVEL1.016 DIFFICULTY SCRIPT TRACE.csv
	winjazz64-sim GAME_DIR --macro MACRO.n TRACE.csv

Script lines (passes count from 0):

	w PASS X Y        warp the player (pixels): stop, clear hurt, full energy
	k FROM TO KEYS    hold keys FROM..TO: left,right,up,down,jump,fire
	n PASSES          passes to run (default 600)

The trace has one CSV line per pass (columns named after the original's
variables, then actors slot:kind:event:x:y:hp:facing:frame and shots).
The game files are not included; use your own copy.
