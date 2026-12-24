#pragma once

#include "../LightEmitter.h"

#include <cmath>

namespace Jazz2::Scripting
{
	/**
		@brief Adds the light of a `lightType` and `light` of JJ2 (Extended)

		As measured in JJ2+: most lights are discs of a radius four times `light`. Drawn only, so the random ones take
		their numbers from @p seed instead of the game's generator.
	*/
	template<class T>
	void EmitScriptLight(T& lights, std::uint8_t type, std::int8_t light, Vector2f pos, std::uint32_t seed)
	{
		auto add = [&lights](Vector2f pos, float intensity, float radiusNear, float radiusFar) {
			auto& l = lights.emplace_back();
			l.Pos = pos;
			l.Intensity = intensity;
			l.Brightness = 0.0f;
			l.RadiusNear = radiusNear;
			l.RadiusFar = radiusFar;
		};
		auto next = [&seed](std::uint32_t range) {
			seed ^= seed << 13;
			seed ^= seed >> 17;
			seed ^= seed << 5;
			return (float)((seed >> 8) % range);
		};

		float radius = light * 4.0f;
		seed = seed * 0x9E3779B9u | 1;
		switch (type) {
			case 1: // POINT
				add(pos, 0.3f, 3.0f, 22.0f);
				break;
			case 2: // POINT2
				add(pos, 0.8f, 3.0f, 22.0f);
				break;
			case 3: // NORMAL
			case 5: // BRIGHT
			case 10: // PLAYER
				if (radius > 0.0f) {
					add(pos, 1.0f, radius, radius + 12.0f);
				}
				break;
			case 4: // FLICKER
				if (radius > 0.0f) {
					add(pos, 0.1f + next(100) * 0.001f, radius, radius * 2.0f);
				}
				break;
			case 7: // LASER
				for (std::int32_t i = 0; i < 8 && radius > 0.0f; i++) {
					float x = next(201) * 0.01f - 1.0f, y = next(201) * 0.01f - 1.0f;
					add(pos + Vector2f(x * radius * 0.8f, y * radius * 0.8f), 0.6f, 2.0f, 16.0f);
				}
				break;
			case 8: // RING
			case 9: // RING2
				for (std::int32_t i = 0; i < 32 && radius > 0.0f; i++) {
					float angle = i * 6.2831853f / 32.0f;
					add(pos + Vector2f(std::cos(angle) * radius * 0.95f, std::sin(angle) * radius * 0.95f), type == 8 ? 0.35f : 0.8f, radius * (type == 8 ? 0.04f : 0.2f), radius * (type == 8 ? 0.2f : 0.35f));
				}
				break;
		}
	}
}
