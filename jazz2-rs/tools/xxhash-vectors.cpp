// Test vectors for crates/jazz2-core/src/xxhash.rs, from the game's own xxHash3
// (../jazz2-resurrection-extended/Sources/Shared/Cryptography/xxHash.cpp, built here as it is):
//   g++ -O1 -std=c++17 -I ../jazz2-resurrection-extended/Sources/Shared -o xv tools/xxhash-vectors.cpp \
//       ../jazz2-resurrection-extended/Sources/Shared/Cryptography/xxHash.cpp && ./xv > crates/jazz2-core/tests/xxh3.in
#include <Cryptography/xxHash.h>
#include <cstdint>
#include <cstdio>
int main() {
	std::uint8_t data[400];
	for (std::uint32_t i = 0; i < 400; i++) data[i] = (std::uint8_t)((i * 2654435761u) >> 13);
	const int lens[] = { 0, 1, 3, 4, 8, 9, 16, 17, 64, 100, 128, 129, 200, 240, 241, 400 };
	std::printf("[");
	for (int n : lens) std::printf("0x%016llxu64, ", (unsigned long long)Death::Cryptography::xxHash3(data, n));
	std::printf("]\n");
}
