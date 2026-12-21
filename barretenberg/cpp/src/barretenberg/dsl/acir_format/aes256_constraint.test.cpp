// === AUDIT STATUS ===
// internal:    { status: not started, auditors: [], commit: }
// external_1:  { status: not started, auditors: [], commit: }
// external_2:  { status: not started, auditors: [], commit: }
// =====================

#include "acir_format.hpp"
#include "acir_to_constraint_buf.hpp"
#include "aes128_constraint.hpp"
#include "barretenberg/circuit_checker/circuit_checker.hpp"
#include "barretenberg/common/assert.hpp"
#include "barretenberg/crypto/aes128/aes128.hpp"
#include "barretenberg/dsl/acir_format/test_class.hpp"
#include "barretenberg/dsl/acir_format/utils.hpp"
#include "barretenberg/numeric/random/engine.hpp"
#include "barretenberg/serialize/msgpack_impl.hpp"
#include "serde/acir.hpp"

#include <cstdint>
#include <gtest/gtest.h>
#include <vector>

using namespace acir_format;

namespace {
auto& engine = numeric::get_debug_randomness();

// NIST SP 800-38A, F.2.5 CBC-AES256.Encrypt
const std::array<uint8_t, 32> NIST_KEY{ 0x60, 0x3d, 0xeb, 0x10, 0x15, 0xca, 0x71, 0xbe, 0x2b, 0x73, 0xae,
                                        0xf0, 0x85, 0x7d, 0x77, 0x81, 0x1f, 0x35, 0x2c, 0x07, 0x3b, 0x61,
                                        0x08, 0xd7, 0x2d, 0x98, 0x10, 0xa3, 0x09, 0x14, 0xdf, 0xf4 };
const std::array<uint8_t, 16> NIST_IV{ 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07,
                                       0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f };
const std::vector<uint8_t> NIST_PLAINTEXT{ 0x6b, 0xc1, 0xbe, 0xe2, 0x2e, 0x40, 0x9f, 0x96, 0xe9, 0x3d, 0x7e, 0x11, 0x73,
                                           0x93, 0x17, 0x2a, 0xae, 0x2d, 0x8a, 0x57, 0x1e, 0x03, 0xac, 0x9c, 0x9e, 0xb7,
                                           0x6f, 0xac, 0x45, 0xaf, 0x8e, 0x51, 0x30, 0xc8, 0x1c, 0x46, 0xa3, 0x5c, 0xe4,
                                           0x11, 0xe5, 0xfb, 0xc1, 0x19, 0x1a, 0x0a, 0x52, 0xef, 0xf6, 0x9f, 0x24, 0x45,
                                           0xdf, 0x4f, 0x9b, 0x17, 0xad, 0x2b, 0x41, 0x7b, 0xe6, 0x6c, 0x37, 0x10 };
const std::vector<uint8_t> NIST_CIPHERTEXT{ 0xf5, 0x8c, 0x4c, 0x04, 0xd6, 0xe5, 0xf1, 0xba, 0x77, 0x9e, 0xab,
                                            0xfb, 0x5f, 0x7b, 0xfb, 0xd6, 0x9c, 0xfc, 0x4e, 0x96, 0x7e, 0xdb,
                                            0x80, 0x8d, 0x67, 0x9f, 0x77, 0x7b, 0xc6, 0x70, 0x2c, 0x7d, 0x39,
                                            0xf2, 0x33, 0x69, 0xa9, 0xd9, 0xba, 0xcf, 0xa5, 0x30, 0xe2, 0x63,
                                            0x04, 0x23, 0x14, 0x61, 0xb2, 0xeb, 0x05, 0xe2, 0xc3, 0x9b, 0xe9,
                                            0xfc, 0xda, 0x6c, 0x19, 0x07, 0x8c, 0x6a, 0x9d, 0x1b };

std::vector<uint8_t> native_aes256_cbc_encrypt(const std::vector<uint8_t>& plaintext,
                                               const std::array<uint8_t, 32>& key,
                                               const std::array<uint8_t, 16>& iv)
{
    std::vector<uint8_t> buffer = plaintext;
    std::array<uint8_t, 16> iv_copy = iv;
    crypto::aes256_encrypt_buffer_cbc(buffer.data(), iv_copy.data(), key.data(), buffer.size());
    return buffer;
}
} // namespace

/**
 * @brief Testing functions to generate the AES256Test test suites.
 *
 * @details Tests that:
 * 1. Verification key generation is deterministic and independent of witness values
 * 2. Invalid witnesses (wrong plaintext, either half of the key, IV, or output) cause circuit failure
 */
template <typename Builder_, bool IsPlaintextConstant, bool IsKeyConstant, bool IsIVConstant>
class AES256TestingFunctions {
  public:
    using Builder = Builder_;
    using AcirConstraint = AES256Constraint;
    using FF = typename Builder::FF;

    class InvalidWitness {
      public:
        enum class Target : uint8_t {
            None,      // No invalidation - circuit should succeed
            Plaintext, // Tamper with plaintext (only valid when plaintext is witness)
            KeyLow,    // Tamper with the first 16 key bytes (only valid when key is witness)
            KeyHigh,   // Tamper with the last 16 key bytes (only valid when key is witness)
            IV,        // Tamper with initialization vector (only valid when IV is witness)
            Output,    // Tamper with expected output
        };

        static std::vector<Target> get_all()
        {
            std::vector<Target> targets = { Target::None };
            if constexpr (!IsPlaintextConstant) {
                targets.push_back(Target::Plaintext);
            }
            if constexpr (!IsKeyConstant) {
                targets.push_back(Target::KeyLow);
                targets.push_back(Target::KeyHigh);
            }
            if constexpr (!IsIVConstant) {
                targets.push_back(Target::IV);
            }
            targets.push_back(Target::Output);
            return targets;
        }

        static std::vector<std::string> get_labels()
        {
            std::vector<std::string> labels = { "None" };
            if constexpr (!IsPlaintextConstant) {
                labels.push_back("Plaintext");
            }
            if constexpr (!IsKeyConstant) {
                labels.push_back("KeyLow");
                labels.push_back("KeyHigh");
            }
            if constexpr (!IsIVConstant) {
                labels.push_back("IV");
            }
            labels.push_back("Output");
            return labels;
        }
    };

    static ProgramMetadata generate_metadata() { return ProgramMetadata{}; }

    /**
     * @brief Generate valid AES256 encryption constraints with random plaintext (1-3 full blocks), key and IV.
     */
    static void generate_constraints(AcirConstraint& constraint, WitnessVector& witness_values)
    {
        size_t num_blocks = 1 + (engine.get_random_uint32() % 3);
        std::vector<uint8_t> plaintext(num_blocks * 16);
        for (auto& byte : plaintext) {
            byte = static_cast<uint8_t>(engine.get_random_uint32() & 0xFF);
        }
        std::array<uint8_t, 32> key{};
        for (auto& byte : key) {
            byte = static_cast<uint8_t>(engine.get_random_uint32() & 0xFF);
        }
        std::array<uint8_t, 16> iv{};
        for (auto& byte : iv) {
            byte = static_cast<uint8_t>(engine.get_random_uint32() & 0xFF);
        }

        generate_constraints(plaintext, key, iv, constraint, witness_values);
    }

    /**
     * @brief Generate AES256 encryption constraints for the given plaintext (a whole number of blocks), key and IV,
     * with the output witnesses computed via native AES-256-CBC.
     */
    static void generate_constraints(const std::vector<uint8_t>& plaintext,
                                     const std::array<uint8_t, 32>& key,
                                     const std::array<uint8_t, 16>& iv,
                                     AcirConstraint& constraint,
                                     WitnessVector& witness_values)
    {
        std::vector<uint8_t> ciphertext = native_aes256_cbc_encrypt(plaintext, key, iv);

        auto make_witness_or_constant = [&witness_values](FF value, bool is_constant) -> WitnessOrConstant<FF> {
            if (is_constant) {
                return WitnessOrConstant<FF>::from_constant(value);
            }
            uint32_t witness_idx = add_to_witness_and_track_indices(witness_values, value);
            return WitnessOrConstant<FF>::from_index(witness_idx);
        };

        std::vector<WitnessOrConstant<FF>> input_witnesses;
        for (const auto& byte : plaintext) {
            input_witnesses.push_back(make_witness_or_constant(FF(byte), IsPlaintextConstant));
        }

        std::array<WitnessOrConstant<FF>, 32> key_witnesses{};
        for (size_t i = 0; i < 32; ++i) {
            key_witnesses[i] = make_witness_or_constant(FF(key[i]), IsKeyConstant);
        }

        std::array<WitnessOrConstant<FF>, 16> iv_witnesses{};
        for (size_t i = 0; i < 16; ++i) {
            iv_witnesses[i] = make_witness_or_constant(FF(iv[i]), IsIVConstant);
        }

        std::vector<uint32_t> output_indices;
        for (const auto& byte : ciphertext) {
            output_indices.push_back(add_to_witness_and_track_indices(witness_values, FF(byte)));
        }

        constraint = AES256Constraint{
            .inputs = std::move(input_witnesses),
            .iv = iv_witnesses,
            .key = key_witnesses,
            .outputs = std::move(output_indices),
        };
    }

    static std::pair<AcirConstraint, WitnessVector> invalidate_witness(AcirConstraint constraint,
                                                                       WitnessVector witness_values,
                                                                       const typename InvalidWitness::Target& target)
    {
        auto tamper = [&](WitnessOrConstant<FF>& input, bool is_constant) {
            if (is_constant) {
                input = WitnessOrConstant<FF>::from_constant(input.value + FF(1));
            } else {
                witness_values[input.index] += FF(1);
            }
        };

        switch (target) {
        case InvalidWitness::Target::None:
            break;
        case InvalidWitness::Target::Plaintext:
            tamper(constraint.inputs[0], IsPlaintextConstant);
            break;
        case InvalidWitness::Target::KeyLow:
            tamper(constraint.key[0], IsKeyConstant);
            break;
        case InvalidWitness::Target::KeyHigh:
            tamper(constraint.key[16], IsKeyConstant);
            break;
        case InvalidWitness::Target::IV:
            tamper(constraint.iv[0], IsIVConstant);
            break;
        case InvalidWitness::Target::Output:
            witness_values[constraint.outputs[0]] += FF(1);
            break;
        }

        return { constraint, witness_values };
    }
};

using BuilderTypes = testing::Types<UltraCircuitBuilder, MegaCircuitBuilder>;

// =============================================================================
// Pinned verification keys
// =============================================================================
// Each witness/constant configuration builds a different circuit (constants are baked into it), so each is pinned
// for a fixed input: NIST SP 800-38A F.2.5 (CBC-AES256), first two blocks. An unchanged vk hash means unchanged
// selectors, copy constraints and lookup tables. If a change to the circuit is intended, re-pin from the values the
// failing test prints.
struct AES256PinnedVK {
    bb::fr ultra_vk_hash;
    size_t ultra_num_gates;
    bb::fr mega_vk_hash;
    size_t mega_num_gates;
};

template <typename Fixture, typename Builder> void check_aes256_pinned_vk(const AES256PinnedVK& pinned)
{
    const std::vector<uint8_t> plaintext(NIST_PLAINTEXT.begin(), NIST_PLAINTEXT.begin() + 32);

    AES256Constraint constraint;
    WitnessVector witness_values;
    Fixture::Base::generate_constraints(plaintext, NIST_KEY, NIST_IV, constraint, witness_values);

    if constexpr (std::is_same_v<Builder, UltraCircuitBuilder>) {
        Fixture::template test_pinned_vk<UltraFlavor>(
            constraint, witness_values, pinned.ultra_vk_hash, pinned.ultra_num_gates, /*expected_num_opcodes=*/1);
    } else {
        Fixture::template test_pinned_vk<MegaFlavor>(
            constraint, witness_values, pinned.mega_vk_hash, pinned.mega_num_gates, /*expected_num_opcodes=*/1);
    }
}

#define AES256_CONFIGURATION_TESTS(Suite, IsPlaintextConstant, IsKeyConstant, IsIVConstant, PINNED)                    \
    template <typename Builder>                                                                                        \
    class Suite                                                                                                        \
        : public ::testing::Test,                                                                                      \
          public TestClass<AES256TestingFunctions<Builder, IsPlaintextConstant, IsKeyConstant, IsIVConstant>> {        \
      protected:                                                                                                       \
        static void SetUpTestSuite()                                                                                   \
        {                                                                                                              \
            bb::srs::init_file_crs_factory(bb::srs::bb_crs_path());                                                    \
        }                                                                                                              \
    };                                                                                                                 \
    TYPED_TEST_SUITE(Suite, BuilderTypes);                                                                             \
    TYPED_TEST(Suite, GenerateVKFromConstraints)                                                                       \
    {                                                                                                                  \
        using Flavor = std::conditional_t<std::is_same_v<TypeParam, UltraCircuitBuilder>, UltraFlavor, MegaFlavor>;    \
        TestFixture::template test_vk_independence<Flavor>();                                                          \
    }                                                                                                                  \
    TYPED_TEST(Suite, Tampering)                                                                                       \
    {                                                                                                                  \
        TestFixture::test_tampering();                                                                                 \
    }                                                                                                                  \
    TYPED_TEST(Suite, PinnedVK)                                                                                        \
    {                                                                                                                  \
        check_aes256_pinned_vk<TestFixture, TypeParam>(PINNED);                                                        \
    }

const AES256PinnedVK AES256_PINNED_VK_ALL_WITNESS{
    .ultra_vk_hash = bb::fr(uint256_t("0x01dc32c92e155564e3f0301eeffa10712b7577e2edf9fbaf6e3a72510b57deff")),
    .ultra_num_gates = 3459,
    .mega_vk_hash = bb::fr(uint256_t("0x15bc11c4c6a0e673082031083a201abc6057e4e912b417a03e8149f4d4cd3bd2")),
    .mega_num_gates = 3462,
};
const AES256PinnedVK AES256_PINNED_VK_CONSTANT_PLAINTEXT{
    .ultra_vk_hash = bb::fr(uint256_t("0x0f465c36a1432c3a85c9b5b9aaff294b7755149ebe782dc84247ac4f79de9c75")),
    .ultra_num_gates = 3391,
    .mega_vk_hash = bb::fr(uint256_t("0x29432a157eff72846485dac2df5c56eee15f0508e2d2cc3aa4763af2be370c47")),
    .mega_num_gates = 3394,
};
const AES256PinnedVK AES256_PINNED_VK_CONSTANT_KEY{
    .ultra_vk_hash = bb::fr(uint256_t("0x2ea9c7f838b9303dfc20975e41087fc26cbc3532d8934f3272c01f2fa7777c95")),
    .ultra_num_gates = 3391,
    .mega_vk_hash = bb::fr(uint256_t("0x1a2073290a8f59e428228905d9a3d15fc70628e9837e2a8b8124b865916c7df5")),
    .mega_num_gates = 3394,
};
const AES256PinnedVK AES256_PINNED_VK_CONSTANT_IV{
    .ultra_vk_hash = bb::fr(uint256_t("0x01e8974f5a17abd12220c5da7ca5c032999a01b0460e307015bdfe1ad73ba3b6")),
    .ultra_num_gates = 3425,
    .mega_vk_hash = bb::fr(uint256_t("0x02cc4c005cc8f65f8807a200a69de12fe0e9de63c33941b529e21e591db96123")),
    .mega_num_gates = 3428,
};
const AES256PinnedVK AES256_PINNED_VK_ALL_CONSTANT{
    .ultra_vk_hash = bb::fr(uint256_t("0x1fc1a13ae3ee96e7749204f0cc46227fcf0a349ee706d589c2d4f72a2871c95b")),
    .ultra_num_gates = 128,
    .mega_vk_hash = bb::fr(uint256_t("0x184ab5cf1ffdccb91feea2f1aed1f450044646b4c7ee1b6d81db3ba9cb0b085d")),
    .mega_num_gates = 131,
};

AES256_CONFIGURATION_TESTS(AES256TestAllWitness, false, false, false, AES256_PINNED_VK_ALL_WITNESS)
AES256_CONFIGURATION_TESTS(AES256TestConstantPlaintext, true, false, false, AES256_PINNED_VK_CONSTANT_PLAINTEXT)
AES256_CONFIGURATION_TESTS(AES256TestConstantKey, false, true, false, AES256_PINNED_VK_CONSTANT_KEY)
AES256_CONFIGURATION_TESTS(AES256TestConstantIV, false, false, true, AES256_PINNED_VK_CONSTANT_IV)
AES256_CONFIGURATION_TESTS(AES256TestAllConstant, true, true, true, AES256_PINNED_VK_ALL_CONSTANT)

#undef AES256_CONFIGURATION_TESTS

// =============================================================================
// Range constraint and shape validation
// =============================================================================
// The packing, range constraints and shape guards are shared with AES-128 and are covered in depth by its tests.
// These check that they also apply to the second half of the 32-byte key, which only AES-256 has.

class AES256ConstraintTest : public ::testing::Test {
  protected:
    using Builder = UltraCircuitBuilder;
    using FF = Builder::FF;

    static std::pair<Builder, AES256Constraint> create_constraint(const std::vector<FF>& plaintext,
                                                                  const std::array<FF, 32>& key,
                                                                  const std::array<FF, 16>& iv,
                                                                  const std::vector<FF>& output)
    {
        Builder builder;
        auto add_witness = [&builder](FF value) {
            return WitnessOrConstant<FF>::from_index(builder.add_variable(value));
        };

        AES256Constraint constraint;
        for (const auto& value : plaintext) {
            constraint.inputs.push_back(add_witness(value));
        }
        for (size_t i = 0; i < 32; ++i) {
            constraint.key[i] = add_witness(key[i]);
        }
        for (size_t i = 0; i < 16; ++i) {
            constraint.iv[i] = add_witness(iv[i]);
        }
        for (const auto& value : output) {
            constraint.outputs.push_back(builder.add_variable(value));
        }
        return { std::move(builder), std::move(constraint) };
    }

    template <typename T, size_t N> static std::array<FF, N> to_fields(const std::array<T, N>& bytes)
    {
        std::array<FF, N> result;
        for (size_t i = 0; i < N; ++i) {
            result[i] = FF(bytes[i]);
        }
        return result;
    }

    static std::vector<FF> to_fields(const std::vector<uint8_t>& bytes)
    {
        return std::vector<FF>(bytes.begin(), bytes.end());
    }
};

TEST_F(AES256ConstraintTest, NistVector)
{
    auto [builder, constraint] = create_constraint(
        to_fields(NIST_PLAINTEXT), to_fields(NIST_KEY), to_fields(NIST_IV), to_fields(NIST_CIPHERTEXT));
    create_aes256_constraints(builder, constraint);
    EXPECT_TRUE(CircuitChecker::check(builder));
}

/**
 * @brief A key byte > 255 in the second key half is rejected by the range constraint.
 * @details Key bytes are packed big-endian into two field elements, so 256 at key[31] packs to the same value as 1 at
 * key[30]. The ciphertext for that key satisfies the AES gadget, and only the range constraint can reject it.
 */
TEST_F(AES256ConstraintTest, SecondKeyHalfOutOfRangeFails)
{
    const std::vector<uint8_t> plaintext(NIST_PLAINTEXT.begin(), NIST_PLAINTEXT.begin() + 16);
    std::array<uint8_t, 32> overflowed_key{};
    overflowed_key[30] = 1;
    const auto ciphertext = to_fields(native_aes256_cbc_encrypt(plaintext, overflowed_key, NIST_IV));

    {
        auto [builder, constraint] =
            create_constraint(to_fields(plaintext), to_fields(overflowed_key), to_fields(NIST_IV), ciphertext);
        create_aes256_constraints(builder, constraint);
        EXPECT_TRUE(CircuitChecker::check(builder)) << "Sanity check: key [..., 1, 0] should pass (lookups work)";
    }

    std::array<FF, 32> attacker_key{};
    attacker_key[31] = FF(256);
    auto [builder, constraint] = create_constraint(to_fields(plaintext), attacker_key, to_fields(NIST_IV), ciphertext);
    create_aes256_constraints(builder, constraint);
    EXPECT_TRUE(builder.failed()) << "Circuit should fail when the second key half has a byte > 255";
    EXPECT_FALSE(CircuitChecker::check(builder));
}

TEST_F(AES256ConstraintTest, InputsNotBlockAlignedRejected)
{
    auto [builder, constraint] = create_constraint(std::vector<FF>(17), {}, {}, std::vector<FF>(17));
    EXPECT_THROW_OR_ABORT(create_aes256_constraints(builder, constraint), ".*multiple of 16.*");
}

TEST_F(AES256ConstraintTest, OutputsSizeMismatchRejected)
{
    auto [builder, constraint] = create_constraint(std::vector<FF>(16), {}, {}, std::vector<FF>(32));
    EXPECT_THROW_OR_ABORT(create_aes256_constraints(builder, constraint), ".*same length as inputs.*");
}

// =============================================================================
// ACIR bytes to circuit
// =============================================================================
// Serialized ACIR programs go through circuit_buf_to_acir_format, as bb reads them from Noir, and are checked to land
// in the right constraint list with every byte in place, and to build a circuit that accepts exactly the matching
// ciphertext.

class AES256AcirBytesTest : public ::testing::Test {
  protected:
    using FF = bb::fr;

    static constexpr uint32_t INPUTS_START = 0;
    static constexpr uint32_t IV_START = 64;
    static constexpr uint32_t KEY_START = 80;
    static constexpr uint32_t OUTPUTS_START = 112;

    static Acir::FunctionInput witness_input(uint32_t index)
    {
        return Acir::FunctionInput{ .value = Acir::FunctionInput::Witness{ .value = Acir::Witness{ .value = index } } };
    }

    static std::vector<uint8_t> serialize_program(const Acir::Opcode& opcode)
    {
        Acir::Circuit circuit = build_acir_circuit({ opcode });
        msgpack::sbuffer sbuf;
        msgpack::packer<msgpack::sbuffer> packer(sbuf);
        // ProgramWithoutBrillig = ARRAY[functions, unconstrained_functions]
        packer.pack_array(2);
        packer.pack_array(1);
        packer.pack(circuit);
        packer.pack_nil();

        std::vector<uint8_t> buf{ 0x03 }; // FORMAT_MSGPACK_COMPACT
        buf.insert(buf.end(), sbuf.data(), sbuf.data() + sbuf.size());
        return buf;
    }

    // An AES256Encrypt opcode over witnesses: 64 input bytes, 16 IV bytes, 32 key bytes, 64 output bytes.
    static Acir::Opcode aes256_opcode()
    {
        Acir::BlackBoxFuncCall::AES256Encrypt call{
            .iv = std::make_shared<std::array<Acir::FunctionInput, 16>>(),
            .key = std::make_shared<std::array<Acir::FunctionInput, 32>>(),
        };
        for (uint32_t i = 0; i < 64; ++i) {
            call.inputs.push_back(witness_input(INPUTS_START + i));
            call.outputs.push_back(Acir::Witness{ .value = OUTPUTS_START + i });
        }
        for (uint32_t i = 0; i < 16; ++i) {
            (*call.iv)[i] = witness_input(IV_START + i);
        }
        for (uint32_t i = 0; i < 32; ++i) {
            (*call.key)[i] = witness_input(KEY_START + i);
        }
        return Acir::Opcode{ .value = Acir::Opcode::BlackBoxFuncCall{
                                 .value = Acir::BlackBoxFuncCall{ .value = std::move(call) } } };
    }

    static WitnessVector witness(const std::vector<uint8_t>& plaintext,
                                 const std::array<uint8_t, 16>& iv,
                                 const std::array<uint8_t, 32>& key,
                                 const std::vector<uint8_t>& ciphertext)
    {
        WitnessVector values(OUTPUTS_START + ciphertext.size());
        std::copy(plaintext.begin(), plaintext.end(), values.begin() + INPUTS_START);
        std::copy(iv.begin(), iv.end(), values.begin() + IV_START);
        std::copy(key.begin(), key.end(), values.begin() + KEY_START);
        std::copy(ciphertext.begin(), ciphertext.end(), values.begin() + OUTPUTS_START);
        return values;
    }

    static bool circuit_accepts(AcirFormat constraints, WitnessVector witness_values)
    {
        AcirProgram program{ std::move(constraints), std::move(witness_values) };
        auto builder = create_circuit<UltraCircuitBuilder>(program, ProgramMetadata{});
        return !builder.failed() && CircuitChecker::check(builder);
    }
};

TEST_F(AES256AcirBytesTest, Aes256OpcodeBecomesAes256Constraint)
{
    AcirFormat constraints = circuit_buf_to_acir_format(serialize_program(aes256_opcode()), /*is_mega=*/false);

    EXPECT_TRUE(constraints.aes128_constraints.empty());
    ASSERT_EQ(constraints.aes256_constraints.size(), 1U);
    EXPECT_EQ(constraints.original_opcode_indices.aes256_constraints, std::vector<size_t>{ 0 });

    AES256Constraint expected;
    for (uint32_t i = 0; i < 64; ++i) {
        expected.inputs.push_back(WitnessOrConstant<FF>::from_index(INPUTS_START + i));
        expected.outputs.push_back(OUTPUTS_START + i);
    }
    for (uint32_t i = 0; i < 16; ++i) {
        expected.iv[i] = WitnessOrConstant<FF>::from_index(IV_START + i);
    }
    for (uint32_t i = 0; i < 32; ++i) {
        expected.key[i] = WitnessOrConstant<FF>::from_index(KEY_START + i);
    }
    EXPECT_EQ(constraints.aes256_constraints[0], expected);
    EXPECT_GE(constraints.max_witness_index, OUTPUTS_START + 63);
}

TEST_F(AES256AcirBytesTest, CircuitFromBytesMatchesNistVector)
{
    AcirFormat constraints = circuit_buf_to_acir_format(serialize_program(aes256_opcode()), /*is_mega=*/false);

    EXPECT_TRUE(circuit_accepts(constraints, witness(NIST_PLAINTEXT, NIST_IV, NIST_KEY, NIST_CIPHERTEXT)));

    // The key's two 16-byte halves are distinct field elements in the circuit; their order must be preserved.
    std::array<uint8_t, 32> swapped_key{};
    std::copy(NIST_KEY.begin() + 16, NIST_KEY.end(), swapped_key.begin());
    std::copy(NIST_KEY.begin(), NIST_KEY.begin() + 16, swapped_key.begin() + 16);
    EXPECT_FALSE(circuit_accepts(constraints, witness(NIST_PLAINTEXT, NIST_IV, swapped_key, NIST_CIPHERTEXT)));

    // The AES-128 ciphertext under the key's first half is not accepted.
    std::array<uint8_t, 16> key_low{};
    std::copy(NIST_KEY.begin(), NIST_KEY.begin() + 16, key_low.begin());
    std::vector<uint8_t> aes128_ciphertext = NIST_PLAINTEXT;
    std::array<uint8_t, 16> iv_copy = NIST_IV;
    crypto::aes128_encrypt_buffer_cbc(aes128_ciphertext.data(), iv_copy.data(), key_low.data(), 64);
    EXPECT_FALSE(circuit_accepts(constraints, witness(NIST_PLAINTEXT, NIST_IV, NIST_KEY, aes128_ciphertext)));
}

TEST_F(AES256AcirBytesTest, Aes128OpcodeStaysAes128)
{
    Acir::BlackBoxFuncCall::AES128Encrypt call{
        .iv = std::make_shared<std::array<Acir::FunctionInput, 16>>(),
        .key = std::make_shared<std::array<Acir::FunctionInput, 16>>(),
    };
    for (uint32_t i = 0; i < 16; ++i) {
        call.inputs.push_back(witness_input(i));
        (*call.iv)[i] = witness_input(16 + i);
        (*call.key)[i] = witness_input(32 + i);
        call.outputs.push_back(Acir::Witness{ .value = 48 + i });
    }
    Acir::Opcode opcode{ .value = Acir::Opcode::BlackBoxFuncCall{
                             .value = Acir::BlackBoxFuncCall{ .value = std::move(call) } } };

    AcirFormat constraints = circuit_buf_to_acir_format(serialize_program(opcode), /*is_mega=*/false);

    EXPECT_EQ(constraints.aes128_constraints.size(), 1U);
    EXPECT_TRUE(constraints.aes256_constraints.empty());
}

TEST_F(AES256AcirBytesTest, NullKeyRejected)
{
    Acir::Opcode opcode = aes256_opcode();
    std::get<Acir::BlackBoxFuncCall::AES256Encrypt>(std::get<Acir::Opcode::BlackBoxFuncCall>(opcode.value).value.value)
        .key = nullptr;

    EXPECT_THROW_WITH_MESSAGE(circuit_buf_to_acir_format(serialize_program(opcode), /*is_mega=*/false),
                              "nil value for required field");
}
