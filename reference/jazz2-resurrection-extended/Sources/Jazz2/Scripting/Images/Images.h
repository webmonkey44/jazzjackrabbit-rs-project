// Extended: picture files for the scripts (jjPIXELMAP, jjANIMATION, jjPAL), without any library: what JJ2+ reads
// and writes (8-bit PNG, GIF) and the other formats of the web but AVIF: animated PNG, WebP (lossless, lossy,
// animated), JPEG and BMP. All integer arithmetic, the same pixels as the Rust port's `script::images`.
#pragma once

#include <cstddef>
#include <cstdint>
#include <functional>
#include <vector>

namespace Jazz2::Scripting::Images
{
	/** @brief The most pixels a picture (each frame) may have, and the longest side */
	inline constexpr std::uint64_t MaxPixels = 16 * 1024 * 1024;
	inline constexpr std::uint32_t MaxSide = 16384;
	/** @brief The most pixels all frames of an animation may have together */
	inline constexpr std::uint64_t MaxTotalPixels = 64 * 1024 * 1024;

	/** @brief A picture: each pixel's value and alpha. Indexed: the palette index (or grey) | alpha << 24; else r | g << 8 | b << 16 | alpha << 24 */
	struct Image
	{
		std::uint32_t W = 0, H = 0;
		bool Indexed = false;
		std::vector<std::uint32_t> Px;

		Image() {}
		Image(std::uint32_t w, std::uint32_t h, bool indexed) : W(w), H(h), Indexed(indexed), Px((std::size_t)w * h, 0) {}
	};

	/** @brief The frames of a file, each as it shows */
	struct Animation
	{
		std::vector<Image> Frames;
		/** @brief How long each frame shows, in milliseconds */
		std::vector<std::uint32_t> DelaysMs;
		/** @brief A GIF's first delay field as it is (JJ2+ makes it the animation's fps), -1 for none */
		std::int32_t GifDelay = -1;

		/** @brief The frames per second a script sees */
		std::int16_t Fps() const;
	};

	/** @brief Frames of palette indices (0: nothing there) to save, all of one size */
	struct Frames
	{
		std::uint32_t W, H;
		const std::vector<std::vector<std::uint8_t>>* List;
		const std::uint8_t (*Palette)[3];
		std::int32_t Fps;
	};

	/** @brief The formats a script may save to (Extended's IMAGE::Format) */
	enum class Format { Gif = 0, Png = 1, WebP = 2 };

	bool SizeOk(std::uint32_t w, std::uint32_t h);
	/** @brief Every frame of any of the files; a GIF's frames are each image of the file as it is (JJ2+), the other animations' what shows at each step */
	bool Decode(const std::uint8_t* d, std::size_t n, Animation& out);
	/** @brief Palette indices: an indexed pixel's own, a coloured one's nearest; alpha below the threshold gives 0 */
	std::vector<std::uint8_t> ToIndices(const Image& i, std::uint8_t threshold, const std::function<std::uint8_t(std::uint8_t, std::uint8_t, std::uint8_t)>& nearest);
	/** @brief A frame's colours with index 0 as nothing */
	std::vector<std::uint32_t> RgbaOf(const std::vector<std::uint8_t>& px, const std::uint8_t (*palette)[3]);

	/** @brief `jjPAL::load()` as JJ2+ 6.6d does it, by the file's extension (the Rust port's `script_palette()`) */
	bool ScriptPalette(const std::uint8_t* d, std::size_t n, const char* ext, std::uint8_t (&out)[256][3]);

	std::vector<std::uint8_t> EncodeGif(const Frames& f);
	/** @brief An 8-bit paletted PNG of the first frame as JJ2+ writes it (`plain`), else with index 0 as nothing and, with more frames than one, animated */
	std::vector<std::uint8_t> EncodePng(const Frames& f, bool plain);
	std::vector<std::uint8_t> EncodeWebP(const Frames& f);

	// the formats one by one
	bool DecodePng(const std::uint8_t* d, std::size_t n, Animation& out);
	bool DecodeGif(const std::uint8_t* d, std::size_t n, Animation& out);
	bool DecodeWebP(const std::uint8_t* d, std::size_t n, Animation& out);
	bool DecodeJpeg(const std::uint8_t* d, std::size_t n, Image& out);
	bool DecodeBmp(const std::uint8_t* d, std::size_t n, Image& out);
	/** @brief A "VP8L" chunk (with its header) to its size and ARGB pixels; a bare stream of a given size (ALPH) */
	bool DecodeVp8l(const std::uint8_t* d, std::size_t n, std::uint32_t& w, std::uint32_t& h, std::vector<std::uint32_t>& argb);
	bool DecodeVp8lStream(const std::uint8_t* d, std::size_t n, std::uint32_t w, std::uint32_t h, std::vector<std::uint32_t>& argb);
	std::vector<std::uint8_t> EncodeVp8l(std::uint32_t w, std::uint32_t h, const std::vector<std::uint32_t>& argb);
	/** @brief A "VP8 " chunk to its size and pixels (r | g << 8 | b << 16, opaque) */
	bool DecodeVp8(const std::uint8_t* d, std::size_t n, std::uint32_t& w, std::uint32_t& h, std::vector<std::uint32_t>& px);

	// helpers the formats share
	void Blit(Image& canvas, const Image& src, std::uint32_t x, std::uint32_t y, bool blend);
	void Clear(Image& canvas, std::uint32_t x, std::uint32_t y, std::uint32_t w, std::uint32_t h);
	std::uint32_t Crc32(const std::uint8_t* d, std::size_t n);
	/** @brief zlib (ImagesZlib.cpp): inflated up to `limit` bytes; deflated */
	bool ZlibInflate(const std::uint8_t* d, std::size_t n, std::size_t limit, std::vector<std::uint8_t>& out);
	std::vector<std::uint8_t> ZlibDeflate(const std::uint8_t* d, std::size_t n);
}
