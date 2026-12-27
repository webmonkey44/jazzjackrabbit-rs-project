
/**
 *
 * @file jj1simhero.cpp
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
 * The player in the level simulation: movement, weapons, injury, pickups, companions.
 *
 */


#include "jj1sim.h"

#include <algorithm>
#include <cstddef>
#include <cstdlib>
#include <cstring>


namespace jj1 {

namespace {

constexpr int DEATH_TIME = 0x78;
constexpr int FALL_DEATH_TIME = 0x3C;
constexpr int INVINCIBLE_TIME = 0x78;
constexpr int HURT_TIME = 0x79;
constexpr int KNOCKBACK_END = 0x3C; ///< Value of hurtTimer at which the player regains control
constexpr int RESPAWN_TIME = 0x1F;
constexpr int COUNTDOWN = 60; ///< Seconds left when the remaining time is shown

constexpr int MAX_X = 0x1FE0;
constexpr int MAX_Y = 0x7FF;
constexpr int PIT_Y = 0x7E0; ///< Falling below this is deadly

constexpr int BORED = 0x7FFF; ///< Value of idleTimer while bored
constexpr int BORED_END = 0x81FF;

/// Passes per frame while walking, by speed
constexpr uint8_t walkDelays[17] = {5, 5, 5, 4, 4, 4, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1};


int limit (int value, int max) {

	return std::max(-max, std::min(value, max));

}


/**
 * Number of passes between two points in time.
 */
int ticksBetween (uint16_t later, uint16_t earlier) {

	return static_cast<uint16_t>(later - earlier);

}


/**
 * Wave used for bobbing up and down.
 */
int bob (int phase) {

	static constexpr int8_t wave[64] = {7, 7, 7, 7, 7, 7, 7, 6, 6, 6, 6, 5, 5, 5, 4, 4, 3, 3, 3, 2, 2, 1, 1, 1, 1, 0, 0,
		0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 4, 4, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7};

	return wave[phase & 63];

}


/**
 * Vertical wave of the invincibility sparkles.
 */
int sparkleWave (int phase) {

	static constexpr int8_t wave[256] = {15, 17, 18, 19, 21, 22, 22, 23, 23, 23, 22, 22, 21, 19, 18, 17,
		15, 13, 12, 11, 9, 8, 8, 7, 7, 7, 8, 8, 9, 11, 12, 13,
		15, 17, 18, 19, 21, 22, 22, 23, 23, 23, 22, 22, 21, 19, 18, 17,
		15, 13, 12, 11, 9, 8, 8, 7, 7, 7, 8, 8, 9, 11, 12, 13,
		15, 14, 12, 11, 9, 8, 6, 5, 4, 3, 2, 1, 1, 1, 2, 3,
		4, 5, 6, 8, 9, 11, 12, 14, 15, 16, 17, 17, 17, 17, 17, 16,
		15, 14, 12, 11, 9, 8, 6, 5, 4, 3, 2, 1, 1, 1, 2, 3,
		4, 5, 6, 8, 9, 11, 12, 14, 15, 16, 17, 17, 17, 17, 17, 16,
		15, 15, 16, 16, 17, 19, 20, 21, 23, 25, 26, 27, 29, 30, 30, 31,
		31, 31, 30, 30, 29, 27, 26, 25, 23, 21, 20, 19, 17, 16, 16, 15,
		15, 15, 16, 16, 17, 19, 20, 21, 23, 25, 26, 27, 29, 30, 30, 31,
		31, 31, 30, 30, 29, 27, 26, 25, 23, 21, 20, 19, 17, 16, 16, 15,
		15, 16, 17, 17, 17, 17, 17, 16, 15, 14, 12, 11, 9, 8, 6, 5,
		4, 3, 2, 1, 1, 1, 2, 3, 4, 5, 6, 8, 9, 11, 12, 14,
		15, 16, 17, 17, 17, 17, 17, 16, 15, 14, 12, 11, 9, 8, 6, 5,
		4, 3, 2, 1, 1, 1, 2, 3, 4, 5, 6, 8, 9, 11, 12, 14};

	return wave[phase & 255];

}


/**
 * Horizontal wave of the invincibility sparkles, within a column.
 */
int sparkleShift (int phase) {

	static constexpr uint8_t wave[64] = {3, 3, 3, 2, 2, 1, 0, 3, 2, 1, 0, 3, 1, 0, 2, 1,
		3, 1, 0, 2, 1, 3, 2, 1, 0, 3, 2, 1, 0, 0, 3, 3,
		3, 3, 3, 0, 0, 1, 2, 3, 0, 1, 2, 3, 1, 2, 0, 1,
		3, 1, 2, 0, 1, 3, 0, 1, 2, 3, 0, 1, 2, 2, 3, 3};

	return wave[phase & 63];

}


/**
 * Circle in which shields orbit the player, of 128 steps and a radius of 16 pixels.
 */
int circle (int phase) {

	static constexpr int8_t quarter[33] = {16, 16, 16, 16, 16, 16, 15, 15, 15, 14, 14, 14, 13, 13, 12, 12,
		11, 11, 10, 10, 9, 8, 8, 7, 6, 5, 5, 4, 3, 2, 2, 1, 0};

	phase &= 127;

	if (phase <= 32) return quarter[phase];
	if (phase < 64) return -quarter[64 - phase];
	if (phase <= 96) return -quarter[phase - 64];

	return quarter[128 - phase];

}

} // namespace


/**
 * Examine the tiles around the player.
 */
void Sim::probeSurroundings () {

	auto noneSolid = [this] (int distance) {

		return cellFree(playerCol + 3, playerY + distance) && cellFree(playerCol + 5, playerY + distance);

	};

	ledgeLeft = cellFree(playerCol + 3, playerY + 31) && cellFree(playerCol + 3, playerY + 40);
	ledgeRight = cellFree(playerCol + 5, playerY + 31) && cellFree(playerCol + 5, playerY + 40);
	feetFree = noneSolid(31) && !onPlatform && !onBridge;
	noFloorNear = feetFree && noneSolid(34);
	noFloorFar = feetFree && noneSolid(40);
	headFree = noneSolid(0);
	inOneWayTile = false;

	if (playerY > 0) {

		const int left = playerCol >> 3, right = (playerCol + 7) >> 3;
		const int top = playerY >> 5, bottom = (playerY + 30) >> 5;

		if ((eventAt(left, top) == EVENT_ONE_WAY) || (eventAt(right, top) == EVENT_ONE_WAY) ||
			(eventAt(left, bottom) == EVENT_ONE_WAY) || (eventAt(right, bottom) == EVENT_ONE_WAY)) {

			headFree = true;
			inOneWayTile = true;

		}

	}

	// Wind, belts and tubes

	const EventDef& event = events[eventAt((playerCol + 3) >> 3, (playerY + 19) >> 5)];
	const bool tube = (event.kind == KIND_TUBE_OPEN) || (event.kind == KIND_TUBE_CLOSED);

	if (tube || (event.modifier == MOD_WIND) || ((event.modifier == MOD_WIND_FLOOR) && !feetFree)) {

		idleTimer = 0;

		if (!inWind) windSoundTick = tick;
		if ((tick & 31) == (windSoundTick & 31)) playHeroSound(event.sample);

		inWind = true;
		windX = event.facing;
		windY = (event.par[1] == 1)? -event.par[0]: event.par[0];
		windSnap = event.par[2];

		if (tube && (windX == 0)) {

			playerX = (playerX + 16) & ~31;
			playerCol = static_cast<uint16_t>(playerX) >> 2;

		}

	} else {

		if (inWind && (windY < 0)) {

			headFree = true;
			jumpActive = false;
			speedY = windY * 4;

		}

		inWind = false;

	}

}


/**
 * Poll the recorded input. This happens in every fourth pass, as if the player were using a joystick.
 */
void Sim::sampleMacro () {

	padX = padY = 0;
	padFire = padJump = padSwap = false;

	if (!macro) return;

	const uint8_t code = (macroPos < macroLength)? macro[macroPos]: (MACRO_END | 5);

	macroPos++;
	padX = (code & 3) - 1;
	padY = ((code >> 2) & 3) - 1;
	padFire = code & MACRO_FIRE;
	padSwap = code & MACRO_SWAP;
	padJump = code & MACRO_JUMP;

	if (code & MACRO_END) {

		endLevel(RESULT_NONE, 0x32);
		output->fadeTo(0xF, 0, 0, 0);
		lives = 0;
		macro = nullptr;

	}

}


/**
 * React to the player's input.
 */
void Sim::handleInput () {

	bored = false;
	crouching = false;
	shotThisPass = false;

	if (knockedBack && (flyMode != FLY_NONE) && (hurtTimer < KNOCKBACK_END)) knockedBack = false;

	if (knockedBack || (deathTimer > 0)) return;

	if ((tick & 3) == 1) sampleMacro();

	// Down

	if (pressingDown()) {

		idleTimer = 0;

		if (flyMode == FLY_BOARD) {

			speedY = (speedBoost > 0)? 4: 2;
			lookCounter = 0;

		} else if (!feetFree) {

			speedY = 0;
			crouching = true;
			lookCounter++;

		} else speedY++;

	} else if ((flyMode == FLY_BOARD) && !pressingUp()) speedY = 0;

	accelerate();

	// Number keys

	switch (keys.weaponKey) {

		case 1:

			weapon = WEAPON_BLASTER;
			ammo[WEAPON_BLASTER] = 999;

			break;

		case 2: weapon = WEAPON_TOASTER; break;
		case 3: weapon = WEAPON_ROCKET; break;
		case 4: weapon = WEAPON_LAUNCHER; break;
		case 5: weapon = WEAPON_TNT; break;

	}

	// Up

	if (pressingUp()) {

		idleTimer = 0;

		if (flyMode == FLY_BOARD) {

			if (headFree) speedY = (speedBoost > 0)? -4: -2;
			lookCounter = 0;

		} else if (speedX == 0) lookCounter--;

	} else if ((flyMode == FLY_BOARD) && !pressingDown()) speedY = 0;

	// After a second, looking up or down moves the view

	if (lookCounter != 0) {

		if (!pressingUp() && !pressingDown()) {

			lookOffset = 0;
			lookCounter = 0;

		}

		if (lookCounter < -60) lookOffset -= 2;
		else if (lookCounter > 60) lookOffset += 2;

		lookOffset = std::max<int>(-74, std::min<int>(lookOffset, 60));

	}

	handleJump();
	handleWeapons();

}


/**
 * Change the player's horizontal speed.
 */
void Sim::accelerate () {

	if (!keys.left && !keys.right && (padX == 0)) wallPushTicks = 0;

	for (int direction: {-1, 1}) {

		const bool pressing = (direction < 0)? ((keys.left && !keys.right) || (padX == -1)):
			((keys.right && !keys.left) || (padX == 1));
		const int speed = speedX * direction;

		if (pressing) {

			idleTimer = 0;
			facingRight = (direction > 0);

			if (underWater()) {

				if (speed == 0) speedX = direction;
				else if (speedBoost > 0) speedX += direction * frameParity;
				else if ((tick & 15) == 0) speedX += direction;

			} else if (speedBoost > 0) {

				speedX += direction * frameParity;

			} else {

				int delay; // Passes per step

				if (speed == 0) delay = 1;
				else if (speed > 0) delay = 8;
				else delay = (level.slideMode == 1)? 4: 2;

				if (tick % delay == 0) speedX += direction;

			}

		} else if (speed > 0) {

			// Slow down

			bool slower;

			if (underWater()) slower = ((tick & 1) == 0);
			else if (level.slideMode == 1) slower = ((tick & 7) == 0);
			else slower = gravityTick;

			if (slower) speedX -= direction;

		}

	}

}


/**
 * Jump, or swim upwards.
 */
void Sim::handleJump () {

	swimming = false;

	if (((keys.jump && (flyMode == FLY_NONE)) || padJump) && (speedY >= 0) && (playerY < waterLevel) && headFree &&
		!noFloorNear) {

		// Jump

		jumpFromPad = padJump;
		lookCounter = 0;
		lookOffset = 0;
		idleTimer = 0;
		jumpActive = true;
		jumpSpeed = jumpPower - (abs(speedX) / 2);
		if (speedBoost > 0) jumpSpeed -= 2;

		if (speedBoost > 0) jumpAnimPhase = 1;
		else if (abs(speedX) < 4) jumpAnimPhase = 8;
		else jumpAnimPhase = random(10);

		if (ticksBetween(tick, lastJumpTick) > 7) output->playSound(level.soundJump);
		lastJumpTick = tick;

	} else if ((keys.jump || padJump) && underWater() && ((playerY - 10 > waterLevel) || headFree)) {

		// Swim, or jump out of the water

		jumpFromPad = padJump;
		lookCounter = 0;
		lookOffset = 0;
		idleTimer = 0;
		jumpActive = true;
		jumpSpeed = jumpPower;
		if (speedBoost > 0) jumpSpeed -= 2;

		if (playerY - 10 > waterLevel) {

			jumpSpeed /= 3;
			swimming = true;

		}

		jumpAnimPhase = 8;
		lastJumpTick = tick;

	}

	// Releasing the key shortens the jump

	if (jumpActive && (jumpSpeed < 0) && !(jumpFromPad? padJump: keys.jump))
		jumpSpeed += underWater()? gravityTick: 1;

}


/**
 * Change to the best weapon with ammo, except for TNT.
 */
void Sim::chooseAvailableWeapon () {

	weapon = WEAPON_SPECIAL;

	while ((weapon > WEAPON_BLASTER) && (ammo[weapon] == 0)) weapon--;

}


/**
 * Change weapon, and fire.
 */
void Sim::handleWeapons () {

	if (keys.swapWeapon || padSwap) {

		const int oldWeapon = weapon;

		padSwap = false;
		ammo[WEAPON_BLASTER] = 1;

		do {

			weapon = (weapon + 1) % WEAPONS;

		} while (ammo[weapon] == 0);

		if (weapon == oldWeapon) panel.iconRows = -1;
		idleTimer = 0;

	} else if (ammo[weapon] == 0) chooseAvailableWeapon();

	// The birds, one at a time

	for (Bird& bird: birds) {

		if ((bird.state == 0) || !enemyInRange || (ticksBetween(tick, bird.shotTick) <= 16)) continue;

		const AnimDef& anim = level.anims[(facingRight? level.birdAnimR: level.birdAnimL) % ANIMS];

		bird.shotTick = tick;
		fireShot(anim.hotX + bird.x, anim.hotY + bird.y, facingRight? 1: -1, level.birdShot, true);

		break;

	}

	// The player

	if (!keys.fire && !padFire) {

		fireHeld = false;

		return;

	}

	wallPushTicks = 0;

	if (fastFire && ((tick > lastShotTick + fireInterval) || (tick < lastShotTick - fireInterval))) fireHeld = false;

	if (fireHeld) return;

	fireHeld = true;
	if ((cameraMode == CAMERA_TALLY) && (tallyTicks > 0x8C)) finishTally();
	idleTimer = 0;
	lastShotTick = tick;
	shotThisPass = true;
	playerFrame = 0;

	const int fired = weapon;

	if (fired > WEAPON_BLASTER) ammo[fired]--;

	if (fired > WEAPON_SPECIAL) {

		if (fired == WEAPON_TNT) detonate();
		chooseAvailableWeapon();

	} else {

		const bool low = crouching && (speedX == 0);
		const int slot = low? (facingRight? HA_CROUCHR: HA_CROUCHL): (facingRight? HA_SHOOTR: HA_SHOOTL);
		const AnimDef& anim = level.anims[heroAnims[slot] % ANIMS];

		fireShot(anim.hotX + playerCol, anim.hotY + playerY, facingRight? 1: -1,
			(fired == WEAPON_SPECIAL)? level.specialShot: fired, true);

	}

}


/**
 * Make the player bored after some time without input.
 */
void Sim::handleIdling () {

	if ((flyMode == FLY_NONE) && !swimming && (idleTimer >= level.idleLimit)) {

		if (idleTimer < BORED) {

			idleTimer = BORED;
			playerFrame = 0;
			output->playSound(level.soundBored);

		} else {

			idleTimer++;

			if (idleTimer > BORED_END) {

				playerFrame = 0;
				idleTimer = 0;

			}

		}

		bored = true;

	} else idleTimer++;

}


/**
 * Let wind, belts and tubes push the player.
 */
void Sim::applyWind () {

	if (!inWind) return;

	if (windSnap) {

		speedX = windX;
		speedY = windY;

		return;

	}

	auto push = [this] (int16_t& speed, int wind, bool resisting) {

		const int direction = (wind > 0)? 1: -1;

		// Resisting means being accelerated slowly, but without a limit

		if (resisting) {

			if ((tick & 7) == 0) speed += direction;

		} else if (speed * direction < wind * direction) speed += direction;

	};

	if (windX != 0) push(speedX, windX, (windX > 0)? pressingLeft(): pressingRight());
	if (windY != 0) push(speedY, windY, (windY > 0)? pressingUp(): pressingDown());

}


/**
 * Move the player horizontally, including up and down slopes.
 */
void Sim::moveX () {

	if (speedX == 0) return;

	const bool right = (speedX > 0);
	if (!right && (playerX <= 0)) speedX = 0;
	const int side = (playerX >> 2) + (right? 8: 0);

	if (!cellFree(side, playerY + 6) && !cellFree(side, playerY + 18)) {

		speedX = 0;

		return;

	}

	if ((speedBoost > 0) || inWind) speedX = limit(speedX, underWater()? 4: maxSpeedX);
	else speedX = limit(speedX, underWater()? 2: 6);

	const int distance = abs(speedX);

	playerX += speedX;

	const int col = playerX >> 2;
	const int front = col + (right? 7: 0);

	if (!cellFree(front, playerY + 30)) {

		// Upwards

		if ((flyMode != FLY_BOARD) || inOneWayTile || cellFree(front, playerY - distance - 1)) playerY -= distance;

		playerY = std::max<int>(playerY, 0);
		if (speedBoost == 0) speedX = limit(speedX, 5);

	} else if ((jumpSpeed >= 0) && (flyMode == FLY_NONE) && !cellFree(col + (right? 3: 4), playerY + 32 + distance)) {

		// Downwards

		for (int i = 0; (i < distance) && cellFree(col + (right? 4: 3), playerY + 32); i++) playerY++;

	}

	playerX = right? std::min<int>(playerX, MAX_X): std::max<int>(playerX, 0);

}


/**
 * Move the player vertically.
 */
void Sim::moveY () {

	if (deathTimer > 0) {

		speedX = 0;
		speedY = 0;
		jumpSpeed = 4;

	}

	// Change speed

	if (jumpSpeed < 0) {

		const int mask = underWater()? 3: 1;

		if ((tick & mask) == (lastJumpTick & mask)) jumpSpeed++;

		speedY = underWater()? std::max<int>(jumpSpeed, -3): jumpSpeed;

	} else if (underWater()) {

		speedY = (pressingDown()? 1: 0) + ((speedBoost > 0)? frameParity * 2: frameParity);

	} else if ((flyMode == FLY_NONE) && ((tick & 1) == (lastJumpTick & 1))) speedY++;

	// Move

	const int col = playerX >> 2;

	if (speedY < 0) {

		if (!headFree) {

			jumpSpeed = 0;
			speedY = 0;

			return;

		}

		speedY = std::max<int>(speedY, jumpActive? -5: -12);

		if (inOneWayTile) {

			playerY += speedY;

		} else {

			for (int i = -speedY; i >= 0; i--) {

				playerY--;

				if ((playerY <= 0) || (!cellFree(col + 3, playerY - 1) && !cellFree(col + 6, playerY - 1))) {

					speedY = 0;

					break;

				}

			}

		}

		if (playerY < -1) {

			playerY = -1;
			jumpSpeed = 0;
			speedY = 0;

		}

	} else if (speedY > 0) {

		if (!feetFree) {

			knockedBack = false;
			speedY = 0;

			return;

		}

		speedY = std::min<int>(speedY, ((speedBoost > 0) || inWind)? 8: 5);

		for (int i = speedY; i >= 0; i--) {

			playerY++;

			if (!cellFree(col + 3, playerY + 32) && !cellFree(col + 6, playerY + 32)) {

				speedY = 0;

				break;

			}

		}

		if ((playerY >= PIT_Y) && (deathTimer == 0)) {

			deathTimer = FALL_DEATH_TIME;
			deathFrame = 0;

		}

	}

}


/**
 * Choose the player's animation.
 */
void Sim::chooseHeroAnim () {

	if (!frameParity && !shotThisPass) return;

	// Choose from a pair of animations
	auto side = [this] (int left) { return left + (facingRight? 1: 0); };

	const bool right = (keys.right && !keys.left) || (padX == 1);
	const bool left = (keys.left && !keys.right) || (padX == -1);
	const bool shotRecently = static_cast<uint16_t>(lastShotTick + 8) > tick;
	int slot;

	if (knockedBack && (flyMode == FLY_NONE)) {

		slot = hitFacing? HA_HURTR: HA_HURTL;

	} else if (underWater()) {

		slot = side(HA_SWIML);

	} else if (flyMode == FLY_BOARD) {

		slot = (knockedBack? hitFacing: facingRight)? HA_BOARDR: HA_BOARDL;

	} else if ((right || left) && !noFloorFar) {

		// Moving, or trying to

		const int speed = right? speedX: -speedX;
		const int wall = playerCol + (right? 8: 0);

		slot = right? HA_WALKR: HA_WALKL;

		if (speed >= 4) {

			slot = right? HA_RUNR: HA_RUNL;

		} else if (speed < 0) {

			if (level.slideMode == 1) slot = right? HA_BOARDL: HA_BOARDR;
			else slot = right? HA_SKIDL: HA_SKIDR;

		} else if ((speed == 0) && !cellFree(wall, playerY + 8) && !cellFree(wall, playerY + 18)) {

			if (wallPushTicks > 0x34) slot = right? HA_LEANR: HA_LEANL;

			wallPushTicks++;

			if ((wallPushTicks & 0x3F) == 0x34) playHeroSound(level.soundPush);

		}

	} else if (swimming) {

		slot = side(HA_SWIML);

	} else if ((speedX == 0) && (lookOffset != 0)) {

		if (lookOffset < 0) slot = HA_LOOKUP;
		else slot = shotRecently? side(HA_CROUCHL): HA_LOOKDOWN;

	} else if ((speedY < 0) && feetFree) {

		// Going up

		if (!jumpActive) slot = facingRight? HA_SPRINGR: HA_SPRINGL;
		else if (jumpAnimPhase < 3) slot = side(HA_SPINL);
		else if (speedBoost > 0) slot = side(HA_RUNL);
		else slot = side(HA_JUMPL);

	} else if (crouching) {

		slot = side(HA_CROUCHL);

	} else if (noFloorFar) {

		slot = side((abs(speedX) > 5)? HA_RUNL: HA_FALLL);

	} else if (bored) {

		slot = HA_BORED;

	} else if (shotRecently && (tick > lastShotTick)) {

		slot = side(HA_SHOOTL);

	} else if (speedX != 0) {

		slot = ((level.slideMode == 1)? HA_BOARDL: HA_STOPL) + ((speedX > 0)? 1: 0);

	} else {

		bool ledge;

		if (onBridge) ledge = false;
		else if (onPlatform) ledge = facingRight? (platformSide > 0): (platformSide < 0);
		else ledge = facingRight? ledgeRight: ledgeLeft;

		slot = side(ledge? HA_EDGEL: HA_STANDL);

	}

	heroAnim = heroAnims[slot];

}


/**
 * Move the player along with a platform.
 */
void Sim::ridePlatform () {

	if (!onPlatform) return;

	const int side = (platformDX > 0)? 8: 1;

	for (int i = abs(platformDX); i > 0; i--) {

		if (cellFree(playerCol + side, playerY + 8) && cellFree(playerCol + side, playerY + 18)) {

			playerX += (platformDX > 0)? 1: -1;
			playerCol = static_cast<uint16_t>(playerX) >> 2;

		}

	}

	if (platformDY > 0) {

		for (int i = platformDY; i > 0; i--)
			if (cellFree(playerCol + 2, playerY + 31) && cellFree(playerCol + 6, playerY + 31) && (playerY < MAX_Y))
				playerY++;

	} else if ((platformDY < 0) && (playerY > 0)) {

		playerY += platformDY;

		if (!cellFree(playerCol + 2, playerY + 3) || !cellFree(playerCol + 6, playerY + 3)) {

			// Pushed off by a ceiling

			jumpAnimPhase = 10;
			speedX = facingRight? -4: 4;
			jumpSpeed = -1;
			jumpActive = false;
			playerY += 13;
			output->playSound(level.soundHurt);

		}

	}

}


/**
 * Draw the player, and handle injury and death.
 */
void Sim::updateHero () {

	if (tick % walkDelays[std::min<int>(abs(speedX), 16)] == 0) playerFrame++;

	const int attr = (speedBoost == SPEED_FOREVER)? DrawItem::FLASH: 0;
	const int dieAnim = heroAnims[HA_DIE];
	const int dieFrames = level.anims[dieAnim % ANIMS].count;
	int drawY = playerY;
	int board = 0;

	if ((flyMode == FLY_BOARD) && (playerY < waterLevel)) {

		drawY = std::max(playerY - bob(tick), 0);
		board = facingRight? level.boardAnimR: level.boardAnimL;
		queueAnim(board, playerCol, drawY + 29, tick & 0xFF, playerX & 3, attr);

	}

	auto queueHero = [&](int anim, int x, int y, int frame, int shift, int flags) {
		const auto first = drawQueue.size();
		queueAnim(anim, x, y, frame, shift, flags);
		for (auto i = first; i < drawQueue.size(); ++i) drawQueue[i].player = localPlayerColour;
	};

	heroTrailPos = (heroTrailPos + 1) & 7;
	heroTrail[heroTrailPos] = {playerX, static_cast<int16_t>(drawY)};

	if (((levelEndTimer > 0) && (result == RESULT_NONE)) || (respawnTimer > 0)) {

		queueHero(dieAnim, playerCol, drawY, dieFrames - 1, playerX & 3, 0);

		return;

	}

	if (deathTimer > 0) {

		if (knockedBack) {

			queueHero(heroAnim, playerCol, drawY, playerFrame, playerX & 3, attr);
			die();

		} else {

			queueHero(dieAnim, playerCol, drawY, deathFrame, playerX & 3, attr);
			if ((tick & 7) == 0) deathFrame++;
			deathTimer = (deathFrame >= dieFrames)? 1: DEATH_TIME;

		}

	} else if ((hurt || ((hurtTimer > 0) && !knockedBack)) && (energy < maxEnergy)) {

		queueHero(heroAnim, playerCol, drawY, playerFrame, playerX & 3, (tick % 6 < 3)? attr: DrawItem::FLASH);

	} else {

		int x = playerX;

		if (speedBoost > 0) {

			// Afterimage, half way to an earlier position

			const Position& past = heroTrail[(heroTrailPos - 2) & 7];
			const uint16_t pastX = playerX + past.x;
			const int pastY = static_cast<uint16_t>(drawY + past.y) >> 1;

			queueHero(heroAnim, pastX >> 3, pastY, playerFrame, pastX & 3, attr);
			if (board) queueAnim(board, pastX >> 3, pastY + 29, tick & 0xFF, pastX & 3, attr);

		} else if ((level.slideMode != 0) && !bored && (speedX == 0) && (speedY == 0)) {

			x += (tick >> 1) & 1; // Shiver

		}

		queueHero(heroAnim, static_cast<uint16_t>(x) >> 2, drawY, playerFrame, x & 3, attr);

	}

	if (hurtTimer > 0) {

		hurtTimer--;
		if (hurtTimer < KNOCKBACK_END) knockedBack = false;

	}

	if ((speedBoost > 0) && (speedBoost < SPEED_FOREVER)) {

		speedBoost--;
		if (speedBoost == 0) output->setFastMusic(false);

	}

	hurt = false;

	if (energy < 0) {

		energy = 0;
		if (deathTimer == 0) deathTimer = DEATH_TIME;

	}

	// On higher difficulties, the time is limited

	if ((difficulty >= HARD) && (cameraMode == CAMERA_FOLLOW) && (timeLeft >= 0) && (timeLeft < COUNTDOWN)) {

		if (timeLeft == 0) {

			if (deathTimer == 0) die();
			showMessage("TIME UP");

		} else {

			message = ((timeLeft < 10)? "0": "") + std::to_string(timeLeft);
			messageY = 10;
			messageTimer = 0xFF;

		}

	}

	if (deathTimer == 0) return;

	deathTimer--;
	if (feetFree) playerY++;

	if (playerY > MAX_Y) {

		deathTimer = 0;
		playerY = MAX_Y;

	}

	if (deathTimer == 0) loseLife();

}


/**
 * Lose a life, and start again from the last checkpoint.
 */
void Sim::loseLife () {

	lives--;

	if (lives < 0) {

		endLevel(RESULT_NONE, 0x2D);
		flyMode = FLY_NONE;
		output->fadeTo(0x1F, 0, 0, 0);

		return;

	}

	if (speedBoost > 0) output->setFastMusic(false);

	clearActors();
	std::copy(level.map.begin(), level.map.end(), map);
	memcpy(heroAnims, level.heroAnims[0], sizeof(heroAnims));
	memset(sparkles, 0, sizeof(sparkles));
	memset(ammo, 0, sizeof(ammo));

	bossEnergy = 0;
	invincibleTime = 0;
	fastFire = false;
	fireInterval = 15;
	weapon = WEAPON_BLASTER;
	panel.icon = weapon;
	waterBase = waterTarget = level.waterLevel;
	energy = maxEnergy;
	speedBoost = 0;
	for (Bird& bird: birds) bird.state = 0;
	if (flyMode == FLY_BOARD) flyMode = FLY_NONE;
	shieldHits = 0;
	enemiesKilled = 0;
	itemsCollected = 0;
	lookOffset = 0;
	facingRight = true;
	jumpPower = savedJumpPower;
	messageY = -30;
	bonusWarp = false;
	idleTimer = 0;
	respawnTimer = RESPAWN_TIME;
	timeLeft = timeLimit;

	output->fadeTo(0x1F, (level.deathFade == 1)? 0x3F: 0, 0, 0);

}


/**
 * Make the player die.
 */
void Sim::die () {

	deathTimer = DEATH_TIME;
	deathFrame = 0;

}


/**
 * Hurt the player, if possible.
 */
void Sim::hurtHero () {

	if ((deathTimer > 0) || (respawnTimer > 0) || (invincibleTime > 0) || hurt || (levelEndTimer > 0)) return;

	if (shieldHits < 1) {

		hurt = true;
		jumpAnimPhase = 10;
		idleTimer = 0;
		knockedBack = true;
		hitFacing = facingRight;
		speedX = facingRight? -4: 4;
		jumpSpeed = -5;
		jumpActive = false;

	}

	invincibleTime = INVINCIBLE_TIME;
	hurtTimer = HURT_TIME;

	// The last bird gets hit first, or, if all are flying off, the first one

	Bird* bird = birds;

	for (Bird& other: birds) if (other.state > 0) bird = &other;

	if (bird->state != 0) {

		// The bird leaves, in a straight line

		playHeroSound(level.soundBirdLost);
		bird->state = -1;

		Position position = bird->trail[bird->trailPos];

		for (int i = 0; i < TRAIL; i++) {

			bird->trailPos = (bird->trailPos + 1) % TRAIL;
			bird->trail[bird->trailPos] = position;
			position.x -= 4;
			position.y -= 2;

		}

	} else if (singleShield) singleShield = false;
	else if (shieldHits > 0) shieldHits--;
	else {

		energy -= 8;
		playHeroSound(level.soundHurt);

	}

}


/**
 * Find out whether the player stands on a platform.
 *
 * @param actor The platform
 *
 * @return Whether the player has been placed on it
 */
bool Sim::landOnPlatform (const Actor& actor) {

	/* In the pass that starts an actor, its frame has not been limited to the number of frames yet. The original then
	reads whatever follows, sometimes in the next animation. */
	const uint8_t* anim = reinterpret_cast<const uint8_t*>(level.anims + (actor.walkL % BLOCK_ANIM));
	// swing() uses animFrame for the sub-column position and draws frame zero.
	const int frame = actor.kind == KIND_GLIDER ? 0 : actor.animFrame % 31;

	const int x = actor.x + static_cast<int8_t>(anim[offsetof(AnimDef, offsetX) + frame]);
	const int y = actor.y + static_cast<int8_t>(anim[offsetof(AnimDef, offsetY) + frame]);
	const int width = level.sprites[anim[offsetof(AnimDef, frames) + frame]].cols - 2;

	if ((playerCol + 6 <= x) || (x + width <= playerCol) || (y + 5 <= playerY) || (playerY + 30 <= y)) return false;

	playerY = y - 29;

	if (playerCol < x) platformSide = -1;
	else if (playerCol + 5 > x + width) platformSide = 1;
	else platformSide = 0;

	return true;

}


/**
 * Find out which actors touch the player, and what happens then.
 */
void Sim::collideWithActors () {

	onPlatform = false;
	setHeroBox();

	for (int i = 0; i < ACTORS; i++) {

		if (!actorUsed[i]) continue;

		Actor& actor = actors[i];

		if (actor.modifier == MOD_PLATFORM) {

			if (!onPlatform) {

				platformActor = i;
				onPlatform = landOnPlatform(actor);

			}

			continue;

		}

		// Pickups that have been shot need no touching
		if ((actor.hitPoints >= 0) && !actorHitsHero(actor)) continue;

		if ((invincibleTime == 0) && ((shieldHits > 0) || singleShield) && (actor.kind != KIND_SCENERY) &&
			(actor.modifier == MOD_ENEMY)) {

			// The shield hurts enemies

			actor.hitPoints--;

			if (actor.hitPoints == 0) {

				const AnimDef& anim = level.anims[((actor.facing < 0)? actor.walkL: actor.walkR) % ANIMS];
				const int frame = anim.wrap(actor.animFrame);

				actorHitTimer[i] = 4;
				score += actor.score;
				actorUsed[i] = false;
				enemiesKilled++;
				actor.hitPoints = -99;
				clearEvent(actor);

				int speed = -actor.facing;

				if (speedX > 0) speed = (speedX / 4) + 1;
				else if (speedX < 0) speed = (speedX / 4) - 1;

				spawnEffect(Effect::SPRITE, actor.x, actor.y, speed, -1, (frame < 0)? 0: anim.frames[frame]);

				if (shieldHits > 0) shieldHits--;
				else singleShield = false;

				actor.animTimer = 0;
				actor.animFrame = 0;
				playSoundAt(actor.sample, actor.x);

			}

		} else if (actor.hitPoints > 0) {

			if ((actor.modifier == MOD_ENEMY) || (actor.modifier == MOD_BOSS)) hurtHero();

		} else touch(actor, i);

	}

	// Shot pickups are awarded in the collision pass following the hit,
	// even when their tile has never occupied an actor slot.
	for (Actor& item : shotPickups) touch(item, NO_ACTOR);
	shotPickups.clear();

}


/**
 * Let the player touch something that is neither a platform nor an enemy.
 *
 * @param number Number of the actor
 */
void Sim::touch (Actor& actor, int number) {
	bool gone = false;

	// What has been shot is taken in any case
	if ((actor.hitPoints >= 0) && isUnneeded(actor)) return;

	switch (actor.modifier) {

		case MOD_BOSS:

			break;

		case MOD_WARP:

			// This happens in every pass of contact, so the warp takes place some time after the last one

			score += actor.score;
			flashTimer = 0xF;
			output->fadeTo(0xF, 0, 0x3F, 0x3F);
			warping = true;
			warpX = actor.par[0] << 5;
			warpY = actor.par[1] << 5;

			break;

		case MOD_SPRING:
		case MOD_BOUNCE:

			lookCounter = 0;
			lookOffset = 0;
			jumpSpeed = events[actor.eventNo % EVENTS].facing;
			playerY -= 4;
			jumpActive = false;
			knockedBack = false;
			idleTimer = 0;
			output->playSound(actor.sample);

			if (actor.modifier == MOD_SPRING) {

				actor.spring.bouncing = 1;
				gone = (actor.spring.oneShot == 1);

			}

			break;

		case MOD_NOTHING:

			gone = (actor.hitPoints < 0);

			break;

		default:

			if ((actor.modifier == MOD_WATER_VALVE) && (waterBase >= WATER_BELOW)) break;

			gone = true;

			if ((actor.facing < 0) && (actor.deathSparkL != 0)) spawnSpark(actor.x, actor.y, actor.deathSparkL, 0);
			else if ((actor.facing >= 0) && (actor.deathSparkR != 0))
				spawnSpark(actor.x, actor.y, actor.deathSparkR, 0);

			if (actor.riseAnim != 0) spawnEffect(Effect::RISE, actor.x, actor.y, 0, 0, actor.riseAnim);

			if (actor.modifier == MOD_WATER_VALVE) {

				playSoundAt(actor.sample, actor.x);
				waterTarget = actor.y;

			} else {
				collect(actor);
				if (number == NO_ACTOR && actor.modifier == MOD_CHECKPOINT &&
					(checkpointX < scrollX || checkpointX >= scrollX + VIEW_COLS * 4 ||
					checkpointY < scrollY || checkpointY > scrollY + VIEW_ROWS)) centerCheckpoint();
			}

			break;

	}

	if (gone) {

		clearEvent(actor);
		actor.hitPoints = -99;
		if (number != NO_ACTOR) actorUsed[number] = false;

	}

}


/**
 * Find out whether an actor is a pickup that the player wants to leave alone, because it would be of no use now.
 *
 * @param actor The actor
 *
 * @return Whether the actor should be neither taken nor shot
 */
bool Sim::isUnneeded (const Actor& actor) const {

	if (!leaveUnneeded) return false;

	switch (actor.modifier) {

		case MOD_CARROT:
		case MOD_FULL_ENERGY: return energy >= maxEnergy;
		case MOD_SHIELD_1: return singleShield || (shieldHits > 0);
		case MOD_SHIELD_4: return shieldHits >= 4;
		case MOD_BIRD: return nextBird() < 0;
		case MOD_AIRBOARD: return flyMode != FLY_NONE;

	}

	return false;

}


/**
 * Give the player a pickup.
 *
 * @param actor The pickup
 */
void Sim::collect (const Actor& actor) {

	score += actor.score;
	playSoundAt(actor.sample, actor.x);

	// Change to a new weapon only if there is none but the blaster

	const bool unarmed = (weapon == WEAPON_BLASTER) && !ammo[WEAPON_TOASTER] && !ammo[WEAPON_ROCKET] &&
		!ammo[WEAPON_LAUNCHER] && !ammo[WEAPON_SPECIAL];

	auto addAmmo = [this, unarmed] (int type, int amount) {

		if (unarmed && (type < WEAPON_SPECIAL)) weapon = type;
		ammo[type] += amount;

	};

	switch (actor.modifier) {

		case MOD_INVINCIBILITY:

			invincibleTime = actor.par[0] * 60;
			invincibleSound = actor.sample;

			break;

		case MOD_CARROT: energy = std::min<int>(energy + 8, maxEnergy); break;
		case MOD_FULL_ENERGY: energy = maxEnergy; break;
		case MOD_EXTRA_LIFE: lives++; break;
		case MOD_HIGH_JUMP: jumpPower--; break;

		case MOD_TIME:

			timeLeft = std::min(timeLeft + 60, 599);
			messageY = -20;

			break;

		case MOD_CHECKPOINT:

			checkpointCamX = scrollX;
			checkpointCamY = scrollY;
			checkpointX = actor.x * 4;
			checkpointY = actor.y - 40;


			break;

		case MOD_ITEM: itemsCollected++; break;

		case MOD_FAST_FIRE:

			if (!fastFire) {

				fireInterval = 15;
				fastFire = true;

			} else if (fireInterval > 6) fireInterval--;

			break;

		case MOD_UNUSED_AMMO_10: addAmmo(WEAPON_UNUSED, 10); break;
		case MOD_UNUSED_AMMO_1: addAmmo(WEAPON_UNUSED, 1); break;
		case MOD_TOASTER_15: addAmmo(WEAPON_TOASTER, 15); break;
		case MOD_TOASTER_2: addAmmo(WEAPON_TOASTER, 2); break;
		case MOD_ROCKET_15: addAmmo(WEAPON_ROCKET, 15); break;
		case MOD_ROCKET_2: addAmmo(WEAPON_ROCKET, 2); break;
		case MOD_LAUNCHER_15: addAmmo(WEAPON_LAUNCHER, 15); break;
		case MOD_LAUNCHER_2: addAmmo(WEAPON_LAUNCHER, 2); break;
		case MOD_SPECIAL_15: addAmmo(WEAPON_SPECIAL, 15); break;
		case MOD_SPECIAL_2: addAmmo(WEAPON_SPECIAL, 2); break;

		case MOD_TNT:

			addAmmo(WEAPON_TNT, 1);
			deathSparkAnim = actor.par[0];

			break;

		case MOD_COSTUME_0:
		case MOD_COSTUME_1:
		case MOD_COSTUME_2:
		case MOD_COSTUME_3:

			memcpy(heroAnims, level.heroAnims[actor.modifier - MOD_COSTUME_0], sizeof(heroAnims));
			if (actor.modifier == MOD_COSTUME_1) flyMode = FLY_COSTUME;
			else if (flyMode == FLY_BOARD) flyMode = FLY_NONE;

			break;

		case MOD_SPEED_BOOST:

			if (speedBoost == 0) {

				output->setFastMusic(true);
				output->fadeTo(0xF, 0, 0x3F, 0x3F);
				flashTimer = 10;

			}

			if (speedBoost != SPEED_FOREVER) speedBoost = actor.par[0] * 60;

			break;

		case MOD_LEVEL_END: startLevelEnd((actor.x * 4) - 148, actor.y - 100); break;
		case MOD_SHIELD_1: singleShield = true; break;
		case MOD_SHIELD_4: shieldHits = 4; break;

		case MOD_BIRD:

			if (Bird* bird = newBird()) {

				const int16_t x = actor.x * 4;
				const int16_t dx = playerX - x, dy = playerY - actor.y;

				bird->trailPos = TRAIL - 1;

				// The bird comes half way towards the player

				for (int i = 0; i < TRAIL; i++) {

					bird->trail[i].x = x + (static_cast<int16_t>(i * dx) / 64);
					bird->trail[i].y = actor.y + (static_cast<int16_t>(i * dy) / 64);

				}

			}

			break;

		case MOD_AIRBOARD:

			if (flyMode != FLY_COSTUME) flyMode = FLY_BOARD;

			break;

		case MOD_DROP_AIRBOARD:

			if (flyMode == FLY_BOARD) dropBoard();

			break;

		case MOD_BONUS_WARP:

			output->playSound(level.soundBonusWarp);
			bonusWarp = true;
			output->fadeTo(0xF, 0x3F, 0x3F, 0);
			flashTimer = 10;

			break;

		case MOD_SECRET_EXIT:

			nextLevel = actor.par[0];
			nextWorld = actor.par[1];
			endLevel(RESULT_SECRET, 0x3C);
			output->fadeTo(7, 0, 0, 0);
			flashTimer = 6;

			break;

	}

}


/**
 * Get off the airboard.
 */
void Sim::dropBoard () {

	flyMode = FLY_NONE;
	spawnEffect(Effect::LOOP, playerCol, playerY + 29, facingRight? 1: -1, 1,
		facingRight? level.boardAnimR: level.boardAnimL);

}


/**
 * Keep the original DOS slots intact. Extra actors are preloaded well
 * beyond the viewport and must not trigger remote pickups or exits.
 */
bool Sim::inBlastView(const Actor& actor) const {
	const int left = viewLeft(shotViewWidth), top = viewTop(shotViewHeight);
	const int right = left + shotViewWidth, bottom = top + shotViewHeight;
	constexpr int margin = 2 * 32;
	if (actor.x * 4 >= left - margin && actor.x * 4 < right + margin &&
	    actor.y >= top - margin && actor.y < bottom + margin) return true;

	// An off-screen origin does not imply the entire sprite is off-screen.
	if (animHits(actor.facing < 0 ? actor.walkL : actor.walkR, actor.x, actor.y,
	             actor.animFrame, left / 4, top, (right + 3) / 4, bottom)) return true;
	if (actor.kind != KIND_SNAKE) return false;

	std::vector<DrawItem> tail;
	appendSnakeTail(actor, tail, 0);
	for (const auto& item : tail) {
		const auto& sprite = level.sprites[item.sprite];
		const int x = item.x * 4 + item.shift;
		if (x < right && x + sprite.cols * 4 > left &&
		    item.y < bottom && item.y + sprite.rows > top) return true;
	}
	return false;
}


/**
 * Explode TNT.
 */
void Sim::detonate () {

	static constexpr int8_t places[6][2] = {{0, -30}, {-6, -10}, {6, -10}, {-6, 10}, {6, 10}, {0, 30}};

	for (const auto& place: places)
		spawnSpark(playerCol + place[0], playerY + place[1], deathSparkAnim, DrawItem::IN_FRONT);

	shakeFrames = 10;

	for (int i = 0; i < ACTORS; i++) {

		Actor& actor = actors[i];

		if (!actorUsed[i] || (actor.hitPoints <= 0) || isUnneeded(actor)) continue;
		if (wideSolo() && i >= DOS_ACTORS && !inBlastView(actor)) continue;

		actorHitTimer[i] = 4;
		actor.hitPoints = std::max(actor.hitPoints - 2, 0);

		if (actor.hitPoints > 0) {

			if ((actor.kind == KIND_SCENERY) && (actor.block.hitTile != 0)) damageBlock(actor);
			else spawnSpark(actor.x, actor.y, deathSparkAnim, 0);

		} else if ((actor.kind == KIND_SNAKE) && (actor.path.segments > 0)) {

			shortenSnake(actor, 1);

		} else {

			playSoundAt(actor.sample, actor.x);
			killActor(actor, i, actor.x, actor.y, deathSparkAnim);

		}

	}

	output->fadeBright(0xF);
	flashTimer = 0xE;

}


/**
 * Handle invincibility, and draw sparkles and shields.
 */
void Sim::updateSparkles () {

	if (invincibleTime > 0) {

		sparkleHead++;
		invincibleTime--;

		if (hurtTimer == 0) {

			if ((invincibleTime == 120) || (invincibleTime == 60)) output->playSound(invincibleSound);

			sparkles[sparkleHead] = {static_cast<uint8_t>(sparkleHead * 0x43), 15, static_cast<uint16_t>(playerCol),
				static_cast<uint16_t>(playerY)};

		}

		const int firstSprite = level.anims[level.sparkAnim % BLOCK_ANIM].frames[0];

		for (Sparkle& sparkle: sparkles) {

			if (sparkle.life == 0) continue;

			sparkle.life--;
			sparkle.phase++;
			if (drawQueue.size() >= 0x7F) break;

			const int spriteNo = firstSprite + (sparkle.life >> 2);
			const SpriteFrame& sprite = level.sprites[spriteNo];

			queueSprite(spriteNo, sprite.offsetX + sparkle.x + bob(sparkle.phase),
				sprite.offsetY + sparkle.y + sparkleWave(sparkle.phase),
				(sparkleShift(sparkle.phase) + playerX) & 3, 0);

		}

		return;

	}

	memset(sparkles, 0, sizeof(sparkles));

	if (shieldHits > 0) singleShield = false;
	if (shieldHits > 4) shieldHits = 4;

	if (!singleShield && (shieldHits <= 0)) return;

	// Angles of the shields, by their number
	static constexpr uint8_t angles[4][4] = {{0}, {0, 0x40}, {0, 0x2A, 0x55}, {0, 0x40, 0x20, 0x60}};

	const int anim = (shieldHits > 0)? level.shieldAnim: level.singleShieldAnim;
	const int count = singleShield? 2: std::min<int>(shieldHits, 4);

	if (speedX == 0) orbitPhase += facingRight? 2: -2;
	else orbitPhase += speedX;

	for (int i = 0; i < count; i++) {

		const int angle = orbitPhase + angles[count - 1][i];
		const int x = circle(angle + 0x20) + playerX;

		queueAnim(anim, static_cast<uint16_t>(x) >> 2, circle(angle) + playerY, tick >> 2, x & 3, 0);

	}

}


/**
 * Find out which bird the player would get next.
 *
 * @return The bird's number, or -1 if the player cannot have another one
 */
int Sim::nextBird () const {

	// The original's only bird has to be gone before there can be a new one
	if (birds[0].state <= 0) return (birds[0].state == 0)? 0: -1;

	if (!manyBirds) return -1;

	for (int i = 1; i < BIRDS; i++) if (birds[i].state <= 0) return i;

	return -1;

}


/**
 * Give the player a bird.
 *
 * @return The bird, whose trail has yet to be set, or nullptr if the player cannot have another one
 */
Bird* Sim::newBird () {

	const int number = nextBird();

	if (number < 0) return nullptr;

	birds[number].state = BIRD_PRESENT;

	return birds + number;

}


/**
 * Make a bird follow the player, with a delay.
 *
 * @param number The bird's number
 */
void Sim::updateBird (int number) {

	Bird& bird = birds[number];

	if (bird.state < 0) {

		bird.state--;
		if (bird.state < -60) bird.state = 0;

	}

	bird.trailPos = (bird.trailPos + 1) % TRAIL;

	const Position& oldest = bird.trail[bird.trailPos];
	const Position& next = bird.trail[(bird.trailPos + 1) % TRAIL];
	const Position& recent = bird.trail[(bird.trailPos + TRAIL - 8) % TRAIL];
	const Position& newest = bird.trail[(bird.trailPos + TRAIL - 4) % TRAIL];

	// More than one bird fly side by side
	const int side = (number == 0)? 0: (number & 1)? -1: 1;
	const int place = (number + 1) / 2;

	int x = ((oldest.x + next.x) / 2) + bob(tick + 0x40 + (number * 0x30)) + (side * place * 56);

	if (number > 0) x = std::max(x, 0);

	bird.x = static_cast<uint16_t>(x) >> 2;
	bird.y = ((oldest.y + recent.y + newest.y - (3 * 30)) / 3) - bob(tick + (number * 0x30)) - (place * 8);
	if (bird.y + 20 > waterLevel) bird.y = waterLevel - 20;

	int attr = (speedBoost == SPEED_FOREVER)? DrawItem::FLASH: 0;

	if ((bird.state < 0) && ((tick & 3) < 2)) attr = DrawItem::FLASH;

	queueAnim((facingRight && (bird.state >= 0))? level.birdAnimR: level.birdAnimL, bird.x, bird.y, playerFrame, x & 3,
		attr);

	bird.trail[bird.trailPos] = {playerX, static_cast<int16_t>(playerY + (crouching? 10: 0))};

}

} // namespace jj1
