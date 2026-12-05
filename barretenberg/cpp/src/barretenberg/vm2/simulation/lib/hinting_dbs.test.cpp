#include "barretenberg/vm2/simulation/lib/hinting_dbs.hpp"
#include "barretenberg/aztec/aztec_constants.hpp"
#include "barretenberg/vm2/common/avm_io.hpp"
#include "barretenberg/vm2/common/aztec_types.hpp"
#include "barretenberg/vm2/simulation/interfaces/db.hpp"
#include "barretenberg/vm2/simulation/lib/raw_data_dbs.hpp"
#include "barretenberg/vm2/simulation/testing/mock_dbs.hpp"
#include "barretenberg/vm2/simulation_helper.hpp"
#include "barretenberg/vm2/testing/fixtures.hpp"

#include <algorithm>
#include <cstddef>
#include <cstdlib>
#include <gmock/gmock.h>
#include <gtest/gtest.h>
#include <vector>

namespace bb::avm2::simulation {

using namespace bb::crypto::merkle_tree;
namespace {

class HintingDBsTest : public ::testing::Test {
  protected:
    HintingDBsTest(const AvmProvingInputs& inputs)
        : inputs(inputs)
        , base_contract_db(HintedRawContractDB(inputs.hints))
        , base_merkle_db(HintedRawMerkleDB(inputs.hints))
    {}

    template <typename Hint>
    void compare_hints(const std::vector<Hint>& input_hints, const std::vector<Hint>& collected_hints)
    {
        for (const Hint& input_hint : input_hints) {
            EXPECT_FALSE(std::ranges::find(collected_hints.begin(), collected_hints.end(), input_hint) ==
                         collected_hints.end());
        }

        for (const Hint& collected_hint : collected_hints) {
            EXPECT_FALSE(std::ranges::find(input_hints.begin(), input_hints.end(), collected_hint) ==
                         input_hints.end());
        }
    }

  public:
    AvmProvingInputs inputs;
    HintedRawContractDB base_contract_db;
    HintedRawMerkleDB base_merkle_db;
    HintingContractsDB hinting_contract_db = HintingContractsDB(base_contract_db);
    HintingRawDB hinting_merkle_db = HintingRawDB(base_merkle_db);
};

class HintingDBsMinimalTest : public HintingDBsTest {
  protected:
    HintingDBsMinimalTest()
        : HintingDBsTest(testing::get_minimal_proving_inputs())
    {}
};

// Builds inputs with random hint values whose keys resolve against fresh hinted DBs: contract DB
// hints are keyed by the initial action counter (0, no checkpoint actions happen before the reads)
// and sibling path hints by the starting tree roots (no tree mutations happen before the reads).
AvmProvingInputs make_random_proving_inputs()
{
    AvmProvingInputs inputs;
    ExecutionHints& hints = inputs.hints;

    hints.starting_tree_roots = TreeSnapshots{
        .l1_to_l2_message_tree = { FF::random_element(), 1 },
        .note_hash_tree = { FF::random_element(), 2 },
        .nullifier_tree = { FF::random_element(), 3 },
        .public_data_tree = { FF::random_element(), 4 },
    };

    for (uint64_t i = 0; i < 3; ++i) {
        hints.contract_instances.push_back(ContractInstanceHint{
            .hint_key = 0,
            .address = FF::random_element(),
            .salt = FF::random_element(),
            .deployer = FF::random_element(),
            .current_contract_class_id = FF::random_element(),
            .original_contract_class_id = FF::random_element(),
            .initialization_hash = FF::random_element(),
            .immutables_hash = FF::random_element(),
            .public_keys =
                PublicKeysHint{
                    .npk_m_hash = FF::random_element(),
#ifdef AZTEC_PQ1FR
                    .ivpk_m_hash = FF::random_element(),
#else
                    .ivpk_m = AffinePoint::random_element(),
#endif
                    .ovpk_m_hash = FF::random_element(),
                    .tpk_m_hash = FF::random_element(),
                    .mspk_m_hash = FF::random_element(),
                    .fbpk_m_hash = FF::random_element(),
                },
        });
        hints.contract_classes.push_back(ContractClassHint{
            .hint_key = 0,
            .class_id = FF::random_element(),
            .artifact_hash = FF::random_element(),
            .private_functions_root = FF::random_element(),
            .packed_bytecode = testing::random_bytes(40),
        });
        hints.bytecode_commitments.push_back(BytecodeCommitmentHint{
            .hint_key = 0,
            .class_id = FF::random_element(),
            .commitment = FF::random_element(),
        });
        hints.debug_function_names.push_back(DebugFunctionNameHint{
            .address = FF::random_element(),
            .selector = FF::random_element(),
            .name = "function_" + std::to_string(i),
        });
    }

    uint64_t leaf_index = 0;
    for (auto tree_id : { world_state::MerkleTreeId::PUBLIC_DATA_TREE,
                          world_state::MerkleTreeId::NULLIFIER_TREE,
                          world_state::MerkleTreeId::NOTE_HASH_TREE,
                          world_state::MerkleTreeId::L1_TO_L2_MESSAGE_TREE }) {
        hints.get_sibling_path_hints.push_back(GetSiblingPathHint{
            .hint_key = get_tree_info_helper(tree_id, hints.starting_tree_roots),
            .tree_id = tree_id,
            .index = leaf_index++,
            .path = testing::random_fields(8),
        });
    }

    return inputs;
}

class HintingDBsRandomInputTest : public HintingDBsTest {
  protected:
    HintingDBsRandomInputTest()
        : HintingDBsTest(make_random_proving_inputs())
    {}
};

TEST_F(HintingDBsRandomInputTest, GetContractInstance)
{
    for (const auto& instance_hint : inputs.hints.contract_instances) {
        auto instance = hinting_contract_db.get_contract_instance(instance_hint.address);
        EXPECT_TRUE(instance.has_value());
        EXPECT_EQ(instance.value(), base_contract_db.get_contract_instance(instance_hint.address).value());
    }

    ExecutionHints collected_hints;
    hinting_contract_db.dump_hints(collected_hints);
    compare_hints(inputs.hints.contract_instances, collected_hints.contract_instances);
}

TEST_F(HintingDBsRandomInputTest, GetContractClass)
{
    for (const auto& class_hint : inputs.hints.contract_classes) {
        auto klass = hinting_contract_db.get_contract_class(class_hint.class_id);
        EXPECT_TRUE(klass.has_value());
        EXPECT_THAT(klass.value(), base_contract_db.get_contract_class(class_hint.class_id).value());
    }

    ExecutionHints collected_hints;
    hinting_contract_db.dump_hints(collected_hints);
    compare_hints(inputs.hints.contract_classes, collected_hints.contract_classes);
}

TEST_F(HintingDBsRandomInputTest, GetBytecodeCommitment)
{
    for (const auto& hint : inputs.hints.bytecode_commitments) {
        auto commitment = hinting_contract_db.get_bytecode_commitment(hint.class_id);
        EXPECT_TRUE(commitment.has_value());
        EXPECT_EQ(commitment.value(), base_contract_db.get_bytecode_commitment(hint.class_id).value());
    }

    ExecutionHints collected_hints;
    hinting_contract_db.dump_hints(collected_hints);
    compare_hints(inputs.hints.bytecode_commitments, collected_hints.bytecode_commitments);
}

TEST_F(HintingDBsRandomInputTest, GetDebugFunctionName)
{
    for (const auto& hint : inputs.hints.debug_function_names) {
        auto name = hinting_contract_db.get_debug_function_name(hint.address, hint.selector);
        EXPECT_TRUE(name.has_value());
        EXPECT_EQ(name.value(), base_contract_db.get_debug_function_name(hint.address, hint.selector).value());
    }

    ExecutionHints collected_hints;
    hinting_contract_db.dump_hints(collected_hints);
    compare_hints(inputs.hints.debug_function_names, collected_hints.debug_function_names);
}

TEST_F(HintingDBsMinimalTest, ContractDBCheckpoints)
{
    // The minimal tx has one create and one commit. The conditionals are in case the minimal tx ever changes, bricking
    // this test:
    if (inputs.hints.contract_db_create_checkpoint_hints.size() == 1) {
        // The hinting db will cause the underlying base db to push a checkpoint onto the stack and increment the action
        // counter:
        hinting_contract_db.create_checkpoint();
        if (inputs.hints.contract_db_commit_checkpoint_hints.size() == 1) {
            hinting_contract_db.commit_checkpoint();
        }
    }
    ExecutionHints collected_hints;
    hinting_contract_db.dump_hints(collected_hints);
    compare_hints(inputs.hints.contract_db_create_checkpoint_hints,
                  collected_hints.contract_db_create_checkpoint_hints);
    compare_hints(inputs.hints.contract_db_commit_checkpoint_hints,
                  collected_hints.contract_db_commit_checkpoint_hints);
}

TEST_F(HintingDBsRandomInputTest, GetSiblingPath)
{
    for (const auto& hint : inputs.hints.get_sibling_path_hints) {
        auto path = hinting_merkle_db.get_sibling_path(hint.tree_id, hint.index);
        EXPECT_EQ(path, base_merkle_db.get_sibling_path(hint.tree_id, hint.index));
    }

    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);
    compare_hints(inputs.hints.get_sibling_path_hints, collected_hints.get_sibling_path_hints);
}

TEST_F(HintingDBsMinimalTest, MerkleDBCheckpoints)
{
    // The minimal tx has one create and one commit. The conditionals are in case the minimal tx ever changes, bricking
    // this test:
    if (inputs.hints.create_checkpoint_hints.size() == 1) {
        // The hinting db will cause the underlying base db to push a checkpoint onto the stack and increment the action
        // counter:
        hinting_merkle_db.create_checkpoint();
        if (inputs.hints.commit_checkpoint_hints.size() == 1) {
            hinting_merkle_db.commit_checkpoint();
        }
    }
    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);
    compare_hints(inputs.hints.create_checkpoint_hints, collected_hints.create_checkpoint_hints);
    compare_hints(inputs.hints.commit_checkpoint_hints, collected_hints.commit_checkpoint_hints);
}

class MockedHintingDBsTest : public ::testing::Test {
  protected:
    MockedHintingDBsTest() { ON_CALL(base_merkle_db, get_tree_roots).WillByDefault(::testing::Return(mock_tree_info)); }
    ::testing::StrictMock<MockContractDB> base_contract_db;
    ::testing::StrictMock<MockLowLevelMerkleDB> base_merkle_db;
    HintingContractsDB hinting_contract_db = HintingContractsDB(base_contract_db);
    HintingRawDB hinting_merkle_db = HintingRawDB(base_merkle_db);

    TreeSnapshots mock_tree_info = {
        { 1, 2 },
        { 3, 2 },
        { 5, 5 },
        { 7, 3 },
    };
};

TEST_F(MockedHintingDBsTest, GetLowLeaf)
{
    // Mock some slots:
    std::vector<FF> update_preimage_slots = { 1, 2, 4 };
    // get_low_indexed_leaf will call get_tree_roots:
    EXPECT_CALL(base_merkle_db, get_tree_roots).Times(static_cast<int>(update_preimage_slots.size()));
    EXPECT_CALL(base_merkle_db, get_low_indexed_leaf(world_state::MerkleTreeId::PUBLIC_DATA_TREE, ::testing::_))
        .WillRepeatedly([&](world_state::MerkleTreeId, const FF& leaf_slot) {
            for (size_t i = 0; i < update_preimage_slots.size(); ++i) {
                if (leaf_slot == update_preimage_slots[i]) {
                    return GetLowIndexedLeafResponse(true, static_cast<uint64_t>(i));
                }
            }
            throw std::runtime_error("Leaf not found");
        });

    // Call the db:
    for (const auto& update_preimage_slot : update_preimage_slots) {
        hinting_merkle_db.get_low_indexed_leaf(world_state::MerkleTreeId::PUBLIC_DATA_TREE, update_preimage_slot);
    }
    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);

    // Check the collected hints:
    EXPECT_EQ(collected_hints.get_previous_value_index_hints.size(), update_preimage_slots.size());
    EXPECT_THAT(
        collected_hints.get_previous_value_index_hints,
        ::testing::ElementsAreArray({ GetPreviousValueIndexHint{ .hint_key = mock_tree_info.public_data_tree,
                                                                 .tree_id = world_state::MerkleTreeId::PUBLIC_DATA_TREE,
                                                                 .value = update_preimage_slots[0],
                                                                 .index = 0,
                                                                 .already_present = true },
                                      GetPreviousValueIndexHint{ .hint_key = mock_tree_info.public_data_tree,
                                                                 .tree_id = world_state::MerkleTreeId::PUBLIC_DATA_TREE,
                                                                 .value = update_preimage_slots[1],
                                                                 .index = 1,
                                                                 .already_present = true },
                                      GetPreviousValueIndexHint{ .hint_key = mock_tree_info.public_data_tree,
                                                                 .tree_id = world_state::MerkleTreeId::PUBLIC_DATA_TREE,
                                                                 .value = update_preimage_slots[2],
                                                                 .index = 2,
                                                                 .already_present = true } }));
}

TEST_F(MockedHintingDBsTest, GetLeafValue)
{
    // Mock some leaf values:
    std::vector<FF> note_hash_leaf_values = { 11, 22, 44, 88 };
    // get_leaf_value will call get_tree_roots:
    EXPECT_CALL(base_merkle_db, get_tree_roots).Times(static_cast<int>(note_hash_leaf_values.size()));
    EXPECT_CALL(base_merkle_db, get_leaf_value(world_state::MerkleTreeId::NOTE_HASH_TREE, ::testing::_))
        .WillRepeatedly([&](world_state::MerkleTreeId, index_t index) {
            if (index < note_hash_leaf_values.size()) {
                return note_hash_leaf_values[index];
            }
            throw std::runtime_error("Leaf not found");
        });

    // Call the db:
    for (index_t i = 0; i < note_hash_leaf_values.size(); i++) {
        hinting_merkle_db.get_leaf_value(world_state::MerkleTreeId::NOTE_HASH_TREE, i);
    }
    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);

    // Check the collected hints:
    EXPECT_EQ(collected_hints.get_leaf_value_hints.size(), note_hash_leaf_values.size());
    EXPECT_THAT(collected_hints.get_leaf_value_hints,
                ::testing::ElementsAreArray({
                    GetLeafValueHint{ .hint_key = mock_tree_info.note_hash_tree,
                                      .tree_id = world_state::MerkleTreeId::NOTE_HASH_TREE,
                                      .index = 0,
                                      .value = note_hash_leaf_values[0] },
                    GetLeafValueHint{ .hint_key = mock_tree_info.note_hash_tree,
                                      .tree_id = world_state::MerkleTreeId::NOTE_HASH_TREE,
                                      .index = 1,
                                      .value = note_hash_leaf_values[1] },
                    GetLeafValueHint{ .hint_key = mock_tree_info.note_hash_tree,
                                      .tree_id = world_state::MerkleTreeId::NOTE_HASH_TREE,
                                      .index = 2,
                                      .value = note_hash_leaf_values[2] },
                    GetLeafValueHint{ .hint_key = mock_tree_info.note_hash_tree,
                                      .tree_id = world_state::MerkleTreeId::NOTE_HASH_TREE,
                                      .index = 3,
                                      .value = note_hash_leaf_values[3] },
                }));
}

TEST_F(MockedHintingDBsTest, GetLeafPreimagePublicDataTree)
{
    // Mock some leaf values:
    std::vector<PublicDataLeafValue> public_leaf_values = { { 1, 3 }, { 2, 6 }, { 4, 7 } };
    std::vector<IndexedLeaf<PublicDataLeafValue>> public_leaf_preimages = { { public_leaf_values[0], 1, 6 },
                                                                            { public_leaf_values[1], 2, 4 },
                                                                            { public_leaf_values[2], 0, 3 } };
    // get_leaf_preimage_public_data_tree will call get_tree_roots:
    EXPECT_CALL(base_merkle_db, get_tree_roots).Times(static_cast<int>(public_leaf_preimages.size()));
    EXPECT_CALL(base_merkle_db, get_leaf_preimage_public_data_tree(::testing::_)).WillRepeatedly([&](index_t index) {
        if (index < public_leaf_preimages.size()) {
            return public_leaf_preimages[index];
        }
        throw std::runtime_error("Leaf preimage not found");
    });

    // Call the db:
    for (index_t i = 0; i < public_leaf_preimages.size(); i++) {
        hinting_merkle_db.get_leaf_preimage_public_data_tree(i);
    }
    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);

    // Check the collected hints:
    EXPECT_EQ(collected_hints.get_leaf_preimage_hints_public_data_tree.size(), public_leaf_preimages.size());
    EXPECT_THAT(
        collected_hints.get_leaf_preimage_hints_public_data_tree,
        ::testing::ElementsAreArray(
            { GetLeafPreimageHint<PublicDataTreeLeafPreimage>{
                  .hint_key = mock_tree_info.public_data_tree, .index = 0, .leaf_preimage = public_leaf_preimages[0] },
              GetLeafPreimageHint<PublicDataTreeLeafPreimage>{
                  .hint_key = mock_tree_info.public_data_tree, .index = 1, .leaf_preimage = public_leaf_preimages[1] },
              GetLeafPreimageHint<PublicDataTreeLeafPreimage>{ .hint_key = mock_tree_info.public_data_tree,
                                                               .index = 2,
                                                               .leaf_preimage = public_leaf_preimages[2] } }));
}

TEST_F(MockedHintingDBsTest, GetLeafPreimageNullifierTree)
{
    // Mock some leaf values:
    std::vector<NullifierLeafValue> nullifier_leaf_values = { { 1 }, { 2 }, { 4 } };
    std::vector<IndexedLeaf<NullifierLeafValue>> nullifier_leaf_preimages = { { nullifier_leaf_values[0], 1, 6 },
                                                                              { nullifier_leaf_values[1], 2, 4 },
                                                                              { nullifier_leaf_values[2], 0, 3 } };
    // get_leaf_preimage_nullifier_tree will call get_tree_roots:
    EXPECT_CALL(base_merkle_db, get_tree_roots).Times(static_cast<int>(nullifier_leaf_preimages.size()));
    EXPECT_CALL(base_merkle_db, get_leaf_preimage_nullifier_tree(::testing::_)).WillRepeatedly([&](index_t index) {
        if (index < nullifier_leaf_preimages.size()) {
            return nullifier_leaf_preimages[index];
        }
        throw std::runtime_error("Leaf preimage not found");
    });

    // Call the db:
    for (index_t i = 0; i < nullifier_leaf_preimages.size(); i++) {
        hinting_merkle_db.get_leaf_preimage_nullifier_tree(i);
    }
    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);

    // Check the collected hints:
    EXPECT_EQ(collected_hints.get_leaf_preimage_hints_nullifier_tree.size(), nullifier_leaf_preimages.size());
    EXPECT_THAT(
        collected_hints.get_leaf_preimage_hints_nullifier_tree,
        ::testing::ElementsAreArray(
            { GetLeafPreimageHint<NullifierTreeLeafPreimage>{
                  .hint_key = mock_tree_info.nullifier_tree, .index = 0, .leaf_preimage = nullifier_leaf_preimages[0] },
              GetLeafPreimageHint<NullifierTreeLeafPreimage>{
                  .hint_key = mock_tree_info.nullifier_tree, .index = 1, .leaf_preimage = nullifier_leaf_preimages[1] },
              GetLeafPreimageHint<NullifierTreeLeafPreimage>{ .hint_key = mock_tree_info.nullifier_tree,
                                                              .index = 2,
                                                              .leaf_preimage = nullifier_leaf_preimages[2] } }));
}

TEST_F(MockedHintingDBsTest, InsertIndexedLeavesPublicDataTree)
{
    AppendOnlyTreeSnapshot state_before = mock_tree_info.public_data_tree;
    // Mock the leaf values:
    PublicDataLeafValue public_leaf_value = { 4, 7 };
    PublicDataLeafValue low_leaf_value = { 2, 6 };
    SiblingPath mock_path((PUBLIC_DATA_TREE_HEIGHT));
    AppendOnlyTreeSnapshot mock_state_after = { mock_tree_info.public_data_tree.root++,
                                                mock_tree_info.public_data_tree.next_available_leaf_index++ };
    LeafUpdateWitnessData<PublicDataLeafValue> mock_low_witness_data =
        LeafUpdateWitnessData<PublicDataLeafValue>{ { low_leaf_value, 0, 0 }, 0, mock_path };
    // insert_indexed_leaves_public_data_tree will call get_tree_roots and get_tree_info (which itself will call
    // get_tree_roots):
    EXPECT_CALL(base_merkle_db, get_tree_roots).Times(2);
    EXPECT_CALL(base_merkle_db, insert_indexed_leaves_public_data_tree(::testing::_))
        .WillOnce([&](PublicDataLeafValue value) {
            SequentialInsertionResult<PublicDataLeafValue> result = {
                .low_leaf_witness_data = { mock_low_witness_data },
                .insertion_witness_data = { { { value, 1, 6 }, 1, mock_path } }
            };
            mock_tree_info.public_data_tree = mock_state_after;
            return result;
        });

    // Call the db:
    hinting_merkle_db.insert_indexed_leaves_public_data_tree(public_leaf_value);
    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);

    // Check the collected hints:
    EXPECT_EQ(collected_hints.sequential_insert_hints_public_data_tree.size(), 1);
    EXPECT_THAT(collected_hints.sequential_insert_hints_public_data_tree,
                ::testing::ElementsAre(SequentialInsertHint<PublicDataLeafValue>{
                    .hint_key = state_before,
                    .tree_id = world_state::MerkleTreeId::PUBLIC_DATA_TREE,
                    .leaf = public_leaf_value,
                    .low_leaves_witness_data = mock_low_witness_data,
                    .insertion_witness_data = { { public_leaf_value, 1, 6 }, 1, mock_path },
                    .state_after = mock_tree_info.public_data_tree }));
}

TEST_F(MockedHintingDBsTest, InsertIndexedLeavesNullifierTree)
{
    AppendOnlyTreeSnapshot state_before = mock_tree_info.nullifier_tree;
    // Mock the leaf values:
    NullifierLeafValue nullifier = { 4 };
    NullifierLeafValue low_leaf_value = { 2 };
    SiblingPath mock_path((NULLIFIER_TREE_HEIGHT));
    AppendOnlyTreeSnapshot mock_state_after = { mock_tree_info.nullifier_tree.root++,
                                                mock_tree_info.nullifier_tree.next_available_leaf_index++ };
    LeafUpdateWitnessData<NullifierLeafValue> mock_low_witness_data =
        LeafUpdateWitnessData<NullifierLeafValue>{ { low_leaf_value, 0, 0 }, 0, mock_path };
    // insert_indexed_leaves_nullifier_tree will call get_tree_roots and get_tree_info (which itself will call
    // get_tree_roots):
    EXPECT_CALL(base_merkle_db, get_tree_roots).Times(2);
    EXPECT_CALL(base_merkle_db, insert_indexed_leaves_nullifier_tree(::testing::_))
        .WillOnce([&](NullifierLeafValue value) {
            SequentialInsertionResult<NullifierLeafValue> result = { .low_leaf_witness_data = { mock_low_witness_data },
                                                                     .insertion_witness_data = {
                                                                         { { value, 1, 6 }, 1, mock_path } } };
            mock_tree_info.nullifier_tree = mock_state_after;
            return result;
        });

    // Call the db:
    hinting_merkle_db.insert_indexed_leaves_nullifier_tree(nullifier);
    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);

    // Check the collected hints:
    EXPECT_EQ(collected_hints.sequential_insert_hints_nullifier_tree.size(), 1);
    EXPECT_THAT(collected_hints.sequential_insert_hints_nullifier_tree,
                ::testing::ElementsAre(SequentialInsertHint<NullifierLeafValue>{
                    .hint_key = state_before,
                    .tree_id = world_state::MerkleTreeId::NULLIFIER_TREE,
                    .leaf = nullifier,
                    .low_leaves_witness_data = mock_low_witness_data,
                    .insertion_witness_data = { { nullifier, 1, 6 }, 1, mock_path },
                    .state_after = mock_tree_info.nullifier_tree }));
}

TEST_F(MockedHintingDBsTest, AppendLeaves)
{
    // Set initial state:
    AppendOnlyTreeSnapshot initial_state = { 0, 0 };
    mock_tree_info.note_hash_tree = initial_state;
    // Mock the leaf values:
    std::vector<FF> note_hash_leaf_values = { 11, 22, 44, 88 };
    AppendOnlyTreeSnapshot expected_end_state = { 8, 4 };
    TreeSnapshots expected_tree_info_after = mock_tree_info;
    expected_tree_info_after.note_hash_tree = expected_end_state;
    // append_leaves will call get_tree_info at the beginning and end of appending leaves:
    EXPECT_CALL(base_merkle_db, get_tree_roots)
        .WillOnce(::testing::Return(mock_tree_info))
        .WillOnce(::testing::Return(expected_tree_info_after));
    EXPECT_CALL(base_merkle_db, append_leaves(world_state::MerkleTreeId::NOTE_HASH_TREE, ::testing::_)).Times(1);

    // Call the db:
    hinting_merkle_db.append_leaves(world_state::MerkleTreeId::NOTE_HASH_TREE, note_hash_leaf_values);
    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);

    // Check the collected hints - one hint for all leaves:
    EXPECT_EQ(collected_hints.append_leaves_hints.size(), 1);
    EXPECT_THAT(collected_hints.append_leaves_hints,
                ::testing::ElementsAre(AppendLeavesHint{ .hint_key = initial_state,
                                                         .state_after = expected_end_state,
                                                         .tree_id = world_state::MerkleTreeId::NOTE_HASH_TREE,
                                                         .leaves = note_hash_leaf_values }));
}

TEST_F(MockedHintingDBsTest, MerkleDBCheckpoints)
{
    uint32_t mock_checkpoint_id = 0;
    EXPECT_CALL(base_merkle_db, get_checkpoint_id)
        .WillOnce(::testing::Invoke([&]() { return mock_checkpoint_id; }))
        .WillOnce(::testing::Invoke([&]() { return ++mock_checkpoint_id; }))
        .WillOnce(::testing::Invoke([&]() { return mock_checkpoint_id; }))
        .WillOnce(::testing::Invoke([&]() { return ++mock_checkpoint_id; }));
    ;
    EXPECT_CALL(base_merkle_db, create_checkpoint).Times(2);
    // Call the db:
    hinting_merkle_db.create_checkpoint();
    hinting_merkle_db.create_checkpoint();

    EXPECT_CALL(base_merkle_db, get_checkpoint_id)
        .WillOnce(::testing::Invoke([&]() { return mock_checkpoint_id; }))
        .WillOnce(::testing::Invoke([&]() { return --mock_checkpoint_id; }));
    EXPECT_CALL(base_merkle_db, commit_checkpoint).Times(1);
    hinting_merkle_db.commit_checkpoint();

    // revert_checkpoint will call get_tree_roots before and after calling the underlying db::
    EXPECT_CALL(base_merkle_db, get_tree_roots).Times(2);

    EXPECT_CALL(base_merkle_db, get_checkpoint_id)
        .WillOnce(::testing::Invoke([&]() { return mock_checkpoint_id; }))
        .WillOnce(::testing::Invoke([&]() { return --mock_checkpoint_id; }));
    EXPECT_CALL(base_merkle_db, revert_checkpoint).Times(1);
    hinting_merkle_db.revert_checkpoint();
    ExecutionHints collected_hints;
    hinting_merkle_db.dump_hints(collected_hints);

    // Check the collected hints:
    EXPECT_EQ(collected_hints.create_checkpoint_hints.size(), 2);
    EXPECT_EQ(collected_hints.commit_checkpoint_hints.size(), 1);
    EXPECT_EQ(collected_hints.revert_checkpoint_hints.size(), 1);
    mock_checkpoint_id = 0;
    uint32_t mock_action_counter = 0;
    EXPECT_THAT(collected_hints.create_checkpoint_hints,
                ::testing::ElementsAreArray({ CreateCheckpointHint{
                                                  .action_counter = mock_action_counter++,
                                                  .old_checkpoint_id = mock_checkpoint_id,
                                                  .new_checkpoint_id = ++mock_checkpoint_id,
                                              },
                                              CreateCheckpointHint{
                                                  .action_counter = mock_action_counter++,
                                                  .old_checkpoint_id = mock_checkpoint_id,
                                                  .new_checkpoint_id = ++mock_checkpoint_id,
                                              } }));
    EXPECT_THAT(collected_hints.commit_checkpoint_hints,
                ::testing::ElementsAre(CommitCheckpointHint{
                    .action_counter = mock_action_counter++,
                    .old_checkpoint_id = mock_checkpoint_id,
                    .new_checkpoint_id = --mock_checkpoint_id,
                }));
    EXPECT_THAT(collected_hints.revert_checkpoint_hints,
                ::testing::ElementsAre(RevertCheckpointHint{
                    .action_counter = mock_action_counter++,
                    .old_checkpoint_id = mock_checkpoint_id,
                    .new_checkpoint_id = --mock_checkpoint_id,
                    .state_before = mock_tree_info,
                    .state_after = mock_tree_info,
                }));
}

} // namespace
} // namespace bb::avm2::simulation
