#include "barretenberg/vm2/simulation/lib/blake3_compression.hpp"

#include "barretenberg/crypto/blake3s/blake3s.hpp"

namespace bb::avm2::simulation {

std::array<uint32_t, 8> blake3_compression(const std::array<uint32_t, 8>& cv,
                                           const std::array<uint32_t, 16>& block,
                                           uint64_t counter,
                                           uint32_t block_len,
                                           uint32_t flags)
{
    // bb's blake3s compresses with a zero counter and byte-sized length and flags, so only its rounds are reused.
    blake3::state_array state = {
        cv[0],
        cv[1],
        cv[2],
        cv[3],
        cv[4],
        cv[5],
        cv[6],
        cv[7],
        blake3::IV[0],
        blake3::IV[1],
        blake3::IV[2],
        blake3::IV[3],
        static_cast<uint32_t>(counter),
        static_cast<uint32_t>(counter >> 32),
        block_len,
        flags,
    };
    for (size_t round = 0; round < 7; ++round) {
        blake3::round_fn(state, block.data(), round);
    }
    std::array<uint32_t, 8> out;
    for (size_t i = 0; i < 8; ++i) {
        out[i] = state[i] ^ state[i + 8];
    }
    return out;
}

} // namespace bb::avm2::simulation
