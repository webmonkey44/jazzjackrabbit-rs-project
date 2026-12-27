/**
 *
 * @file main.cpp
 *
 * winjazz64-sim: headless runner for WinJazz64's JJ1 level simulation.
 * Added 2026-12-27. GNU General Public License, version 2.0.
 *
 *   winjazz64-sim GAME_DIR LEVELn.www DIFFICULTY SCRIPT TRACE.csv
 *   winjazz64-sim GAME_DIR --macro MACRO.n TRACE.csv
 *
 */

#define EXTERN

#include "WinJazz64.h"
#include "io/file.h"
#include "io/log.h"
#include "util.h"
#include "jj1/sim/jj1sim.h"

#include <cstdio>
#include <cstdlib>
#include <cstring>

int main (int argc, char** argv) {

	if (argc < 5) {
		fprintf(stderr, "usage: %s GAME_DIR LEVELn.www DIFFICULTY SCRIPT TRACE.csv\n"
			"       %s GAME_DIR --macro MACRO.n TRACE.csv\n", argv[0], argv[0]);
		return 2;
	}
	gamePaths.add(createString(argv[1]), PATH_TYPE_GAME);
	int r;
	if (!strcmp(argv[2], "--macro")) r = jj1::Sim::traceMacro(argv[3], argv[4]);
	else {
		if (argc < 6) return 2;
		r = jj1::Sim::runScript(argv[2], atoi(argv[3]), argv[4], argv[5]);
	}
	if (r < 0) fprintf(stderr, "error %d\n", r);
	return r < 0 ? 1 : 0;

}
