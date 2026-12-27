
/**
 *
 * @file jj1simtrace.cpp
 *
 * Part of WinJazz64, a fork by Pleban of OpenJazz by AJ Thomson (AlisterT)
 *
 * @par Licence:
 * Copyright (c) 2026 OpenJazz contributors
 *
 * OpenJazz is distributed under the terms of
 * the GNU General Public License, version 2.0
 *
 * @par Description:
 * Writes what happens in the level simulation to a file, to be compared with what happens in the original game.
 *
 */


#include "jj1sim.h"

#include "jj1/bonuslevel/jj1bonussim.h"

#include "io/file.h"
#include "types.h"
#include "util.h"

#include <cstdio>
#include <memory>


namespace jj1 {

/**
 * Play recorded input, and write a table of the simulation's state after every pass.
 *
 * @param macroFileName Name of the recording, which has the format of the MACRO.n files
 * @param traceFileName Name of the CSV file to create. The columns are named after variables of the original.
 *
 * @return Error code
 */
int Sim::traceMacro (const char* macroFileName, const char* traceFileName) {

	constexpr int HEADER = 8;

	uint8_t data[HEADER + 1024];

	FILE* file = fopen(macroFileName, "rb");

	if (!file) return E_FILE;

	const int length = static_cast<int>(fread(data, 1, sizeof(data), file)) - HEADER;

	fclose(file);

	if (length < 0) return E_FILE;

	const int bonusMap = data[0] | (data[1] << 8);

	if (bonusMap != NO_BONUS) return BonusSim::traceMacro(data + HEADER, length, bonusMap, data[6] & 3, traceFileName);

	auto simulation = std::make_unique<Sim>(); // Too large for the stack of some devices
	Sim& sim = *simulation;

	sim.newGame();
	sim.difficulty = data[6] & 3;
	sim.randomSeed = 0xF2DB0F9D; // As left behind by the snow in the original's menu

	std::unique_ptr<char[]> levelFile(createFileName("LEVEL", data[2], data[4] | (data[5] << 8)));

	// Match JJ1DemoLevel: initial spawns must also use the recorded demo phase.
	sim.startMacro(data + HEADER, length, -1);
	const int error = sim.startLevel(levelFile.get(), PATH_TYPE_GAME);

	if (error < 0) return error;

	file = fopen(traceFileName, "w");

	if (!file) return E_FILE;

	fputs("GameTick,PlayerX,PlayerY,HeroSpeedX,HeroSpeedY,PlayerVy,ScrollX,ScrollY,PlayerEnergy,LivesLeft,ShieldHits,"
		"JumpPower,FlyMode,WaterLevel,IdleTimer,DeathTimer,HurtTimer,InvincibleTime,BossEnergy,BossDeathTimer,"
		"PlayerFrame,BirdState,BirdX,BirdY,ItemsCollected,EnemiesKilled,MacroPos,FrameParity,HeroAnim,FacingRight,"
		"FeetFree,HeadFree,Weapon,LevelEndTimer,PlayerScore,RandSeed,CamMode,PlatformActor,PlatformDX,PlatformDY,"
		"OnPlatform,SlideMode,Ammo,Actors,Shots\n", file);

	while (!sim.isOver()) {

		sim.pass(Controls());
		sim.traceState(file);

	}

	fclose(file);

	return E_NONE;

}


/**
 * Write the state as a line of CSV.
 */
void Sim::traceState (FILE* file) const {

	const int32_t state[] = {tick, playerX, playerY, speedX, speedY, jumpSpeed, static_cast<int16_t>(scrollX), scrollY,
		energy, lives, shieldHits, jumpPower, flyMode, waterLevel, idleTimer, deathTimer, hurtTimer, invincibleTime,
		bossEnergy, bossDeathTimer, playerFrame, birds[0].state, birds[0].x, birds[0].y, itemsCollected, enemiesKilled, macroPos,
		frameParity, heroAnim, facingRight, feetFree, headFree, weapon, levelEndTimer, score};

	for (int32_t value: state) fprintf(file, "%d,", value);

	fprintf(file, "%u,%d,%d,%d,%d,%d,%d,", randomSeed, cameraMode, platformActor, platformDX, platformDY, onPlatform,
		level.slideMode);

	for (uint16_t count: ammo) fprintf(file, "%d ", count);

	fputc(',', file);

	for (const Actor& actor: actors) {

		if (actorUsed[slot(actor)]) fprintf(file, "%d:%d:%d:%d:%d:%d:%d:%d ", slot(actor), actor.kind, actor.eventNo,
			actor.x, actor.y, actor.hitPoints, actor.facing, actor.animFrame);

	}

	fputc(',', file);

	for (const Shot& shot: shots) {

		if (shot.sprite != 0) fprintf(file, "%d:%d:%d:%d:%d:%d:%d ", static_cast<int>(&shot - shots), shot.x, shot.y,
			shot.speedX, shot.speedY, shot.sprite, shot.tag);

	}

	fputc('\n', file);

}

} // namespace jj1
