#pragma once

#include <array>
#include <cstdint>

namespace bb::avm2::simulation {

/**
 * @brief BLAKE3's compression function, truncated to the chaining value (the BLAKE3COMPRESSION opcode).
 *
 * Compresses the 16-word `block` (little-endian words) into the chaining value `cv` with the 64-bit block
 * `counter`, `block_len` and `flags`, and returns the first eight output words, v[i] ^ v[i + 8]. Every input is
 * taken as it is: a block_len above 64 or undefined flag bits are not refused.
 */
std::array<uint32_t, 8> blake3_compression(const std::array<uint32_t, 8>& cv,
                                           const std::array<uint32_t, 16>& block,
                                           uint64_t counter,
                                           uint32_t block_len,
                                           uint32_t flags);

} // namespace bb::avm2::simulation
