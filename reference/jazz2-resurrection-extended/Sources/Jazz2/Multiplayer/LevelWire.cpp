#include "LevelWire.h"

#if defined(WITH_MULTIPLAYER)

#include "../ContentFileTypes.h"
#include "../LevelFlags.h"

#include <IO/Compression/DeflateStream.h>

#include <cstring>
#include <vector>

using namespace Death::IO;
using namespace Death::IO::Compression;

namespace Jazz2::Multiplayer::LevelWire
{
	static constexpr std::uint64_t Signature = 0x2095A59FF0BFBBEF;
	static constexpr std::uint16_t WireVersion = 1;
	// An inflated level body larger than this is refused (the largest JJ2 levels are a few MB)
	static constexpr std::size_t MaxBodySize = 128 * 1024 * 1024;

	// The parts of a level file: flags, the inflated body, and whatever follows the compressed body
	struct LevelParts {
		std::uint16_t Flags;
		std::vector<std::uint8_t> Body;
		std::vector<std::uint8_t> Trailer;
	};

	static bool ReadParts(Stream& s, bool hasVersion, LevelParts& parts)
	{
		if (s.ReadValueAsLE<std::uint64_t>() != Signature || s.ReadValue<std::uint8_t>() != ContentFileType::Level) {
			return false;
		}
		if (hasVersion && s.ReadValueAsLE<std::uint16_t>() != WireVersion) {
			return false;
		}
		parts.Flags = s.ReadValueAsLE<std::uint16_t>();
		std::int32_t compressedSize = s.ReadValueAsLE<std::int32_t>();
		std::int64_t bodyStart = s.GetPosition();
		if (compressedSize <= 0 || compressedSize > s.GetSize() - bodyStart) {
			return false;
		}

		{
			DeflateStream uc(s, compressedSize);
			std::uint8_t buffer[16384];
			while (true) {
				std::int64_t n = uc.Read(buffer, sizeof(buffer));
				if (n <= 0) {
					break;
				}
				if (parts.Body.size() + std::size_t(n) > MaxBodySize) {
					return false;
				}
				parts.Body.insert(parts.Body.end(), buffer, buffer + n);
			}
		}

		if (s.Seek(bodyStart + compressedSize, SeekOrigin::Begin) < 0) {
			return false;
		}
		std::int64_t trailerSize = s.GetSize() - s.GetPosition();
		parts.Trailer.resize(std::size_t(trailerSize));
		return (trailerSize == 0 || s.Read(parts.Trailer.data(), trailerSize) == trailerSize) && !parts.Body.empty();
	}

	static void WriteParts(MemoryStream& target, bool withVersion, const LevelParts& parts)
	{
		MemoryStream compressed(parts.Body.size() / 4 + 1024);
		{
			DeflateWriter co(compressed);
			co.Write(parts.Body.data(), std::int64_t(parts.Body.size()));
		}

		target.WriteValueAsLE<std::uint64_t>(Signature);
		target.WriteValue<std::uint8_t>(std::uint8_t(ContentFileType::Level));
		if (withVersion) {
			target.WriteValueAsLE<std::uint16_t>(WireVersion);
		}
		target.WriteValueAsLE<std::uint16_t>(parts.Flags);
		target.WriteValueAsLE<std::int32_t>(std::int32_t(compressed.GetSize()));
		target.Write(compressed.GetBuffer(), compressed.GetSize());
		if (!parts.Trailer.empty()) {
			target.Write(parts.Trailer.data(), std::int64_t(parts.Trailer.size()));
		}
	}

	// Bounds-checked walk over an inflated body
	class Cursor
	{
	public:
		Cursor(const std::vector<std::uint8_t>& data) : _data(data), _pos(0), _failed(false) {}

		bool Failed() const { return _failed; }
		std::size_t Position() const { return _pos; }

		void Skip(std::size_t n) {
			if (_failed || n > _data.size() - _pos) {
				_failed = true;
			} else {
				_pos += n;
			}
		}
		std::uint8_t U8() {
			if (_failed || _pos >= _data.size()) {
				_failed = true;
				return 0;
			}
			return _data[_pos++];
		}
		std::uint16_t U16() {
			std::uint16_t lo = U8();
			return std::uint16_t(lo | (U8() << 8));
		}
		std::int32_t I32() {
			std::uint32_t v = U16();
			return std::int32_t(v | (std::uint32_t(U16()) << 16));
		}
		std::uint32_t VarU32() {
			std::uint32_t v = 0;
			for (std::int32_t shift = 0; shift < 35; shift += 7) {
				std::uint8_t b = U8();
				v |= std::uint32_t(b & 0x7F) << shift;
				if ((b & 0x80) == 0) {
					return v;
				}
			}
			_failed = true;
			return 0;
		}
		void SkipString8() {
			Skip(U8());
		}

	private:
		const std::vector<std::uint8_t>& _data;
		std::size_t _pos;
		bool _failed;
	};

	// Replaces the layer renderers this tree doesn't have (X-ray 3, blur behind 4) with the default one, and
	// refuses embedded tile sets. `body` is a version 1 body with the author string already removed.
	static bool AdaptWireBody(std::vector<std::uint8_t>& body, std::uint16_t flags)
	{
		Cursor c(body);
		for (std::int32_t i = 0; i < 6; i++) {		// display name, next, secret, bonus level, tile set, music
			c.SkipString8();
		}
		c.Skip(4 + 1 + 1 + 2 + 2);					// ambient colour, weather, intensity, water level, caption tile

		if ((LevelFlags(flags) & LevelFlags::UseLevelPalette) == LevelFlags::UseLevelPalette) {
			c.Skip(256 * 4);
		}
		std::uint8_t paletteCount = c.U8();
		for (std::uint32_t i = 0; i < paletteCount; i++) {
			c.SkipString8();
			c.Skip(256 * 4);
		}

		std::uint8_t tileSetCount = c.U8();
		for (std::uint32_t i = 0; i < tileSetCount; i++) {
			std::uint8_t tileSetFlags = c.U8();
			c.SkipString8();
			c.Skip(2 + 2);
			if ((tileSetFlags & 0x01) != 0) {		// Remapped
				c.Skip((tileSetFlags & 0x02) != 0 ? 1 : 256);
			}
			if ((tileSetFlags & 0x04) != 0) {		// Embedded
				return false;
			}
		}

		for (std::int32_t i = 0; i < 2; i++) {		// diffuse, then mask overrides
			std::uint32_t count = c.VarU32();
			if (count > body.size() / 1026) {
				return false;
			}
			c.Skip(std::size_t(count) * (2 + 32 * 32));
		}

		std::uint8_t textCount = c.U8();
		for (std::uint32_t i = 0; i < textCount; i++) {
			c.Skip(c.U16());
		}

		c.Skip(2);									// first animated tile
		std::uint16_t animCount = c.U16();
		for (std::uint32_t i = 0; i < animCount; i++) {
			std::uint8_t frameCount = c.U8();
			c.Skip(2 + 2 + 2 + 1 + 2 + std::size_t(frameCount) * 3);
		}

		std::uint8_t layerCount = c.U8();
		for (std::uint32_t i = 0; i < layerCount && !c.Failed(); i++) {
			std::uint8_t kind = c.U8();
			c.Skip(2);
			std::int32_t width = c.I32();
			std::int32_t height = c.I32();
			if (width < 0 || height < 0 || std::int64_t(width) * height > std::int64_t(body.size())) {
				return false;
			}
			if (kind != 2) {						// not the sprite layer
				c.Skip(1 + 6 * 4 + 2);
				std::size_t rendererPos = c.Position();
				std::uint8_t renderer = c.U8();
				c.Skip(4);
				if (!c.Failed() && (renderer == 3 || renderer == 4)) {
					body[rendererPos] = 0;			// LayerRendererType::Default
					std::memset(&body[rendererPos + 1], 255, 4);
				}
			}
			c.Skip(std::size_t(width) * std::size_t(height) * 3);
		}
		return !c.Failed();
	}

	bool ToWire(Stream& source, MemoryStream& target)
	{
		LevelParts parts;
		if (!ReadParts(source, false, parts)) {
			return false;
		}
		// An empty author after the display name
		std::size_t afterName = std::size_t(1) + parts.Body[0];
		if (afterName > parts.Body.size()) {
			return false;
		}
		parts.Body.insert(parts.Body.begin() + afterName, std::uint8_t(0));
		WriteParts(target, true, parts);
		return true;
	}

	bool FromWire(Stream& source, MemoryStream& target)
	{
		LevelParts parts;
		if (!ReadParts(source, true, parts)) {
			return false;
		}
		std::size_t authorPos = std::size_t(1) + parts.Body[0];
		if (authorPos >= parts.Body.size() || authorPos + 1 + parts.Body[authorPos] > parts.Body.size()) {
			return false;
		}
		parts.Body.erase(parts.Body.begin() + authorPos, parts.Body.begin() + authorPos + 1 + parts.Body[authorPos]);
		if (!AdaptWireBody(parts.Body, parts.Flags)) {
			return false;
		}
		WriteParts(target, false, parts);
		return true;
	}
}

#endif
