// Extended: zlib streams for PNG files, through the zlib (or miniz) the engine is built with
#include "Images.h"

#include <IO/Compression/DeflateStream.h>

namespace Jazz2::Scripting::Images
{
	bool ZlibInflate(const std::uint8_t* d, std::size_t n, std::size_t limit, std::vector<std::uint8_t>& out)
	{
		// As the Rust port (miniz_oxide's limit): a stream that would inflate to more than the limit is refused
		out.assign(limit + 1, 0);
		z_stream s = {};
		if (inflateInit(&s) != Z_OK) {
			return false;
		}
		s.next_in = const_cast<Bytef*>(d);
		s.avail_in = (uInt)n;
		s.next_out = out.data();
		s.avail_out = (uInt)out.size();
		std::int32_t r;
		do {
			r = inflate(&s, Z_FINISH);
		} while (r == Z_OK && s.avail_out > 0 && s.avail_in > 0);
		std::size_t got = out.size() - s.avail_out;
		inflateEnd(&s);
		if (r != Z_STREAM_END || got > limit) {
			return false;
		}
		out.resize(got);
		return true;
	}

	std::vector<std::uint8_t> ZlibDeflate(const std::uint8_t* d, std::size_t n)
	{
		uLongf size = compressBound((uLong)n);
		std::vector<std::uint8_t> out(size);
		if (compress2(out.data(), &size, d, (uLong)n, 6) != Z_OK) {
			return {};
		}
		out.resize(size);
		return out;
	}
}
