
/**
 *
 * @file jj1sim.h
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
 * The rules of JJ1 levels.
 *
 * This is a deterministic simulation of DOS Jazz Jackrabbit 1.3, independent of drawing, sound and real time. It
 * advances in passes, one per frame of the original's display, and reproduces the original pass for pass. That makes
 * the following part of the rules:
 * - the order of everything that happens in a pass,
 * - the order in which random numbers are consumed (the status panel consumes some, too),
 * - integer widths: variables have the original's width and signedness where a value can wrap or be truncated,
 * - variables that are carried over to the next level,
 * - frameParity, which would simply alternate, if it were not for a side effect of the original's scrolling (Camera).
 *
 * Positions of sprites are in columns (4 pixels) horizontally and in pixels vertically. The player is the exception,
 * being positioned in pixels. See doc/jj1-simulation.md for more.
 *
 */

#ifndef _JJ1SIM_H
#define _JJ1SIM_H


#include "jj1leveldata.h"

#include <cstdint>
#include <cstdio>
#include <memory>
#include <string>
#include <vector>


namespace jj1 {

constexpr int DOS_ACTORS = 48;
constexpr int BOSS_SLOT_END = DOS_ACTORS + 16;
constexpr int ACTORS = 2048; // Extra map actors never use the byte-sized child/parent IDs.
constexpr int SHOTS = 16;
constexpr int EFFECTS = 8;
constexpr int SPARKS = 16;
constexpr int BRIDGES = 32;
constexpr int BRIDGE_PLANKS = 32;
constexpr int TRAIL = 32; ///< Remembered player positions, for the birds
constexpr int BIRDS = 4; ///< Birds at a time, if the original's limit of one is off
constexpr int SPARKLES = 256;
constexpr int WEAPONS = 8;
constexpr int VIEW_COLS = 80; ///< Width of the original's view, in columns
constexpr int VIEW_ROWS = 167; ///< Height of the original's view less one, in pixels
constexpr int NO_ACTOR = -1;
constexpr int NO_WORLD = -1;
constexpr int SPARK_ANIM = 0x79; ///< The usual explosion
constexpr int16_t WATER_BELOW = 0x7FF; ///< Higher water lines mean there is no water

enum Difficulty { EASY = 0, NORMAL, HARD, TURBO };

/// Passes per second, which are the refresh rates of the original's screen modes
constexpr double PASS_RATE = 25175000.0 / (800.0 * 527.0);
constexpr double TURBO_PASS_RATE = 25175000.0 / (800.0 * 449.0);

constexpr double passRate (int difficulty) { return (difficulty == TURBO)? TURBO_PASS_RATE: PASS_RATE; }

enum Weapon {

	WEAPON_BLASTER = 0, WEAPON_TOASTER, WEAPON_ROCKET, WEAPON_LAUNCHER,
	WEAPON_SPECIAL, ///< Defined by the level
	WEAPON_TNT, WEAPON_UNUSED

};

enum FlyMode { FLY_NONE = 0, FLY_BOARD = 1111, FLY_COSTUME = 2222 };

/// How a level was left
enum LevelResult {

	RESULT_NONE = 0, ///< Still playing, or game over
	RESULT_QUIT = 1,
	RESULT_DONE = 2,
	RESULT_SECRET = 5,
	RESULT_SKIPPED = 6,
	RESULT_BONUS = 9

};

/// What the camera does
enum CameraMode {

	CAMERA_FOLLOW = 0, ///< Follows the player
	CAMERA_GLIDE = 1, ///< The level is complete, moves to its final position
	CAMERA_TALLY = 2, ///< Bonuses are being counted
	CAMERA_DONE = 3

};

/// Values of speedBoost and Bird::state
enum {

	SPEED_FOREVER = 0xFA00,
	BIRD_PRESENT = 1111

};

enum Cheat {

	CHEAT_GUNS = 0, CHEAT_INVINCIBLE, CHEAT_SPEED, CHEAT_BOARD, CHEAT_SHIELD, CHEAT_HARD_ENEMIES, CHEAT_BONUS = 7,
	CHEAT_DIE, CHEAT_BIRD, CHEAT_SKIP_LEVEL, CHEAT_WARP, CHEAT_QUAKE = 13, CHEAT_JUMP = 15

};


/// Input during one pass
struct Controls {

	bool up = false, down = false, left = false, right = false;
	bool fire = false;
	bool jump = false;
	bool swapWeapon = false; ///< Pressed since the last pass
	int  weaponKey = 0; ///< Weapon selection key (1 - 5) pressed since the last pass, 0 = none

};

/// Recorded input
enum MacroBits { MACRO_FIRE = 0x10, MACRO_SWAP = 0x20, MACRO_JUMP = 0x40, MACRO_END = 0x80 };

constexpr int NO_BONUS = 0xFFFF; ///< What recordings of levels have instead of the number of a bonus stage


/**
 * Receives what a simulation wants to be heard or done to the display. The default is to ignore everything.
 */
class SimOutput {

	public:

		virtual ~SimOutput () = default;

		/// Play one of the level's sounds (1 - 32, 0 = none)
		virtual void playSound (int /* sound */) {}

		/// Play one of the level's sounds at a position, in columns from the left of the view
		virtual void playSound (int /* sound */, int /* column */) {}

		/// Switch between normal and fast music
		virtual void setFastMusic (bool /* fast */) {}

		/// Start fading the display to a colour (6 bits per channel)
		virtual void fadeTo (int /* steps */, int /* red */, int /* green */, int /* blue */) {}

		/// Start fading the display back to the level's colours
		virtual void fadeIn (int /* steps */) {}

		/// Start brightening the display for an explosion
		virtual void fadeBright (int /* steps */) {}

};


/// Enemy, pickup, platform or boss: a copy of an event, and a position
struct Actor: public EventDef {

	uint8_t  startX, startY; ///< Tile the actor came from
	uint16_t orgX, orgY; ///< Origin; some kinds keep other things here
	int16_t  x, y;

};

struct Shot {

	/// Bits of tag, besides the shot type
	enum { TYPE = 0x1F, PLAYER = 0x20, FALLS = 0x40, TIMED = 0x80, CLASS = 0xC0 };

	int16_t x, y;
	int8_t  speedX, speedY;
	uint8_t state; ///< Number of bounces + 1, 0 = does not bounce
	uint8_t sprite; ///< 0 = free slot
	uint8_t tag;

};

/// Debris, bubble, or similar
struct Effect {

	enum Motion {

		ONCE = 0, ///< Ballistic, plays its animation once
		SPRITE = 1, ///< Ballistic, anim is a sprite
		RISE = 2, ///< Accelerates upwards
		LOOP = 3, ///< Drifts
		HOLD = 4 ///< Ballistic, only the first frame

	};

	int16_t x, y;
	int8_t  speedX, speedY;
	uint8_t anim; ///< 0 = free slot
	uint8_t frame;
	uint8_t motion;

};

/// Animation played once in a fixed place
struct Spark {

	int16_t x, y;
	uint8_t anim; ///< 0 = free slot, bit 7 = in front of the foreground tiles
	uint8_t frame;

};

/// Invincibility sparkle
struct Sparkle {

	uint8_t  phase, life;
	uint16_t x, y;

};

struct Bridge {

	struct Plank { int16_t y, lowest; };

	bool     used;
	int16_t  x;
	uint16_t y;
	uint8_t  current; ///< Plank pressed down, 0 = none
	uint8_t  last;
	uint8_t  sprite, step, height;
	Plank    planks[BRIDGE_PLANKS];

};

/// A sprite, or something similar, to be drawn. The order of drawing is the order of the queue.
struct DrawItem {

	enum Type : uint8_t {

		SPRITE,
		SKY_ORB, ///< Block, drawn over sky only
		MIRROR_A, ///< Reflection of what is above, in colours from 0x20
		MIRROR_B ///< The same, in colours from 0x30

	};

	/// Bits of attr
	enum { IN_FRONT = 0x80, SILHOUETTE = 0x7F, FLASH = 0x35 };

	int16_t x; ///< In columns
	int16_t y; ///< In pixels
	int16_t sprite;
	uint8_t shift; ///< Pixels to add to x
	uint8_t attr; ///< 0x80 = in front of foreground tiles; other bits = silhouette in that colour, FLASH = recoloured
	Type    type;
	uint8_t player; ///< Number of another player whose colours are to be used, plus 1

};

/// The status panel, with numbers that follow the real ones
struct Panel {

	static constexpr int ICON_ROWS = 26;

	int32_t  score = 0;
	uint16_t ammo = 0;
	int16_t  energy = 0; ///< 0 - 63
	uint8_t  energyColour = 0;
	uint8_t  icon = 0; ///< Weapon shown, values from 0xF1 mean the icon is sparkling
	int16_t  iconRows = 0; ///< Visible rows of the icon, -1 = start sparkling
	uint16_t sparkleA = 0, sparkleB = 0; ///< Seeds of the sparkling

};


struct Position { int16_t x, y; }; ///< In pixels

/// Bird that accompanies the player
struct Bird {

	int16_t  state; ///< 0 = none, < 0 = flying off
	int16_t  x, y;
	uint16_t shotTick; ///< When it last fired
	uint16_t trailPos;
	Position trail[TRAIL]; ///< Where the player has been

};


/**
 * JJ1 level simulation
 *
 * One object is used for a whole game. Its state is public, to be read when drawing.
 */
class Sim {

	public:

		// Level

		LevelData level; ///< The level as loaded
		uint16_t  map[MAP_COLS * MAP_ROWS]; ///< Current tiles, see LevelData::map
		uint8_t   blockMask[256][8]; ///< Current solid cells
		uint8_t   blockPicture[256]; ///< Block whose picture to draw for each block
		EventDef  events[EVENTS];
		uint8_t   spawned[MAP_COLS * MAP_ROWS]; ///< For each tile: 0 = event not started, 1 = actor alive, 2 = over
		uint16_t  heroAnims[HERO_ANIMS]; ///< Player animations in the current costume

		// Game

		int      difficulty = NORMAL;
		bool     leaveUnneeded = false; ///< Option: pickups that would be of no use are left alone
		bool     manyBirds = false; ///< Option: the player can have more than one bird
		int32_t  score = 0; ///< In tens of points
		int16_t  lives = 3; ///< -1 = game over
		int      bonusMap = -1; ///< Number of the next bonus stage, if there has been one before
		int      worldCount = 0; ///< Worlds visited
		int      lastWorld = NO_WORLD; ///< World of the previous level
		bool     newWorld = false; ///< Whether the level is in a world other than that of the previous level
		bool     cheated = false; ///< Whether a cheat has been used in this game
		uint16_t ammo[WEAPONS] = {};
		uint8_t  weapon = WEAPON_BLASTER;
		bool     fastFire = false;
		int16_t  fireInterval = 10;

		// Time

		uint16_t tick = 0; ///< Passes since the start of the level
		uint8_t  frameParity = 1; ///< Odd and even frames
		uint8_t  gravityTick = 0; ///< 1 in every fourth pass
		uint32_t clock = 0; ///< Timer ticks, at 70 Hz
		int16_t  timeLeft = 0; ///< "Seconds"
		int16_t  subSecond = 0; ///< Ticks until the next second
		uint32_t randomSeed = 0;

		// Level state

		uint16_t levelEndTimer = 0; ///< > 0 = the level has ended
		uint8_t  result = RESULT_NONE;
		uint8_t  nextLevel = 0, nextWorld = 0;
		bool     bonusWarp = false;
		uint16_t enemiesKilled = 0;
		int16_t  itemsCollected = 0;
		int16_t  waterLevel = 0; ///< Water line, including waves
		int16_t  waterBase = 0, waterTarget = 0; ///< Water line, excluding waves
		int16_t  flashTimer = 0;
		bool     warping = false;
		int16_t  warpX = 0, warpY = 0;
		int16_t  respawnTimer = 0;
		uint16_t checkpointCamX = 0;
		int16_t  checkpointX = 0, checkpointY = 0, checkpointCamY = 0;

		// Tally

		int16_t  timeBonus = 0, perfectBonus = 0;
		int16_t  enemyPercent = 0, itemPercent = 0;
		int16_t  enemyPercentShown = 0, itemPercentShown = 0;
		int16_t  tallyTicks = 0;
		uint16_t tallyPhase = 0;

		// Message

		std::string message;
		int16_t     messageY = 0; ///< <= -20 = not shown
		int16_t     messageTimer = 0; ///< 0xFF = stays

		// Camera

		int16_t  cameraMode = CAMERA_FOLLOW;
		uint16_t scrollX = 0; ///< In pixels
		uint16_t scrollCol = 0; ///< In columns
		int16_t  scrollY = 0;
		int16_t  scrollDX = 0, scrollDY = 0; ///< Pixels scrolled in this pass
		int16_t  cameraTargetX = 0, cameraTargetY = 0;
		int16_t  lookOffset = 0; ///< By looking up or down
		int16_t  lookCounter = 0;
		int16_t  shakeFrames = 0, shakeX = 0, shakeY = 0;

		// Player

		int16_t  playerX = 0, playerY = 0; ///< Pixels
		int16_t  playerCol = 0; ///< playerX in columns
		int16_t  speedX = 0, speedY = 0; ///< Pixels per pass
		int16_t  jumpSpeed = 0; ///< Speed of jump or fall, < 0 = up
		int16_t  jumpPower = 0; ///< Initial jumpSpeed
		bool     facingRight = true;
		int16_t  energy = 32, maxEnergy = 32;
		uint16_t invincibleTime = 0;
		int16_t  hurtTimer = 0;
		uint8_t  deathTimer = 0;
		int16_t  deathFrame = 0;
		bool     knockedBack = false, hitFacing = false, hurt = false;
		int16_t  shieldHits = 0;
		bool     singleShield = false;
		uint16_t speedBoost = 0;
		uint16_t flyMode = FLY_NONE;
		uint16_t idleTimer = 0;
		bool     crouching = false;
		uint8_t  heroAnim = HA_WALKR; ///< Animation
		uint16_t playerFrame = 0;

		Bird     birds[BIRDS]; ///< The first ones are those that the player has

		// Boss

		int16_t  bossEnergy = 0; ///< 0 = no bar
		uint8_t  bossBarFrame = 0;

		// Things

		Actor    actors[ACTORS];
		bool     actorUsed[ACTORS];
		uint8_t  actorHitTimer[ACTORS]; ///< Passes left of the flash after a hit
		Shot     shots[SHOTS];
		Effect   effects[EFFECTS];
		Spark    sparks[SPARKS];
		Sparkle  sparkles[SPARKLES];
		Bridge   bridges[BRIDGES];

		Panel    panel;

		uint8_t localPlayerColour = 0;
		void previewEvents(int x, int y, int width, int height, std::vector<DrawItem>& items) const;
		std::vector<DrawItem> bossOutline; ///< Linked HUD sprites relative to the energy fill.
		std::vector<DrawItem> drawQueue; ///< What to draw after this pass


		Sim ();

		/// Who to tell about sounds and fades
		void setOutput (SimOutput* newOutput) { output = newOutput? newOutput: &silence; }

		// Game

		void newGame ();
		void resetPlayer ();
		int  startLevel (const char* fileName, int pathType);
		void startMacro (const uint8_t* data, int length, int initialX);
		bool isMacroPlaying () const { return macro; }
		void planDemo (int width, int height);
		void pass (const Controls& controls);
	// Only live single-player games extend damage beyond the DOS camera.
	bool extendedDamage = true;
	bool liveViewport = false;
	int shotViewWidth = VIEW_COLS * 4, shotViewHeight = VIEW_ROWS + 1;
	int viewLeft(int width) const { return viewLeftAt(scrollX, width); }
	int viewTop(int height) const { return viewTopAt(scrollY, height); }
	static int viewLeftAt(int scrollX, int width);
	static int viewTopAt(int scrollY, int height);
		static int sine (int angle);
		bool isEnding () const { return levelEndTimer > 0; }
		bool isOver () const { return levelEndTimer > 0x40; }

		/// Whether or not any part of the view is under water
		int waterViewTop() const { return wideSolo() ? viewTop(shotViewHeight) : scrollY; }
		int waterViewBottom() const { return waterViewTop() + (wideSolo() ? shotViewHeight - 1 : VIEW_ROWS); }
		bool isWaterInView () const { return level.hasWater() && waterViewBottom() >= waterLevel; }

		/// Brightness (0 - 255) at the depth of the view, in deep water
		int  getWaterLight () const { return (scrollY - waterLevel > 510)? 0: 255 - ((scrollY - waterLevel) / 2); }
		void cheat (Cheat number);
		void endLevel (LevelResult newResult, int timer);
		int  random (int range);

		// Multiplayer games

		void finishLevel ();
		void restartLevel ();
		void hitByShot (int spriteNo, int x, int y);
		void receiveTile (int index, uint16_t tile);
		void drawPlayer (int number, int x, int y, int anim, int frame);
		void drawShot (int spriteNo, int x, int y);

		static int traceMacro (const char* macroFileName, const char* traceFileName);
		bool noActors = false; ///< winjazz64-sim: no actors start from map cells
		static int runScript (const char* levelFile, int difficulty, const char* scriptFile, const char* traceFileName);

	private:

		/// Place in the level, in the map arrays
		static int cell (int col, int row) { return ((col * MAP_ROWS) + row) & ((MAP_COLS * MAP_ROWS) - 1); }

		SimOutput  silence;
		SimOutput* output = &silence;

		// Input

		Controls       keys; ///< The current pass's
		const uint8_t* macro = nullptr; ///< Recorded input
		bool           demo = false; ///< Stays set when the recording is over
		int            macroLength = 0, macroPos = 0;
		int8_t         padX = 0, padY = 0; ///< Recorded input is like a joystick, polled every fourth pass
		bool           padFire = false, padJump = false, padSwap = false;

		// Clock

		uint32_t clockFraction = 0;

		// Actors

		bool     drawn = false; ///< The current actor has been drawn, or does not want to be
		uint8_t  drawShift = 0, drawAttr = 0; ///< How to draw the current actor
		int16_t  actorsPrevious = 0; ///< Number of actors in the previous pass
		int      bossActor = 0;
		int16_t  bossDeathTimer = 0;
		bool     bossHitGuard = false; ///< The next hit does not trigger the boss' death
		bool     enemyInRange = false; ///< Of the birds
		int16_t  eggsLeft = 0, owlX = 0, owlY = 0, owlDirection = 0, owlTargetX = 0; ///< Owl boss
		bool     savedBlockUsed[16] = {}; ///< Destructible tiles

		// Player's surroundings

		bool     feetFree = false, headFree = false, noFloorNear = false, noFloorFar = false;
		bool     ledgeLeft = false, ledgeRight = false;
		bool     inOneWayTile = false;
		bool     inWind = false;
		int16_t  windX = 0, windY = 0;
		uint8_t  windSnap = 0; ///< The wind sets the player's speed at once
		uint16_t windSoundTick = 0;
		bool     onBridge = false, onPlatform = false;
		int      platformSide = 0; ///< < 0, > 0 = the player overhangs the platform's end
		int      platformActor = 0;
		int16_t  platformPhaseDX = 0, platformDX = 0, platformDY = 0; ///< The platform's motion in this pass

		// Player's actions

		bool     jumpActive = false; ///< Releasing the jump key has an effect
		bool     jumpFromPad = false;
		bool     swimming = false;
		uint16_t jumpAnimPhase = 0;
		uint16_t lastJumpTick = 0;
		uint16_t lastShotTick = 0;
		bool     fireHeld = false, shotThisPass = false;
		uint16_t wallPushTicks = 0;
		bool     bored = false;
		uint8_t  deathSparkAnim = SPARK_ANIM;
		uint8_t  invincibleSound = 0;
		int16_t  savedJumpPower = 0;
		int16_t  maxSpeedX = 10, maxSpeedY = 8;
		int16_t  timeLimit = 0;
		Position heroTrail[8];
		uint8_t  heroTrailPos = 0;
		uint8_t  sparkleHead = 0;
		int16_t  orbitPhase = 0;

		// Camera

		static constexpr int RING_FIRST = 0xAD4, RING_LAST = 0x4590, RING_SIZE = 0x3ABC, RING_ROW = 84;

		int16_t  scrollRequestX = 0, scrollRequestY = 0;
		int16_t  scrollHistory[2] = {};
		int      scrollHistoryPos = 0;
		int      ringPos = RING_FIRST; ///< Position of the original's view in video memory
		uint16_t windowCol = 0, windowRow = 0; ///< Tile at the top left of the view
		uint16_t windowPrevCol = 0, windowPrevRow = 0;

		// Collisions

		int16_t  boxL = 0, boxT = 0, boxR = 0, boxB = 0; ///< The player


		// jj1sim.cpp: levels, passes, camera

		void     updateClock ();
		void     updateTimers ();
		void     updateWater ();
		void     updateCamera ();
		void     scroll ();
		void     updatePanel ();
		void     updateEnergyBar ();
		void     updateTally ();
		void     finishTally ();
		void     updateMessage ();
		void     updatePresentation ();
		void     initTileWindow ();
		void     updateTileWindow ();
		// Visual look-ahead is independent of the DOS camera and the actor pool.
		uint32_t previewClock = 0;
		std::vector<int> retiredTiles;
		void     stageEnemy(Actor& actor) const;
		void     appendSnakeTail(const Actor& actor, std::vector<DrawItem>& items, int attr) const;
		// jj1simdemo.cpp: enemies outside of the active window of a demo, for display only
		struct DemoPose { int16_t x, y; uint8_t shift, anim, frame, attr; };
		struct DemoTrack { int tile = 0, first = 0; std::vector<DemoPose> poses; };
		std::vector<DemoTrack> demoTracks;
		const DemoPose* demoPose (const DemoTrack& track) const;

		void     previewActor(const Actor& actor, std::vector<DrawItem>& items) const;
		int      dormantEvent(int col, int row) const;
		void     appendAnimation(std::vector<DrawItem>& items, int anim, int x, int y, int frame, int shift, int attr) const;
		void     activateTile (int col, int row, bool entering = true, bool ahead = false);
		struct ActiveArea {
			int left = 0, top = 0, right = 0, bottom = 0;
			bool contains(int x, int y) const {
				return x >= left && x < right && y >= top && y < bottom;
			}
		} activeArea;
		bool wideSolo() const { return liveViewport && !macro && !demo && extendedDamage; }
		void activateVisibleArea();
		bool keepVisible(const Actor& actor) const;
		void     startLevelEnd (int camX, int camY);
		int      eventAt (int col, int row) const { return (map[cell(col, row)] >> 8) & 0x7F; }
		void     clearEvent (const Actor& actor) { map[cell(actor.startX, actor.startY)] &= 0x80FF; }
		void     showMessage (const char* text);

		// jj1simhero.cpp: player

		void     probeSurroundings ();
		void     sampleMacro ();
		void     handleInput ();
		void     accelerate ();
		void     handleJump ();
		void     handleWeapons ();
		void     chooseAvailableWeapon ();
		void     handleIdling ();
		void     applyWind ();
		void     moveX ();
		void     moveY ();
		void     chooseHeroAnim ();
		void     ridePlatform ();
		void     updateHero ();
		void     hurtHero ();
		void     die ();
		void     loseLife ();
		void     collideWithActors ();
		bool     landOnPlatform (const Actor& actor);
		void     touch (Actor& actor, int number);
	void     centerCheckpoint();
	std::vector<Actor> shotPickups;
		void     collect (const Actor& actor);
		bool     inBlastView(const Actor& actor) const;
		void     detonate ();
		void     dropBoard ();
		void     updateSparkles ();
		int      nextBird () const;
		Bird*    newBird ();
		void     updateBird (int number);
		bool     isUnneeded (const Actor& actor) const;

		bool     pressingLeft () const { return keys.left || (padX == -1); }
		bool     pressingRight () const { return keys.right || (padX == 1); }
		bool     pressingUp () const { return keys.up || (padY == -1); }
		bool     pressingDown () const { return keys.down || (padY == 1); }
		bool     underWater () const { return playerY > waterLevel; }
		void     playHeroSound (int sound) { output->playSound(sound, facingRight? 0x14: 0x3C); }
		void     playSoundAt (int sound, int x) { output->playSound(sound, x - scrollCol); }

		// jj1simshots.cpp: shots, effects, animations

		static int sinMul (int radius, int angle);
		static int cosMul (int radius, int angle);
		bool     cellFree (int x, int y) const; ///< x in columns, y in pixels
		void     queueAnim (int anim, int x, int y, int frame, int shift, int attr);
		void     queueSprite (int sprite, int x, int y, int shift, int attr);
		bool     animHits (int anim, int x, int y, int frame, int left, int top, int right, int bottom) const;
		bool     actorHitsHero (const Actor& actor) const;
		bool     spriteHitsHero (int spriteNo, int x, int y) const;
		bool     spriteHitsActor (int spriteNo, int x, int y, const Actor& actor) const;
		void     setHeroBox ();
		void     spawnActor (int event, int col, int y, int facing);
		void     spawnEffect (Effect::Motion motion, int x, int y, int speedX, int speedY, int anim);
		void     spawnSpark (int x, int y, int anim, int flags);
		int      shotAim (int x, int y, int facing, int type, bool aimOnly);
		Shot*    freeShot ();
		void     fireShot (int x, int y, int direction, int type, bool player);
		struct Wound { int tile; int8_t hp; uint8_t segments; };
	std::vector<Wound> wounds;
	// Path offsets span 128 four-pixel columns and 128 rows, plus sprite margins.
	static constexpr int previewPadX = 20, previewPadY = 8;
	void     applyWound(Actor& actor) const;
	void     stagePreview(Actor& actor, int id, int col, int row) const;
	bool     hitExtendedTarget(Shot& shot);
	bool     advanceExtendedShot(Shot& shot, bool draw);
	struct ShotTrail { Shot shot; int remaining; };
	std::vector<ShotTrail> shotTrails;
	void     advancePlayerShot(Shot& shot, int blast, bool visual);
	void     updateShots ();
		void     updatePlayerShot (Shot& shot, int blast);
		void     updateEnemyShot (Shot& shot);
		void     hitActor (Actor& actor, int number, Shot& shot, int blast);
		void     killActor (Actor& actor, int number, int x, int y, int anim);
		void     shortenSnake (Actor& actor, int direction);
		void     damageBlock (const Actor& actor);
		void     updateEffects ();
		void     updateSparks ();

		// jj1simactors.cpp: actors

		void     updateActors ();
		void     updateActor (Actor& actor);
		bool     fireActor (Actor& actor);
		void     animateActor (Actor& actor);
		void     moveActor (Actor& actor, int spriteNo, int foot);
		void     removeDistant (Actor& actor);
		void     releaseActor (const Actor& actor);
		void     clearActors ();
		void     startBridge (Actor& actor);
		void     updateBridge (const Actor& actor);
		void     faceHero (Actor& actor);
		bool     canWalk (const Actor& actor, int x, int height, int foot) const;
		void     walkOnLedge (Actor& actor, int spriteNo, int foot);
		void     chaseOnLedge (Actor& actor, int spriteNo, int foot, bool shy);
		void     walk (Actor& actor, int spriteNo, int foot, bool follow);
		bool     followPath (Actor& actor, int number);
		static void placeOnPath (const Actor& actor, const uint16_t* path, int pos, int16_t& x, int16_t& y);
		void     moveSnake (Actor& actor);
		void     swing (Actor& actor, int dx, int dy);
		void     moveChain (Actor& actor, int angle);
		void     moveRoller (Actor& actor, int foot);
		void     moveLauncher (Actor& actor, int spriteNo);
		void     moveBouncer (Actor& actor);
		void     moveBubbleSource (Actor& actor, int foot);
		void     moveBubble (Actor& actor);
		void     moveCrawlShot (Actor& actor, int spriteNo, int foot);
		void     drawDry (const Actor& actor);

		int      slot (const Actor& actor) const { return static_cast<int>(&actor - actors); }
		uint8_t& spawnState (const Actor& actor) { return spawned[cell(actor.startX, actor.startY)]; }

		// jj1simtrace.cpp

		void     traceState (FILE* file) const;

		// jj1simbosses.cpp: bosses

		void     updateDeadBoss (Actor& actor);
		void     updateDeadDevan (Actor& actor);
		void     endBoss (Actor& actor, int camX, int camY);
		void     moveBoss (Actor& actor, int spriteNo, int foot);
		void     moveDevonShip (Actor& actor, int spriteNo);
		void     moveDashBoss (Actor& actor);
		void     moveBigBoss (Actor& actor);
		void     moveOwlBoss (Actor& actor);
		void     moveOwlEgg (Actor& actor, int foot);
		void     moveTankBoss (Actor& actor, int spriteNo, int foot);
		void     moveSlamBoss (Actor& actor);
		void     moveZoonikBoss (Actor& actor);
		void     moveDevanBoss (Actor& actor);
		void     moveDevanBird (Actor& actor);
		void     moveSubmarineBoss (Actor& actor);
		void     moveSpikeMine (Actor& actor);
		void     shakeBoss (Actor& actor, int range);
		void     spawnBossPieces (int x, int y, int anim, int count);
		void     setTile (int col, int row, int tile);
		void     spawnMinion (int event, int x, int y, int parent, int phase);

};

} // namespace jj1

#endif
