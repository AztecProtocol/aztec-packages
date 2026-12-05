#include "barretenberg/world_state_reference/reference_world_state.hpp"
#include "barretenberg/world_state_reference/canonical_genesis.hpp"

#include "barretenberg/aztec/aztec_constants.hpp"

#include <gtest/gtest.h>

#include <algorithm>
#include <stdexcept>

using namespace bb;
using namespace bb::world_state;

namespace {

constexpr uint64_t CANONICAL = 0;
const WorldStateRevision LATEST_UNCOMMITTED{ .includeUncommitted = true };
const WorldStateRevision LATEST_COMMITTED{ .includeUncommitted = false };

WorldStateRevision at_block(block_number_t block)
{
    return WorldStateRevision{ .blockNumber = block };
}

WorldStateRevision fork_current(uint64_t fork_id)
{
    return WorldStateRevision{ .forkId = fork_id, .includeUncommitted = true };
}

// Recompute a tree root from a leaf hash and its sibling path.
template <typename HashPolicy> FF root_from_path(FF node, uint64_t index, const SiblingPath& path)
{
    for (const auto& sibling : path) {
        node = (index & 1) == 0 ? HashPolicy::hash_pair(node, sibling) : HashPolicy::hash_pair(sibling, node);
        index >>= 1;
    }
    return node;
}

uint64_t size_of(const ReferenceWorldState& ws, const WorldStateRevision& revision, MerkleTreeId tree_id)
{
    return ws.get_tree_info(revision, tree_id).size;
}

/** Commits a block that appends `note_hash` and nullifies `nullifier`, the way a node syncs one. */
void sync_block(ReferenceWorldState& ws, FF note_hash, FF nullifier)
{
    uint64_t fork_id = ws.create_fork(std::nullopt);
    std::vector<FF> notes{ note_hash };
    std::vector<NullifierLeafValue> nullifiers{ NullifierLeafValue(nullifier) };
    ws.append_leaves(fork_id, MerkleTreeId::NOTE_HASH_TREE, notes);
    ws.batch_insert_nullifiers(fork_id, nullifiers, 0);
    auto state = ws.get_state_reference(fork_current(fork_id));
    FF header_hash = FF(1000) + FF(ws.latest_block_number());
    ws.delete_fork(fork_id);
    ws.sync_block(state, header_hash, notes, {}, nullifiers, {}, std::nullopt, std::nullopt);
}

} // namespace

#ifndef AZTEC_PQ1FR
// These two pin Poseidon2 roots (the protocol constants); the pq1-fr genesis is checked at the end of the file.
TEST(ReferenceWorldState, CanonicalGenesisMatchesProtocolConstants)
{
    ReferenceWorldState ws;

    auto nullifiers = ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::NULLIFIER_TREE);
    EXPECT_EQ(nullifiers.root, FF(GENESIS_NULLIFIER_TREE_ROOT));
    EXPECT_EQ(nullifiers.size, ReferenceWorldState::INDEXED_TREE_INITIAL_SIZE);

    auto archive = ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::ARCHIVE);
    EXPECT_EQ(archive.root, FF(GENESIS_ARCHIVE_ROOT));
    EXPECT_EQ(archive.size, 1);
    EXPECT_EQ(ws.get_leaf_value(LATEST_COMMITTED, MerkleTreeId::ARCHIVE, 0), FF(GENESIS_BLOCK_HEADER_HASH));
    EXPECT_EQ(ws.latest_block_number(), 0);
}

TEST(ReferenceWorldState, EmptyGenesisMatchesEmptyWorldStateRoots)
{
    // The empty-tree roots hash_of_genesis_block_header in block_header.nr uses for the unseeded trees.
    ReferenceWorldState ws(GenesisConfig{});
    auto state = ws.get_initial_state_reference();
    ASSERT_EQ(state.size(), 4);
    for (const auto& tree : state) {
        switch (tree.tree_id) {
        case MerkleTreeId::L1_TO_L2_MESSAGE_TREE:
            EXPECT_EQ(tree.root, FF("0x0fef6d80d31109ddb56d6b3f607cbc9c0af0bff3ea0d43e8f278983c64c11f7a"));
            EXPECT_EQ(tree.size, 0);
            break;
        case MerkleTreeId::NOTE_HASH_TREE:
            EXPECT_EQ(tree.root, FF("0x2590f2aab19dd791700b4a43d3f52bb88ef2409a3731da8e848663559202e4c6"));
            EXPECT_EQ(tree.size, 0);
            break;
        case MerkleTreeId::PUBLIC_DATA_TREE:
            EXPECT_EQ(tree.root, FF("0x1bef38b621017d3c7416663d0cd81369424560710526a3fbaaec13e356b9d084"));
            EXPECT_EQ(tree.size, 128);
            break;
        case MerkleTreeId::NULLIFIER_TREE:
            EXPECT_EQ(tree.size, 128);
            EXPECT_NE(tree.root, FF(GENESIS_NULLIFIER_TREE_ROOT));
            break;
        default:
            ADD_FAILURE() << "unexpected tree in state reference";
        }
    }
}

#endif // AZTEC_PQ1FR

TEST(ReferenceWorldState, GenesisPrefillValidation)
{
    auto with_nullifiers = [](std::vector<FF> keys) {
        GenesisConfig genesis;
        for (auto key : keys) {
            genesis.prefilled_nullifiers.emplace_back(key);
        }
        return ReferenceWorldState::check_genesis(genesis);
    };
    EXPECT_FALSE(with_nullifiers({ FF(1000), FF(2000) }).has_value());
    EXPECT_EQ(with_nullifiers({ FF(2000), FF(1000) }),
              "prefilled nullifiers: Prefilled values must be unique and sorted");
    EXPECT_EQ(with_nullifiers({ FF(1000), FF(1000) }),
              "prefilled nullifiers: Prefilled values must be unique and sorted");
    // Padding occupies keys 0..127 when one value is prefilled, so a key of 5 collides with it.
    EXPECT_EQ(with_nullifiers({ FF(5) }),
              "prefilled nullifiers: Prefilled values must not be the same as the default values");
    std::vector<FF> too_many;
    for (size_t i = 0; i < ReferenceWorldState::INDEXED_TREE_INITIAL_SIZE + 1; ++i) {
        too_many.emplace_back(1000 + i);
    }
    EXPECT_EQ(with_nullifiers(too_many),
              "prefilled nullifiers: Number of prefilled values can't be more than initial size");

    GenesisConfig public_data;
    public_data.prefilled_public_data = { PublicDataLeafValue(FF(2000), FF(1)), PublicDataLeafValue(FF(1000), FF(2)) };
    EXPECT_EQ(ReferenceWorldState::check_genesis(public_data),
              "prefilled public data: Prefilled values must be unique and sorted");
    EXPECT_THROW(ReferenceWorldState{ public_data }, std::runtime_error);
}

TEST(ReferenceWorldState, CommittedReadsSeeTheLastBlockUncommittedSeeCurrent)
{
    ReferenceWorldState ws;
    const std::vector<FF> note_hashes{ FF(11), FF(22), FF(33) };
    ws.append_leaves(CANONICAL, MerkleTreeId::NOTE_HASH_TREE, note_hashes);

    EXPECT_EQ(size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE), 3);
    EXPECT_EQ(size_of(ws, LATEST_COMMITTED, MerkleTreeId::NOTE_HASH_TREE), 0);
    EXPECT_EQ(size_of(ws, at_block(0), MerkleTreeId::NOTE_HASH_TREE), 0);

    EXPECT_EQ(ws.get_leaf_value(LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE, 1), FF(22));
    EXPECT_EQ(ws.get_leaf_value(LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE, 3), FF(0));
    EXPECT_EQ(ws.find_leaf_index(LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE, FF(33), 0), 2);
    EXPECT_EQ(ws.find_leaf_index(LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE, FF(11), 1), std::nullopt);
    EXPECT_EQ(ws.find_leaf_index(LATEST_COMMITTED, MerkleTreeId::NOTE_HASH_TREE, FF(33), 0), std::nullopt);

    auto path = ws.get_sibling_path(LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE, 1);
    EXPECT_EQ(path.size(), NOTE_HASH_TREE_HEIGHT);
    EXPECT_EQ(root_from_path<aztec::NoteHashTreeHashPolicy>(FF(22), 1, path),
              ws.get_tree_info(LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE).root);

    ws.commit();
    EXPECT_EQ(ws.latest_block_number(), 1);
    EXPECT_EQ(size_of(ws, LATEST_COMMITTED, MerkleTreeId::NOTE_HASH_TREE), 3);
    EXPECT_EQ(size_of(ws, at_block(0), MerkleTreeId::NOTE_HASH_TREE), 0);
    EXPECT_EQ(size_of(ws, at_block(1), MerkleTreeId::NOTE_HASH_TREE), 3);
    EXPECT_THROW(ws.get_tree_info(at_block(2), MerkleTreeId::NOTE_HASH_TREE), std::runtime_error);
}

TEST(ReferenceWorldState, ForksAreIsolatedAndCommittedReadsSeeTheirBlock)
{
    ReferenceWorldState ws;
    sync_block(ws, FF(1), FF(0x1001));
    sync_block(ws, FF(2), FF(0x1002));
    ASSERT_EQ(ws.latest_block_number(), 2);

    uint64_t at_latest = ws.create_fork(std::nullopt);
    uint64_t at_one = ws.create_fork(1);
    ws.append_leaves(at_latest, MerkleTreeId::NOTE_HASH_TREE, std::vector<FF>{ FF(3) });

    EXPECT_EQ(size_of(ws, fork_current(at_latest), MerkleTreeId::NOTE_HASH_TREE), 3);
    EXPECT_EQ(size_of(ws, WorldStateRevision{ .forkId = at_latest }, MerkleTreeId::NOTE_HASH_TREE), 2);
    EXPECT_EQ(size_of(ws, fork_current(at_one), MerkleTreeId::NOTE_HASH_TREE), 1);
    EXPECT_EQ(size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE), 2);
    EXPECT_EQ(ws.find_leaf_index(fork_current(at_latest), MerkleTreeId::NOTE_HASH_TREE, FF(3), 0), 2);
    EXPECT_EQ(ws.find_leaf_index(LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE, FF(3), 0), std::nullopt);

    // Leaves are numbered by the committed block that added them; a fork's uncommitted ones have none.
    std::vector<uint64_t> indices{ 0, 1, 2 };
    auto blocks = ws.get_block_numbers_for_leaf_indices(fork_current(at_latest), MerkleTreeId::NOTE_HASH_TREE, indices);
    EXPECT_EQ(blocks, (std::vector<std::optional<block_number_t>>{ 1, 2, std::nullopt }));
    blocks = ws.get_block_numbers_for_leaf_indices(LATEST_COMMITTED, MerkleTreeId::NULLIFIER_TREE, indices);
    EXPECT_EQ(blocks, (std::vector<std::optional<block_number_t>>{ 0, 0, 0 }));

    EXPECT_THROW(ws.delete_fork(CANONICAL), std::runtime_error);
    ws.delete_fork(at_one);
    EXPECT_THROW(ws.get_tree_info(fork_current(at_one), MerkleTreeId::NOTE_HASH_TREE), std::runtime_error);
    EXPECT_THROW(ws.create_fork(3), std::runtime_error);
}

TEST(ReferenceWorldState, SyncBlockChecksTheStateAndCommitsNothingOnFailure)
{
    ReferenceWorldState ws;
    std::vector<FF> notes{ FF(5) };
    auto initial = ws.get_state_reference(LATEST_COMMITTED);
    // The block claims the state before its own effects, so the result does not match it.
    EXPECT_THROW(ws.sync_block(initial, FF(77), notes, {}, {}, {}, std::nullopt, std::nullopt), std::runtime_error);
    EXPECT_EQ(ws.latest_block_number(), 0);
    EXPECT_EQ(size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE), 0);

    FF genesis_archive = ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::ARCHIVE).root;
    EXPECT_THROW(ws.sync_block(initial, FF(77), {}, {}, {}, {}, std::nullopt, FF(123)), std::runtime_error);
    ws.sync_block(initial, FF(77), {}, {}, {}, {}, std::nullopt, genesis_archive);
    EXPECT_EQ(ws.latest_block_number(), 1);
    EXPECT_EQ(ws.get_leaf_value(LATEST_COMMITTED, MerkleTreeId::ARCHIVE, 1), FF(77));
    // A header hash already in the archive is not its tip.
    EXPECT_THROW(ws.sync_block(initial, FF(77), {}, {}, {}, {}, std::nullopt, std::nullopt), std::runtime_error);
}

TEST(ReferenceWorldState, UnwindDropsBlocksAndTheirForks)
{
    ReferenceWorldState ws;
    sync_block(ws, FF(1), FF(0x1001));
    sync_block(ws, FF(2), FF(0x1002));
    sync_block(ws, FF(3), FF(0x1003));
    uint64_t at_three = ws.create_fork(std::nullopt);
    uint64_t at_one = ws.create_fork(1);
    FF root_at_one = ws.get_tree_info(at_block(1), MerkleTreeId::NULLIFIER_TREE).root;

    EXPECT_THROW(ws.unwind_blocks(3), std::runtime_error);
    ws.unwind_blocks(1);
    EXPECT_EQ(ws.latest_block_number(), 1);
    EXPECT_EQ(ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::NULLIFIER_TREE).root, root_at_one);
    EXPECT_THROW(ws.get_tree_info(fork_current(at_three), MerkleTreeId::NULLIFIER_TREE), std::runtime_error);
    EXPECT_EQ(ws.get_tree_info(fork_current(at_one), MerkleTreeId::NULLIFIER_TREE).root, root_at_one);

    // The chain carries on from block 1, and a finalized block cannot be unwound.
    sync_block(ws, FF(4), FF(0x1004));
    EXPECT_EQ(ws.latest_block_number(), 2);
    ws.finalize_blocks(2);
    EXPECT_EQ(ws.status().finalized_block_number, 2);
    sync_block(ws, FF(5), FF(0x1005));
    EXPECT_THROW(ws.unwind_blocks(1), std::runtime_error);
    EXPECT_THROW(ws.finalize_blocks(9), std::runtime_error);
}

TEST(ReferenceWorldState, RemovingHistoryStopsReadsOfOldBlocks)
{
    ReferenceWorldState ws;
    EXPECT_EQ(ws.status().oldest_historical_block, 0);
    for (int i = 1; i <= 4; ++i) {
        sync_block(ws, FF(i), FF(0x1000 + i));
    }
    EXPECT_EQ(ws.status().oldest_historical_block, 1);
    EXPECT_THROW(ws.remove_historical_blocks(3), std::runtime_error);
    ws.finalize_blocks(3);
    ws.remove_historical_blocks(3);
    EXPECT_EQ(ws.status().oldest_historical_block, 3);
    EXPECT_THROW(ws.get_tree_info(at_block(2), MerkleTreeId::NOTE_HASH_TREE), std::runtime_error);
    EXPECT_EQ(size_of(ws, at_block(3), MerkleTreeId::NOTE_HASH_TREE), 3);
    EXPECT_THROW(ws.remove_historical_blocks(3), std::runtime_error);
}

TEST(ReferenceWorldState, SequentialNullifierWitnessesAreConsistent)
{
    ReferenceWorldState ws;
    const FF nullifier(0x1234);
    auto low = ws.find_low_leaf(LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE, nullifier);
    EXPECT_FALSE(low.is_already_present);

    std::vector<NullifierLeafValue> leaves{ NullifierLeafValue(nullifier) };
    auto result = ws.sequential_insert_nullifiers(CANONICAL, leaves);
    ASSERT_EQ(result.low_leaf_witness_data.size(), 1);
    ASSERT_EQ(result.insertion_witness_data.size(), 1);
    EXPECT_EQ(result.low_leaf_witness_data[0].index, low.index);
    EXPECT_EQ(result.insertion_witness_data[0].index, ReferenceWorldState::INDEXED_TREE_INITIAL_SIZE);

    auto index = ws.find_leaf_index(LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE, nullifier, 0);
    ASSERT_EQ(index, ReferenceWorldState::INDEXED_TREE_INITIAL_SIZE);
    auto preimage = ws.get_nullifier_preimage(LATEST_UNCOMMITTED, *index);
    ASSERT_TRUE(preimage.has_value());
    EXPECT_EQ(preimage->leaf.nullifier, nullifier);
    EXPECT_EQ(ws.get_nullifier_preimage(LATEST_UNCOMMITTED, low.index)->nextKey, nullifier);

    // A membership witness read back from the tree reproduces its root.
    auto path = ws.get_sibling_path(LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE, *index);
    FF leaf_hash = aztec::NullifierTreeHashPolicy::hash(preimage->get_hash_inputs());
    EXPECT_EQ(root_from_path<aztec::NullifierTreeHashPolicy>(leaf_hash, *index, path),
              ws.get_tree_info(LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE).root);

    // Inserting it again fails and changes nothing; the committed view is untouched throughout.
    FF root = ws.get_tree_info(LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE).root;
    EXPECT_THROW(ws.sequential_insert_nullifiers(CANONICAL, leaves), std::runtime_error);
    EXPECT_EQ(ws.get_tree_info(LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE).root, root);
#ifdef AZTEC_PQ1FR
    // The canonical genesis nullifier root under pq1-fr (genesis.py; see ReferenceWorldStatePq1Fr below).
    EXPECT_EQ(ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::NULLIFIER_TREE).root,
              FF("0x0351f36bdfd7d9a1f18f8ec786ce477b50af6d38d5bfe7afb8110b7ddbffbb27"));
#else
    EXPECT_EQ(ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::NULLIFIER_TREE).root, FF(GENESIS_NULLIFIER_TREE_ROOT));
#endif
}

TEST(ReferenceWorldState, BatchInsertionTakesOneSlotPerValue)
{
    // A batch takes one slot per value at the value's own position, a zero value's left empty, and links
    // the values in key order, updating low leaves in descending key order.
    ReferenceWorldState batch;
    std::vector<NullifierLeafValue> leaves{ NullifierLeafValue(FF(0x3000)),
                                            NullifierLeafValue(FF(0)),
                                            NullifierLeafValue(FF(0x1000)),
                                            NullifierLeafValue(FF(0x2000)) };
    auto result = batch.batch_insert_nullifiers(CANONICAL, leaves, 2);
    EXPECT_EQ(size_of(batch, LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE),
              ReferenceWorldState::INDEXED_TREE_INITIAL_SIZE + 4);
    // The zero value's slot is empty: it reads as the empty leaf, as on a node.
    EXPECT_EQ(batch.get_nullifier_preimage(LATEST_UNCOMMITTED, ReferenceWorldState::INDEXED_TREE_INITIAL_SIZE + 1),
              IndexedLeaf<NullifierLeafValue>::empty());

    ASSERT_EQ(result.sorted_leaves.size(), 4);
    EXPECT_EQ(result.sorted_leaves[0].second, 0);
    EXPECT_EQ(result.sorted_leaves[1].second, 3);
    EXPECT_EQ(result.sorted_leaves[2].second, 2);
    EXPECT_EQ(result.sorted_leaves[3].second, 1);
    ASSERT_EQ(result.low_leaf_witness_data.size(), 4);
    EXPECT_EQ(result.low_leaf_witness_data[3].index, 0);
    EXPECT_EQ(result.subtree_path.size(), NULLIFIER_TREE_HEIGHT - 2);

    // Every value is linked in key order.
    for (size_t i = 0; i < leaves.size(); ++i) {
        if (leaves[i].is_empty()) {
            continue;
        }
        auto index = batch.find_leaf_index(LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE, leaves[i].nullifier, 0);
        EXPECT_EQ(index, ReferenceWorldState::INDEXED_TREE_INITIAL_SIZE + i);
    }
    auto low_of_2000 = batch.find_low_leaf(LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE, FF(0x2000));
    EXPECT_TRUE(low_of_2000.is_already_present);
    EXPECT_EQ(
        batch.get_nullifier_preimage(LATEST_UNCOMMITTED, ReferenceWorldState::INDEXED_TREE_INITIAL_SIZE + 2)->nextKey,
        FF(0x2000));

    std::vector<NullifierLeafValue> duplicate{ NullifierLeafValue(FF(9)), NullifierLeafValue(FF(9)) };
    EXPECT_THROW(batch.batch_insert_nullifiers(CANONICAL, duplicate, 1), std::runtime_error);
}

TEST(ReferenceWorldState, PublicDataUpdatesInPlace)
{
    ReferenceWorldState ws;
    ws.sequential_insert_public_data(CANONICAL, std::vector{ PublicDataLeafValue(FF(5000), FF(1)) });
    auto size_after_insert = size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::PUBLIC_DATA_TREE);
    auto update = ws.sequential_insert_public_data(CANONICAL, std::vector{ PublicDataLeafValue(FF(5000), FF(2)) });
    EXPECT_EQ(size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::PUBLIC_DATA_TREE), size_after_insert);
    ASSERT_EQ(update.insertion_witness_data.size(), 1);
    EXPECT_EQ(update.insertion_witness_data[0].path, SiblingPath(PUBLIC_DATA_TREE_HEIGHT, FF::zero()));
    auto index = ws.find_leaf_index(LATEST_UNCOMMITTED, MerkleTreeId::PUBLIC_DATA_TREE, FF(5000), 0);
    ASSERT_TRUE(index.has_value());
    EXPECT_EQ(ws.get_public_data_preimage(LATEST_UNCOMMITTED, *index)->leaf.value, FF(2));
}

TEST(ReferenceWorldState, CheckpointsRevertAndCommit)
{
    ReferenceWorldState ws;
    ws.create_checkpoint(CANONICAL);
    ws.append_leaves(CANONICAL, MerkleTreeId::NOTE_HASH_TREE, std::vector<FF>{ FF(1) });
    ws.create_checkpoint(CANONICAL);
    ws.append_leaves(CANONICAL, MerkleTreeId::NOTE_HASH_TREE, std::vector<FF>{ FF(2) });
    ws.revert_checkpoint(CANONICAL);
    EXPECT_EQ(size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE), 1);
    ws.commit_checkpoint(CANONICAL);
    EXPECT_THROW(ws.commit_checkpoint(CANONICAL), std::runtime_error);
    EXPECT_EQ(size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE), 1);

    ws.create_checkpoint(CANONICAL);
    ws.create_checkpoint(CANONICAL);
    ws.append_leaves(CANONICAL, MerkleTreeId::NOTE_HASH_TREE, std::vector<FF>{ FF(3) });
    ws.revert_all_checkpoints(CANONICAL);
    EXPECT_THROW(ws.revert_checkpoint(CANONICAL), std::runtime_error);
    EXPECT_EQ(size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE), 1);

    ws.rollback();
    EXPECT_EQ(size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE), 0);
}

TEST(ReferenceWorldState, UpdateArchiveRequiresTheCurrentState)
{
    ReferenceWorldState ws;
    ws.append_leaves(CANONICAL, MerkleTreeId::NOTE_HASH_TREE, std::vector<FF>{ FF(7) });
    auto current = ws.get_state_reference(LATEST_UNCOMMITTED);
    EXPECT_THROW(ws.update_archive(CANONICAL, ws.get_initial_state_reference(), FF(99)), std::runtime_error);
    // Order is not part of the contract.
    std::reverse(current.begin(), current.end());
    ws.update_archive(CANONICAL, current, FF(99));
    EXPECT_EQ(size_of(ws, LATEST_UNCOMMITTED, MerkleTreeId::ARCHIVE), 2);
    EXPECT_EQ(ws.get_leaf_value(LATEST_UNCOMMITTED, MerkleTreeId::ARCHIVE, 1), FF(99));
    EXPECT_EQ(ws.find_leaf_index(LATEST_UNCOMMITTED, MerkleTreeId::ARCHIVE, FF(99), 0), 1);
}

// wasm does not find main() in gtest_main (see ecc_tests' secp256r1.test.cpp).
#ifdef __wasm__
GTEST_API_ int main(int argc, char** argv)
{
    testing::InitGoogleTest(&argc, argv);
    return RUN_ALL_TESTS();
}
#endif

#ifdef AZTEC_PQ1FR
// pq1-fr (AZTEC_PQ1FR): roots against leanvm-bake aztec_state/pq1fr/vectors.json (pq1fr.py rev 1), and against
// pq1fr.py runs for the genesis with the protocol nullifiers and for one insert past the tail.
TEST(ReferenceWorldStatePq1Fr, GenesisRootsMatchVectors)
{
    // vectors.json's genesis: 128 padding leaves per indexed tree, tail next = r - 1.
    ReferenceWorldState ws(GenesisConfig{});
    EXPECT_EQ(ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::NULLIFIER_TREE).root,
              FF("0x089994af3af4b9ecfa9e9ebc95f52f4151792d8ca82449e1dd3c0cf8affd201b"));
    EXPECT_EQ(ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::PUBLIC_DATA_TREE).root,
              FF("0x1d70dff85621d0f70d5fdb6d506da2b973341a92a4c024191854d40661a78ebe"));
    EXPECT_EQ(ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::NOTE_HASH_TREE).root,
              FF("0x1df2efeae2589f92ad8550e14561761d0fb2cf18e0a52bdc84285c10b0b7a79e"));
    EXPECT_EQ(ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::L1_TO_L2_MESSAGE_TREE).root,
              FF("0x173de2b8c4b0b6adecd80934dc1df71745bf9b359f382502ae6a149ea536c391"));

    auto tail = ws.get_nullifier_preimage(LATEST_COMMITTED, 127);
    ASSERT_TRUE(tail.has_value());
    EXPECT_EQ(tail->nextKey, -FF::one());
    EXPECT_EQ(tail->nextIndex, 0);
    EXPECT_EQ(aztec::NullifierTreeHashPolicy::hash(tail->get_hash_inputs()),
              FF("0x0cbc081b0d9353e0202e66e6dfed9c3c49bce8f844c5d8405d005168dc631b1f"));
    auto pd_tail = ws.get_public_data_preimage(LATEST_COMMITTED, 127);
    ASSERT_TRUE(pd_tail.has_value());
    EXPECT_EQ(aztec::PublicDataTreeHashPolicy::hash(pd_tail->get_hash_inputs()),
              FF("0x19493ce0b2eb167c8ecfc0c92b07a2a2cd50ea5a3411a1049a3220e1e70b087c"));
}

TEST(ReferenceWorldStatePq1Fr, CanonicalGenesisWithProtocolNullifiers)
{
    // Turbo's canonical genesis: 122 padding leaves, then the 6 pq1-fr protocol nullifiers, tail r - 1 (genesis.py).
    ReferenceWorldState ws;
    auto nullifiers = ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::NULLIFIER_TREE);
    EXPECT_EQ(nullifiers.size, 128);
    EXPECT_EQ(nullifiers.root, FF("0x0351f36bdfd7d9a1f18f8ec786ce477b50af6d38d5bfe7afb8110b7ddbffbb27"));
    // The genesis header hash and archive root: Poseidon2 over the pq1-fr roots. aztec-rs (aztec-epoch
    // tests/genesis.rs) and aztec-wsdb pin the same values.
    EXPECT_EQ(ws.get_leaf_value(LATEST_COMMITTED, MerkleTreeId::ARCHIVE, 0),
              FF("0x07e15d1e3054328caadf04729f8804ecfba6dfca113acdbfdd0a85c35e4cc477"));
    EXPECT_EQ(ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::ARCHIVE).root,
              FF("0x049a3161e244565178aff2ca7946621d2b5152bfabe0c6e32629fb0683edb47a"));
    EXPECT_EQ(nullifiers.root, genesis_nullifier_tree_root());
    EXPECT_EQ(ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::ARCHIVE).root, genesis_archive_root());
}

TEST(ReferenceWorldStatePq1Fr, AppendsAndInsertsMatchVectors)
{
    ReferenceWorldState ws(GenesisConfig{});
    std::vector<FF> notes{ FF(1), FF(2), FF(3) };
    ws.append_leaves(CANONICAL, MerkleTreeId::NOTE_HASH_TREE, notes);
    ws.append_leaves(CANONICAL, MerkleTreeId::L1_TO_L2_MESSAGE_TREE, notes);
    EXPECT_EQ(ws.get_tree_info(LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE).root,
              FF("0x0cc2502e50025d84b01576101248b97d8f9d65fd3618e537ed968c370ae21d07"));
    EXPECT_EQ(ws.get_tree_info(LATEST_UNCOMMITTED, MerkleTreeId::L1_TO_L2_MESSAGE_TREE).root,
              FF("0x11cabd37365c4f93fd89c54bb0c0de365038fc5a4bfa585b1180f6dff8432d18"));

    // A key past the tail inherits the tail's next (r - 1) and index 0; the old tail now points at it.
    std::vector<NullifierLeafValue> nullifiers{ NullifierLeafValue(FF(1000)) };
    ws.batch_insert_nullifiers(CANONICAL, nullifiers, 0);
    EXPECT_EQ(ws.get_tree_info(LATEST_UNCOMMITTED, MerkleTreeId::NULLIFIER_TREE).root,
              FF("0x1e8a6807e426b8db64d34bbdc453ba06019a4e66f3d7118663bb6803f6000e73"));
    auto fresh = ws.get_nullifier_preimage(LATEST_UNCOMMITTED, 128);
    ASSERT_TRUE(fresh.has_value());
    EXPECT_EQ(fresh->nextKey, -FF::one());
    EXPECT_EQ(fresh->nextIndex, 0);

    std::vector<PublicDataLeafValue> writes{ PublicDataLeafValue(FF(1000), FF(7)) };
    ws.sequential_insert_public_data(CANONICAL, writes);
    EXPECT_EQ(ws.get_tree_info(LATEST_UNCOMMITTED, MerkleTreeId::PUBLIC_DATA_TREE).root,
              FF("0x1ce13727ce4eb8928d161238a8fa37ae203126615c61822fb88033706ecce7a5"));

    // Paths verify under each tree's own node domain.
    auto path = ws.get_sibling_path(LATEST_UNCOMMITTED, MerkleTreeId::NOTE_HASH_TREE, 1);
    EXPECT_EQ(root_from_path<aztec::NoteHashTreeHashPolicy>(FF(2), 1, path),
              FF("0x0cc2502e50025d84b01576101248b97d8f9d65fd3618e537ed968c370ae21d07"));
}

TEST(ReferenceWorldStatePq1Fr, ArchiveStaysPoseidon2)
{
    static_assert(std::is_same_v<aztec::ArchiveTreeHashPolicy, aztec::AztecMerkleHashPolicy>);
    ReferenceWorldState ws(GenesisConfig{});
    auto archive = ws.get_tree_info(LATEST_COMMITTED, MerkleTreeId::ARCHIVE);
    auto path = ws.get_sibling_path(LATEST_COMMITTED, MerkleTreeId::ARCHIVE, 0);
    auto header = ws.get_leaf_value(LATEST_COMMITTED, MerkleTreeId::ARCHIVE, 0);
    ASSERT_TRUE(header.has_value());
    EXPECT_EQ(root_from_path<aztec::AztecMerkleHashPolicy>(*header, 0, path), archive.root);
}
#endif // AZTEC_PQ1FR
