
/**
 *
 * @file jj1simbosses.cpp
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
 * Bosses in the level simulation.
 *
 */


#include "jj1sim.h"

#include <algorithm>
#include <cstdlib>


namespace jj1 {

namespace {

constexpr int MINION_EVENT = 0x74;

} // namespace


/// Dispatch after the caller has advanced the animation and selected its sprite and foot offset.
void Sim::moveBoss (Actor& actor, int spriteNo, int foot) {

	switch (actor.kind) {

		case KIND_DEVON_SHIP: moveDevonShip(actor, spriteNo); break;
		case KIND_DASH_BOSS: moveDashBoss(actor); break;
		case KIND_BIG_BOSS: moveBigBoss(actor); break;
		case KIND_OWL_BOSS: moveOwlBoss(actor); break;
		case KIND_TANK_BOSS: moveTankBoss(actor, spriteNo, foot); break;
		case KIND_SLAM_BOSS: moveSlamBoss(actor); break;
		case KIND_OWL_EGG: moveOwlEgg(actor, foot); break;
		case KIND_ZOONIK_BOSS: moveZoonikBoss(actor); break;
		case KIND_DEVAN_BOSS: moveDevanBoss(actor); break;
		case KIND_DEVAN_BIRD: moveDevanBird(actor); break;
		case KIND_SUBMARINE_BOSS: moveSubmarineBoss(actor); break;
		case KIND_SPIKE_MINE: moveSpikeMine(actor); break;

	}

}


/// Shake countdowns consume a random number even on their last pass.
void Sim::shakeBoss (Actor& actor, int range) {

	if (actor.machine.shake == 0) return;

	actor.machine.shake--;
	shakeY = random(range) - range / 2;

}


/// Shells and broken floor tiles scatter pieces in the same order, even when the effect slots are full.
void Sim::spawnBossPieces (int x, int y, int anim, int count) {

	for (int i = 0; i < count; i++) {

		const int pieceX = x + random(5);
		const int pieceY = y + random(0x14);
		const int dx = random(4) - 1;
		const int dy = random(0x10) - 8;

		spawnEffect(Effect::SPRITE, pieceX, pieceY, dx, dy, level.anims[anim % ANIMS].frames[i]);

	}

}


/// Replacing the whole tile also removes its event. The renderer reads the current map each frame.
void Sim::setTile (int col, int row, int tile) {

	if ((col < 0) || (col >= MAP_COLS) || (row < 0) || (row >= MAP_ROWS)) return;

	map[cell(col, row)] = tile;

}


/// SpawnActor with the orbit phase and parent slot of a boss minion.
void Sim::spawnMinion (int event, int x, int y, int parent, int phase) {

	if ((event <= 0) || (event >= EVENT_ONE_WAY)) return;

	const int number = std::find(actorUsed, actorUsed + DOS_ACTORS, false) - actorUsed;

	if (number >= DOS_ACTORS) return;

	Actor& actor = actors[number];

	actorUsed[number] = true;
	static_cast<EventDef&>(actor) = events[event];
	actor.eventNo = number;
	platformActor = number;
	actor.animFrame = 0;
	actor.minion.phase = phase;
	actor.minion.parent = parent;
	actor.facing = 0;
	actor.orgX = x;
	actor.orgY = y;
	actor.x = actor.orgX;
	actor.y = actor.orgY + 0x20 - level.anims[actor.walkL % ANIMS].footOffset;
	actor.startX = static_cast<uint16_t>(x) >> 3;
	actor.startY = static_cast<uint16_t>(y) >> 5;

}


/// Devon's ship flies a figure eight, then hops along and breaks the floor below it.
void Sim::moveDevonShip (Actor& actor, int spriteNo) {

	if (actor.hitPoints > events[actor.eventNo % EVENTS].hitPoints / 2) {

		const int dx = cosMul(actor.ship.radiusX, actor.ship.phase * 4);
		const int dy = sinMul(actor.ship.radiusY, actor.ship.phase * 8);

		actor.ship.phase++;
		actor.x = actor.orgX + dx;
		actor.y = actor.orgY + dy;
		actor.facing = (actor.ship.phase < 0x80)? -1: 1;
		return;

	}

	if ((actor.deathSparkL & 0x7F) != actor.walkL) {

		const AnimDef& anim = level.anims[((actor.facing < 0)? actor.walkL: actor.walkR) % ANIMS];

		spawnEffect(Effect::LOOP, anim.nextDX + actor.x, anim.nextDY + actor.y, (actor.facing < 0)? -1: 1,
			1, anim.next);
		actor.walkL = actor.fireL = actor.deathSparkL & 0x7F;
		actor.walkR = actor.fireR = actor.deathSparkR & 0x7F;

	}

	if (actor.ship.stuck == 0) {

		if (actor.facing == -1) {

			actor.x--;
			if (!cellFree(actor.x, actor.y + 10)) actor.facing = 1;

		} else {

			actor.x++;
			if (!cellFree(level.sprites[spriteNo % SPRITES].cols + actor.x, actor.y + 10)) actor.facing = -1;

		}

		actor.fireTimer = 0;
		actor.y += actor.ship.hopSpeed;
		if (((tick & 3) == 0) && (actor.ship.hopSpeed < 7)) actor.ship.hopSpeed++;

		if (actor.y >= 0x1A2) {

			const int edge = (actor.facing < 0)? 7: 0xD;
			const int col = static_cast<uint16_t>(actor.x + edge) >> 3;

			if ((col < MAP_COLS) && ((map[cell(col, 14)] & 0xFF) != 5)) actor.ship.stuck = 1;
			actor.ship.hopSpeed = -7;

		}

	} else {

		actor.ship.stuck++;
		actor.fireTimer = 0;

		if (actor.ship.stuck > 0x14) {

			const int edge = (actor.facing < 0)? 7: 0xD;

			setTile(static_cast<uint16_t>(actor.x + edge) >> 3, 14, 5);
			spawnBossPieces(actor.x + edge, actor.y + 0x1E, 44, 8);
			actor.ship.stuck = 0;
			actor.y -= 8;

		} else actor.y += ((tick & 3) >> 1)? 1: -1;

	}

}


/// Three arches, two dashes at the player's tile, four volleys, then a dash home.
void Sim::moveDashBoss (Actor& actor) {

	if (actor.dash.phase < 3) {

		actor.fireTimer = 0;
		actor.facing = (cosMul(0x80, actor.dash.step * 4 + 0x100) > 0)? 1: -1;
		const int dx = sinMul(0x50, actor.dash.step * 4 + 0x100);
		const int dy = 0x14 - sinMul(0x28, actor.dash.step * 8 + 0x300);

		actor.dash.step++;
		if ((actor.dash.step & 0x7F) == 0) actor.dash.phase++;
		actor.x = actor.orgX + dx;
		actor.y = actor.orgY + dy;
		return;

	}

	if (actor.dash.phase == 3) {

		actor.dash.step = 0;
		actor.dash.phase = 4;

	}

	if ((actor.dash.step == 0) && ((actor.dash.phase == 4) || (actor.dash.phase == 5)))
		actor.dash.tile = static_cast<uint16_t>(playerX + 0x10) >> 5;

	if ((actor.dash.step == 0) && (actor.dash.phase == 0xA))
		actor.dash.tile = static_cast<uint16_t>(actor.orgX + 0x50) >> 3;

	if ((actor.dash.phase == 4) || (actor.dash.phase == 5) || (actor.dash.phase == 0xA)) {

		actor.fireTimer = 1;
		const int oldX = actor.x;

		if (actor.dash.step < 0x80) {

			// The product wraps as a signed 16-bit Integer before the division.
			const int distance = static_cast<int16_t>(actor.x - actor.dash.tile * 8);
			actor.x -= static_cast<int16_t>(distance * actor.dash.step) / 0x80;
			int edge;

			if (actor.x < oldX) {

				actor.facing = -1;
				edge = 0;

			} else {

				if (actor.x > oldX) actor.facing = 1;
				edge = 0xE;

			}

			if (!cellFree(actor.x + edge, actor.y + 0x14) && !cellFree(actor.x + edge, actor.y + 0x28))
				actor.dash.step = 0x80;
			else actor.dash.step++;

		}

		if (actor.dash.step > 0x7F) {

			actor.dash.step = 0;
			actor.dash.phase++;
			if (actor.dash.phase > 0xA) actor.dash.phase = 0;
			if (actor.dash.phase == 6) actor.fireTimer = actor.fireSpeed - 1;

		}

	} else {

		actor.facing = (playerCol < actor.x)? -1: 1;
		if (actor.fireTimer == 0) actor.dash.phase++;

	}

}


/// Walk left, leap into the corner, hop out, pull the player with the evil eye, then walk home.
void Sim::moveBigBoss (Actor& actor) {

	int anim = 0;
	auto& state = actor.machine;

	actor.animTimer = 0;

	switch (state.state) {

		case 0:

			if (state.time == 0) {

				state.time = 1;
				actor.x = actor.orgX;
				actor.y = actor.orgY + 0x20 - level.anims[1].footOffset;
				actor.facing = -1;

			}

			actor.x--;
			if ((tick % 5) == 0) actor.animFrame++;
			anim = 1;

			if (actor.x < 0x28) {

				state.time = 0;
				state.state = 1;

			}

			break;

		case 1:

			if (state.time == 0) {

				state.speedY = -9;
				actor.facing = -1;

			}

			if (actor.facing == -1) {

				actor.y += state.speedY;
				if (actor.x > 0) actor.x--;
				if ((state.time & 3) == 0) state.speedY++;
				anim = 0xC;
				actor.animFrame = (state.speedY < 0)? 0: 1;

			}

			if ((actor.x == 0) && !cellFree(actor.x, level.anims[12].footOffset + actor.y)) {

				if (actor.facing == -1) state.shake = 5;
				actor.facing = 1;
				anim = 4;
				actor.animFrame = 0;

			} else actor.fireTimer = 0;

			state.time++;

			if (state.time > 0xC8) {

				state.time = 0;
				state.state = 2;

			}

			break;

		case 2:

			if (state.time == 0) state.speedY = -3;
			actor.fireTimer = 0;
			actor.y += state.speedY;
			if (actor.x < 0x50) actor.x++;
			if ((state.time & 3) == 0) state.speedY++;
			anim = (state.speedY < 0)? 0xC: 0xD;
			actor.animFrame = (state.speedY < 0)? 0: 1;

			if ((actor.y > static_cast<uint16_t>(actor.orgY - 0x64)) &&
				!cellFree(actor.x, level.anims[13].footOffset + actor.y)) {

				state.time = 0xC8;
				state.shake = 4;

			}

			state.time++;

			if (state.time > 0xC8) {

				state.time = 0;
				state.state = 3;

			}

			break;

		case 3:

			if (state.time < 4) shakeY = random(0x14) - 10;
			actor.y = actor.orgY + 0x20 - level.anims[1].footOffset;

			if (static_cast<int16_t>(actor.x + 8) < playerCol) {

				actor.facing = 1;
				anim = 0x11;
				actor.animFrame = 0;

				if (playerY > static_cast<uint16_t>(actor.orgY - 0x20)) {

					if (speedX < -2) speedX++;
					else if (speedX > -2) speedX--;

				}

			} else {

				actor.facing = -1;
				anim = 0x10;
				actor.animFrame = 0;

				if ((playerY > static_cast<uint16_t>(actor.orgY - 0x20)) && (playerCol < actor.x)) {

					if (speedX < 2) speedX++;
					else if (speedX > 2) speedX--;

				}

			}

			state.time++;

			if (state.time > 0xC8) {

				state.time = 0;
				state.state = 4;

			}

			break;

		case 4:

			if (state.time == 0) actor.facing = 1;
			actor.x++;
			if ((tick % 5) == 0) actor.animFrame++;
			anim = 2;

			if (actor.x >= actor.orgX) {

				state.time = 0;
				state.state = 0;

			}

			break;

	}

	shakeBoss(actor, 0x14);
	queueAnim(anim, actor.x, actor.y, actor.animFrame, 0, drawAttr);
	drawn = true;

}


/// Eggs crack for three seconds, burst, approach the owl, then circle it.
void Sim::moveOwlEgg (Actor& actor, int foot) {

	auto& state = actor.machine;

	switch (state.state) {

		case 0:

			actor.modifier = MOD_ENEMY;
			if ((tick & 3) == 0) actor.egg.fallSpeed++;
			actor.y += actor.egg.fallSpeed;
			actor.animFrame = 0;

			if (!cellFree(actor.x + 3, actor.y + foot)) {

				state.state = 1;
				state.time = 0;
				state.shake = 4;

			}

			break;

		case 1:

			actor.modifier = MOD_NOTHING;
			state.time++;
			if (state.time < 0x3C) actor.animFrame = 0;
			else if (state.time < 0x78) actor.animFrame = 1;
			else if (state.time < 0xB4) actor.animFrame = 2;
			else {

				state.state = 2;
				state.time = 0;

			}

			break;

		case 2:

			actor.modifier = MOD_NOTHING;
			state.time = 1;
			spawnBossPieces(actor.x, actor.y, actor.egg.shellAnim, 6);
			state.state = 3;
			break;

		case 3:

			actor.modifier = MOD_ENEMY;
			if (actor.y < owlY) actor.y++;
			else if (actor.y > owlY) actor.y--;
			actor.facing = (actor.x < owlX)? 1: ((actor.x > owlX)? -1: 0);
			if (static_cast<int16_t>(owlY + 0x40) > actor.y) actor.x += actor.facing;
			queueAnim((actor.facing < 0)? 0x2A: 0x2B, actor.x, actor.y, tick >> 2, 0, drawAttr);
			drawn = true;
			state.time++;

			if (state.time > 0x80) {

				state.time = 0;
				state.state = 4;

			}

			break;

		case 4: {

			const int angle = static_cast<int16_t>(tick * -8 + (slot(actor) % 5) * 0xCD);

			actor.x = owlX + 4 + sinMul(0x10, angle);
			actor.y = owlY + 0x18 + cosMul(0x2D, angle);
			const bool right = (owlDirection == 0)? (static_cast<int16_t>(owlY + 0x18) > actor.y):
				(owlDirection > 0);

			queueAnim(right? 0x2B: 0x2A, actor.x, actor.y, tick >> 2, 0, drawAttr);
			drawn = true;
			break;

		}

	}

	shakeBoss(actor, 10);

}


/// The owl lays five eggs over remembered player positions, then patrols.
void Sim::moveOwlBoss (Actor& actor) {

	int anim = 0;
	int eggAnim = 0;
	auto& state = actor.machine;

	actor.fireTimer = 0;
	actor.animTimer = 0;

	switch (state.state) {

		case 0:

			eggsLeft = 5;
			state.state = 1;
			break;

		case 1:

			if (state.time == 0) {

				state.time = 1;
				owlTargetX = playerCol;

				if ((owlTargetX > static_cast<uint16_t>(actor.orgX - 0x10)) && (owlTargetX < actor.orgX))
					owlTargetX = actor.orgX - 0x10;
				else if ((owlTargetX < static_cast<uint16_t>(actor.orgX + 0x20)) && (owlTargetX >= actor.orgX))
					owlTargetX = actor.orgX + 0x20;

				actor.x = actor.orgX;
				actor.y = actor.orgY + 0x20 - level.anims[1].footOffset;
				actor.facing = -1;

			}

			if (actor.x > owlTargetX) {

				actor.x--;
				actor.facing = -1;
				anim = actor.walkL;
				eggAnim = actor.fireL;

			} else if (actor.x < owlTargetX) {

				actor.x++;
				actor.facing = 1;
				anim = actor.walkR;
				eggAnim = actor.fireR;

			}

			if ((eggAnim != 0) && (actor.owl.laid < 5))
				queueAnim(eggAnim, level.anims[anim % ANIMS].hotX + actor.x,
					level.anims[anim % ANIMS].hotY + actor.y, actor.owl.eggFrame, 0, actor.inFront);

			if (actor.x == owlTargetX) {

				state.state = 2;
				state.time = 0;

			}

			if ((tick % 5) == 0) actor.animFrame++;
			break;

		case 2:

			if (actor.owl.laid < 5) {

				eggsLeft--;
				actor.owl.laid++;
				// Anim is a fresh local each pass: the original uses animation zero's hot spot here.
				spawnActor(4, level.anims[anim].hotX + actor.x, actor.y + 0x14 + level.anims[anim].hotY,
					actor.inFront);
				state.state = 3;
				actor.facing = 0;

			} else state.state = 5;

			break;

		case 3:

			if (actor.x > actor.orgX) {

				actor.facing = -1;
				actor.x--;
				anim = actor.walkL;

			} else if (actor.x < actor.orgX) {

				actor.facing = 1;
				actor.x++;
				anim = actor.walkR;

			}

			if ((tick % 5) == 0) actor.animFrame++;

			if (actor.x == actor.orgX) {

				state.time = 0;
				state.state = 4;

			}

			break;

		case 4:

			actor.animFrame = 1;
			anim = actor.walkL;
			state.time++;

			if (state.time > 0xC8) {

				state.time = 0;
				state.state = 1;

			}

			break;

		case 5:

			if (actor.facing < 0) {

				actor.facing = -1;
				actor.x--;
				anim = actor.walkL;
				if (actor.x < 0x18) actor.facing = 1;

			} else if (actor.facing == 1) {

				actor.facing = 1;
				actor.x++;
				anim = actor.walkR;
				if (actor.x > static_cast<uint16_t>(actor.orgX + 0x10)) actor.facing = -1;

			}

			if ((tick % 5) == 0) actor.animFrame++;
			break;

	}

	if (eggsLeft > 0) bossHitGuard = true;
	shakeBoss(actor, 0x14);
	owlX = actor.x;
	owlY = actor.y;
	owlDirection = actor.facing;
	queueAnim(anim, actor.x, actor.y, actor.animFrame, 0, drawAttr);
	drawn = true;

}


/// Alternate the two weapons after each volley, walking between walls at the event's pace.
void Sim::moveTankBoss (Actor& actor, int spriteNo, int foot) {

	if (actor.fireTimer == 0) {

		const EventDef& event = events[actor.eventNo % EVENTS];

		if (actor.fireType == 4) {

			actor.fireType = 9;
			actor.fireL = event.fireL;
			actor.fireR = event.fireR;

		} else {

			actor.fireType = 4;
			actor.fireL = event.par[2];
			actor.fireR = event.par[3];

		}

	}

	if (actor.moveTimer <= actor.moveDelay) return;

	actor.moveTimer = 0;

	if (actor.facing == -1) {

		if (cellFree(actor.x - 1, actor.y + 2 + (static_cast<uint16_t>(foot) >> 1)) && (actor.x > 1)) actor.x--;
		else actor.facing = 1;

	} else if (cellFree(level.sprites[spriteNo % SPRITES].cols + actor.x,
		actor.y + 2 + (static_cast<uint16_t>(foot) >> 1))) actor.x++;
	else actor.facing = -1;

}


/// Walk to a wall, turn towards the player, leap in a half sine, then walk home.
void Sim::moveSlamBoss (Actor& actor) {

	int anim = 0;
	auto& state = actor.machine;

	actor.animTimer = 0;

	switch (state.state) {

		case 0:

			if (state.time == 0) {

				state.time = 1;
				actor.x = actor.orgX;
				actor.y = actor.orgY + 0x20 - level.anims[1].footOffset;
				actor.facing = (playerCol < actor.x)? -1: 1;

			}

			if (actor.facing < 0) {

				actor.x--;
				anim = actor.walkL;

				if (actor.x < 0x18) {

					state.time = 0;
					state.state = 1;

				}

			} else {

				actor.x++;
				anim = actor.walkR;

				if (!cellFree(actor.x + 0x14, actor.orgY)) {

					state.time = 0;
					state.state = 1;

				}

			}

			if ((tick & 3) == 0) actor.animFrame++;
			break;

		case 1:

			actor.par[3] = static_cast<uint16_t>(playerCol) >> 3;
			actor.facing = (actor.par[3] < (static_cast<uint16_t>(actor.x) >> 3))? -1: 1;
			state.state = 3;
			break;

		case 2:

			if (state.time == 0) {

				state.time = 1;
				actor.y = actor.orgY + 0x20 - level.anims[1].footOffset;
				actor.facing = (actor.orgX < actor.x)? -1: 1;

			}

			if (actor.orgX < actor.x) {

				actor.facing = -1;
				actor.x--;
				anim = actor.walkL;

			} else if (actor.orgX > actor.x) {

				actor.facing = 1;
				actor.x++;
				anim = actor.walkR;

			} else {

				state.time = 0;
				state.state = 0;

			}

			if ((tick & 3) == 0) actor.animFrame++;
			break;

		case 3:

			actor.fireTimer = 0;

			if (actor.facing < 0) {

				if (actor.x > 0x18) actor.x--;
				anim = actor.walkL;

			} else if (actor.facing > 0) {

				if (actor.x < 0x80) actor.x++;
				anim = actor.walkR;

			}

			state.time++;
			actor.y = actor.orgY + 0x20 - level.anims[1].footOffset - sinMul(0x78, state.time << 3);
			if (state.time == 0x3E) state.shake = 5;

			if (state.time > 0x3F) {

				state.time = 0;
				state.state = 2;

			}

			if ((tick & 0xF) == 0) actor.animFrame++;
			break;

	}

	shakeBoss(actor, 0x14);
	queueAnim(anim, actor.x, actor.y, actor.animFrame, 0, drawAttr);
	drawn = true;

}

/// Zoonik alternates running and vanishing between two firing positions.
void Sim::moveZoonikBoss (Actor& actor) {

	int anim = 0;
	auto& state = actor.zoonik;
	EventDef& event = events[actor.eventNo % EVENTS];
	int16_t frame = event.animFrame;

	actor.fireTimer = 0;
	actor.animTimer = 0;

	switch (state.state) {

		case 0:
		case 4: {

			const bool atRight = state.state == 0;

			if (state.entered == 0) {

				state.entered = 1;
				if (atRight) {

					actor.x = actor.orgX;
					actor.y = actor.orgY + 0x20 - 0x2C;

				}
				frame = 0;
				actor.facing = atRight? -1: 1;

			}

			if (state.burstTime > 0) {

				const bool turn = (difficulty > NORMAL) && !crouching &&
					(atRight? (playerCol > actor.x): (playerCol < actor.x));
				const bool shootRight = atRight? turn: !turn;

				anim = shootRight? 0x7F: 0x7E;
				state.burstTime--;
				frame = (state.burstTime == 0)? 4: (tick & 1);

				if ((tick & 7) == 0) {

					spawnEffect(Effect::ONCE, actor.x + (shootRight? 6: 2), actor.y + 0x10, 0, 0,
						shootRight? 0x7C: 0x7D);
					fireShot(actor.x + (shootRight? 6: 0), actor.y + 0x16, shootRight? 1: -1,
						actor.fireType, false);

				}

			} else {

				if ((tick & 3) == 0) frame++;

				if ((state.burstTime == 0) && (frame == 3)) {

					state.burstTime = 0x20;
					anim = atRight? 0x7E: 0x7F;
					frame = 0;

				} else anim = atRight? 5: 6;

				if (frame == 6) {

					if (atRight) {

						if (event.zoonik.nextLeft == 1) {

							state.state = 1;
							event.zoonik.nextLeft = 0;

						} else {

							state.state = 3;
							event.zoonik.nextLeft = 1;

						}

					} else {

						if (event.zoonik.nextRight == 0) {

							state.state = 5;
							event.zoonik.nextRight = 1;

						} else {

							state.state = 7;
							event.zoonik.nextRight = 0;

						}

					}

					state.entered = 0;
					frame = 5;

				}

			}

			break;

		}

		case 1:
		case 5:

			if (state.entered == 0) {

				state.entered = 1;
				frame = 0;

			}

			anim = 3;
			if ((tick & 3) == 0) frame++;

			if (level.anims[anim].count == frame) {

				state.entered = 0;
				state.state++;
				frame--;

			}

			break;

		case 2:
		case 6: {

			const bool toLeft = state.state == 2;

			if (state.entered == 0) {

				state.entered = 1;
				frame = 0;
				actor.x = toLeft? 0x10: actor.orgX;

			}

			anim = 4;
			if ((tick & 3) == 0) frame++;

			if (level.anims[anim].count == frame) {

				state.entered = 0;
				state.state = toLeft? 4: 0;
				frame--;

			}

			break;

		}

		case 3:

			anim = 1;
			actor.x--;
			if ((tick & 3) == 0) frame++;

			if (actor.x == 0x10) {

				state.entered = 0;
				state.state = 4;

			}

			break;

		case 7:

			anim = 2;
			actor.x++;
			if ((tick & 3) == 0) frame++;

			if (actor.x == actor.orgX) {

				state.entered = 0;
				state.state = 0;

			}

			break;

	}

	queueAnim(anim, actor.x, actor.y, frame, 0, drawAttr);
	event.animFrame = frame;
	drawn = true;

}


/// Devan's machine has three targets; losing either dome changes its tiles and throws off the dome sprite.
void Sim::moveDevanBoss (Actor& actor) {

	actor.fireTimer = 0;
	actor.animTimer = 0;

	if (actor.devan.fullHealth < actor.hitPoints) {

		actor.devan.fullHealth = actor.hitPoints;
		eggsLeft = 0;
		// The original also clears three integers that are never read.

	}

	if (actor.hitPoints > actor.devan.fullHealth * 2 / 3) {

		actor.x = 0x80;
		actor.y = 0xE0;
		actor.facing = -1;
		actor.walkL = 0x1D;
		actor.animFrame = 0;
		queueAnim(actor.walkL, actor.x, actor.y, actor.animFrame, 0, drawAttr);

	} else if (actor.hitPoints > actor.devan.fullHealth / 3) {

		if (map[cell(0x10, 7)] == 0xA3) {

			spawnEffect(Effect::SPRITE, 0x80, 0xE0, 1, -3, level.anims[0x1D].frames[0]);
			setTile(0x10, 7, 0xA0);

		}

		actor.x = 0x95;
		actor.y = 0xE0;
		actor.facing = -1;
		actor.walkL = 0x1E;
		actor.animFrame = 0;
		queueAnim(actor.walkL, actor.x, actor.y, actor.animFrame, 0, drawAttr);

	} else {

		if (map[cell(0x12, 7)] == 0xA5) {

			spawnEffect(Effect::SPRITE, 0x95, 0xE0, -1, -3, level.anims[0x1E].frames[0]);
			setTile(0x12, 7, 0xA2);

		}

		actor.x = 0x82;
		actor.y = 0xE0;
		actor.facing = -1;
		actor.walkL = 0x1F;
		actor.animFrame = 0;
		queueAnim(actor.walkL, actor.x, actor.y, actor.animFrame, 0, drawAttr);

	}

	int frame = (tick & 0x3F) >> 3;

	queueAnim(3, 0xA4, 0xB0, frame, 0, 0);

	if (frame == 4) {

		bool birdAlive = false;

		for (int i = 0; i < ACTORS; i++) {

			if (actorUsed[i] && (actors[i].kind == KIND_DEVAN_BIRD)) {

				birdAlive = true;
				break;

			}

		}

		if (!birdAlive) {

			for (int i = 0; i < 3; i++) spawnMinion(MINION_EVENT, 0xA8, 0xBE, slot(actor), 0);

		}

	}

	if (actor.devan.guardTime == 0) {

		if (((tick & 0x3F) == 0) && (random(4) == 0)) actor.devan.guardTime = 1;
		queueAnim(1, 0x88, 0x83, 0, 0, 0);

	} else {

		frame = (actor.devan.guardTime - 1) >> 3;
		queueAnim(2, 0x88, 0x83, frame, 0, 0);
		actor.devan.guardTime++;
		if (actor.devan.guardTime > 0x60) actor.devan.guardTime = 0;

	}

	if (actor.devan.shockTime == 0) {

		if (actorHitTimer[slot(actor)] > 0) actor.devan.shockTime = 1;
		queueAnim(4, 0x98, 0x8C, tick >> 3, 0, 0);

	} else {

		queueSprite(0xF0, level.anims[4].offsetX[0] + 0x98, level.anims[4].offsetY[0] + 0x8C, 0, 0);
		actor.devan.shockTime++;
		if (actor.devan.shockTime > 0xF) actor.devan.shockTime = 0;

	}

	drawn = true;

}


/// Birds approach a drifting Lissajous figure around the player, with a radius that shrinks to 160 pixels.
void Sim::moveDevanBird (Actor& actor) {

	if (actor.machine.state == 0) {

		if (actor.hitPoints > 1) actor.hitPoints = 1;
		actor.orgX = actor.x * 4;
		const int dx = static_cast<int16_t>(playerX - actor.orgX);
		const int dy = static_cast<int16_t>(playerY - actor.y);

		const int absX = static_cast<int16_t>(std::abs(dx));
		const int absY = static_cast<int16_t>(std::abs(dy));

		// The comparison is signed offsets, not their magnitudes; Abs(-32768) also stays negative.
		if (dx > dy) actor.orgY = absX + absY / 2;
		else actor.orgY = absY + absX / 2;

		actor.orgY += random(0x64);
		actor.par[3] = random(0x40) + 0xC0;
		actor.machine.state = 1;

	}

	if ((actor.minion.parent < BOSS_SLOT_END) && (actors[actor.minion.parent].hitPoints <= 0)) actor.hitPoints = 0;

	const int16_t targetX = playerX - sinMul(actor.orgY >> 2, actor.par[3] << 3);
	const int16_t targetY = playerY + 10 - cosMul(actor.orgY / 3, actor.par[3] << 2);
	int dx = static_cast<int16_t>(targetX - actor.orgX);

	if (dx < 0) {

		actor.facing = -1;

		if (difficulty <= NORMAL) actor.orgX--;
		else {

			if (dx < -2) dx = -2;
			if (cellFree(static_cast<uint16_t>(actor.orgX - 2) >> 2, actor.y)) actor.orgX += dx;
			else actor.orgX--;

		}

	} else if (dx > 0) {

		actor.facing = 1;

		if (difficulty <= NORMAL) actor.orgX++;
		else {

			if (dx > 2) dx = 2;
			if (cellFree(static_cast<uint16_t>(actor.orgX + 2) >> 2, actor.y)) actor.orgX += dx;
			else actor.orgX++;

		}

	}

	const int dy = static_cast<int16_t>(targetY - actor.y);

	if (dy < 0) actor.y--;
	else if (dy > 0) actor.y++;
	actor.par[3]++;
	if (actor.orgY > 0xA0) actor.orgY--;
	actor.x = actor.orgX >> 2;
	queueAnim((actor.facing < 0)? actor.walkL: actor.walkR, actor.x, actor.y, actor.animFrame, actor.orgX & 3, 0);
	drawn = true;

}


/// The submarine alternates 256 calm passes with 1024 passes of whirlpool.
void Sim::moveSubmarineBoss (Actor& actor) {

	if (actor.submarine.started == 0) {

		const int mines = difficulty + 3;

		for (int i = 0; i < mines; i++) spawnMinion(MINION_EVENT, actor.x, actor.y, slot(actor), i * 0x100 / mines);

		// These really are the bridge planks: bridges and the whirlpool share this state in the original.
		for (Bridge::Plank& plank: bridges[0].planks) plank = {0, 0};
		actor.orgX = actor.x * 4;
		actor.orgY = 0;
		actor.submarine.started = 1;

	}

	switch (actor.machine.state) {

		case 0:

			actor.orgX = actor.startX * 0x20 + sinMul(0xA0, tick);
			actor.submarine.radius = sinMul(0x14, tick) + 0x3C;
			if (static_cast<int16_t>(actor.y + 0x22) > waterLevel) actor.y--;
			else if (static_cast<int16_t>(actor.y + 0x24) < waterLevel) actor.y++;
			queueAnim(4, static_cast<uint16_t>(actor.orgX + 0xB) >> 2, actor.y + 0x2E, tick / 0xC,
				(actor.orgX + 0xB) & 3, drawAttr);
			actor.orgY++;

			if (actor.orgY >= 0x100) {

				actor.machine.state = 1;
				actor.machine.time = 0;
				actor.orgY = 0;

			}

			break;

		case 1: {

			if (actor.machine.time == 0) {

				actor.machine.time = 1;
				actor.submarine.period = 0xC0;

				for (int i = 0; i < BRIDGE_PLANKS; i++) {

					bridges[0].planks[i].y = i * 0x80 + random(0x50);
					bridges[0].planks[i].lowest = random(0xC) + 0xE;

				}

				for (int i = 0; i < BRIDGE_PLANKS; i++) bridges[1].planks[i].y = i * 2 - 100;

			}

			const bool pulling = actor.orgY < 0x384;

			if (pulling) {

				if (actor.submarine.period > 0x10) actor.submarine.period--;

			} else if (actor.submarine.period < 0xC0) actor.submarine.period++;

			actor.submarine.radius = sinMul(0x14, tick) + 0x3C;
			if (static_cast<int16_t>(actor.y + 0x22) > waterLevel) actor.y--;
			else if (static_cast<int16_t>(actor.y + 0x24) < waterLevel) actor.y++;

			int step = actor.submarine.period >> 4;

			queueAnim(4, static_cast<uint16_t>(actor.orgX + 0xB) >> 2, actor.y + 0x2E,
				step? tick / step: 0, (actor.orgX + 0xB) & 3, drawAttr);
			step = 0xE - step;

			if (pulling && (step > 8) && (playerX > static_cast<uint16_t>(actor.orgX - 0x78)) &&
				(playerX < static_cast<uint16_t>(actor.orgX + 0x78)) && (playerY > waterLevel)) {

				if (playerX < actor.orgX) playerX++;
				else if (playerX > actor.orgX) playerX--;

			}

			bridges[0].y = actor.y + 0x2E + 6 + 0x40;

			for (int i = 0; i < BRIDGE_PLANKS; i++) {

				Bridge::Plank& bubble = bridges[0].planks[i];
				int16_t& height = bridges[1].planks[i].y;

				if (!pulling && (height >= 0x3F)) continue;

				bubble.y -= step;

				if (pulling) {

					height++;
					if (height > 0x3F) height = 0;

				} else height = (height + 1) & 0x3F;

				const int16_t px = actor.orgX + 0x13 + sinMul(bubble.lowest -
					(static_cast<uint16_t>(height) >> 3), bubble.y * 2);
				// The active phase casts the water base to Integer; the dying phase leaves it a Word.
				const int y = pulling? static_cast<int16_t>(static_cast<int16_t>(bridges[0].y) - height):
					(bridges[0].y - height);

				queueAnim(2, static_cast<uint16_t>(px) >> 2, y, 0, px & 3, 0);

			}

			actor.orgY++;

			if (actor.orgY >= 0x400) {

				actor.machine.state = 0;
				actor.machine.time = 0;
				actor.submarine.period = 8;
				actor.orgY = 0;

			}

			break;

		}

	}

	actor.x = actor.orgX >> 2;
	queueAnim(actor.walkL, actor.x, actor.y, tick >> 3, actor.orgX & 3, drawAttr);
	drawn = true;

}


/// Mines circle their parent until it dies, then fall and leave bubbles.
void Sim::moveSpikeMine (Actor& actor) {

	if (actor.par[3] == 1) {

		actor.minion.fallSpeed += frameParity;

		for (int i = 0; i < actor.minion.fallSpeed; i++) {

			if (cellFree(actor.x, actor.y + 0xA)) actor.y++;
			else break;

		}

		if (random(0xA) < 3) spawnActor(0x12, actor.x + 2, actor.y - 0x14, 0);
		queueAnim(actor.walkL, actor.x, actor.y, 0, actor.orgX & 3, 0);
		drawn = true;
		return;

	}

	if (actor.minion.parent >= BOSS_SLOT_END) {

		drawn = true;
		return;

	}

	const Actor& parent = actors[actor.minion.parent];

	if ((parent.hitPoints <= 0) && (actor.hitPoints > 0)) {

		actor.hitPoints = 0;
		actor.modifier = MOD_NOTHING;
		actor.minion.fallSpeed = 0;
		actor.par[3] = 1;

	}

	actor.facing = parent.facing;
	const int angle = static_cast<int16_t>(actor.minion.phase * 4 + (difficulty + 2) * (tick * actor.facing));
	const int16_t px = parent.orgX + 0xE + sinMul(parent.par[2], angle);

	actor.y = parent.y + 0xE + cosMul(parent.par[2], angle);
	actor.x = static_cast<uint16_t>(px) >> 2;
	queueAnim(actor.walkL, actor.x, actor.y, 0, px & 3, 0);
	actor.orgX = px;
	drawn = true;

}


/// Shared final bookkeeping. ClearActors leaves the actor's fields available for the score and final camera.
void Sim::endBoss (Actor& actor, int camX, int camY) {

	clearActors();
	bossDeathTimer = -10;
	enemiesKilled++;
	score += actor.score;
	playSoundAt(actor.sample, actor.x);
	startLevelEnd(camX, camY);
	actorUsed[slot(actor)] = false;
	spawnState(actor) = 2;

}


/// The machine's crew runs off to the left. The caller must break out of the actor loop after this scene.
void Sim::updateDeadDevan (Actor& actor) {

	if (map[cell(19, 6)] == 0x9C) {

		setTile(0x14, 5, 0x6E);
		setTile(0x15, 5, 0x36);
		setTile(0x13, 6, 0xAA);
		setTile(0x14, 6, 0xAB);
		setTile(0x15, 6, 0xAC);
		setTile(0x11, 7, 0xA1);
		playerCol = 0x88;
		playerX = playerCol * 4;
		playerY = 0x100;

	}

	if (bossDeathTimer > 0x50) {

		queueSprite(0xF0, level.anims[4].offsetX[0] + 0x98, level.anims[4].offsetY[0] + 0x8C, 0, 0);
		actor.x = 0x98;

	} else {

		actor.x--;
		if (actor.x >= -10) queueAnim(6, actor.x, 0x8C, tick >> 2, 0, 0);

	}

	if (actor.x <= 0x7C) {

		if (actor.x > -20) queueAnim(5, actor.x + 0xC, 0x83, tick >> 2, 0, 0);

	} else queueAnim(1, 0x88, 0x83, 0, 0, 0);

	if (bossDeathTimer > 0x5A) {

		int x = random(0x10) + 0x98;
		int y = random(0x20) + 0xC0;

		spawnSpark(x, y, 8, 0);
		x = random(0x10) + 0x98;
		y = random(0x20) + 0xC0;
		spawnSpark(x, y, SPARK_ANIM, 0);

	}

	if ((tick & 3) == 0) {

		bossDeathTimer--;
		if (bossDeathTimer == 0) endBoss(actor, static_cast<int16_t>(scrollX), scrollY);

	}

}


/// Generic boss explosions, sinking and final flying body. The caller skips the remainder of this actor's update.
void Sim::updateDeadBoss (Actor& actor) {

	const int anim = ((actor.facing < 0)? actor.walkL: actor.walkR) % ANIMS;
	const AnimDef& def = level.anims[anim];

	actor.animFrame = def.count? actor.animFrame % def.count: 0;
	const int spriteNo = def.frames[std::min<int>(actor.animFrame, AnimDef::FRAMES - 1)];
	const SpriteFrame& sprite = level.sprites[spriteNo];
	const int foot = def.footOffset;

	idleTimer = 0;

	if (frameParity != 0) {

		bossDeathTimer--;

		if (bossDeathTimer == 0) {

			actor.animTimer = (actor.facing < 0)? actor.walkL: actor.walkR;
			effects[0].anim = effects[1].anim = 0;
			spawnEffect(Effect::HOLD, actor.x, actor.y, 0, -10, actor.animTimer);
			endBoss(actor, static_cast<int16_t>(actor.x * 4 - 0x94), static_cast<int16_t>(actor.y - 0x64));

		}

	}

	if (cellFree((sprite.cols >> 1) + actor.x, actor.y + foot)) actor.y += frameParity;

	if ((cameraMode == CAMERA_FOLLOW) && ((tick >> 2) & 1)) {

		queueAnim((actor.facing < 0)? actor.walkL: actor.walkR, actor.x, actor.y, actor.animFrame, 0, 0);

		if (spriteNo != 0) {

			shakeX = random(8) - 4;
			shakeY = random(8) - 4;
			const int roll = random(3);
			const int x = actor.x + ((roll == 2)? 0: -3) + random(sprite.cols);
			const int y = actor.y + ((roll == 2)? 0: -8) + random(sprite.rows);

			switch (roll) {

				case 0:

					spawnSpark(x, y, deathSparkAnim, DrawItem::IN_FRONT);
					break;

				case 1: {

					const int dx = 2 - random(5);
					const int dy = 3 - random(10);

					spawnEffect(Effect::ONCE, x, y, dx, dy, level.sparkAnim);
					break;

				}

				case 2:

					spawnSpark(x, y, 0x7A, DrawItem::IN_FRONT);
					break;

			}

		}

	}

}

} // namespace jj1
