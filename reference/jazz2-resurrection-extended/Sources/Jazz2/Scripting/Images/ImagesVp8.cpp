// Extended: lossy WebP pictures (VP8 key frames) as libwebp decodes them, its fancy upsampling and YUV to RGB
// included; the twin of the Rust port's script/images/vp8.rs
#include "Images.h"
#include "Tables.h"

#include <algorithm>
#include <array>
#include <cstdlib>
#include <cstring>

namespace Jazz2::Scripting::Images
{
	namespace
	{
		const std::size_t Zigzag[16] = { 0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15 };
		const std::size_t Bands[17] = { 0, 1, 2, 3, 6, 4, 5, 6, 6, 6, 6, 6, 6, 6, 6, 7, 0 };
		const std::uint32_t Cat3[] = { 173, 148, 140, 0 };
		const std::uint32_t Cat4[] = { 176, 155, 140, 135, 0 };
		const std::uint32_t Cat5[] = { 180, 157, 141, 134, 130, 0 };
		const std::uint32_t Cat6[] = { 254, 254, 243, 230, 196, 177, 153, 140, 133, 130, 129, 0 };

		// libwebp's order of the modes
		enum : std::uint8_t { B_DC = 0, B_TM, B_VE, B_HE, B_RD, B_VR, B_LD, B_VL, B_HD, B_HU };

		struct BoolDecoder
		{
			const std::uint8_t* D = nullptr;
			std::size_t N = 0, At = 2;
			std::uint32_t Value = 0, Range = 255, Count = 0;

			BoolDecoder() {}
			BoolDecoder(const std::uint8_t* d, std::size_t n) : D(d), N(n)
			{
				Value = (std::uint32_t)(n > 0 ? d[0] : 0) << 8 | (n > 1 ? d[1] : 0);
			}

			std::uint32_t Get(std::uint32_t prob)
			{
				std::uint32_t split = 1 + (((Range - 1) * prob) >> 8);
				std::uint32_t big = split << 8, bit;
				if (Value >= big) {
					Range -= split;
					Value -= big;
					bit = 1;
				} else {
					Range = split;
					bit = 0;
				}
				while (Range < 128) {
					Value <<= 1;
					Range <<= 1;
					if (++Count == 8) {
						Count = 0;
						Value |= (At < N ? D[At] : 0);
						At++;
					}
				}
				return bit;
			}

			std::uint32_t Literal(std::uint32_t n)
			{
				std::uint32_t v = 0;
				for (std::uint32_t i = 0; i < n; i++) {
					v = v << 1 | Get(128);
				}
				return v;
			}

			std::int32_t Signed(std::uint32_t n)
			{
				std::int32_t v = (std::int32_t)Literal(n);
				return (Get(128) == 1 ? -v : v);
			}

			std::int32_t MaybeSigned(std::uint32_t n)
			{
				return (Get(128) == 1 ? Signed(n) : 0);
			}
		};

		struct Quant
		{
			std::int32_t Y1[2], Y2[2], Uv[2];
		};

		struct Filter
		{
			std::int32_t Limit = 0, ILevel = 0, Hev = 0;
			bool Inner = false;
		};

		std::uint32_t LargeValue(BoolDecoder& br, const std::uint8_t* p)
		{
			if (br.Get(p[3]) == 0) {
				return (br.Get(p[4]) == 0 ? 2 : 3 + br.Get(p[5]));
			}
			if (br.Get(p[6]) == 0) {
				if (br.Get(p[7]) == 0) {
					return 5 + br.Get(159);
				}
				std::uint32_t v = 7 + 2 * br.Get(165);
				return v + br.Get(145);
			}
			std::uint32_t bit1 = br.Get(p[8]);
			std::uint32_t bit0 = br.Get(p[9 + bit1]);
			std::uint32_t cat = 2 * bit1 + bit0;
			static const std::uint32_t* Tabs[4] = { Cat3, Cat4, Cat5, Cat6 };
			std::uint32_t v = 0;
			for (const std::uint32_t* t = Tabs[cat]; *t != 0; t++) {
				v += v + br.Get(*t);
			}
			return v + 3 + (8u << cat);
		}

		std::size_t CoeffsOf(BoolDecoder& br, const std::uint8_t* probs, std::size_t ty, std::size_t ctx, const std::int32_t dq[2], std::size_t first, std::int32_t* out)
		{
			auto pAt = [&](std::size_t n, std::size_t c) { return ((ty * 8 + Bands[n]) * 3 + c) * 11; };
			std::size_t n = first;
			std::size_t p = pAt(n, ctx);
			while (n < 16) {
				if (br.Get(probs[p]) == 0) {
					return n;
				}
				while (br.Get(probs[p + 1]) == 0) {
					if (++n == 16) {
						return 16;
					}
					p = pAt(n, 0);
				}
				std::uint32_t v;
				if (br.Get(probs[p + 2]) == 0) {
					v = 1;
					p = pAt(n + 1, 1);
				} else {
					v = LargeValue(br, probs + p);
					p = pAt(n + 1, 2);
				}
				std::int32_t s = (br.Get(128) == 1 ? -(std::int32_t)v : (std::int32_t)v);
				out[Zigzag[n]] = s * dq[n > 0 ? 1 : 0];
				n++;
			}
			return 16;
		}

		void Wht(const std::int32_t* in, std::int32_t* out)
		{
			std::int32_t tmp[16];
			for (std::int32_t i = 0; i < 4; i++) {
				std::int32_t a0 = in[i] + in[12 + i], a1 = in[4 + i] + in[8 + i], a2 = in[4 + i] - in[8 + i], a3 = in[i] - in[12 + i];
				tmp[i] = a0 + a1;
				tmp[8 + i] = a0 - a1;
				tmp[4 + i] = a3 + a2;
				tmp[12 + i] = a3 - a2;
			}
			for (std::int32_t i = 0; i < 4; i++) {
				std::int32_t dc = tmp[i * 4] + 3;
				std::int32_t a0 = dc + tmp[3 + i * 4], a1 = tmp[1 + i * 4] + tmp[2 + i * 4], a2 = tmp[1 + i * 4] - tmp[2 + i * 4], a3 = dc - tmp[3 + i * 4];
				out[i * 4] = (a0 + a1) >> 3;
				out[i * 4 + 1] = (a3 + a2) >> 3;
				out[i * 4 + 2] = (a0 - a1) >> 3;
				out[i * 4 + 3] = (a3 - a2) >> 3;
			}
		}

		std::int32_t Mul1(std::int32_t a) { return ((a * 20091) >> 16) + a; }
		std::int32_t Mul2(std::int32_t a) { return (a * 35468) >> 16; }

		void IdctAdd(const std::int32_t* c, std::uint8_t* blk)
		{
			std::int32_t t[16];
			for (std::int32_t i = 0; i < 4; i++) {
				std::int32_t a = c[i] + c[8 + i], b = c[i] - c[8 + i];
				std::int32_t cc = Mul2(c[4 + i]) - Mul1(c[12 + i]), d = Mul1(c[4 + i]) + Mul2(c[12 + i]);
				t[i * 4] = a + d;
				t[i * 4 + 1] = b + cc;
				t[i * 4 + 2] = b - cc;
				t[i * 4 + 3] = a - d;
			}
			for (std::int32_t i = 0; i < 4; i++) {
				std::int32_t dc = t[i] + 4;
				std::int32_t a = dc + t[8 + i], b = dc - t[8 + i];
				std::int32_t cc = Mul2(t[4 + i]) - Mul1(t[12 + i]), d = Mul1(t[4 + i]) + Mul2(t[12 + i]);
				std::int32_t v[4] = { a + d, b + cc, b - cc, a - d };
				for (std::int32_t x = 0; x < 4; x++) {
					std::int32_t at = i * 4 + x;
					blk[at] = (std::uint8_t)std::clamp(blk[at] + (v[x] >> 3), 0, 255);
				}
			}
		}

		void AddBlock(std::uint8_t* plane, std::size_t stride, std::size_t x, std::size_t y, const std::int32_t* c)
		{
			std::uint8_t blk[16];
			for (std::size_t r = 0; r < 4; r++) {
				std::memcpy(&blk[r * 4], &plane[(y + r) * stride + x], 4);
			}
			IdctAdd(c, blk);
			for (std::size_t r = 0; r < 4; r++) {
				std::memcpy(&plane[(y + r) * stride + x], &blk[r * 4], 4);
			}
		}

		void PredictBig(std::uint8_t* plane, std::size_t stride, std::size_t x0, std::size_t y0, std::size_t n, std::uint8_t mode)
		{
			std::int32_t top[16], left[16], st = 0, sl = 0;
			for (std::size_t i = 0; i < n; i++) {
				top[i] = (y0 == 0 ? 127 : plane[(y0 - 1) * stride + x0 + i]);
				left[i] = (x0 == 0 ? 129 : plane[(y0 + i) * stride + x0 - 1]);
				st += top[i];
				sl += left[i];
			}
			std::int32_t tl = (y0 == 0 ? 127 : x0 == 0 ? 129 : plane[(y0 - 1) * stride + x0 - 1]);
			std::int32_t shift = (n == 16 ? 4 : 3), ni = (std::int32_t)n;
			std::int32_t dc = (y0 > 0 && x0 > 0 ? (st + sl + ni) >> (shift + 1) : y0 > 0 ? (st + (ni >> 1)) >> shift : x0 > 0 ? (sl + (ni >> 1)) >> shift : 128);
			for (std::size_t r = 0; r < n; r++) {
				for (std::size_t c = 0; c < n; c++) {
					std::int32_t v;
					switch (mode) {
						case B_VE: v = top[c]; break;
						case B_HE: v = left[r]; break;
						case B_TM: v = std::clamp(left[r] + top[c] - tl, 0, 255); break;
						default: v = dc; break;
					}
					plane[(y0 + r) * stride + x0 + c] = (std::uint8_t)v;
				}
			}
		}

		std::uint8_t Avg3(std::int32_t a, std::int32_t b, std::int32_t c) { return (std::uint8_t)((a + 2 * b + c + 2) >> 2); }
		std::uint8_t Avg2(std::int32_t a, std::int32_t b) { return (std::uint8_t)((a + b + 1) >> 1); }

		void Predict4(std::uint8_t mode, const std::uint8_t* top, const std::uint8_t* left, std::uint8_t tl, std::uint8_t* out)
		{
			auto t = [&](std::int32_t i) { return (std::int32_t)top[i]; };
			auto l = [&](std::int32_t i) { return (std::int32_t)left[i]; };
			std::int32_t x = tl;
			auto set = [&](std::int32_t xx, std::int32_t yy, std::uint8_t v) { out[yy * 4 + xx] = v; };
			std::uint8_t v;
			switch (mode) {
				case B_VE: {
					std::uint8_t r[4] = { Avg3(x, t(0), t(1)), Avg3(t(0), t(1), t(2)), Avg3(t(1), t(2), t(3)), Avg3(t(2), t(3), t(4)) };
					for (std::int32_t yy = 0; yy < 4; yy++) for (std::int32_t xx = 0; xx < 4; xx++) set(xx, yy, r[xx]);
					break;
				}
				case B_HE: {
					std::uint8_t r[4] = { Avg3(x, l(0), l(1)), Avg3(l(0), l(1), l(2)), Avg3(l(1), l(2), l(3)), Avg3(l(2), l(3), l(3)) };
					for (std::int32_t yy = 0; yy < 4; yy++) for (std::int32_t xx = 0; xx < 4; xx++) set(xx, yy, r[yy]);
					break;
				}
				case B_DC: {
					std::int32_t s = 4;
					for (std::int32_t i = 0; i < 4; i++) s += t(i) + l(i);
					std::memset(out, (std::uint8_t)(s >> 3), 16);
					break;
				}
				case B_TM: {
					for (std::int32_t yy = 0; yy < 4; yy++) for (std::int32_t xx = 0; xx < 4; xx++) set(xx, yy, (std::uint8_t)std::clamp(l(yy) + t(xx) - x, 0, 255));
					break;
				}
				case B_RD: {
					std::int32_t i = l(0), j = l(1), k = l(2), ll = l(3), a = t(0), b = t(1), c = t(2), d = t(3);
					set(0, 3, Avg3(j, k, ll));
					v = Avg3(i, j, k); set(1, 3, v); set(0, 2, v);
					v = Avg3(x, i, j); set(2, 3, v); set(1, 2, v); set(0, 1, v);
					v = Avg3(a, x, i); set(3, 3, v); set(2, 2, v); set(1, 1, v); set(0, 0, v);
					v = Avg3(b, a, x); set(3, 2, v); set(2, 1, v); set(1, 0, v);
					v = Avg3(c, b, a); set(3, 1, v); set(2, 0, v);
					set(3, 0, Avg3(d, c, b));
					break;
				}
				case B_LD: {
					std::int32_t a = t(0), b = t(1), c = t(2), d = t(3), e = t(4), f = t(5), g = t(6), h = t(7);
					set(0, 0, Avg3(a, b, c));
					v = Avg3(b, c, d); set(1, 0, v); set(0, 1, v);
					v = Avg3(c, d, e); set(2, 0, v); set(1, 1, v); set(0, 2, v);
					v = Avg3(d, e, f); set(3, 0, v); set(2, 1, v); set(1, 2, v); set(0, 3, v);
					v = Avg3(e, f, g); set(3, 1, v); set(2, 2, v); set(1, 3, v);
					v = Avg3(f, g, h); set(3, 2, v); set(2, 3, v);
					set(3, 3, Avg3(g, h, h));
					break;
				}
				case B_VR: {
					std::int32_t i = l(0), j = l(1), k = l(2), a = t(0), b = t(1), c = t(2), d = t(3);
					v = Avg2(x, a); set(0, 0, v); set(1, 2, v);
					v = Avg2(a, b); set(1, 0, v); set(2, 2, v);
					v = Avg2(b, c); set(2, 0, v); set(3, 2, v);
					set(3, 0, Avg2(c, d));
					set(0, 3, Avg3(k, j, i));
					set(0, 2, Avg3(j, i, x));
					v = Avg3(i, x, a); set(0, 1, v); set(1, 3, v);
					v = Avg3(x, a, b); set(1, 1, v); set(2, 3, v);
					v = Avg3(a, b, c); set(2, 1, v); set(3, 3, v);
					set(3, 1, Avg3(b, c, d));
					break;
				}
				case B_VL: {
					std::int32_t a = t(0), b = t(1), c = t(2), d = t(3), e = t(4), f = t(5), g = t(6), h = t(7);
					set(0, 0, Avg2(a, b));
					v = Avg2(b, c); set(1, 0, v); set(0, 2, v);
					v = Avg2(c, d); set(2, 0, v); set(1, 2, v);
					v = Avg2(d, e); set(3, 0, v); set(2, 2, v);
					set(0, 1, Avg3(a, b, c));
					v = Avg3(b, c, d); set(1, 1, v); set(0, 3, v);
					v = Avg3(c, d, e); set(2, 1, v); set(1, 3, v);
					v = Avg3(d, e, f); set(3, 1, v); set(2, 3, v);
					set(3, 2, Avg3(e, f, g));
					set(3, 3, Avg3(f, g, h));
					break;
				}
				case B_HU: {
					std::int32_t i = l(0), j = l(1), k = l(2), ll = l(3);
					set(0, 0, Avg2(i, j));
					v = Avg2(j, k); set(2, 0, v); set(0, 1, v);
					v = Avg2(k, ll); set(2, 1, v); set(0, 2, v);
					set(1, 0, Avg3(i, j, k));
					v = Avg3(j, k, ll); set(3, 0, v); set(1, 1, v);
					v = Avg3(k, ll, ll); set(3, 1, v); set(1, 2, v);
					set(3, 2, (std::uint8_t)ll); set(2, 2, (std::uint8_t)ll); set(0, 3, (std::uint8_t)ll);
					set(1, 3, (std::uint8_t)ll); set(2, 3, (std::uint8_t)ll); set(3, 3, (std::uint8_t)ll);
					break;
				}
				default: {
					std::int32_t i = l(0), j = l(1), k = l(2), ll = l(3), a = t(0), b = t(1), c = t(2);
					v = Avg2(i, x); set(0, 0, v); set(2, 1, v);
					v = Avg2(j, i); set(0, 1, v); set(2, 2, v);
					v = Avg2(k, j); set(0, 2, v); set(2, 3, v);
					set(0, 3, Avg2(ll, k));
					set(3, 0, Avg3(a, b, c));
					set(2, 0, Avg3(x, a, b));
					v = Avg3(i, x, a); set(1, 0, v); set(3, 1, v);
					v = Avg3(j, i, x); set(1, 1, v); set(3, 2, v);
					v = Avg3(k, j, i); set(1, 2, v); set(3, 3, v);
					set(1, 3, Avg3(ll, k, j));
					break;
				}
			}
		}

		// --- the loop filters ---

		std::int32_t Sclip1(std::int32_t v) { return std::clamp(v, -128, 127); }
		std::int32_t Sclip2(std::int32_t v) { return std::clamp(v, -16, 15); }
		std::uint8_t Clip1(std::int32_t v) { return (std::uint8_t)std::clamp(v, 0, 255); }

		void Filter2(std::uint8_t* p, std::ptrdiff_t at, std::ptrdiff_t s)
		{
			std::int32_t p1 = p[at - 2 * s], p0 = p[at - s], q0 = p[at], q1 = p[at + s];
			std::int32_t a = 3 * (q0 - p0) + Sclip1(p1 - q1);
			std::int32_t a1 = Sclip2((a + 4) >> 3), a2 = Sclip2((a + 3) >> 3);
			p[at - s] = Clip1(p0 + a2);
			p[at] = Clip1(q0 - a1);
		}

		void Filter4(std::uint8_t* p, std::ptrdiff_t at, std::ptrdiff_t s)
		{
			std::int32_t p1 = p[at - 2 * s], p0 = p[at - s], q0 = p[at], q1 = p[at + s];
			std::int32_t a = 3 * (q0 - p0);
			std::int32_t a1 = Sclip2((a + 4) >> 3), a2 = Sclip2((a + 3) >> 3), a3 = (a1 + 1) >> 1;
			p[at - 2 * s] = Clip1(p1 + a3);
			p[at - s] = Clip1(p0 + a2);
			p[at] = Clip1(q0 - a1);
			p[at + s] = Clip1(q1 - a3);
		}

		void Filter6(std::uint8_t* p, std::ptrdiff_t at, std::ptrdiff_t s)
		{
			std::int32_t p2 = p[at - 3 * s], p1 = p[at - 2 * s], p0 = p[at - s], q0 = p[at], q1 = p[at + s], q2 = p[at + 2 * s];
			std::int32_t a = Sclip1(3 * (q0 - p0) + Sclip1(p1 - q1));
			std::int32_t a1 = (27 * a + 63) >> 7, a2 = (18 * a + 63) >> 7, a3 = (9 * a + 63) >> 7;
			p[at - 3 * s] = Clip1(p2 + a3);
			p[at - 2 * s] = Clip1(p1 + a2);
			p[at - s] = Clip1(p0 + a1);
			p[at] = Clip1(q0 - a1);
			p[at + s] = Clip1(q1 - a2);
			p[at + 2 * s] = Clip1(q2 - a3);
		}

		bool Hev(const std::uint8_t* p, std::ptrdiff_t at, std::ptrdiff_t s, std::int32_t t)
		{
			return std::abs(p[at - 2 * s] - p[at - s]) > t || std::abs(p[at + s] - p[at]) > t;
		}

		bool Needs(const std::uint8_t* p, std::ptrdiff_t at, std::ptrdiff_t s, std::int32_t t)
		{
			return 4 * std::abs(p[at - s] - p[at]) + std::abs(p[at - 2 * s] - p[at + s]) <= t;
		}

		bool Needs2(const std::uint8_t* p, std::ptrdiff_t at, std::ptrdiff_t s, std::int32_t t, std::int32_t it)
		{
			if (!Needs(p, at, s, t)) {
				return false;
			}
			auto v = [&](std::ptrdiff_t k) { return (std::int32_t)p[at + k * s]; };
			return std::abs(v(-4) - v(-3)) <= it && std::abs(v(-3) - v(-2)) <= it && std::abs(v(-2) - v(-1)) <= it
				&& std::abs(v(3) - v(2)) <= it && std::abs(v(2) - v(1)) <= it && std::abs(v(1) - v(0)) <= it;
		}

		void SimpleEdge(std::uint8_t* p, std::ptrdiff_t at, std::ptrdiff_t step, std::ptrdiff_t along, std::ptrdiff_t n, std::int32_t thresh)
		{
			std::int32_t t2 = 2 * thresh + 1;
			for (std::ptrdiff_t i = 0; i < n; i++) {
				std::ptrdiff_t a = at + i * along;
				if (Needs(p, a, step, t2)) {
					Filter2(p, a, step);
				}
			}
		}

		void ComplexEdge(std::uint8_t* p, std::ptrdiff_t at, std::ptrdiff_t step, std::ptrdiff_t along, std::ptrdiff_t n, std::int32_t thresh, std::int32_t ithresh, std::int32_t hevT, bool mbEdge)
		{
			std::int32_t t2 = 2 * thresh + 1;
			for (std::ptrdiff_t i = 0; i < n; i++) {
				std::ptrdiff_t a = at + i * along;
				if (Needs2(p, a, step, t2, ithresh)) {
					if (Hev(p, a, step, hevT)) {
						Filter2(p, a, step);
					} else if (mbEdge) {
						Filter6(p, a, step);
					} else {
						Filter4(p, a, step);
					}
				}
			}
		}

		void FilterMb(std::uint8_t* yp, std::uint8_t* up, std::uint8_t* vp, std::size_t yw, std::size_t cw, std::size_t mx, std::size_t my, const Filter& f, bool simple)
		{
			std::ptrdiff_t ys = (std::ptrdiff_t)yw, cs = (std::ptrdiff_t)cw;
			std::ptrdiff_t y0 = (std::ptrdiff_t)(my * 16 * yw + mx * 16), c0 = (std::ptrdiff_t)(my * 8 * cw + mx * 8);
			std::int32_t limit = f.Limit, il = f.ILevel, hv = f.Hev;
			if (simple) {
				if (mx > 0) {
					SimpleEdge(yp, y0, 1, ys, 16, limit + 4);
				}
				if (f.Inner) {
					for (std::ptrdiff_t k = 1; k < 4; k++) SimpleEdge(yp, y0 + 4 * k, 1, ys, 16, limit);
				}
				if (my > 0) {
					SimpleEdge(yp, y0, ys, 1, 16, limit + 4);
				}
				if (f.Inner) {
					for (std::ptrdiff_t k = 1; k < 4; k++) SimpleEdge(yp, y0 + 4 * k * ys, ys, 1, 16, limit);
				}
				return;
			}
			if (mx > 0) {
				ComplexEdge(yp, y0, 1, ys, 16, limit + 4, il, hv, true);
				ComplexEdge(up, c0, 1, cs, 8, limit + 4, il, hv, true);
				ComplexEdge(vp, c0, 1, cs, 8, limit + 4, il, hv, true);
			}
			if (f.Inner) {
				for (std::ptrdiff_t k = 1; k < 4; k++) ComplexEdge(yp, y0 + 4 * k, 1, ys, 16, limit, il, hv, false);
				ComplexEdge(up, c0 + 4, 1, cs, 8, limit, il, hv, false);
				ComplexEdge(vp, c0 + 4, 1, cs, 8, limit, il, hv, false);
			}
			if (my > 0) {
				ComplexEdge(yp, y0, ys, 1, 16, limit + 4, il, hv, true);
				ComplexEdge(up, c0, cs, 1, 8, limit + 4, il, hv, true);
				ComplexEdge(vp, c0, cs, 1, 8, limit + 4, il, hv, true);
			}
			if (f.Inner) {
				for (std::ptrdiff_t k = 1; k < 4; k++) ComplexEdge(yp, y0 + 4 * k * ys, ys, 1, 16, limit, il, hv, false);
				ComplexEdge(up, c0 + 4 * cs, cs, 1, 8, limit, il, hv, false);
				ComplexEdge(vp, c0 + 4 * cs, cs, 1, 8, limit, il, hv, false);
			}
		}

		/** @brief libwebp's "fancy" upsampling of a chroma plane to the picture's size */
		std::vector<std::uint8_t> Fancy(const std::vector<std::uint8_t>& plane, std::size_t stride, std::size_t w, std::size_t h)
		{
			std::size_t uvw = (w + 1) / 2, uvh = (h + 1) / 2;
			std::vector<std::uint8_t> out(w * h);
			for (std::size_t r = 0; r < h; r++) {
				std::size_t top, cur;
				bool upper;
				if (r == 0) {
					top = cur = 0;
					upper = true;
				} else if (r % 2 == 1) {
					top = (r - 1) / 2;
					cur = std::min((r + 1) / 2, uvh - 1);
					upper = true;
				} else {
					top = r / 2 - 1;
					cur = r / 2;
					upper = false;
				}
				auto s = [&](std::size_t row, std::size_t x) { return (std::uint32_t)plane[row * stride + std::min(x, uvw - 1)]; };
				std::uint8_t* o = &out[r * w];
				std::uint32_t tl = s(top, 0), l = s(cur, 0);
				o[0] = (std::uint8_t)(upper ? (3 * tl + l + 2) >> 2 : (3 * l + tl + 2) >> 2);
				std::size_t lastPair = (w - 1) >> 1;
				for (std::size_t x = 1; x <= lastPair; x++) {
					std::uint32_t a0 = s(top, x - 1), b0 = s(cur, x - 1), t = s(top, x), u = s(cur, x);
					std::uint32_t avg = a0 + t + b0 + u + 8;
					std::uint32_t d12 = (avg + 2 * (t + b0)) >> 3, d03 = (avg + 2 * (a0 + u)) >> 3;
					if (upper) {
						o[2 * x - 1] = (std::uint8_t)((d12 + a0) >> 1);
						o[2 * x] = (std::uint8_t)((d03 + t) >> 1);
					} else {
						o[2 * x - 1] = (std::uint8_t)((d03 + b0) >> 1);
						o[2 * x] = (std::uint8_t)((d12 + u) >> 1);
					}
				}
				if (w % 2 == 0) {
					std::uint32_t tl2 = s(top, lastPair), l2 = s(cur, lastPair);
					o[w - 1] = (std::uint8_t)(upper ? (3 * tl2 + l2 + 2) >> 2 : (3 * l2 + tl2 + 2) >> 2);
				}
			}
			return out;
		}
	}

	bool DecodeVp8(const std::uint8_t* d, std::size_t n, std::uint32_t& w, std::uint32_t& h, std::vector<std::uint32_t>& out)
	{
		if (n < 10) {
			return false;
		}
		std::uint32_t tag = d[0] | (std::uint32_t)d[1] << 8 | (std::uint32_t)d[2] << 16;
		if ((tag & 1) != 0 || d[3] != 0x9D || d[4] != 0x01 || d[5] != 0x2A) {
			return false;
		}
		std::size_t firstSize = tag >> 5;
		w = (d[6] | (std::uint32_t)d[7] << 8) & 0x3FFF;
		h = (d[8] | (std::uint32_t)d[9] << 8) & 0x3FFF;
		if (!SizeOk(w, h) || 10 + firstSize > n) {
			return false;
		}
		BoolDecoder br(d + 10, firstSize);
		br.Get(128); // colour space
		br.Get(128); // clamping
		bool segOn = false, segMap = false, segAbs = false;
		std::int32_t segQ[4] = {}, segLf[4] = {};
		std::uint32_t segProbs[3] = { 255, 255, 255 };
		if (br.Get(128) == 1) {
			segOn = true;
			segMap = br.Get(128) == 1;
			if (br.Get(128) == 1) {
				segAbs = br.Get(128) == 1;
				for (auto& q : segQ) q = br.MaybeSigned(7);
				for (auto& l : segLf) l = br.MaybeSigned(6);
			}
			if (segMap) {
				for (auto& p : segProbs) p = (br.Get(128) == 1 ? br.Literal(8) : 255);
			}
		}
		bool simple = br.Get(128) == 1;
		std::int32_t level = (std::int32_t)br.Literal(6);
		std::int32_t sharpness = (std::int32_t)br.Literal(3);
		bool useLfDelta = false;
		std::int32_t refDelta = 0, modeDelta = 0;
		if (br.Get(128) == 1) {
			useLfDelta = true;
			if (br.Get(128) == 1) {
				for (std::int32_t i = 0; i < 4; i++) {
					if (br.Get(128) == 1) {
						std::int32_t v = br.Signed(6);
						if (i == 0) refDelta = v;
					}
				}
				for (std::int32_t i = 0; i < 4; i++) {
					if (br.Get(128) == 1) {
						std::int32_t v = br.Signed(6);
						if (i == 0) modeDelta = v;
					}
				}
			}
		}
		std::size_t partsN = (std::size_t)1 << br.Literal(2);
		std::int32_t baseQ = (std::int32_t)br.Literal(7);
		std::int32_t dq[5];
		for (auto& v : dq) v = br.MaybeSigned(4);
		auto clip = [](std::int32_t v, std::int32_t m) { return (std::size_t)std::clamp(v, 0, m); };
		Quant quant[4];
		for (std::int32_t s = 0; s < 4; s++) {
			std::int32_t qi = (segOn ? segQ[s] + (segAbs ? 0 : baseQ) : baseQ);
			Quant& q = quant[s];
			q.Y1[0] = DC_TABLE[clip(qi + dq[0], 127)];
			q.Y1[1] = AC_TABLE[clip(qi, 127)];
			q.Y2[0] = DC_TABLE[clip(qi + dq[1], 127)] * 2;
			q.Y2[1] = std::max((AC_TABLE[clip(qi + dq[2], 127)] * 101581) >> 16, 8);
			q.Uv[0] = DC_TABLE[clip(qi + dq[3], 117)];
			q.Uv[1] = AC_TABLE[clip(qi + dq[4], 127)];
		}
		br.Get(128); // refresh entropy probabilities
		std::uint8_t probs[sizeof(COEFF_PROBS)];
		std::memcpy(probs, COEFF_PROBS, sizeof(COEFF_PROBS));
		for (std::size_t i = 0; i < sizeof(COEFF_PROBS); i++) {
			if (br.Get(COEFF_UPDATE_PROBS[i]) == 1) {
				probs[i] = (std::uint8_t)br.Literal(8);
			}
		}
		std::int32_t skipProb = (br.Get(128) == 1 ? (std::int32_t)br.Literal(8) : -1);
		Filter filters[4][2];
		for (std::int32_t s = 0; s < 4; s++) {
			for (std::int32_t i4 = 0; i4 < 2; i4++) {
				std::int32_t l = (segOn ? segLf[s] + (segAbs ? 0 : level) : level);
				if (useLfDelta) {
					l += refDelta;
					if (i4 == 1) {
						l += modeDelta;
					}
				}
				l = std::clamp(l, 0, 63);
				Filter& f = filters[s][i4];
				f.Inner = (i4 == 1);
				if (l > 0) {
					std::int32_t il = l;
					if (sharpness > 0) {
						il >>= (sharpness > 4 ? 2 : 1);
						il = std::min(il, 9 - sharpness);
					}
					f.ILevel = std::max(il, 1);
					f.Limit = 2 * l + f.ILevel;
					f.Hev = (l >= 40 ? 2 : l >= 15 ? 1 : 0);
				}
			}
		}
		std::size_t at = 10 + firstSize, sizesAt = at;
		at += 3 * (partsN - 1);
		std::vector<BoolDecoder> parts;
		for (std::size_t p = 0; p < partsN; p++) {
			std::size_t size;
			if (p + 1 < partsN) {
				std::size_t s = sizesAt + p * 3;
				if (s + 3 > n) {
					return false;
				}
				size = d[s] | (std::size_t)d[s + 1] << 8 | (std::size_t)d[s + 2] << 16;
			} else {
				size = (n > at ? n - at : 0);
			}
			std::size_t start = std::min(at, n), end = std::min(at + size, n);
			parts.emplace_back(d + start, end > start ? end - start : 0);
			at = end;
		}
		std::size_t mbw = (w + 15) / 16, mbh = (h + 15) / 16;
		std::size_t yw = mbw * 16, cw = mbw * 8;
		std::vector<std::uint8_t> yp(yw * mbh * 16, 0), up(cw * mbh * 8, 0), vp(cw * mbh * 8, 0);
		std::vector<Filter> mbFilter(mbw * mbh);
		std::vector<std::uint8_t> topModes(mbw * 4, B_DC);
		std::vector<std::array<std::uint8_t, 9>> topNz(mbw, std::array<std::uint8_t, 9>{});
		for (std::size_t my = 0; my < mbh; my++) {
			std::uint8_t leftModes[4] = { B_DC, B_DC, B_DC, B_DC };
			std::uint8_t leftNz[9] = {};
			for (std::size_t mx = 0; mx < mbw; mx++) {
				std::size_t seg = 0;
				if (segMap) {
					seg = (br.Get(segProbs[0]) == 1 ? 2 + br.Get(segProbs[2]) : br.Get(segProbs[1]));
				}
				bool skip = skipProb >= 0 && br.Get((std::uint32_t)skipProb) == 1;
				bool i4 = br.Get(145) == 0;
				std::uint8_t modes[16];
				std::uint8_t ymode = B_DC;
				if (!i4) {
					ymode = (br.Get(156) == 1 ? (br.Get(128) == 1 ? B_TM : B_HE) : (br.Get(163) == 1 ? B_VE : B_DC));
					std::memset(modes, ymode, 16);
					std::memset(&topModes[mx * 4], ymode, 4);
					std::memset(leftModes, ymode, 4);
				} else {
					for (std::size_t by = 0; by < 4; by++) {
						for (std::size_t bx = 0; bx < 4; bx++) {
							std::size_t t = topModes[mx * 4 + bx], l = leftModes[by];
							const std::uint8_t* p = &BMODE_PROBS[(t * 10 + l) * 9];
							auto g = [&](std::size_t i) { return br.Get(p[i]) == 1; };
							std::uint8_t m;
							if (!g(0)) m = B_DC;
							else if (!g(1)) m = B_TM;
							else if (!g(2)) m = B_VE;
							else if (!g(3)) m = (!g(4) ? B_HE : !g(5) ? B_RD : B_VR);
							else if (!g(6)) m = B_LD;
							else if (!g(7)) m = B_VL;
							else if (!g(8)) m = B_HD;
							else m = B_HU;
							modes[by * 4 + bx] = m;
							topModes[mx * 4 + bx] = m;
							leftModes[by] = m;
						}
					}
				}
				std::uint8_t uvmode = (br.Get(142) == 0 ? B_DC : br.Get(114) == 0 ? B_VE : br.Get(183) == 0 ? B_HE : B_TM);
				std::int32_t coeffs[25][16] = {};
				const Quant& q = quant[seg];
				bool any = false;
				if (!skip) {
					BoolDecoder& tb = parts[my & (partsN - 1)];
					std::size_t first, ytype;
					if (!i4) {
						std::size_t ctx = topNz[mx][8] + leftNz[8];
						std::int32_t dc[16] = {};
						std::size_t nz = CoeffsOf(tb, probs, 1, ctx, q.Y2, 0, dc);
						std::uint8_t f = (nz > 0 ? 1 : 0);
						topNz[mx][8] = f;
						leftNz[8] = f;
						std::int32_t o[16];
						Wht(dc, o);
						for (std::int32_t i = 0; i < 16; i++) {
							coeffs[i][0] = o[i];
						}
						first = 1;
						ytype = 0;
					} else {
						first = 0;
						ytype = 3;
					}
					for (std::size_t by = 0; by < 4; by++) {
						for (std::size_t bx = 0; bx < 4; bx++) {
							std::size_t ctx = topNz[mx][bx] + leftNz[by];
							std::size_t nz = CoeffsOf(tb, probs, ytype, ctx, q.Y1, first, coeffs[by * 4 + bx]);
							std::uint8_t f = (nz > first ? 1 : 0);
							topNz[mx][bx] = f;
							leftNz[by] = f;
						}
					}
					for (std::size_t c = 0; c < 2; c++) {
						for (std::size_t by = 0; by < 2; by++) {
							for (std::size_t bx = 0; bx < 2; bx++) {
								std::size_t ti = 4 + c * 2 + bx, li = 4 + c * 2 + by;
								std::size_t ctx = topNz[mx][ti] + leftNz[li];
								std::size_t nz = CoeffsOf(tb, probs, 2, ctx, q.Uv, 0, coeffs[16 + c * 4 + by * 2 + bx]);
								std::uint8_t f = (nz > 0 ? 1 : 0);
								topNz[mx][ti] = f;
								leftNz[li] = f;
							}
						}
					}
					for (std::int32_t b = 0; b < 25 && !any; b++) {
						for (std::int32_t k = 0; k < 16; k++) {
							if (coeffs[b][k] != 0) {
								any = true;
								break;
							}
						}
					}
				} else {
					std::memset(topNz[mx].data(), 0, 8);
					std::memset(leftNz, 0, 8);
					if (!i4) {
						topNz[mx][8] = 0;
						leftNz[8] = 0;
					}
				}
				Filter f = filters[seg][i4 ? 1 : 0];
				f.Inner = f.Inner || any;
				mbFilter[my * mbw + mx] = f;
				std::size_t x0 = mx * 16, y0 = my * 16;
				if (i4) {
					for (std::size_t by = 0; by < 4; by++) {
						for (std::size_t bx = 0; bx < 4; bx++) {
							std::size_t px = x0 + bx * 4, py = y0 + by * 4;
							std::uint8_t top[8], left[4];
							std::memset(top, 127, 8);
							std::memset(left, 129, 4);
							std::uint8_t tl = (py == 0 ? 127 : px == 0 ? 129 : yp[(py - 1) * yw + px - 1]);
							if (py > 0) {
								for (std::size_t i = 0; i < 4; i++) {
									top[i] = yp[(py - 1) * yw + px + i];
								}
								for (std::size_t i = 0; i < 4; i++) {
									if (bx < 3) {
										top[4 + i] = yp[(py - 1) * yw + px + 4 + i];
									} else if (my == 0) {
										top[4 + i] = 127;
									} else if (mx + 1 < mbw) {
										top[4 + i] = yp[(y0 - 1) * yw + x0 + 16 + i];
									} else {
										top[4 + i] = yp[(y0 - 1) * yw + x0 + 15];
									}
								}
							}
							if (px > 0) {
								for (std::size_t i = 0; i < 4; i++) {
									left[i] = yp[(py + i) * yw + px - 1];
								}
							}
							if (py == 0 && px > 0) {
								tl = 127;
							}
							std::uint8_t blk[16];
							Predict4(modes[by * 4 + bx], top, left, tl, blk);
							IdctAdd(coeffs[by * 4 + bx], blk);
							for (std::size_t r = 0; r < 4; r++) {
								std::memcpy(&yp[(py + r) * yw + px], &blk[r * 4], 4);
							}
						}
					}
				} else {
					PredictBig(yp.data(), yw, x0, y0, 16, ymode);
					for (std::size_t b = 0; b < 16; b++) {
						AddBlock(yp.data(), yw, x0 + (b % 4) * 4, y0 + (b / 4) * 4, coeffs[b]);
					}
				}
				std::uint8_t* planes[2] = { up.data(), vp.data() };
				for (std::size_t c = 0; c < 2; c++) {
					PredictBig(planes[c], cw, mx * 8, my * 8, 8, uvmode);
					for (std::size_t b = 0; b < 4; b++) {
						AddBlock(planes[c], cw, mx * 8 + (b % 2) * 4, my * 8 + (b / 2) * 4, coeffs[16 + c * 4 + b]);
					}
				}
			}
		}
		if (level > 0) {
			for (std::size_t my = 0; my < mbh; my++) {
				for (std::size_t mx = 0; mx < mbw; mx++) {
					const Filter& f = mbFilter[my * mbw + mx];
					if (f.Limit != 0) {
						FilterMb(yp.data(), up.data(), vp.data(), yw, cw, mx, my, f, simple);
					}
				}
			}
		}
		std::vector<std::uint8_t> uf = Fancy(up, cw, w, h), vf = Fancy(vp, cw, w, h);
		out.assign((std::size_t)w * h, 0);
		auto hi = [](std::int32_t a, std::int32_t c) { return (a * c) >> 8; };
		auto c8 = [](std::int32_t v) -> std::uint32_t { return (v & ~16383) == 0 ? (std::uint32_t)(v >> 6) : v < 0 ? 0 : 255; };
		for (std::size_t y = 0; y < h; y++) {
			for (std::size_t x = 0; x < w; x++) {
				std::size_t i = y * w + x;
				std::int32_t yy = yp[y * yw + x], u = uf[i], v = vf[i];
				std::uint32_t r = c8(hi(yy, 19077) + hi(v, 26149) - 14234);
				std::uint32_t g = c8(hi(yy, 19077) - hi(u, 6419) - hi(v, 13320) + 8708);
				std::uint32_t b = c8(hi(yy, 19077) + hi(u, 33050) - 17685);
				out[i] = r | g << 8 | b << 16 | 0xFF000000u;
			}
		}
		return true;
	}
}
