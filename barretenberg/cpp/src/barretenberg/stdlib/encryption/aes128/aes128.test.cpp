#include "aes128.hpp"
#include "barretenberg/circuit_checker/circuit_checker.hpp"
#include "barretenberg/crypto/aes128/aes128.hpp"
#include "barretenberg/numeric/bitop/sparse_form.hpp"
#include "barretenberg/numeric/random/engine.hpp"
#include "barretenberg/stdlib/primitives/plookup/plookup.hpp"
#include "barretenberg/stdlib_circuit_builders/mega_circuit_builder.hpp"
#include "barretenberg/stdlib_circuit_builders/ultra_circuit_builder.hpp"

#include <gtest/gtest.h>

using namespace bb;

namespace {
auto& engine = numeric::get_debug_randomness();
}

// ============================================================================
// Gadget tests — exercised against both UltraCircuitBuilder and MegaCircuitBuilder
// ============================================================================

template <class Builder> class StdlibAes128 : public ::testing::Test {};

using BuilderTypes = ::testing::Types<bb::UltraCircuitBuilder, bb::MegaCircuitBuilder>;
TYPED_TEST_SUITE(StdlibAes128, BuilderTypes);

// Helper function to create field element as either constant or witness
template <class Builder>
stdlib::field_t<Builder> create_field_element(Builder& builder, const uint256_t& value, bool as_witness)
{
    if (as_witness) {
        return stdlib::field_t<Builder>(stdlib::witness_t<Builder>(&builder, fr(value)));
    }
    return stdlib::field_t<Builder>(value);
}

// Helper function to convert byte array to uint256_t
static uint256_t convert_bytes_to_uint256(const uint8_t* data)
{
    uint256_t converted(0);
    for (uint64_t i = 0; i < 16; ++i) {
        uint256_t to_add = uint256_t((uint64_t)(data[i])) << uint256_t((15 - i) * 8);
        converted += to_add;
    }
    return converted;
}

// Test function for a specific combination of witness/constant inputs
template <class Builder>
void test_aes128_combination(bool key_as_witness, bool iv_as_witness, bool input_as_witness, size_t num_blocks = 4)
{
    using field_pt = stdlib::field_t<Builder>;

    uint8_t key[16]{ 0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf, 0x4f, 0x3c };
    uint8_t out[64]{ 0x76, 0x49, 0xab, 0xac, 0x81, 0x19, 0xb2, 0x46, 0xce, 0xe9, 0x8e, 0x9b, 0x12, 0xe9, 0x19, 0x7d,
                     0x50, 0x86, 0xcb, 0x9b, 0x50, 0x72, 0x19, 0xee, 0x95, 0xdb, 0x11, 0x3a, 0x91, 0x76, 0x78, 0xb2,
                     0x73, 0xbe, 0xd6, 0xb8, 0xe3, 0xc1, 0x74, 0x3b, 0x71, 0x16, 0xe6, 0x9e, 0x22, 0x22, 0x95, 0x16,
                     0x3f, 0xf1, 0xca, 0xa1, 0x68, 0x1f, 0xac, 0x09, 0x12, 0x0e, 0xca, 0x30, 0x75, 0x86, 0xe1, 0xa7 };
    uint8_t iv[16]{ 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f };
    uint8_t in[64]{ 0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93, 0x17, 0x2a,
                    0xae, 0x2d, 0x8a, 0x57, 0x1e, 0x03, 0xac, 0x9c, 0x9e, 0xb7, 0x6f, 0xac, 0x45, 0xaf, 0x8e, 0x51,
                    0x30, 0xc8, 0x1c, 0x46, 0xa3, 0x5c, 0xe4, 0x11, 0xe5, 0xfb, 0xc1, 0x19, 0x1a, 0x0a, 0x52, 0xef,
                    0xf6, 0x9f, 0x24, 0x45, 0xdf, 0x4f, 0x9b, 0x17, 0xad, 0x2b, 0x41, 0x7b, 0xe6, 0x6c, 0x37, 0x10 };

    auto builder = Builder();

    // Create input blocks with specified witness/constant configuration
    std::vector<field_pt> in_field;
    for (size_t i = 0; i < num_blocks; ++i) {
        in_field.push_back(create_field_element(builder, convert_bytes_to_uint256(in + i * 16), input_as_witness));
    }

    // Create key and IV with specified witness/constant configuration
    field_pt key_field = create_field_element(builder, convert_bytes_to_uint256(key), key_as_witness);
    field_pt iv_field = create_field_element(builder, convert_bytes_to_uint256(iv), iv_as_witness);

    // Expected results
    std::vector<fr> expected{ convert_bytes_to_uint256(out),
                              convert_bytes_to_uint256(out + 16),
                              convert_bytes_to_uint256(out + 32),
                              convert_bytes_to_uint256(out + 48) };

    // Run AES encryption
    const auto result = stdlib::aes128::encrypt_buffer_cbc(in_field, iv_field, key_field);

    ASSERT_EQ(result.size(), num_blocks);

    // Verify results
    for (size_t i = 0; i < num_blocks; ++i) {
        EXPECT_EQ(result[i].get_value(), expected[i])
            << "Combination: key=" << (key_as_witness ? "witness" : "constant")
            << ", iv=" << (iv_as_witness ? "witness" : "constant")
            << ", input=" << (input_as_witness ? "witness" : "constant");
    }

    // Verify circuit is valid (only if there are witnesses)
    if (key_as_witness || iv_as_witness || input_as_witness) {
        bool proof_result = CircuitChecker::check(builder);
        EXPECT_EQ(proof_result, true) << "Circuit check failed for combination: key="
                                      << (key_as_witness ? "witness" : "constant")
                                      << ", iv=" << (iv_as_witness ? "witness" : "constant")
                                      << ", input=" << (input_as_witness ? "witness" : "constant");
    }
}

// Test function for mixed input blocks (some constant, some witness)
template <class Builder>
void test_aes128_mixed_input(bool key_as_witness, bool iv_as_witness, const std::vector<bool>& input_block_config)
{
    using field_pt = stdlib::field_t<Builder>;

    uint8_t key[16]{ 0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf, 0x4f, 0x3c };
    uint8_t out[64]{ 0x76, 0x49, 0xab, 0xac, 0x81, 0x19, 0xb2, 0x46, 0xce, 0xe9, 0x8e, 0x9b, 0x12, 0xe9, 0x19, 0x7d,
                     0x50, 0x86, 0xcb, 0x9b, 0x50, 0x72, 0x19, 0xee, 0x95, 0xdb, 0x11, 0x3a, 0x91, 0x76, 0x78, 0xb2,
                     0x73, 0xbe, 0xd6, 0xb8, 0xe3, 0xc1, 0x74, 0x3b, 0x71, 0x16, 0xe6, 0x9e, 0x22, 0x22, 0x95, 0x16,
                     0x3f, 0xf1, 0xca, 0xa1, 0x68, 0x1f, 0xac, 0x09, 0x12, 0x0e, 0xca, 0x30, 0x75, 0x86, 0xe1, 0xa7 };
    uint8_t iv[16]{ 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f };
    uint8_t in[64]{ 0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93, 0x17, 0x2a,
                    0xae, 0x2d, 0x8a, 0x57, 0x1e, 0x03, 0xac, 0x9c, 0x9e, 0xb7, 0x6f, 0xac, 0x45, 0xaf, 0x8e, 0x51,
                    0x30, 0xc8, 0x1c, 0x46, 0xa3, 0x5c, 0xe4, 0x11, 0xe5, 0xfb, 0xc1, 0x19, 0x1a, 0x0a, 0x52, 0xef,
                    0xf6, 0x9f, 0x24, 0x45, 0xdf, 0x4f, 0x9b, 0x17, 0xad, 0x2b, 0x41, 0x7b, 0xe6, 0x6c, 0x37, 0x10 };

    auto builder = Builder();

    // Create input blocks with mixed witness/constant configuration
    std::vector<field_pt> in_field;
    for (size_t i = 0; i < input_block_config.size(); ++i) {
        in_field.push_back(create_field_element(builder, convert_bytes_to_uint256(in + i * 16), input_block_config[i]));
    }

    // Create key and IV with specified witness/constant configuration
    field_pt key_field = create_field_element(builder, convert_bytes_to_uint256(key), key_as_witness);
    field_pt iv_field = create_field_element(builder, convert_bytes_to_uint256(iv), iv_as_witness);

    // Expected results
    std::vector<fr> expected;
    for (size_t i = 0; i < input_block_config.size(); ++i) {
        expected.push_back(convert_bytes_to_uint256(out + i * 16));
    }

    // Run AES encryption
    const auto result = stdlib::aes128::encrypt_buffer_cbc(in_field, iv_field, key_field);

    // Verify results
    for (size_t i = 0; i < result.size(); ++i) {
        EXPECT_EQ(result[i].get_value(), expected[i]) << "Mixed input test failed for block " << i;
    }

    // Verify circuit is valid (only if there are witnesses)
    bool has_witness = key_as_witness || iv_as_witness;
    for (bool is_witness : input_block_config) {
        if (is_witness) {
            has_witness = true;
            break;
        }
    }

    if (has_witness) {
        bool proof_result = CircuitChecker::check(builder);
        EXPECT_EQ(proof_result, true) << "Circuit check failed for mixed input test";
    }
}

TYPED_TEST(StdlibAes128, EncryptShortPrefixes)
{
    for (size_t num_blocks : { 1UL, 2UL, 3UL }) {
        test_aes128_combination<TypeParam>(true, true, true, num_blocks);
        test_aes128_combination<TypeParam>(false, false, false, num_blocks);
    }
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_all_witness)
{
    test_aes128_combination<TypeParam>(true, true, true);
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_all_constant)
{
    test_aes128_combination<TypeParam>(false, false, false);
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_key_witness_iv_constant_input_constant)
{
    test_aes128_combination<TypeParam>(true, false, false);
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_key_constant_iv_witness_input_constant)
{
    test_aes128_combination<TypeParam>(false, true, false);
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_key_constant_iv_constant_input_witness)
{
    test_aes128_combination<TypeParam>(false, false, true);
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_key_witness_iv_witness_input_constant)
{
    test_aes128_combination<TypeParam>(true, true, false);
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_key_witness_iv_constant_input_witness)
{
    test_aes128_combination<TypeParam>(true, false, true);
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_key_constant_iv_witness_input_witness)
{
    test_aes128_combination<TypeParam>(false, true, true);
}

// Original test for backward compatibility
TYPED_TEST(StdlibAes128, encrypt_64_bytes_original)
{
    using Builder = TypeParam;
    using field_pt = stdlib::field_t<Builder>;
    using witness_pt = stdlib::witness_t<Builder>;

    uint8_t key[16]{ 0x2b, 0x7e, 0x15, 0x16, 0x28, 0xae, 0xd2, 0xa6, 0xab, 0xf7, 0x15, 0x88, 0x09, 0xcf, 0x4f, 0x3c };
    uint8_t out[64]{ 0x76, 0x49, 0xab, 0xac, 0x81, 0x19, 0xb2, 0x46, 0xce, 0xe9, 0x8e, 0x9b, 0x12, 0xe9, 0x19, 0x7d,
                     0x50, 0x86, 0xcb, 0x9b, 0x50, 0x72, 0x19, 0xee, 0x95, 0xdb, 0x11, 0x3a, 0x91, 0x76, 0x78, 0xb2,
                     0x73, 0xbe, 0xd6, 0xb8, 0xe3, 0xc1, 0x74, 0x3b, 0x71, 0x16, 0xe6, 0x9e, 0x22, 0x22, 0x95, 0x16,
                     0x3f, 0xf1, 0xca, 0xa1, 0x68, 0x1f, 0xac, 0x09, 0x12, 0x0e, 0xca, 0x30, 0x75, 0x86, 0xe1, 0xa7 };
    uint8_t iv[16]{ 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f };
    uint8_t in[64]{ 0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73, 0x93, 0x17, 0x2a,
                    0xae, 0x2d, 0x8a, 0x57, 0x1e, 0x03, 0xac, 0x9c, 0x9e, 0xb7, 0x6f, 0xac, 0x45, 0xaf, 0x8e, 0x51,
                    0x30, 0xc8, 0x1c, 0x46, 0xa3, 0x5c, 0xe4, 0x11, 0xe5, 0xfb, 0xc1, 0x19, 0x1a, 0x0a, 0x52, 0xef,
                    0xf6, 0x9f, 0x24, 0x45, 0xdf, 0x4f, 0x9b, 0x17, 0xad, 0x2b, 0x41, 0x7b, 0xe6, 0x6c, 0x37, 0x10 };

    const auto convert_bytes = [](uint8_t* data) {
        uint256_t converted(0);
        for (uint64_t i = 0; i < 16; ++i) {
            uint256_t to_add = uint256_t((uint64_t)(data[i])) << uint256_t((15 - i) * 8);
            converted += to_add;
        }
        return converted;
    };

    auto builder = Builder();

    std::vector<field_pt> in_field{
        witness_pt(&builder, fr(convert_bytes(in))),
        witness_pt(&builder, fr(convert_bytes(in + 16))),
        witness_pt(&builder, fr(convert_bytes(in + 32))),
        witness_pt(&builder, fr(convert_bytes(in + 48))),
    };

    field_pt key_field(witness_pt(&builder, fr(convert_bytes(key))));
    field_pt iv_field(witness_pt(&builder, fr(convert_bytes(iv))));

    std::vector<fr> expected{
        convert_bytes(out), convert_bytes(out + 16), convert_bytes(out + 32), convert_bytes(out + 48)
    };

    const auto result = stdlib::aes128::encrypt_buffer_cbc(in_field, iv_field, key_field);

    for (size_t i = 0; i < 4; ++i) {
        EXPECT_EQ(result[i].get_value(), expected[i]);
    }

    std::cout << "num gates = " << builder.get_num_finalized_gates_inefficient() << std::endl;

    bool proof_result = CircuitChecker::check(builder);
    EXPECT_EQ(proof_result, true);
}

// Mixed input tests - different combinations of constant/witness blocks
TYPED_TEST(StdlibAes128, encrypt_64_bytes_mixed_input_first_witness_rest_constant)
{
    test_aes128_mixed_input<TypeParam>(false, false, { true, false, false, false });
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_mixed_input_alternating_witness_constant)
{
    test_aes128_mixed_input<TypeParam>(false, false, { true, false, true, false });
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_mixed_input_first_constant_rest_witness)
{
    test_aes128_mixed_input<TypeParam>(false, false, { false, true, true, true });
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_mixed_input_key_witness_mixed_blocks)
{
    test_aes128_mixed_input<TypeParam>(true, false, { true, false, true, false });
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_mixed_input_iv_witness_mixed_blocks)
{
    test_aes128_mixed_input<TypeParam>(false, true, { false, true, false, true });
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_mixed_input_key_iv_witness_mixed_blocks)
{
    test_aes128_mixed_input<TypeParam>(true, true, { true, false, true, false });
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_mixed_input_all_witness_blocks)
{
    test_aes128_mixed_input<TypeParam>(false, false, { true, true, true, true });
}

TYPED_TEST(StdlibAes128, encrypt_64_bytes_mixed_input_all_constant_blocks)
{
    test_aes128_mixed_input<TypeParam>(false, false, { false, false, false, false });
}

// ============================================================================
// AES-256 gadget tests
// ============================================================================

template <class Builder> class StdlibAes256 : public ::testing::Test {};
TYPED_TEST_SUITE(StdlibAes256, BuilderTypes);

namespace {
// NIST SP 800-38A, F.2.5 (CBC-AES256.Encrypt).
constexpr uint8_t AES256_CBC_KEY[32]{ 0x60, 0x3d, 0xeb, 0x10, 0x15, 0xca, 0x71, 0xbe, 0x2b, 0x73, 0xae,
                                      0xf0, 0x85, 0x7d, 0x77, 0x81, 0x1f, 0x35, 0x2c, 0x07, 0x3b, 0x61,
                                      0x08, 0xd7, 0x2d, 0x98, 0x10, 0xa3, 0x09, 0x14, 0xdf, 0xf4 };
constexpr uint8_t AES256_CBC_IV[16]{ 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
                                     0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f };
constexpr uint8_t AES256_CBC_PLAINTEXT[64]{ 0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e,
                                            0x11, 0x73, 0x93, 0x17, 0x2a, 0xae, 0x2d, 0x8a, 0x57, 0x1e, 0x03,
                                            0xac, 0x9c, 0x9e, 0xb7, 0x6f, 0xac, 0x45, 0xaf, 0x8e, 0x51, 0x30,
                                            0xc8, 0x1c, 0x46, 0xa3, 0x5c, 0xe4, 0x11, 0xe5, 0xfb, 0xc1, 0x19,
                                            0x1a, 0x0a, 0x52, 0xef, 0xf6, 0x9f, 0x24, 0x45, 0xdf, 0x4f, 0x9b,
                                            0x17, 0xad, 0x2b, 0x41, 0x7b, 0xe6, 0x6c, 0x37, 0x10 };
constexpr uint8_t AES256_CBC_CIPHERTEXT[64]{ 0xf5, 0x8c, 0x4c, 0x04, 0xd6, 0xe5, 0xf1, 0xba, 0x77, 0x9e, 0xab,
                                             0xfb, 0x5f, 0x7b, 0xfb, 0xd6, 0x9c, 0xfc, 0x4e, 0x96, 0x7e, 0xdb,
                                             0x80, 0x8d, 0x67, 0x9f, 0x77, 0x7b, 0xc6, 0x70, 0x2c, 0x7d, 0x39,
                                             0xf2, 0x33, 0x69, 0xa9, 0xd9, 0xba, 0xcf, 0xa5, 0x30, 0xe2, 0x63,
                                             0x04, 0x23, 0x14, 0x61, 0xb2, 0xeb, 0x05, 0xe2, 0xc3, 0x9b, 0xe9,
                                             0xfc, 0xda, 0x6c, 0x19, 0x07, 0x8c, 0x6a, 0x9d, 0x1b };
} // namespace

template <class Builder>
stdlib::aes128::aes_key<Builder, 256> create_aes256_key(Builder& builder, const uint8_t* key, bool as_witness)
{
    return { create_field_element(builder, convert_bytes_to_uint256(key), as_witness),
             create_field_element(builder, convert_bytes_to_uint256(key + 16), as_witness) };
}

template <class Builder>
void test_aes256_combination(bool key_as_witness, bool iv_as_witness, bool input_as_witness, size_t num_blocks = 4)
{
    using field_pt = stdlib::field_t<Builder>;

    auto builder = Builder();

    std::vector<field_pt> in_field;
    for (size_t i = 0; i < num_blocks; ++i) {
        in_field.push_back(
            create_field_element(builder, convert_bytes_to_uint256(AES256_CBC_PLAINTEXT + i * 16), input_as_witness));
    }
    const auto key = create_aes256_key(builder, AES256_CBC_KEY, key_as_witness);
    const field_pt iv_field = create_field_element(builder, convert_bytes_to_uint256(AES256_CBC_IV), iv_as_witness);

    const auto result = stdlib::aes128::encrypt_buffer_cbc<256>(in_field, iv_field, key);

    ASSERT_EQ(result.size(), num_blocks);
    for (size_t i = 0; i < num_blocks; ++i) {
        EXPECT_EQ(result[i].get_value(), fr(convert_bytes_to_uint256(AES256_CBC_CIPHERTEXT + i * 16)))
            << "block " << i << ", key=" << (key_as_witness ? "witness" : "constant")
            << ", iv=" << (iv_as_witness ? "witness" : "constant")
            << ", input=" << (input_as_witness ? "witness" : "constant");
    }

    if (key_as_witness || iv_as_witness || input_as_witness) {
        EXPECT_TRUE(CircuitChecker::check(builder));
    }
}

TYPED_TEST(StdlibAes256, EncryptShortPrefixes)
{
    for (size_t num_blocks = 1; num_blocks <= 3; ++num_blocks) {
        test_aes256_combination<TypeParam>(true, true, true, num_blocks);
        test_aes256_combination<TypeParam>(false, false, false, num_blocks);
    }
}

TYPED_TEST(StdlibAes256, EncryptAllCombinations)
{
    for (size_t mask = 0; mask < 8; ++mask) {
        test_aes256_combination<TypeParam>((mask & 1) != 0, (mask & 2) != 0, (mask & 4) != 0);
    }
}

// Plaintext blocks that mix witnesses and constants, with the same configurations as the AES-128 mixed-input tests.
TYPED_TEST(StdlibAes256, EncryptMixedInputBlocks)
{
    using field_pt = stdlib::field_t<TypeParam>;
    struct Config {
        bool key_as_witness;
        bool iv_as_witness;
        std::array<bool, 4> blocks_as_witness;
    };
    const std::array<Config, 8> configs{ {
        { false, false, { true, false, false, false } },
        { false, false, { true, false, true, false } },
        { false, false, { false, true, true, true } },
        { true, false, { true, false, true, false } },
        { false, true, { false, true, false, true } },
        { true, true, { true, false, true, false } },
        { false, false, { true, true, true, true } },
        { false, false, { false, false, false, false } },
    } };

    for (const auto& config : configs) {
        auto builder = TypeParam();
        std::vector<field_pt> in_field;
        for (size_t i = 0; i < 4; ++i) {
            in_field.push_back(create_field_element(
                builder, convert_bytes_to_uint256(AES256_CBC_PLAINTEXT + i * 16), config.blocks_as_witness[i]));
        }
        const auto key = create_aes256_key(builder, AES256_CBC_KEY, config.key_as_witness);
        const field_pt iv_field =
            create_field_element(builder, convert_bytes_to_uint256(AES256_CBC_IV), config.iv_as_witness);

        const auto result = stdlib::aes128::encrypt_buffer_cbc<256>(in_field, iv_field, key);

        ASSERT_EQ(result.size(), 4);
        for (size_t i = 0; i < 4; ++i) {
            EXPECT_EQ(result[i].get_value(), fr(convert_bytes_to_uint256(AES256_CBC_CIPHERTEXT + i * 16)))
                << "block " << i;
        }
        EXPECT_TRUE(CircuitChecker::check(builder));
    }
}

// Only one half of the key a witness: the other half enters the key schedule as a constant.
TYPED_TEST(StdlibAes256, EncryptKeyHalfWitness)
{
    using field_pt = stdlib::field_t<TypeParam>;
    for (size_t witness_half = 0; witness_half < 2; ++witness_half) {
        auto builder = TypeParam();
        stdlib::aes128::aes_key<TypeParam, 256> key{
            create_field_element(builder, convert_bytes_to_uint256(AES256_CBC_KEY), witness_half == 0),
            create_field_element(builder, convert_bytes_to_uint256(AES256_CBC_KEY + 16), witness_half == 1),
        };
        std::vector<field_pt> in_field{ field_pt(convert_bytes_to_uint256(AES256_CBC_PLAINTEXT)) };
        const field_pt iv_field(convert_bytes_to_uint256(AES256_CBC_IV));

        const auto result = stdlib::aes128::encrypt_buffer_cbc<256>(in_field, iv_field, key);

        ASSERT_EQ(result.size(), 1);
        EXPECT_EQ(result[0].get_value(), fr(convert_bytes_to_uint256(AES256_CBC_CIPHERTEXT)));
        EXPECT_TRUE(CircuitChecker::check(builder));
    }
}

// FIPS 197, Appendix C.3: a single block, CBC with a zero IV being plain AES-256.
TYPED_TEST(StdlibAes256, Fips197SingleBlock)
{
    using field_pt = stdlib::field_t<TypeParam>;
    uint8_t key[32];
    uint8_t plaintext[16];
    for (size_t i = 0; i < 32; ++i) {
        key[i] = static_cast<uint8_t>(i);
    }
    for (size_t i = 0; i < 16; ++i) {
        plaintext[i] = static_cast<uint8_t>(i * 0x11);
    }
    const uint8_t expected[16]{ 0x8e, 0xa2, 0xb7, 0xca, 0x51, 0x67, 0x45, 0xbf,
                                0xea, 0xfc, 0x49, 0x90, 0x4b, 0x49, 0x60, 0x89 };

    auto builder = TypeParam();
    const auto key_fields = create_aes256_key(builder, key, true);
    std::vector<field_pt> in_field{ create_field_element(builder, convert_bytes_to_uint256(plaintext), true) };
    const field_pt iv_field(stdlib::witness_t<TypeParam>(&builder, fr(0)));

    const auto result = stdlib::aes128::encrypt_buffer_cbc<256>(in_field, iv_field, key_fields);

    ASSERT_EQ(result.size(), 1);
    EXPECT_EQ(result[0].get_value(), fr(convert_bytes_to_uint256(expected)));
    EXPECT_TRUE(CircuitChecker::check(builder));
}

// ============================================================================
// Tests shared by both key sizes
// ============================================================================

template <class Builder> class StdlibAes : public ::testing::Test {};
TYPED_TEST_SUITE(StdlibAes, BuilderTypes);

namespace {
template <size_t KEY_BITS>
std::vector<uint8_t> native_encrypt(const std::vector<uint8_t>& key,
                                    const std::vector<uint8_t>& iv,
                                    std::vector<uint8_t> buffer)
{
    std::vector<uint8_t> iv_copy = iv;
    if constexpr (KEY_BITS == 128) {
        crypto::aes128_encrypt_buffer_cbc(buffer.data(), iv_copy.data(), key.data(), buffer.size());
    } else {
        static_assert(KEY_BITS == 256);
        crypto::aes256_encrypt_buffer_cbc(buffer.data(), iv_copy.data(), key.data(), buffer.size());
    }
    return buffer;
}

/**
 * @brief Encrypts with the gadget for either key size and checks the result against the native implementation and,
 * when anything is a witness, the circuit checker.
 */
template <size_t KEY_BITS, class Builder>
void expect_gadget_matches_native(const std::vector<uint8_t>& key,
                                  const std::vector<uint8_t>& iv,
                                  const std::vector<uint8_t>& plaintext,
                                  bool as_witness)
{
    using field_pt = stdlib::field_t<Builder>;
    constexpr size_t KEY_BLOCKS = stdlib::aes128::AesParams<KEY_BITS>::KEY_BLOCKS;
    ASSERT_EQ(key.size(), KEY_BLOCKS * 16);
    ASSERT_EQ(iv.size(), 16);
    ASSERT_EQ(plaintext.size() % 16, 0);

    auto builder = Builder();
    stdlib::aes128::aes_key<Builder, KEY_BITS> key_fields;
    for (size_t i = 0; i < KEY_BLOCKS; ++i) {
        key_fields[i] = create_field_element(builder, convert_bytes_to_uint256(key.data() + i * 16), as_witness);
    }
    const field_pt iv_field = create_field_element(builder, convert_bytes_to_uint256(iv.data()), as_witness);
    std::vector<field_pt> in_field;
    for (size_t i = 0; i < plaintext.size(); i += 16) {
        in_field.push_back(create_field_element(builder, convert_bytes_to_uint256(plaintext.data() + i), as_witness));
    }

    const auto result = stdlib::aes128::encrypt_buffer_cbc<KEY_BITS>(in_field, iv_field, key_fields);
    const auto expected = native_encrypt<KEY_BITS>(key, iv, plaintext);

    ASSERT_EQ(result.size(), in_field.size());
    for (size_t i = 0; i < result.size(); ++i) {
        EXPECT_EQ(result[i].get_value(), fr(convert_bytes_to_uint256(expected.data() + i * 16)))
            << "AES-" << KEY_BITS << " block " << i;
    }
    if (as_witness) {
        EXPECT_TRUE(CircuitChecker::check(builder)) << "AES-" << KEY_BITS;
    }
}

std::vector<uint8_t> random_bytes(size_t n)
{
    std::vector<uint8_t> out(n);
    for (auto& b : out) {
        b = engine.get_random_uint8();
    }
    return out;
}

template <size_t KEY_BITS, class Builder> void test_random_inputs()
{
    for (size_t num_blocks = 1; num_blocks <= 4; ++num_blocks) {
        expect_gadget_matches_native<KEY_BITS, Builder>(
            random_bytes(KEY_BITS / 8), random_bytes(16), random_bytes(num_blocks * 16), true);
    }
}

/**
 * @brief Uniform byte patterns: all-zero and all-0xff bytes put every sparse digit at its extreme, and alternating
 * bits exercise each digit position independently.
 */
template <size_t KEY_BITS, class Builder> void test_edge_value_inputs()
{
    constexpr std::array<uint8_t, 4> patterns{ 0x00, 0xff, 0x55, 0xaa };
    for (const uint8_t key_byte : patterns) {
        for (const uint8_t data_byte : patterns) {
            const std::vector<uint8_t> key(KEY_BITS / 8, key_byte);
            const std::vector<uint8_t> iv(16, data_byte);
            const std::vector<uint8_t> plaintext(32, data_byte);
            expect_gadget_matches_native<KEY_BITS, Builder>(key, iv, plaintext, true);
            expect_gadget_matches_native<KEY_BITS, Builder>(key, iv, plaintext, false);
        }
    }
}
} // namespace

TYPED_TEST(StdlibAes, RandomInputsMatchNative)
{
    test_random_inputs<128, TypeParam>();
    test_random_inputs<256, TypeParam>();
}

TYPED_TEST(StdlibAes, EdgeValueInputsMatchNative)
{
    test_edge_value_inputs<128, TypeParam>();
    test_edge_value_inputs<256, TypeParam>();
}

namespace {
template <size_t KEY_BITS, class Builder> void test_empty_input()
{
    using field_pt = stdlib::field_t<Builder>;
    auto builder = Builder();
    const std::vector<field_pt> no_blocks;

    stdlib::aes128::aes_key<Builder, KEY_BITS> witness_key;
    stdlib::aes128::aes_key<Builder, KEY_BITS> constant_key;
    for (size_t i = 0; i < witness_key.size(); ++i) {
        witness_key[i] = field_pt(stdlib::witness_t<Builder>(&builder, fr(i + 1)));
        constant_key[i] = field_pt(uint256_t(i + 1));
    }
    const field_pt iv_field(stdlib::witness_t<Builder>(&builder, fr(convert_bytes_to_uint256(AES256_CBC_IV))));

    EXPECT_TRUE(stdlib::aes128::encrypt_buffer_cbc<KEY_BITS>(no_blocks, iv_field, witness_key).empty());
    EXPECT_TRUE(stdlib::aes128::encrypt_buffer_cbc<KEY_BITS>(no_blocks, field_pt(uint256_t(0)), constant_key).empty());
    EXPECT_TRUE(CircuitChecker::check(builder));
}

/**
 * @brief Encrypts one block with every input, IV and key block set to a small value, except the one at
 * `out_of_range_position` (0: input, 1: IV, 2 + i: key block i), which is set to 2^128 + 1. Everything is a witness
 * or everything is a constant.
 */
template <size_t KEY_BITS, class Builder>
void encrypt_with_out_of_range_value(size_t out_of_range_position, bool as_witness)
{
    using field_pt = stdlib::field_t<Builder>;
    auto builder = Builder();
    const auto value = [&](size_t position) {
        const uint256_t v = position == out_of_range_position ? (uint256_t(1) << 128) + 1 : uint256_t(position + 1);
        return as_witness ? field_pt(stdlib::witness_t<Builder>(&builder, fr(v))) : field_pt(v);
    };
    const std::vector<field_pt> in_field{ value(0) };
    const field_pt iv_field = value(1);
    stdlib::aes128::aes_key<Builder, KEY_BITS> key;
    for (size_t i = 0; i < key.size(); ++i) {
        key[i] = value(2 + i);
    }
    stdlib::aes128::encrypt_buffer_cbc<KEY_BITS>(in_field, iv_field, key);
}

template <size_t KEY_BITS, class Builder> void test_out_of_range_rejected(bool as_witness)
{
    constexpr size_t NUM_POSITIONS = 2 + stdlib::aes128::AesParams<KEY_BITS>::KEY_BLOCKS;
    for (size_t position = 0; position < NUM_POSITIONS; ++position) {
        if (as_witness) {
            EXPECT_THROW_OR_ABORT((encrypt_with_out_of_range_value<KEY_BITS, Builder>(position, true)), ".*");
        } else {
            EXPECT_THROW_OR_ABORT((encrypt_with_out_of_range_value<KEY_BITS, Builder>(position, false)),
                                  ".*128 bits.*");
        }
    }
}
} // namespace

TYPED_TEST(StdlibAes, EmptyInput)
{
    test_empty_input<128, TypeParam>();
    test_empty_input<256, TypeParam>();
}

// A witness of 2^128 or more cannot be decomposed into 16 bytes, so witness generation must reject it.
TYPED_TEST(StdlibAes, OutOfRangeWitnessIsRejected)
{
    test_out_of_range_rejected<128, TypeParam>(true);
    test_out_of_range_rejected<256, TypeParam>(true);
}

// When everything is constant the gadget encrypts natively; it must reject the same out-of-range values as the
// circuit path rather than silently using their low 128 bits.
TYPED_TEST(StdlibAes, OutOfRangeConstantIsRejected)
{
    test_out_of_range_rejected<128, TypeParam>(false);
    test_out_of_range_rejected<256, TypeParam>(false);
}

/**
 * @brief Pins the gate cost of AES-256 so that changes to the circuit are deliberate (AES-128 is pinned by the DSL
 * opcode gate-count tests).
 */
TEST(StdlibAesGateCount, Aes256AllWitness)
{
    using Builder = bb::UltraCircuitBuilder;
    using field_pt = stdlib::field_t<Builder>;
    constexpr std::array<std::pair<size_t, size_t>, 2> expected_gates{ { { 1, 1854 }, { 2, 3158 } } };

    for (const auto& [num_blocks, gates] : expected_gates) {
        auto builder = Builder();
        std::vector<field_pt> in_field;
        for (size_t i = 0; i < num_blocks; ++i) {
            in_field.push_back(
                create_field_element(builder, convert_bytes_to_uint256(AES256_CBC_PLAINTEXT + i * 16), true));
        }
        const field_pt iv_field = create_field_element(builder, convert_bytes_to_uint256(AES256_CBC_IV), true);
        const auto key = create_aes256_key(builder, AES256_CBC_KEY, true);

        const size_t gates_before = builder.num_gates();
        stdlib::aes128::encrypt_buffer_cbc<256>(in_field, iv_field, key);
        EXPECT_EQ(builder.num_gates() - gates_before, gates) << num_blocks << " block(s)";
    }
}

// ============================================================================
// Sparse Form XOR Tests
// ============================================================================
// In AES circuits, XOR is performed via addition in base-9 sparse form:
//   - Each bit of a byte becomes a digit (0 or 1) in a base-9 number
//   - Adding two sparse values: digits become 0, 1, or 2
//   - Normalization maps: even digits → 0, odd digits → 1 (exactly XOR semantics)
//
// This allows XOR to be computed as: sparse(a) + sparse(b), then normalize
//
// These tests exercise the plookup lookup tables and `numeric::map_*` helpers
// rather than the aes128 gadget template itself, so they are Ultra-only.
// ============================================================================

constexpr uint64_t AES_SPARSE_BASE = 9;

/**
 * @brief Test that sparse form correctly represents bytes
 *
 * Verifies map_into_sparse_form and map_from_sparse_form are inverses.
 */
TEST(stdlib_aes128_sparse, sparse_form_roundtrip)
{
    // Test all possible byte values
    for (uint64_t byte = 0; byte < 256; ++byte) {
        uint256_t sparse = numeric::map_into_sparse_form<AES_SPARSE_BASE>(byte);
        uint64_t recovered = numeric::map_from_sparse_form<AES_SPARSE_BASE>(sparse);
        EXPECT_EQ(recovered, byte) << "Roundtrip failed for byte 0x" << std::hex << byte;
    }
}

/**
 * @brief Test that addition of sparse forms equals XOR after normalization (native)
 *
 * This tests the mathematical property without circuit constraints.
 */
TEST(stdlib_aes128_sparse, sparse_addition_equals_xor_native)
{
    // Test a variety of byte pairs
    std::vector<std::pair<uint8_t, uint8_t>> test_cases = {
        { 0x00, 0x00 }, // 0 XOR 0 = 0
        { 0xFF, 0x00 }, // FF XOR 0 = FF
        { 0xFF, 0xFF }, // FF XOR FF = 0
        { 0xAA, 0x55 }, // Alternating bits: AA XOR 55 = FF
        { 0x0F, 0xF0 }, // 0F XOR F0 = FF
        { 0x12, 0x34 }, // Random: 12 XOR 34 = 26
        { 0x2b, 0x6b }, // From AES test vectors: key[0] XOR plaintext[0]
    };

    for (const auto& [a, b] : test_cases) {
        uint8_t expected_xor = a ^ b;

        // Convert to sparse form
        uint256_t sparse_a = numeric::map_into_sparse_form<AES_SPARSE_BASE>(a);
        uint256_t sparse_b = numeric::map_into_sparse_form<AES_SPARSE_BASE>(b);

        // Add in sparse form (this is the circuit operation)
        uint256_t sparse_sum = sparse_a + sparse_b;

        // The sum needs normalization. In the circuit, this is done via plookup.
        // For native testing, we can verify digit-by-digit:
        // Each digit d in sparse_sum should normalize to (d % 2)
        uint256_t normalized = 0;
        uint256_t power = 1;
        uint256_t temp = sparse_sum;

        for (size_t i = 0; i < 8; ++i) {
            uint64_t digit = (temp % AES_SPARSE_BASE).data[0];
            uint64_t normalized_digit = digit % 2; // even→0, odd→1
            normalized += power * normalized_digit;
            power *= AES_SPARSE_BASE;
            temp /= AES_SPARSE_BASE;
        }

        // Convert normalized result back to byte
        uint64_t actual_xor = numeric::map_from_sparse_form<AES_SPARSE_BASE>(normalized);

        EXPECT_EQ(actual_xor, expected_xor) << "Sparse XOR failed for 0x" << std::hex << (int)a << " ^ 0x" << (int)b
                                            << ": expected 0x" << (int)expected_xor << ", got 0x" << actual_xor;
    }
}

/**
    @brief Test that when using AES input table, sparse form is correctly applied to the input bytes.
    @param builder The circuit builder to use
    @param input The input bytes to test
    @param expected The expected sparse form of the input bytes
    @return True if the test passes, false otherwise
 */
TEST(stdlib_aes128_sparse, sparse_form_lookup_table)
{
    using field_ct = stdlib::field_t<UltraCircuitBuilder>;
    using witness_ct = stdlib::witness_t<UltraCircuitBuilder>;
    using plookup_read = stdlib::plookup_read<UltraCircuitBuilder>;

    auto builder = UltraCircuitBuilder();

    // Take an input to the AES (16 bytes)
    uint8_t lhs[16] = {
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f
    };
    uint8_t rhs[16] = {
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f
    };

    uint8_t expected_xor[16];
    for (size_t i = 0; i < 16; ++i) {
        expected_xor[i] = lhs[i] ^ rhs[i];
    }

    field_ct expected_xor_field = witness_ct(&builder, fr(convert_bytes_to_uint256(expected_xor)));

    // pack the 16 bytes into a field_ct
    field_ct lhs_field = witness_ct(&builder, fr(convert_bytes_to_uint256(lhs)));
    field_ct rhs_field = witness_ct(&builder, fr(convert_bytes_to_uint256(rhs)));

    // Now use the AES input table to convert lhs and rhs to sparse form using the AES input table
    std::array<field_ct, 16> lhs_sparse_fields = stdlib::aes128::convert_into_sparse_bytes(&builder, lhs_field);
    std::array<field_ct, 16> rhs_sparse_fields = stdlib::aes128::convert_into_sparse_bytes(&builder, rhs_field);

    // Add the sparse fields together
    for (size_t i = 0; i < 16; ++i) {
        lhs_sparse_fields[i] = lhs_sparse_fields[i] + rhs_sparse_fields[i];
        // Normalize the result
        lhs_sparse_fields[i] = plookup_read::read_from_1_to_2_table(plookup::AES_NORMALIZE, lhs_sparse_fields[i]);
    }
    auto output_bytes = stdlib::aes128::convert_from_sparse_bytes(&builder, std::span{ lhs_sparse_fields });

    output_bytes.assert_equal(expected_xor_field);

    EXPECT_TRUE(CircuitChecker::check(builder));
    EXPECT_FALSE(builder.failed());
}

/**
 * @brief Test sparse XOR in circuit using plookup normalization
 *
 * This tests the actual circuit operation used in AES.
 */
TEST(stdlib_aes128_sparse, sparse_xor_circuit)
{
    using field_ct = stdlib::field_t<UltraCircuitBuilder>;
    using witness_ct = stdlib::witness_t<UltraCircuitBuilder>;
    using plookup_read = stdlib::plookup_read<UltraCircuitBuilder>;

    auto builder = UltraCircuitBuilder();

    // Test cases: pairs of bytes and their expected XOR
    std::vector<std::tuple<uint8_t, uint8_t, uint8_t>> test_cases = {
        { 0x00, 0x00, 0x00 }, { 0xFF, 0xFF, 0x00 }, { 0xAA, 0x55, 0xFF },
        { 0x12, 0x34, 0x26 }, { 0x2b, 0x6b, 0x40 }, // key[0] XOR plaintext[0] from NIST vectors
    };

    for (const auto& [a, b, expected] : test_cases) {
        // Convert bytes to sparse form
        uint256_t sparse_a = numeric::map_into_sparse_form<AES_SPARSE_BASE>(a);
        uint256_t sparse_b = numeric::map_into_sparse_form<AES_SPARSE_BASE>(b);

        // Create circuit witnesses
        field_ct field_a = witness_ct(&builder, fr(sparse_a));
        field_ct field_b = witness_ct(&builder, fr(sparse_b));

        // Add in circuit (this is the XOR operation before normalization)
        field_ct sum = field_a + field_b;

        // Normalize via plookup (this completes the XOR)
        field_ct normalized = plookup_read::read_from_1_to_2_table(plookup::AES_NORMALIZE, sum);

        // Convert result back to byte and verify
        uint64_t sparse_result = uint256_t(normalized.get_value()).data[0];
        uint8_t actual = static_cast<uint8_t>(numeric::map_from_sparse_form<AES_SPARSE_BASE>(sparse_result));

        EXPECT_EQ(actual, expected) << "Circuit sparse XOR failed for 0x" << std::hex << (int)a << " ^ 0x" << (int)b;
    }

    EXPECT_TRUE(CircuitChecker::check(builder));
}

/**
 * @brief Test multi-way XOR via sparse form (a XOR b XOR c)
 *
 * In AES, we often XOR multiple values together (e.g., in AddRoundKey, MixColumns).
 * Sparse form allows accumulating multiple additions before normalizing.
 */
TEST(stdlib_aes128_sparse, sparse_multi_xor_circuit)
{
    using field_ct = stdlib::field_t<UltraCircuitBuilder>;
    using witness_ct = stdlib::witness_t<UltraCircuitBuilder>;
    using plookup_read = stdlib::plookup_read<UltraCircuitBuilder>;

    auto builder = UltraCircuitBuilder();

    // Test 3-way and 4-way XOR
    uint8_t a = 0x12, b = 0x34, c = 0x56, d = 0x78;

    // Expected results
    uint8_t expected_3way = a ^ b ^ c;     // 0x12 ^ 0x34 ^ 0x56 = 0x70
    uint8_t expected_4way = a ^ b ^ c ^ d; // 0x12 ^ 0x34 ^ 0x56 ^ 0x78 = 0x08

    // Convert to sparse form
    field_ct sparse_a = witness_ct(&builder, fr(numeric::map_into_sparse_form<AES_SPARSE_BASE>(a)));
    field_ct sparse_b = witness_ct(&builder, fr(numeric::map_into_sparse_form<AES_SPARSE_BASE>(b)));
    field_ct sparse_c = witness_ct(&builder, fr(numeric::map_into_sparse_form<AES_SPARSE_BASE>(c)));
    field_ct sparse_d = witness_ct(&builder, fr(numeric::map_into_sparse_form<AES_SPARSE_BASE>(d)));

    // 3-way XOR: add all three, then normalize
    field_ct sum_3way = sparse_a + sparse_b + sparse_c;
    field_ct normalized_3way = plookup_read::read_from_1_to_2_table(plookup::AES_NORMALIZE, sum_3way);

    uint64_t sparse_result_3way = uint256_t(normalized_3way.get_value()).data[0];
    uint8_t actual_3way = static_cast<uint8_t>(numeric::map_from_sparse_form<AES_SPARSE_BASE>(sparse_result_3way));
    EXPECT_EQ(actual_3way, expected_3way) << "3-way sparse XOR failed";

    // 4-way XOR: add all four, then normalize
    field_ct sum_4way = sparse_a + sparse_b + sparse_c + sparse_d;
    field_ct normalized_4way = plookup_read::read_from_1_to_2_table(plookup::AES_NORMALIZE, sum_4way);

    uint64_t sparse_result_4way = uint256_t(normalized_4way.get_value()).data[0];
    uint8_t actual_4way = static_cast<uint8_t>(numeric::map_from_sparse_form<AES_SPARSE_BASE>(sparse_result_4way));
    EXPECT_EQ(actual_4way, expected_4way) << "4-way sparse XOR failed";

    EXPECT_TRUE(CircuitChecker::check(builder));
}

/**
 * @brief Test the maximum number of additions before overflow
 *
 * With base-9, each digit can hold values 0-8 before overflowing.
 * This means we can safely add up to 8 sparse bytes (each with digits 0 or 1)
 * before normalization is required.
 */
TEST(stdlib_aes128_sparse, sparse_addition_limit)
{
    using field_ct = stdlib::field_t<UltraCircuitBuilder>;
    using witness_ct = stdlib::witness_t<UltraCircuitBuilder>;
    using plookup_read = stdlib::plookup_read<UltraCircuitBuilder>;

    auto builder = UltraCircuitBuilder();

    // Add 8 copies of 0xFF (all bits set)
    // Each digit will be 8 (the maximum safe value in base-9)
    uint8_t value = 0xFF;
    field_ct sparse_value = witness_ct(&builder, fr(numeric::map_into_sparse_form<AES_SPARSE_BASE>(value)));

    field_ct accumulated = sparse_value;
    for (size_t i = 1; i < 8; ++i) {
        accumulated = accumulated + sparse_value;
    }

    // XOR of 8 copies of 0xFF = 0x00 (even count = all zeros)
    field_ct normalized = plookup_read::read_from_1_to_2_table(plookup::AES_NORMALIZE, accumulated);

    uint64_t sparse_result = uint256_t(normalized.get_value()).data[0];
    uint8_t actual = static_cast<uint8_t>(numeric::map_from_sparse_form<AES_SPARSE_BASE>(sparse_result));

    EXPECT_EQ(actual, 0x00) << "8-way XOR of 0xFF should be 0x00";

    // Add 7 copies of 0xFF = 0xFF (odd count = all ones)
    field_ct accumulated_7 = sparse_value;
    for (size_t i = 1; i < 7; ++i) {
        accumulated_7 = accumulated_7 + sparse_value;
    }

    field_ct normalized_7 = plookup_read::read_from_1_to_2_table(plookup::AES_NORMALIZE, accumulated_7);

    uint64_t sparse_result_7 = uint256_t(normalized_7.get_value()).data[0];
    uint8_t actual_7 = static_cast<uint8_t>(numeric::map_from_sparse_form<AES_SPARSE_BASE>(sparse_result_7));

    EXPECT_EQ(actual_7, 0xFF) << "7-way XOR of 0xFF should be 0xFF";

    EXPECT_TRUE(CircuitChecker::check(builder));
}

/**
 * @brief Test the minimum number of additions with overflow
 *
 * With base-9, each digit can hold values 0-8 before overflowing.
 * This means we need to add 9 sparse bytes (each with digits 0 or 1) to overflow.
 */
TEST(stdlib_aes128_sparse, sparse_addition_overflow)
{
    using field_ct = stdlib::field_t<UltraCircuitBuilder>;
    using witness_ct = stdlib::witness_t<UltraCircuitBuilder>;
    using plookup_read = stdlib::plookup_read<UltraCircuitBuilder>;

    auto builder = UltraCircuitBuilder();

    // Add 9 copies of 0xFF (all bits set)
    // Each digit will be 9 (the minimum value to overflow)
    uint8_t value = 0xFF;
    field_ct sparse_value = witness_ct(&builder, fr(numeric::map_into_sparse_form<AES_SPARSE_BASE>(value)));

    field_ct accumulated = sparse_value;
    for (size_t i = 1; i < 9; ++i) {
        accumulated = accumulated + sparse_value;
    }

    // 9-way addition of 0xFF overflows base-9 sparse form (digit value 9 >= base)
    // This should throw an exception because the value exceeds the lookup table range
    EXPECT_THROW(plookup_read::read_from_1_to_2_table(plookup::AES_NORMALIZE, accumulated), std::runtime_error)
        << "9-way XOR of 0xFF should overflow and throw";
}
