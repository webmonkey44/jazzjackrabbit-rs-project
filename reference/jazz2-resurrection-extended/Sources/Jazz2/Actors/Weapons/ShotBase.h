#pragma once

#include "../ActorBase.h"
#include "../../WeaponType.h"

#include "../../../nCine/Base/TimeStamp.h"

namespace Jazz2::Actors
{
	class Player;
}

namespace Jazz2::Actors::Weapons
{
	/**
		@brief Base class of a shot from a player's weapon
		
		Common base for the weapon projectiles fired by the player, providing shared damage, ownership, lifetime,
		movement and ricochet handling.
	*/
	class ShotBase : public ActorBase
	{
		DEATH_RUNTIME_OBJECT(ActorBase);

	public:
		/** @brief Creates a new instance */
		ShotBase();

		bool OnHandleCollision(ActorBase* other) override;

		/** @brief Returns strength (damage) */
		inline std::int32_t GetStrength() {
			return _strength;
		}

		/** @brief Returns owner of the shot */
		Player* GetOwner();
		/** @brief Returns weapon type */
		virtual WeaponType GetWeaponType();
		/** @brief Triggers shot ricochet */
		void TriggerRicochet(ActorBase* other);
		/** @brief Extended: returns `true` if the shot is powered up */
		inline bool IsPoweredUp() const {
			return (_upgrades & 0x1) != 0;
		}

	protected:
#ifndef DOXYGEN_GENERATING_OUTPUT
		// Hide these members from documentation before refactoring
		std::shared_ptr<ActorBase> _owner;
		float _timeLeft;
		std::uint8_t _upgrades;
		std::int32_t _strength;
		ActorBase* _lastRicochet;
#endif

		Task<bool> OnActivatedAsync(const ActorActivationDetails& details) override;
		void OnUpdate(float timeMult) override;
		/** @brief Called on shot ricochet */
		virtual void OnRicochet();

#if defined(WITH_ANGELSCRIPT)
		/** @brief Extended: hits a script object the shot reaches this step instead of the wall that stopped it */
		bool HitScriptObjectBeforeWall(float speedX, float speedY);
#endif
		void TryMovement(float timeMult, Tiles::TileCollisionParams& params);
		/**
		 * @brief Returns how many sub-steps a shot's movement should be split into
		 *
		 * @ref TryMovement() only tests the destination of a move, so no single step may be long enough to
		 * pass through thin geometry. The count therefore comes from the distance the shot actually covers
		 * this frame, bounded against @ref MaxMovementStep exactly as @ref ActorBase::TryStandardMovement()
		 * bounds it, which makes it independent of both the frame rate and the shot's speed.
		 */
		std::int32_t GetMovementSubstepCount(float timeMult) const;

	private:
		// In level frames (GetElapsedFrames()), not the wall clock, so a run with a fixed step repeats
		float _lastRicochetTime;
	};
}