#include "world_state/world_state.hpp"
#include "common/aztec_constants.hpp"
#include "field/field_element.hpp"
#include "merkle_tree/fixtures.hpp"
#include "merkle_tree/indexed_leaf.hpp"
#include "merkle_tree/response.hpp"
#include "merkle_tree/tree_meta.hpp"
#include "world_state/canonical_genesis.hpp"
#include "world_state/fork.hpp"
#include "world_state/types.hpp"
#include <array>
#include <cstdint>
#include <filesystem>
#include <gtest/gtest.h>
#include <optional>
#include <stdexcept>
#include <sys/types.h>
#include <unordered_map>

using namespace azteclabs::wsdb::world_state;
using namespace azteclabs::wsdb::merkle_tree;

class WorldStateTest : public testing::Test {
  protected:
    void SetUp() override
    {
        data_dir = random_temp_directory();
        std::filesystem::create_directories(data_dir);
    }

    void TearDown() override { std::filesystem::remove_all(data_dir); }

    static std::string data_dir;
    uint64_t map_size = 10240;
    uint64_t thread_pool_size = 1;

    // TODO(): https://github.com/AztecProtocol/aztec-packages/issues/8084
    std::unordered_map<MerkleTreeId, uint32_t> tree_heights{
        { MerkleTreeId::NULLIFIER_TREE, NULLIFIER_TREE_HEIGHT },
        { MerkleTreeId::NOTE_HASH_TREE, NOTE_HASH_TREE_HEIGHT },
        { MerkleTreeId::PUBLIC_DATA_TREE, PUBLIC_DATA_TREE_HEIGHT },
        { MerkleTreeId::L1_TO_L2_MESSAGE_TREE, L1_TO_L2_MSG_TREE_HEIGHT },
        { MerkleTreeId::ARCHIVE, ARCHIVE_HEIGHT },
    };
    std::unordered_map<MerkleTreeId, index_t> tree_prefill{
        { MerkleTreeId::NULLIFIER_TREE, 128 },
        { MerkleTreeId::PUBLIC_DATA_TREE, 128 },
    };
    uint32_t initial_header_generator_point = DOM_SEP__BLOCK_HEADER_HASH;
};

std::string WorldStateTest::data_dir;

// A test that pins Poseidon2 roots (or the Poseidon2 genesis tail, next = 0) does not apply to a pq1-fr build; the
// Pq1Fr* tests at the end of this file pin the pq1-fr values instead.
#ifdef AZTEC_PQ1FR
#define SKIP_IF_PQ1FR() GTEST_SKIP() << "pins Poseidon2 tree roots; see the Pq1Fr tests"
#else
#define SKIP_IF_PQ1FR() (void)0
#endif

template <typename Leaf>
void assert_leaf_status(
    const WorldState& ws, WorldStateRevision revision, MerkleTreeId tree_id, index_t leaf_index, bool exists)
{
    std::optional<Leaf> leaf = ws.get_leaf<Leaf>(revision, tree_id, leaf_index);
    // TODO(#17755): Unwritten leaves at valid indices (index <= max_index) now return 0-value leaves with a message in
    // the response from the tree, so leaf.has_value() is always true:
    EXPECT_EQ(leaf.has_value(), true);
    if (exists) {
        EXPECT_NE(leaf.value(), fr::zero());
    } else {
        EXPECT_EQ(leaf.value(), fr::zero());
    }
}

template <typename Leaf>
void assert_leaf_value(const WorldState& ws,
                       WorldStateRevision revision,
                       MerkleTreeId tree_id,
                       index_t leaf_index,
                       const Leaf& expected_value)
{
    std::optional<Leaf> leaf = ws.get_leaf<Leaf>(revision, tree_id, leaf_index);
    EXPECT_EQ(leaf.has_value(), true);
    EXPECT_EQ(leaf.value(), expected_value);
}

template <typename Leaf>
void assert_leaf_exists(
    const WorldState& ws, WorldStateRevision revision, MerkleTreeId tree_id, const Leaf& expected_value, bool exists)
{
    std::vector<std::optional<index_t>> indices;
    ws.find_leaf_indices<Leaf>(revision, tree_id, { expected_value }, indices);
    EXPECT_EQ(indices.size(), 1);
    EXPECT_EQ(indices[0].has_value(), exists);
}

template <typename Leaf>
void assert_leaf_index(
    const WorldState& ws, WorldStateRevision revision, MerkleTreeId tree_id, const Leaf& value, index_t expected_index)
{
    std::vector<std::optional<index_t>> indices;
    ws.find_leaf_indices<Leaf>(revision, tree_id, { value }, indices);
    EXPECT_EQ(indices.size(), 1);
    EXPECT_TRUE(indices[0].has_value());
    if (!indices[0].has_value()) {
        return;
    }
    EXPECT_EQ(indices[0].value(), expected_index);
}

void assert_tree_size(const WorldState& ws, WorldStateRevision revision, MerkleTreeId tree_id, size_t expected_size)
{
    auto info = ws.get_tree_info(revision, tree_id);
    EXPECT_EQ(info.meta.size, expected_size);
}

void assert_sibling_path(
    const WorldState& ws, WorldStateRevision revision, MerkleTreeId tree_id, fr root, fr leaf, index_t index)
{
    auto sibling_path = ws.get_sibling_path(revision, tree_id, index);
    fr left;
    fr right;
    fr hash = leaf;
    // Pick the merkle-pair hasher that matches the target tree.
    auto hash_pair_for_tree = [tree_id](const fr& l, const fr& r) -> fr {
        using namespace aztec;
        switch (tree_id) {
        case MerkleTreeId::NULLIFIER_TREE:
            return NullifierTreeHashPolicy::hash_pair(l, r);
        case MerkleTreeId::PUBLIC_DATA_TREE:
            return PublicDataTreeHashPolicy::hash_pair(l, r);
        case MerkleTreeId::NOTE_HASH_TREE:
            return NoteHashTreeHashPolicy::hash_pair(l, r);
        case MerkleTreeId::L1_TO_L2_MESSAGE_TREE:
            return L1ToL2TreeHashPolicy::hash_pair(l, r);
        default:
            return ArchiveTreeHashPolicy::hash_pair(l, r);
        }
    };
    for (const auto& node : sibling_path) {
        if (index % 2 == 0) {
            left = hash;
            right = node;
        } else {
            left = node;
            right = hash;
        }

        hash = hash_pair_for_tree(left, right);
        index >>= 1;
    }

    EXPECT_EQ(hash, root);
}

void assert_fork_state_unchanged(const WorldState& ws,
                                 Fork::Id forkId,
                                 bool includeUncommitted,
                                 const std::vector<MerkleTreeId>& trees = { MerkleTreeId::NULLIFIER_TREE,
                                                                            MerkleTreeId::NOTE_HASH_TREE,
                                                                            MerkleTreeId::PUBLIC_DATA_TREE,
                                                                            MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
                                                                            MerkleTreeId::ARCHIVE })
{

    for (auto tree_id : trees) {
        auto canonical_tree_info = ws.get_tree_info(
            WorldStateRevision{ .blockNumber = LATEST_BLOCK, .includeUncommitted = includeUncommitted }, tree_id);
        auto fork_tree_info = ws.get_tree_info(
            WorldStateRevision{
                .forkId = forkId,
                .blockNumber = LATEST_BLOCK,
                .includeUncommitted = includeUncommitted,
            },
            tree_id);

        EXPECT_EQ(canonical_tree_info.meta, fork_tree_info.meta);
    }
}

TEST_F(WorldStateTest, GetInitialTreeInfoForAllTrees)
{
    SKIP_IF_PQ1FR();
    // The canonical genesis of a production network: the protocol contracts' registration nullifiers seeded into an
    // otherwise empty world state. The roots asserted below are measured from the same artifacts as the seeds and
    // travel with them in genesis_protocol_nullifiers.hpp, so the two cannot drift apart.
    std::vector<fr> prefilled_nullifiers = genesis_protocol_nullifiers();
    WorldState ws(thread_pool_size,
                  data_dir,
                  map_size,
                  tree_heights,
                  tree_prefill,
                  std::vector<PublicDataLeafValue>(),
                  prefilled_nullifiers,
                  initial_header_generator_point);

    {
        auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::NULLIFIER_TREE);
        // The prefilled nullifiers replace padding leaves inside the 128-leaf initial prefill region rather than being
        // appended, so the tree size stays 128 while the root reflects the seeded values.
        EXPECT_EQ(info.meta.size, 128);
        EXPECT_EQ(info.meta.depth, tree_heights.at(MerkleTreeId::NULLIFIER_TREE));
        EXPECT_EQ(info.meta.root, genesis_nullifier_tree_root());
    }

    {
        auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::NOTE_HASH_TREE);
        EXPECT_EQ(info.meta.size, 0);
        EXPECT_EQ(info.meta.depth, tree_heights.at(MerkleTreeId::NOTE_HASH_TREE));
        EXPECT_EQ(info.meta.root, fr("0x2590f2aab19dd791700b4a43d3f52bb88ef2409a3731da8e848663559202e4c6"));
    }

    {
        auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::PUBLIC_DATA_TREE);
        EXPECT_EQ(info.meta.size, 128);
        EXPECT_EQ(info.meta.depth, tree_heights.at(MerkleTreeId::PUBLIC_DATA_TREE));
        EXPECT_EQ(info.meta.root, fr("0x1bef38b621017d3c7416663d0cd81369424560710526a3fbaaec13e356b9d084"));
    }

    {
        auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::L1_TO_L2_MESSAGE_TREE);
        EXPECT_EQ(info.meta.size, 0);
        EXPECT_EQ(info.meta.depth, tree_heights.at(MerkleTreeId::L1_TO_L2_MESSAGE_TREE));
        EXPECT_EQ(info.meta.root, fr("0x0fef6d80d31109ddb56d6b3f607cbc9c0af0bff3ea0d43e8f278983c64c11f7a"));
    }

    {
        auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE);
        EXPECT_EQ(info.meta.size, 1);
        EXPECT_EQ(info.meta.depth, tree_heights.at(MerkleTreeId::ARCHIVE));
        // this is the expected archive tree root at genesis
        EXPECT_EQ(info.meta.root, genesis_archive_root());

        // The leaf at index 0 is the genesis block hash.
        assert_leaf_value(ws, committed_revision(), MerkleTreeId::ARCHIVE, 0, genesis_block_header_hash());
    }
}

TEST_F(WorldStateTest, GetInitialTreeInfoWithPrefilledNullifiers)
{
    SKIP_IF_PQ1FR();
    // Prefilled nullifier leaves must be unique and strictly increasing, and larger than the padding leaves that fill
    // the initial 128-leaf prefill region (whose keys are the low integers 0..127), so we use full-size field values.
    std::vector<fr> prefilled_nullifiers = {
        fr("0x073b5e41abe9d7f8466bca9c81c9572b558f953bbd70081317f6a80ac65f3dd5"),
        fr("0x0d99507b7ecac720c73bf197a0e7366a5ed80c1c1b0afe8ff8c6ecc7b5a7aefe"),
        fr("0x1c0bf82e0c51834780e61ef091b17e3a1d39ae891db7a70bfdb5221f134996ac"),
    };

    std::string data_dir_prefilled = random_temp_directory();
    std::filesystem::create_directories(data_dir_prefilled);

    WorldState ws_prefilled(thread_pool_size,
                            data_dir_prefilled,
                            map_size,
                            tree_heights,
                            tree_prefill,
                            std::vector<PublicDataLeafValue>(),
                            prefilled_nullifiers,
                            initial_header_generator_point);

    // Baseline world state with no prefilled nullifiers (the canonical empty genesis).
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    auto prefilled = ws_prefilled.get_tree_info(committed_revision(), MerkleTreeId::NULLIFIER_TREE);
    auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::NULLIFIER_TREE);

    // The prefilled nullifiers occupy the last slots of the 128-leaf initial prefill region (they replace padding
    // leaves rather than being appended), so the tree size stays 128 for both.
    EXPECT_EQ(prefilled.meta.size, 128);
    EXPECT_EQ(info.meta.size, 128);

    // Seeding the nullifiers changes the nullifier-tree root away from the empty-genesis baseline.
    EXPECT_NE(prefilled.meta.root, info.meta.root);
    // The empty-genesis baseline root is unchanged from the canonical value, confirming that a default (empty)
    // prefilled-nullifiers list leaves the genesis nullifier-tree root bit-identical to today.
    EXPECT_EQ(info.meta.root, fr("0x18935581a8ed73d08ffd00386fba55ba6c89f3ab848a76b8fedfa9034cee0454"));

    // The seeded nullifiers are present in the tree.
    for (const auto& nullifier : prefilled_nullifiers) {
        assert_leaf_exists<NullifierLeafValue>(
            ws_prefilled, committed_revision(), MerkleTreeId::NULLIFIER_TREE, NullifierLeafValue(nullifier), true);
    }

    std::filesystem::remove_all(data_dir_prefilled);
}

TEST_F(WorldStateTest, GetInitialTreeInfoWithPrefilledPublicData)
{
    std::string data_dir_prefilled = random_temp_directory();
    std::filesystem::create_directories(data_dir_prefilled);

    std::vector<PublicDataLeafValue> prefilled_values = { PublicDataLeafValue(1000, 2000),
                                                          PublicDataLeafValue(3000, 4000) };

    WorldState ws_prefilled(thread_pool_size,
                            data_dir_prefilled,
                            map_size,
                            tree_heights,
                            tree_prefill,
                            prefilled_values,
                            std::vector<fr>(),
                            initial_header_generator_point);

    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    {
        auto prefilled = ws_prefilled.get_tree_info(committed_revision(), MerkleTreeId::NULLIFIER_TREE);
        auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::NULLIFIER_TREE);
        EXPECT_EQ(prefilled.meta.size, info.meta.size);
        EXPECT_EQ(prefilled.meta.depth, info.meta.depth);
        EXPECT_EQ(prefilled.meta.root, info.meta.root);
    }

    {
        auto prefilled = ws_prefilled.get_tree_info(committed_revision(), MerkleTreeId::NOTE_HASH_TREE);
        auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::NOTE_HASH_TREE);
        EXPECT_EQ(prefilled.meta.size, info.meta.size);
        EXPECT_EQ(prefilled.meta.depth, info.meta.depth);
        EXPECT_EQ(prefilled.meta.root, info.meta.root);
    }

    {
        auto prefilled = ws_prefilled.get_tree_info(committed_revision(), MerkleTreeId::PUBLIC_DATA_TREE);
        auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::PUBLIC_DATA_TREE);
        EXPECT_EQ(prefilled.meta.size, info.meta.size);
        EXPECT_EQ(prefilled.meta.depth, info.meta.depth);
        // Public data tree roots are different.
        EXPECT_NE(prefilled.meta.root, info.meta.root);

        // Prefilled values are appended at the end.
        {
            auto leaf = ws_prefilled.get_indexed_leaf<PublicDataLeafValue>(
                uncommitted_revision(), MerkleTreeId::PUBLIC_DATA_TREE, prefilled.meta.size - 2);
            EXPECT_EQ(leaf.value().leaf, prefilled_values[0]);
        }
        {
            auto leaf = ws_prefilled.get_indexed_leaf<PublicDataLeafValue>(
                uncommitted_revision(), MerkleTreeId::PUBLIC_DATA_TREE, prefilled.meta.size - 1);
            EXPECT_EQ(leaf.value().leaf, prefilled_values[1]);
        }
    }

    {
        auto prefilled = ws_prefilled.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE);
        auto info = ws.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE);
        EXPECT_EQ(prefilled.meta.size, info.meta.size);
        EXPECT_EQ(prefilled.meta.depth, info.meta.depth);
        // Archive tree roots are different.
        EXPECT_NE(prefilled.meta.root, info.meta.root);
    }
}

TEST_F(WorldStateTest, GetStateReference)
{
    SKIP_IF_PQ1FR();
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    {
        auto state_ref = ws.get_state_reference(committed_revision());
        {
            auto snapshot = state_ref.at(MerkleTreeId::NULLIFIER_TREE);
            EXPECT_EQ(snapshot,
                      std::make_pair(fr("0x18935581a8ed73d08ffd00386fba55ba6c89f3ab848a76b8fedfa9034cee0454"), 128UL));
        }

        {
            auto snapshot = state_ref.at(MerkleTreeId::NOTE_HASH_TREE);
            EXPECT_EQ(snapshot,
                      std::make_pair(fr("0x2590f2aab19dd791700b4a43d3f52bb88ef2409a3731da8e848663559202e4c6"), 0UL));
        }

        {
            auto snapshot = state_ref.at(MerkleTreeId::PUBLIC_DATA_TREE);
            EXPECT_EQ(snapshot,
                      std::make_pair(fr("0x1bef38b621017d3c7416663d0cd81369424560710526a3fbaaec13e356b9d084"), 128UL));
        }

        {
            auto snapshot = state_ref.at(MerkleTreeId::L1_TO_L2_MESSAGE_TREE);
            EXPECT_EQ(snapshot,
                      std::make_pair(fr("0x0fef6d80d31109ddb56d6b3f607cbc9c0af0bff3ea0d43e8f278983c64c11f7a"), 0UL));
        }
    }

    {
        ws.append_leaves<fr>(MerkleTreeId::NOTE_HASH_TREE, { 1 });

        auto state_ref = ws.get_state_reference(uncommitted_revision());
        {
            auto snapshot = state_ref.at(MerkleTreeId::NULLIFIER_TREE);
            EXPECT_EQ(snapshot,
                      std::make_pair(fr("0x18935581a8ed73d08ffd00386fba55ba6c89f3ab848a76b8fedfa9034cee0454"), 128UL));
        }

        {
            auto snapshot = state_ref.at(MerkleTreeId::NOTE_HASH_TREE);
            EXPECT_EQ(snapshot,
                      std::make_pair(fr("0x278449ce779093eaaa1bd9fc608f7ed7b595417710e2baf359e1488650967f47"), 1UL));
        }

        {
            auto snapshot = state_ref.at(MerkleTreeId::PUBLIC_DATA_TREE);
            EXPECT_EQ(snapshot,
                      std::make_pair(fr("0x1bef38b621017d3c7416663d0cd81369424560710526a3fbaaec13e356b9d084"), 128UL));
        }

        {
            auto snapshot = state_ref.at(MerkleTreeId::L1_TO_L2_MESSAGE_TREE);
            EXPECT_EQ(snapshot,
                      std::make_pair(fr("0x0fef6d80d31109ddb56d6b3f607cbc9c0af0bff3ea0d43e8f278983c64c11f7a"), 0UL));
        }
    }
}

TEST_F(WorldStateTest, GetInitialStateReference)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    auto before_commit = ws.get_initial_state_reference();
    ws.append_leaves<fr>(MerkleTreeId::NOTE_HASH_TREE, { 1 });
    WorldStateStatusFull status;
    ws.commit(status);

    auto after_commit = ws.get_initial_state_reference();

    EXPECT_EQ(before_commit, after_commit);
}

TEST_F(WorldStateTest, AppendOnlyTrees)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    // the trees that start out empty
    std::vector tree_ids{ MerkleTreeId::NOTE_HASH_TREE, MerkleTreeId::L1_TO_L2_MESSAGE_TREE };

    for (auto tree_id : tree_ids) {
        auto initial = ws.get_tree_info(committed_revision(), tree_id);
        assert_leaf_status<fr>(ws, committed_revision(), tree_id, 0, false);

        ws.append_leaves<fr>(tree_id, { fr(42) });
        assert_leaf_value(ws, uncommitted_revision(), tree_id, 0, fr(42));
        assert_leaf_status<fr>(ws, committed_revision(), tree_id, 0, false);
        assert_leaf_index(ws, uncommitted_revision(), tree_id, fr(42), 0);

        auto uncommitted = ws.get_tree_info(uncommitted_revision(), tree_id);
        // uncommitted state diverges from committed state
        EXPECT_EQ(uncommitted.meta.size, initial.meta.size + 1);
        EXPECT_NE(uncommitted.meta.root, initial.meta.root);

        assert_sibling_path(ws, uncommitted_revision(), tree_id, uncommitted.meta.root, fr(42), 0);

        auto committed = ws.get_tree_info(committed_revision(), tree_id);
        EXPECT_EQ(committed.meta.size, initial.meta.size);
        EXPECT_EQ(committed.meta.root, initial.meta.root);

        WorldStateStatusFull status;
        ws.commit(status);
        assert_leaf_value(ws, committed_revision(), tree_id, 0, fr(42));
        assert_leaf_index(ws, committed_revision(), tree_id, fr(42), 0);

        auto after_commit = ws.get_tree_info(committed_revision(), tree_id);
        // commiting updates the committed state
        EXPECT_EQ(after_commit.meta.size, uncommitted.meta.size);
        EXPECT_EQ(after_commit.meta.root, uncommitted.meta.root);

        assert_sibling_path(ws, committed_revision(), tree_id, after_commit.meta.root, fr(42), 0);

        ws.append_leaves<fr>(tree_id, { fr(43) });
        assert_leaf_value(ws, uncommitted_revision(), tree_id, 1, fr(43));
        assert_leaf_status<fr>(ws, committed_revision(), tree_id, 1, false);
        assert_leaf_index(ws, uncommitted_revision(), tree_id, fr(43), 1);

        auto before_rollback = ws.get_tree_info(uncommitted_revision(), tree_id);
        EXPECT_EQ(before_rollback.meta.size, after_commit.meta.size + 1);
        EXPECT_NE(before_rollback.meta.root, after_commit.meta.root);

        ws.rollback();
        assert_leaf_status<fr>(ws, uncommitted_revision(), tree_id, 1, false);
        assert_leaf_status<fr>(ws, committed_revision(), tree_id, 1, false);

        auto after_rollback = ws.get_tree_info(committed_revision(), tree_id);
        // rollback restores the committed state
        EXPECT_EQ(after_rollback.meta.size, after_commit.meta.size);
        EXPECT_EQ(after_rollback.meta.root, after_commit.meta.root);
    }
}

TEST_F(WorldStateTest, AppendOnlyAllowDuplicates)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    // the trees that start out empty
    std::vector tree_ids{
        MerkleTreeId::NOTE_HASH_TREE,
        MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
    };

    for (auto tree_id : tree_ids) {
        ws.append_leaves<fr>(tree_id, { fr(42), fr(42) });
        ws.append_leaves<fr>(tree_id, { fr(42) });

        assert_leaf_value(ws, uncommitted_revision(), tree_id, 0, fr(42));
        assert_leaf_value(ws, uncommitted_revision(), tree_id, 1, fr(42));
        assert_leaf_value(ws, uncommitted_revision(), tree_id, 2, fr(42));

        WorldStateStatusFull status;
        ws.commit(status);

        assert_leaf_value(ws, committed_revision(), tree_id, 0, fr(42));
        assert_leaf_value(ws, committed_revision(), tree_id, 1, fr(42));
        assert_leaf_value(ws, committed_revision(), tree_id, 2, fr(42));
    }
}

TEST_F(WorldStateTest, NullifierTree)
{
    SKIP_IF_PQ1FR();
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    auto tree_id = MerkleTreeId::NULLIFIER_TREE;
    NullifierLeafValue test_nullifier(142);

    auto predecessor_of_142 = ws.find_low_leaf_index(committed_revision(), tree_id, test_nullifier.get_key());
    EXPECT_EQ(predecessor_of_142, GetLowIndexedLeafResponse(false, 127UL));

    ws.append_leaves<NullifierLeafValue>(tree_id, { test_nullifier });
    assert_leaf_value(ws, uncommitted_revision(), tree_id, 128, test_nullifier);

    WorldStateStatusFull status;
    ws.commit(status);

    auto test_leaf = ws.get_indexed_leaf<NullifierLeafValue>(committed_revision(), tree_id, 128);
    // at this point 142 should be the biggest leaf so it wraps back to 0
    EXPECT_TRUE(test_leaf.has_value());
    EXPECT_EQ(test_leaf.value(), IndexedLeaf(test_nullifier, 0, 0));

    auto predecessor_of_142_again = ws.find_low_leaf_index(committed_revision(), tree_id, test_nullifier.get_key());
    EXPECT_EQ(predecessor_of_142_again, GetLowIndexedLeafResponse(true, 128UL));

    auto predecessor_of_143 = ws.find_low_leaf_index(committed_revision(), tree_id, 143);
    EXPECT_EQ(predecessor_of_143,
              GetLowIndexedLeafResponse(false, 128UL)); // predecessor is going to be nullifier 142 on slot 127

    auto info = ws.get_tree_info(committed_revision(), tree_id);
    assert_sibling_path(ws,
                        committed_revision(),
                        tree_id,
                        info.meta.root,
                        aztec::NullifierTreeHashPolicy::hash(test_leaf.value().get_hash_inputs()),
                        128);
}

TEST_F(WorldStateTest, NullifierTreeDuplicates)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    auto tree_id = MerkleTreeId::NULLIFIER_TREE;
    NullifierLeafValue test_nullifier(142);

    ws.append_leaves<NullifierLeafValue>(tree_id, { test_nullifier });
    WorldStateStatusFull status;
    ws.commit(status);

    assert_tree_size(ws, committed_revision(), tree_id, 129);
    EXPECT_THROW(ws.append_leaves<NullifierLeafValue>(tree_id, { test_nullifier }), std::runtime_error);
    assert_tree_size(ws, committed_revision(), tree_id, 129);
}

TEST_F(WorldStateTest, NullifierBatchInsert)
{
    SKIP_IF_PQ1FR();
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    auto response = ws.batch_insert_indexed_leaves<NullifierLeafValue>(
        MerkleTreeId::NULLIFIER_TREE, { NullifierLeafValue(150), NullifierLeafValue(142), NullifierLeafValue(180) }, 2);

    std::vector<std::pair<NullifierLeafValue, index_t>> expected_sorted_leaves = { { NullifierLeafValue(180), 2 },
                                                                                   { NullifierLeafValue(150), 0 },
                                                                                   { NullifierLeafValue(142), 1 } };
    EXPECT_EQ(response.sortedLeaves, expected_sorted_leaves);

    {
        // insertion happens in descending order, but keeping original indices
        // first insert leaf 180, at index 130 (tree had size 127, 180 is the third item => 127 + 3)
        // predecessor will be 127, currently linked to head of the list (0)
        auto low_leaf = response.lowLeafWitnessData[0];
        auto expected_low_leaf = IndexedLeaf(NullifierLeafValue(127), 0, fr(0));
        EXPECT_EQ(low_leaf.index, 127);
        EXPECT_EQ(low_leaf.leaf, expected_low_leaf);
    }

    {
        // insert 150 on position 128 (127 + 1)
        // predecessor will be 127 linked to 180
        auto low_leaf = response.lowLeafWitnessData[1];
        auto expected_low_leaf = IndexedLeaf(NullifierLeafValue(127), 130, fr(180));
        EXPECT_EQ(low_leaf.index, 127);
        EXPECT_EQ(low_leaf.leaf, expected_low_leaf);
    }

    {
        // finally, insert 142 on position 129(127 + 2)
        // prededecessor will be 127 linked to 150
        auto low_leaf = response.lowLeafWitnessData[2];
        auto expected_low_leaf = IndexedLeaf(NullifierLeafValue(127), 128, fr(150));
        EXPECT_EQ(low_leaf.index, 127);
        EXPECT_EQ(low_leaf.leaf, expected_low_leaf);
    }
}

TEST_F(WorldStateTest, FailedIndexedInsertionsLeaveTheForkUnchanged)
{
    // Failed insertions that repeat 150 sit between inserting 150 and 160: the later witnesses and state must match a
    // world state that never saw them.
    std::string clean_dir = random_temp_directory();
    std::filesystem::create_directories(clean_dir);
    {
        WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
        WorldState clean(
            thread_pool_size, clean_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
        auto id = MerkleTreeId::NULLIFIER_TREE;
        ws.batch_insert_indexed_leaves<NullifierLeafValue>(id, { NullifierLeafValue(150) }, 0);
        clean.batch_insert_indexed_leaves<NullifierLeafValue>(id, { NullifierLeafValue(150) }, 0);

        EXPECT_THROW(ws.batch_insert_indexed_leaves<NullifierLeafValue>(
                         id, { NullifierLeafValue(170), NullifierLeafValue(150) }, 1),
                     std::runtime_error);
        EXPECT_THROW(
            ws.insert_indexed_leaves<NullifierLeafValue>(id, { NullifierLeafValue(180), NullifierLeafValue(150) }),
            std::runtime_error);

        auto batch = ws.batch_insert_indexed_leaves<NullifierLeafValue>(id, { NullifierLeafValue(160) }, 0);
        auto clean_batch = clean.batch_insert_indexed_leaves<NullifierLeafValue>(id, { NullifierLeafValue(160) }, 0);
        EXPECT_EQ(batch.lowLeafWitnessData, clean_batch.lowLeafWitnessData);
        auto sequential = ws.insert_indexed_leaves<NullifierLeafValue>(id, { NullifierLeafValue(175) });
        auto clean_sequential = clean.insert_indexed_leaves<NullifierLeafValue>(id, { NullifierLeafValue(175) });
        EXPECT_EQ(sequential.lowLeafWitnessData, clean_sequential.lowLeafWitnessData);
        EXPECT_EQ(sequential.insertionWitnessData, clean_sequential.insertionWitnessData);
        EXPECT_EQ(ws.get_state_reference(uncommitted_revision()), clean.get_state_reference(uncommitted_revision()));
    }
    std::filesystem::remove_all(clean_dir);
}

TEST_F(WorldStateTest, CommitReportsTheStatusSummary)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    ws.append_leaves<fr>(MerkleTreeId::NOTE_HASH_TREE, { fr(42) });

    WorldStateStatusFull status;
    status.summary = {
        .unfinalizedBlockNumber = 99, .finalizedBlockNumber = 99, .oldestHistoricalBlock = 99, .treesAreSynched = false
    };
    EXPECT_TRUE(ws.commit(status).first);

    WorldStateStatusSummary expected;
    ws.get_status_summary(expected);
    EXPECT_EQ(status.summary, expected);
}

TEST_F(WorldStateTest, EmptySlotsOfABatchReadAsTheEmptyLeaf)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    auto id = MerkleTreeId::NULLIFIER_TREE;
    // A batch of zeros fills slots 128 to 131 with empty leaves; no node is stored beneath their subtree's root.
    ws.batch_insert_indexed_leaves<NullifierLeafValue>(id, std::vector(4, NullifierLeafValue(0)), 2);
    WorldStateStatusFull status;
    ws.commit(status);

    WorldStateRevision block_1{ .forkId = CANONICAL_FORK_ID, .blockNumber = 1, .includeUncommitted = false };
    for (const auto& revision : { uncommitted_revision(), committed_revision(), block_1 }) {
        EXPECT_EQ(ws.get_indexed_leaf<NullifierLeafValue>(revision, id, 130), IndexedLeaf<NullifierLeafValue>::empty());
        EXPECT_THROW(ws.get_indexed_leaf<NullifierLeafValue>(revision, id, 132), std::runtime_error);
    }
}

TEST_F(WorldStateTest, PublicDataTree)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    ws.append_leaves(MerkleTreeId::PUBLIC_DATA_TREE, std::vector{ PublicDataLeafValue(142, 0) });
    assert_tree_size(ws, uncommitted_revision(), MerkleTreeId::PUBLIC_DATA_TREE, 129);

    auto leaf = ws.get_indexed_leaf<PublicDataLeafValue>(uncommitted_revision(), MerkleTreeId::PUBLIC_DATA_TREE, 128);
    EXPECT_EQ(leaf.value().leaf, PublicDataLeafValue(142, 0));

    ws.update_public_data(PublicDataLeafValue(142, 1));
    // updating insert a dummy leaf
    assert_tree_size(ws, uncommitted_revision(), MerkleTreeId::PUBLIC_DATA_TREE, 130);

    leaf = ws.get_indexed_leaf<PublicDataLeafValue>(uncommitted_revision(), MerkleTreeId::PUBLIC_DATA_TREE, 128);
    EXPECT_EQ(leaf.value().leaf, PublicDataLeafValue(142, 1));
}

TEST_F(WorldStateTest, CommitsAndRollsBackAllTrees)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    ws.append_leaves<fr>(MerkleTreeId::NOTE_HASH_TREE, { fr(42) });
    ws.append_leaves<fr>(MerkleTreeId::L1_TO_L2_MESSAGE_TREE, { fr(42) });
    ws.append_leaves<fr>(MerkleTreeId::ARCHIVE, { fr(42) });
    ws.append_leaves<NullifierLeafValue>(MerkleTreeId::NULLIFIER_TREE, { NullifierLeafValue(142) });
    ws.append_leaves<PublicDataLeafValue>(MerkleTreeId::PUBLIC_DATA_TREE, { PublicDataLeafValue(142, 1) });

    WorldStateStatusFull status;
    ws.commit(status);

    assert_leaf_value(ws, committed_revision(), MerkleTreeId::NOTE_HASH_TREE, 0, fr(42));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::L1_TO_L2_MESSAGE_TREE, 0, fr(42));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::ARCHIVE, 1, fr(42));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::NULLIFIER_TREE, 128, NullifierLeafValue(142));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::PUBLIC_DATA_TREE, 128, PublicDataLeafValue(142, 1));

    ws.append_leaves<fr>(MerkleTreeId::NOTE_HASH_TREE, { fr(43) });
    ws.append_leaves<fr>(MerkleTreeId::L1_TO_L2_MESSAGE_TREE, { fr(43) });
    ws.append_leaves<fr>(MerkleTreeId::ARCHIVE, { fr(43) });
    ws.append_leaves<NullifierLeafValue>(MerkleTreeId::NULLIFIER_TREE, { NullifierLeafValue(143) });
    ws.append_leaves<PublicDataLeafValue>(MerkleTreeId::PUBLIC_DATA_TREE, { PublicDataLeafValue(143, 1) });

    ws.rollback();

    assert_leaf_exists(ws, committed_revision(), MerkleTreeId::NOTE_HASH_TREE, fr(43), false);
    assert_leaf_exists(ws, committed_revision(), MerkleTreeId::L1_TO_L2_MESSAGE_TREE, fr(43), false);
    assert_leaf_exists(ws, committed_revision(), MerkleTreeId::ARCHIVE, fr(43), false);
    assert_leaf_exists(ws, committed_revision(), MerkleTreeId::NULLIFIER_TREE, NullifierLeafValue(143), false);
    assert_leaf_exists(ws, committed_revision(), MerkleTreeId::PUBLIC_DATA_TREE, PublicDataLeafValue(143, 1), false);
}

TEST_F(WorldStateTest, SyncExternalBlockFromEmpty)
{
    SKIP_IF_PQ1FR();
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    StateReference block_state_ref = {
        { MerkleTreeId::NULLIFIER_TREE,
          { fr("0x2e2e2d8b72294a440c728a646f01476624063f0b50dcfe293cc0fc26bef9e311"), 129 } },
        { MerkleTreeId::NOTE_HASH_TREE,
          { fr("0x25c4ef02ba2bec9490376d5b56b8f1a8e5bcf5ecff91636e76660b68c2a9952d"), 1 } },
        { MerkleTreeId::PUBLIC_DATA_TREE,
          { fr("0x1e2d8d1c3ea2449b3e4787d8295df3f137e08b56e891c006b3d93faef56ca3df"), 129 } },
        { MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
          { fr("0x22c6f7877092ecea5b313b22515e31f2e1e37349b787da10eff298800e3c7c0c"), 1 } },
    };

    WorldStateStatusFull status = ws.sync_block(
        block_state_ref, fr(1), { 42 }, { 43 }, { NullifierLeafValue(144) }, { { PublicDataLeafValue(145, 1) } });
    WorldStateStatusSummary expected(1, 0, 1, true);
    EXPECT_EQ(status.summary, expected);

    assert_leaf_value(ws, committed_revision(), MerkleTreeId::NOTE_HASH_TREE, 0, fr(42));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::L1_TO_L2_MESSAGE_TREE, 0, fr(43));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::NULLIFIER_TREE, 128, NullifierLeafValue(144));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::PUBLIC_DATA_TREE, 128, PublicDataLeafValue(145, 1));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::ARCHIVE, 1, fr(1));

    auto state_ref = ws.get_state_reference(committed_revision());
    for (const auto& [tree_id, snapshot] : block_state_ref) {
        EXPECT_EQ(state_ref.at(tree_id), snapshot);
    }

    std::vector<std::optional<block_number_t>> blockNumbers;
    ws.get_block_numbers_for_leaf_indices(committed_revision(), MerkleTreeId::NOTE_HASH_TREE, { 0 }, blockNumbers);
    EXPECT_EQ(blockNumbers.size(), 1);
    EXPECT_EQ(blockNumbers[0], 1);

    EXPECT_THROW(ws.get_block_numbers_for_leaf_indices(
                     WorldStateRevision{ .forkId = CANONICAL_FORK_ID, .blockNumber = 2, .includeUncommitted = false },
                     MerkleTreeId::NOTE_HASH_TREE,
                     { 0 },
                     blockNumbers),
                 std::runtime_error);
}

TEST_F(WorldStateTest, SyncBlockRejectsDivergentArchiveRoot)
{
    SKIP_IF_PQ1FR();
    StateReference block_state_ref = {
        { MerkleTreeId::NULLIFIER_TREE,
          { fr("0x2e2e2d8b72294a440c728a646f01476624063f0b50dcfe293cc0fc26bef9e311"), 129 } },
        { MerkleTreeId::NOTE_HASH_TREE,
          { fr("0x25c4ef02ba2bec9490376d5b56b8f1a8e5bcf5ecff91636e76660b68c2a9952d"), 1 } },
        { MerkleTreeId::PUBLIC_DATA_TREE,
          { fr("0x1e2d8d1c3ea2449b3e4787d8295df3f137e08b56e891c006b3d93faef56ca3df"), 129 } },
        { MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
          { fr("0x22c6f7877092ecea5b313b22515e31f2e1e37349b787da10eff298800e3c7c0c"), 1 } },
    };

    // Learn the canonical previous (genesis) and resulting archive roots from an untracked sync.
    fr previous_root;
    fr resulting_root;
    {
        WorldState scratch(
            thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
        previous_root = scratch.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root;
        scratch.sync_block(
            block_state_ref, fr(1), { 42 }, { 43 }, { NullifierLeafValue(144) }, { { PublicDataLeafValue(145, 1) } });
        resulting_root = scratch.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root;
    }

    std::string data_dir2 = random_temp_directory();
    std::filesystem::create_directories(data_dir2);
    WorldState ws(thread_pool_size, data_dir2, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    // A wrong previous archive root is rejected before any leaves are appended.
    EXPECT_THROW(ws.sync_block(block_state_ref,
                               fr(1),
                               { 42 },
                               { 43 },
                               { NullifierLeafValue(144) },
                               { { PublicDataLeafValue(145, 1) } },
                               resulting_root,
                               // A root that is not the committed previous root; the two learned roots differ,
                               // so `resulting_root` is a valid "wrong previous root" without needing fr arithmetic.
                               resulting_root),
                 std::runtime_error);

    // A wrong resulting archive root is rejected before commit.
    EXPECT_THROW(ws.sync_block(block_state_ref,
                               fr(1),
                               { 42 },
                               { 43 },
                               { NullifierLeafValue(144) },
                               { { PublicDataLeafValue(145, 1) } },
                               // A root that is not the resulting archive root; `previous_root` differs from
                               // `resulting_root`, so it is a valid "wrong resulting root" without fr arithmetic.
                               previous_root,
                               previous_root),
                 std::runtime_error);

    // Both rejections rolled back cleanly: world state is still at the genesis archive root.
    EXPECT_EQ(ws.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root, previous_root);

    // Matching roots are accepted and advance the chain.
    WorldStateStatusFull status = ws.sync_block(block_state_ref,
                                                fr(1),
                                                { 42 },
                                                { 43 },
                                                { NullifierLeafValue(144) },
                                                { { PublicDataLeafValue(145, 1) } },
                                                resulting_root,
                                                previous_root);
    WorldStateStatusSummary expected(1, 0, 1, true);
    EXPECT_EQ(status.summary, expected);
    EXPECT_EQ(ws.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root, resulting_root);
}

TEST_F(WorldStateTest, SyncBlockFromDirtyState)
{
    SKIP_IF_PQ1FR();
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    StateReference block_state_ref = {
        { MerkleTreeId::NULLIFIER_TREE,
          { fr("0x2e2e2d8b72294a440c728a646f01476624063f0b50dcfe293cc0fc26bef9e311"), 129 } },
        { MerkleTreeId::NOTE_HASH_TREE,
          { fr("0x25c4ef02ba2bec9490376d5b56b8f1a8e5bcf5ecff91636e76660b68c2a9952d"), 1 } },
        { MerkleTreeId::PUBLIC_DATA_TREE,
          { fr("0x1e2d8d1c3ea2449b3e4787d8295df3f137e08b56e891c006b3d93faef56ca3df"), 129 } },
        { MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
          { fr("0x22c6f7877092ecea5b313b22515e31f2e1e37349b787da10eff298800e3c7c0c"), 1 } },
    };

    ws.append_leaves<fr>(MerkleTreeId::NOTE_HASH_TREE, { fr(142) });
    ws.append_leaves<fr>(MerkleTreeId::L1_TO_L2_MESSAGE_TREE, { fr(143) });
    ws.append_leaves<NullifierLeafValue>(MerkleTreeId::NULLIFIER_TREE, { NullifierLeafValue(142) });
    ws.append_leaves<PublicDataLeafValue>(MerkleTreeId::PUBLIC_DATA_TREE, { PublicDataLeafValue(142, 1) });

    auto uncommitted_state_ref = ws.get_state_reference(uncommitted_revision());
    for (const auto& [tree_id, snapshot] : block_state_ref) {
        EXPECT_NE(uncommitted_state_ref.at(tree_id), snapshot);
    }

    WorldStateStatusFull status = ws.sync_block(
        block_state_ref, fr(1), { 42 }, { 43 }, { NullifierLeafValue(144) }, { { PublicDataLeafValue(145, 1) } });
    WorldStateStatusSummary expected{ 1, 0, 1, true };
    EXPECT_EQ(status.summary, expected);

    assert_leaf_value(ws, committed_revision(), MerkleTreeId::NOTE_HASH_TREE, 0, fr(42));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::L1_TO_L2_MESSAGE_TREE, 0, fr(43));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::NULLIFIER_TREE, 128, NullifierLeafValue(144));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::PUBLIC_DATA_TREE, 128, PublicDataLeafValue(145, 1));
    assert_leaf_value(ws, committed_revision(), MerkleTreeId::ARCHIVE, 1, fr(1));

    auto state_ref = ws.get_state_reference(committed_revision());
    for (const auto& [tree_id, snapshot] : block_state_ref) {
        EXPECT_EQ(state_ref.at(tree_id), snapshot);
    }
}

TEST_F(WorldStateTest, SyncCurrentBlock)
{
    SKIP_IF_PQ1FR();
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    fr block_hash(1);
    StateReference block_state_ref = {
        { MerkleTreeId::NULLIFIER_TREE,
          { fr("0x2e2e2d8b72294a440c728a646f01476624063f0b50dcfe293cc0fc26bef9e311"), 129 } },
        { MerkleTreeId::NOTE_HASH_TREE,
          { fr("0x25c4ef02ba2bec9490376d5b56b8f1a8e5bcf5ecff91636e76660b68c2a9952d"), 1 } },
        { MerkleTreeId::PUBLIC_DATA_TREE,
          { fr("0x1e2d8d1c3ea2449b3e4787d8295df3f137e08b56e891c006b3d93faef56ca3df"), 129 } },
        { MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
          { fr("0x22c6f7877092ecea5b313b22515e31f2e1e37349b787da10eff298800e3c7c0c"), 1 } },
    };

    ws.append_leaves<fr>(MerkleTreeId::NOTE_HASH_TREE, { 42 });
    ws.append_leaves<fr>(MerkleTreeId::L1_TO_L2_MESSAGE_TREE, { 43 });
    ws.append_leaves<NullifierLeafValue>(MerkleTreeId::NULLIFIER_TREE, { NullifierLeafValue(144) });
    ws.append_leaves<PublicDataLeafValue>(MerkleTreeId::PUBLIC_DATA_TREE, { PublicDataLeafValue(145, 1) });
    ws.append_leaves<fr>(MerkleTreeId::ARCHIVE, { block_hash });

    auto uncommitted_state_ref = ws.get_state_reference(uncommitted_revision());
    for (const auto& [tree_id, snapshot] : block_state_ref) {
        EXPECT_EQ(uncommitted_state_ref.at(tree_id), snapshot);
    }

    WorldStateStatusFull status = ws.sync_block(
        block_state_ref, fr(1), { 42 }, { 43 }, { NullifierLeafValue(144) }, { { PublicDataLeafValue(145, 1) } });
    WorldStateStatusSummary expected{ 1, 0, 1, true };
    EXPECT_EQ(status.summary, expected);

    assert_leaf_value(ws, uncommitted_revision(), MerkleTreeId::ARCHIVE, 1, fr(1));

    auto state_ref = ws.get_state_reference(committed_revision());
    for (const auto& [tree_id, snapshot] : block_state_ref) {
        EXPECT_EQ(state_ref.at(tree_id), snapshot);
    }
}

TEST_F(WorldStateTest, RejectSyncBlockWithBadPublicWriteBatches)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    StateReference block_state_ref = {
        { MerkleTreeId::NULLIFIER_TREE,
          { fr("0x2e2e2d8b72294a440c728a646f01476624063f0b50dcfe293cc0fc26bef9e311"), 129 } },
        { MerkleTreeId::NOTE_HASH_TREE,
          { fr("0x25c4ef02ba2bec9490376d5b56b8f1a8e5bcf5ecff91636e76660b68c2a9952d"), 1 } },
        { MerkleTreeId::PUBLIC_DATA_TREE,
          { fr("0x1e2d8d1c3ea2449b3e4787d8295df3f137e08b56e891c006b3d93faef56ca3df"), 129 } },
        { MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
          { fr("0x22c6f7877092ecea5b313b22515e31f2e1e37349b787da10eff298800e3c7c0c"), 1 } },
    };

    auto sync = [&]() {
        return ws.sync_block(block_state_ref,
                             fr(1),
                             { 42 },
                             { 43 },
                             { NullifierLeafValue(144) },
                             // this should be rejected because we can't have duplicate slots in the same batch
                             { { PublicDataLeafValue(145, 1), PublicDataLeafValue(145, 2) } });
    };

    EXPECT_THROW(sync(), std::runtime_error);
}

TEST_F(WorldStateTest, RejectSyncBlockWithInvalidStateRef)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    StateReference block_state_ref = {
        { MerkleTreeId::NULLIFIER_TREE,
          { fr("0x2e2e2d8b72294a440c728a646f01476624063f0b50dcfe293cc0fc26bef9e311"), 129 } },
        { MerkleTreeId::NOTE_HASH_TREE,
          { fr("0x25c4ef02ba2bec9490376d5b56b8f1a8e5bcf5ecff91636e76660b68c2a9952d"), 1 } },
        { MerkleTreeId::PUBLIC_DATA_TREE,
          { fr("0x1e2d8d1c3ea2449b3e4787d8295df3f137e08b56e891c006b3d93faef56ca3df"), 129 } },
        { MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
          { fr("0x22c6f7877092ecea5b313b22515e31f2e1e37349b787da10eff298800e3c7c0c"), 1 } },
    };

    auto sync = [&]() {
        return ws.sync_block(block_state_ref,
                             fr(1),
                             { 42 },
                             { 43 },
                             { NullifierLeafValue(144) },
                             // this should be rejected because public data tree root will not match the state ref above
                             // (state ref above is for slot[145]=1, not slot[145]=2)
                             { { PublicDataLeafValue(145, 2) } });
    };

    EXPECT_THROW(sync(), std::runtime_error);
}

TEST_F(WorldStateTest, SyncEmptyBlock)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    StateReference block_state_ref = ws.get_state_reference(committed_revision());
    ws.sync_block(block_state_ref, fr(1), {}, {}, {}, {});
    StateReference after_sync = ws.get_state_reference(committed_revision());
    EXPECT_EQ(block_state_ref, after_sync);

    std::vector<std::optional<index_t>> indices;
    ws.find_leaf_indices<fr>(committed_revision(), MerkleTreeId::ARCHIVE, { fr(1) }, indices);
    std::vector<std::optional<index_t>> expected{ std::make_optional(1) };
    EXPECT_EQ(indices, expected);
}

TEST_F(WorldStateTest, ForkingAtBlock0SameState)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    auto fork_id = ws.create_fork(0);

    assert_fork_state_unchanged(ws, fork_id, false);
    assert_fork_state_unchanged(ws, fork_id, true);
}

TEST_F(WorldStateTest, ForkingAtBlock0AndAdvancingFork)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    auto fork_id = ws.create_fork(0);

    auto canonical_archive_state_before = ws.get_tree_info(uncommitted_revision(), MerkleTreeId::ARCHIVE);
    auto fork_archive_state_before = ws.get_tree_info(
        WorldStateRevision{
            .forkId = fork_id,
            .blockNumber = LATEST_BLOCK,
            .includeUncommitted = true,
        },
        MerkleTreeId::ARCHIVE);

    ws.append_leaves<fr>(MerkleTreeId::ARCHIVE, { fr(1) }, fork_id);

    auto canonical_archive_state_after = ws.get_tree_info(uncommitted_revision(), MerkleTreeId::ARCHIVE);
    auto fork_archive_state_after = ws.get_tree_info(
        WorldStateRevision{
            .forkId = fork_id,
            .blockNumber = LATEST_BLOCK,
            .includeUncommitted = true,
        },
        MerkleTreeId::ARCHIVE);

    EXPECT_EQ(canonical_archive_state_after.meta, canonical_archive_state_before.meta);
    EXPECT_EQ(fork_archive_state_before.meta, canonical_archive_state_before.meta);
    EXPECT_NE(fork_archive_state_after.meta, fork_archive_state_before.meta);
}

TEST_F(WorldStateTest, ForkingAtBlock0AndAdvancingCanonicalState)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    auto fork_id = ws.create_fork(0);

    auto canonical_archive_state_before = ws.get_tree_info(uncommitted_revision(), MerkleTreeId::ARCHIVE);
    auto fork_archive_state_before_insert = ws.get_tree_info(
        WorldStateRevision{
            .forkId = fork_id,
            .blockNumber = LATEST_BLOCK,
            .includeUncommitted = true,
        },
        MerkleTreeId::ARCHIVE);

    // fork the state
    ws.append_leaves<fr>(MerkleTreeId::ARCHIVE, { fr(1) });
    ws.append_leaves<fr>(MerkleTreeId::ARCHIVE, { fr(2) }, fork_id);

    auto canonical_archive_state_after_insert = ws.get_tree_info(uncommitted_revision(), MerkleTreeId::ARCHIVE);
    auto fork_archive_state_after_insert = ws.get_tree_info(
        WorldStateRevision{
            .forkId = fork_id,
            .blockNumber = LATEST_BLOCK,
            .includeUncommitted = true,
        },
        MerkleTreeId::ARCHIVE);

    EXPECT_EQ(fork_archive_state_before_insert.meta, canonical_archive_state_before.meta);

    EXPECT_NE(canonical_archive_state_after_insert.meta, canonical_archive_state_before.meta);
    EXPECT_NE(fork_archive_state_after_insert.meta, fork_archive_state_before_insert.meta);
    EXPECT_NE(fork_archive_state_after_insert.meta, canonical_archive_state_after_insert.meta);

    WorldStateStatusFull status;
    ws.commit(status);
    auto canonical_archive_state_after_commit = ws.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE);
    auto fork_archive_state_after_commit = ws.get_tree_info(
        WorldStateRevision{
            .forkId = fork_id,
            .blockNumber = LATEST_BLOCK,
            .includeUncommitted = false,
        },
        MerkleTreeId::ARCHIVE);

    // committed fork state should match the state before fork had been modified
    EXPECT_EQ(fork_archive_state_after_commit.meta.size, fork_archive_state_before_insert.meta.size);
    EXPECT_EQ(fork_archive_state_after_commit.meta.root, fork_archive_state_before_insert.meta.root);
    // canonical state before commit should match state after commit
    // EXPECT_EQ(canonical_archive_state_after_commit.meta, canonical_archive_state_after_insert.meta);
    EXPECT_EQ(canonical_archive_state_after_commit.meta.root, canonical_archive_state_after_insert.meta.root);
    EXPECT_EQ(canonical_archive_state_after_commit.meta.size, canonical_archive_state_after_insert.meta.size);

    // canonical should have value 1 as the first leaf (committed state)
    assert_leaf_value<fr>(ws,
                          WorldStateRevision{ .blockNumber = LATEST_BLOCK, .includeUncommitted = false },
                          MerkleTreeId::ARCHIVE,
                          1,
                          1);
    // fork should still have value 2 as the first leaf (uncommitted)
    assert_leaf_value<fr>(
        ws,
        WorldStateRevision{ .forkId = fork_id, .blockNumber = LATEST_BLOCK, .includeUncommitted = true },
        MerkleTreeId::ARCHIVE,
        1,
        2);
}

TEST_F(WorldStateTest, BuildsABlockInAFork)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    auto fork_id = ws.create_fork(0);

    ws.append_leaves<fr>(MerkleTreeId::NOTE_HASH_TREE, { 42 }, fork_id);
    ws.append_leaves<fr>(MerkleTreeId::L1_TO_L2_MESSAGE_TREE, { 43 }, fork_id);
    ws.batch_insert_indexed_leaves<NullifierLeafValue>(MerkleTreeId::NULLIFIER_TREE, { { 129 } }, 0, fork_id);
    ws.batch_insert_indexed_leaves<PublicDataLeafValue>(MerkleTreeId::PUBLIC_DATA_TREE, { { 129, 1 } }, 0, fork_id);

    auto fork_state_ref = ws.get_state_reference(
        WorldStateRevision{ .forkId = fork_id, .blockNumber = LATEST_BLOCK, .includeUncommitted = true });

    ws.update_archive(fork_state_ref, { 1 }, fork_id);
    auto fork_archive = ws.get_tree_info(
        WorldStateRevision{ .forkId = fork_id, .blockNumber = LATEST_BLOCK, .includeUncommitted = true },
        MerkleTreeId::ARCHIVE);

    ws.delete_fork(fork_id);

    ws.sync_block(fork_state_ref, { 1 }, { 42 }, { 43 }, { { 129 } }, { { { 129, 1 } } });

    EXPECT_EQ(fork_state_ref, ws.get_state_reference(committed_revision()));
}

TEST_F(WorldStateTest, GetBlockForIndex)
{
    SKIP_IF_PQ1FR();
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    // fr block_hash(1);
    StateReference block_state_ref = {
        { MerkleTreeId::NULLIFIER_TREE,
          { fr("0x2e2e2d8b72294a440c728a646f01476624063f0b50dcfe293cc0fc26bef9e311"), 129 } },
        { MerkleTreeId::NOTE_HASH_TREE,
          { fr("0x25c4ef02ba2bec9490376d5b56b8f1a8e5bcf5ecff91636e76660b68c2a9952d"), 1 } },
        { MerkleTreeId::PUBLIC_DATA_TREE,
          { fr("0x1e2d8d1c3ea2449b3e4787d8295df3f137e08b56e891c006b3d93faef56ca3df"), 129 } },
        { MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
          { fr("0x22c6f7877092ecea5b313b22515e31f2e1e37349b787da10eff298800e3c7c0c"), 1 } },
    };

    WorldStateStatusFull status = ws.sync_block(
        block_state_ref, fr(1), { 42 }, { 43 }, { NullifierLeafValue(144) }, { { PublicDataLeafValue(145, 1) } });
    WorldStateStatusSummary expected{ 1, 0, 1, true };
    EXPECT_EQ(status.summary, expected);

    StateReference state_ref = ws.get_state_reference(committed_revision());

    std::vector<MerkleTreeId> tree_ids{
        MerkleTreeId::NULLIFIER_TREE,
        MerkleTreeId::NOTE_HASH_TREE,
        MerkleTreeId::PUBLIC_DATA_TREE,
        MerkleTreeId::L1_TO_L2_MESSAGE_TREE,
    };

    for (const auto& id : tree_ids) {
        std::vector<std::optional<block_number_t>> blockNumbers;
        ws.get_block_numbers_for_leaf_indices(committed_revision(), id, { state_ref[id].second - 1 }, blockNumbers);

        EXPECT_EQ(blockNumbers.size(), 1);
        EXPECT_TRUE(blockNumbers[0].has_value());
        EXPECT_EQ(blockNumbers[0].value(), 1);
    }
}

// Demonstrates the bug: syncing an empty block with a bogus block_header_hash succeeds when the optional
// expected-archive-root arguments are omitted.  The 4-tree state-ref check passes (nothing changed), but
// the wrong hash is committed to the ARCHIVE, silently diverging from the canonical chain.
TEST_F(WorldStateTest, SyncEmptyBlockAcceptsBogusHashWithoutArchiveCheck)
{
    // Learn the canonical previous and resulting archive roots from an empty-block sync on a scratch instance.
    fr previous_archive_root;
    fr canonical_archive_root;
    {
        WorldState scratch(
            thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
        previous_archive_root = scratch.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root;
        StateReference genesis_state_ref = scratch.get_state_reference(committed_revision());
        scratch.sync_block(genesis_state_ref, fr(1), {}, {}, {}, {});
        canonical_archive_root = scratch.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root;
    }

    std::string data_dir2 = random_temp_directory();
    std::filesystem::create_directories(data_dir2);
    WorldState ws(thread_pool_size, data_dir2, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    StateReference genesis_state_ref = ws.get_state_reference(committed_revision());

    // Sync an empty block using a bogus hash — no expected-archive-root arguments provided.
    EXPECT_NO_THROW(ws.sync_block(genesis_state_ref, fr(42), {}, {}, {}, {}));

    fr actual_archive_root = ws.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root;

    // The bogus hash committed successfully, so the resulting archive root differs from the canonical one.
    EXPECT_NE(actual_archive_root, canonical_archive_root);
    EXPECT_NE(actual_archive_root, previous_archive_root);
}

// Demonstrates the fix: supplying the canonical expected archive roots causes sync_block to reject the bogus
// block_header_hash for an empty block, and rolls back cleanly.
TEST_F(WorldStateTest, SyncEmptyBlockRejectsBogusHashWhenArchiveRootsAreChecked)
{
    // Learn the canonical previous and resulting archive roots from an empty-block sync on a scratch instance.
    fr previous_archive_root;
    fr canonical_archive_root;
    {
        WorldState scratch(
            thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
        previous_archive_root = scratch.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root;
        StateReference genesis_state_ref = scratch.get_state_reference(committed_revision());
        scratch.sync_block(genesis_state_ref, fr(1), {}, {}, {}, {});
        canonical_archive_root = scratch.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root;
    }

    std::string data_dir2 = random_temp_directory();
    std::filesystem::create_directories(data_dir2);
    WorldState ws(thread_pool_size, data_dir2, map_size, tree_heights, tree_prefill, initial_header_generator_point);

    StateReference genesis_state_ref = ws.get_state_reference(committed_revision());

    // Sync an empty block using a bogus hash, but supply the canonical archive roots for validation.
    // The resulting archive root will not match canonical_archive_root, so this must throw.
    EXPECT_THROW(
        ws.sync_block(genesis_state_ref, fr(42), {}, {}, {}, {}, canonical_archive_root, previous_archive_root),
        std::runtime_error);

    // The committed archive root must be unchanged (rollback was clean).
    EXPECT_EQ(ws.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root, previous_archive_root);
}

#ifdef AZTEC_PQ1FR
// pq1-fr (AZTEC_PQ1FR): the trees against leanvm-bake aztec_state/pq1fr/vectors.json (pq1fr.py rev 1), and against
// pq1fr.py runs for the genesis with the protocol nullifiers and for writes past the tail. barretenberg's
// world_state_reference tests pin the same values for wsdb-ref.
TEST_F(WorldStateTest, Pq1FrGenesisRootsMatchVectors)
{
    // vectors.json's genesis: 128 padding leaves per indexed tree, the tail's next is r - 1.
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    EXPECT_EQ(ws.get_tree_info(committed_revision(), MerkleTreeId::NULLIFIER_TREE).meta.root,
              fr("0x089994af3af4b9ecfa9e9ebc95f52f4151792d8ca82449e1dd3c0cf8affd201b"));
    EXPECT_EQ(ws.get_tree_info(committed_revision(), MerkleTreeId::PUBLIC_DATA_TREE).meta.root,
              fr("0x1d70dff85621d0f70d5fdb6d506da2b973341a92a4c024191854d40661a78ebe"));
    EXPECT_EQ(ws.get_tree_info(committed_revision(), MerkleTreeId::NOTE_HASH_TREE).meta.root,
              fr("0x1df2efeae2589f92ad8550e14561761d0fb2cf18e0a52bdc84285c10b0b7a79e"));
    EXPECT_EQ(ws.get_tree_info(committed_revision(), MerkleTreeId::L1_TO_L2_MESSAGE_TREE).meta.root,
              fr("0x173de2b8c4b0b6adecd80934dc1df71745bf9b359f382502ae6a149ea536c391"));

    auto tail = ws.get_indexed_leaf<NullifierLeafValue>(committed_revision(), MerkleTreeId::NULLIFIER_TREE, 127);
    ASSERT_TRUE(tail.has_value());
    EXPECT_EQ(tail->nextKey, fr("0x30644e72e131a029b85045b68181585d2833e84879b9709143e1f593f0000000"));
    EXPECT_EQ(tail->nextIndex, 0);
    EXPECT_EQ(aztec::NullifierTreeHashPolicy::hash(tail->get_hash_inputs()),
              fr("0x0cbc081b0d9353e0202e66e6dfed9c3c49bce8f844c5d8405d005168dc631b1f"));
}

TEST_F(WorldStateTest, Pq1FrCanonicalGenesisWithProtocolNullifiers)
{
    std::vector<fr> prefilled_nullifiers = genesis_protocol_nullifiers();
    WorldState ws(thread_pool_size,
                  data_dir,
                  map_size,
                  tree_heights,
                  tree_prefill,
                  std::vector<PublicDataLeafValue>(),
                  prefilled_nullifiers,
                  initial_header_generator_point);
    EXPECT_EQ(ws.get_tree_info(committed_revision(), MerkleTreeId::NULLIFIER_TREE).meta.root,
              fr("0x0351f36bdfd7d9a1f18f8ec786ce477b50af6d38d5bfe7afb8110b7ddbffbb27"));
    // The genesis header (Poseidon2 over the pq1-fr roots) and archive root; wsdb-ref's tests pin the same values.
    EXPECT_EQ(ws.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE).meta.root,
              fr("0x049a3161e244565178aff2ca7946621d2b5152bfabe0c6e32629fb0683edb47a"));
    assert_leaf_value(ws,
                      committed_revision(),
                      MerkleTreeId::ARCHIVE,
                      0,
                      fr("0x07e15d1e3054328caadf04729f8804ecfba6dfca113acdbfdd0a85c35e4cc477"));
    // The same three values as genesis_protocol_nullifiers_pq1fr.hpp states them (what canonical_genesis.hpp serves).
    EXPECT_EQ(genesis_nullifier_tree_root(), fr("0x0351f36bdfd7d9a1f18f8ec786ce477b50af6d38d5bfe7afb8110b7ddbffbb27"));
    EXPECT_EQ(genesis_block_header_hash(), fr("0x07e15d1e3054328caadf04729f8804ecfba6dfca113acdbfdd0a85c35e4cc477"));
    EXPECT_EQ(genesis_archive_root(), fr("0x049a3161e244565178aff2ca7946621d2b5152bfabe0c6e32629fb0683edb47a"));
}

TEST_F(WorldStateTest, Pq1FrAppendsAndInsertsMatchVectors)
{
    WorldState ws(thread_pool_size, data_dir, map_size, tree_heights, tree_prefill, initial_header_generator_point);
    ws.append_leaves<fr>(MerkleTreeId::NOTE_HASH_TREE, { fr(1), fr(2), fr(3) });
    ws.append_leaves<fr>(MerkleTreeId::L1_TO_L2_MESSAGE_TREE, { fr(1), fr(2), fr(3) });
    auto note_root = ws.get_tree_info(uncommitted_revision(), MerkleTreeId::NOTE_HASH_TREE).meta.root;
    EXPECT_EQ(note_root, fr("0x0cc2502e50025d84b01576101248b97d8f9d65fd3618e537ed968c370ae21d07"));
    EXPECT_EQ(ws.get_tree_info(uncommitted_revision(), MerkleTreeId::L1_TO_L2_MESSAGE_TREE).meta.root,
              fr("0x11cabd37365c4f93fd89c54bb0c0de365038fc5a4bfa585b1180f6dff8432d18"));
    assert_sibling_path(ws, uncommitted_revision(), MerkleTreeId::NOTE_HASH_TREE, note_root, fr(2), 1);

    // A key past the tail inherits the tail's next (r - 1) at index 0.
    ws.batch_insert_indexed_leaves<NullifierLeafValue>(MerkleTreeId::NULLIFIER_TREE, { NullifierLeafValue(1000) }, 0);
    EXPECT_EQ(ws.get_tree_info(uncommitted_revision(), MerkleTreeId::NULLIFIER_TREE).meta.root,
              fr("0x1e8a6807e426b8db64d34bbdc453ba06019a4e66f3d7118663bb6803f6000e73"));

    ws.insert_indexed_leaves<PublicDataLeafValue>(MerkleTreeId::PUBLIC_DATA_TREE, { PublicDataLeafValue(1000, 7) });
    EXPECT_EQ(ws.get_tree_info(uncommitted_revision(), MerkleTreeId::PUBLIC_DATA_TREE).meta.root,
              fr("0x1ce13727ce4eb8928d161238a8fa37ae203126615c61822fb88033706ecce7a5"));

    // The archive stays Poseidon2 (its genesis leaf hashes the pq1-fr roots with Poseidon2).
    auto archive = ws.get_tree_info(committed_revision(), MerkleTreeId::ARCHIVE);
    auto header = ws.get_leaf<fr>(committed_revision(), MerkleTreeId::ARCHIVE, 0);
    ASSERT_TRUE(header.has_value());
    assert_sibling_path(ws, committed_revision(), MerkleTreeId::ARCHIVE, archive.meta.root, *header, 0);
}
#endif // AZTEC_PQ1FR
