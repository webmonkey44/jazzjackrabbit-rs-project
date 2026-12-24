#pragma once

#include "../../Main.h"

#include <cstring>
#include <memory>
#include <vector>

#include <Containers/ArrayView.h>
#include <Containers/String.h>

using namespace Death::Containers;

namespace Jazz2::Compatibility
{
	/**
		@brief What the conversion of a JJ2 level leaves out but scripts can ask for (Extended)

		The converted file carries it in a section of its own after the compressed data (`JJ2X`), older versions stop
		reading before it. All numbers are little-endian:

		`u8` version (1), `u8` flags (1: TSF or later), `u8` starting light, tile set and level name (`u8` length, bytes),
		`u16` width, `u16` height, `u32` for each event, `u8` layer count, the layers (`u32` flags, `u8` used, `i32` width,
		`i32` real width, `i32` height, `f32` speed X and Y, automatic speed X and Y, offset X and Y, `u8` sprite mode,
		`u8` sprite parameter), `u16` tile count, `u8` for each tile's type

		Version 2 adds: `u8` count of all layers, those MLLE adds included, and for each: `u8` the converted level has it,
		`u8` place in the drawing order, `i32` rotation angle, `i32` rotation radius multiplier, name (`u8` length, bytes),
		and if it is not one of the first eight all that is listed for a layer above
	*/
	struct JJ2OriginalData
	{
		static constexpr std::uint32_t Signature = 0x58324A4A;	/* JJ2X */

		struct Layer {
			std::uint32_t Flags = 0;
			bool Used = false;
			std::int32_t Width = 0, RealWidth = 0, Height = 0;
			float SpeedX = 0.0f, SpeedY = 0.0f, AutoSpeedX = 0.0f, AutoSpeedY = 0.0f, OffsetX = 0.0f, OffsetY = 0.0f;
			std::uint8_t SpriteMode = 0, SpriteParam = 0;
			// Index into the layers of the converted level, or -1
			std::int32_t Index = -1;
			std::int32_t Order = 0;
			std::int32_t RotationAngle = 0, RotationRadius = 0;
			String Name;
		};

		bool IsTsf = false;
		std::uint8_t LightingStart = 0;
		String Tileset, LevelName;
		std::int32_t Width = 0, Height = 0;
		std::vector<std::uint32_t> Events;
		std::vector<Layer> Layers;
		std::vector<std::uint8_t> TileTypes;

		static std::unique_ptr<JJ2OriginalData> Parse(ArrayView<const std::uint8_t> data)
		{
			std::size_t at = 0;
			bool valid = true;
			auto read = [&](auto& value) {
				std::uint8_t bytes[sizeof(value)] = {};
				if (at + sizeof(value) <= data.size()) {
					std::memcpy(bytes, data.data() + at, sizeof(value));
					at += sizeof(value);
				} else {
					valid = false;
				}
				// The data is little-endian: put the bytes together by value, so it reads the same on any host
				// (floats too, through their bit pattern)
				std::uint64_t bits = 0;
				for (std::size_t i = sizeof(value); i > 0; i--) {
					bits = (bits << 8) | bytes[i - 1];
				}
				if constexpr (sizeof(value) == 1) {
					std::uint8_t v = (std::uint8_t)bits; std::memcpy(&value, &v, 1);
				} else if constexpr (sizeof(value) == 2) {
					std::uint16_t v = (std::uint16_t)bits; std::memcpy(&value, &v, 2);
				} else if constexpr (sizeof(value) == 4) {
					std::uint32_t v = (std::uint32_t)bits; std::memcpy(&value, &v, 4);
				} else {
					static_assert(sizeof(value) == 8, "unsupported size");
					std::memcpy(&value, &bits, 8);
				}
			};
			auto readString = [&]() {
				std::uint8_t length;
				read(length);
				if (at + length > data.size()) {
					valid = false;
					return String{};
				}
				String result{(const char*)data.data() + at, length};
				at += length;
				return result;
			};

			auto result = std::make_unique<JJ2OriginalData>();
			std::uint8_t version, flags, layerCount;
			std::uint16_t width, height, tileCount;
			read(version); read(flags); read(result->LightingStart);
			if (!valid || version < 1 || version > 2) {
				return nullptr;
			}
			result->IsTsf = (flags & 1) != 0;
			result->Tileset = readString();
			result->LevelName = readString();
			read(width); read(height);
			std::size_t count = (std::size_t)width * height;
			if (!valid || count * 4 > data.size() - at) {
				return nullptr;
			}
			result->Width = width;
			result->Height = height;
			result->Events.resize(count);
			for (auto& event : result->Events) {
				read(event);
			}
			read(layerCount);
			auto readLayer = [&](Layer& layer) {
				std::uint8_t used;
				read(layer.Flags); read(used); read(layer.Width); read(layer.RealWidth); read(layer.Height);
				read(layer.SpeedX); read(layer.SpeedY); read(layer.AutoSpeedX); read(layer.AutoSpeedY); read(layer.OffsetX); read(layer.OffsetY);
				read(layer.SpriteMode); read(layer.SpriteParam);
				layer.Used = (used != 0);
			};
			static constexpr std::int32_t Angles[] = { -512, -256, 0, 0, 0, 256, 512, 768 };
			static constexpr std::int32_t Radii[] = { 4, 3, 0, 0, 2, 2, 1, 1 };
			std::int32_t nextIndex = 0;
			for (std::int32_t i = 0; i < layerCount && valid; i++) {
				auto& layer = result->Layers.emplace_back();
				readLayer(layer);
				layer.Order = i;
				layer.RotationAngle = (i < 8 ? Angles[i] : 0);
				layer.RotationRadius = (i < 8 ? Radii[i] : 0);
				if (layer.Used && layer.Width != 0 && layer.Height != 0) {
					layer.Index = nextIndex++;
				}
			}
			read(tileCount);
			result->TileTypes.resize(tileCount);
			for (auto& type : result->TileTypes) {
				read(type);
			}
			if (version >= 2) {
				std::uint8_t totalCount;
				read(totalCount);
				nextIndex = 0;
				for (std::int32_t i = 0; i < totalCount && valid; i++) {
					if (i >= (std::int32_t)result->Layers.size()) {
						result->Layers.emplace_back();
					}
					auto& layer = result->Layers[i];
					std::uint8_t converted, order;
					read(converted); read(order); read(layer.RotationAngle); read(layer.RotationRadius);
					layer.Order = order;
					layer.Name = readString();
					if (i >= layerCount) {
						readLayer(layer);
					}
					layer.Index = (converted != 0 ? nextIndex++ : -1);
				}
			}
			return (valid ? std::move(result) : nullptr);
		}
	};
}
