#pragma once

/**
	Extended: script side of MLLE's level setup, used in place of "MLLE-Include-*.asc" (the rest of what that
	include does is converted with the level). The weapon variants ("...w.asc") get the comments replaced, see
	LevelScriptLoader::OnProcessInclude(). Kept identical to "mlle_setup.as" in the Rust port.
*/
namespace Jazz2::Scripting
{
	static constexpr char MlleSetupScript[] = R"as(/*HEAD*/
namespace MLLE {
	/*HOOK*/
	bool Setup(/*ARGS*/) {
		jjSTREAM@ data = _WeaponData();
		int16 hookPrefix;
		if (!data.pop(hookPrefix))
			return true;
		for (uint i = 1; i <= 9; ++i) {
			jjWEAPON@ weapon = jjWeapons[i];
			bool custom; int maximum; uint8 value;
			data.pop(custom);
			data.pop(maximum); weapon.maximum = maximum;
			data.pop(value); weapon.comesFromBirds = value != 0; weapon.comesFromBirdsPowerup = value == 2;
			data.pop(value); weapon.comesFromGunCrates = value != 0;
			data.pop(value); weapon.gemsLost = value;
			data.pop(value); weapon.gemsLostPowerup = value;
			data.pop(value); weapon.infinite = (value & 1) != 0; weapon.replenishes = (value & 2) != 0;
			uint8 crateEvent = 0;
			if (i >= 7) {
				data.pop(crateEvent);
				if (crateEvent > 32)
					_AmmoCrate(i, crateEvent);
			}
			if (custom) {
				uint length = 0, shift = 0;
				do {
					data.pop(value);
					length |= uint(value & 0x7F) << shift;
					shift += 7;
				} while ((value & 0x80) != 0 && shift < 32);
				data.discard(length);
				jjSTREAM param;
				data.pop(param);
				/*APPLY*/
			} else if (i == 8) {
				data.pop(value);
				weapon.spread = value == 0 ? SPREAD::GUN8 : value == 1 ? SPREAD::PEPPERSPRAY : SPREAD::NORMAL;
				if (value == 2)
					weapon.gradualAim = false;
			}
		}
		return true;
	}
	void _CrateBehavior(jjOBJ@ obj) {
		if (obj.state == STATE::DEACTIVATE)
			obj.eventID = obj.counterEnd;
		obj.behave(BEHAVIOR::AMMO15);
	}
	void _AmmoCrate(uint weapon, uint8 crateEvent) {
		jjOBJ@ crate = jjObjectPresets[crateEvent];
		crate.behavior = _CrateBehavior;
		crate.counterEnd = crateEvent;
		crate.playerHandling = HANDLING::SPECIAL;
		crate.scriptedCollisions = false;
		crate.direction = 1;
		crate.energy = 1;
		crate.curAnim = weapon == 7 ? jjAnimSets[ANIM::PICKUPS] + 59 : jjAnimSets[ANIM::PLUS_COMMON] + weapon - 8;
		crate.frameID = 0;
		crate.determineCurFrame();
		crate.killAnim = jjAnimSets[ANIM::AMMO] + 71;
		crate.eventID = OBJECT::ICEAMMO15;
		crate.var[2] = 31 + weapon;
		crate.var[3] = weapon - 1;
		crate.points = 300;
	}
}
)as";
	static constexpr char MlleSetupHead[] = "shared interface MLLEWeaponApply { bool Apply(uint, se::WeaponHook@ = null, jjSTREAM@ = null, uint8 = 0); }";
	static constexpr char MlleSetupHook[] = "se::WeaponHook@ WeaponHook;";
	static constexpr char MlleSetupArgs[] = "array<MLLEWeaponApply@> weapons";
	static constexpr char MlleSetupApply[] = R"as(if (WeaponHook is null)
					@WeaponHook = hookPrefix < 0 ? se::DefaultWeaponHook() : se::DefaultWeaponHook(hookPrefix);
				if (i <= weapons.length && weapons[i - 1] !is null)
					weapons[i - 1].Apply(i, WeaponHook, param, crateEvent);)as";
}
