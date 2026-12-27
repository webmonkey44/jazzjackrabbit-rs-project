
/**
 *
 * @file jj1leveldata.cpp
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
 * Loads JJ1 level and sprite files.
 *
 */


#include "jj1leveldata.h"

#include "io/file.h"
#include "io/log.h"
#include "util.h"

#include <algorithm>
#include <cstring>
#include <memory>
#include <miniz.h>


namespace jj1 {

namespace {

constexpr uint16_t NO_FRAME = 0xFFFF; ///< No sprite in this file
constexpr uint16_t UNMASKED = 0xFFFF; ///< Sprite without a mask
constexpr uint8_t  OTHER_FILE = 0xFF; ///< Sprite offsets that mean the main sprite file's version is not wanted
constexpr int      HEADER_SIZE = 39;
constexpr int      DEFAULT_FOOT = 31;
constexpr int      UNLIMITED = 100; ///< Enemy count if the file's is negative
constexpr int      NO_WATER = 0x8A6; ///< Water line below any level


int16_t loadSigned (File& file) {

	return static_cast<int16_t>(file.loadShort());

}


/**
 * Load a block of RLE compressed data.
 */
void loadRLE (File& file, void* destination, int length) {

	std::unique_ptr<unsigned char[]> buffer(file.loadRLE(length));

	memcpy(destination, buffer.get(), length);

}


void loadRLE (File& file, uint16_t* destination, int count) {

	std::unique_ptr<unsigned char[]> buffer(file.loadRLE(count * 2));

	for (int i = 0; i < count; i++)
		destination[i] = buffer[i * 2] | (buffer[(i * 2) + 1] << 8);

}


/**
 * Load a fixed-size field containing a length and a string.
 */
std::string loadName (File& file, int size) {

	std::unique_ptr<unsigned char[]> buffer(file.loadBlock(size));
	int length = std::min<int>(buffer[0], size - 1);

	return std::string(reinterpret_cast<char*>(buffer.get()) + 1, length);

}


/**
 * Load the sprite at the current position in the file.
 *
 * @param sprite Sprite to receive the picture
 * @param cols Width, already loaded
 * @param skip Whether to ignore the picture
 */
void loadSprite (File& file, SpriteFrame& sprite, uint16_t cols, bool skip) {

	uint16_t rows = file.loadShort();
	uint16_t size = file.loadShort();
	uint16_t rowTableSize = file.loadShort();
	uint16_t planeSize = file.loadShort();

	// The size counts in collisions, even if the picture is ignored
	sprite.cols = cols;
	sprite.rows = rows;

	if (planeSize == UNMASKED) {

		// Four planes of every fourth pixel

		if (skip) {

			file.seek(size * 4, false);

			return;

		}

		std::unique_ptr<unsigned char[]> planes(file.loadBlock(size * 4));

		sprite.pixelRows = rows;
		sprite.pixels.assign(cols * 4 * rows, SPRITE_KEY);

		for (int i = 0; i < std::min(cols * rows, +size); i++)
			for (int plane = 0; plane < 4; plane++)
				sprite.pixels[(i * 4) + plane] = planes[(plane * size) + i];

		return;

	}

	file.seek(rowTableSize, false);

	if (skip) {

		file.seek(size + (planeSize * 4), false);

		return;

	}

	// A mask for each group of four pixels, then planes containing only groups that are not completely transparent

	std::unique_ptr<unsigned char[]> mask(file.loadBlock(size));
	std::unique_ptr<unsigned char[]> planes(file.loadBlock(planeSize * 4));
	int source = 0;

	sprite.pixelRows = cols? size / cols: 0;
	sprite.pixels.assign(size * 4, SPRITE_KEY);

	for (int i = 0; i < size; i++) {

		if (!mask[i]) continue;

		if (source >= planeSize) break;

		for (int plane = 0; plane < 4; plane++)
			if (mask[i] & (1 << plane)) sprite.pixels[(i * 4) + plane] = planes[(plane * planeSize) + source];

		source++;

	}

}

// Community Patch 2 compatibility for known legacy CD and Holiday Hare data.
// Never infer the edition from a file name (both editions use LEVEL0.050).
void applyLegacyFixes (LevelData& l, File& file) {
	const int size = file.getSize();
	if (size <= 0 || size > 65536) return;
	file.seek(0, true);
	std::unique_ptr<unsigned char[]> bytes(file.loadBlock(size));
	const auto checksum = mz_crc32(0, bytes.get(), size);
	switch (checksum) {
	case 0x5a839a20u: // CD LEVEL0.030
	case 0x9fb83fb9u: // CD LEVEL1.030
		l.shotTypes[30].sprite[0] = 48; // Hip Hop
		l.events[18].sample = 21; // SPRING1
		break;
	case 0x4cb926f3u: // CD LEVEL0.031
	case 0x42c071abu: // CD LEVEL0.032
	case 0x7370059cu: // CD LEVEL0.033
	case 0x4ac72a51u: // CD LEVEL0.034
	case 0x5d2986c4u: // CD LEVEL0.035
	case 0x52380febu: // CD LEVEL0.037
	case 0x34499b48u: // CD LEVEL0.038
	case 0xdece9581u: // CD LEVEL0.039
	case 0x5f6208a8u: // CD LEVEL0.040
	case 0x38bc2dbeu: // CD LEVEL0.041
	case 0xfebbddd5u: // CD LEVEL0.051
	case 0x7acf34ddu: // CD LEVEL0.052
	case 0xbcd0b395u: // CD LEVEL1.031
	case 0x7e913b76u: // CD LEVEL1.032
	case 0xd1118c92u: // CD LEVEL1.033
	case 0xc64105f0u: // CD LEVEL1.034
	case 0x7caf09d7u: // CD LEVEL1.035
	case 0x1275273au: // CD LEVEL1.037
	case 0xf8b40c91u: // CD LEVEL1.038
	case 0x76d42c14u: // CD LEVEL1.050
	case 0x0a6f0d28u: // HH95 LEVEL1.051
		l.shotTypes[30].sprite[0] = 48; // Hip Hop
		break;
	case 0x018dddd4u: // CD LEVEL0.036
	case 0xc05d0c1au: // CD LEVEL1.036
		l.shotTypes[30].sprite[0] = 48; // Hip Hop
		l.events[6].sample = 6; // Spring
		break;
	case 0x0a2c3721u: // CD LEVEL0.050
		l.shotTypes[30].sprite[0] = 48; // Hip Hop
		l.events[18].sample = 6; // SPRING1
		break;
	case 0x2c4295e9u: // HH95 LEVEL0.050
	case 0xb905bd2cu: // HH95 LEVEL1.050
		l.shotTypes[30].sprite[0] = 48; // Hip Hop
		l.events[18].sample = 21; // SPRING1
		l.events[1].deathSparkL = l.events[1].deathSparkR = 122; // Carrot
		break;
	case 0x4ba0c450u: // HH95 LEVEL0.051
		l.shotTypes[30].sprite[0] = 48; // Hip Hop
		l.events[24].walkL = l.events[24].walkR = 66; // Board
		break;
	case 0xb16bc7d0u: // CD LEVEL0.020
	case 0xd976a5a0u: // CD LEVEL0.021
		l.shotTypes[3].speedX[0] = -1;
		l.shotTypes[3].speedX[1] = 1; // Launcher
		break;
	case 0x53bb628fu: // CD LEVEL2.037
		l.events[18].sample = 21; // SPRING1
		break;
	case 0xb9de6f95u: // HH95 LEVEL2.050
		l.events[1].deathSparkL = l.events[1].deathSparkR = 122; // Carrot
		break;
	case 0x45b1ace8u: // CD LEVEL0.004
		l.events[15].sample = 1; // INVULN11, time pickup
		l.events[15].walkL = l.events[15].walkR = 28; // Three clocks
		l.events[16].modifier = MOD_ITEM;
		l.items += 57;
		break;
	case 0x95bb9fe9u: // CD LEVEL2.004
		l.events[15].modifier = MOD_ITEM;
		l.items += 12;
		break;
	case 0xbfbab023u: // CD LEVEL0.014
		l.events[14].modifier = l.events[16].modifier = MOD_ITEM;
		l.items = 95;
		break;
	case 0x1e5478ffu: // CD LEVEL1.014
		l.events[14].modifier = l.events[16].modifier = MOD_ITEM;
		l.items = 37;
		break;
	case 0x1e04a206u: // CD LEVEL1.012
		l.sounds[29] = "DIE5";
		l.soundRates[29] = 11025;
		l.events[2].sample = 30;
		break;
	}

	// Patch 2 completion targets count obtainable objects, not all map entries.
	// Apply after event corrections, which may change the old item count.
	auto setTotals = [&l](int easy, int normal, int hard, int items) {
		l.enemies[0] = easy;
		l.enemies[1] = normal;
		l.enemies[2] = hard;
		l.items = items;
	};
	switch (checksum) {
	case 0x2798dc3fu: setTotals(50, 50, 50, 41); // LEVEL0.005
		break;
	case 0x23fab15cu: setTotals(95, 95, 95, 52); // LEVEL0.015
		break;
	case 0xb2c09e60u: setTotals(81, 81, 81, 49); // LEVEL0.016
		break;
	case 0xa1c00303u: setTotals(23, 42, 42, 41); // LEVEL0.017
		l.map[47 * MAP_ROWS + 27] &= 0x80ff; // Unreachable item, preserve tile and sky flag.
		break;
	case 0x23605896u: setTotals(1, 1, 1, 15); // LEVEL0.018
		break;
	case 0xab373232u: setTotals(1, 1, 1, 0); // LEVEL0.019
		break;
	case 0xd976a5a0u: setTotals(1, 1, 1, 72); // LEVEL0.021
		break;
	case 0x3c12dcc2u: setTotals(6, 6, 6, 7); // LEVEL0.022
		break;
	case 0xecbed18du: setTotals(1, 1, 1, 0); // LEVEL0.023
		break;
	case 0x5a839a20u: setTotals(32, 32, 32, 62); // LEVEL0.030
		break;
	case 0x42c071abu: setTotals(54, 54, 54, 34); // LEVEL0.032
		break;
	case 0x5d2986c4u: setTotals(26, 26, 26, 69); // LEVEL0.035
		break;
	case 0x34499b48u: setTotals(26, 55, 69, 26); // LEVEL0.038
		break;
	case 0x6fab28d1u: setTotals(37, 37, 60, 49); // LEVEL1.001
		l.map[208 * MAP_ROWS + 1] &= 0x80ff;
		break;
	case 0xa071e42cu: setTotals(66, 104, 126, 81); // LEVEL1.003
		break;
	case 0x3f4d1b63u: setTotals(55, 55, 55, 116); // LEVEL1.010
		{
			// Exact Patch 2 event removals. Keep the block and sky bits.
			static constexpr uint8_t removed[][2] = {
				{40, 6}, {40, 7}, {40, 17}, {40, 33}, {40, 34}, {175, 7}, {176, 7},
				{177, 7},
			};
			for (const auto& xy : removed)
				l.map[xy[0] * MAP_ROWS + xy[1]] &= 0x80ff;
		}
		break;
	case 0x23a8d46au: setTotals(63, 63, 63, 33); // LEVEL1.013
		{
			// Exact Patch 2 event removals. Keep the block and sky bits.
			static constexpr uint8_t removed[][2] = {
				{54, 19}, {55, 19}, {56, 15}, {58, 19}, {58, 24}, {59, 8}, {59, 18},
				{59, 21}, {60, 12}, {60, 15}, {60, 21}, {60, 22}, {60, 24}, {61, 21},
				{62, 24}, {64, 2}, {64, 17}, {64, 24}, {65, 17}, {65, 18}, {65, 20},
				{65, 21}, {66, 17}, {66, 20}, {66, 21}, {66, 24}, {67, 2}, {67, 20},
				{68, 18}, {68, 24}, {69, 20}, {70, 2}, {70, 19}, {70, 20}, {71, 10},
				{72, 10}, {73, 2}, {75, 5}, {75, 13}, {76, 2}, {76, 8}, {76, 13},
				{77, 8}, {77, 13}, {79, 2}, {79, 8}, {80, 4}, {80, 5}, {80, 9},
				{81, 4}, {81, 5}, {81, 9}, {81, 17}, {81, 18}, {81, 19}, {81, 20},
				{81, 21}, {82, 2}, {82, 17}, {82, 18}, {82, 19}, {82, 20}, {84, 7},
				{84, 8}, {84, 13}, {84, 14}, {84, 15}, {84, 16}, {84, 17}, {84, 18},
				{84, 19}, {84, 20}, {84, 21}, {84, 23}, {84, 24}, {85, 4}, {85, 7},
				{85, 8}, {86, 13}, {86, 14}, {87, 6}, {87, 13}, {87, 14}, {88, 15},
				{89, 8}, {91, 10}, {91, 16}, {91, 17}, {92, 16}, {92, 17}, {92, 22},
				{92, 25}, {92, 27}, {92, 28}, {93, 12}, {93, 21}, {93, 22}, {93, 27},
				{93, 28}, {94, 20}, {94, 22}, {94, 28}, {95, 14}, {95, 20}, {95, 22},
				{95, 28}, {96, 21}, {96, 22}, {96, 24}, {96, 25}, {96, 28}, {97, 16},
				{97, 22}, {97, 24}, {97, 25}, {97, 28}, {98, 24}, {98, 25}, {98, 28},
				{99, 18}, {99, 25}, {99, 28}, {100, 25}, {100, 28}, {101, 20}, {101, 25},
				{101, 28}, {102, 28}, {102, 35}, {103, 22}, {103, 28}, {105, 24}, {105, 29},
				{105, 30}, {105, 31}, {105, 34}, {105, 35}, {106, 29}, {106, 30}, {106, 34},
				{106, 35}, {106, 43}, {107, 26}, {107, 35}, {107, 36}, {108, 37}, {109, 28},
				{109, 37}, {109, 41}, {110, 38}, {110, 41}, {111, 30}, {111, 38}, {111, 41},
				{112, 37}, {112, 38}, {112, 40}, {112, 41}, {113, 32}, {113, 37}, {113, 38},
				{113, 40}, {113, 41}, {114, 38}, {114, 41}, {115, 34}, {117, 36}, {119, 38},
				{120, 49}, {121, 40}, {121, 49}, {122, 51}, {123, 42}, {125, 44}, {126, 50},
				{126, 51}, {126, 55}, {126, 56}, {127, 46}, {127, 50}, {127, 51}, {127, 55},
				{127, 56}, {128, 57}, {129, 48}, {129, 57}, {130, 57}, {131, 50}, {131, 57},
				{132, 56}, {132, 57}, {133, 52}, {133, 56}, {133, 57}, {134, 56}, {135, 54},
				{137, 56},
			};
			for (const auto& xy : removed)
				l.map[xy[0] * MAP_ROWS + xy[1]] &= 0x80ff;
		}
		break;
	case 0x1e5478ffu: setTotals(51, 51, 75, 37); // LEVEL1.014
		break;
	case 0xc7beee47u: setTotals(122, 122, 122, 68); // LEVEL1.015
		break;
	case 0x339ecac1u: setTotals(65, 65, 65, 33); // LEVEL1.016
		break;
	case 0x9fb83fb9u: setTotals(87, 87, 87, 78); // LEVEL1.030
		break;
	case 0x7caf09d7u: setTotals(30, 30, 30, 87); // LEVEL1.035
		break;
	case 0x371557fcu: setTotals(1, 1, 1, 32); // LEVEL2.000
		break;
	}
}

} // namespace


/**
 * Load the sprites used by the level: those common to all levels, replaced or supplemented by those of its world.
 */
void LevelData::loadSprites () {

	File common("MAINCHAR.000", PATH_TYPE_GAME);
	std::unique_ptr<char[]> fileName(createFileName("SPRITES", world));
	File special(fileName.get(), PATH_TYPE_GAME);

	for (SpriteFrame& sprite: sprites) sprite = SpriteFrame();

	int count = std::min<int>(special.loadShort(), SPRITES);

	for (int i = 0; i < count; i++) sprites[i].offsetX = special.loadChar();
	for (int i = 0; i < count; i++) sprites[i].offsetY = special.loadChar();

	int commonCount = std::min<int>(common.loadShort(), SPRITES);

	for (int i = 0; i < commonCount; i++) {

		uint16_t cols = common.loadShort();

		if (cols != NO_FRAME)
			loadSprite(common, sprites[i], cols,
				(sprites[i].offsetX == OTHER_FILE) && (sprites[i].offsetY == OTHER_FILE));

	}

	for (int i = 0; i < count; i++) {

		uint16_t cols = special.loadShort();

		if (cols != NO_FRAME) loadSprite(special, sprites[i], cols, false);

	}

	sprites[BLANK_SPRITE] = SpriteFrame();
	sprites[BLANK_SPRITE].cols = 8;
	sprites[BLANK_SPRITE].rows = 32;

	// Adjust the animations to the available sprites

	for (int i = 0; i < BLOCK_ANIM; i++) {

		AnimDef& anim = anims[i];

		for (int j = 0; j < AnimDef::FRAMES; j++) {

			if (anim.frames[j] > count) {

				anim.frames[j] = NO_SPRITE;

			} else {

				anim.offsetX[j] += sprites[anim.frames[j]].offsetX;
				anim.offsetY[j] += sprites[anim.frames[j]].offsetY;

			}

		}

	}

}


/**
 * Correct the animations.
 */
void LevelData::prepareAnims () {

	AnimDef& block = anims[BLOCK_ANIM];

	memset(&block, 0, sizeof(AnimDef));
	block.count = 1;
	block.frames[0] = block.frames[2] = BLANK_SPRITE;

	for (int i = 0; i < BLOCK_ANIM; i++) {

		AnimDef& anim = anims[i];

		if (anim.footOffset == 0) anim.footOffset = DEFAULT_FOOT;
		if (anim.count > AnimDef::FRAMES) anim.count = AnimDef::FRAMES;
		if (anim.next >= BLOCK_ANIM) anim.next = 0;

	}

}


/**
 * Adjust the events to the difficulty and set their initial state.
 */
void LevelData::prepareEvents (int difficulty) {

	for (int i = 1; i < EVENTS - 1; i++) {

		EventDef& event = events[i];

		if ((event.modifier == MOD_BOSS) && (difficulty >= 1) && (difficulty <= 3))
			event.hitPoints += 10 + (difficulty * 10);

		if ((event.modifier != MOD_WIND) && (event.kind != KIND_TUBE_OPEN) && (event.kind != KIND_TUBE_CLOSED) &&
			(event.facing == 0)) event.facing = -1;

		if ((difficulty == 3) && (event.modifier == MOD_ENEMY) && (event.hitPoints > 0)) event.hitPoints++;

		event.animFrame = event.animTimer = event.moveTimer = 0;
		event.eventNo = i;
		if (event.inFront) event.inFront = 0x80;

		if (event.kind == KIND_SCENERY) event.walkL = event.walkR = BLOCK_ANIM;

		// Springs can be touched even in frames that are not visible
		if ((event.kind == KIND_SPRING) && (event.modifier == MOD_SPRING))
			for (int j = 0; j < AnimDef::FRAMES; j++)
				for (uint8_t animNo: {event.walkL, event.walkR})
					if ((animNo < ANIMS) && (anims[animNo].frames[j] == NO_SPRITE))
						anims[animNo].frames[j] = BLANK_SPRITE;

	}

}


/**
 * Load a level and its sprites.
 *
 * @param fileName Name of the level file
 * @param pathType Where to look for it
 * @param difficulty Difficulty (0 - 3)
 *
 * @return Error code
 */
int LevelData::load (const char* fileName, int pathType, int difficulty) {

	try {

		File file(fileName, pathType);

		file.seek(HEADER_SIZE, true);

		loadRLE(file, map.data(), MAP_COLS * MAP_ROWS);
		loadRLE(file, blockFlags.data(), 256);
		loadRLE(file, blockMask, 2048);
		memset(blockMask[254], 0, 8);
		memset(blockMask[255], 0xFF, 8);
		loadRLE(file, paths[0], PATHS * PATH_POINTS);
		memset(events, 0, sizeof(events));
		loadRLE(file, events, sizeof(EventDef) * (EVENTS - 1));
		file.skipRLE(); // Event names
		loadRLE(file, anims, sizeof(AnimDef) * BLOCK_ANIM);
		file.skipRLE(); // Animation names

		file.seek(0x99, false);

		for (uint16_t& rate: soundRates) rate = file.loadShort();
		for (std::string& sound: sounds) sound = loadName(file, 9);

		music = loadName(file, 13);
		introScene = loadName(file, 13);
		endScene = loadName(file, 13);

		file.seek(0x27, false);

		startX = file.loadShort() * 8;
		startY = file.loadShort() * 32;
		nextLevel = file.loadChar();
		nextWorld = file.loadChar();
		jumpPower = loadSigned(file);
		file.loadShort(); // Time limit, replaced by the difficulty's
		waterLevel = loadSigned(file);
		idleLimit = file.loadShort();
		birdShot = file.loadChar();

		if (waterLevel > 0x7FF) waterLevel = NO_WATER;

		loadRLE(file, heroAnims[0], 4 * HERO_ANIMS);

		sparkAnim = file.loadChar();
		bossBarAnim = file.loadChar();
		file.seek(2, false);

		loadRLE(file, shotTypes, sizeof(shotTypes));
		file.skipRLE(); // Shot names

		// Turn gravity values into class bits
		for (ShotType& type: shotTypes)
			for (uint8_t& mode: type.mode)
				if (mode != 4) mode = (mode & 3) << 6;

		theme = file.loadChar();
		kind = file.loadChar();
		skyOrb = file.loadChar();
		deathFade = file.loadChar();
		soundJump = file.loadChar();
		soundHurt = file.loadChar();
		soundBored = file.loadChar();
		file.loadChar();
		soundPush = file.loadChar();
		soundTally = file.loadChar();
		soundLevelDone = file.loadChar();
		file.loadChar();
		soundBirdLost = file.loadChar();
		soundBonusWarp = file.loadChar();
		file.seek(2, false);
		specialShot = file.loadChar() % SHOT_TYPES;
		shieldAnim = file.loadChar();
		boardAnimL = file.loadChar();
		boardAnimR = file.loadChar();
		birdAnimL = file.loadChar();
		birdAnimR = file.loadChar();
		file.loadChar();
		slideMode = file.loadChar();
		singleShieldAnim = file.loadChar();

		birdShot %= SHOT_TYPES;

		file.skipRLE(); // Editor data

		file.seek(3, false); // Unused

		number = file.loadChar() ^ 0xD2;
		world = file.loadChar() ^ 4;

		for (int& total: enemies) {

			total = loadSigned(file);
			if (total < 0) total = UNLIMITED;

		}

		items = loadSigned(file);
		tileSet = loadName(file, 6);
		if (tileSet == "9.999") tileSet = "999"; // The world's own

		applyLegacyFixes(*this, file);
		prepareAnims();
		loadSprites();
		prepareEvents(difficulty);

	} catch (int e) {

		return e;

	}

	return E_NONE;

}

} // namespace jj1
