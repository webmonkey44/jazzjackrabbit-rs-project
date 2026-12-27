/**
 *
 * @file jj1bonussim.cpp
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
 * What happens in a JJ1 bonus stage, exactly as in the original.
 *
 */


#include "jj1bonussim.h"

#include "io/file.h"
#include "util.h"

#include <algorithm>
#include <cstring>
#include <memory>


namespace jj1 {

namespace {

constexpr int GROUND = 600; ///< Value of floorDiv on the floor
constexpr int NEAR_GROUND = 530;
constexpr int HIGHEST = 400;

constexpr int RUN_SPEED = 10;
constexpr int DASH_SPEED = 20;
constexpr int BUMP_SPEED = 12; ///< Running faster than this into a wall hurts
constexpr int DASH_TIME = 60;
constexpr int LANDED = 8; ///< Value of floorDivSpeed at the end of a jump

constexpr int MAP_MASK = 0xFFFFFF;
constexpr size_t MAX_ITEMS = 128;

// Ticks of the original's clock per pass
constexpr int64_t CLOCK_RATE = 503044688;
constexpr int64_t CLOCK_PASS = 429107875;

enum Sound { SOUND_JUMP = 1, SOUND_BRAKE = 2, SOUND_TIME_UP = 4 };

enum Floor { FLOOR_PLAIN, FLOOR_WALL, FLOOR_LOW_WALL, FLOOR_ROUGH, FLOOR_SPRING, FLOOR_TURNTABLE };

enum EventKind { EVENT_SCENERY = 0, EVENT_TIME = 1, EVENT_GEM = 2, EVENT_EXIT = 7, EVENT_BUMPER = 8 };

int16_t wrap (int value) {

	return static_cast<int16_t>(value);

}

} // namespace


/**
 * Create a bonus stage.
 *
 * @param mapNo Number of the bonus stage
 * @param newDifficulty Difficulty
 */
BonusSim::BonusSim (int mapNo, int newDifficulty) : difficulty(newDifficulty) {

	std::unique_ptr<char[]> fileName(createFileName("BONUSMAP", mapNo));
	File file(fileName.get(), PATH_TYPE_GAME);

	file.seek(10 * 9, true);
	std::unique_ptr<char[]> tilesName(file.loadTerminatedString(8));

	file.seek(9 + 13);
	std::unique_ptr<char[]> musicName(file.loadTerminatedString(12));
	music = musicName.get();

	if (file.read(anims, sizeof(AnimDef), 32) != 32) throw E_FILE;

	// Names of the animations
	file.seek(32 * 16);

	// The map starts at row and column 64, and repeats itself. Its final tile is missing.

	constexpr int MAP_SIZE = (256 * 256) - 1;

	std::unique_ptr<uint8_t[]> data(file.loadRLE(MAP_SIZE));

	mapTiles.fill(0);
	for (int i = 0; i < MAP_SIZE; i++) mapTiles[(i + (64 * 256) + 64) & 0xFFFF] = data[i];

	data.reset(file.loadRLE(EVENTS * 16));

	for (int i = 0; i < EVENTS; i++) {

		const uint8_t* event = data.get() + (i * 16);

		events[i] = {event[4], event[5], event[6], event[7], event[11], event[13]};

	}

	data.reset(file.loadRLE(MAP_SIZE));

	mapEvents.fill(0);
	for (int i = 0; i < MAP_SIZE; i++) mapEvents[(i + (64 * 256) + 64) & 0xFFFF] = data[i];

	for (uint16_t& rate: soundRates) rate = file.loadShort();

	for (std::string& sound: sounds) {

		std::unique_ptr<char[]> name(file.loadTerminatedString(8));
		sound = name.get();

	}

	if (file.loadShort() != 0xFFFF) throw E_FILE;

	timeLeft = file.loadShort();
	gemsGoal = file.loadShort();
	camX = ((file.loadShort() << 16) + (61 << 16) - 0x8000) & MAP_MASK;
	camY = ((file.loadShort() << 16) + (61 << 16) - 0x8000) & MAP_MASK;

	fileName.reset(createFileName(tilesName.get(), 0));
	File tiles(fileName.get(), PATH_TYPE_GAME);

	// Only part of the picture is visible
	data.reset(tiles.loadRLE(PANORAMA_WIDTH * 32));
	memcpy(panorama.data(), data.get(), panorama.size());

	data.reset(tiles.loadRLE(palette.size()));
	memcpy(palette.data(), data.get(), palette.size());

	data.reset(tiles.loadRLE(320 * 200));
	tilePixels.fill(0);
	memcpy(tilePixels.data(), data.get(), 320 * 200);

	floorDiv = GROUND;
	frameParity = 1;
	animate();

}


/**
 * Play recorded input.
 *
 * @param data Recording, with a byte for every fourth pass
 * @param length Length of the recording
 */
void BonusSim::startMacro (const uint8_t* data, int length) {

	macro.assign(data, data + length);
	macroPlaying = true;

}


/**
 * Get what the recording says about the current pass.
 */
void BonusSim::readMacro () {

	const uint8_t input = (macroPos < static_cast<int>(macro.size()))? macro[macroPos]: +MACRO_END;

	macroPos++;

	joyX = (input & 3) - 1;
	joyY = ((input >> 2) & 3) - 1;
	joyRun = input & MACRO_FIRE;
	joyJump = input & MACRO_JUMP;

	if (input & MACRO_END) {

		macroPlaying = false;
		levelEndTimer = 1;
		result = BONUS_DEMO_OVER;
		output->fadeTo(63, 0, 0, 0);

	}

}


/**
 * Do what the player wants.
 *
 * @param controls The player's input
 */
void BonusSim::applyControls (const Controls& controls) {

	bool up = controls.up;

	if (macroPlaying && ((tick & 3) == 0)) readMacro();

	if (levelEndTimer > 0) {

		joyX = joyY = 0;
		joyRun = joyJump = false;
		dashTimer = 0;

		return;

	}

	// Turn

	if ((controls.left || (joyX == -1)) && (bumpAnim == 0)) {

		idleTimer = 0;

		if (joyX != -1) {

			if (turnSpeed > -5) turnSpeed -= frameParity;

		} else if ((turnSpeed > -4) && ((tick & 3) == 0)) turnSpeed--;

	} else if (!controls.right && (joyX != 1) && (turnSpeed < 0)) turnSpeed++;

	if ((controls.right || (joyX == 1)) && (bumpAnim == 0)) {

		idleTimer = 0;

		if (joyX != 1) {

			if (turnSpeed < 5) turnSpeed += frameParity;

		} else if ((turnSpeed < 4) && ((tick & 3) == 0)) turnSpeed++;

	} else if (!controls.left && (joyX != -1) && (turnSpeed > 0)) turnSpeed -= frameParity;

	// Run

	if (controls.fire && (bumpAnim == 0)) {

		idleTimer = 0;
		dashTimer = DASH_TIME;

	}

	tapTimer = (tapTimer < 10000)? tapTimer + 1: 1000;

	if ((up || joyRun) && (bumpAnim == 0)) {

		// The original looks at the low byte only
		if (((tapTimer & 0xFF) >= 2) && ((tapTimer & 0xFF) <= 5)) {

			dashTimer = DASH_TIME;
			up = joyRun = false;

		}

		tapTimer = 0;
		idleTimer = 0;

		if (forwardSpeed < RUN_SPEED) forwardSpeed += frameParity;

	} else if (!controls.down && (joyY != 1) && (dashTimer == 0) && (forwardSpeed > 0) && ((tick & 3) == 1)) {

		forwardSpeed--;

	}

	// Brake and go backwards

	braking = false;

	if (controls.down || (joyY == 1)) {

		idleTimer = 0;

		if (forwardSpeed > -8) {

			if (floorDiv == GROUND) {

				if (forwardSpeed > 7) {

					forwardSpeed = 7;
					output->playSound(SOUND_BRAKE);

				}

				braking = (forwardSpeed > -2) && !joyRun;

			}

			forwardSpeed -= frameParity;

		}

	} else if (!up && (forwardSpeed < 0)) forwardSpeed += frameParity;

	if ((controls.jump || joyJump) && (bumpAnim == 0)) jump();

}


/**
 * Jump, unless the player is in the air.
 */
void BonusSim::jump () {

	if (floorDivSpeed < LANDED) return;

	idleTimer = 0;
	floorDiv = GROUND;
	floorDivSpeed = -8;
	jumpY = 0;
	jumpSpeed = -4;
	jumpPhase = tick & 7;
	output->playSound(SOUND_JUMP);

}


/**
 * Get the kind of floor at a position, which depends on its colour.
 *
 * @param x X-coordinate, in 65536ths of a tile
 * @param y Y-coordinate
 *
 * @return Kind of floor
 */
int BonusSim::getFloor (int x, int y) const {

	const uint16_t cell = ((y >> 16) * 256) + (x >> 16);
	const uint16_t pixel = (mapTiles[cell] * 1024) + (((y >> 11) & 31) * 32) + ((x >> 11) & 31);

	switch (tilePixels[pixel] >> 4) {

		case 7:  return FLOOR_TURNTABLE;
		case 12: return FLOOR_WALL;
		case 13: return FLOOR_LOW_WALL;
		case 14: return FLOOR_ROUGH;
		case 15: return FLOOR_SPRING;
		default: return FLOOR_PLAIN;

	}

}


/**
 * Determine whether or not the player is stopped by a kind of floor.
 *
 * @param floor Kind of floor
 *
 * @return Whether or not the player is stopped
 */
bool BonusSim::isBlocking (int floor) const {

	return (floor == FLOOR_WALL) || ((floor == FLOOR_LOW_WALL) && (floorDiv < NEAR_GROUND));

}


/**
 * Move the player, as far as the floor permits.
 */
void BonusSim::movePlayer () {

	camAngle = (camAngle + turnSpeed) & 511;

	int stepX = Sim::sine(camAngle * 2) / 128;
	int stepY = -(Sim::sine((camAngle + 128) * 2) / 128);
	int count = forwardSpeed - (jumpY / 16);

	if (count < 0) {

		stepX = -stepX;
		stepY = -stepY;
		count = -count;

	}

	int x = ((camX + 0x40000) & MAP_MASK) + stepX;
	int y = ((camY + 0x40000) & MAP_MASK) + stepY;
	int moveX = 0, moveY = 0;
	int floor = (count == 0)? getFloor(x, y): +FLOOR_PLAIN;

	for (; count > 0; count--) {

		if (stepX != 0) {

			const int next = getFloor(x + stepX, y);

			if (floor == FLOOR_PLAIN) floor = next;
			if (isBlocking(next)) stepX = 0;

			x += stepX;
			moveX += stepX;

		}

		if (stepY != 0) {

			const int next = getFloor(x, y + stepY);

			if (floor == FLOOR_PLAIN) floor = next;
			if (isBlocking(next)) stepY = 0;

			y += stepY;
			moveY += stepY;

		}

	}

	camX = (camX + moveX) & MAP_MASK;
	camY = (camY + moveY) & MAP_MASK;

	if (floor == FLOOR_WALL) {

		if ((forwardSpeed > BUMP_SPEED) && (bumpAnim == 0)) {

			bumpAnim = 1;
			bumpPhase = tick & 3;
			forwardSpeed = -forwardSpeed;
			dashTimer = 0;

		}

	} else if (floorDiv > NEAR_GROUND) {

		if ((floor == FLOOR_LOW_WALL) || (floor == FLOOR_ROUGH)) {

			forwardSpeed = std::min(forwardSpeed, (dashTimer > 0)? RUN_SPEED: 5);

		} else if (floor == FLOOR_SPRING) {

			idleTimer = 0;
			jump();

		} else if (floor == FLOOR_TURNTABLE) {

			camAngle++;
			if (turnSpeed < 8) turnSpeed++;

		}

	}

}


/**
 * Find out where an object is in the view.
 *
 * @param x X-coordinate on the map, in pixels of the tiles
 * @param y Y-coordinate on the map
 * @param item Receives the position
 *
 * @return Whether or not the object is in view
 */
bool BonusSim::project (int x, int y, BonusDrawItem& item) const {

	const int relX = wrap(wrap((x + 16) * 4) - static_cast<int>(camX >> 9));
	const int relY = wrap(wrap((y + 16) * 4) - static_cast<int>(camY >> 9));

	if ((relX >= 450) || (relX <= -450) || (relY >= 450) || (relY <= -450)) return false;

	const int divisor = 1024 - floorDiv;
	const int sine = Sim::sine(camAngle * 2) / divisor;
	const int cosine = Sim::sine((camAngle + 128) * 2) / divisor;
	const int distance = wrap(wrap(relX * sine) - wrap(relY * cosine)) / 64;
	const int lateral = wrap(wrap(relY * sine) + wrap(relX * cosine)) / 64;

	if ((distance <= -41) || (distance > 450)) return false;

	item.x = ((lateral * 50) / ((distance / 4) + 20)) + 160;
	item.y = (2024 / (distance + 41)) + 112;
	item.depth = distance + 100;

	return (item.y > 0) && (item.y < 210) && (item.x > -8) && (item.x < 320);

}


/**
 * The player touches an object.
 *
 * @param event The object
 */
void BonusSim::touch (Event& event) {

	if (event.sound) output->playSound(event.sound);

	switch (event.kind) {

		case EVENT_TIME:

			timeLeft = std::min(timeLeft + 60, 599);

			break;

		case EVENT_GEM:

			gems++;

			break;

		case EVENT_EXIT:

			levelEndTimer = 1;
			result = BONUS_LEFT;
			output->fadeTo(63, 0, 0, 0);

			break;

		case EVENT_BUMPER:

			if (forwardSpeed >= 0) forwardSpeed = std::max(-5 - forwardSpeed, -30);
			else forwardSpeed = std::min(5 - forwardSpeed, 30);

			break;

	}

}


/**
 * Deal with the objects around the player.
 */
void BonusSim::processEvents () {

	const int left = ((camX >> 16) - 4) & 0xFF;
	const int top = ((camY >> 16) - 4) & 0xFF;

	drawQueue.clear();

	for (int row = top; row < top + 8; row++) {

		for (int column = left; column < left + 8; column++) {

			uint8_t& eventNo = mapEvents[static_cast<uint16_t>(((row + 4) * 256) + column + 4)];

			if ((eventNo == 0) || (eventNo >= EVENTS)) continue;

			Event& event = events[eventNo];
			const AnimDef& anim = anims[event.anim & 31];
			BonusDrawItem item{};

			if (event.difficulty > difficulty) continue;

			event.frame += frameParity;
			if (event.frame >= anim.count) event.frame = 0;

			if (!project((column & 0xFF) * 32, (row & 0xFF) * 32, item)) continue;

			item.sprite = anim.frames[event.frame];
			item.stack = event.stack;

			if (drawQueue.size() < MAX_ITEMS) drawQueue.push_back(item);

			// Jumping takes the player above what is not stacked

			if ((item.depth >= 180) || ((floorDiv <= NEAR_GROUND) && (event.stack <= 1)) ||
				(item.x <= 96) || (item.x >= 204) || (item.y <= 150) || (item.y >= 190)) continue;

			if (event.kind != EVENT_BUMPER) eventNo = 0;
			if (event.kind != EVENT_SCENERY) touch(event);

		}

	}

}


/**
 * Choose the picture of the player.
 */
void BonusSim::animateHero () {

	// Seen from 8 directions
	static const uint8_t turned[8] = {19, 21, 22, 23, 24, 25, 26, 28};

	if (introSpin > 0) {

		heroAnim = turned[((640 - camAngle) & 511) / 64];

	} else if (levelEndTimer > 0) {

		heroAnim = turned[((512 - camAngle) & 511) / 64];

	} else if (dashTimer > 0) {

		if ((tick & 3) == 0) runFrame++;
		if (runFrame > 3) runFrame = 0;

		heroAnim = 34 + runFrame;

	} else if (floorDiv < GROUND) {

		if (jumpSpeed < -3) heroAnim = 10;
		else if (jumpSpeed < 0) heroAnim = 11;
		else if (jumpSpeed < 2) heroAnim = 12;
		else if (jumpSpeed < 4) heroAnim = 13;
		else heroAnim = 19;

	} else if (forwardSpeed != 0) {

		if (braking) {

			if (forwardSpeed >= 10) heroAnim = 15;
			else if ((forwardSpeed >= 0) && (forwardSpeed % 3 == 0)) heroAnim = 18;
			else if ((forwardSpeed >= 0) && (forwardSpeed % 3 == 2)) heroAnim = 16;
			else heroAnim = 17;

		} else {

			if (forwardSpeed < 0) {

				if (forwardSpeed <= -12) runFrame -= (tick % 2 == 0);
				else if (forwardSpeed < -7) runFrame -= (tick % 3 == 0);
				else runFrame -= (tick % 6 == 0);

				if (runFrame < 0) runFrame = 9;

			} else {

				if (forwardSpeed >= 10) runFrame += (tick % 3 == 0);
				else if (forwardSpeed > 5) runFrame += (tick % 6 == 0);
				else runFrame += (tick % 16 == 0);

				if (runFrame >= 10) runFrame = 0;

			}

			heroAnim = runFrame;

		}

	} else if (idleTimer > 200) {

		static const uint8_t idle[] = {29, 30, 31, 32, 33, 30, 31, 32, 33, 30, 31, 32, 33, 29};

		if (idleTimer == 201) {

			idlePhase = tick % 6;
			idleFrame = 0;

		} else if (tick % 6 == idlePhase) idleFrame++;

		if (idleFrame < static_cast<int>(sizeof(idle))) {

			idleTimer = 400;
			heroAnim = idle[idleFrame];

		} else idleTimer = 0;

	} else if (turnSpeed < -3) heroAnim = 28;
	else if (turnSpeed > 3) heroAnim = 21;
	else heroAnim = 19;

	if (bumpAnim > 0) {

		if ((tick & 3) == bumpPhase) bumpAnim++;

		if (bumpAnim <= 2) heroAnim = 38;
		else if (bumpAnim <= 8) heroAnim = 36 + bumpAnim;
		else if (bumpAnim <= 20) {

			forwardSpeed = 0;
			heroAnim = 45;

		} else bumpAnim = 0;

	}

}


/**
 * Deal with the objects and the player's picture. The original goes on doing so while the word PAUSE appears.
 */
void BonusSim::animate () {

	processEvents();
	animateHero();

	if ((gems >= gemsGoal) && (levelEndTimer == 0)) {

		levelEndTimer = 1;
		result = BONUS_WON;
		output->fadeTo(63, 63, 63, 63);

	}

}


/**
 * Let time pass.
 */
void BonusSim::updateClock () {

	for (clockTicks += CLOCK_RATE; clockTicks >= CLOCK_PASS; clockTicks -= CLOCK_PASS) {

		subSeconds--;

		if (subSeconds == 0) {

			timeLeft--;
			subSeconds = 69;

		}

	}

	timeUp = false;

	if ((timeLeft != timeShown) && (levelEndTimer == 0)) {

		if (timeLeft <= 0) {

			levelEndTimer = 1;
			result = BONUS_TIME_UP;

		}

		timeShown = timeLeft;

	} else if (timeLeft <= 0) {

		timeUp = true;

		if (levelEndTimer == 30) {

			output->fadeTo(31, 0, 0, 0);
			output->playSound(SOUND_TIME_UP);

		}

	}

}


/**
 * Advance by one pass.
 *
 * @param controls The player's input
 */
void BonusSim::pass (const Controls& controls) {

	tick++;
	frameParity = tick & 1;

	if (introSpin > 0) {

		introSpin--;
		camAngle = (camAngle - 4) & 511;

	} else applyControls(controls);

	if (dashTimer > 0) {

		dashTimer--;

		if ((dashTimer > 20) && (forwardSpeed < DASH_SPEED)) forwardSpeed++;

	}

	if (floorDivSpeed < LANDED) {

		if ((tick & 7) == jumpPhase) jumpSpeed++;
		jumpY = std::min(jumpY + jumpSpeed, 0);

		if ((tick & 3) == (jumpPhase & 3)) floorDivSpeed++;
		floorDiv = std::max(std::min(floorDiv + floorDivSpeed, GROUND), HIGHEST);

	} else {

		floorDiv = GROUND;
		jumpY = 0;

	}

	if (levelEndTimer > 0) {

		levelEndTimer++;
		forwardSpeed = 0;
		if (turnSpeed < 30) turnSpeed++;

	}

	idleTimer++;

	movePlayer();
	updateClock();

	gems = std::min(gems, 999);
	if (gemsShown < gems) gemsShown++;
	else if (gemsShown > gems) gemsShown--;

	animate();

}


/**
 * Play recorded input, and write a table of the state after every pass.
 *
 * @param data Recording
 * @param length Length of the recording
 * @param mapNo Number of the bonus stage
 * @param difficulty Difficulty
 * @param traceFileName Name of the CSV file to create. The columns are named after variables of the original.
 *
 * @return Error code
 */
int BonusSim::traceMacro (const uint8_t* data, int length, int mapNo, int difficulty, const char* traceFileName) {

	std::unique_ptr<BonusSim> sim;

	try {

		sim = std::make_unique<BonusSim>(mapNo, difficulty);

	} catch (int e) {

		return e;

	}

	sim->startMacro(data, length);

	FILE* file = fopen(traceFileName, "w");

	if (!file) return E_FILE;

	fputs("GameTick,CamAngle,TurnSpeed,ForwardSpeed,JumpY,JumpVel,FloorDiv,FloorDivVel,DashTimer,IntroSpin,"
		"CamTileX,CamTileY,BonusGems,MacroPos,CamX,CamY\n", file);

	while (!sim->isOver()) {

		sim->pass(Controls());
		sim->traceState(file);

	}

	fclose(file);

	return E_NONE;

}


/**
 * Write the state as a line of CSV.
 */
void BonusSim::traceState (FILE* file) const {

	fprintf(file, "%d,%d,%d,%d,%d,%d,%d,%d,%d,%d,%u,%u,%d,%d,%u,%u\n", tick, camAngle, turnSpeed, forwardSpeed, jumpY,
		jumpSpeed, floorDiv, floorDivSpeed, dashTimer, introSpin, camX >> 16, camY >> 16, gems, macroPos, camX, camY);

}

} // namespace jj1
