
/**
 *
 * @file jj1simshots.cpp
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
 * Animations, collisions, shots and effects in the level simulation.
 *
 */


#include "jj1sim.h"

#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <cstring>


namespace jj1 {

namespace {

constexpr int MAX_LINKS = 9; ///< Number of animations that can follow an animation
constexpr int SPAWN_ACTOR = 4; ///< Mode of shot types that start actors
constexpr int MAX_BOUNCES = 16;
// World pixels, independent of output scaling. Two tiles beyond the
// visible playfield keep a shot alive during a small camera reversal.
constexpr int SHOT_PAD = 2 * 32;
constexpr int SHOT_SOUND_COL = 0x14;

} // namespace


/**
 * Look up a sine.
 *
 * @param angle Angle, 1024 = full circle
 *
 * @return Sine, 32767 = 1
 */
int Sim::sine (int angle) {

	static const std::vector<int16_t> sines = [] {

		std::vector<int16_t> table;

		for (int i = 0; i < 1024; i++)
			table.push_back(std::lround(32767.0 * std::sin(i * 3.14159265358979323846 / 512.0)));

		return table;

	} ();

	return sines[angle & 1023];

}


/**
 * Multiply by a sine, rounding down.
 *
 * @param radius Factor
 * @param angle Angle, 1024 = full circle
 */
int Sim::sinMul (int radius, int angle) {

	return (static_cast<int16_t>(radius * 2) * sine(angle)) >> 16;

}


/**
 * Multiply by a cosine, rounding down. The cosine is one step short of a quarter of a circle ahead of the sine.
 */
int Sim::cosMul (int radius, int angle) {

	return sinMul(radius, angle + 255);

}


/**
 * Whether or not a place in the level is free. Places outside the level wrap around.
 *
 * @param x X-coordinate, in columns
 * @param y Y-coordinate, in pixels
 */
bool Sim::cellFree (int x, int y) const {

	const int block = map[cell((x & 0x7FF) >> 3, (y & 0x7FF) >> 5)] & 0xFF;

	return !((blockMask[block][(y & 31) >> 2] >> (x & 7)) & 1);

}


/**
 * Draw a sprite.
 */
void Sim::queueSprite (int sprite, int x, int y, int shift, int attr) {

	drawQueue.push_back({static_cast<int16_t>(x), static_cast<int16_t>(y), static_cast<int16_t>(sprite),
		static_cast<uint8_t>(shift), static_cast<uint8_t>(attr), DrawItem::SPRITE, 0});

}


/**
 * Draw an animation, and those linked to it.
 *
 * @param anim Animation
 * @param x X-coordinate, in columns
 * @param y Y-coordinate, in pixels
 * @param frame Frame number, wrapped to the length of the animation
 * @param shift Pixels to add to the x-coordinate
 * @param attr See DrawItem::attr
 */
void Sim::queueAnim (int anim, int x, int y, int frame, int shift, int attr) {
	appendAnimation(drawQueue, anim, x, y, frame, shift, attr);
}

void Sim::appendAnimation(std::vector<DrawItem>& items, int anim, int x, int y, int frame, int shift, int attr) const {

	for (int links = 0; links <= MAX_LINKS; links++) {

		if ((anim < 0) || (anim >= BLOCK_ANIM)) return;

		const AnimDef& def = level.anims[anim];
		const int index = def.wrap(frame);

		if (index < 0) return;

		if (def.frames[index] != NO_SPRITE)
			items.push_back({static_cast<int16_t>(x + def.offsetX[index]), static_cast<int16_t>(y + def.offsetY[index]),
				static_cast<int16_t>(def.frames[index]), static_cast<uint8_t>(shift), static_cast<uint8_t>(attr), DrawItem::SPRITE, 0});

		if (def.next == 0) return;

		anim = def.next;
		x += def.nextDX;
		y += def.nextDY;

	}

}


/**
 * Whether or not an animation overlaps a rectangle.
 */
bool Sim::animHits (int anim, int x, int y, int frame, int left, int top, int right, int bottom) const {

	for (int links = 0; links <= MAX_LINKS; links++) {

		if ((anim < 0) || (anim >= ANIMS)) return false;

		const AnimDef& def = level.anims[anim];
		const int index = def.wrap(frame);

		if (index < 0) return false;

		if (def.frames[index] != NO_SPRITE) {

			const SpriteFrame& sprite = level.sprites[def.frames[index]];
			const int spriteX = x + def.offsetX[index];
			const int spriteY = y + def.offsetY[index];

			if ((right > spriteX) && (spriteX + sprite.cols > left) && (bottom > spriteY) &&
				(spriteY + sprite.rows > top)) return true;

		}

		if (def.next == 0) return false;

		anim = def.next;
		x += def.nextDX;
		y += def.nextDY;

	}

	return false;

}


/**
 * Whether or not a sprite (an enemy's shot) overlaps the player.
 */
bool Sim::spriteHitsHero (int spriteNo, int x, int y) const {

	const SpriteFrame& sprite = level.sprites[spriteNo];

	return animHits(heroAnim, playerCol, playerY, playerFrame, x, y, x + sprite.cols - 1, y + sprite.rows);

}


/**
 * Whether or not a sprite (a player's shot) overlaps an actor.
 */
bool Sim::spriteHitsActor (int spriteNo, int x, int y, const Actor& actor) const {

	const SpriteFrame& sprite = level.sprites[spriteNo];

	return animHits((actor.facing < 0)? actor.walkL: actor.walkR, actor.x, actor.y, actor.animFrame, x, y,
		x + sprite.cols + 1, y + sprite.rows);

}


/**
 * Whether or not an actor touches the player.
 */
bool Sim::actorHitsHero (const Actor& actor) const {

	return animHits((actor.facing < 0)? actor.walkL: actor.walkR, actor.x, actor.y, actor.animFrame, boxL, boxT, boxR,
		boxB);

}


/**
 * Set the player's hit box to the current sprite, less one column on either side.
 */
void Sim::setHeroBox () {

	const AnimDef& anim = level.anims[heroAnim % ANIMS];
	const int index = std::max(anim.wrap(playerFrame), 0);
	const SpriteFrame& sprite = level.sprites[anim.frames[index]];

	boxL = anim.offsetX[index] + playerCol + 1;
	boxR = boxL - 2 + sprite.cols;
	boxT = anim.offsetY[index] + playerY;
	boxB = boxT + sprite.rows;

}


/**
 * Start an actor.
 *
 * @param event Event to copy
 * @param col X-coordinate, in columns
 * @param y Y-coordinate of the top of the tile on the bottom of which to place the actor
 * @param facing Direction
 */
void Sim::spawnActor (int event, int col, int y, int facing) {

	if ((event <= 0) || (event >= EVENT_ONE_WAY)) return;

	const int number = std::find(actorUsed, actorUsed + DOS_ACTORS, false) - actorUsed;

	if (number >= DOS_ACTORS) return;

	Actor& actor = actors[number];

	actorUsed[number] = true;
	platformActor = number;

	static_cast<EventDef&>(actor) = events[event];
	actor.eventNo = number; // Yes, really
	actor.animFrame = 0;
	actor.facing = facing;
	actor.orgX = col;
	actor.orgY = y;
	actor.x = actor.orgX;
	actor.y = actor.orgY + 32 - level.anims[actor.walkL % ANIMS].footOffset;
	actor.startX = actor.orgX >> 3;
	actor.startY = actor.orgY >> 5;

}


/**
 * Start an effect, if possible.
 *
 * @param motion How the effect moves
 * @param x X-coordinate, in columns
 * @param y Y-coordinate, in pixels
 * @param speedX Columns per pass
 * @param speedY Pixels per pass
 * @param anim Animation, or sprite for Effect::SPRITE
 */
void Sim::spawnEffect (Effect::Motion motion, int x, int y, int speedX, int speedY, int anim) {

	Effect* effect = std::find_if(effects, effects + EFFECTS, [] (const Effect& e) { return e.anim == 0; });

	if (effect == effects + EFFECTS) return;

	if (motion != Effect::SPRITE) anim &= 0x7F;

	*effect = {static_cast<int16_t>(x), static_cast<int16_t>(y), static_cast<int8_t>(speedX),
		static_cast<int8_t>(speedY), static_cast<uint8_t>(anim), 0, static_cast<uint8_t>(motion)};

}


/**
 * Move and draw the effects.
 */
void Sim::updateEffects () {

	for (Effect& effect: effects) {

		if (effect.anim == 0) continue;

		// Some effects exist in every second frame only
		if ((effect.motion == Effect::HOLD) && !frameParity) continue;

		if (effect.motion == Effect::RISE) {

			effect.y -= effect.speedY;

		} else {

			effect.x += effect.speedX;
			effect.y += effect.speedY;

		}

		switch (effect.motion) {

			case Effect::ONCE:
			case Effect::RISE:

				if (effect.speedY < 6) effect.speedY += gravityTick;

				break;

			case Effect::SPRITE:
			case Effect::HOLD:

				if (effect.speedY < 6) effect.speedY++;

				break;

			case Effect::LOOP:

				if (frameParity && (effect.speedY < 4)) effect.speedY += gravityTick;

				break;

		}

		// Remove what has left the view

		const int top = wideSolo() ? viewTop(shotViewHeight) - SHOT_PAD : int(scrollY);
		const int bottom = wideSolo() ? viewTop(shotViewHeight) + shotViewHeight - 1 + SHOT_PAD : scrollY + VIEW_ROWS;
		if ((effect.motion == Effect::RISE)? (effect.y + 10 < top): (effect.y > bottom)) {

			effect.anim = 0;

			continue;

		}

		if (effect.motion == Effect::SPRITE) {

			queueSprite(effect.anim, effect.x, effect.y, 0, frameParity? 0: DrawItem::IN_FRONT);

			continue;

		}

		queueAnim(effect.anim, effect.x, effect.y, effect.frame, 0, DrawItem::IN_FRONT);

		if ((effect.motion == Effect::LOOP) || (frameParity && (effect.motion != Effect::HOLD))) effect.frame++;

		if ((effect.motion == Effect::ONCE) && frameParity && (effect.frame >= level.anims[effect.anim].count))
			effect.anim = 0;

	}

}


/**
 * Start an animation in a fixed place.
 *
 * @param x X-coordinate, in columns
 * @param y Y-coordinate, in pixels
 * @param anim Animation, or an animation + 128 for a number of flying pieces
 * @param flags DrawItem::IN_FRONT, or 0
 */
void Sim::spawnSpark (int x, int y, int anim, int flags) {

	if (anim & 0x80) {

		for (int i = 0; i < 6; i++) spawnEffect(Effect::ONCE, x, y, 1 - (i % 3), 3 - random(6), anim);

		return;

	}

	for (Spark& spark: sparks) {

		if (spark.anim == 0) {

			spark = {static_cast<int16_t>(x), static_cast<int16_t>(y), static_cast<uint8_t>((flags & 0x80) + anim), 0};

			return;

		}

	}

}


/**
 * Draw the sparks.
 */
void Sim::updateSparks () {

	for (Spark& spark: sparks) {

		// Those in front show in every second frame
		if ((spark.anim == 0) || (!frameParity && (spark.anim & 0x80))) continue;

		queueAnim(spark.anim & 0x7F, spark.x, spark.y, spark.frame, 0, spark.anim & 0x80);

		if (frameParity) {

			spark.frame++;
			if (spark.frame >= level.anims[spark.anim & 0x7F].count) spark.anim = 0;

		}

	}

}


/**
 * Find a free slot for a shot.
 *
 * @return The shot, NULL if there is none
 */
Shot* Sim::freeShot () {

	for (Shot& shot: shots) if (shot.sprite == 0) return &shot;

	return nullptr;

}


/**
 * Aim, for an actor that fires downwards while moving.
 *
 * @param x X-coordinate of the actor, in columns
 * @param y Y-coordinate of the actor, in pixels
 * @param facing The actor's current direction
 * @param type Shot type
 * @param aimOnly Do not fire
 *
 * @return Direction to go (-1, 0 or 1)
 */
int Sim::shotAim (int x, int y, int facing, int type, bool aimOnly) {

	if (y > playerY) {

		// Below the player

		if (x - playerCol < -40) return 1;
		if (x - playerCol > 40) return -1;

		return facing;

	}

	const ShotType& shotType = level.shotTypes[type % SHOT_TYPES];
	const int mask = ((shotType.pattern != SHOT_DIRECTED) || (facing == 0))? 0: 0x80;
	int errors[2];

	for (int i = 0; i < 2; i++) {

		const int speedX = shotType.speedX[i], speedY = shotType.speedY[i];
		const int distance = speedY? static_cast<int16_t>((playerY - y) * speedX) / speedY: 0;

		if (!aimOnly && (shotType.sprite[i] != 0) && ((speedX & mask) == (facing & mask)) &&
			(x + distance > playerCol) && (x + distance < playerCol + 10)) {

			Shot* shot = freeShot();

			if (shot) {

				shot->x = x;
				shot->y = y;
				shot->sprite = shotType.sprite[i];
				shot->speedX = speedX;
				shot->speedY = speedY;
				shot->tag = shotType.mode[i] + type;

			}

		}

		errors[i] = (x + distance - (playerCol + 4)) / 2;

	}

	const int step = -errors[(abs(errors[0]) > abs(errors[1]))? 1: 0];

	return std::max(-1, std::min(step, 1));

}


/**
 * Fire.
 *
 * @param x X-coordinate, in columns
 * @param y Y-coordinate, in pixels
 * @param direction Direction (-1, 0 or 1)
 * @param type Shot type
 * @param player Whether or not it is the player's (or the bird's) shot
 */
void Sim::fireShot (int x, int y, int direction, int type, bool player) {

	type %= SHOT_TYPES;

	const ShotType& shotType = level.shotTypes[type];
	const int tag = (player? Shot::PLAYER: 0) + type;

	if ((shotType.pattern == SHOT_DEBRIS_A) || (shotType.pattern == SHOT_DEBRIS_B)) {

		Shot* shot = freeShot();

		if (!shot) return;

		shot->sprite = shotType.sprite[(random(4) + 1) % ShotType::SHOTS];
		shot->x = x - (level.sprites[shot->sprite].cols >> 1);
		shot->y = y;
		shot->speedX = (shotType.pattern == SHOT_DEBRIS_B)? 0: direction;
		shot->speedY = -1 - random(abs(shotType.speedY[0]));
		shot->tag = tag + Shot::FALLS;
		shot->state = 0;

		return;

	}

	const bool carried = (shotType.pattern == SHOT_CARRIED);
	const int mask = (carried || ((shotType.pattern == SHOT_DIRECTED) && (direction != 0)))? 0x80: 0;

	for (int i = 0; i < ShotType::SHOTS; i++) {

		const int speed = shotType.speedX[i];

		if ((shotType.sprite[i] == 0) || ((speed != 0) && ((speed & mask) != (direction & mask)))) continue;

		if (shotType.mode[i] == SPAWN_ACTOR) {

			spawnActor(shotType.sprite[i], x, y, direction & mask);

			continue;

		}

		Shot* shot = freeShot();

		if (!shot) continue;

		const SpriteFrame& sprite = level.sprites[shotType.sprite[i]];

		shot->sprite = shotType.sprite[i];
		shot->x = (speed < 0)? x - sprite.cols: x;
		shot->y = y - (sprite.rows >> 1);
		shot->speedX = speed + (carried? speedX / 4: 0);
		shot->speedY = shotType.speedY[i];
		shot->tag = shotType.mode[i] + tag;
		shot->state = carried? 1: 0;

	}

	output->playSound(shotType.fireSound, SHOT_SOUND_COL);

}


int Sim::viewLeftAt(int scrollX, int width) {
	if (width <= VIEW_COLS * 4) return scrollX;
	return std::max(0, std::min(MAP_COLS * 32 - width, scrollX - (width - VIEW_COLS * 4) / 2));
}

int Sim::viewTopAt(int scrollY, int height) {
	if (height <= VIEW_ROWS + 1) return scrollY;
	return std::max(0, std::min(MAP_ROWS * 32 - height, scrollY - (height - VIEW_ROWS) / 2));
}

/**
 * Move and draw the shots, and find out what they hit.
 */
void Sim::updateShots () {

	for (uint8_t& timer: actorHitTimer) if (timer > 0) timer--;

	// Extended shots no longer occupy one of the original 16 slots.
	shotTrails.erase(std::remove_if(shotTrails.begin(), shotTrails.end(), [&](ShotTrail& trail) {
		if (--trail.remaining <= 0) return true;
		return !advanceExtendedShot(trail.shot, true);
	}), shotTrails.end());

	for (Shot& shot: shots) {

		if (shot.sprite == 0) continue;

		queueSprite(shot.sprite, shot.x, shot.y, 0, 0);

		int blast = 0;

		if ((shot.tag & Shot::CLASS) > Shot::FALLS) {

			// Shots of this class explode. That could have been delayed, but never is.

			const ShotType& type = level.shotTypes[shot.tag & Shot::TYPE];
			const SpriteFrame& sprite = level.sprites[shot.sprite];

			blast = level.anims[type.hitAnim % ANIMS].frames[0];
			if ((blast > 0) && spriteHitsHero(blast, shot.x, shot.y)) hurtHero();
			spawnSpark(shot.x + (sprite.cols >> 1), shot.y + (sprite.rows >> 1), type.hitAnim, 0);
			playSoundAt(type.hitSound, shot.x);

		}

		if (shot.tag & Shot::PLAYER) updatePlayerShot(shot, blast);
		else if (cameraMode != CAMERA_TALLY) updateEnemyShot(shot);

		if (frameParity && (shot.tag & Shot::FALLS)) shot.speedY++;

	}

}


bool Sim::hitExtendedTarget(Shot& shot) {
	for (int i = 0; i < ACTORS; ++i) {
		Actor& actor = actors[i];
		if (!actorUsed[i] || actor.hitPoints <= 0) continue;
		if (isUnneeded(actor)) continue;
		if (actor.modifier == MOD_BOSS && (bossEnergy <= 0 || bossActor != i)) continue;
		if (!spriteHitsActor(shot.sprite, shot.x, shot.y, actor)) continue;
		hitActor(actor, i, shot, 0);
		if (actorUsed[i] && actor.hitPoints < 0) {
			shotPickups.push_back(actor);
			actorUsed[i] = false;
		}
		return true;
	}

	// Sample the exact pose drawn outside the active window. Do not start
	// distant AI, reserve actor slots or consume the activation RNG.
	const int x = shot.x / 8, y = shot.y / 32;
	for (int col = std::max(0, x - previewPadX); col <= std::min(MAP_COLS - 1, x + previewPadX); ++col) {
		for (int row = std::max(0, y - previewPadY); row <= std::min(MAP_ROWS - 1, y + previewPadY); ++row) {
			const int id = dormantEvent(col, row);
			if (!id || events[id].modifier == MOD_BOSS || events[id].hitPoints <= 0) continue;
			const int tile = cell(col, row);
			if (std::find(retiredTiles.begin(), retiredTiles.end(), tile) != retiredTiles.end()) continue;
			Actor target{};
			stagePreview(target, id, col, row);
			if (isUnneeded(target) || !spriteHitsActor(shot.sprite, shot.x, shot.y, target)) continue;
			hitActor(target, NO_ACTOR, shot, 0);
			if (target.hitPoints < 0 && target.modifier != MOD_ENEMY &&
				target.modifier != MOD_PLATFORM && target.kind != KIND_SCENERY)
				shotPickups.push_back(target);
			wounds.erase(std::remove_if(wounds.begin(), wounds.end(), [tile](const Wound& w) {
				return w.tile == tile;
			}), wounds.end());
			if (target.hitPoints > 0) {
				const uint8_t segments = target.kind == KIND_SNAKE ? target.path.segments : 0;
				wounds.push_back({tile, target.hitPoints, segments});
			}
			return true;
		}
	}
	return false;
}

bool Sim::advanceExtendedShot(Shot& shot, bool draw) {
	const int left = viewLeft(shotViewWidth), top = viewTop(shotViewHeight);
	const SpriteFrame& sprite = level.sprites[shot.sprite];
	const int pad = wideSolo() ? SHOT_PAD : 0;
	if ((shot.x + sprite.cols) * 4 <= left - pad || shot.x * 4 >= left + shotViewWidth + pad ||
		shot.y + sprite.rows <= top - pad || shot.y >= top + shotViewHeight + pad) return false;
	if (draw) queueSprite(shot.sprite, shot.x, shot.y, 0, 0);
	if (!(shot.tag & Shot::PLAYER)) {
		// An enemy projectile is as dangerous in the rest of a wide view as in
		// the DOS window. It just does not use one of the original slots there.
		const int x = shot.x + (shot.speedX > 0 ? sprite.cols : 0);
		const int y = shot.y + (shot.speedY > 0 ? sprite.rows : 0);
		if (spriteHitsHero(shot.sprite, shot.x, shot.y)) {
			if (wideSolo() && cameraMode != CAMERA_TALLY) {
				const ShotType& type = level.shotTypes[shot.tag & Shot::TYPE];
				hurtHero();
				spawnSpark(shot.x + (sprite.cols >> 1), shot.y + (sprite.rows >> 1), type.hitAnim, 0);
				output->playSound(type.hitSound);
			}
			return false;
		}
		if (!cellFree(x, y)) return false;
		shot.x += shot.speedX;
		shot.y += shot.speedY;
		if (frameParity && (shot.tag & Shot::FALLS)) shot.speedY++;
		return true;
	}
	const bool live = extendedDamage && !macro;
	if (live && hitExtendedTarget(shot)) return false;
	advancePlayerShot(shot, 0, !live);
	if (frameParity && (shot.tag & Shot::FALLS)) shot.speedY++;
	return shot.sprite != 0;
}

/**
 * Move one of the player's shots, and find out what it hits.
 *
 * @param shot The shot
 * @param blast Sprite of the explosion if the shot explodes, otherwise 0
 */
void Sim::updatePlayerShot (Shot& shot, int blast) {

	const bool outside = shot.y + 32 < scrollY || shot.y > scrollY + VIEW_ROWS ||
		shot.x < scrollCol || shot.x > scrollCol + VIEW_COLS - level.sprites[shot.sprite].cols;
	const bool extend = outside && !blast && (shot.tag & Shot::CLASS) <= Shot::FALLS &&
		(wideSolo() || shotViewWidth > VIEW_COLS * 4 || shotViewHeight > VIEW_ROWS + 1);
	Shot tail = shot;
	if (extend && extendedDamage && !macro) {
		// Transfer before the first out-of-camera collision test. Advance
		// the retired slot silently to preserve the DOS slot state.
		shot.sprite = 0;
		advancePlayerShot(shot, 0, true);
		if (advanceExtendedShot(tail, false)) shotTrails.push_back({tail, MAP_COLS * 8});
		return;
	}
	bool hit = false;
	if (outside) shot.sprite = 0;

	// Removed shots still hit the first actor

	for (int i = 0; i < ACTORS; i++) {

		if (actorUsed[i] && (actors[i].hitPoints > 0) && !isUnneeded(actors[i]) &&
			spriteHitsActor((blast > 0)? blast: shot.sprite, shot.x, shot.y, actors[i])) {

			hit = true;
			hitActor(actors[i], i, shot, blast);

			break;

		}

		if (shot.sprite == 0) break;

	}

	// Preserve the original cull, hit order, bounce effects and fire cadence.
	advancePlayerShot(shot, blast, false);
	if (extend && !hit && advanceExtendedShot(tail, false)) shotTrails.push_back({tail, MAP_COLS * 8});
}

void Sim::advancePlayerShot(Shot& shot, int blast, bool visual) {
	const ShotType& type = level.shotTypes[shot.tag & Shot::TYPE];
	const SpriteFrame& sprite = level.sprites[shot.sprite];

	if (shot.state > 0) {

		// Bounce

		const bool right = cellFree(shot.x + sprite.cols, shot.y);
		const bool left = cellFree(shot.x, shot.y);
		const bool top = cellFree(shot.x + (sprite.cols >> 1), shot.y);
		const bool bottom = cellFree(shot.x + (sprite.cols >> 1), shot.y + sprite.rows);
		const int oldState = shot.state;

		if (((shot.speedY < 0) && !top) || ((shot.speedY > 0) && !bottom)) {

			shot.state++;
			shot.speedY = -shot.speedY;

		}

		if (((shot.speedX < 0) && !left) || ((shot.speedX > 0) && !right)) {

			shot.state++;
			shot.speedX = -shot.speedX;

		}

		if (!visual && shot.state != oldState) playSoundAt(type.hitSound, shot.x);

		if (shot.state > MAX_BOUNCES) {

			if (!visual) spawnSpark(shot.x + ((shot.speedX > 0)? sprite.cols: 0), shot.y + ((shot.speedY > 0)? sprite.rows: 0),
				type.hitAnim, 0);
			shot.sprite = 0;

		}

		shot.x += shot.speedX;
		shot.y += shot.speedY;

		return;

	}

	if (shot.sprite != 0) {

		const int x = (shot.speedX > 0)? shot.x - 1 + sprite.cols: shot.x + 1;
		const int y = (shot.speedY > 0)? shot.y - 1 + sprite.rows: shot.y + 1;

		if (!cellFree(x, y)) {

			if (blast == 0) {

				if (!visual) spawnSpark(x, y, type.hitAnim, 0);
				if (!visual) playSoundAt(type.hitSound, x);
				shot.sprite = 0;

			} else shot.speedY = 0;

		}

	}

	// The shot's speed is relative to the view

	if (blast == 0) shot.x += shot.speedX + (scrollDX / 4);
	else shot.sprite = 0;

	shot.y += shot.speedY;

}


/**
 * Move one of the enemies' shots, and find out what it hits.
 */
void Sim::updateEnemyShot (Shot& shot) {

	const ShotType& type = level.shotTypes[shot.tag & Shot::TYPE];

	if ((shot.y < 0) || (shot.y + 60 < scrollY) || (shot.y > scrollY + VIEW_ROWS + 60) || (shot.x + 20 < scrollCol) ||
		(shot.x > scrollCol + 99)) {
		if (wideSolo() && (shot.tag & Shot::CLASS) <= Shot::FALLS &&
			(shot.speedX || shot.speedY || (shot.tag & Shot::FALLS))) {
			Shot tail = shot;
			if (advanceExtendedShot(tail, false)) shotTrails.push_back({tail, MAP_COLS * 8});
		}
		shot.sprite = 0;
	}

	if (shot.sprite > 0) {

		const SpriteFrame& sprite = level.sprites[shot.sprite];

		if (spriteHitsHero(shot.sprite, shot.x, shot.y)) {

			hurtHero();
			spawnSpark(shot.x + (sprite.cols >> 1), shot.y + (sprite.rows >> 1), type.hitAnim, 0);
			output->playSound(type.hitSound);
			shot.sprite = 0;

		} else {

			const int x = (shot.speedX > 0)? shot.x + sprite.cols: shot.x;
			const int y = (shot.speedY > 0)? shot.y + sprite.rows: shot.y;

			if (!cellFree(x, y)) {

				spawnSpark(x, y, type.hitAnim, 0);
				playSoundAt(type.hitSound, x);
				shot.sprite = 0;

			}

		}

	}

	shot.x += shot.speedX;
	shot.y += shot.speedY;

}


/**
 * Hit an actor with a shot.
 *
 * @param number The actor's number
 * @param shot The shot
 * @param blast Sprite of the explosion if the shot explodes, otherwise 0
 */
void Sim::hitActor (Actor& actor, int number, Shot& shot, int blast) {

	// The original means the shot's type, but uses the victim's kind
	const ShotType& type = level.shotTypes[actor.kind % SHOT_TYPES];

	if (number != NO_ACTOR) actorHitTimer[number] = 4;
	if (blast == 0) shot.sprite = 0;
	actor.hitPoints--;

	const int sparkX = level.sprites[shot.sprite].cols + shot.x;

	if (actor.modifier == MOD_BOSS) {

		if (bossHitGuard) bossHitGuard = false;
		else bossDeathTimer = 0x7E;

	} else if (actor.hitPoints == 0) {

		if ((actor.kind == KIND_SNAKE) && (actor.path.segments > 0)) {

			shortenSnake(actor, (shot.speedX > 0)? 1: -1);

		} else {

			killActor(actor, number, sparkX, shot.y, type.hitAnim);
			playSoundAt(actor.sample, shot.x);

		}

	} else if ((actor.kind == KIND_SCENERY) && (actor.block.hitTile != 0)) {

		if (number != NO_ACTOR) damageBlock(actor);
		else {
			// No saved-block slot belongs to a distant tile.
			uint16_t& tile = map[cell(actor.startX, actor.startY)];
			tile = (tile & 0xFF00) | actor.block.hitTile;
		}

	} else {

		spawnSpark(sparkX, shot.y, type.hitAnim, 0);
		playSoundAt(type.hitSound, shot.x);

	}

}


/**
 * Kill an actor that has lost its hit points.
 *
 * @param number The actor's number
 * @param x X-coordinate of the explosion, if the actor has none of its own
 * @param y Y-coordinate of the explosion, if the actor has none of its own
 * @param anim Animation of the explosion, if the actor has none of its own
 */
void Sim::killActor (Actor& actor, int number, int x, int y, int anim) {

	if ((actor.modifier == MOD_ENEMY) || (actor.kind == KIND_SCENERY) || (actor.modifier == MOD_PLATFORM)) {

		const int own = (actor.facing < 0)? actor.deathSparkL: actor.deathSparkR;

		if (own != 0) spawnSpark(actor.x, actor.y, own, 0);
		else spawnSpark(x, y, anim, 0);

		if (actor.kind != KIND_SCENERY) enemiesKilled++;
		score += actor.score;
		if (number != NO_ACTOR) actorUsed[number] = false;

	} else {

		// Anything else can be collected now

		spawnSpark(x, y, anim, 0);

	}

	actor.hitPoints = -99;
	actor.animFrame = 0;
	actor.animTimer = 0;
	clearEvent(actor);

	if (actor.kind == KIND_SCENERY) {

		uint16_t& tile = map[cell(actor.startX, actor.startY)];

		if (number != NO_ACTOR) savedBlockUsed[actor.block.slot & 15] = false;
		tile = (tile & 0xFF00) | actor.block.deadTile;

	} else if (number != NO_ACTOR && (actor.kind == KIND_ROLLER) && (actor.par[5] == 1)) {

		// Wakes up

		actor.par[5] = 0;
		actorUsed[number] = true;
		actor.hitPoints = 1;

	}

}


/**
 * Make a snake lose a segment instead of its life.
 *
 * @param actor The snake
 * @param direction Direction in which the segment flies
 */
void Sim::shortenSnake (Actor& actor, int direction) {

	spawnEffect(Effect::ONCE, actor.x, actor.y, direction, 0, actor.path.segmentAnim);
	actor.path.segments--;
	actor.hitPoints = events[actor.eventNo % EVENTS].hitPoints;

}


/**
 * Change the appearance and shape of a destructible tile that has been hit.
 *
 * @param actor The tile
 */
void Sim::damageBlock (const Actor& actor) {

	const int block = SAVED_BLOCKS + (actor.block.slot & 15);

	blockPicture[block] = blockPicture[actor.block.hitTile];
	memcpy(blockMask[block], blockMask[actor.block.hitTile], 8);

}

} // namespace jj1
