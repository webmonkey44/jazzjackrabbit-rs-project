#pragma once

#if defined(WITH_ANGELSCRIPT) || defined(DOXYGEN_GENERATING_OUTPUT)

#include "JJ2PlusDefinitions.h"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <memory>

namespace Jazz2::Scripting
{
	/**
		@brief The particles of `jjParticles` (Extended)

		JJ2's pool of small effects, moved by the rules measured in JJ2+. They are only looks, so their chances come from
		a generator of their own and never from the game's. They aren't drawn yet.
	*/
	class ScriptParticles
	{
	public:
		static constexpr std::int32_t Count = 1024;

		enum : std::uint8_t { None, Pixel, Fire, Smoke, IceTrail, Spark, Text, Snow, Rain, Flower, Leaf, Star, Tile = 64, TileCollapse = 65 };

		ScriptParticles()
			: _all(std::make_unique<Legacy::jjPARTICLE[]>(Count)), _seed(0x2545f491) {}

		Legacy::jjPARTICLE* Get(std::int32_t index) {
			return (index >= 0 && index < Count ? &_all[index] : nullptr);
		}

		/** @brief Takes the first free particle, or returns `nullptr` */
		Legacy::jjPARTICLE* Add(std::uint8_t type, std::uint32_t rainFrame)
		{
			for (std::int32_t i = 0; i < Count; i++) {
				Legacy::jjPARTICLE& p = _all[i];
				if (p.particleType != None) {
					continue;
				}
				p = {};
				p.particleType = type;
				p.active = true;
				std::uint8_t* d = p.GENERIC;
				switch (type) {
					case Fire: d[0] = 3; d[1] = 40; d[2] = 48; d[3] = 1; break;
					case Smoke: d[1] = 71; break;
					case IceTrail: d[1] = 32; d[2] = 40; d[3] = 1; break;
					case Spark: d[1] = 40; d[2] = 46; d[3] = 1; break;
					case Rain: p.ySpeed = 6.0f; d[1] = (std::uint8_t)rainFrame; d[2] = (std::uint8_t)(rainFrame >> 8); break;
					case Flower: p.ySpeed = 0.5f; d[0] = 64; d[1] = 16; d[4] = 5; break;
					case Leaf: p.ySpeed = 1.0f; d[3] = 2; break;
					case Star: d[0] = 16; d[1] = 40; break;
				}
				return &p;
			}
			return nullptr;
		}

		/** @brief Adds the four quarters of a tile */
		void AddTileExplosion(std::uint16_t x, std::uint16_t y, std::uint16_t tile, bool collapse)
		{
			for (std::int32_t q = 0; q < 4; q++) {
				Legacy::jjPARTICLE* p = Add(collapse ? TileCollapse : Tile, 0);
				if (p == nullptr) {
					return;
				}
				float xs = Chance(), ys = Chance();
				p->xPos = x * 32.0f + (q & 1) * 16.0f;
				p->yPos = y * 32.0f + (q >> 1) * 16.0f;
				p->xSpeed = (collapse ? xs * 0.125f : ((q & 1) == 0 ? -xs : xs));
				p->ySpeed = ys;
				p->GENERIC[0] = (std::uint8_t)q;
				p->GENERIC[1] = (std::uint8_t)tile;
				p->GENERIC[2] = (std::uint8_t)(tile >> 8);
			}
		}

		/** @brief Adds a sixteenth of the frame's pixels, or as many flames */
		void AddPixelExplosion(float x, float y, const Legacy::jjANIMFRAME& frame, std::int32_t direction, std::int32_t mode)
		{
			std::int32_t w = frame.width, h = frame.height;
			if (w <= 0 || h <= 0) {
				return;
			}
			const auto& pixels = frame.GetPixels();
			if (pixels.size() < (std::size_t)(w * h)) {
				return;
			}
			auto at = [&](std::int32_t u, std::int32_t v) -> std::uint8_t {
				return (u < w && v < h ? pixels[v * w + u] : 0);
			};
			bool fire = (mode != 0 && mode != 2);
			for (std::int32_t i = 0; i < ((w * h) >> 4); i++) {
				std::int32_t u = (std::int32_t)Next() % w;
				std::int32_t v = (std::int32_t)Next() % h;
				std::uint8_t color = at(u, v);
				if (color == 0) {
					continue;
				}
				Legacy::jjPARTICLE* p = Add(fire ? Fire : Pixel, 0);
				if (p == nullptr) {
					return;
				}
				float a = Chance();
				float b = Chance();
				std::uint32_t size = Next();
				p->xPos = x + (float)(direction < 0 ? -(frame.hotSpotX + u) : frame.hotSpotX + u);
				p->yPos = y + (float)(frame.hotSpotY + v);
				if (fire) {
					p->ySpeed = b * 0.5f;
					p->GENERIC[0] = (std::uint8_t)(size & 3);
					if (mode >= 14) {
						p->GENERIC[1] = (std::uint8_t)mode;
						p->GENERIC[2] = (std::uint8_t)(mode + 8);
					}
					// One flame in eight smokes
					if ((Next() & 7) == 0) {
						Legacy::jjPARTICLE* smoke = Add(Smoke, 0);
						if (smoke == nullptr) {
							return;
						}
						smoke->xPos = p->xPos;
						smoke->yPos = p->yPos;
					}
				} else {
					float k = (mode == 2 ? 2.0f : 1.0f);
					p->xSpeed = (a * 2.0f - 1.0f) * k;
					p->ySpeed = -(1.0f + b * 2.0f) * k;
					p->GENERIC[0] = (std::uint8_t)(size % 3);
					p->GENERIC[1] = color;
					p->GENERIC[2] = at(u + 1, v);
					p->GENERIC[3] = at(u, v + 1);
					p->GENERIC[4] = at(u + 1, v + 1);
				}
			}
		}

		/** @brief Moves everything by one tick; @p masked tells whether a pixel is solid */
		template<class F>
		void Step(F&& masked, float viewX, float viewY, float viewW, float viewH)
		{
			for (std::int32_t i = 0; i < Count; i++) {
				Legacy::jjPARTICLE& p = _all[i];
				if (p.particleType == None) {
					continue;
				}
				p.active = false;
				bool gone = false;
				std::uint8_t* d = p.GENERIC;
				// A color that moves on every now and then, until it reaches the last one
				auto fade = [this, d](std::int32_t at, std::uint32_t mask) {
					if ((Next() & mask) == 0) {
						d[at] = (std::uint8_t)(d[at] + d[at + 2]);
					}
					return (d[at] == d[at + 1]);
				};
				auto move = [&p]() {
					p.xPos += p.xSpeed;
					p.yPos += p.ySpeed;
				};
				switch (p.particleType) {
					case Pixel:
						p.xSpeed = (p.xSpeed > 0.0f ? std::max(p.xSpeed - 1.0f / 256.0f, 0.0f) : std::min(p.xSpeed + 1.0f / 256.0f, 0.0f));
						p.xPos += p.xSpeed;
						if (masked(ToInt(p.xPos), ToInt(p.yPos))) {
							p.xPos -= p.xSpeed;
							p.xSpeed *= -0.875f;
						}
						p.yPos += p.ySpeed;
						p.ySpeed += 1.0f / 16.0f;
						if (masked(ToInt(p.xPos), ToInt(p.yPos))) {
							gone = (std::abs(p.ySpeed) < 0.5f);
							p.ySpeed *= -0.5f;
							p.yPos += p.ySpeed;
						}
						break;
					case Fire:
						p.ySpeed += 1.0f / 64.0f;
						move();
						gone = fade(1, 7);
						break;
					case IceTrail:
						p.ySpeed += 1.0f / 32.0f;
						move();
						gone = fade(1, 7);
						break;
					case Spark:
						p.ySpeed += 1.0f / 64.0f;
						move();
						gone = fade(1, 3);
						break;
					case Smoke:
						p.xPos += p.xSpeed + Chance() * 2.0f - 1.0f;
						p.yPos += p.ySpeed - Chance();
						if ((Next() & 15) == 0) {
							d[1]--;
						}
						gone = (d[1] <= 64);
						break;
					case Text:
						move();
						p.xSpeed *= 1.0625f;
						p.ySpeed *= 1.0625f;
						break;
					case Snow:
					case Leaf:
						// Without their weather they are gone at once
						move();
						gone = (++d[8] >= 2);
						break;
					case Rain:
						move();
						d[0] = (std::uint8_t)((d[0] + 1) & 7);
						break;
					case Flower:
						move();
						d[2] = (std::uint8_t)(d[2] + d[3]);
						gone = (--d[0] == 0);
						break;
					case Star:
						p.ySpeed += 1.0f / 64.0f;
						move();
						d[2] = (std::uint8_t)(d[2] + d[3]);
						if (d[6] > 0 && ++d[5] >= d[6]) {
							d[5] = 0;
							d[1]++;
						}
						if ((Next() & 3) == 0) {
							d[0]--;
						}
						gone = (d[0] == 0);
						break;
					default:
						move();
						p.ySpeed += 1.0f / 16.0f;
						break;
				}
				float l = p.xPos - viewX, t = p.yPos - viewY;
				if (gone || !(l > -64.0f && t > -64.0f && l < viewW + 64.0f && t < viewH + 64.0f)) {
					p = {};
				}
			}
		}

	private:
		std::unique_ptr<Legacy::jjPARTICLE[]> _all;
		std::uint32_t _seed;

		std::uint32_t Next()
		{
			_seed ^= _seed << 13;
			_seed ^= _seed >> 17;
			_seed ^= _seed << 5;
			return _seed >> 8;
		}

		/** @brief Returns 0 to 1 */
		float Chance() {
			return (float)(Next() & 0xffff) / 65536.0f;
		}

		static std::int32_t ToInt(float v) {
			return (v > -1.0e9f && v < 1.0e9f ? (std::int32_t)v : 0);
		}
	};
}

#endif
