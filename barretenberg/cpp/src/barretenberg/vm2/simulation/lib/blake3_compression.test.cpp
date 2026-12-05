#include "barretenberg/vm2/simulation/lib/blake3_compression.hpp"
#include "barretenberg/vm2/common/opcodes.hpp"

#include <gtest/gtest.h>

#include <array>
#include <cstdint>

namespace bb::avm2::simulation {
namespace {

// Appended after TORADIXBE, so no other opcode byte moves; avm-transpiler and the Rust simulator use the same byte.
static_assert(static_cast<uint8_t>(WireOpCode::TORADIXBE) == 67);
static_assert(static_cast<uint8_t>(WireOpCode::BLAKE3COMPRESSION) == 68);

constexpr std::array<uint32_t, 8> IV = { 0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                                         0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19 };

// BLAKE3("") is one compression of an empty root chunk from the IV.
TEST(Blake3CompressionTest, EmptyMessage)
{
    // CHUNK_START | CHUNK_END | ROOT.
    auto out = blake3_compression(IV, {}, 0, 0, 0b1011);
    std::array<uint32_t, 8> expected = { 0xb94913af, 0xa6a1f9f5, 0xea4d40a0, 0x49c9dc36,
                                         0xc925cb9b, 0xb712c1ad, 0xca939acc, 0x62321fe4 };
    EXPECT_EQ(out, expected);
}

// pq1-fr NOTE_HASH_NODE(0x12345c9, 0x2468b30) before the T253 truncation (vectors.json raw_blake3):
// keyed hash of one 64-byte root block.
TEST(Blake3CompressionTest, Pq1FrNoteHashNode)
{
    std::array<uint32_t, 8> key = { 0xa051a4c6, 0xe2132d76, 0xc1d40ff0, 0x8f0ae3b8,
                                    0xda919a1e, 0x83c1e475, 0xfbababbe, 0x0835d63a };
    std::array<uint32_t, 16> block = {};
    block[0] = 0x012345c9;
    block[8] = 0x02468b30;
    // CHUNK_START | CHUNK_END | ROOT | KEYED_HASH.
    auto out = blake3_compression(key, block, 0, 64, 0b11011);
    std::array<uint32_t, 8> expected = { 0xfc30d262, 0x3bf59097, 0xd26245d2, 0x9680aebb,
                                         0xef2baf4a, 0x68f4ba1b, 0x0fcbed85, 0x7ce8de67 };
    EXPECT_EQ(out, expected);
}

// Both counter halves, a non-hash flags word.
TEST(Blake3CompressionTest, FullCounter)
{
    std::array<uint32_t, 8> cv;
    std::array<uint32_t, 16> block;
    for (uint32_t i = 0; i < 8; ++i) {
        cv[i] = 0x01234567 * (i + 1);
    }
    for (uint32_t i = 0; i < 16; ++i) {
        block[i] = 0x89abcdef ^ (i * 0x01010101);
    }
    auto out = blake3_compression(cv, block, 0x0123456789abcdefULL, 64, 0x55);
    std::array<uint32_t, 8> expected = { 0x64087836, 0x4fa29a41, 0x96acf31b, 0x96151e2d,
                                         0x566644e1, 0x53abe052, 0xf47614fa, 0x709ca4cb };
    EXPECT_EQ(out, expected);
}

} // namespace
} // namespace bb::avm2::simulation
