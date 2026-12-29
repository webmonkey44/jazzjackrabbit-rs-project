/**
 *
 * @file jj1simscript.cpp
 *
 * Part of winjazz64-sim, a headless tool built from WinJazz64's JJ1 level
 * simulation (OpenJazz fidelity branch). Added 2026-12-27.
 *
 * @par Licence:
 * OpenJazz is distributed under the terms of
 * the GNU General Public License, version 2.0
 *
 * @par Description:
 * Runs a level with scripted input and warps, and writes the state after
 * every pass (traceState) as CSV, for studies of how levels play.
 *
 * Script lines (passes count from 0, the first pass after the start):
 *   w PASS X Y          warp the player (pixels); stops it, clears hurt
 *                       state, full energy
 *   k FROM TO KEYS      hold keys (comma list: left,right,up,down,jump,fire)
 *                       for passes FROM..TO inclusive
 *   n PASSES            how many passes to run (default 600)
 *   a 0                 no actors (none start; those from the start are
 *                       removed at pass 0)
 *
 */


#include "jj1sim.h"

#include "io/file.h"
#include "WinJazz64.h"

#include <cstdio>
#include <cstring>
#include <memory>
#include <vector>


namespace jj1 {

namespace {

struct Span { int from, to; Controls c; };
struct Warp { int pass, x, y; };

}

int Sim::runScript (const char* levelFile, int difficulty, const char* scriptFile, const char* traceFileName) {

	std::vector<Span> spans;
	std::vector<Warp> warps;
	int passes = 600;
	bool actors = true;

	FILE* in = fopen(scriptFile, "r");
	if (!in) return E_FILE;
	char line[256];
	while (fgets(line, sizeof(line), in)) {
		int a, b, c;
		char keys[200];
		if (sscanf(line, "w %d %d %d", &a, &b, &c) == 3) warps.push_back({a, b, c});
		else if (sscanf(line, "k %d %d %199s", &a, &b, keys) == 3) {
			Span s{a, b, Controls()};
			for (char* t = strtok(keys, ","); t; t = strtok(nullptr, ",")) {
				if (!strcmp(t, "left")) s.c.left = true;
				else if (!strcmp(t, "right")) s.c.right = true;
				else if (!strcmp(t, "up")) s.c.up = true;
				else if (!strcmp(t, "down")) s.c.down = true;
				else if (!strcmp(t, "jump")) s.c.jump = true;
				else if (!strcmp(t, "fire")) s.c.fire = true;
			}
			spans.push_back(s);
		} else if (sscanf(line, "n %d", &a) == 1) passes = a;
		else if (sscanf(line, "a %d", &a) == 1) actors = a != 0;
	}
	fclose(in);

	auto simulation = std::make_unique<Sim>();
	Sim& sim = *simulation;
	sim.newGame();
	sim.difficulty = difficulty;
	sim.randomSeed = 0xF2DB0F9D; // As left behind by the snow in the original's menu
	sim.noActors = !actors;
	const int error = sim.startLevel(levelFile, PATH_TYPE_GAME);
	if (error < 0) return error;
	if (!actors) for (bool& u: sim.actorUsed) u = false;

	FILE* file = fopen(traceFileName, "w");
	if (!file) return E_FILE;
	fputs("GameTick,PlayerX,PlayerY,HeroSpeedX,HeroSpeedY,PlayerVy,ScrollX,ScrollY,PlayerEnergy,LivesLeft,ShieldHits,"
		"JumpPower,FlyMode,WaterLevel,IdleTimer,DeathTimer,HurtTimer,InvincibleTime,BossEnergy,BossDeathTimer,"
		"PlayerFrame,BirdState,BirdX,BirdY,ItemsCollected,EnemiesKilled,MacroPos,FrameParity,HeroAnim,FacingRight,"
		"FeetFree,HeadFree,Weapon,LevelEndTimer,PlayerScore,RandSeed,CamMode,PlatformActor,PlatformDX,PlatformDY,"
		"OnPlatform,SlideMode,Ammo,Actors,Shots\n", file);

	for (int p = 0; p < passes && !sim.isOver(); p++) {
		for (const Warp& w: warps) {
			if (w.pass != p) continue;
			sim.playerX = w.x;
			sim.playerCol = w.x >> 2;
			sim.playerY = w.y;
			sim.speedX = sim.speedY = 0;
			sim.jumpSpeed = 0;
			sim.hurtTimer = 0;
			sim.invincibleTime = 0;
			sim.knockedBack = sim.hurt = false;
			sim.energy = sim.maxEnergy;
		}
		Controls c;
		for (const Span& s: spans) {
			if (p < s.from || p > s.to) continue;
			c.left |= s.c.left; c.right |= s.c.right; c.up |= s.c.up; c.down |= s.c.down;
			c.jump |= s.c.jump; c.fire |= s.c.fire;
		}
		sim.pass(c);
		sim.traceState(file);
	}
	fclose(file);
	return E_NONE;

}

} // namespace jj1
