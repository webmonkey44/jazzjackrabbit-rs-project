// Extended: JPEG pictures (baseline and progressive, any sampling, grey, YCbCr, RGB, CMYK and YCCK), the twin of
// the Rust port's script/images/jpeg.rs: stb_image's integer IDCT, libjpeg's fancy upsampling of 2x1 and 2x2
#include "Images.h"

#include <algorithm>
#include <climits>
#include <cstring>

namespace Jazz2::Scripting::Images
{
	namespace
	{
		const std::uint8_t Zigzag[64] = {
			0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29,
			22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
		};

		struct Huffman
		{
			std::int32_t MaxCode[18] = {}, ValPtr[17] = {}, MinCode[17] = {};
			std::vector<std::uint8_t> Values;

			Huffman() {}
			Huffman(const std::uint8_t* counts, const std::uint8_t* values, std::size_t n) : Values(values, values + n)
			{
				std::int32_t code = 0, k = 0;
				for (std::int32_t l = 1; l <= 16; l++) {
					std::int32_t c = counts[l - 1];
					ValPtr[l] = k;
					MinCode[l] = code;
					code += c;
					k += c;
					MaxCode[l] = (c > 0 ? code - 1 : -1);
					code <<= 1;
				}
				MaxCode[17] = INT_MAX;
			}
		};

		struct Component
		{
			std::uint8_t Id = 0;
			std::uint32_t H = 0, V = 0;
			std::size_t Tq = 0;
			std::uint32_t Bw = 0, Bh = 0;
			std::vector<std::int32_t> Coef;
			std::int32_t Pred = 0;
			std::size_t Dc = 0, Ac = 0;
		};

		struct Bits
		{
			const std::uint8_t* D;
			std::size_t N, At;
			std::uint32_t Acc = 0, Count = 0;
			bool Failed = false;

			std::uint32_t Bit()
			{
				if (Count == 0) {
					std::uint8_t b = 0;
					if (At < N) {
						b = D[At];
						if (b == 0xFF) {
							if (At + 1 < N && D[At + 1] == 0) {
								At += 2;
							} else {
								b = 0;
							}
						} else {
							At++;
						}
					}
					Acc = b;
					Count = 8;
				}
				Count--;
				return (Acc >> Count) & 1;
			}

			std::uint32_t Get(std::uint32_t n)
			{
				std::uint32_t v = 0;
				for (std::uint32_t i = 0; i < n; i++) {
					v = v << 1 | Bit();
				}
				return v;
			}

			std::int32_t Extend(std::uint32_t s)
			{
				if (s == 0) {
					return 0;
				}
				std::int32_t v = (std::int32_t)Get(s);
				return (v < (1 << (s - 1)) ? v - (1 << s) + 1 : v);
			}

			/** @brief A symbol, or -1 for none */
			std::int32_t Decode(const Huffman& h)
			{
				std::int32_t code = 0;
				for (std::int32_t l = 1; l <= 16; l++) {
					code = code << 1 | (std::int32_t)Bit();
					if (code <= h.MaxCode[l]) {
						std::int64_t i = (std::int64_t)h.ValPtr[l] + code - h.MinCode[l];
						return (i >= 0 && (std::size_t)i < h.Values.size() ? h.Values[(std::size_t)i] : -1);
					}
				}
				return -1;
			}

			void Restart()
			{
				Count = 0;
				while (At + 1 < N && !(D[At] == 0xFF && D[At + 1] >= 0xD0 && D[At + 1] <= 0xD7)) {
					if (D[At] == 0xFF && D[At + 1] != 0 && D[At + 1] != 0xFF) {
						return;
					}
					At++;
				}
				if (At + 1 < N) {
					At += 2;
				}
			}
		};

		bool Be16(const std::uint8_t* d, std::size_t n, std::size_t at, std::size_t& v)
		{
			if (at + 2 > n) {
				return false;
			}
			v = (std::size_t)d[at] << 8 | d[at + 1];
			return true;
		}

		std::uint32_t Pack(std::int32_t r, std::int32_t g, std::int32_t b)
		{
			return (std::uint32_t)r | (std::uint32_t)g << 8 | (std::uint32_t)b << 16 | 0xFF000000u;
		}

		void Ycc(std::int32_t y, std::int32_t cb, std::int32_t cr, std::int32_t& r, std::int32_t& g, std::int32_t& b)
		{
			cb -= 128;
			cr -= 128;
			r = std::clamp(y + ((91881 * cr + 32768) >> 16), 0, 255);
			g = std::clamp(y - ((22554 * cb + 46802 * cr - 32768) >> 16), 0, 255);
			b = std::clamp(y + ((116130 * cb + 32768) >> 16), 0, 255);
		}

		std::vector<std::uint8_t> Upsample(const std::vector<std::uint8_t>& plane, std::size_t stride, std::size_t dw, std::size_t dh, std::uint32_t fx, std::uint32_t fy, std::size_t w, std::size_t h)
		{
			auto s = [&](std::size_t x, std::size_t y) { return (std::int32_t)plane[std::min(y, dh - 1) * stride + std::min(x, dw - 1)]; };
			std::vector<std::uint8_t> out(w * h);
			if (fx == 2 && fy == 1 && dw >= 2) {
				for (std::size_t y = 0; y < h; y++) {
					for (std::size_t x = 0; x < w; x++) {
						std::size_t i = x / 2;
						std::int32_t v;
						if (x % 2 == 0) {
							v = (i == 0 ? s(0, y) : (s(i, y) * 3 + s(i - 1, y) + 1) >> 2);
						} else {
							v = (i + 1 >= dw ? s(i, y) : (s(i, y) * 3 + s(i + 1, y) + 2) >> 2);
						}
						out[y * w + x] = (std::uint8_t)v;
					}
				}
			} else if (fx == 2 && fy == 2 && dw >= 2) {
				for (std::size_t y = 0; y < h; y++) {
					std::size_t i = y / 2, far = (y % 2 == 0 ? (i > 0 ? i - 1 : 0) : i + 1);
					auto col = [&](std::size_t x) { return s(x, i) * 3 + s(x, far); };
					for (std::size_t x = 0; x < w; x++) {
						std::size_t j = x / 2;
						std::int32_t v;
						if (x % 2 == 0) {
							v = (j == 0 ? (col(0) * 4 + 8) >> 4 : (col(j) * 3 + col(j - 1) + 8) >> 4);
						} else {
							v = (j + 1 >= dw ? (col(j) * 4 + 7) >> 4 : (col(j) * 3 + col(j + 1) + 7) >> 4);
						}
						out[y * w + x] = (std::uint8_t)v;
					}
				}
			} else {
				for (std::size_t y = 0; y < h; y++) {
					for (std::size_t x = 0; x < w; x++) {
						out[y * w + x] = (std::uint8_t)s(x / fx, y / fy);
					}
				}
			}
			return out;
		}

		bool RefineAc(Bits& bits, const Huffman& t, std::int32_t* blk, std::size_t ss, std::size_t se, std::uint8_t al, std::uint32_t& eobrun)
		{
			std::int32_t p1 = 1 << al, m1 = (std::int32_t)(~0u << al);
			std::size_t k = ss;
			auto refine = [&](std::int32_t& c) {
				if (bits.Bit() != 0 && (c & p1) == 0) {
					c += (c >= 0 ? p1 : m1);
				}
			};
			if (eobrun == 0) {
				while (k <= se) {
					std::int32_t rs = bits.Decode(t);
					if (rs < 0) {
						return false;
					}
					std::int32_t r = rs >> 4, s = rs & 15, val = 0;
					if (s != 0) {
						val = (bits.Bit() != 0 ? p1 : m1);
					} else if (r != 15) {
						eobrun = 1u << r;
						if (r > 0) {
							eobrun += bits.Get((std::uint32_t)r);
						}
						break;
					}
					while (k <= se) {
						std::int32_t& c = blk[Zigzag[k]];
						if (c != 0) {
							refine(c);
						} else {
							r--;
							if (r < 0) {
								break;
							}
						}
						k++;
					}
					if (val != 0 && k <= 63) {
						blk[Zigzag[k]] = val;
					}
					k++;
				}
			}
			if (eobrun > 0) {
				while (k <= se) {
					std::int32_t& c = blk[Zigzag[k]];
					if (c != 0) {
						refine(c);
					}
					k++;
				}
				eobrun--;
			}
			return true;
		}

		// stb_image's integer IDCT (12 fraction bits), in 64 bits
		struct Pass { std::int64_t X0, X1, X2, X3, T0, T1, T2, T3; };

		Pass IdctPass(const std::int64_t* s)
		{
			std::int64_t p1 = (s[2] + s[6]) * 2217;
			std::int64_t t2 = p1 + s[6] * -7567;
			std::int64_t t3 = p1 + s[2] * 3135;
			std::int64_t t0 = (s[0] + s[4]) * 4096;
			std::int64_t t1 = (s[0] - s[4]) * 4096;
			Pass o;
			o.X0 = t0 + t3; o.X3 = t0 - t3; o.X1 = t1 + t2; o.X2 = t1 - t2;
			t0 = s[7]; t1 = s[5]; t2 = s[3]; t3 = s[1];
			std::int64_t p3 = t0 + t2, p4 = t1 + t3;
			p1 = t0 + t3;
			std::int64_t p2 = t1 + t2;
			std::int64_t p5 = (p3 + p4) * 4816;
			t0 *= 1223;
			t1 *= 8410;
			t2 *= 12586;
			t3 *= 6149;
			p1 = p5 + p1 * -3685;
			p2 = p5 + p2 * -10497;
			p3 = p3 * -8034;
			p4 = p4 * -1597;
			t3 += p1 + p4;
			t2 += p2 + p3;
			t1 += p2 + p4;
			t0 += p1 + p3;
			o.T0 = t0; o.T1 = t1; o.T2 = t2; o.T3 = t3;
			return o;
		}

		void Idct(const std::int64_t* blk, std::uint8_t* out, std::size_t stride)
		{
			std::int64_t v[64];
			for (std::int32_t i = 0; i < 8; i++) {
				std::int64_t col[8];
				bool zero = true;
				for (std::int32_t r = 0; r < 8; r++) {
					col[r] = blk[r * 8 + i];
					if (r > 0 && col[r] != 0) {
						zero = false;
					}
				}
				if (zero) {
					for (std::int32_t r = 0; r < 8; r++) {
						v[r * 8 + i] = col[0] * 4;
					}
					continue;
				}
				Pass p = IdctPass(col);
				std::int64_t x0 = p.X0 + 512, x1 = p.X1 + 512, x2 = p.X2 + 512, x3 = p.X3 + 512;
				std::int64_t o[8] = { (x0 + p.T3) >> 10, (x1 + p.T2) >> 10, (x2 + p.T1) >> 10, (x3 + p.T0) >> 10, (x3 - p.T0) >> 10, (x2 - p.T1) >> 10, (x1 - p.T2) >> 10, (x0 - p.T3) >> 10 };
				for (std::int32_t r = 0; r < 8; r++) {
					v[r * 8 + i] = o[r];
				}
			}
			for (std::int32_t r = 0; r < 8; r++) {
				Pass p = IdctPass(&v[r * 8]);
				const std::int64_t add = 65536 + (128 << 17);
				std::int64_t x0 = p.X0 + add, x1 = p.X1 + add, x2 = p.X2 + add, x3 = p.X3 + add;
				std::int64_t o[8] = { (x0 + p.T3) >> 17, (x1 + p.T2) >> 17, (x2 + p.T1) >> 17, (x3 + p.T0) >> 17, (x3 - p.T0) >> 17, (x2 - p.T1) >> 17, (x1 - p.T2) >> 17, (x0 - p.T3) >> 17 };
				for (std::int32_t c = 0; c < 8; c++) {
					out[r * stride + c] = (std::uint8_t)std::clamp<std::int64_t>(o[c], 0, 255);
				}
			}
		}

		std::uint32_t DivCeil(std::uint32_t a, std::uint32_t b)
		{
			return (a + b - 1) / b;
		}

		struct Unit { std::size_t Ci; std::uint32_t X, Y; };
	}

	bool DecodeJpeg(const std::uint8_t* d, std::size_t n, Image& img)
	{
		std::int32_t q[4][64];
		for (auto& t : q) for (auto& v : t) v = 1;
		Huffman dcTables[4], acTables[4];
		std::vector<Component> comps;
		std::uint32_t w = 0, h = 0, hmax = 1, vmax = 1, mcusX = 0, mcusY = 0;
		bool progressive = false;
		std::size_t restart = 0;
		std::int32_t adobe = -1;
		std::uint32_t eobrun = 0;
		std::size_t at = 2;
		while (true) {
			while (at < n && d[at] != 0xFF) at++;
			while (at < n && d[at] == 0xFF) at++;
			if (at >= n) {
				return false;
			}
			std::uint8_t m = d[at++];
			if (m == 0xD9) {
				break;
			}
			if ((m >= 0xD0 && m <= 0xD7) || m == 0x01 || m == 0) {
				continue;
			}
			std::size_t len;
			if (!Be16(d, n, at, len) || len < 2 || at + len > n) {
				return false;
			}
			const std::uint8_t* seg = d + at + 2;
			std::size_t segN = len - 2, next = at + len;
			if (m == 0xDB) {
				std::size_t p = 0;
				while (p < segN) {
					std::uint8_t pq = seg[p] >> 4;
					std::size_t tq = seg[p] & 3;
					p++;
					for (std::size_t k = 0; k < 64; k++) {
						std::size_t v;
						if (pq == 0) {
							if (p + k >= segN) return false;
							v = seg[p + k];
						} else if (!Be16(seg, segN, p + k * 2, v)) {
							return false;
						}
						q[tq][Zigzag[k]] = (std::int32_t)v;
					}
					p += (pq == 0 ? 64 : 128);
				}
			} else if (m == 0xC4) {
				std::size_t p = 0;
				while (p + 17 <= segN) {
					std::uint8_t cls = seg[p] >> 4;
					std::size_t th = seg[p] & 3;
					const std::uint8_t* counts = seg + p + 1;
					std::size_t k = 0;
					for (std::int32_t i = 0; i < 16; i++) k += counts[i];
					if (p + 17 + k > segN) {
						return false;
					}
					Huffman t(counts, seg + p + 17, k);
					(cls == 0 ? dcTables[th] : acTables[th]) = std::move(t);
					p += 17 + k;
				}
			} else if (m == 0xDD) {
				if (!Be16(seg, segN, 0, restart)) {
					return false;
				}
			} else if (m == 0xEE && segN >= 12 && std::memcmp(seg, "Adobe", 5) == 0) {
				adobe = seg[11];
			} else if (m == 0xC0 || m == 0xC1 || m == 0xC2) {
				progressive = (m == 0xC2);
				std::size_t hh, ww;
				if (segN < 6 || seg[0] != 8 || !Be16(seg, segN, 1, hh) || !Be16(seg, segN, 3, ww)) {
					return false;
				}
				h = (std::uint32_t)hh;
				w = (std::uint32_t)ww;
				std::size_t cn = seg[5];
				if (!SizeOk(w, h) || !(cn == 1 || cn == 3 || cn == 4)) {
					return false;
				}
				for (std::size_t i = 0; i < cn; i++) {
					if (9 + i * 3 > segN) {
						return false;
					}
					const std::uint8_t* c = seg + 6 + i * 3;
					std::uint32_t ch = c[1] >> 4, cv = c[1] & 15;
					if (ch < 1 || ch > 4 || cv < 1 || cv > 4) {
						return false;
					}
					Component comp;
					comp.Id = c[0];
					comp.H = ch;
					comp.V = cv;
					comp.Tq = c[2] & 3;
					comps.push_back(std::move(comp));
				}
				hmax = vmax = 0;
				for (const auto& c : comps) {
					hmax = std::max(hmax, c.H);
					vmax = std::max(vmax, c.V);
				}
				mcusX = DivCeil(w, 8 * hmax);
				mcusY = DivCeil(h, 8 * vmax);
				for (auto& c : comps) {
					c.Bw = mcusX * c.H;
					c.Bh = mcusY * c.V;
					c.Coef.assign((std::size_t)c.Bw * c.Bh * 64, 0);
				}
			} else if (m == 0xC3 || (m >= 0xC5 && m <= 0xC7) || (m >= 0xC9 && m <= 0xCB) || (m >= 0xCD && m <= 0xCF)) {
				return false;
			} else if (m == 0xDA) {
				if (comps.empty() || segN < 1) {
					return false;
				}
				std::size_t sn = seg[0];
				std::vector<std::size_t> sc;
				for (std::size_t i = 0; i < sn; i++) {
					if (2 + i * 2 >= segN) {
						return false;
					}
					std::uint8_t id = seg[1 + i * 2], t = seg[2 + i * 2];
					std::size_t ci = 0;
					while (ci < comps.size() && comps[ci].Id != id) ci++;
					if (ci == comps.size()) {
						return false;
					}
					comps[ci].Dc = (t >> 4) & 3;
					comps[ci].Ac = t & 3;
					sc.push_back(ci);
				}
				std::size_t p = 1 + sn * 2;
				if (p + 2 >= segN) {
					return false;
				}
				std::size_t ss = seg[p], se = std::min<std::size_t>(seg[p + 1], 63);
				std::uint8_t ah = seg[p + 2] >> 4, al = seg[p + 2] & 15;
				Bits bits = { d, n, next };
				for (auto& c : comps) {
					c.Pred = 0;
				}
				eobrun = 0;
				std::vector<std::vector<Unit>> units;
				if (sc.size() == 1) {
					const Component& c = comps[sc[0]];
					std::uint32_t cw = DivCeil(DivCeil(w * c.H, hmax), 8), chh = DivCeil(DivCeil(h * c.V, vmax), 8);
					for (std::uint32_t y = 0; y < chh; y++) {
						for (std::uint32_t x = 0; x < cw; x++) {
							units.push_back({ { sc[0], x, y } });
						}
					}
				} else {
					for (std::uint32_t my = 0; my < mcusY; my++) {
						for (std::uint32_t mx = 0; mx < mcusX; mx++) {
							std::vector<Unit> u;
							for (std::size_t ci : sc) {
								const Component& c = comps[ci];
								for (std::uint32_t v = 0; v < c.V; v++) {
									for (std::uint32_t uu = 0; uu < c.H; uu++) {
										u.push_back({ ci, mx * c.H + uu, my * c.V + v });
									}
								}
							}
							units.push_back(std::move(u));
						}
					}
				}
				for (std::size_t i = 0; i < units.size(); i++) {
					if (restart > 0 && i > 0 && i % restart == 0) {
						bits.Restart();
						for (auto& c : comps) {
							c.Pred = 0;
						}
						eobrun = 0;
					}
					for (const Unit& un : units[i]) {
						Component& c = comps[un.Ci];
						std::int32_t* blk = &c.Coef[((std::size_t)un.Y * c.Bw + un.X) * 64];
						if (!progressive) {
							std::int32_t s = bits.Decode(dcTables[c.Dc]);
							if (s < 0) {
								return false;
							}
							c.Pred += bits.Extend((std::uint32_t)s);
							blk[0] = c.Pred;
							std::size_t k = 1;
							while (k < 64) {
								std::int32_t rs = bits.Decode(acTables[c.Ac]);
								if (rs < 0) {
									return false;
								}
								std::size_t r = (std::size_t)(rs >> 4);
								std::uint32_t sz = rs & 15;
								if (sz == 0) {
									if (r != 15) {
										break;
									}
									k += 16;
									continue;
								}
								k += r;
								if (k > 63) {
									break;
								}
								blk[Zigzag[k]] = bits.Extend(sz);
								k++;
							}
						} else if (ss == 0) {
							if (ah == 0) {
								std::int32_t s = bits.Decode(dcTables[c.Dc]);
								if (s < 0) {
									return false;
								}
								c.Pred += bits.Extend((std::uint32_t)s);
								blk[0] = (std::int32_t)((std::uint32_t)c.Pred << al);
							} else if (bits.Bit() != 0) {
								blk[0] |= 1 << al;
							}
						} else if (ah == 0) {
							if (eobrun > 0) {
								eobrun--;
								continue;
							}
							std::size_t k = ss;
							while (k <= se) {
								std::int32_t rs = bits.Decode(acTables[c.Ac]);
								if (rs < 0) {
									return false;
								}
								std::uint32_t r = (std::uint32_t)(rs >> 4), sz = rs & 15;
								if (sz == 0) {
									if (r < 15) {
										eobrun = (1u << r) - 1;
										if (r > 0) {
											eobrun += bits.Get(r);
										}
										break;
									}
									k += 16;
									continue;
								}
								k += r;
								if (k > 63) {
									break;
								}
								blk[Zigzag[k]] = (std::int32_t)((std::uint32_t)bits.Extend(sz) << al);
								k++;
							}
						} else if (!RefineAc(bits, acTables[c.Ac], blk, ss, se, al, eobrun)) {
							return false;
						}
					}
				}
				at = bits.At;
				continue;
			}
			at = next;
		}
		if (comps.empty()) {
			return false;
		}
		std::vector<std::vector<std::uint8_t>> full;
		for (const Component& c : comps) {
			std::size_t pw = (std::size_t)c.Bw * 8;
			std::vector<std::uint8_t> plane(pw * c.Bh * 8, 0);
			for (std::uint32_t by = 0; by < c.Bh; by++) {
				for (std::uint32_t bx = 0; bx < c.Bw; bx++) {
					std::size_t base = ((std::size_t)by * c.Bw + bx) * 64;
					std::int64_t blk[64];
					for (std::size_t k = 0; k < 64; k++) {
						std::int32_t v = (std::int32_t)((std::uint32_t)c.Coef[base + k] * (std::uint32_t)q[c.Tq][k]);
						blk[k] = std::clamp(v, -32768, 32767);
					}
					Idct(blk, &plane[(std::size_t)by * 8 * pw + (std::size_t)bx * 8], pw);
				}
			}
			full.push_back(Upsample(plane, pw, DivCeil(w * c.H, hmax), DivCeil(h * c.V, vmax), hmax / c.H, vmax / c.V, w, h));
		}
		bool rgb = comps.size() == 3 && (adobe == 0 || (adobe < 0 && comps[0].Id == 'R' && comps[1].Id == 'G' && comps[2].Id == 'B'));
		img = Image(w, h, comps.size() == 1);
		for (std::size_t i = 0; i < (std::size_t)w * h; i++) {
			auto s = [&](std::size_t k) { return (std::int32_t)full[k][i]; };
			std::int32_t r, g, b;
			if (comps.size() == 1) {
				img.Px[i] = (std::uint32_t)s(0) | 0xFF000000u;
			} else if (comps.size() == 3 && rgb) {
				img.Px[i] = Pack(s(0), s(1), s(2));
			} else if (comps.size() == 3) {
				Ycc(s(0), s(1), s(2), r, g, b);
				img.Px[i] = Pack(r, g, b);
			} else {
				if (adobe == 2) {
					Ycc(s(0), s(1), s(2), r, g, b);
				} else {
					r = s(0); g = s(1); b = s(2);
				}
				std::int32_t k = s(3);
				img.Px[i] = Pack(r * k / 255, g * k / 255, b * k / 255);
			}
		}
		return true;
	}
}
