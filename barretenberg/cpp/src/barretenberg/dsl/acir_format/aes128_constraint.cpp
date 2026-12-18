// === AUDIT STATUS ===
// internal:    { status: Complete, auditors: [Khashayar], commit: 21476601b111f046f023474465598843e4cfd8ac}
// external_1:  { status: not started, auditors: [], commit: }
// external_2:  { status: not started, auditors: [], commit: }
// =====================

#include "aes128_constraint.hpp"
#include "barretenberg/dsl/acir_format/acir_format.hpp"
#include "barretenberg/stdlib/encryption/aes128/aes128.hpp"
#include "barretenberg/stdlib/primitives/circuit_builders/circuit_builders_fwd.hpp"
#include <cstdint>
#include <cstdio>
#include <span>

using namespace bb;

namespace acir_format {

namespace {

template <size_t KEY_BITS, typename Builder, typename Constraint>
void create_aes_constraints(Builder& builder, const Constraint& constraint)
{
    static_assert(std::tuple_size_v<decltype(constraint.key)> == KEY_BITS / 8);

    using field_ct = bb::stdlib::field_t<Builder>;
    // Packs 16 bytes from the inputs (plaintext, iv, key) into a field element
    // Note that noir-stdlib already pads the inputs in accordance with PKCS7 padding scheme.
    BB_ASSERT(constraint.inputs.size() % 16 == 0, "Inputs must be a multiple of 16");
    BB_ASSERT(constraint.outputs.size() == constraint.inputs.size(), "Outputs must have the same length as inputs");
    const auto convert_input = [&](std::span<const WitnessOrConstant<bb::fr>, std::dynamic_extent> inputs,
                                   Builder& builder) {
        field_ct converted = 0;
        for (size_t i = 0; i < 16; ++i) {
            converted *= 256;
            field_ct byte = to_field_ct(inputs[i], builder);
            // Noir enforces bytes to be in the range [0, 255] by type declarations, however, if inputs are taken
            // from
            // ACIR directly, these ranges should be enforced by the range constraint. In case these range
            // constraints already exist we won't be paying for the extra constraint.
            byte.create_range_constraint(8);
            converted += byte;
        }
        return converted;
    };

    // Packs 16 bytes from the outputs (witness indexes) into a field element for comparison
    const auto convert_output = [&](std::span<const uint32_t, 16> outputs) {
        field_ct converted = 0;
        for (const auto& output : outputs) {
            converted *= 256;
            field_ct byte = field_ct::from_witness_index(&builder, output);
            // Noir enforces bytes to be in the range [0, 255] by type declarations, however, if inputs are taken from
            // ACIR directly, these ranges should be enforced by the range constraint. In case these range constraints
            // already exist we won't be paying for the extra constraint.
            byte.create_range_constraint(8);
            converted += byte;
        }
        return converted;
    };

    // Perform the conversions from array of bytes to field elements
    std::vector<field_ct> converted_inputs;
    for (size_t i = 0; i < constraint.inputs.size(); i += 16) {
        field_ct to_add;

        to_add = convert_input(
            std::span<const WitnessOrConstant<bb::fr>, std::dynamic_extent>{ &constraint.inputs[i], 16 }, builder);

        converted_inputs.emplace_back(to_add);
    }

    std::vector<field_ct> converted_outputs;
    for (size_t i = 0; i < constraint.outputs.size(); i += 16) {
        std::span<const uint32_t, 16> outputs{ &constraint.outputs[i], 16 };
        converted_outputs.emplace_back(convert_output(outputs));
    }

    // The IV is packed before the key: the order of the gates they create is part of the circuit.
    const field_ct iv = convert_input(constraint.iv, builder);
    bb::stdlib::aes128::aes_key<Builder, KEY_BITS> key;
    for (size_t i = 0; i < key.size(); ++i) {
        key[i] = convert_input(
            std::span<const WitnessOrConstant<bb::fr>, std::dynamic_extent>{ &constraint.key[16 * i], 16 }, builder);
    }

    const std::vector<field_ct> output_bytes =
        bb::stdlib::aes128::encrypt_buffer_cbc<KEY_BITS, Builder>(converted_inputs, iv, key);

    for (size_t i = 0; i < output_bytes.size(); ++i) {
        output_bytes[i].assert_equal(converted_outputs[i]);
    }
}

} // namespace

template <typename Builder> void create_aes128_constraints(Builder& builder, const AES128Constraint& constraint)
{
    create_aes_constraints<128>(builder, constraint);
}

template <typename Builder> void create_aes256_constraints(Builder& builder, const AES256Constraint& constraint)
{
    create_aes_constraints<256>(builder, constraint);
}

template void create_aes128_constraints<UltraCircuitBuilder>(UltraCircuitBuilder& builder,
                                                             const AES128Constraint& constraint);
template void create_aes256_constraints<UltraCircuitBuilder>(UltraCircuitBuilder& builder,
                                                             const AES256Constraint& constraint);

// Plookup-backed: only the arithmetizations that keep the lookup gate.
#define INSTANTIATE_CREATE_AES128_CONSTRAINTS(Builder)                                                                 \
    template void create_aes128_constraints<Builder>(Builder&, const AES128Constraint& constraint);                    \
    template void create_aes256_constraints<Builder>(Builder&, const AES256Constraint& constraint);
INSTANTIATE_FOR_EACH_MEGA_BUILDER_WITH_LOOKUP(INSTANTIATE_CREATE_AES128_CONSTRAINTS)
#undef INSTANTIATE_CREATE_AES128_CONSTRAINTS

} // namespace acir_format
