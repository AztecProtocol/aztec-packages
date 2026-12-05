#include <cstdint>
#include <string>
#include <vector>

#include <gtest/gtest.h>

#include "barretenberg/common/log.hpp"
#include "barretenberg/vm2/common/avm_io.hpp"
#include "barretenberg/vm2/common/field.hpp"
#include "barretenberg/vm2/integration_tests/pq1fr_note_hash_node_bytecode.hpp"
#include "barretenberg/vm2/testing/public_tx_simulation_tester.hpp"

namespace bb::avm2 {
namespace {

using testing::PQ1FR_NOTE_HASH_NODE_BYTECODE;
using testing::PublicTxSimulationTester;
using testing::TestEnqueuedCall;

// pq1-fr NOTE_HASH_NODE(0x12345c9, 0x2468b30): the BLAKE3 keyed hash truncated to 253 bits.
const FF EXPECTED_NOTE_HASH_NODE("0x1ce8de670fcbed8568f4ba1bef2baf4a9680aebbd26245d23bf59097fc30d262");

constexpr uint64_t MODE_OPCODE = 0;
constexpr uint64_t MODE_PURE_NOIR = 1;

PublicSimulatorConfig hint_collection_config()
{
    PublicSimulatorConfig config = PublicTxSimulationTester::default_config();
    config.collect_hints = true;
    config.collect_public_inputs = true;
    return config;
}

uint64_t instructions_executed(const TxSimulationResult& result)
{
    const auto it = result.stats.find("total_instructions_executed");
    return it == result.stats.end() ? 0 : std::stoull(it->second);
}

class Blake3CompressionBytecodeTest : public ::testing::Test {
  protected:
    TxSimulationResult run(uint64_t mode,
                           const FF& expected,
                           const PublicSimulatorConfig& config = PublicTxSimulationTester::default_config())
    {
        const std::vector<FF> calldata = { mode, 0x12345c9, 0x2468b30, expected };
        return tester.simulate_tx({ TestEnqueuedCall{ .contract_address = deployed.address, .calldata = calldata } },
                                  config);
    }

    PublicTxSimulationTester tester;
    testing::DeployedContract deployed = tester.deploy_contract(PQ1FR_NOTE_HASH_NODE_BYTECODE);
};

// Transpiled Noir with BLAKE3COMPRESSION computes the value the pure-Noir compression and private code compute.
TEST_F(Blake3CompressionBytecodeTest, MatchesPureNoirAndTheVector)
{
    const TxSimulationResult with_opcode = run(MODE_OPCODE, EXPECTED_NOTE_HASH_NODE);
    EXPECT_EQ(with_opcode.revert_code, RevertCode::OK);
    const TxSimulationResult pure_noir = run(MODE_PURE_NOIR, EXPECTED_NOTE_HASH_NODE);
    EXPECT_EQ(pure_noir.revert_code, RevertCode::OK);

    const uint64_t opcode_instructions = instructions_executed(with_opcode);
    const uint64_t noir_instructions = instructions_executed(pure_noir);
    info("pq1-fr NOTE_HASH_NODE in public: ",
         opcode_instructions,
         " instructions, ",
         with_opcode.gas_used.public_gas.l2_gas,
         " public L2 gas with BLAKE3COMPRESSION; ",
         noir_instructions,
         " instructions, ",
         pure_noir.gas_used.public_gas.l2_gas,
         " public L2 gas in pure Noir");
    // aztec-rs's avm-simulator runs the same bytes in the same number of instructions and, from a zero start, the
    // same gas (transpiled_pq1fr_hint_matches_the_vectors).
    EXPECT_EQ(opcode_instructions, 430);
    EXPECT_EQ(noir_instructions, 18341);
    EXPECT_EQ(with_opcode.gas_used.public_gas.l2_gas, 16750);
    EXPECT_EQ(pure_noir.gas_used.public_gas.l2_gas, 422628);

    const TxSimulationResult hinted = run(MODE_OPCODE, EXPECTED_NOTE_HASH_NODE, hint_collection_config());
    EXPECT_EQ(hinted.revert_code, RevertCode::OK);
    EXPECT_EQ(hinted.stats, with_opcode.stats);
}

// A wrong expectation fails the Noir assertion in both modes.
TEST_F(Blake3CompressionBytecodeTest, WrongExpectationReverts)
{
    for (uint64_t mode : { MODE_OPCODE, MODE_PURE_NOIR }) {
        const TxSimulationResult result = run(mode, EXPECTED_NOTE_HASH_NODE + 1);
        EXPECT_NE(result.revert_code, RevertCode::OK) << "mode " << mode;
    }
}

} // namespace
} // namespace bb::avm2
