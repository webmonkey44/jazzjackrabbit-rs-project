
/**
 *
 * @file jj1leveldata.h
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
 * The contents of a JJ1 level file, and of the sprite files that go with it.
 *
 * Distances: a column is 4 pixels wide; a tile is 8 columns by 32 pixels. The original positions everything but the
 * player horizontally in columns, and so does the simulation.
 *
 */

#ifndef _JJ1LEVELDATA_H
#define _JJ1LEVELDATA_H


#include <array>
#include <cstdint>
#include <string>
#include <vector>


namespace jj1 {

constexpr int MAP_COLS = 256; ///< Tiles per map row
constexpr int MAP_ROWS = 64; ///< Tiles per map column
constexpr int EVENTS = 128; ///< Event definitions (127 in the file)
constexpr int ANIMS = 129; ///< Animations (128 in the file, 1 invisible block)
constexpr int SHOT_TYPES = 32;
constexpr int PATHS = 16;
constexpr int PATH_POINTS = 256;
constexpr int SPRITES = 293;
constexpr int NO_SPRITE = 255; ///< Animation frame that shows nothing
constexpr int BLANK_SPRITE = 254; ///< Invisible sprite, the size of a tile
constexpr int BLOCK_ANIM = 128; ///< Animation showing BLANK_SPRITE
constexpr int SPRITE_KEY = 254; ///< Transparent pixel in sprites
constexpr int SAVED_BLOCKS = 240; ///< Blocks from here on are private copies made for destructible tiles

/// Animation. The layout matches the level file.
struct AnimDef {

	static constexpr int FRAMES = 19;

	int8_t  hotX, hotY; ///< Where shots and spawned actors leave the sprite
	uint8_t next; ///< Animation drawn along with this one, 0 = none
	int8_t  nextDX, nextDY; ///< Offset of the next animation
	int8_t  footOffset; ///< Distance from origin to base
	uint8_t count; ///< Number of frames
	uint8_t frames[FRAMES]; ///< Sprites
	int8_t  offsetX[FRAMES]; ///< In columns
	int8_t  offsetY[FRAMES]; ///< In pixels

	/**
	 * Wrap a frame counter.
	 *
	 * @param frame Any frame number
	 *
	 * @return Frame number within the animation, or -1 if it has none
	 */
	int wrap (int frame) const {

		return count? (frame & 0x7FFF) % count: -1;

	}

};

static_assert(sizeof(AnimDef) == 64, "AnimDef must match the level file");


/// How an actor moves (EventDef::kind)
enum Kind {

	KIND_STILL = 0x00, ///< Stands, faces the player
	KIND_FALLER = 0x01, ///< Falls through everything
	KIND_LEDGE_WALKER = 0x02, ///< Walks, turns at walls and ledges
	KIND_LEDGE_CHASER = 0x03, ///< The same, towards the player
	KIND_WALKER = 0x04, ///< Walks, falls off ledges, turns at walls
	KIND_PATH_FLYER = 0x06, ///< Repeats a level path
	KIND_SNAKE = 0x07, ///< Path flyer with a tail, lethal hits first cost tail segments
	KIND_AIM_FLYER = 0x08, ///< Flies to where its shot would hit the player
	KIND_SINKER = 0x0B, ///< Falls to the floor, then faces the player
	KIND_SIDE_MOVER = 0x0C, ///< Left and right between walls
	KIND_UP_DOWN_MOVER = 0x0D, ///< Up and down between walls
	KIND_PACER = 0x0E, ///< Left and right around its origin
	KIND_VERT_CHASER = 0x0F, ///< Squid: sinks and rises to the player's height
	KIND_FLY_ACROSS = 0x10, ///< Flies straight, rearms its tile when off screen
	KIND_SLIME_DROP = 0x14,
	KIND_SCENERY = 0x15, ///< Destructible tile
	KIND_STONE_RAIN = 0x16, ///< Falls again and again from a random column, fires downwards
	KIND_FLIP_TILES = 0x17, ///< Animated foreground tile
	KIND_ROLLER = 0x18, ///< Rests until shot, then rolls
	KIND_WIND_ZONE = 0x19, ///< Tile: wind or belt
	KIND_SPRING = 0x1A, ///< Launches the player
	KIND_FLOATER = 0x1B, ///< Floats on the water line
	KIND_BRIDGE = 0x1C,
	KIND_CHAIN_SPINNER = 0x1D, ///< Ball on a chain, full circles
	KIND_CHAIN_PENDULUM = 0x1E, ///< Ball on a chain, swinging
	KIND_GLIDER = 0x1F, ///< Sine in x and y
	KIND_PENDULUM = 0x20, ///< Swinging without a chain
	KIND_SHY_FLYER = 0x21, ///< Approaches while the player looks away
	KIND_JUMPER = 0x22, ///< Jumps up from its origin
	KIND_SHY_WALKER = 0x23, ///< Like KIND_SHY_FLYER on the ground
	KIND_HERO_WALKER = 0x24, ///< KIND_WALKER that stays near the player
	KIND_TUBE_OPEN = 0x25, ///< Tile: push tube, drawn over the sprites with transparent pixels
	KIND_TUBE_CLOSED = 0x26, ///< Tile: push tube, opaque
	KIND_DROP_PLATFORM = 0x27, ///< Falls while ridden
	KIND_XRAY = 0x28, ///< Tile: recolours the sprites on it
	KIND_DEVON_SHIP = 0x29, ///< Boss
	KIND_MIRROR_A = 0x2A, ///< Reflecting floor, palette 0x20
	KIND_MIRROR_B = 0x2B, ///< Reflecting floor, palette 0x30
	KIND_DASH_BOSS = 0x2C,
	KIND_MERGE_TILE = 0x2D, ///< Tile: over the sprites, its colours from 0x80 on translucent
	KIND_BIG_BOSS = 0x2E,
	KIND_CRAWL_SHOT = 0x2F, ///< Shot that runs along the floor
	KIND_OWL_BOSS = 0x30,
	KIND_TANK_BOSS = 0x31,
	KIND_BOUNCER = 0x32, ///< Bouncing ball, dies at a wall
	KIND_OWL_EGG = 0x33, ///< Egg of the owl boss
	KIND_SLAM_BOSS = 0x34,
	KIND_WATER_WALKER = 0x35, ///< KIND_LEDGE_WALKER while under water
	KIND_SWIMMER = 0x36, ///< Path flyer while under water
	KIND_TURNER = 0x37, ///< Turns to the player at intervals
	KIND_LAUNCHER = 0x38, ///< Catches the player and throws them up
	KIND_BUBBLE_SOURCE = 0x39, ///< Under water: shoots in bursts; out of it: invisible
	KIND_BUBBLE = 0x3A, ///< Rises to the water line
	KIND_ZOONIK_BOSS = 0x3B,
	KIND_DEVAN_BOSS = 0x3C, ///< Devan's machine
	KIND_DEVAN_BIRD = 0x3D, ///< Bird let out by Devan's machine
	KIND_SUBMARINE_BOSS = 0x3E, ///< Devan in a bubble submarine
	KIND_SPIKE_MINE = 0x3F ///< Circles the submarine boss

};

/// What touching an actor, or standing in a tile, does (EventDef::modifier)
enum Modifier {

	MOD_ENEMY = 0x00, ///< Hurts while it has hit points
	MOD_INVINCIBILITY = 0x01,
	MOD_CARROT = 0x02,
	MOD_FULL_ENERGY = 0x03,
	MOD_EXTRA_LIFE = 0x04,
	MOD_HIGH_JUMP = 0x05,
	MOD_PLATFORM = 0x06, ///< Carries the player
	MOD_NOTHING = 0x07, ///< No effect, removed when shot
	MOD_BOSS = 0x08, ///< Hurts, has an energy bar, its death ends the level
	MOD_TIME = 0x09,
	MOD_CHECKPOINT = 0x0A,
	MOD_ITEM = 0x0B,
	MOD_FAST_FIRE = 0x0C,
	MOD_WARP = 0x0D, ///< Moves the player to another tile
	MOD_UNUSED_AMMO_10 = 0x0E,
	MOD_TOASTER_15 = 0x0F,
	MOD_ROCKET_15 = 0x10,
	MOD_LAUNCHER_15 = 0x11,
	MOD_TOASTER_2 = 0x12,
	MOD_ROCKET_2 = 0x13,
	MOD_LAUNCHER_2 = 0x14,
	MOD_UNUSED_AMMO_1 = 0x15,
	MOD_COSTUME_0 = 0x16,
	MOD_COSTUME_1 = 0x17,
	MOD_COSTUME_2 = 0x18,
	MOD_COSTUME_3 = 0x19,
	MOD_SPEED_BOOST = 0x1A,
	MOD_LEVEL_END = 0x1B,
	MOD_WIND_FLOOR = 0x1C, ///< Wind for a player standing in the tile
	MOD_SPRING = 0x1D, ///< Launches the player
	MOD_TNT = 0x1E,
	MOD_WATER_VALVE = 0x1F, ///< The water line moves to the actor
	MOD_WIND = 0x20, ///< Wind for a player in the tile
	MOD_SHIELD_1 = 0x21,
	MOD_BIRD = 0x22,
	MOD_AIRBOARD = 0x23,
	MOD_SHIELD_4 = 0x24,
	MOD_BONUS_WARP = 0x25,
	MOD_DROP_AIRBOARD = 0x26,
	MOD_SPECIAL_15 = 0x27,
	MOD_SPECIAL_2 = 0x28,
	MOD_SECRET_EXIT = 0x29,
	MOD_BOUNCE = 0x2B ///< Like MOD_SPRING, without animation

};

/// Events with a meaning of their own, instead of a definition
enum MapEvent {

	EVENT_ONE_WAY = 0x7A, ///< The player can jump up through the tile
	EVENT_FRONT_FLIP = 0x7B, ///< Foreground, two alternating blocks
	EVENT_FRONT_OPAQUE = 0x7C, ///< Foreground
	EVENT_FRONT_KEYED = 0x7D, ///< Foreground with transparent pixels
	EVENT_SPIKES = 0x7E ///< Hurts the player

};

/// Level event, the template for an actor. The layout matches the level file.
struct EventDef {

	uint8_t difficulty; ///< Lowest difficulty; 3 = easy and turbo, 4 = normal only, 5 = easy and normal
	uint8_t shots; ///< Number of shots, 0 = unlimited
	uint8_t inFront; ///< 0, or 0x80 to be drawn in front of the foreground tiles
	uint8_t riseAnim; ///< Animation that rises from a collected pickup, 0 = none
	uint8_t kind; ///< Movement, see Kind
	uint8_t walkL, walkR; ///< Animations when facing left or right
	uint8_t animFrame; ///< Frame of the current animation
	int8_t  facing; ///< < 0 = left. In a template it is also the speed of springs, wind and rotation
	int8_t  hitPoints; ///< 0 = cannot be shot
	uint8_t modifier; ///< Effect on the player, see Modifier
	uint8_t score; ///< Tens of points
	uint8_t fireType; ///< Shot type
	uint8_t fireSpeed; ///< Passes between shots, 0 = never
	uint8_t fireTimer;
	uint8_t moveDelay; ///< Passes between steps, less one
	uint8_t moveTimer;
	uint8_t animSpeed; ///< Passes between frames, less one
	uint8_t animTimer;
	uint8_t unused;
	uint8_t eventNo; ///< This event's number; in actors made by actors, the slot number
	uint8_t sample; ///< Sound when killed, collected or triggered

	/// Parameters. Their meaning depends on the kind.
	union {

		uint8_t par[6];

		/// Path followers and snakes
		struct { uint8_t no, segments, tailAnim, segmentAnim, segmentGap, pos; } path;

		/// Destructible tiles: tile after the last hit and after earlier ones, own tile, saved block
		struct { uint8_t deadTile, hitTile, unused[2], ownTile, slot; } block;

		/// Bridges: planks, sag in pixels, plank distance in columns, bridge number
		struct { uint8_t planks, sag, step, unused[2], no; } bridge;

		/// Gliders and pendulums: radii in pixels, speeds, start angles / 4
		struct { uint8_t radiusX, radiusY, speedX, speedY, phaseX, phaseY; } orbit;

		/// Chains: sprites of hub and links, number of links, pixels between links, start angle / 4
		struct { uint8_t hubSprite, linkSprite, links, gap, phase, unused; } chain;

		/// State machines: passes of screen shake left, vertical speed, passes in this state, state
		struct { uint8_t unused[2], shake; int8_t speedY; uint8_t time, state; } machine;

		/// Springs: animation after a bounce, whether bouncing, whether it vanishes after use
		struct { uint8_t bounceAnim, bouncing, unused[3], oneShot; } spring;

		/// Walkers that fall off ledges: fall speed, 0 = on the ground
		struct { uint8_t fallSpeed, unused[5]; } walker;

		/// Jumpers: start speed, passes between jumps, pass counter, whether ready
		struct { uint8_t speed, wait, unused0, time, ready, unused1; } jumper;

		/// Drop platforms: passes until the drop, pass counter, fall speed
		struct { uint8_t delay, timer, speed, unused[3]; } drop;

		/// Launchers: passes of holding, countdown (0xFF = recovering), catch depth, recovery countdown
		struct { uint8_t hold, holdTimer, catchDepth, unused[2], rearm; } launcher;

		/// Water kinds: animations out of the water, path number
		struct { uint8_t dryAnimL, dryAnimR, path, unused[3]; } swimmer;

		/// Bouncing ball: vertical speed, shake countdowns, rebound speed, whether started
		struct { int8_t speedY; uint8_t unused, shakeX, shakeY; int8_t rebound; uint8_t started; } ball;

		/// Minions: start angle / 4, slot of the boss, fall speed
		struct { uint8_t phase, parent, fallSpeed, unused[3]; } minion;

		/// Pacers: steps per leg, steps made
		struct { uint8_t length, unused[4], step; } pacer;

		/// Devon's ship: radii and angle of flight, vertical speed of the hops, passes stuck in the floor
		struct { uint8_t radiusX, radiusY, phase, unused; int8_t hopSpeed; uint8_t stuck; } ship;

		/// Dashing boss: step counter, phase, target tile column
		struct { uint8_t unused[2], step, phase, tile, unused1; } dash;

		/// Owl eggs: shell animation and fall speed; the last four bytes are machine state
		struct { uint8_t shellAnim, fallSpeed, unused[4]; } egg;

		/// Owl boss: eggs laid and frame of its carried egg
		struct { uint8_t laid, unused[2], eggFrame, unused1[2]; } owl;

		/// Zoonik: alternates running and vanishing; animation frame lives in the event template
		struct { uint8_t nextRight, nextLeft, unused, burstTime, entered, state; } zoonik;

		/// Devan's machine: timers of its two decorations and the original hit points
		struct { uint8_t unused, shockTime, guardTime, fullHealth, unused1[2]; } devan;

		/// Submarine: whirlpool animation period, mine radius, initialization flag
		struct { uint8_t unused, period, radius, started, unused1[2]; } submarine;

		/// Turning kinds: period, counter
		struct { uint8_t delay, timer, unused[4]; } turner;

		/// Burst firing: length, counter
		struct { uint8_t length, unused[4], timer; } burst;

	};

	uint8_t deathSparkL, deathSparkR; ///< Animation at death, 0 = default; bit 7 = flying pieces instead
	uint8_t fireL, fireR; ///< Animations while firing

};

static_assert(sizeof(EventDef) == 32, "EventDef must match the level file");


/// Background of a level (LevelData::theme)
enum Theme {

	THEME_PLAIN = 0,
	THEME_DARK_BLOCKS = 1, ///< Some tiles have no sky
	THEME_SKY = 2, ///< Sky with a scrolling gradient. Some tiles have no sky
	THEME_BLUE_WATER = 3,
	THEME_GREEN_WATER = 4,
	THEME_NEGATIVE_WATER = 5,
	THEME_VIOLET_WATER = 6,
	THEME_YELLOW_WATER = 7,
	THEME_PATTERN = 8, ///< Background of moving colours
	THEME_DIAGONAL = 9,
	THEME_CYCLING = 10,
	THEME_DEEP_WATER = 11 ///< THEME_BLUE_WATER, darker with depth

};

/// How a shot type's entries are used (ShotType::pattern)
enum ShotPattern {

	SHOT_DIRECTED = 0, ///< Entries are chosen by direction
	SHOT_ANY = 1, ///< All entries are used
	SHOT_DEBRIS_A = 2, ///< One falling piece, drifting in the direction
	SHOT_DEBRIS_B = 3, ///< One falling piece
	SHOT_CARRIED = 4 ///< By direction; the shot bounces and adds the player's speed

};

/// Weapon or enemy shot, up to four at once. The layout matches the level file.
struct ShotType {

	static constexpr int SHOTS = 4;

	uint8_t sprite[SHOTS]; ///< 0 = unused
	int8_t  speedX[SHOTS]; ///< Columns per pass
	int8_t  speedY[SHOTS]; ///< Pixels per pass
	uint8_t mode[SHOTS]; ///< Class bits for Shot::tag, or 4 to start an actor
	uint8_t hitAnim, hitSound; ///< On impact
	uint8_t pattern; ///< See ShotPattern
	uint8_t fireSound;

};

static_assert(sizeof(ShotType) == 20, "ShotType must match the level file");


/// Slots of the player's animation set. Pairs are left, right.
enum HeroAnim {

	HA_WALKL = 0, HA_WALKR, HA_JUMPL, HA_JUMPR, HA_SPINL, HA_SPINR, HA_SHOOTL, HA_SHOOTR, HA_CROUCHL, HA_CROUCHR,
	HA_FALLL, HA_FALLR, HA_HURTL, HA_HURTR, HA_LEANL, HA_LEANR, HA_BOARDL, HA_BOARDR, HA_STANDL, HA_STANDR,
	HA_BORED, HA_EDGEL = 22, HA_EDGER, HA_LOOKUP, HA_LOOKDOWN, HA_SWIML, HA_SWIMR, HA_RUNL, HA_RUNR,
	HA_DIE, HA_SKIDL = 32, HA_SKIDR, HA_STOPL, HA_STOPR, HA_SPRINGR, HA_SPRINGL,
	HERO_ANIMS = 44

};


/// Sprite, with the metrics used in collisions
struct SpriteFrame {

	uint8_t              cols = 0; ///< Width in columns
	uint8_t              rows = 0; ///< Height in pixels
	uint8_t              offsetX = 0; ///< In columns
	uint8_t              offsetY = 0; ///< In pixels
	int                  pixelRows = 0; ///< Height of the picture (masked sprites have a row more than they count)
	std::vector<uint8_t> pixels; ///< 8-bit picture, cols * 4 pixels wide, SPRITE_KEY = transparent

};


/// Level file contents
struct LevelData {

	int world = 0; ///< File extension
	int number = 0;

	std::array<uint16_t, MAP_COLS * MAP_ROWS> map; ///< By columns. Bits 0-7 block, 8-14 event, 15 no sky
	std::array<uint8_t, 256>                blockFlags;
	uint8_t                                 blockMask[256][8]; ///< Solid 4x4 pixel cells, bit 0 = left
	uint16_t                                paths[PATHS][PATH_POINTS]; ///< Length, then offsets: x high byte, y low byte
	EventDef                                events[EVENTS];
	AnimDef                                 anims[ANIMS];
	ShotType                                shotTypes[SHOT_TYPES];
	uint16_t                                heroAnims[4][HERO_ANIMS]; ///< By costume
	SpriteFrame                             sprites[SPRITES];

	uint16_t    soundRates[32];
	std::string sounds[32];
	std::string music, introScene, endScene;
	std::string tileSet; ///< Extension of the BLOCKS file

	uint16_t startX = 0; ///< In columns
	uint16_t startY = 0; ///< In pixels
	uint8_t  nextLevel = 0, nextWorld = 0; ///< 99, 99 = end of the episode
	int16_t  jumpPower = 0;
	int16_t  waterLevel = 0; ///< Pixels
	uint16_t idleLimit = 0; ///< Passes until the player gets bored
	uint8_t  birdShot = 0; ///< Shot type

	uint8_t sparkAnim = 0; ///< Invincibility and exploding bosses
	uint8_t bossBarAnim = 0;

	uint8_t theme = 0; ///< Background and water
	uint8_t kind = 0; ///< 0, 2 = normal, 1 = sky orb, 3, 4 = boss
	uint8_t skyOrb = 0; ///< Block
	uint8_t deathFade = 0; ///< 1 = fade to red
	uint8_t soundJump = 0, soundHurt = 0, soundBored = 0, soundPush = 0, soundTally = 0, soundLevelDone = 0;
	uint8_t soundBirdLost = 0, soundBonusWarp = 0;
	uint8_t specialShot = 0; ///< Shot type of the level's own weapon
	uint8_t shieldAnim = 0, singleShieldAnim = 0;
	uint8_t boardAnimL = 0, boardAnimR = 0;
	uint8_t birdAnimL = 0, birdAnimR = 0;
	uint8_t slideMode = 0; ///< 1 = slippery ground

	int enemies[3] = {0, 0, 0}; ///< Easy, normal, harder
	int items = 0;

	/**
	 * Whether or not the level's background is made of water.
	 */
	bool hasWater () const {

		return ((theme >= THEME_BLUE_WATER) && (theme <= THEME_YELLOW_WATER)) || (theme == THEME_DEEP_WATER);

	}

	/**
	 * Number of rows of sky above the water.
	 */
	int getSkyRows () const {

		return (waterLevel > 167)? waterLevel - 167: 0;

	}

	int load (const char* fileName, int pathType, int difficulty);

	private:

		void loadSprites ();
		void prepareAnims ();
		void prepareEvents (int difficulty);

};

} // namespace jj1

#endif
