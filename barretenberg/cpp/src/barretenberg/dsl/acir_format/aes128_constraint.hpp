// === AUDIT STATUS ===
// internal:    { status: Complete, auditors: [Khashayar], commit: 21476601b111f046f023474465598843e4cfd8ac}
// external_1:  { status: not started, auditors: [], commit: }
// external_2:  { status: not started, auditors: [], commit: }
// =====================

#pragma once
#include "barretenberg/dsl/acir_format/witness_constant.hpp"
#include "barretenberg/stdlib/primitives/field/field.hpp"
#include <array>
#include <cstdint>
#include <vector>

namespace acir_format {

struct AES128Constraint {
    std::vector<WitnessOrConstant<bb::fr>> inputs;
    std::array<WitnessOrConstant<bb::fr>, 16> iv;
    std::array<WitnessOrConstant<bb::fr>, 16> key;
    std::vector<uint32_t> outputs;

    friend bool operator==(AES128Constraint const& lhs, AES128Constraint const& rhs) = default;
};

/**
 * @brief AES-256 CBC encryption of `inputs` under a 32-byte `key`, constrained to equal `outputs`.
 * @details Same layout as AES128Constraint apart from the key length. `inputs` is already padded to a multiple of 16
 * bytes by the caller.
 */
struct AES256Constraint {
    std::vector<WitnessOrConstant<bb::fr>> inputs;
    std::array<WitnessOrConstant<bb::fr>, 16> iv;
    std::array<WitnessOrConstant<bb::fr>, 32> key;
    std::vector<uint32_t> outputs;

    friend bool operator==(AES256Constraint const& lhs, AES256Constraint const& rhs) = default;
};

template <typename Builder> void create_aes128_constraints(Builder& builder, const AES128Constraint& constraint);

template <typename Builder> void create_aes256_constraints(Builder& builder, const AES256Constraint& constraint);

} // namespace acir_format
