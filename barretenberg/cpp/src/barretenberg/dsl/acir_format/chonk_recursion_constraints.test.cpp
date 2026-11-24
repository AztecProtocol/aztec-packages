#include "barretenberg/chonk/chonk_verifier.hpp"
#include "barretenberg/chonk/mock_circuit_producer.hpp"
#include "barretenberg/dsl/acir_format/acir_format.hpp"
#include "barretenberg/dsl/acir_format/gate_count_constants.hpp"
#include "barretenberg/dsl/acir_format/mock_verifier_inputs.hpp"
#include "barretenberg/dsl/acir_format/utils.hpp"
#include "barretenberg/ultra_honk/ultra_prover.hpp"

#include <gtest/gtest.h>

using namespace acir_format;
using namespace bb;
using namespace bb::stdlib::recursion::honk;

class ChonkRecursionConstraintTest : public ::testing::Test {
  public:
    using Builder = UltraCircuitBuilder;

    using Flavor = UltraFlavor;
    using ProverInstance = ProverInstance_<Flavor>;
    using VerificationKey = Flavor::VerificationKey;
    // Types for Chonk
    using MegaZKVerificationKey = MegaZKFlavor::VerificationKey;

    // Public inputs added by bb to a Chonk proof
    static constexpr size_t PUBLIC_INPUTS_SIZE = bb::HidingKernelIO::PUBLIC_INPUTS_SIZE;

    struct ChonkData {
        std::shared_ptr<MegaZKVerificationKey> mega_vk;
        ChonkProof proof;
    };

    static ChonkData get_chonk_data()
    {
        static constexpr size_t NUM_APP_CIRCUITS = 1;

        PrivateFunctionExecutionMockCircuitProducer circuit_producer(NUM_APP_CIRCUITS);
        const size_t num_circuits = circuit_producer.total_num_circuits;
        Chonk ivc{ circuit_producer.circuit_kinds() };
        ivc.transcript_oracle = TranscriptOracle::HASH_FUNCTION;

        for (size_t j = 0; j < num_circuits; ++j) {
            circuit_producer.construct_and_accumulate_next_circuit(ivc);
        }

        ChonkProof proof = ivc.prove();
        return { ivc.get_hiding_kernel_vk_and_hash()->vk, proof };
    }

    static AcirProgram create_acir_program(const ChonkData& chonk_data)
    {
        AcirProgram program;

        RecursionConstraint constraint = recursion_data_to_recursion_constraint(
            program.witness,
            chonk_data.proof.to_field_elements(),
            chonk_data.mega_vk->to_field_elements(),
            chonk_data.mega_vk->hash(),
            bb::fr::zero(),
            /*num_public_inputs_to_extract=*/static_cast<size_t>(chonk_data.mega_vk->num_public_inputs) -
                PUBLIC_INPUTS_SIZE,
            PROOF_TYPE::CHONK);

        // Remove the predicate as it is not used in Chonk recursion constraints
        program.witness.pop_back();
        constraint.predicate = WitnessOrConstant<bb::fr>::from_constant(bb::fr::one());

        // Construct a constraint system
        program.constraints.max_witness_index = static_cast<uint32_t>(program.witness.size() - 1);
        program.constraints.num_acir_opcodes = static_cast<uint32_t>(1);
        program.constraints.chonk_recursion_constraints = { constraint };
        program.constraints.original_opcode_indices =
            AcirFormatOriginalOpcodeIndices{ .chonk_recursion_constraints = { 0 } };

        return program;
    }

    static std::shared_ptr<ProverInstance> get_chonk_recursive_verifier_pk(AcirProgram& program)
    {
        // Build constraints
        auto builder = create_circuit<Builder>(program, { .has_ipa_claim = true });

        // Construct vk
        auto prover_instance = std::make_shared<ProverInstance>(builder);

        return prover_instance;
    }

  protected:
    static void SetUpTestSuite() { bb::srs::init_file_crs_factory(bb::srs::bb_crs_path()); }
};

TEST_F(ChonkRecursionConstraintTest, GenerateRecursiveChonkVerifierVKFromConstraints)
{
    using VerificationKey = ChonkRecursionConstraintTest::VerificationKey;
    using ChonkData = ChonkRecursionConstraintTest::ChonkData;

    BB_DISABLE_ASSERTS();
    ChonkData chonk_data = ChonkRecursionConstraintTest::get_chonk_data();

    std::shared_ptr<VerificationKey> vk_from_valid_witness;
    {
        AcirProgram program = create_acir_program(chonk_data);
        auto prover_instance = get_chonk_recursive_verifier_pk(program);
        vk_from_valid_witness = std::make_shared<VerificationKey>(prover_instance->get_precomputed());

        // Prove and verify
        UltraProver_<UltraFlavor> prover(prover_instance, vk_from_valid_witness);
        HonkProof proof = prover.construct_proof();

        auto vk_and_hash = std::make_shared<UltraFlavor::VKAndHash>(vk_from_valid_witness);
        UltraRollupVerifier verifier(vk_and_hash);

        EXPECT_TRUE(verifier.verify_proof(proof).result);
    }

    std::shared_ptr<VerificationKey> vk_from_constraints;
    {
        AcirProgram program = create_acir_program(chonk_data);
        program.witness.clear();
        auto prover_instance = get_chonk_recursive_verifier_pk(program);
        vk_from_constraints = std::make_shared<VerificationKey>(prover_instance->get_precomputed());
    }

    EXPECT_EQ(*vk_from_valid_witness, *vk_from_constraints);
}

TEST_F(ChonkRecursionConstraintTest, GateCountChonkRecursion)
{
    using ChonkData = ChonkRecursionConstraintTest::ChonkData;

    ChonkData chonk_data = ChonkRecursionConstraintTest::get_chonk_data();

    AcirProgram program = create_acir_program(chonk_data);

    ProgramMetadata metadata{ .has_ipa_claim = true, .collect_gates_per_opcode = true };
    auto builder = create_circuit<Builder>(program, metadata);

    // Verify the gate count was recorded
    EXPECT_EQ(program.constraints.gates_per_opcode.size(), 1);

    EXPECT_EQ(program.constraints.gates_per_opcode[0], CHONK_RECURSION_GATES);
}

TEST_F(ChonkRecursionConstraintTest, RejectsWitnessPredicate)
{
    Builder builder;
    RecursionConstraint constraint;
    constraint.proof_type = PROOF_TYPE::CHONK;
    constraint.predicate = WitnessOrConstant<bb::fr>::from_index(0);

    EXPECT_THROW_WITH_MESSAGE((void)create_chonk_recursion_constraints(builder, constraint),
                              "Chonk recursion requires a constant true predicate");
}

TEST_F(ChonkRecursionConstraintTest, WriteVkPopulatesMockVkHash)
{
    ChonkData chonk_data = get_chonk_data();
    AcirProgram program = create_acir_program(chonk_data);
    const uint32_t key_hash_index = program.constraints.chonk_recursion_constraints[0].key_hash;
    const size_t num_inner_public_inputs =
        static_cast<size_t>(chonk_data.mega_vk->num_public_inputs) - PUBLIC_INPUTS_SIZE;
    program.witness.clear();

    auto builder = create_circuit<Builder>(program, { .has_ipa_claim = true });
    using IO = bb::stdlib::recursion::honk::HidingKernelIO<Builder>;
    auto mock_vk = create_mock_honk_vk<MegaZKFlavor, IO>(1 << MegaZKFlavor::VIRTUAL_LOG_N, num_inner_public_inputs);
    EXPECT_EQ(builder.get_variable(key_hash_index), mock_vk->hash());
}
