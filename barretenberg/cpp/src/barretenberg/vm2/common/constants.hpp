#pragma once

#include <array>
#include <cstddef>
#include <cstdint>

#include "barretenberg/aztec/aztec_constants.hpp"
#include "barretenberg/numeric/uint128/uint128.hpp"
#include "barretenberg/numeric/uint256/uint256.hpp"

namespace bb::avm2 {

// The AND/OR/XOR values double as op_id in the circuit trace. A keccak SIMD-64 operation (which
// packs two independent U64 lanes into one U128 bitwise row) reuses the same op_id and is flagged
// separately via BitwiseEvent::simd_64.
enum class BitwiseOperation : uint8_t {
    AND = AVM_BITWISE_AND_OP_ID,
    OR = AVM_BITWISE_OR_OP_ID,
    XOR = AVM_BITWISE_XOR_OP_ID,
};

constexpr uint256_t MASK_128 = (static_cast<uint256_t>(1) << 128) - 1;
constexpr uint128_t MASK_64 = (static_cast<uint128_t>(1) << 64) - 1;

} // namespace bb::avm2
