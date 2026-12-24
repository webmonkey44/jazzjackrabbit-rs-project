// Extended: the picture files' common parts, PNG/APNG, GIF and BMP (the twin of the Rust port's script::images)
#include "Images.h"

#include <algorithm>
#include <cstdlib>
#include <cstring>

namespace Jazz2::Scripting::Images
{
	std::int16_t Animation::Fps() const
	{
		if (GifDelay >= 0) {
			return (std::int16_t)GifDelay;
		}
		if (!DelaysMs.empty() && DelaysMs[0] > 0) {
			std::uint32_t ms = DelaysMs[0];
			return (std::int16_t)std::clamp<std::uint32_t>((1000 + ms / 2) / ms, 1, 1000);
		}
		return 10;
	}

	bool SizeOk(std::uint32_t w, std::uint32_t h)
	{
		return w > 0 && h > 0 && w <= MaxSide && h <= MaxSide && (std::uint64_t)w * h <= MaxPixels;
	}

	static void Still(Image&& i, Animation& out)
	{
		out.Frames.push_back(std::move(i));
		out.DelaysMs.push_back(100);
	}

	bool Decode(const std::uint8_t* d, std::size_t n, Animation& out)
	{
		out = Animation();
		bool ok = false;
		if (n >= 8 && std::memcmp(d, "\x89PNG\r\n\x1a\n", 8) == 0) {
			ok = DecodePng(d, n, out);
		} else if (n >= 6 && (std::memcmp(d, "GIF87a", 6) == 0 || std::memcmp(d, "GIF89a", 6) == 0)) {
			ok = DecodeGif(d, n, out);
		} else if (n >= 12 && std::memcmp(d, "RIFF", 4) == 0 && std::memcmp(d + 8, "WEBP", 4) == 0) {
			ok = DecodeWebP(d, n, out);
		} else if (n >= 3 && d[0] == 0xFF && d[1] == 0xD8 && d[2] == 0xFF) {
			Image i;
			if ((ok = DecodeJpeg(d, n, i))) {
				Still(std::move(i), out);
			}
		} else if (n >= 2 && d[0] == 'B' && d[1] == 'M') {
			Image i;
			if ((ok = DecodeBmp(d, n, i))) {
				Still(std::move(i), out);
			}
		}
		return ok && !out.Frames.empty();
	}

	std::vector<std::uint8_t> ToIndices(const Image& i, std::uint8_t threshold, const std::function<std::uint8_t(std::uint8_t, std::uint8_t, std::uint8_t)>& nearest)
	{
		std::vector<std::uint8_t> out(i.Px.size());
		for (std::size_t k = 0; k < i.Px.size(); k++) {
			std::uint32_t p = i.Px[k];
			if ((std::uint8_t)(p >> 24) < threshold) {
				out[k] = 0;
			} else if (i.Indexed) {
				out[k] = (std::uint8_t)p;
			} else {
				out[k] = nearest((std::uint8_t)p, (std::uint8_t)(p >> 8), (std::uint8_t)(p >> 16));
			}
		}
		return out;
	}

	static std::uint32_t Over(std::uint32_t d, std::uint32_t s, bool indexed)
	{
		std::uint32_t sa = s >> 24;
		if (sa == 255) {
			return s;
		}
		if (sa == 0) {
			return d;
		}
		if (indexed) {
			return (sa >= 128 ? s | 0xFF000000u : d);
		}
		std::uint32_t da = d >> 24;
		std::uint32_t dw = da * (255 - sa) / 255;
		std::uint32_t a = sa + dw;
		auto mix = [&](std::uint32_t sh) { return std::min<std::uint32_t>((((s >> sh) & 255) * sa + ((d >> sh) & 255) * dw + a / 2) / a, 255); };
		return mix(0) | mix(8) << 8 | mix(16) << 16 | a << 24;
	}

	void Blit(Image& canvas, const Image& src, std::uint32_t x, std::uint32_t y, bool blend)
	{
		for (std::uint32_t v = 0; v < src.H; v++) {
			std::uint64_t cy = (std::uint64_t)y + v;
			if (cy >= canvas.H) {
				break;
			}
			for (std::uint32_t u = 0; u < src.W; u++) {
				std::uint64_t cx = (std::uint64_t)x + u;
				if (cx >= canvas.W) {
					break;
				}
				std::uint32_t s = src.Px[(std::size_t)v * src.W + u];
				std::size_t at = (std::size_t)(cy * canvas.W + cx);
				canvas.Px[at] = (blend ? Over(canvas.Px[at], s, canvas.Indexed) : s);
			}
		}
	}

	void Clear(Image& canvas, std::uint32_t x, std::uint32_t y, std::uint32_t w, std::uint32_t h)
	{
		std::uint64_t ye = std::min<std::uint64_t>((std::uint64_t)y + h, canvas.H), xe = std::min<std::uint64_t>((std::uint64_t)x + w, canvas.W);
		for (std::uint64_t cy = y; cy < ye; cy++) {
			for (std::uint64_t cx = x; cx < xe; cx++) {
				canvas.Px[(std::size_t)(cy * canvas.W + cx)] = 0;
			}
		}
	}

	std::uint32_t Crc32(const std::uint8_t* d, std::size_t n)
	{
		std::uint32_t c = ~0u;
		for (std::size_t i = 0; i < n; i++) {
			c ^= d[i];
			for (std::int32_t k = 0; k < 8; k++) {
				c = (c & 1) != 0 ? 0xEDB88320u ^ (c >> 1) : c >> 1;
			}
		}
		return ~c;
	}

	std::vector<std::uint32_t> RgbaOf(const std::vector<std::uint8_t>& px, const std::uint8_t (*palette)[3])
	{
		std::vector<std::uint32_t> out(px.size());
		for (std::size_t i = 0; i < px.size(); i++) {
			std::uint8_t k = px[i];
			out[i] = (k == 0 ? 0 : (palette[k][0] | (std::uint32_t)palette[k][1] << 8 | (std::uint32_t)palette[k][2] << 16 | 0xFF000000u));
		}
		return out;
	}

	bool ScriptPalette(const std::uint8_t* d, std::size_t n, const char* ext, std::uint8_t (&out)[256][3])
	{
		// As JJ2+ 6.6d (st162-st164): ".png" an 8-bit PNG's palette (a grey ramp for grey ones, what PLTE lacks
		// black), ".gif" a GIF's global table of 256 colours, ".j2t" a tileset's palette, anything else 256 entries
		// of four bytes (red, green, blue, unused) when the file has as many
		std::memset(out, 0, sizeof(out));
		auto be32 = [&](std::size_t at) { return (std::size_t)d[at] << 24 | (std::size_t)d[at + 1] << 16 | (std::size_t)d[at + 2] << 8 | d[at + 3]; };
		auto le32 = [&](std::size_t at) { return (std::size_t)d[at] | (std::size_t)d[at + 1] << 8 | (std::size_t)d[at + 2] << 16 | (std::size_t)d[at + 3] << 24; };
		auto quads = [&](const std::uint8_t* q) {
			for (std::int32_t i = 0; i < 256; i++) {
				out[i][0] = q[i * 4];
				out[i][1] = q[i * 4 + 1];
				out[i][2] = q[i * 4 + 2];
			}
		};
		if (std::strcmp(ext, "png") == 0) {
			if (n < 26 || std::memcmp(d, "\x89PNG\r\n\x1a\n", 8) != 0 || std::memcmp(d + 12, "IHDR", 4) != 0 || d[24] != 8) {
				return false;
			}
			if (d[25] == 0 || d[25] == 4) {
				for (std::int32_t i = 0; i < 256; i++) {
					out[i][0] = out[i][1] = out[i][2] = (std::uint8_t)i;
				}
				return true;
			}
			if (d[25] != 3) {
				return false;
			}
			std::size_t at = 8;
			while (at + 8 <= n) {
				std::size_t len = be32(at);
				if (std::memcmp(d + at + 4, "PLTE", 4) == 0) {
					if (len > n - at - 8) {
						return false;
					}
					for (std::size_t i = 0; i + 2 < len && i / 3 < 256; i += 3) {
						out[i / 3][0] = d[at + 8 + i];
						out[i / 3][1] = d[at + 8 + i + 1];
						out[i / 3][2] = d[at + 8 + i + 2];
					}
					return true;
				}
				at += 12 + len;
			}
			return false;
		}
		if (std::strcmp(ext, "gif") == 0) {
			if (n < 13 + 768 || !(std::memcmp(d, "GIF87a", 6) == 0 || std::memcmp(d, "GIF89a", 6) == 0) || (d[10] & 0x87) != 0x87) {
				return false;
			}
			for (std::int32_t i = 0; i < 256; i++) {
				out[i][0] = d[13 + i * 3];
				out[i][1] = d[13 + i * 3 + 1];
				out[i][2] = d[13 + i * 3 + 2];
			}
			return true;
		}
		if (std::strcmp(ext, "j2t") == 0) {
			// The first block (packed, unpacked size at 230 and 234, its data at 262) starts with the palette
			if (n < 262 || std::memcmp(d + 180, "TILE", 4) != 0) {
				return false;
			}
			std::size_t packed = le32(230), unpacked = le32(234);
			std::vector<std::uint8_t> info;
			if (packed > n - 262 || !ZlibInflate(d + 262, packed, std::max<std::size_t>(unpacked, 1024), info) || info.size() < 1024) {
				return false;
			}
			quads(info.data());
			return true;
		}
		if (n < 1024) {
			return false;
		}
		quads(d);
		return true;
	}

	// --- PNG and animated PNG: 8 bits a sample (as JJ2+ asks), every colour type, interlaced or not ---------------

	static std::uint32_t Be32(const std::uint8_t* d)
	{
		return (std::uint32_t)d[0] << 24 | (std::uint32_t)d[1] << 16 | (std::uint32_t)d[2] << 8 | d[3];
	}

	namespace
	{
		struct PngHeader
		{
			std::uint32_t W, H;
			std::uint8_t Ct;
			bool Interlaced;
		};

		struct PngControl
		{
			std::uint32_t W, H, X, Y, DelayMs;
			std::uint8_t Dispose;
			bool Blend;
			std::vector<std::uint8_t> Data;
		};
	}

	static bool Unfilter(std::uint8_t filter, std::uint8_t* row, const std::uint8_t* prev, std::size_t len, std::size_t bpp)
	{
		for (std::size_t i = 0; i < len; i++) {
			std::int32_t a = (i >= bpp ? row[i - bpp] : 0), b = prev[i], c = (i >= bpp ? prev[i - bpp] : 0);
			std::int32_t add;
			switch (filter) {
				case 0: add = 0; break;
				case 1: add = a; break;
				case 2: add = b; break;
				case 3: add = (a + b) / 2; break;
				case 4: {
					std::int32_t p = a + b - c, pa = std::abs(p - a), pb = std::abs(p - b), pc = std::abs(p - c);
					add = (pa <= pb && pa <= pc ? a : (pb <= pc ? b : c));
					break;
				}
				default: return false;
			}
			row[i] = (std::uint8_t)(row[i] + add);
		}
		return true;
	}

	static bool PngUnpack(const PngHeader& head, const std::vector<std::uint8_t>& trns, const std::vector<std::uint8_t>& data, std::uint32_t w, std::uint32_t h, Image& img)
	{
		std::size_t bpp = (head.Ct == 0 || head.Ct == 3 ? 1 : head.Ct == 2 ? 3 : head.Ct == 4 ? 2 : 4);
		static const std::uint32_t Adam7[7][4] = { { 0, 0, 8, 8 }, { 4, 0, 8, 8 }, { 0, 4, 4, 8 }, { 2, 0, 4, 4 }, { 0, 2, 2, 4 }, { 1, 0, 2, 2 }, { 0, 1, 1, 2 } };
		static const std::uint32_t Plain[1][4] = { { 0, 0, 1, 1 } };
		const std::uint32_t (*passes)[4] = (head.Interlaced ? Adam7 : Plain);
		std::int32_t passCount = (head.Interlaced ? 7 : 1);
		std::size_t need = 0;
		for (std::int32_t p = 0; p < passCount; p++) {
			std::uint32_t x0 = passes[p][0], y0 = passes[p][1], dx = passes[p][2], dy = passes[p][3];
			if (x0 < w && y0 < h) {
				std::size_t pw = (w - x0 + dx - 1) / dx, ph = (h - y0 + dy - 1) / dy;
				need += ph * (1 + pw * bpp);
			}
		}
		std::vector<std::uint8_t> raw;
		if (!ZlibInflate(data.data(), data.size(), need, raw) || raw.size() < need) {
			return false;
		}
		img = Image(w, h, head.Ct == 0 || head.Ct == 3 || head.Ct == 4);
		std::size_t at = 0;
		for (std::int32_t p = 0; p < passCount; p++) {
			std::uint32_t x0 = passes[p][0], y0 = passes[p][1], dx = passes[p][2], dy = passes[p][3];
			if (x0 >= w || y0 >= h) {
				continue;
			}
			std::uint32_t pw = (w - x0 + dx - 1) / dx, ph = (h - y0 + dy - 1) / dy;
			std::size_t stride = (std::size_t)pw * bpp;
			std::vector<std::uint8_t> prev(stride, 0), row(stride);
			for (std::uint32_t r = 0; r < ph; r++) {
				std::uint8_t filter = raw[at];
				std::memcpy(row.data(), &raw[at + 1], stride);
				at += 1 + stride;
				if (!Unfilter(filter, row.data(), prev.data(), stride, bpp)) {
					return false;
				}
				for (std::uint32_t c = 0; c < pw; c++) {
					const std::uint8_t* s = &row[(std::size_t)c * bpp];
					std::uint32_t v;
					auto key = [&](std::size_t i) { return (std::uint32_t)trns[i * 2] << 8 | trns[i * 2 + 1]; };
					switch (head.Ct) {
						case 0: v = s[0] | (trns.size() >= 2 && key(0) == s[0] ? 0u : 0xFF000000u); break;
						case 3: v = s[0] | (std::uint32_t)(s[0] < trns.size() ? trns[s[0]] : 255) << 24; break;
						case 4: v = s[0] | (std::uint32_t)s[1] << 24; break;
						case 2: {
							bool clear = trns.size() >= 6 && key(0) == s[0] && key(1) == s[1] && key(2) == s[2];
							v = s[0] | (std::uint32_t)s[1] << 8 | (std::uint32_t)s[2] << 16 | (clear ? 0u : 0xFF000000u);
							break;
						}
						default: v = s[0] | (std::uint32_t)s[1] << 8 | (std::uint32_t)s[2] << 16 | (std::uint32_t)s[3] << 24; break;
					}
					img.Px[(std::size_t)(y0 + r * dy) * w + x0 + c * dx] = v;
				}
				std::swap(prev, row);
			}
		}
		return true;
	}

	bool DecodePng(const std::uint8_t* d, std::size_t n, Animation& out)
	{
		std::size_t at = 8;
		bool haveHead = false, animated = false, idatIsFrame = false, seenIdat = false;
		PngHeader head = {};
		std::vector<std::uint8_t> trns, idat;
		std::vector<PngControl> frames;
		while (at + 12 <= n) {
			std::size_t len = Be32(d + at);
			const std::uint8_t* ty = d + at + 4;
			if (len > n - at - 12) {
				return false;
			}
			const std::uint8_t* body = d + at + 8;
			if (std::memcmp(ty, "IHDR", 4) == 0 && len >= 13) {
				std::uint32_t w = Be32(body), h = Be32(body + 4);
				std::uint8_t ct = body[9];
				if (body[8] != 8 || !(ct == 0 || ct == 2 || ct == 3 || ct == 4 || ct == 6) || body[10] != 0 || body[11] != 0 || !SizeOk(w, h)) {
					return false;
				}
				head = { w, h, ct, body[12] != 0 };
				haveHead = true;
			} else if (std::memcmp(ty, "tRNS", 4) == 0) {
				trns.assign(body, body + len);
			} else if (std::memcmp(ty, "acTL", 4) == 0) {
				animated = true;
			} else if (std::memcmp(ty, "fcTL", 4) == 0 && len >= 26 && animated) {
				std::uint32_t dn = (std::uint32_t)body[20] << 8 | body[21], dd = (std::uint32_t)body[22] << 8 | body[23];
				PngControl c = { Be32(body + 4), Be32(body + 8), Be32(body + 12), Be32(body + 16), dn * 1000 / (dd == 0 ? 100 : dd), body[24], body[25] == 1, {} };
				if (!seenIdat) {
					idatIsFrame = true;
				}
				frames.push_back(std::move(c));
			} else if (std::memcmp(ty, "IDAT", 4) == 0) {
				seenIdat = true;
				idat.insert(idat.end(), body, body + len);
			} else if (std::memcmp(ty, "fdAT", 4) == 0 && len >= 4) {
				if (!frames.empty()) {
					frames.back().Data.insert(frames.back().Data.end(), body + 4, body + len);
				}
			} else if (std::memcmp(ty, "IEND", 4) == 0) {
				break;
			}
			at += 12 + len;
		}
		if (!haveHead) {
			return false;
		}
		if (!animated || frames.empty()) {
			Image i;
			if (!PngUnpack(head, trns, idat, head.W, head.H, i)) {
				return false;
			}
			Still(std::move(i), out);
			return true;
		}
		if (idatIsFrame) {
			frames[0].Data = std::move(idat);
		}
		Image canvas(head.W, head.H, head.Ct == 0 || head.Ct == 3 || head.Ct == 4);
		std::uint64_t total = 0;
		for (std::size_t i = 0; i < frames.size(); i++) {
			const PngControl& c = frames[i];
			if (c.W == 0 || c.H == 0 || (std::uint64_t)c.X + c.W > head.W || (std::uint64_t)c.Y + c.H > head.H) {
				return false;
			}
			Image img;
			if (!PngUnpack(head, trns, c.Data, c.W, c.H, img)) {
				return false;
			}
			Image before;
			if (c.Dispose == 2) {
				before = canvas;
			}
			Blit(canvas, img, c.X, c.Y, c.Blend);
			total += canvas.Px.size();
			if (total > MaxTotalPixels) {
				return false;
			}
			out.Frames.push_back(canvas);
			out.DelaysMs.push_back(c.DelayMs);
			if (c.Dispose == 1 || (c.Dispose == 2 && i == 0)) {
				// (the first frame's "previous" is nothing)
				Clear(canvas, c.X, c.Y, c.W, c.H);
			} else if (c.Dispose == 2) {
				canvas = std::move(before);
			}
		}
		return true;
	}

	static void PutBe32(std::vector<std::uint8_t>& out, std::uint32_t v)
	{
		out.push_back((std::uint8_t)(v >> 24)); out.push_back((std::uint8_t)(v >> 16)); out.push_back((std::uint8_t)(v >> 8)); out.push_back((std::uint8_t)v);
	}

	static void PngChunk(std::vector<std::uint8_t>& out, const char* ty, const std::vector<std::uint8_t>& body)
	{
		PutBe32(out, (std::uint32_t)body.size());
		std::size_t start = out.size();
		out.insert(out.end(), ty, ty + 4);
		out.insert(out.end(), body.begin(), body.end());
		PutBe32(out, Crc32(&out[start], out.size() - start));
	}

	std::vector<std::uint8_t> EncodePng(const Frames& f, bool plain)
	{
		std::vector<std::uint8_t> out = { 0x89, 'P', 'N', 'G', '\r', '\n', 0x1A, '\n' };
		std::vector<std::uint8_t> ihdr;
		PutBe32(ihdr, f.W);
		PutBe32(ihdr, f.H);
		ihdr.insert(ihdr.end(), { 8, 3, 0, 0, 0 });
		PngChunk(out, "IHDR", ihdr);
		const auto& list = *f.List;
		bool animated = !plain && list.size() > 1;
		if (animated) {
			std::vector<std::uint8_t> actl;
			PutBe32(actl, (std::uint32_t)list.size());
			PutBe32(actl, 0);
			PngChunk(out, "acTL", actl);
		}
		std::vector<std::uint8_t> plte(f.Palette[0], f.Palette[0] + 768);
		PngChunk(out, "PLTE", plte);
		if (!plain) {
			PngChunk(out, "tRNS", { 0 });
		}
		std::uint16_t fps = (std::uint16_t)(f.Fps > 0 ? std::min(f.Fps, 65535) : 10);
		std::uint32_t seq = 0;
		for (std::size_t i = 0; i < list.size(); i++) {
			if (animated) {
				std::vector<std::uint8_t> fctl;
				PutBe32(fctl, seq++);
				PutBe32(fctl, f.W);
				PutBe32(fctl, f.H);
				PutBe32(fctl, 0);
				PutBe32(fctl, 0);
				fctl.insert(fctl.end(), { 0, 1, (std::uint8_t)(fps >> 8), (std::uint8_t)fps, 1, 0 });
				PngChunk(out, "fcTL", fctl);
			}
			std::vector<std::uint8_t> raw;
			std::uint32_t w = std::max<std::uint32_t>(f.W, 1);
			for (std::size_t at = 0; at < list[i].size(); at += w) {
				raw.push_back(0);
				raw.insert(raw.end(), list[i].begin() + at, list[i].begin() + std::min(at + w, list[i].size()));
			}
			std::vector<std::uint8_t> data = ZlibDeflate(raw.data(), raw.size());
			if (i == 0) {
				PngChunk(out, "IDAT", data);
			} else {
				std::vector<std::uint8_t> fdat;
				PutBe32(fdat, seq++);
				fdat.insert(fdat.end(), data.begin(), data.end());
				PngChunk(out, "fdAT", fdat);
			}
			if (!animated) {
				break;
			}
		}
		PngChunk(out, "IEND", {});
		return out;
	}

	// --- GIF: as JJ2+ 6.6d reads one (each image by itself; its place and declared transparency play no part,
	// st159) and writes one (st158, st159) ----------------------------------------------------------------------

	static std::vector<std::uint8_t> LzwDecode(const std::vector<std::uint8_t>& data, std::uint32_t min, std::size_t count)
	{
		std::size_t clear = (std::size_t)1 << min, end = clear + 1;
		std::uint32_t size = min + 1;
		std::vector<std::uint16_t> prefix(4096, 0), len(4096, 0);
		std::vector<std::uint8_t> suffix(4096, 0);
		for (std::size_t i = 0; i < clear; i++) {
			suffix[i] = (std::uint8_t)i;
			len[i] = 1;
		}
		std::size_t next = clear + 2;
		std::int64_t prev = -1;
		std::vector<std::uint8_t> out, stack;
		out.reserve(count);
		std::uint32_t acc = 0, bits = 0;
		std::size_t at = 0;
		auto firstOf = [&](std::size_t c) {
			while (len[c] > 1) {
				c = prefix[c];
			}
			return suffix[c];
		};
		while (out.size() < count) {
			while (bits < size && at < data.size()) {
				acc |= (std::uint32_t)data[at++] << bits;
				bits += 8;
			}
			if (bits < size) {
				break;
			}
			std::size_t code = acc & ((1u << size) - 1);
			acc >>= size;
			bits -= size;
			if (code == clear) {
				size = min + 1;
				next = clear + 2;
				prev = -1;
				continue;
			}
			if (code == end) {
				break;
			}
			bool exists = code < clear || (code > end && code < next);
			if (prev < 0) {
				if (code >= clear) {
					break;
				}
			} else {
				std::uint8_t first;
				if (exists) {
					first = firstOf(code);
				} else if (code == next && next < 4096) {
					first = firstOf((std::size_t)prev);
				} else {
					break;
				}
				if (next < 4096) {
					prefix[next] = (std::uint16_t)prev;
					suffix[next] = first;
					len[next] = (std::uint16_t)(len[(std::size_t)prev] + 1);
					next++;
				}
			}
			stack.clear();
			std::size_t c = code;
			while (true) {
				stack.push_back(suffix[c]);
				if (len[c] <= 1) {
					break;
				}
				c = prefix[c];
			}
			out.insert(out.end(), stack.rbegin(), stack.rend());
			prev = (std::int64_t)code;
			if (next == ((std::size_t)1 << size) && size < 12) {
				size++;
			}
		}
		if (out.size() > count) {
			out.resize(count);
		}
		return out;
	}

	bool DecodeGif(const std::uint8_t* d, std::size_t n, Animation& out)
	{
		if (n < 13) {
			return false;
		}
		std::uint8_t flags = d[10];
		std::size_t at = 13;
		if ((flags & 0x80) != 0) {
			at += 3 * ((std::size_t)2 << (flags & 7));
		}
		std::int32_t delay = -1;
		std::uint64_t total = 0;
		while (at < n) {
			if (d[at] == 0x21) {
				if (at + 1 >= n) {
					return false;
				}
				std::uint8_t label = d[at + 1];
				at += 2;
				bool first = true;
				while (true) {
					if (at >= n) {
						return false;
					}
					std::size_t len = d[at++];
					if (len == 0) {
						break;
					}
					if (at + len > n) {
						return false;
					}
					if (label == 0xF9 && first && len >= 4) {
						delay = d[at + 1] | d[at + 2] << 8;
					}
					first = false;
					at += len;
				}
			} else if (d[at] == 0x2C) {
				if (at + 10 > n) {
					return false;
				}
				const std::uint8_t* h = d + at + 1;
				std::uint32_t w = h[4] | h[5] << 8, ht = h[6] | h[7] << 8;
				std::uint8_t f = h[8];
				at += 10;
				if ((f & 0x80) != 0) {
					at += 3 * ((std::size_t)2 << (f & 7));
				}
				if (at >= n) {
					return false;
				}
				std::uint32_t min = d[at++];
				std::vector<std::uint8_t> data;
				while (true) {
					if (at >= n) {
						return false;
					}
					std::size_t len = d[at++];
					if (len == 0) {
						break;
					}
					if (at + len > n) {
						return false;
					}
					data.insert(data.end(), d + at, d + at + len);
					at += len;
				}
				if (!SizeOk(w, ht) || min < 1 || min > 11) {
					return false;
				}
				total += (std::uint64_t)w * ht;
				if (total > MaxTotalPixels) {
					return false;
				}
				std::vector<std::uint8_t> px = LzwDecode(data, min, (std::size_t)w * ht);
				Image img(w, ht, true);
				std::vector<std::uint32_t> rows;
				if ((f & 0x40) != 0) {
					static const std::uint32_t Pass[4][2] = { { 0, 8 }, { 4, 8 }, { 2, 4 }, { 1, 2 } };
					for (auto& p : Pass) {
						for (std::uint32_t r = p[0]; r < ht; r += p[1]) {
							rows.push_back(r);
						}
					}
				} else {
					for (std::uint32_t r = 0; r < ht; r++) {
						rows.push_back(r);
					}
				}
				for (std::size_t i = 0; i < rows.size(); i++) {
					for (std::uint32_t x = 0; x < w; x++) {
						std::size_t k = i * w + x;
						img.Px[(std::size_t)rows[i] * w + x] = (k < px.size() ? px[k] : 0) | 0xFF000000u;
					}
				}
				out.Frames.push_back(std::move(img));
				std::int32_t dl = (delay >= 0 ? delay : 10);
				out.DelaysMs.push_back((std::uint32_t)dl * 10);
				if (out.GifDelay < 0) {
					out.GifDelay = dl;
				}
				delay = -1;
			} else {
				break;
			}
		}
		return !out.Frames.empty();
	}

	static void LzwEncode(const std::vector<std::uint8_t>& px, std::vector<std::uint8_t>& out)
	{
		const std::uint32_t Min = 8, Clear = 1u << Min, End = Clear + 1;
		std::uint32_t size = Min + 1, next = Clear + 2;
		std::vector<std::uint16_t> table(4096 * 256, 0);
		std::vector<std::uint8_t> bytes;
		std::uint64_t acc = 0;
		std::uint32_t bits = 0;
		auto emit = [&](std::uint32_t code, std::uint32_t sz) {
			acc |= (std::uint64_t)code << bits;
			bits += sz;
			while (bits >= 8) {
				bytes.push_back((std::uint8_t)acc);
				acc >>= 8;
				bits -= 8;
			}
		};
		emit(Clear, size);
		std::int64_t cur = -1;
		for (std::uint8_t p : px) {
			if (cur < 0) {
				cur = p;
				continue;
			}
			std::size_t key = (std::size_t)cur * 256 + p;
			if (table[key] != 0) {
				cur = table[key];
				continue;
			}
			emit((std::uint32_t)cur, size);
			if (next < 4096) {
				table[key] = (std::uint16_t)next;
				if (next == (1u << size) && size < 12) {
					size++;
				}
				next++;
			} else {
				emit(Clear, size);
				std::fill(table.begin(), table.end(), 0);
				next = Clear + 2;
				size = Min + 1;
			}
			cur = p;
		}
		if (cur >= 0) {
			emit((std::uint32_t)cur, size);
			// (the decoder makes one code more on reading the last one)
			if (next < 4096 && next == (1u << size) && size < 12) {
				size++;
			}
		}
		emit(End, size);
		if (bits > 0) {
			bytes.push_back((std::uint8_t)acc);
		}
		out.push_back((std::uint8_t)Min);
		for (std::size_t i = 0; i < bytes.size(); i += 255) {
			std::size_t len = std::min<std::size_t>(255, bytes.size() - i);
			out.push_back((std::uint8_t)len);
			out.insert(out.end(), bytes.begin() + i, bytes.begin() + i + len);
		}
		out.push_back(0);
	}

	std::vector<std::uint8_t> EncodeGif(const Frames& f)
	{
		std::vector<std::uint8_t> out = { 'G', 'I', 'F', '8', '9', 'a', (std::uint8_t)f.W, (std::uint8_t)(f.W >> 8), (std::uint8_t)f.H, (std::uint8_t)(f.H >> 8), 0xF7, 0, 0 };
		out.insert(out.end(), f.Palette[0], f.Palette[0] + 768);
		static const std::uint8_t Loop[] = { 0x21, 0xFF, 0x0B, 'N', 'E', 'T', 'S', 'C', 'A', 'P', 'E', '2', '.', '0', 0x03, 0x01, 0x00, 0x00, 0x00 };
		out.insert(out.end(), Loop, Loop + sizeof(Loop));
		for (const auto& px : *f.List) {
			out.insert(out.end(), { 0x21, 0xF9, 4, 0x09, (std::uint8_t)f.Fps, (std::uint8_t)(f.Fps >> 8), 0, 0, 0x2C, 0, 0, 0, 0,
				(std::uint8_t)f.W, (std::uint8_t)(f.W >> 8), (std::uint8_t)f.H, (std::uint8_t)(f.H >> 8), 0 });
			LzwEncode(px, out);
		}
		out.push_back(0x3B);
		return out;
	}

	// --- BMP: 1, 4 and 8 bits a pixel (indices), 16, 24 and 32 (colours), plain, bit fields or run-length coded ---

	static bool Le16(const std::uint8_t* d, std::size_t n, std::size_t at, std::uint32_t& v)
	{
		if (at + 2 > n) {
			return false;
		}
		v = d[at] | (std::uint32_t)d[at + 1] << 8;
		return true;
	}

	static bool Le32(const std::uint8_t* d, std::size_t n, std::size_t at, std::uint32_t& v)
	{
		if (at + 4 > n) {
			return false;
		}
		v = d[at] | (std::uint32_t)d[at + 1] << 8 | (std::uint32_t)d[at + 2] << 16 | (std::uint32_t)d[at + 3] << 24;
		return true;
	}

	/** @brief A field of some bits to 8: v * 255 / (2^bits - 1), rounded down (as PIL reads it) */
	static std::uint32_t Scale(std::uint32_t v, std::uint32_t bits)
	{
		return (bits == 0 ? 0 : bits >= 8 ? v >> (bits - 8) : v * 255 / ((1u << bits) - 1));
	}

	bool DecodeBmp(const std::uint8_t* d, std::size_t n, Image& img)
	{
		std::uint32_t offset, hsize, wr, hr, bpp, compression;
		if (!Le32(d, n, 10, offset) || !Le32(d, n, 14, hsize) || hsize < 40 || !Le32(d, n, 18, wr) || !Le32(d, n, 22, hr) || !Le16(d, n, 28, bpp) || !Le32(d, n, 30, compression)) {
			return false;
		}
		std::int32_t wi = (std::int32_t)wr, hi = (std::int32_t)hr;
		bool topDown = hi < 0;
		std::uint32_t w = (std::uint32_t)std::abs((std::int64_t)wi), h = (std::uint32_t)std::abs((std::int64_t)hi);
		if (!SizeOk(w, h)) {
			return false;
		}
		std::uint32_t masks[4] = { 0, 0, 0, 0 };
		if (bpp == 16) {
			masks[0] = 0x7C00; masks[1] = 0x3E0; masks[2] = 0x1F;
		} else if (bpp == 32) {
			masks[0] = 0xFF0000; masks[1] = 0xFF00; masks[2] = 0xFF;
		}
		if (compression == 3 || compression == 6) {
			std::size_t at = (hsize >= 52 ? 14 + 40 : 14 + hsize);
			if (!Le32(d, n, at, masks[0]) || !Le32(d, n, at + 4, masks[1]) || !Le32(d, n, at + 8, masks[2])) {
				return false;
			}
			masks[3] = 0;
			if (hsize >= 56 || compression == 6) {
				Le32(d, n, at + 12, masks[3]);
			}
		} else if (bpp == 32 && hsize >= 56) {
			Le32(d, n, 14 + 52, masks[3]);
		}
		img = Image(w, h, bpp <= 8);
		auto rowOf = [&](std::uint32_t r) { return topDown ? r : h - 1 - r; };
		if ((compression == 1 && bpp == 8) || (compression == 2 && bpp == 4)) {
			std::uint32_t x = 0, y = 0;
			std::size_t at = offset;
			auto put = [&](std::uint32_t px, std::uint32_t py, std::uint8_t v) {
				if (px < w && py < h) {
					img.Px[(std::size_t)rowOf(py) * w + px] = v | 0xFF000000u;
				}
			};
			while (at + 1 < n && y < h) {
				std::uint8_t cnt = d[at], v = d[at + 1];
				at += 2;
				if (cnt > 0) {
					for (std::uint32_t i = 0; i < cnt; i++) {
						put(x++, y, bpp == 8 ? v : (i % 2 == 0 ? v >> 4 : v & 15));
					}
					continue;
				}
				if (v == 0) {
					x = 0;
					y++;
				} else if (v == 1) {
					break;
				} else if (v == 2) {
					if (at + 2 > n) {
						return false;
					}
					x += d[at];
					y += d[at + 1];
					at += 2;
				} else {
					std::size_t bytes = (bpp == 8 ? v : (v + 1) / 2);
					for (std::uint32_t i = 0; i < v; i++) {
						std::size_t k = at + (bpp == 8 ? i : i / 2);
						if (k >= n) {
							return false;
						}
						std::uint8_t b = d[k];
						put(x++, y, bpp == 8 ? b : (i % 2 == 0 ? b >> 4 : b & 15));
					}
					at += (bytes + 1) & ~(std::size_t)1;
				}
			}
			return true;
		}
		if (!((compression == 0 || compression == 3 || compression == 6) && (bpp == 1 || bpp == 4 || bpp == 8 || bpp == 16 || bpp == 24 || bpp == 32))) {
			return false;
		}
		std::size_t stride = ((std::size_t)w * bpp + 31) / 32 * 4;
		std::uint32_t shift[4], width[4];
		for (std::int32_t i = 0; i < 4; i++) {
			if (masks[i] == 0) {
				shift[i] = width[i] = 0;
				continue;
			}
			std::uint32_t m = masks[i];
			shift[i] = 0;
			while ((m & 1) == 0) {
				m >>= 1;
				shift[i]++;
			}
			width[i] = 0;
			while ((m & 1) != 0) {
				m >>= 1;
				width[i]++;
			}
		}
		for (std::uint32_t r = 0; r < h; r++) {
			std::size_t at = offset + (std::size_t)r * stride;
			if (at + stride > n) {
				return false;
			}
			const std::uint8_t* row = d + at;
			for (std::uint32_t x = 0; x < w; x++) {
				std::uint32_t p;
				switch (bpp) {
					case 1: p = ((row[x / 8] >> (7 - x % 8)) & 1) | 0xFF000000u; break;
					case 4: p = ((row[x / 2] >> (x % 2 == 0 ? 4 : 0)) & 15) | 0xFF000000u; break;
					case 8: p = row[x] | 0xFF000000u; break;
					case 24: p = row[x * 3 + 2] | (std::uint32_t)row[x * 3 + 1] << 8 | (std::uint32_t)row[x * 3] << 16 | 0xFF000000u; break;
					default: {
						std::uint32_t v = (bpp == 16 ? (row[x * 2] | (std::uint32_t)row[x * 2 + 1] << 8) : (row[x * 4] | (std::uint32_t)row[x * 4 + 1] << 8 | (std::uint32_t)row[x * 4 + 2] << 16 | (std::uint32_t)row[x * 4 + 3] << 24));
						auto c = [&](std::int32_t i) { return Scale((v >> shift[i]) & (std::uint32_t)(((std::uint64_t)1 << width[i]) - 1), width[i]); };
						std::uint32_t a = (width[3] == 0 ? 255 : c(3));
						p = c(0) | c(1) << 8 | c(2) << 16 | a << 24;
						break;
					}
				}
				img.Px[(std::size_t)rowOf(r) * w + x] = p;
			}
		}
		return true;
	}
}
