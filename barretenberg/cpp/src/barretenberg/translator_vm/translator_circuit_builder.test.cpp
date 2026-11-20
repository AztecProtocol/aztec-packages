#include "translator_circuit_builder.hpp"
#include "barretenberg/circuit_checker/translator_circuit_checker.hpp"
#include "barretenberg/ecc/curves/bn254/bn254.hpp"
#include "barretenberg/op_queue/ecc_op_queue.hpp"
#include <array>
#include <cstddef>
#include <gtest/gtest.h>
#include <span>

using namespace bb;
namespace {
auto& engine = numeric::get_debug_randomness();

/**
 * @brief Helper function to compute the expected accumulator result manually
 */
fq compute_expected_result(const std::shared_ptr<ECCOpQueue>& op_queue,
                           const fq& batching_challenge,
                           const fq& x,
                           bool include_zk = true)
{
    using Fq = fq;
    Fq x_inv = x.invert();
    Fq op_accumulator = Fq(0);
    Fq p_x_accumulator = Fq(0);
    Fq p_y_accumulator = Fq(0);
    Fq z_1_accumulator = Fq(0);
    Fq z_2_accumulator = Fq(0);
    Fq x_pow = Fq(1);

    // Without the ZK contribution, the ops of the ZK prefix at the start of the reconstructed table are skipped.
    const auto& ultra_ops = op_queue->get_zk_reconstructed_ultra_ops();
    const size_t first_op = include_zk ? 0 : UltraEccOpsTable::ZK_ULTRA_OPS / UltraEccOpsTable::NUM_ROWS_PER_OP;
    for (const auto& ultra_op : std::span(ultra_ops).subspan(first_op)) {
        if (ultra_op.op_code.is_random_op || ultra_op.op_code.value() == 0) {
            continue;
        }
        op_accumulator = op_accumulator * x_inv + ultra_op.op_code.value();
        const auto [x_fq, y_fq] = ultra_op.get_base_point_standard_form();
        p_x_accumulator = p_x_accumulator * x_inv + x_fq;
        p_y_accumulator = p_y_accumulator * x_inv + y_fq;
        z_1_accumulator = z_1_accumulator * x_inv + uint256_t(ultra_op.z_1);
        z_2_accumulator = z_2_accumulator * x_inv + uint256_t(ultra_op.z_2);
        x_pow *= x;
    }
    x_pow *= x_inv;

    // Compute batched polynomial evaluation using Horner's method
    Fq total = z_2_accumulator;  // z₂
    total *= batching_challenge; // z₂ * v
    total += z_1_accumulator;    // z₂ * v + z₁
    total *= batching_challenge; // z₂ * v² + z₁ * v
    total += p_y_accumulator;    // z₂ * v² + z₁ * v + P.y
    total *= batching_challenge; // z₂ * v³ + z₁ * v² + P.y * v
    total += p_x_accumulator;    // z₂ * v³ + z₁ * v² + P.y * v + P.x
    total *= batching_challenge; // z₂ * v⁴ + z₁ * v³ + P.y * v² + P.x * v
    total += op_accumulator;     // z₂ * v⁴ + z₁ * v³ + P.y * v² + P.x * v + op
    total *= x_pow;              // x_pow * ( ... )
    return total;
}
} // namespace
using CircuitChecker = TranslatorCircuitChecker;

// Test that the circuit can handle several accumulations correctly
TEST(TranslatorCircuitBuilder, SeveralOperationCorrectness)
{
    using point = g1::affine_element;
    using scalar = fr;
    using Fq = fq;

    auto P1 = point::random_element();
    auto P2 = point::random_element();
    auto z = scalar::random_element();

    // Add the same operations to the ECC op queue; the native computation is performed under the hood.
    auto op_queue = std::make_shared<ECCOpQueue>();
    op_queue->construct_zk_columns();
    op_queue->add_accumulate(P1);
    op_queue->mul_accumulate(P2, z);
    op_queue->eq_and_reset();
    op_queue->merge();

    op_queue->add_accumulate(P1);
    op_queue->mul_accumulate(P2, z);
    op_queue->add_accumulate(P1);
    op_queue->mul_accumulate(P2, z);
    op_queue->eq_and_reset();

    // Placeholder for randomness
    op_queue->random_op_ultra_only();
    op_queue->random_op_ultra_only();
    op_queue->merge_fixed_append(op_queue->get_append_offset_for_prover());

    Fq batching_challenge = Fq::random_element();
    Fq x = Fq::random_element();

    // Create circuit builder and feed the queue inside
    auto circuit_builder = TranslatorCircuitBuilder(batching_challenge, x, op_queue);
    EXPECT_TRUE(CircuitChecker::check(circuit_builder));

    // Verify the accumulator result is correct
    Fq expected_result = compute_expected_result(op_queue, batching_challenge, x);
    EXPECT_EQ(expected_result, CircuitChecker::get_computation_result(circuit_builder));
}

// Test with minimal operations (only required no-ops and random ops)
TEST(TranslatorCircuitBuilder, MinimalOperations)
{
    using Fq = fq;

    auto op_queue = std::make_shared<ECCOpQueue>();
    op_queue->construct_zk_columns();
    op_queue->eq_and_reset();
    op_queue->merge();
    op_queue->random_op_ultra_only();
    op_queue->random_op_ultra_only();
    op_queue->merge_fixed_append(op_queue->get_append_offset_for_prover());

    Fq batching_challenge = Fq::random_element();
    Fq x = Fq::random_element();

    auto circuit_builder = TranslatorCircuitBuilder(batching_challenge, x, op_queue);
    EXPECT_TRUE(CircuitChecker::check(circuit_builder));
}

// Test with only add operations
TEST(TranslatorCircuitBuilder, OnlyAddOperations)
{
    using point = g1::affine_element;
    using Fq = fq;

    auto P1 = point::random_element();
    auto P2 = point::random_element();

    auto op_queue = std::make_shared<ECCOpQueue>();
    op_queue->construct_zk_columns();
    op_queue->add_accumulate(P1);
    op_queue->add_accumulate(P2);
    op_queue->add_accumulate(P1);
    op_queue->eq_and_reset();
    op_queue->merge();
    op_queue->random_op_ultra_only();
    op_queue->random_op_ultra_only();
    op_queue->merge_fixed_append(op_queue->get_append_offset_for_prover());

    Fq batching_challenge = Fq::random_element();
    Fq x = Fq::random_element();

    auto circuit_builder = TranslatorCircuitBuilder(batching_challenge, x, op_queue);
    EXPECT_TRUE(CircuitChecker::check(circuit_builder));

    // Verify the accumulator result is correct
    Fq expected_result = compute_expected_result(op_queue, batching_challenge, x);
    EXPECT_EQ(expected_result, CircuitChecker::get_computation_result(circuit_builder));
}

// Test with only multiplication operations
TEST(TranslatorCircuitBuilder, OnlyMulOperations)
{
    using point = g1::affine_element;
    using scalar = fr;
    using Fq = fq;

    auto P = point::random_element();
    auto z1 = scalar::random_element();
    auto z2 = scalar::random_element();

    auto op_queue = std::make_shared<ECCOpQueue>();
    op_queue->construct_zk_columns();
    op_queue->mul_accumulate(P, z1);
    op_queue->mul_accumulate(P, z2);
    op_queue->eq_and_reset();
    op_queue->merge();
    op_queue->random_op_ultra_only();
    op_queue->random_op_ultra_only();
    op_queue->merge_fixed_append(op_queue->get_append_offset_for_prover());

    Fq batching_challenge = Fq::random_element();
    Fq x = Fq::random_element();

    auto circuit_builder = TranslatorCircuitBuilder(batching_challenge, x, op_queue);
    EXPECT_TRUE(CircuitChecker::check(circuit_builder));

    // Verify the accumulator result is correct
    Fq expected_result = compute_expected_result(op_queue, batching_challenge, x);
    EXPECT_EQ(expected_result, CircuitChecker::get_computation_result(circuit_builder));
}

// Test with multiple no-ops interspersed with real operations
TEST(TranslatorCircuitBuilder, InterspersedNoOps)
{
    using point = g1::affine_element;
    using Fq = fq;

    auto P = point::random_element();

    auto op_queue = std::make_shared<ECCOpQueue>();
    op_queue->construct_zk_columns();
    op_queue->add_accumulate(P);
    op_queue->add_accumulate(P);
    op_queue->eq_and_reset();
    op_queue->merge();
    op_queue->random_op_ultra_only();
    op_queue->random_op_ultra_only();
    op_queue->merge_fixed_append(op_queue->get_append_offset_for_prover());

    Fq batching_challenge = Fq::random_element();
    Fq x = Fq::random_element();

    auto circuit_builder = TranslatorCircuitBuilder(batching_challenge, x, op_queue);
    EXPECT_TRUE(CircuitChecker::check(circuit_builder));

    // Verify the accumulator result is correct
    Fq expected_result = compute_expected_result(op_queue, batching_challenge, x);
    EXPECT_EQ(expected_result, CircuitChecker::get_computation_result(circuit_builder));
}

// Test with point at infinity
TEST(TranslatorCircuitBuilder, PointAtInfinity)
{
    using point = g1::affine_element;
    using Fq = fq;

    auto P_infinity = point::infinity();

    auto op_queue = std::make_shared<ECCOpQueue>();
    op_queue->construct_zk_columns();
    op_queue->add_accumulate(P_infinity);
    op_queue->eq_and_reset();
    op_queue->merge();
    op_queue->random_op_ultra_only();
    op_queue->random_op_ultra_only();
    op_queue->merge_fixed_append(op_queue->get_append_offset_for_prover());

    Fq batching_challenge = Fq::random_element();
    Fq x = Fq::random_element();

    auto circuit_builder = TranslatorCircuitBuilder(batching_challenge, x, op_queue);
    EXPECT_TRUE(CircuitChecker::check(circuit_builder));

    // Verify the accumulator result is correct (point at infinity should contribute P.x=0, P.y=0)
    Fq expected_result = compute_expected_result(op_queue, batching_challenge, x);
    EXPECT_EQ(expected_result, CircuitChecker::get_computation_result(circuit_builder));
}

// Test with scalar = 0
TEST(TranslatorCircuitBuilder, ZeroScalar)
{
    using point = g1::affine_element;
    using scalar = fr;
    using Fq = fq;

    auto P = point::random_element();
    auto zero = scalar::zero();

    auto op_queue = std::make_shared<ECCOpQueue>();
    op_queue->construct_zk_columns();
    op_queue->mul_accumulate(P, zero);
    op_queue->eq_and_reset();
    op_queue->merge();
    op_queue->random_op_ultra_only();
    op_queue->random_op_ultra_only();
    op_queue->merge_fixed_append(op_queue->get_append_offset_for_prover());

    Fq batching_challenge = Fq::random_element();
    Fq x = Fq::random_element();

    auto circuit_builder = TranslatorCircuitBuilder(batching_challenge, x, op_queue);
    EXPECT_TRUE(CircuitChecker::check(circuit_builder));

    // Verify the accumulator result is correct (z=0 should result in P.x*0, P.y*0)
    Fq expected_result = compute_expected_result(op_queue, batching_challenge, x);
    EXPECT_EQ(expected_result, CircuitChecker::get_computation_result(circuit_builder));
}

// Test with many operations to stress test the circuit
TEST(TranslatorCircuitBuilder, ManyOperations)
{
    using point = g1::affine_element;
    using scalar = fr;
    using Fq = fq;

    auto op_queue = std::make_shared<ECCOpQueue>();
    op_queue->construct_zk_columns();

    // Add many operations
    for (size_t i = 0; i < 20; ++i) {
        auto P = point::random_element();
        auto z = scalar::random_element();
        op_queue->add_accumulate(P);
        op_queue->mul_accumulate(P, z);
    }

    op_queue->eq_and_reset();
    op_queue->merge();
    op_queue->random_op_ultra_only();
    op_queue->random_op_ultra_only();
    op_queue->merge_fixed_append(op_queue->get_append_offset_for_prover());

    Fq batching_challenge = Fq::random_element();
    Fq x = Fq::random_element();

    auto circuit_builder = TranslatorCircuitBuilder(batching_challenge, x, op_queue);
    EXPECT_TRUE(CircuitChecker::check(circuit_builder));

    // Verify the accumulator result is correct (stress test with many operations)
    Fq expected_result = compute_expected_result(op_queue, batching_challenge, x);
    EXPECT_EQ(expected_result, CircuitChecker::get_computation_result(circuit_builder));
}

// Test determinism - same inputs should produce same circuit and same result
TEST(TranslatorCircuitBuilder, Determinism)
{
    using point = g1::affine_element;
    using scalar = fr;
    using Fq = fq;

    auto P = point::random_element();
    auto z = scalar::random_element();
    Fq batching_challenge = Fq::random_element();
    Fq x = Fq::random_element();

    // Build first circuit
    auto op_queue1 = std::make_shared<ECCOpQueue>();
    op_queue1->construct_zk_columns();
    op_queue1->add_accumulate(P);
    op_queue1->mul_accumulate(P, z);
    op_queue1->eq_and_reset();
    op_queue1->merge();
    op_queue1->random_op_ultra_only();
    op_queue1->random_op_ultra_only();
    op_queue1->merge_fixed_append(op_queue1->get_append_offset_for_prover());

    auto circuit_builder1 = TranslatorCircuitBuilder(batching_challenge, x, op_queue1);
    auto result1 = CircuitChecker::get_computation_result(circuit_builder1);

    // Build second circuit with same operations
    auto op_queue2 = std::make_shared<ECCOpQueue>();
    op_queue2->construct_zk_columns();
    op_queue2->add_accumulate(P);
    op_queue2->mul_accumulate(P, z);
    op_queue2->eq_and_reset();
    op_queue2->merge();
    op_queue2->random_op_ultra_only();
    op_queue2->random_op_ultra_only();
    op_queue2->merge_fixed_append(op_queue2->get_append_offset_for_prover());

    auto circuit_builder2 = TranslatorCircuitBuilder(batching_challenge, x, op_queue2);
    auto result2 = CircuitChecker::get_computation_result(circuit_builder2);

    // Compute contributions
    Fq op_queue_1_with_randomness = compute_expected_result(op_queue1, batching_challenge, x, /*include_zk=*/true);
    Fq op_queue_2_with_randomness = compute_expected_result(op_queue2, batching_challenge, x, /*include_zk=*/true);
    Fq op_queue_1_without_randomness = compute_expected_result(op_queue1, batching_challenge, x, /*include_zk=*/false);
    Fq op_queue_2_without_randomness = compute_expected_result(op_queue2, batching_challenge, x, /*include_zk=*/false);
    Fq op_queue_1_randomness =
        op_queue_1_with_randomness - op_queue_1_without_randomness * x.invert().pow(UltraEccOpsTable::ZK_ULTRA_OPS);
    Fq op_queue_2_randomness =
        op_queue_2_with_randomness - op_queue_2_without_randomness * x.invert().pow(UltraEccOpsTable::ZK_ULTRA_OPS);

    EXPECT_EQ(result1 - result2, op_queue_1_randomness - op_queue_2_randomness);
}

TEST(TranslatorCircuitBuilder, BatchSeparatorsIgnoreZeroPaddingAndRejectOddOpcodes)
{
    auto base = std::make_shared<ECCOpQueue>();
    base->construct_zk_columns();
    base->add_accumulate(g1::affine_element::one());
    base->eq_and_reset();
    const fq batching_challenge = fq::random_element();
    const fq x = fq::random_element();
    fq unpadded_result;
    std::vector<ECCVMOperation> unpadded_ops;
    for (bool padded : { false, true }) {
        auto queue = std::make_shared<ECCOpQueue>(*base);
        if (padded) {
            queue->no_op_ultra_only();
        }
        queue->merge();
        queue->add_batch_merge_separators();
        const size_t separator_row =
            UltraEccOpsTable::ZK_ULTRA_OPS + queue->get_ultra_ops_table_num_rows() - UltraEccOpsTable::NUM_ROWS_PER_OP;
        queue->random_op_ultra_only();
        queue->random_op_ultra_only();
        queue->merge_fixed_append(queue->get_append_offset_for_prover());
        auto builder = TranslatorCircuitBuilder(batching_challenge, x, queue);
        ASSERT_TRUE(CircuitChecker::check(builder));
        const auto result = CircuitChecker::get_computation_result(builder);
        if (!padded) {
            unpadded_result = result;
            unpadded_ops = queue->get_eccvm_ops();
        } else {
            EXPECT_EQ(result, unpadded_result);
            EXPECT_EQ(queue->get_eccvm_ops(), unpadded_ops);
        }
        auto& op_wire = builder.wires[TranslatorCircuitBuilder::OP];
        ASSERT_EQ(builder.get_variable(op_wire[separator_row]), fr(3));
        op_wire[separator_row] = builder.add_variable(fr(0));
        op_wire[separator_row + 1] = builder.add_variable(fr(3));
        EXPECT_FALSE(CircuitChecker::check(builder));
    }
}
