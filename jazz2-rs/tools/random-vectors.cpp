// Test vectors for crates/jazz2-core/src/random.rs: random(), boundRandom() and the Init/Next/NextFloat
// code copied verbatim from ../jazz2-resurrection-extended/Sources/nCine/Base/Random.cpp.
//   g++ -O1 -o rv tools/random-vectors.cpp && ./rv crates/jazz2-core/tests
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
static const std::uint64_t DefaultInitState = 0x853c49e6748fea9bULL;
static const std::uint64_t DefaultInitSequence = 0xda3e39cb94b95bdbULL;
static std::uint32_t random(std::uint64_t& state, std::uint64_t& increment) noexcept {
	const std::uint64_t oldState = state;
	state = oldState * 6364136223846793005ULL + increment;
	const std::uint32_t xorShifted = static_cast<std::uint32_t>(((oldState >> 18u) ^ oldState) >> 27u);
	const std::uint32_t rotation = static_cast<std::uint32_t>(oldState >> 59u);
	return (xorShifted >> rotation) | (xorShifted << ((std::uint32_t)(-(std::int32_t)rotation) & 31));
}
static std::uint32_t boundRandom(std::uint64_t& state, std::uint64_t& increment, std::uint32_t bound) noexcept {
	const std::uint32_t threshold = (std::uint32_t)(-(std::int32_t)bound) % bound;
	while (true) {
		const std::uint32_t r = random(state, increment);
		if (r >= threshold) return r % bound;
	}
}
struct G {
	std::uint64_t _state, _increment;
	void Init(std::uint64_t initState, std::uint64_t initSequence) {
		_state = 0U; _increment = (initSequence << 1u) | 1u; random(_state, _increment); _state += initState; random(_state, _increment);
	}
};
static void out(const std::string& path, const std::string& body) {
	FILE* f = std::fopen(path.c_str(), "w"); std::fputs(body.c_str(), f); std::fclose(f);
}
int main(int argc, char** argv) {
	std::string dir = argc > 1 ? argv[1] : ".";
	G g; std::string s;
	g.Init(DefaultInitState ^ 1, DefaultInitSequence); s = "[";
	for (int i = 0; i < 6; i++) s += std::to_string(random(g._state, g._increment)) + (i < 5 ? ", " : "]\n");
	out(dir + "/seed1_next.in", s);
	g.Init(DefaultInitState ^ 1, DefaultInitSequence); s = "[";
	for (int i = 0; i < 6; i++) s += std::to_string(3 + boundRandom(g._state, g._increment, 17 - 3)) + (i < 5 ? ", " : "]\n");
	out(dir + "/seed1_range.in", s);
	g.Init(DefaultInitState ^ 1, DefaultInitSequence); s = "[";
	for (int i = 0; i < 4; i++) {
		float f = static_cast<float>(ldexp(random(g._state, g._increment), -32)); std::uint32_t b; std::memcpy(&b, &f, 4);
		s += std::to_string(b) + (i < 3 ? ", " : "]\n");
	}
	out(dir + "/seed1_float.in", s);
}
