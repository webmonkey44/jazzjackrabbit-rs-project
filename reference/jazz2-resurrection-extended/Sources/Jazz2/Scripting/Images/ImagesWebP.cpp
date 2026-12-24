// Extended: WebP files (the container, lossless VP8L both ways, alpha planes, animations); the twin of the Rust
// port's script/images/{webp,vp8l}.rs
#include "Images.h"
#include "Tables.h"

#include <algorithm>
#include <cstdlib>
#include <cstring>

namespace Jazz2::Scripting::Images
{
	namespace
	{
		struct BitReader
		{
			const std::uint8_t* D;
			std::size_t N, At = 0;
			std::uint32_t Bit = 0;
			bool Eos = false;

			BitReader(const std::uint8_t* d, std::size_t n) : D(d), N(n) {}

			std::uint32_t Bits(std::uint32_t n)
			{
				std::uint32_t v = 0;
				for (std::uint32_t i = 0; i < n; i++) {
					std::uint32_t b;
					if (At < N) {
						b = (D[At] >> Bit) & 1;
					} else {
						Eos = true;
						b = 0;
					}
					v |= b << i;
					if (++Bit == 8) {
						Bit = 0;
						At++;
					}
				}
				return v;
			}
		};

		/** @brief A canonical prefix code read a bit at a time */
		struct Code
		{
			std::int32_t Single = -1;
			std::int32_t First[16] = {}, Count[16] = {}, Start[16] = {};
			std::vector<std::uint16_t> Symbols;

			static bool FromLengths(const std::vector<std::uint8_t>& lengths, Code& c)
			{
				c = Code();
				std::int32_t used = 0, last = -1;
				for (std::size_t i = 0; i < lengths.size(); i++) {
					if (lengths[i] > 0) {
						used++;
						if (last < 0) {
							last = (std::int32_t)i;
						}
					}
				}
				if (used == 0) {
					return false;
				}
				if (used == 1) {
					c.Single = last;
					return true;
				}
				std::int32_t code = 0;
				std::int64_t space = 0;
				for (std::int32_t l = 1; l <= 15; l++) {
					std::int32_t start = (std::int32_t)c.Symbols.size();
					for (std::size_t i = 0; i < lengths.size(); i++) {
						if (lengths[i] == l) {
							c.Symbols.push_back((std::uint16_t)i);
						}
					}
					std::int32_t n = (std::int32_t)c.Symbols.size() - start;
					space += (std::int64_t)n << (15 - l);
					c.First[l] = code;
					c.Count[l] = n;
					c.Start[l] = start;
					code = (code + n) << 1;
				}
				return space == (1 << 15);
			}

			std::uint16_t Read(BitReader& r) const
			{
				if (Single >= 0) {
					return (std::uint16_t)Single;
				}
				std::int32_t code = 0;
				for (std::int32_t l = 1; l <= 15; l++) {
					code = code << 1 | (std::int32_t)r.Bits(1);
					std::int32_t k = code - First[l];
					if (k >= 0 && k < Count[l]) {
						return Symbols[(std::size_t)(Start[l] + k)];
					}
				}
				r.Eos = true;
				return 0;
			}
		};

		const std::size_t Order[19] = { 17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15 };

		bool ReadCode(BitReader& r, std::size_t alphabet, Code& out)
		{
			std::vector<std::uint8_t> lengths(alphabet, 0);
			if (r.Bits(1) == 1) {
				std::uint32_t n = r.Bits(1) + 1;
				std::uint32_t first8 = r.Bits(1);
				std::size_t s0 = r.Bits(1 + 7 * first8);
				if (s0 >= alphabet) {
					return false;
				}
				lengths[s0] = 1;
				if (n == 2) {
					std::size_t s1 = r.Bits(8);
					if (s1 >= alphabet) {
						return false;
					}
					lengths[s1] = 1;
				}
				return Code::FromLengths(lengths, out);
			}
			std::vector<std::uint8_t> cl(19, 0);
			std::size_t n = 4 + r.Bits(4);
			for (std::size_t i = 0; i < n && i < 19; i++) {
				cl[Order[i]] = (std::uint8_t)r.Bits(3);
			}
			Code clc;
			if (!Code::FromLengths(cl, clc)) {
				return false;
			}
			std::size_t max = alphabet;
			if (r.Bits(1) == 1) {
				std::uint32_t nbits = 2 + 2 * r.Bits(3);
				max = 2 + r.Bits(nbits);
				if (max > alphabet) {
					return false;
				}
			}
			std::size_t s = 0;
			std::uint8_t prev = 8;
			while (s < alphabet) {
				if (max == 0) {
					break;
				}
				max--;
				std::uint16_t c = clc.Read(r);
				if (r.Eos) {
					return false;
				}
				if (c <= 15) {
					lengths[s++] = (std::uint8_t)c;
					if (c != 0) {
						prev = (std::uint8_t)c;
					}
				} else {
					std::uint32_t extra = (c == 16 ? 2 : c == 17 ? 3 : 7), base = (c == 18 ? 11 : 3);
					std::uint8_t v = (c == 16 ? prev : 0);
					std::size_t k = base + r.Bits(extra);
					if (s + k > alphabet) {
						return false;
					}
					std::fill(lengths.begin() + s, lengths.begin() + s + k, v);
					s += k;
				}
			}
			return Code::FromLengths(lengths, out);
		}

		std::uint32_t PrefixValue(std::uint32_t prefix, BitReader& r)
		{
			if (prefix < 4) {
				return prefix + 1;
			}
			std::uint32_t extra = (prefix - 2) >> 1;
			std::uint32_t offset = (2 + (prefix & 1)) << extra;
			return offset + r.Bits(extra) + 1;
		}

		std::uint32_t Add(std::uint32_t a, std::uint32_t b)
		{
			std::uint32_t ag = ((a & 0xFF00FF00u) + (b & 0xFF00FF00u)) & 0xFF00FF00u;
			std::uint32_t rb = ((a & 0x00FF00FFu) + (b & 0x00FF00FFu)) & 0x00FF00FFu;
			return ag | rb;
		}

		std::uint32_t Avg(std::uint32_t a, std::uint32_t b)
		{
			return (((a ^ b) & 0xFEFEFEFEu) >> 1) + (a & b);
		}

		std::int32_t Ch(std::uint32_t p, std::uint32_t s)
		{
			return (std::int32_t)((p >> s) & 255);
		}

		std::uint32_t Predict(std::uint32_t mode, std::uint32_t l, std::uint32_t t, std::uint32_t tr, std::uint32_t tl)
		{
			static const std::uint32_t Shifts[4] = { 24, 16, 8, 0 };
			switch (mode) {
				case 0: return 0xFF000000u;
				case 1: return l;
				case 2: return t;
				case 3: return tr;
				case 4: return tl;
				case 5: return Avg(Avg(l, tr), t);
				case 6: return Avg(l, tl);
				case 7: return Avg(l, t);
				case 8: return Avg(tl, t);
				case 9: return Avg(t, tr);
				case 10: return Avg(Avg(l, tl), Avg(t, tr));
				case 11: {
					std::int32_t pl = 0, pt = 0;
					for (std::uint32_t s : Shifts) {
						std::int32_t p = Ch(l, s) + Ch(t, s) - Ch(tl, s);
						pl += std::abs(p - Ch(l, s));
						pt += std::abs(p - Ch(t, s));
					}
					return (pl < pt ? l : t);
				}
				case 12: {
					std::uint32_t v = 0;
					for (std::uint32_t s : Shifts) {
						v |= (std::uint32_t)std::clamp(Ch(l, s) + Ch(t, s) - Ch(tl, s), 0, 255) << s;
					}
					return v;
				}
				case 13: {
					std::uint32_t a = Avg(l, t), v = 0;
					for (std::uint32_t s : Shifts) {
						v |= (std::uint32_t)std::clamp(Ch(a, s) + (Ch(a, s) - Ch(tl, s)) / 2, 0, 255) << s;
					}
					return v;
				}
				default: return 0xFF000000u;
			}
		}

		std::uint32_t DivCeil(std::uint32_t a, std::uint32_t b)
		{
			return (a + b - 1) / b;
		}

		struct Transform
		{
			// 0 predictor, 1 colour, 2 subtract green, 3 indexing
			std::uint32_t Type, Bits, XSize;
			std::vector<std::uint32_t> Data;
		};

		struct Group
		{
			Code Codes[5];
		};

		bool DecodeImage(BitReader& r, std::uint32_t w, std::uint32_t h, bool top, std::vector<std::uint32_t>& out)
		{
			std::vector<Transform> transforms;
			std::uint32_t xsize = w;
			if (top) {
				std::uint32_t seen = 0;
				while (r.Bits(1) == 1) {
					std::uint32_t ty = r.Bits(2);
					if ((seen & (1u << ty)) != 0) {
						return false;
					}
					seen |= 1u << ty;
					if (ty == 0 || ty == 1) {
						std::uint32_t bits = r.Bits(3) + 2;
						std::vector<std::uint32_t> sub;
						if (!DecodeImage(r, DivCeil(xsize, 1u << bits), DivCeil(h, 1u << bits), false, sub)) {
							return false;
						}
						transforms.push_back({ ty, bits, xsize, std::move(sub) });
					} else if (ty == 2) {
						transforms.push_back({ 2, 0, 0, {} });
					} else {
						std::uint32_t n = r.Bits(8) + 1;
						std::vector<std::uint32_t> table;
						if (!DecodeImage(r, n, 1, false, table)) {
							return false;
						}
						for (std::size_t i = 1; i < table.size(); i++) {
							table[i] = Add(table[i], table[i - 1]);
						}
						std::uint32_t bits = (n <= 2 ? 3 : n <= 4 ? 2 : n <= 16 ? 1 : 0);
						transforms.push_back({ 3, bits, xsize, std::move(table) });
						xsize = DivCeil(xsize, 1u << bits);
					}
					if (r.Eos) {
						return false;
					}
				}
			}
			std::uint32_t cacheBits = 0;
			if (r.Bits(1) == 1) {
				cacheBits = r.Bits(4);
				if (cacheBits < 1 || cacheBits > 11) {
					return false;
				}
			}
			std::uint32_t metaBits = 0;
			std::vector<std::uint32_t> meta;
			std::size_t groups = 1;
			if (top && r.Bits(1) == 1) {
				metaBits = r.Bits(3) + 2;
				if (!DecodeImage(r, DivCeil(xsize, 1u << metaBits), DivCeil(h, 1u << metaBits), false, meta)) {
					return false;
				}
				for (auto& m : meta) {
					m = (m >> 8) & 0xFFFF;
					groups = std::max(groups, (std::size_t)m + 1);
				}
			}
			std::size_t cacheSize = (cacheBits > 0 ? (std::size_t)1 << cacheBits : 0);
			std::vector<Group> gs(groups);
			static const std::size_t Alphabets[5] = { 0, 256, 256, 256, 40 };
			for (auto& g : gs) {
				for (std::int32_t k = 0; k < 5; k++) {
					if (!ReadCode(r, k == 0 ? 256 + 24 + cacheSize : Alphabets[k], g.Codes[k])) {
						return false;
					}
				}
				if (r.Eos) {
					return false;
				}
			}
			std::size_t total = (std::size_t)xsize * h;
			std::vector<std::uint32_t> px(total, 0), cache(cacheSize, 0);
			auto insert = [&](std::uint32_t p) {
				if (cacheBits > 0) {
					cache[(0x1E35A7BDu * p) >> (32 - cacheBits)] = p;
				}
			};
			std::size_t i = 0;
			std::uint32_t mw = DivCeil(xsize, 1u << metaBits);
			while (i < total) {
				std::uint32_t x = (std::uint32_t)(i % xsize), y = (std::uint32_t)(i / xsize);
				const Group& g = (meta.empty() ? gs[0] : gs[meta[(std::size_t)(y >> metaBits) * mw + (x >> metaBits)]]);
				std::uint32_t s = g.Codes[0].Read(r);
				if (r.Eos) {
					return false;
				}
				if (s < 256) {
					std::uint32_t red = g.Codes[1].Read(r), blue = g.Codes[2].Read(r), alpha = g.Codes[3].Read(r);
					std::uint32_t p = alpha << 24 | red << 16 | s << 8 | blue;
					px[i++] = p;
					insert(p);
				} else if (s < 256 + 24) {
					std::size_t len = PrefixValue(s - 256, r);
					std::uint32_t dc = PrefixValue(g.Codes[4].Read(r), r);
					std::int64_t dist;
					if (dc > 120) {
						dist = dc - 120;
					} else {
						std::int64_t v = CODE_TO_PLANE[dc - 1];
						std::int64_t yo = v >> 4, xo = 8 - (v & 15);
						dist = std::max<std::int64_t>(yo * xsize + xo, 1);
					}
					if ((std::size_t)dist > i || i + len > total) {
						return false;
					}
					for (std::size_t k = 0; k < len; k++) {
						std::uint32_t p = px[i + k - (std::size_t)dist];
						px[i + k] = p;
						insert(p);
					}
					i += len;
				} else {
					std::size_t k = s - 280;
					if (k >= cache.size()) {
						return false;
					}
					std::uint32_t p = cache[k];
					px[i++] = p;
					insert(p);
				}
			}
			for (auto t = transforms.rbegin(); t != transforms.rend(); ++t) {
				if (t->Type == 2) {
					for (auto& p : px) {
						std::uint32_t g = (p >> 8) & 255;
						p = Add(p, g << 16 | g);
					}
				} else if (t->Type == 0) {
					std::size_t tw = t->XSize, bw = DivCeil(t->XSize, 1u << t->Bits);
					for (std::size_t y = 0; y < h; y++) {
						for (std::size_t x = 0; x < tw; x++) {
							std::size_t at = y * tw + x;
							std::uint32_t pred;
							if (y == 0) {
								pred = (x == 0 ? 0xFF000000u : px[at - 1]);
							} else if (x == 0) {
								pred = px[at - tw];
							} else {
								std::uint32_t mode = (t->Data[(y >> t->Bits) * bw + (x >> t->Bits)] >> 8) & 15;
								pred = Predict(mode, px[at - 1], px[at - tw], px[at - tw + 1], px[at - tw - 1]);
							}
							px[at] = Add(px[at], pred);
						}
					}
				} else if (t->Type == 1) {
					std::size_t tw = t->XSize, bw = DivCeil(t->XSize, 1u << t->Bits);
					auto delta = [](std::uint32_t a, std::uint32_t c) { return ((std::int32_t)(std::int8_t)(std::uint8_t)a * (std::int32_t)(std::int8_t)(std::uint8_t)c) >> 5; };
					for (std::size_t at = 0; at < px.size(); at++) {
						std::size_t x = at % tw, y = at / tw;
						std::uint32_t e = t->Data[(y >> t->Bits) * bw + (x >> t->Bits)];
						std::uint32_t g2r = e & 255, g2b = (e >> 8) & 255, r2b = (e >> 16) & 255;
						std::uint32_t p = px[at], g = (p >> 8) & 255;
						std::int32_t red = ((std::int32_t)((p >> 16) & 255) + delta(g2r, g)) & 255;
						std::int32_t blue = (std::int32_t)(p & 255) + delta(g2b, g);
						blue += delta(r2b, (std::uint32_t)red);
						px[at] = (p & 0xFF00FF00u) | (std::uint32_t)red << 16 | (std::uint32_t)(blue & 255);
					}
				} else {
					std::size_t tw = t->XSize, packed = xsize;
					std::size_t per = (std::size_t)1 << t->Bits;
					std::uint32_t nb = 8 >> t->Bits;
					std::vector<std::uint32_t> o(tw * h, 0);
					for (std::size_t y = 0; y < h; y++) {
						for (std::size_t x = 0; x < tw; x++) {
							std::uint32_t g = (px[y * packed + x / per] >> 8) & 255;
							std::uint32_t idx = (g >> ((x % per) * nb)) & ((1u << nb) - 1);
							o[y * tw + x] = (idx < t->Data.size() ? t->Data[idx] : 0);
						}
					}
					px = std::move(o);
				}
			}
			out = std::move(px);
			return true;
		}
	}

	bool DecodeVp8lStream(const std::uint8_t* d, std::size_t n, std::uint32_t w, std::uint32_t h, std::vector<std::uint32_t>& argb)
	{
		BitReader r(d, n);
		return DecodeImage(r, w, h, true, argb);
	}

	bool DecodeVp8l(const std::uint8_t* d, std::size_t n, std::uint32_t& w, std::uint32_t& h, std::vector<std::uint32_t>& argb)
	{
		if (n < 5 || d[0] != 0x2F) {
			return false;
		}
		BitReader r(d + 1, n - 1);
		w = r.Bits(14) + 1;
		h = r.Bits(14) + 1;
		r.Bits(1);
		if (r.Bits(3) != 0 || !SizeOk(w, h)) {
			return false;
		}
		return DecodeImage(r, w, h, true, argb);
	}

	// --- the lossless encoder: literals and copies from the left or above, one group of codes ---

	namespace
	{
		struct BitWriter
		{
			std::vector<std::uint8_t> Out;
			std::uint64_t Acc = 0;
			std::uint32_t N = 0;

			void Put(std::uint32_t v, std::uint32_t n)
			{
				Acc |= ((std::uint64_t)v & ((1ull << n) - 1)) << N;
				N += n;
				while (N >= 8) {
					Out.push_back((std::uint8_t)Acc);
					Acc >>= 8;
					N -= 8;
				}
			}

			void PutCode(std::uint32_t code, std::uint8_t len)
			{
				for (std::int32_t i = (std::int32_t)len - 1; i >= 0; i--) {
					Put((code >> i) & 1, 1);
				}
			}

			std::vector<std::uint8_t> Finish()
			{
				if (N > 0) {
					Out.push_back((std::uint8_t)Acc);
				}
				return std::move(Out);
			}
		};

		/** @brief Huffman code lengths of the counts, none over the limit (the counts halved until so) */
		std::vector<std::uint8_t> LengthsFor(const std::vector<std::uint32_t>& counts, std::uint8_t limit)
		{
			std::vector<std::uint64_t> c(counts.begin(), counts.end());
			while (true) {
				std::vector<std::size_t> used;
				for (std::size_t i = 0; i < c.size(); i++) {
					if (c[i] > 0) {
						used.push_back(i);
					}
				}
				std::vector<std::uint8_t> lengths(c.size(), 0);
				if (used.size() == 1) {
					lengths[used[0]] = 1;
					return lengths;
				}
				if (used.empty()) {
					return lengths;
				}
				struct Node { std::uint64_t Weight; std::size_t Order; std::vector<std::size_t> Syms; };
				std::vector<Node> nodes;
				for (std::size_t k = 0; k < used.size(); k++) {
					nodes.push_back({ c[used[k]], k, { used[k] } });
				}
				std::size_t order = nodes.size();
				while (nodes.size() > 1) {
					std::sort(nodes.begin(), nodes.end(), [](const Node& a, const Node& b) { return a.Weight != b.Weight ? a.Weight < b.Weight : a.Order < b.Order; });
					Node a = std::move(nodes[0]), b = std::move(nodes[1]);
					nodes.erase(nodes.begin(), nodes.begin() + 2);
					for (std::size_t s : a.Syms) lengths[s]++;
					for (std::size_t s : b.Syms) lengths[s]++;
					a.Syms.insert(a.Syms.end(), b.Syms.begin(), b.Syms.end());
					nodes.push_back({ a.Weight + b.Weight, order++, std::move(a.Syms) });
				}
				if (std::all_of(lengths.begin(), lengths.end(), [&](std::uint8_t l) { return l <= limit; })) {
					return lengths;
				}
				for (auto& v : c) {
					if (v > 0) {
						v = (v >> 1) | 1;
					}
				}
			}
		}

		std::vector<std::uint32_t> CodesFor(const std::vector<std::uint8_t>& lengths)
		{
			std::vector<std::uint32_t> codes(lengths.size(), 0);
			std::uint32_t code = 0;
			for (std::uint8_t l = 1; l <= 15; l++) {
				for (std::size_t i = 0; i < lengths.size(); i++) {
					if (lengths[i] == l) {
						codes[i] = code++;
					}
				}
				code <<= 1;
			}
			return codes;
		}

		/** @brief How many bits a symbol takes: none when the code has one symbol (the reader's rule) */
		std::uint8_t SymLen(const std::vector<std::uint8_t>& lengths, std::size_t s)
		{
			std::size_t used = (std::size_t)std::count_if(lengths.begin(), lengths.end(), [](std::uint8_t l) { return l > 0; });
			return (used <= 1 ? 0 : lengths[s]);
		}

		struct Table
		{
			std::vector<std::uint8_t> Lengths;
			std::vector<std::uint32_t> Codes;
		};

		Table WriteCode(BitWriter& w, const std::vector<std::uint32_t>& counts)
		{
			Table t;
			t.Lengths = LengthsFor(counts, 15);
			if (std::all_of(t.Lengths.begin(), t.Lengths.end(), [](std::uint8_t l) { return l == 0; })) {
				// the simple code of one symbol, 0
				w.Put(1, 1);
				w.Put(0, 1);
				w.Put(0, 1);
				w.Put(0, 1);
				t.Codes.assign(counts.size(), 0);
				return t;
			}
			w.Put(0, 1);
			std::vector<std::uint32_t> hist(19, 0);
			for (std::uint8_t l : t.Lengths) {
				hist[l]++;
			}
			std::vector<std::uint8_t> cl = LengthsFor(hist, 7);
			std::vector<std::uint32_t> clc = CodesFor(cl);
			w.Put(15, 4);
			for (std::size_t o : Order) {
				w.Put(cl[o], 3);
			}
			w.Put(0, 1);
			for (std::uint8_t l : t.Lengths) {
				w.PutCode(clc[l], SymLen(cl, l));
			}
			t.Codes = CodesFor(t.Lengths);
			return t;
		}

		/** @brief A length or distance as its prefix code, extra bits and their value */
		void PrefixOf(std::uint32_t v, std::uint32_t& prefix, std::uint32_t& extra, std::uint32_t& value)
		{
			std::uint32_t d = v - 1;
			if (d < 4) {
				prefix = d;
				extra = value = 0;
				return;
			}
			std::uint32_t hb = 31;
			while ((d >> hb) == 0) {
				hb--;
			}
			std::uint32_t second = (d >> (hb - 1)) & 1;
			extra = hb - 1;
			prefix = 2 * hb + second;
			value = d & ((1u << extra) - 1);
		}
	}

	std::vector<std::uint8_t> EncodeVp8l(std::uint32_t w, std::uint32_t h, const std::vector<std::uint32_t>& px)
	{
		struct Sym { bool Copy; std::uint32_t A, B; };
		std::size_t n = px.size();
		std::vector<Sym> syms;
		std::size_t i = 0;
		while (i < n) {
			auto run = [&](std::size_t dist) -> std::size_t {
				if (i < dist) {
					return 0;
				}
				std::size_t k = 0;
				while (i + k < n && k < 4096 && px[i + k] == px[i + k - dist]) {
					k++;
				}
				return k;
			};
			std::size_t left = run(1), up = run(w);
			if (std::max(left, up) >= 3) {
				std::size_t len = (left >= up ? left : up);
				syms.push_back({ true, (std::uint32_t)len, left >= up ? 2u : 1u });
				i += len;
			} else {
				syms.push_back({ false, px[i], 0 });
				i++;
			}
		}
		std::vector<std::uint32_t> counts[5] = { std::vector<std::uint32_t>(280, 0), std::vector<std::uint32_t>(256, 0), std::vector<std::uint32_t>(256, 0), std::vector<std::uint32_t>(256, 0), std::vector<std::uint32_t>(40, 0) };
		std::uint32_t pr, eb, ev;
		for (const Sym& s : syms) {
			if (!s.Copy) {
				counts[0][(s.A >> 8) & 255]++;
				counts[1][(s.A >> 16) & 255]++;
				counts[2][s.A & 255]++;
				counts[3][s.A >> 24]++;
			} else {
				PrefixOf(s.A, pr, eb, ev);
				counts[0][256 + pr]++;
				PrefixOf(s.B, pr, eb, ev);
				counts[4][pr]++;
			}
		}
		BitWriter bw;
		bw.Put(0x2F, 8);
		bw.Put(w - 1, 14);
		bw.Put(h - 1, 14);
		bw.Put(std::any_of(px.begin(), px.end(), [](std::uint32_t p) { return (p >> 24) != 255; }) ? 1 : 0, 1);
		bw.Put(0, 3);
		bw.Put(0, 1); // no transforms
		bw.Put(0, 1); // no colour cache
		bw.Put(0, 1); // one group of codes
		Table tables[5];
		for (std::int32_t k = 0; k < 5; k++) {
			tables[k] = WriteCode(bw, counts[k]);
		}
		auto sym = [&](std::int32_t t, std::size_t s) { bw.PutCode(tables[t].Codes[s], SymLen(tables[t].Lengths, s)); };
		for (const Sym& s : syms) {
			if (!s.Copy) {
				sym(0, (s.A >> 8) & 255);
				sym(1, (s.A >> 16) & 255);
				sym(2, s.A & 255);
				sym(3, s.A >> 24);
			} else {
				PrefixOf(s.A, pr, eb, ev);
				sym(0, 256 + pr);
				bw.Put(ev, eb);
				PrefixOf(s.B, pr, eb, ev);
				sym(4, pr);
				bw.Put(ev, eb);
			}
		}
		return bw.Finish();
	}

	// --- the container ---

	namespace
	{
		struct Chunk
		{
			const std::uint8_t* Name;
			const std::uint8_t* Body;
			std::size_t Size;
		};

		std::uint32_t Le24(const std::uint8_t* d)
		{
			return d[0] | (std::uint32_t)d[1] << 8 | (std::uint32_t)d[2] << 16;
		}

		std::vector<Chunk> Chunks(const std::uint8_t* d, std::size_t n)
		{
			std::vector<Chunk> out;
			std::size_t at = 0;
			while (at + 8 <= n) {
				std::size_t len = d[at + 4] | (std::size_t)d[at + 5] << 8 | (std::size_t)d[at + 6] << 16 | (std::size_t)d[at + 7] << 24;
				std::size_t end = std::min(at + 8 + len, n);
				if (end < at + 8) {
					end = n;
				}
				out.push_back({ d + at, d + at + 8, end - at - 8 });
				at = end + (len & 1);
			}
			return out;
		}

		std::uint32_t FromArgb(std::uint32_t p)
		{
			return ((p >> 16) & 255) | (p & 0xFF00) | (p & 255) << 16 | (p & 0xFF000000u);
		}

		bool AlphaPlane(const std::uint8_t* d, std::size_t n, std::uint32_t w, std::uint32_t h, std::vector<std::uint8_t>& a)
		{
			if (n < 1) {
				return false;
			}
			std::uint8_t head = d[0];
			std::size_t wn = w, hn = h;
			if ((head & 3) == 0) {
				if (n < 1 + wn * hn) {
					return false;
				}
				a.assign(d + 1, d + 1 + wn * hn);
			} else if ((head & 3) == 1) {
				std::vector<std::uint32_t> p;
				if (!DecodeVp8lStream(d + 1, n - 1, w, h, p)) {
					return false;
				}
				a.resize(p.size());
				for (std::size_t i = 0; i < p.size(); i++) {
					a[i] = (std::uint8_t)(p[i] >> 8);
				}
			} else {
				return false;
			}
			std::uint8_t filter = (head >> 2) & 3;
			if (filter != 0) {
				for (std::size_t y = 0; y < hn; y++) {
					for (std::size_t x = 0; x < wn; x++) {
						if (x == 0 && y == 0) {
							continue;
						}
						std::size_t at = y * wn + x;
						std::int32_t left = (x > 0 ? a[at - 1] : 0), up = (y > 0 ? a[at - wn] : 0), pred;
						if (y == 0) {
							pred = left;
						} else if (x == 0) {
							pred = up;
						} else if (filter == 1) {
							pred = left;
						} else if (filter == 2) {
							pred = up;
						} else {
							pred = std::clamp(left + up - (std::int32_t)a[at - wn - 1], 0, 255);
						}
						a[at] = (std::uint8_t)(a[at] + pred);
					}
				}
			}
			return true;
		}

		bool Frame(const std::vector<Chunk>& list, Image& img)
		{
			const Chunk* alpha = nullptr;
			for (const Chunk& c : list) {
				if (std::memcmp(c.Name, "ALPH", 4) == 0) {
					alpha = &c;
				} else if (std::memcmp(c.Name, "VP8L", 4) == 0) {
					std::uint32_t w, h;
					std::vector<std::uint32_t> px;
					if (!DecodeVp8l(c.Body, c.Size, w, h, px)) {
						return false;
					}
					img = Image(w, h, false);
					for (std::size_t i = 0; i < px.size(); i++) {
						img.Px[i] = FromArgb(px[i]);
					}
					return true;
				} else if (std::memcmp(c.Name, "VP8 ", 4) == 0) {
					std::uint32_t w, h;
					std::vector<std::uint32_t> px;
					if (!DecodeVp8(c.Body, c.Size, w, h, px)) {
						return false;
					}
					if (alpha != nullptr) {
						std::vector<std::uint8_t> a;
						if (!AlphaPlane(alpha->Body, alpha->Size, w, h, a)) {
							return false;
						}
						for (std::size_t i = 0; i < px.size() && i < a.size(); i++) {
							px[i] = (px[i] & 0x00FFFFFFu) | (std::uint32_t)a[i] << 24;
						}
					}
					img = Image(w, h, false);
					img.Px = std::move(px);
					return true;
				}
			}
			return false;
		}
	}

	bool DecodeWebP(const std::uint8_t* d, std::size_t n, Animation& out)
	{
		if (n < 12) {
			return false;
		}
		std::vector<Chunk> list = Chunks(d + 12, n - 12);
		if (list.empty()) {
			return false;
		}
		auto still = [&]() {
			Image i;
			if (!Frame(list, i)) {
				return false;
			}
			out.Frames.push_back(std::move(i));
			out.DelaysMs.push_back(100);
			return true;
		};
		if (std::memcmp(list[0].Name, "VP8X", 4) != 0) {
			return still();
		}
		const std::uint8_t* body = list[0].Body;
		if (list[0].Size < 10) {
			return false;
		}
		std::uint32_t cw = Le24(body + 4) + 1, ch = Le24(body + 7) + 1;
		if ((body[0] & 2) == 0) {
			return still();
		}
		if (!SizeOk(cw, ch)) {
			return false;
		}
		Image canvas(cw, ch, false);
		std::uint64_t total = 0;
		for (const Chunk& c : list) {
			if (std::memcmp(c.Name, "ANMF", 4) != 0 || c.Size < 16) {
				continue;
			}
			const std::uint8_t* f = c.Body;
			std::uint32_t x = Le24(f) * 2, y = Le24(f + 3) * 2, w = Le24(f + 6) + 1, h = Le24(f + 9) + 1;
			std::uint32_t duration = Le24(f + 12);
			std::uint8_t flags = f[15];
			Image img;
			if (!Frame(Chunks(f + 16, c.Size - 16), img) || img.W != w || img.H != h) {
				return false;
			}
			Blit(canvas, img, x, y, (flags & 2) == 0);
			total += canvas.Px.size();
			if (total > MaxTotalPixels) {
				return false;
			}
			out.Frames.push_back(canvas);
			out.DelaysMs.push_back(duration);
			if ((flags & 1) != 0) {
				Clear(canvas, x, y, w, h);
			}
		}
		return !out.Frames.empty();
	}

	static void RiffChunk(std::vector<std::uint8_t>& out, const char* name, const std::vector<std::uint8_t>& body)
	{
		out.insert(out.end(), name, name + 4);
		std::uint32_t n = (std::uint32_t)body.size();
		out.insert(out.end(), { (std::uint8_t)n, (std::uint8_t)(n >> 8), (std::uint8_t)(n >> 16), (std::uint8_t)(n >> 24) });
		out.insert(out.end(), body.begin(), body.end());
		if ((n & 1) != 0) {
			out.push_back(0);
		}
	}

	static void Put24(std::vector<std::uint8_t>& out, std::uint32_t v)
	{
		out.insert(out.end(), { (std::uint8_t)v, (std::uint8_t)(v >> 8), (std::uint8_t)(v >> 16) });
	}

	std::vector<std::uint8_t> EncodeWebP(const Frames& f)
	{
		auto argbOf = [&](const std::vector<std::uint8_t>& px) {
			std::vector<std::uint32_t> p = RgbaOf(px, f.Palette);
			for (auto& v : p) {
				v = FromArgb(v);
			}
			return p;
		};
		const auto& list = *f.List;
		std::vector<std::uint8_t> body = { 'W', 'E', 'B', 'P' };
		if (list.size() <= 1) {
			std::vector<std::uint32_t> px;
			if (!list.empty()) {
				px = argbOf(list[0]);
			}
			RiffChunk(body, "VP8L", EncodeVp8l(f.W, f.H, px));
		} else {
			std::vector<std::uint8_t> vp8x = { 0x12, 0, 0, 0 };
			Put24(vp8x, f.W - 1);
			Put24(vp8x, f.H - 1);
			RiffChunk(body, "VP8X", vp8x);
			RiffChunk(body, "ANIM", { 0, 0, 0, 0, 0, 0 });
			std::uint32_t ms = (f.Fps > 0 ? std::max<std::uint32_t>(1000 / (std::uint32_t)f.Fps, 1) : 100);
			for (const auto& px : list) {
				std::vector<std::uint8_t> anmf(6, 0);
				Put24(anmf, f.W - 1);
				Put24(anmf, f.H - 1);
				Put24(anmf, ms);
				anmf.push_back(2);
				RiffChunk(anmf, "VP8L", EncodeVp8l(f.W, f.H, argbOf(px)));
				RiffChunk(body, "ANMF", anmf);
			}
		}
		std::vector<std::uint8_t> out = { 'R', 'I', 'F', 'F' };
		std::uint32_t n = (std::uint32_t)body.size();
		out.insert(out.end(), { (std::uint8_t)n, (std::uint8_t)(n >> 8), (std::uint8_t)(n >> 16), (std::uint8_t)(n >> 24) });
		out.insert(out.end(), body.begin(), body.end());
		return out;
	}
}
