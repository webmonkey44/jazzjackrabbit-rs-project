
/**
 *
 * @file jj1simdemo.cpp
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
 * Moves the enemies which a wide view shows outside of the original's active window during a demo.
 *
 * Recorded input only works if every enemy starts exactly when it did in the original, so a demo must not activate
 * them earlier, as a normal game does. But a demo always takes the same course. It is played once in advance, to learn
 * when each enemy starts, and the way to that moment is filled with a movement that ends in the right place. This is
 * for the eye only and does not touch the simulation.
 *
 */


#include "jj1sim.h"

#include <algorithm>
#include <cstdlib>
#include <cstring>


namespace jj1 {

namespace {

constexpr int MAX_PERIOD = 4096; ///< Passes in which a patrol has to repeat

/// What the movement of an enemy depends on, after a pass
struct Context {

	int16_t  playerX, playerY, playerCol, waterLevel, scrollY;
	uint16_t scrollX, tick;
	uint8_t  frameParity;
	bool     facingRight;

};

/// Time without a live actor
struct Gap {

	int   start = -1; ///< First pass to be shown, -1 = there is an actor or nothing to show
	bool  fresh = true; ///< Begins at the origin
	Actor actor{}; ///< State before the first pass
	int   slot = NO_ACTOR; ///< Of the live actor

};

bool followsHero (const EventDef& event) {

	return (event.kind == KIND_LEDGE_CHASER) || (event.kind == KIND_SHY_WALKER) || (event.kind == KIND_HERO_WALKER) ||
		(event.kind == KIND_SHY_FLYER) || (event.kind == KIND_VERT_CHASER);

}

bool isMover (const EventDef& event) {

	switch (event.kind) {

		case KIND_STILL: return event.modifier == MOD_ENEMY; // Turns to the player

		case KIND_LEDGE_WALKER:
		case KIND_WALKER:
		case KIND_PATH_FLYER:
		case KIND_SIDE_MOVER:
		case KIND_UP_DOWN_MOVER:
		case KIND_PACER: return event.modifier != MOD_BOSS;

		default: return followsHero(event) && (event.modifier != MOD_BOSS);

	}

}

bool sameState (const Actor& a, const Actor& b, bool timer) {

	return (a.x == b.x) && (a.y == b.y) && (a.facing == b.facing) && !memcmp(a.par, b.par, sizeof(a.par)) &&
		(!timer || (a.moveTimer == b.moveTimer));

}

} // namespace


/**
 * Prepare the enemies outside of the active window. To be called after startLevel().
 *
 * @param width Width of the view
 * @param height Height of the view
 */
void Sim::planDemo (int width, int height) {

	demoTracks.clear();

	if (!macro || ((width <= VIEW_COLS * 4) && (height <= VIEW_ROWS + 1))) return;

	const auto scout = std::make_unique<Sim>(*this);
	const auto ghost = std::make_unique<Sim>(*this);
	scout->setOutput(nullptr);
	ghost->setOutput(nullptr);

	std::vector<Context> contexts;
	auto remember = [&] () {

		contexts.push_back({scout->playerX, scout->playerY, scout->playerCol, scout->waterLevel, scout->scrollY,
			scout->scrollX, scout->tick, scout->frameParity, scout->facingRight});

	};

	/// One pass of an actor on its own
	auto step = [&] (Actor& actor, int pass) {

		const Context& context = contexts[std::max(0, std::min<int>(pass, contexts.size()) - 1)];

		ghost->playerX = context.playerX;
		ghost->playerY = context.playerY;
		ghost->playerCol = context.playerCol;
		ghost->waterLevel = context.waterLevel;
		ghost->tick = context.tick;
		ghost->frameParity = context.frameParity;
		ghost->facingRight = context.facingRight;
		ghost->drawQueue.clear();
		ghost->actors[0] = actor;
		ghost->actors[0].moveTimer++;
		ghost->animateActor(ghost->actors[0]);
		actor = ghost->actors[0];

	};

	struct Need { int tile, first, last; bool fresh; Actor actor, target; bool hasTarget; };
	std::vector<Need> needs;
	std::vector<std::pair<int, Gap>> gaps;
	std::vector<std::pair<size_t, int>> targets; // Needs to be completed in the next pass, and the slots of the actors

	auto freshActor = [&] (int col, int row) {

		Actor actor{};
		static_cast<EventDef&>(actor) = events[eventAt(col, row)];
		actor.startX = col;
		actor.startY = row;
		actor.orgX = actor.x = col * 8;
		actor.orgY = row * 32;
		actor.y = actor.orgY + 32 - level.anims[actor.walkL % ANIMS].footOffset;
		actor.animFrame = ((col * 13) + (row * 7)) % 31;

		return actor;

	};

	auto findSlot = [&] (int tile) {

		for (int i = 0; i < DOS_ACTORS; i++)
			if (scout->actorUsed[i] && (cell(scout->actors[i].startX, scout->actors[i].startY) == tile) &&
				(scout->actors[i].eventNo == events[eventAt(tile / MAP_ROWS, tile % MAP_ROWS)].eventNo)) return i;

		return NO_ACTOR;

	};

	for (int col = 0; col < MAP_COLS; col++) for (int row = 0; row < MAP_ROWS; row++) {

		const int id = eventAt(col, row);
		if ((id == 0) || (id >= EVENT_ONE_WAY) || !isMover(events[id])) continue;
		if (!spawned[cell(col, row)] && !dormantEvent(col, row)) continue; // Not at this difficulty

		Gap gap;
		gap.actor = freshActor(col, row);
		if (spawned[cell(col, row)]) gap.slot = findSlot(cell(col, row));
		else gap.start = 0;
		gaps.push_back({cell(col, row), gap});

	}

	remember();

	// Play the demo

	while (!scout->isOver() && (contexts.size() < 0xFFFF)) {

		scout->pass(Controls());
		remember();

		const int pass = contexts.size() - 1;

		for (const auto& target: targets) {

			needs[target.first].target = scout->actors[target.second];
			needs[target.first].hasTarget = scout->actorUsed[target.second];

		}

		targets.clear();

		for (auto& entry: gaps) {

			const int tile = entry.first, col = tile / MAP_ROWS, row = tile % MAP_ROWS;
			Gap& gap = entry.second;

			if (gap.start >= 0) {

				if (!scout->spawned[tile]) {

					if (!scout->eventAt(col, row)) gap.start = -1;

					continue;

				}

				// Started at the end of this pass, will be drawn from the next one on

				gap.slot = findSlot(tile);

				if (gap.start <= pass) {

					if (gap.slot != NO_ACTOR) targets.push_back({needs.size(), gap.slot});
					needs.push_back({tile, gap.start, pass, gap.fresh, gap.actor, Actor{}, false});

				}

				gap.start = -1;

			} else if (gap.slot != NO_ACTOR) {

				const Actor& actor = scout->actors[gap.slot];
				const bool there = (cell(actor.startX, actor.startY) == tile);

				if (scout->spawned[tile] == 1) {

					if (there) gap.actor = actor;

				} else {

					// Far away from the original's view, or gone for good

					if (there) gap.actor = actor;
					if (!scout->spawned[tile] && scout->eventAt(col, row) && (gap.actor.hitPoints >= 0)) {

						gap.start = pass + 1;
						gap.fresh = false;

					}

					gap.slot = NO_ACTOR;

				}

			}

		}

	}

	const int end = contexts.size() - 1;

	for (const auto& entry: gaps) {

		const Gap& gap = entry.second;
		if ((gap.start >= 0) && (gap.start <= end)) needs.push_back({entry.first, gap.start, end, gap.fresh, gap.actor, Actor{}, false});

	}

	// Fill the gaps

	for (Need& need: needs) {

		const int col = need.tile / MAP_ROWS, row = need.tile % MAP_ROWS;
		const bool chaser = followsHero(need.actor);
		Actor actor = need.actor;

		// Skip what is never near the view. Those who follow the player begin when they come near.

		int near = need.first;

		for (; near <= need.last; near++) {

			const int left = viewLeftAt(contexts[near].scrollX, width), top = viewTopAt(contexts[near].scrollY, height);

			if ((col >= (left / 32) - previewPadX) && (col < ((left + width + 31) / 32) + previewPadX) &&
				(row >= (top / 32) - previewPadY) && (row < ((top + height + 31) / 32) + previewPadY)) break;

		}

		if (near > need.last) continue;

		if (chaser && need.fresh) need.first = near;

		if (need.fresh && !chaser) {

			// Begin at the point of the patrol from which it arrives in time

			int warmUp = 1 + (((col * 13) + (row * 7)) % 64);

			if (need.hasTarget) {

				Actor begin = actor;
				step(begin, 1);

				for (bool timer: {true, false}) {

					Actor other = begin;
					bool left = false, found = false;

					for (int period = 1; (period <= MAX_PERIOD) && !found; period++) {

						step(other, period + 1);
						left |= (other.x != begin.x) || (other.y != begin.y);

						if (left && sameState(other, begin, timer)) {

							warmUp = period - (need.last % period);
							found = true;

						}

					}

					if (found) break;

				}

			}

			for (int i = 0; i < warmUp; i++) step(actor, i + 1);

		}

		DemoTrack track;
		track.tile = need.tile;
		track.first = need.first;

		const int length = need.last - need.first + 1;
		std::vector<Actor> path;

		if (chaser && need.hasTarget) {

			// Approach, and draw back in time

			const int half = (length / 2) + 1;

			for (int i = 0; i < half; i++) {

				step(actor, need.first + i);
				path.push_back(actor);

			}

			for (int i = half; i < length + 1; i++) {

				Actor back = path[length - i];
				back.animTimer = path.back().animTimer + 1;
				back.animFrame = path.back().animFrame;

				if (back.animTimer > back.animSpeed) {

					back.animTimer = 0;
					back.animFrame++;

				}

				path.push_back(back);

			}

		} else for (int i = 0; i < length + 1; i++) {

			step(actor, need.first + i);
			path.push_back(actor);

		}

		// Spread what is left of the distance to the live actor

		const int errorX = need.hasTarget? (need.target.x - path[length].x) * 4: 0;
		const int errorY = need.hasTarget? need.target.y - path[length].y: 0;

		for (int i = 0; i < length; i++) {

			const Actor& pose = path[i];
			const int x = (pose.x * 4) + (errorX * (i + 1) / (length + 1));

			track.poses.push_back({static_cast<int16_t>(x >> 2),
				static_cast<int16_t>(pose.y + (errorY * (i + 1) / (length + 1))), static_cast<uint8_t>(x & 3),
				(pose.facing < 0)? pose.walkL: pose.walkR, pose.animFrame, pose.inFront});

		}

		demoTracks.push_back(std::move(track));

	}

}


/**
 * Find the enemy that fills in for an event at this time.
 *
 * @return Position and picture, NULL if there is none
 */
const Sim::DemoPose* Sim::demoPose (const DemoTrack& track) const {

	const int index = static_cast<int>(previewClock) - track.first;

	return ((index >= 0) && (index < static_cast<int>(track.poses.size())))? &track.poses[index]: nullptr;

}


} // namespace jj1
