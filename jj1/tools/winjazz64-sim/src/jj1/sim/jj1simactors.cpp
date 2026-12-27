
/**
 *
 * @file jj1simactors.cpp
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
 * Enemies, pickups, platforms and other actors in the level simulation.
 *
 */


#include "jj1sim.h"

#include <algorithm>
#include <cstddef>
#include <cstring>


namespace jj1 {

namespace {

constexpr int LEVEL_MAX = 0x7FF; ///< Last column and last pixel row of a level
constexpr int SIDE_MAX = 0x7AF; ///< Right limit of some actors
constexpr int MAX_FALL_SPEED = 3;

constexpr int LAUNCHER_RECOVERING = 0xFF; ///< Value of launcher.holdTimer


/**
 * Let an actor make a step only after a number of passes.
 *
 * @return Whether or not it is time for a step
 */
bool isStepTime (Actor& actor) {

	if (actor.moveTimer <= actor.moveDelay) return false;

	actor.moveTimer = 0;

	return true;

}


/**
 * Split a distance into columns and a remainder.
 *
 * @param distance Pixels, will be replaced by columns
 *
 * @return Remaining pixels
 */
int splitPixels (int& distance) {

	const int rest = (distance < 0)? 3 - (-distance & 3): distance & 3;

	// Leaves out a pixel
	distance = ((distance < 0)? distance - 4: distance) / 4;

	return rest;

}

} // namespace


/**
 * Start a bridge.
 */
void Sim::startBridge (Actor& actor) {

	int number = 0;

	while ((number < BRIDGES - 1) && bridges[number].used) number++;

	Bridge& bridge = bridges[number];

	actor.modifier = MOD_PLATFORM;
	actor.bridge.no = number;

	bridge.used = true;
	bridge.sprite = level.anims[actor.walkL % ANIMS].frames[0];
	bridge.step = actor.bridge.step;
	bridge.height = level.sprites[bridge.sprite].rows;
	bridge.x = actor.x;
	bridge.y = actor.y;
	bridge.current = 0;
	bridge.last = std::min<int>(static_cast<uint8_t>(actor.bridge.planks - 1), BRIDGE_PLANKS - 1);

	const int angleStep = 512 / std::max<int>(bridge.last, 1);

	for (int i = 0; i <= bridge.last; i++) {

		bridge.planks[i].y = actor.y;
		bridge.planks[i].lowest = actor.y + sinMul(actor.bridge.sag, i * angleStep);

	}

}


/**
 * Let a bridge sag below the player, and draw it.
 */
void Sim::updateBridge (const Actor& actor) {

	Bridge& bridge = bridges[actor.bridge.no % BRIDGES];
	Bridge::Plank* planks = bridge.planks;
	bool touched = false;

	for (int i = 1; (i <= bridge.last) && !touched; i++) {

		const int x = bridge.x + ((i - 1) * bridge.step);
		const int feet = playerY + 31;

		if ((playerCol <= x) && (playerCol + 8 > x) && (feet > planks[i].y) && (feet <= planks[i].y + bridge.height)) {

			bridge.current = i;
			touched = true;
			planks[i].y = std::min<int>(planks[i].y + 1, planks[i].lowest);
			speedY = 0;
			playerY = planks[i].y - 30;
			onBridge = true;

		}

	}

	if (!touched && frameParity) {

		if (planks[bridge.current].y > bridge.y) planks[bridge.current].y--;
		else bridge.current = 0;

	}

	if (bridge.current > 0) {

		// Quarters of a sine on both sides

		const int sag = planks[bridge.current].y - bridge.y;

		int angleStep = 256 / bridge.current;

		for (int i = 0; i < bridge.current; i++) planks[i].y = bridge.y + sinMul(sag, i * angleStep);

		angleStep = 256 / (bridge.last - bridge.current + 1);

		for (int i = bridge.current + 1; i <= bridge.last; i++)
			planks[i].y = bridge.y - sinMul(sag, (i - bridge.last) * angleStep);

	}

	for (int i = 0; i <= bridge.last; i++)
		queueSprite(bridge.sprite, bridge.x + (i * bridge.step), planks[i].y, 0, drawAttr);

}


/**
 * Make an actor look at the player.
 */
void Sim::faceHero (Actor& actor) {

	if (actor.x < playerCol) actor.facing = 1;
	else if (actor.x > playerCol) actor.facing = -1;
	else actor.facing = 0;

}


/**
 * Whether or not there is a place to walk to next to an actor.
 *
 * @param actor The actor
 * @param x The column next to the actor
 * @param height Height at which the column must be free, relative to the actor
 * @param foot Distance from the actor's origin to its base
 */
bool Sim::canWalk (const Actor& actor, int x, int height, int foot) const {

	return cellFree(x, actor.y + height) && !cellFree(x, actor.y + foot + 2) && (x > 0);

}


/**
 * Make an actor walk, turning at walls and ledges.
 */
void Sim::walkOnLedge (Actor& actor, int spriteNo, int foot) {

	if (!isStepTime(actor)) return;

	const int height = (foot >> 1) + 2;

	if (actor.facing == -1) {

		if (canWalk(actor, actor.x - 1, height, foot)) actor.x--;
		else actor.facing = 1;

	} else {

		if (canWalk(actor, actor.x + level.sprites[spriteNo].cols, height, foot)) actor.x++;
		else actor.facing = -1;

	}

}


/**
 * Make an actor walk towards the player, stopping at walls and ledges.
 *
 * @param shy Whether or not the actor only moves behind the player's back
 */
void Sim::chaseOnLedge (Actor& actor, int spriteNo, int foot, bool shy) {

	if (!isStepTime(actor)) return;

	if ((playerCol + 10 < actor.x) && !(shy && facingRight)) {

		if (canWalk(actor, actor.x - 1, foot >> 1, foot)) {

			actor.x--;
			actor.facing = -1;

		}

	} else if ((actor.x + 10 < playerCol) && !(shy && !facingRight)) {

		if (canWalk(actor, actor.x + level.sprites[spriteNo].cols, foot >> 1, foot)) {

			actor.x++;
			actor.facing = 1;

		}

	}

}


/**
 * Make an actor walk, falling off ledges and turning at walls.
 *
 * @param follow Whether or not the actor turns back when it gets away from the player
 */
void Sim::walk (Actor& actor, int spriteNo, int foot, bool follow) {

	const int width = level.sprites[spriteNo].cols;
	uint8_t& fallSpeed = actor.walker.fallSpeed;

	auto floorless = [&] () { return cellFree(actor.x + (width >> 1), actor.y + foot + 2); };

	if (fallSpeed > 0) {

		// The first step is still forwards

		if (fallSpeed == 1) actor.x += actor.facing;
		fallSpeed = std::min(fallSpeed + frameParity, MAX_FALL_SPEED);
		actor.y += fallSpeed;
		if (!floorless()) fallSpeed = 0;

	}

	if (!isStepTime(actor)) return;

	if (floorless()) {

		if (fallSpeed == 0) fallSpeed = 1;

		return;

	}

	const bool left = (actor.facing == -1);

	fallSpeed = 0;

	if (left) {

		if (follow && (playerCol - 30 > actor.x)) actor.facing = 1;

		if (cellFree(actor.x, actor.y + (foot >> 1)) && (actor.x > 1)) actor.x--;
		else actor.facing = 1;

	} else {

		if (follow && (playerCol + 30 < actor.x)) actor.facing = -1;

		if (cellFree(actor.x + width, actor.y + (foot >> 1))) actor.x++;
		else actor.facing = -1;

	}

}


/**
 * Make an actor follow a path of the level.
 *
 * @param actor The actor
 * @param number The path
 *
 * @return Whether or not the actor has made a step
 */
bool Sim::followPath (Actor& actor, int number) {

	const uint16_t* path = level.paths[number % PATHS];
	const int oldX = actor.x;
	uint8_t& pos = actor.path.pos;

	if ((actor.moveTimer <= actor.moveDelay) && (pos >= 2) && (pos <= path[0])) return false;

	actor.moveTimer = 0;

	if ((pos < 2) || (pos >= path[0])) pos = 2;
	else pos++;

	placeOnPath(actor, path, pos, actor.x, actor.y);

	if (actor.x > oldX) actor.facing = 1;
	else if (actor.x < oldX) actor.facing = -1;

	return true;

}


/**
 * Find a point on a path.
 *
 * @param actor Actor that follows the path
 * @param path The path: length, unused, points (x in the high byte, y in the low byte)
 * @param pos Number of the point
 * @param x Will be set to the x-coordinate
 * @param y Will be set to the y-coordinate
 */
void Sim::placeOnPath (const Actor& actor, const uint16_t* path, int pos, int16_t& x, int16_t& y) {

	x = actor.orgX + static_cast<int8_t>(path[pos] >> 8);
	y = actor.orgY + static_cast<int8_t>(path[pos] & 0xFF);

}


/**
 * Move a snake, and draw its tail.
 */
void Sim::moveSnake (Actor& actor) {

	const uint16_t* path = level.paths[actor.path.no % PATHS];

	if (isStepTime(actor)) {

		actor.path.pos++;
		if (actor.path.pos >= path[0]) actor.path.pos = 2;

	}

	appendSnakeTail(actor, drawQueue, drawAttr);

	const int oldX = actor.x;

	placeOnPath(actor, path, actor.path.pos, actor.x, actor.y);

	if (actor.x > oldX) actor.facing = 1;
	else if (actor.x < oldX) actor.facing = -1;

}


void Sim::appendSnakeTail(const Actor& actor, std::vector<DrawItem>& items, int attr) const {
	const uint16_t* path = level.paths[actor.path.no % PATHS];
	for (int segment = actor.path.segments + 1; segment > 0; segment--) {

		const bool tip = (segment == actor.path.segments + 1);
		int pos = actor.path.pos - ((segment + 1) * actor.path.segmentGap);
		int16_t x, y;

		if (pos < 0) pos += path[0];
		pos = std::max(2, std::min(pos, PATH_POINTS - 1));

		placeOnPath(actor, path, pos, x, y);
		appendAnimation(items, tip? actor.path.tailAnim: actor.path.segmentAnim, x, y, actor.animFrame, 0, attr);

	}
}

/**
 * Move an actor relative to its origin, with a precision of one pixel, and draw it.
 *
 * @param actor The actor
 * @param dx Horizontal distance, in pixels
 * @param dy Vertical distance, in pixels
 */
void Sim::swing (Actor& actor, int dx, int dy) {

	const int oldX = actor.x;

	actor.animFrame = splitPixels(dx);
	platformPhaseDX = actor.animFrame - actor.deathSparkL;
	actor.deathSparkL = actor.animFrame; // Used as the previous value

	actor.x = actor.orgX + dx;
	actor.y = actor.orgY + dy;
	actor.facing = (actor.x > oldX)? 1: -1;

	const AnimDef& anim = level.anims[((actor.x > oldX)? actor.walkR: actor.walkL) % ANIMS];

	queueSprite(anim.frames[0], actor.x + anim.offsetX[0], actor.y + anim.offsetY[0], actor.animFrame, drawAttr);
	drawn = true;

}


/**
 * Move a ball on a chain, and draw both.
 *
 * @param actor The ball
 * @param angle Angle of the chain
 */
void Sim::moveChain (Actor& actor, int angle) {

	queueSprite(actor.chain.hubSprite, actor.orgX, actor.orgY, 0, drawAttr);

	int radius = actor.chain.gap;

	for (int i = 0; i < actor.chain.links; i++) {

		int dx = sinMul(radius, angle);
		const int shift = splitPixels(dx);

		queueSprite(actor.chain.linkSprite, actor.orgX + dx, actor.orgY + cosMul(radius, angle), shift, drawAttr);
		radius += actor.chain.gap;

	}

	swing(actor, sinMul(radius, angle), cosMul(radius, angle));

}


/**
 * Move a nut or similar, that rolls after having been shot.
 */
void Sim::moveRoller (Actor& actor, int foot) {

	if ((actor.par[5] != 0) || !isStepTime(actor)) return;

	if (cellFree(actor.x + 1, actor.y + foot)) actor.y += 2;

	// Slow down over time
	if ((clock & 0x7F) == 0) actor.moveDelay++;

	if ((actor.facing != -1) && (actor.facing != 1)) return;

	if (cellFree((actor.facing < 0)? actor.x: actor.x + 2, actor.y + 6)) {

		actor.x += actor.facing;

	} else {

		actor.y -= 4;
		actor.facing = -actor.facing;

	}

}


/**
 * Operate a device that catches the player and launches them upwards.
 */
void Sim::moveLauncher (Actor& actor, int spriteNo) {

	uint8_t& timer = actor.launcher.holdTimer;

	faceHero(actor);

	if (timer == LAUNCHER_RECOVERING) {

		actor.launcher.rearm--;
		if (actor.launcher.rearm == 0) timer = 0;

	} else if (timer == 0) {

		const int centre = actor.x + (level.sprites[spriteNo].cols >> 1);

		if ((((playerCol + 3) >> 2) != (centre >> 2)) || (actor.y - 64 >= playerY) || (playerY >= actor.y)) return;

		// Changes to playerCol last until the end of updateActors only

		if (playerCol > actor.x) playerCol--;
		else if (playerCol < actor.x) playerCol++;

		speedX = 0;

		if (playerY + actor.launcher.catchDepth > actor.y) {

			timer = actor.launcher.hold;
			playerY = actor.y;

		} else {

			playerY += 3;
			speedY = 2;

		}

	} else {

		playerY = actor.y;
		playerCol = actor.x;
		speedX = 0;
		speedY = 0;
		timer--;

		if (timer == 0) {

			timer = LAUNCHER_RECOVERING;
			actor.launcher.rearm = 200;
			playerY = actor.y - 6;
			jumpSpeed = -15;
			jumpActive = false;
			knockedBack = false;
			idleTimer = 0;
			output->playSound(actor.sample);

		}

	}

}


/**
 * Move a bouncing ball, that shakes the display.
 */
void Sim::moveBouncer (Actor& actor) {

	if (!actor.ball.started) {

		actor.ball.started = 1;
		actor.ball.rebound = -8;
		actor.ball.speedY = -8;

	}

	if (frameParity && (actor.ball.speedY < 8)) actor.ball.speedY++;

	actor.y += actor.ball.speedY;

	if (!cellFree(actor.x + 4, actor.y)) {

		actor.ball.rebound++;
		actor.ball.speedY = actor.ball.rebound;
		actor.ball.shakeY = 2;

	}

	const bool left = (actor.facing < 0);

	actor.x += left? -(frameParity + 1): frameParity + 1;

	if (!cellFree(left? actor.x: actor.x + 6, actor.y - 20)) {

		actor.ball.shakeX = 2;
		actorUsed[slot(actor)] = false;
		spawnSpark(actor.x, actor.y, actor.deathSparkL, 0);

	}

	if (actor.ball.shakeX > 0) {

		actor.ball.shakeX--;
		shakeX = random(17) - 8;

	}

	if (actor.ball.shakeY > 0) {

		actor.ball.shakeY--;
		shakeY = random(17) - 8;

	}

}


/**
 * Operate a source of bubbles, which come in bursts.
 */
void Sim::moveBubbleSource (Actor& actor, int foot) {

	if (actor.y + foot < waterLevel) {

		actor.fireTimer = 0;
		drawn = true; // Stay invisible

		return;

	}

	const int pause = events[actor.eventNo % EVENTS].fireSpeed;

	faceHero(actor);
	actor.fireTimer = 0;
	actor.burst.timer++;

	if (actor.burst.timer > pause) {

		if (frameParity) actor.fireTimer = actor.fireSpeed + 2;
		if (actor.burst.timer > pause + actor.burst.length) actor.burst.timer = 0;

	}

}


/**
 * Make a bubble rise around obstacles, up to the water line.
 */
void Sim::moveBubble (Actor& actor) {

	uint16_t& pixelX = actor.orgX;

	if (actor.par[0] == 0) {

		pixelX = actor.x << 2;
		actor.par[0] = 1;

	}

	if ((actor.y > 0) && cellFree(pixelX >> 2, actor.y - 1)) {

		actor.y--;

	} else if (cellFree((pixelX - 1) >> 2, actor.y - 1)) {

		actor.facing = -1;
		pixelX--;
		actor.y--;

	} else if (cellFree((pixelX + 1) >> 2, actor.y - 1)) {

		actor.facing = 1;
		pixelX++;
		actor.y--;

	} else actorUsed[slot(actor)] = false;

	const int16_t x = pixelX + sinMul(8, (tick << 4) + (slot(actor) << 7) + actor.y);

	actor.x = static_cast<uint16_t>(x) >> 2;
	drawShift = x & 3;

	if (actor.y < waterLevel) actorUsed[slot(actor)] = false;

}


/**
 * Move a shot that runs along the ground.
 */
void Sim::moveCrawlShot (Actor& actor, int spriteNo, int foot) {

	const bool left = (actor.facing < 0);
	int front;

	if (left) {

		// The original uses the sprite's number instead of the frame's, reading data of other animations

		const int8_t* offsets = reinterpret_cast<const int8_t*>(level.anims) +
			((actor.walkL % ANIMS) * sizeof(AnimDef)) + offsetof(AnimDef, offsetX);
		const int8_t* end = reinterpret_cast<const int8_t*>(level.anims + ANIMS);

		front = actor.x - ((offsets + spriteNo < end)? offsets[spriteNo]: 0) - 1;

	} else front = actor.x + level.sprites[spriteNo].cols + 1;

	if (cellFree(front, actor.y)) actor.x += left? -1: 1;
	else actorUsed[slot(actor)] = false;

	if (cellFree(actor.x, actor.y + foot + 4)) {

		actor.y += 4;
		queueAnim((left? actor.fireL: actor.fireR) & 0x7F, actor.x, actor.y, actor.animFrame, drawShift, drawAttr);
		drawn = true;

	}

}


/**
 * Draw a water kind out of the water.
 */
void Sim::drawDry (const Actor& actor) {

	queueAnim((actor.facing < 0)? actor.swimmer.dryAnimL: actor.swimmer.dryAnimR, actor.x, actor.y, actor.animFrame,
		drawShift, drawAttr);
	drawn = true;

}


/**
 * Move an actor according to its kind.
 *
 * @param actor The actor
 * @param spriteNo Current sprite
 * @param foot Distance from the actor's origin to its base
 */
void Sim::moveActor (Actor& actor, int spriteNo, int foot) {

	const int width = level.sprites[spriteNo].cols;
	const EventDef& event = events[actor.eventNo % EVENTS];
	const bool ownDirection = (actor.facing == -1);

	switch (actor.kind) {

		case KIND_STILL:

			faceHero(actor);

			break;

		case KIND_FALLER:

			if (isStepTime(actor)) {

				actor.y++;
				if ((actor.par[0] > 0) && (waterViewBottom() < actor.y)) actor.y = waterViewTop();

			}

			break;

		case KIND_LEDGE_WALKER: walkOnLedge(actor, spriteNo, foot); break;
		case KIND_LEDGE_CHASER: chaseOnLedge(actor, spriteNo, foot, false); break;
		case KIND_SHY_WALKER: chaseOnLedge(actor, spriteNo, foot, true); break;
		case KIND_WALKER: walk(actor, spriteNo, foot, false); break;
		case KIND_HERO_WALKER: walk(actor, spriteNo, foot, true); break;
		case KIND_PATH_FLYER: followPath(actor, actor.path.no); break;
		case KIND_SNAKE: moveSnake(actor); break;

		case KIND_AIM_FLYER:

			{

				const AnimDef& anim = level.anims[((actor.facing < 0)? actor.walkL: actor.walkR) % ANIMS];

				actor.fireTimer++;
				if (actor.fireTimer > actor.fireSpeed) actor.fireTimer = 0;

				actor.facing = shotAim(actor.x + anim.hotX, actor.y + anim.hotY, actor.facing, actor.fireType,
					actor.fireTimer != 0);

			}

			if (isStepTime(actor)) actor.x += actor.facing;

			break;

		case KIND_SINKER:

			actor.walker.fallSpeed = 0;

			if (cellFree(actor.x + (width >> 1), actor.y + foot + 2)) {

				actor.walker.fallSpeed = 1 + frameParity;
				actor.y += actor.walker.fallSpeed;

			} else faceHero(actor);

			break;

		case KIND_SIDE_MOVER:

			if (!isStepTime(actor)) break;

			if (!cellFree(ownDirection? actor.x - 1: actor.x + width + 1, actor.y + (foot >> 1))) {

				actor.facing = ownDirection? 1: -1;

			} else if (ownDirection) {

				if (actor.x > 1) actor.x--;

			} else if (actor.x + width < SIDE_MAX) actor.x++;

			break;

		case KIND_UP_DOWN_MOVER:

			if (!isStepTime(actor)) break;

			if (ownDirection) {

				if (cellFree(actor.x + 4, actor.y - 1) && (actor.y > 1)) actor.y--;
				else actor.facing = 1;

			} else {

				if (cellFree(actor.x + 4, actor.y + foot + 1) && (actor.y + foot < LEVEL_MAX)) actor.y++;
				else actor.facing = -1;

			}

			break;

		case KIND_PACER:

			if (!isStepTime(actor)) break;

			actor.x += ownDirection? -1: 1;
			actor.pacer.step++;

			if (actor.pacer.step > actor.pacer.length) {

				const int distance = event.pacer.length;

				actor.x = actor.orgX + (ownDirection? -distance: distance);
				actor.pacer.length = distance * 2;
				actor.pacer.step = 0;
				actor.facing = ownDirection? 1: -1;

			}

			break;

		case KIND_VERT_CHASER:

			if (isStepTime(actor)) {

				if (actor.y > playerY) {

					if (cellFree(actor.x + 3, actor.y - 1) && (actor.y > 1)) actor.y--;

				} else if (actor.y < playerY) {

					if (cellFree(actor.x + 3, actor.y + foot + 1) && (actor.y + foot < LEVEL_MAX)) actor.y++;

				}

			}

			actor.facing = (actor.x > playerCol)? -1: 1;

			break;

		case KIND_FLY_ACROSS:

			if (!isStepTime(actor)) break;

			actor.x += actor.facing;

			if (!keepVisible(actor) && ((actor.x >= scrollCol + (2 * VIEW_COLS)) || (actor.x + VIEW_COLS < scrollCol))) {

				retiredTiles.push_back(cell(actor.startX, actor.startY));
				actorUsed[slot(actor)] = false;
				spawnState(actor) = 0;

			}

			break;

		case KIND_SLIME_DROP:

			isStepTime(actor);

			break;

		case KIND_SCENERY:
		case KIND_WIND_ZONE:

			drawn = true;

			break;

		case KIND_STONE_RAIN:

			if (isStepTime(actor)) fireShot(actor.x - 8 + random(64), waterViewTop() + 4, 0, actor.fireType, false);

			actor.y += 4;

			if (waterViewBottom() < actor.y) {

				actor.x = random(64) + actor.orgX;
				actor.y = actor.orgY;

			}

			break;

		case KIND_ROLLER: moveRoller(actor, foot); break;

		case KIND_SPRING:

			actor.walkL = (actor.spring.bouncing == 1)? actor.spring.bounceAnim: actor.walkR;

			break;

		case KIND_FLOATER:

			faceHero(actor);

			// DoFloater (ACTORS.PAS 2516): keep the strict bounds and the
			// one-pixel step. A dry map can have a sentinel below its last row.
			if ((!wideSolo() || level.hasWater()) &&
				waterLevel > waterViewTop() && waterLevel < waterViewBottom()) {

				// Follow the water line slowly

				const int oldY = actor.y;

				actor.y = std::max(oldY - 1, std::min(waterLevel - foot, oldY + 1));
				if (!cellFree(actor.x, actor.y + foot)) actor.y = oldY;

			} else actor.y = actor.orgY + 32 - foot;

			break;

		case KIND_BRIDGE:

			updateBridge(actor);
			drawn = true;

			break;

		case KIND_CHAIN_SPINNER:

			moveChain(actor, (actor.chain.phase * 4) + (tick * (event.facing + 1)));

			break;

		case KIND_CHAIN_PENDULUM:

			moveChain(actor, sinMul(256, (actor.chain.phase * 4) + (tick * (event.facing + 1))));

			break;

		case KIND_GLIDER:

			{

				const int time = (event.facing < 0)? -tick: tick;

				swing(actor, sinMul(actor.orbit.radiusX, (actor.orbit.phaseX * 4) + (time * actor.orbit.speedX)),
					cosMul(actor.orbit.radiusY, (actor.orbit.phaseY * 4) + (time * actor.orbit.speedY)));

			}

			break;

		case KIND_PENDULUM:

			{

				const int angle = sinMul(256, (actor.orbit.phaseX * 4) + (tick * (event.facing + 1)));

				swing(actor, sinMul(actor.orbit.radiusX, angle), cosMul(actor.orbit.radiusY, angle));

			}

			break;

		case KIND_SHY_FLYER:

			if (!isStepTime(actor)) break;

			if (facingRight? (playerCol - 11 > actor.x): (playerCol + 10 < actor.x)) {

				actor.facing = facingRight? 1: -1;
				actor.x += actor.facing;

				if (playerY - 32 > actor.y) actor.y++;
				else if (playerY + 32 < actor.y) actor.y--;

			}

			break;

		case KIND_JUMPER:

			// The direction is used as the vertical speed

			if (isStepTime(actor) && actor.jumper.ready) {

				playSoundAt(actor.sample, actor.x);
				actor.jumper.ready = 0;
				actor.facing = -actor.jumper.speed;
				actor.jumper.time = 0;

			}

			actor.jumper.time++;
			if ((actor.jumper.time & 3) == 0) actor.facing++;
			actor.facing = std::min<int>(actor.facing, 5);
			actor.y += actor.facing;

			if (actor.y >= actor.orgY) {

				actor.y = actor.orgY;

				if (actor.jumper.wait > 0) {

					actor.jumper.wait--;

				} else {

					actor.jumper.wait = event.jumper.wait;
					actor.jumper.ready = 1;

				}

			}

			break;

		case KIND_DROP_PLATFORM:

			if (((actor.modifier == MOD_PLATFORM) && onPlatform && (platformActor == slot(actor))) ||
				((playerCol - 4 < actor.x) && (playerCol + 8 > actor.x))) {

				if (actor.drop.timer >= actor.drop.delay) {

					if (actor.drop.timer == actor.drop.delay) playSoundAt(actor.sample, actor.x);
					if (frameParity) actor.drop.speed = std::min(actor.drop.speed + 1, 6);
					actor.y += actor.drop.speed;

				} else actor.drop.timer++;

			} else actor.drop.timer = 0;

			break;

		case KIND_MIRROR_A:
		case KIND_MIRROR_B:

			queueSprite(level.skyOrb + (scrollX & 3), actor.x, actor.y - 2, 0, drawAttr);
			drawQueue.back().type = (actor.kind == KIND_MIRROR_A)? DrawItem::MIRROR_A: DrawItem::MIRROR_B;
			drawn = true;

			break;

		case KIND_CRAWL_SHOT: moveCrawlShot(actor, spriteNo, foot); break;
		case KIND_BOUNCER: moveBouncer(actor); break;

		case KIND_WATER_WALKER:

			if (actor.y + foot - 3 > waterLevel) walkOnLedge(actor, spriteNo, foot);
			else drawDry(actor);

			break;

		case KIND_SWIMMER:

			if (actor.y + foot - 3 > waterLevel) {

				if (followPath(actor, actor.swimmer.path)) actor.y = std::max(actor.y, waterLevel);

			} else {

				// The original was probably meant to check the opposite
				if (!cellFree(actor.x + (width >> 1), actor.y + foot + 2)) actor.y++;

				drawDry(actor);

			}

			break;

		case KIND_TURNER:

			if (actor.turner.timer < actor.turner.delay) {

				actor.turner.timer++;

			} else {

				actor.turner.timer = 0;
				faceHero(actor);

			}

			break;

		case KIND_LAUNCHER: moveLauncher(actor, spriteNo); break;
		case KIND_BUBBLE_SOURCE: moveBubbleSource(actor, foot); break;
		case KIND_BUBBLE: moveBubble(actor); break;

		default:

			moveBoss(actor, spriteNo, foot);

			break;

	}

}


/**
 * Make an actor fire if it is time to.
 *
 * @return Whether or not the actor is busy firing, instead of moving
 */
bool Sim::fireActor (Actor& actor) {

	if ((actor.fireSpeed == 0) || (actor.kind == KIND_AIM_FLYER)) return false;

	actor.fireTimer++;

	if (actor.fireTimer < actor.fireSpeed) return false;

	// Limited number of shots
	if ((events[actor.eventNo % EVENTS].shots != 0) && (actor.shots == 0)) return false;

	actor.shots--;
	if (actor.fireTimer == actor.fireSpeed) actor.animFrame = 0;

	const bool left = (actor.facing < 0);
	const int fireAnim = left? actor.fireL: actor.fireR;
	const AnimDef& anim = level.anims[fireAnim % ANIMS];

	if (fireAnim == (left? actor.walkL: actor.walkR)) {

		// No animation

		fireShot(actor.x + anim.hotX, actor.y + anim.hotY, actor.facing, actor.fireType, false);
		actor.fireTimer = 0;

		return false;

	}

	if ((actor.kind == KIND_SCENERY) || (actor.kind == KIND_BRIDGE)) return false;

	actor.animTimer++;

	if (actor.animTimer > actor.animSpeed) {

		actor.animFrame++;
		actor.animTimer = 0;

	}

	if (actor.animFrame >= anim.count) {

		actor.animFrame = 0;
		actor.fireTimer = 0;

		return false;

	}

	if (actor.animFrame == std::max(anim.count - 2, 0)) {

		fireShot(actor.x + anim.hotX, actor.y + anim.hotY, actor.facing, actor.fireType, false);
		actor.animFrame++;

	}

	queueAnim(fireAnim, actor.x, actor.y, actor.animFrame, 0, drawAttr);
	drawn = true;

	return true;

}


/**
 * Remove an actor that is far out of view, so that it can start again.
 */
void Sim::removeDistant (Actor& actor) {
	if (keepVisible(actor)) return;

	struct Margins { int left, above, right, below; };

	const Margins margins =
		(actor.modifier == MOD_PLATFORM)? Margins {0x78, 0xC0, 0xC8, 0x180}:
		(actorsPrevious > 30)? Margins {0x20, 0x60, 0x68, 0x120}:
		(actorsPrevious > 20)? Margins {0x30, 0x80, 0x80, 0x120}:
		(actorsPrevious > 10)? Margins {0x50, 0xA0, 0xA0, 0x140}:
		(actorsPrevious > 5)? Margins {0xA0, 0xC0, 0xF0, 0x180}:
		Margins {0x140, 0x140, 0x190, 0x200};

	if ((actor.x + margins.left >= scrollCol) && (actor.x <= scrollCol + margins.right) &&
		(actor.y + margins.above >= scrollY) && (actor.y <= scrollY + margins.below) && (actor.x <= LEVEL_MAX) &&
		(actor.y <= LEVEL_MAX)) return;

	retiredTiles.push_back(cell(actor.startX, actor.startY));
	actorUsed[slot(actor)] = false;
	spawnState(actor) = 0;
	releaseActor(actor);

}


/**
 * Give back what an actor has reserved.
 */
void Sim::releaseActor (const Actor& actor) {

	if (actor.kind == KIND_SCENERY) {

		uint16_t& tile = map[cell(actor.startX, actor.startY)];

		savedBlockUsed[actor.block.slot & 15] = false;
		tile = (tile & 0xFF00) | actor.block.ownTile;

	} else if (actor.kind == KIND_BRIDGE) bridges[actor.bridge.no % BRIDGES].used = false;

}


/**
 * Remove all actors, so that they can start again.
 */
void Sim::clearActors () {

	for (Actor& actor: actors) if (actorUsed[slot(actor)]) releaseActor(actor);

	memset(spawned, 0, sizeof(spawned));
	retiredTiles.clear();
	activeArea = {};
	std::fill(actorUsed, actorUsed + (wideSolo() ? ACTORS : DOS_ACTORS - 1), false); // The original forgets the last one

}


/**
 * Animate an actor, and move it.
 */
void Sim::animateActor (Actor& actor) {

	actor.animTimer++;

	if (actor.animTimer > actor.animSpeed) {

		actor.animTimer = 0;
		actor.animFrame++;

	}

	if ((actor.kind == KIND_SPRING) && (actor.animFrame >= level.anims[actor.spring.bounceAnim % ANIMS].count)) {

		actor.walkL = actor.walkR;
		actor.animFrame = 1;
		actor.spring.bouncing = 0;

	}

	const AnimDef& anim = level.anims[((actor.facing < 0)? actor.walkL: actor.walkR) % ANIMS];

	actor.animFrame = std::max(anim.wrap(actor.animFrame), 0);
	moveActor(actor, anim.frames[actor.animFrame], anim.footOffset);

}


/**
 * Move and draw an actor.
 */
void Sim::updateActor (Actor& actor) {

	const int number = slot(actor);

	platformPhaseDX = 0;
	drawn = false;
	drawShift = 0;
	drawAttr = actor.inFront + actorHitTimer[number];

	if ((actor.kind == KIND_DEVAN_BOSS) || (actor.modifier == MOD_BOSS)) {

		if (actor.hitPoints <= 0) {

			if (actor.kind == KIND_DEVAN_BOSS) updateDeadDevan(actor);
			else updateDeadBoss(actor);

			return;

		}

		bossActor = number;
		bossEnergy = actor.hitPoints;

	}

	if (actor.kind == KIND_DEVAN_BOSS) {

		moveBoss(actor, 0, 0);

	} else {

		actor.moveTimer++;

		// Is there something to shoot for the birds?

		if ((birds[0].y - 16 < actor.y) && (birds[0].y + 48 > actor.y) &&
			(facingRight? (birds[0].x < actor.x): (birds[0].x > actor.x)) &&
			((actor.modifier == MOD_ENEMY) || (actor.modifier == MOD_BOSS) ||
			(actor.modifier == MOD_UNUSED_AMMO_1))) enemyInRange = true;

		if ((actor.modifier == MOD_PLATFORM) && (platformActor == number)) {

			platformDX = actor.x;
			platformDY = actor.y;

		}

		if (!fireActor(actor)) animateActor(actor);

		if ((actor.modifier == MOD_PLATFORM) && (platformActor == number)) {

			platformDX = ((actor.x - platformDX) * 4) + platformPhaseDX;
			platformDY = actor.y - platformDY;

		}

	}

	if ((level.kind < 3) || (actor.modifier != MOD_BOSS)) removeDistant(actor);

	if (!drawn) queueAnim((actor.facing < 0)? actor.walkL: actor.walkR, actor.x, actor.y, actor.animFrame, drawShift,
		drawAttr);

}


/**
 * Move and draw all actors.
 */
void Sim::updateActors () {

	int16_t count = 0;

	bossHitGuard = false;
	bossEnergy = 0;
	enemyInRange = false;
	onBridge = false;
	platformDX = 0;
	platformDY = 0;

	for (Actor& actor: actors) {

		if (!actorUsed[slot(actor)]) continue;

		count++;
		updateActor(actor);

		// Nothing else moves while Devan's machine is being destroyed
		if ((actor.kind == KIND_DEVAN_BOSS) && (actor.hitPoints <= 0)) break;

	}

	actorsPrevious = count;

}

} // namespace jj1
