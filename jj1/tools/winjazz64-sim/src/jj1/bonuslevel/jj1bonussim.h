/**
 *
 * @file jj1bonussim.h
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

#ifndef _JJ1BONUSSIM_H
#define _JJ1BONUSSIM_H


#include "jj1/sim/jj1sim.h"

#include <array>
#include <cstdint>
#include <string>
#include <vector>


namespace jj1 {

/// How a bonus stage ends
enum BonusResult {

	BONUS_WON = 0, ///< Enough gems have been collected
	BONUS_DEMO_OVER = 1,
	BONUS_LEFT = 2, ///< By the exit
	BONUS_TIME_UP = 3

};

/// Object to be drawn
struct BonusDrawItem {

	int x, y; ///< Position in the view
	int depth; ///< How far away it is
	int sprite;
	int stack; ///< How many times the sprite is repeated upwards

};


/// The rules and the state of a bonus stage. It is played by a single player.
class BonusSim {

	public:
		static constexpr int PANORAMA_WIDTH = 832;
		static constexpr int PANORAMA_HEIGHT = 20;
		static constexpr int SOUNDS = 16;
		static constexpr int HIDDEN_TIME = 201; ///< Value of timeShown before any time has been shown

		// What has been loaded

		std::array<uint8_t, 256 * 256> mapTiles; ///< By rows
		std::array<uint8_t, 64 * 1024> tilePixels; ///< 32 x 32 pixels each
		std::array<uint8_t, PANORAMA_WIDTH * PANORAMA_HEIGHT> panorama; ///< Picture of the horizon
		std::array<uint8_t, 256 * 3> palette; ///< 6 bits per channel
		std::string music;
		std::string sounds[SOUNDS];
		uint16_t    soundRates[SOUNDS];
		int         gemsGoal; ///< Number of gems to collect
		int         difficulty;

		// State, to be read only

		int      tick = 1; ///< Number of passes, counting the initial state
		uint32_t camX, camY; ///< Position on the map, in 65536ths of a tile
		int      camAngle = 384; ///< 512 = full circle
		int      floorDiv; ///< Height above the floor, decreases while jumping
		int      jumpY = 0; ///< How high the player is drawn
		int      heroAnim = 0; ///< Picture of the player
		int      gems = 0;
		int      gemsShown = 1; ///< The number displayed approaches the number of gems
		int      timeLeft; ///< Seconds
		int      timeShown = HIDDEN_TIME; ///< The time displayed stops at the end
		bool     timeUp = false; ///< Whether the player is told so
		int      levelEndTimer = 0; ///< > 0 = the stage has ended
		int      result = BONUS_WON;
		std::vector<BonusDrawItem> drawQueue; ///< Objects in the original view

		BonusSim (int mapNo, int newDifficulty);

		void setOutput (SimOutput* listener) { output = listener? listener: &silence; }
		void startMacro (const uint8_t* data, int length);
		bool isMacroPlaying () const { return macroPlaying; }
		void pass (const Controls& controls);
		void animate ();
		bool isOver () const { return levelEndTimer > 60; }

		static int traceMacro (const uint8_t* data, int length, int mapNo, int difficulty, const char* traceFileName);

	private:
		static constexpr int EVENTS = 16;

		/// Object
		struct Event {

			uint8_t difficulty; ///< Minimum difficulty
			uint8_t anim;
			uint8_t frame;
			uint8_t kind;
			uint8_t stack;
			uint8_t sound;

		};

		std::array<uint8_t, 256 * 256> mapEvents; ///< By rows
		AnimDef anims[32];
		Event   events[EVENTS];

		SimOutput silence;
		SimOutput* output = &silence;

		std::vector<uint8_t> macro;
		int  macroPos = 0;
		bool macroPlaying = false;
		int  joyX = 0, joyY = 0; ///< Recorded directions
		bool joyRun = false, joyJump = false; ///< Recorded buttons

		int  frameParity; ///< Some things happen in every second pass only
		int  introSpin = 64; ///< Passes left of the initial turn
		int  turnSpeed = 0, forwardSpeed = 0;
		int  floorDivSpeed = 20;
		int  jumpSpeed = 5;
		int  jumpPhase = 0;
		int  dashTimer = 0;
		int  tapTimer = 0; ///< Passes since the player last ran
		bool braking = false;
		int  bumpAnim = 0, bumpPhase = 0; ///< Animation after having run into something
		int  runFrame = 0;
		int  idleTimer = 0, idlePhase = 0, idleFrame = 0;
		int  subSeconds = 69; ///< What is left of a second, in ticks of the original's clock
		int64_t clockTicks = 0; ///< Fraction of a tick

		void readMacro ();
		void applyControls (const Controls& controls);
		void jump ();
		int  getFloor (int x, int y) const;
		bool isBlocking (int floor) const;
		void movePlayer ();
		void updateClock ();
		bool project (int x, int y, BonusDrawItem& item) const;
		void touch (Event& event);
		void processEvents ();
		void animateHero ();
		void traceState (FILE* file) const;

};

} // namespace jj1

#endif
