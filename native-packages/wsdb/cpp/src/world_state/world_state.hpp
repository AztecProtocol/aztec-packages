#pragma once

#include "common/thread_pool.hpp"
#include "field/field_element.hpp"
#include "field/hash_policy.hpp"
#include "field/merkle_hash_policy_for.hpp"
#include "lmdblib/lmdb_environment.hpp"
#include "merkle_tree/append_only_tree/content_addressed_append_only_tree.hpp"
#include "merkle_tree/hash_path.hpp"
#include "merkle_tree/indexed_leaf.hpp"
#include "merkle_tree/indexed_tree/content_addressed_indexed_tree.hpp"
#include "merkle_tree/node_store/cached_content_addressed_tree_store.hpp"
#include "merkle_tree/response.hpp"
#include "merkle_tree/signal.hpp"
#include "merkle_tree/tree_db_stats.hpp"
#include "merkle_tree/tree_meta.hpp"
#include "merkle_tree/types.hpp"
#include "world_state/fork.hpp"
#include "world_state/tree_with_store.hpp"
#include "world_state/types.hpp"
#include "world_state/world_state_stores.hpp"
#include <algorithm>
#include <cstdint>
#include <exception>
#include <iterator>
#include <memory>
#include <msgpack.hpp>
#include <optional>
#include <stdexcept>
#include <type_traits>
#include <unordered_map>
#include <variant>

namespace azteclabs::wsdb::world_state {

using merkle_tree::index_t;

// BatchInsertionResult and SequentialInsertionResult are defined in crypto/merkle_tree/response.hpp
// (alongside LeafUpdateWitnessData) so the AVM can use them without depending on world_state.
using merkle_tree::BatchInsertionResult;
using merkle_tree::SequentialInsertionResult;

const uint64_t DEFAULT_MIN_NUMBER_OF_READERS = 128;

/**
 * @brief Holds the Merkle trees responsible for storing the state of the Aztec protocol.
 *
 * @note This class makes no checks against the rollup address being used. It is the responsibility of the caller to
 * erase the underlying data directory if the rollup address changes _before_ opening the database.
 */
class WorldState {
  public:
    WorldState(uint64_t thread_pool_size,
               const std::string& data_dir,
               uint64_t map_size,
               const std::unordered_map<MerkleTreeId, uint32_t>& tree_heights,
               const std::unordered_map<MerkleTreeId, index_t>& tree_prefill,
               uint32_t initial_header_generator_point,
               uint64_t genesis_timestamp = 0,
               bool ephemeral = false);

    WorldState(uint64_t thread_pool_size,
               const std::string& data_dir,
               const std::unordered_map<MerkleTreeId, uint64_t>& map_size,
               const std::unordered_map<MerkleTreeId, uint32_t>& tree_heights,
               const std::unordered_map<MerkleTreeId, index_t>& tree_prefill,
               uint32_t initial_header_generator_point,
               uint64_t genesis_timestamp = 0,
               bool ephemeral = false);

    WorldState(uint64_t thread_pool_size,
               const std::string& data_dir,
               uint64_t map_size,
               const std::unordered_map<MerkleTreeId, uint32_t>& tree_heights,
               const std::unordered_map<MerkleTreeId, index_t>& tree_prefill,
               const std::vector<PublicDataLeafValue>& prefilled_public_data,
               const std::vector<fr>& prefilled_nullifiers,
               uint32_t initial_header_generator_point,
               uint64_t genesis_timestamp = 0,
               bool ephemeral = false);

    /**
     * @param prefilled_nullifiers Nullifier leaves to pre-insert into the genesis nullifier tree (e.g. the protocol
     *                  contract registration nullifiers). Must be unique and strictly increasing in field value, and
     *                  distinct from the padding leaves implied by the nullifier tree prefill size.
     * @param ephemeral When true, every underlying LMDB env opens with `MDB_NOSYNC |
     *                  MDB_NOMETASYNC`. Commits return without waiting for fsync; the kernel
     *                  flushes lazily, files stay sparse. Intended for throwaway scratch
     *                  state. A crash mid-write yields an unrecoverable
     *                  env, so never enable on a node that needs to survive a restart.
     */
    WorldState(uint64_t thread_pool_size,
               const std::string& data_dir,
               const std::unordered_map<MerkleTreeId, uint64_t>& map_size,
               const std::unordered_map<MerkleTreeId, uint32_t>& tree_heights,
               const std::unordered_map<MerkleTreeId, index_t>& tree_prefill,
               const std::vector<PublicDataLeafValue>& prefilled_public_data,
               const std::vector<fr>& prefilled_nullifiers,
               uint32_t initial_header_generator_point,
               uint64_t genesis_timestamp = 0,
               bool ephemeral = false);

    /**
     * @brief Copies all underlying LMDB stores to the target directory while acquiring a write lock
     *
     * @param dstPath Parent folder where trees will be copied
     * @param compact Whether to compact stores when copying
     */
    void copy_stores(const std::string& dstPath, bool compact) const;

    /**
     * @brief Get tree metadata for a particular tree
     *
     * @param revision The revision to query
     * @param tree_id The ID of the tree
     * @return TreeInfo
     */
    merkle_tree::TreeMetaResponse get_tree_info(const WorldStateRevision& revision, MerkleTreeId tree_id) const;

    /**
     * @brief Gets the state reference for all the trees in the world state
     *
     * @param revision The revision to query
     * @return StateReference
     */
    StateReference get_state_reference(const WorldStateRevision& revision) const;

    /**
     * @brief Gets the initial state reference for all the trees in the world state
     *
     * @return StateReference
     */
    StateReference get_initial_state_reference() const;

    /**
     * @brief Get the sibling path object for a leaf in a tree
     *
     * @param revision The revision to query
     * @param tree_id The ID of the tree
     * @param leaf_index The index of the leaf
     * @return merkle_tree::fr_sibling_path
     */
    merkle_tree::fr_sibling_path get_sibling_path(const WorldStateRevision& revision,
                                                  MerkleTreeId tree_id,
                                                  index_t leaf_index) const;

    void get_block_numbers_for_leaf_indices(const WorldStateRevision& revision,
                                            MerkleTreeId tree_id,
                                            const std::vector<index_t>& leafIndices,
                                            std::vector<std::optional<block_number_t>>& blockNumbers) const;

    /**
     * @brief Get the leaf preimage object
     *
     * @tparam T the type of the leaf. Either NullifierLeafValue, PublicDataLeafValue
     * @param revision The revision to query
     * @param tree_id The ID of the tree
     * @param leaf_index The index of the leaf
     * @return std::optional<T> The IndexedLeaf object or nullopt if the leaf does not exist
     */
    template <typename T>
    std::optional<merkle_tree::IndexedLeaf<T>> get_indexed_leaf(const WorldStateRevision& revision,
                                                                MerkleTreeId tree_id,
                                                                index_t leaf_index) const;

    /**
     * @brief Gets the value of a leaf in a tree
     *
     * @tparam T the type of the leaf. Either fr, NullifierLeafValue, PublicDataLeafValue
     * @param revision The revision to query
     * @param tree_id The ID of the tree
     * @param leaf_index The index of the leaf
     * @return std::optional<T> The value of the leaf or nullopt if the leaf does not exist
     */
    template <typename T>
    std::optional<T> get_leaf(const WorldStateRevision& revision, MerkleTreeId tree_id, index_t leaf_index) const;

    /**
     * @brief Finds the leaf that would have its nextIdx/nextValue fields modified if the target leaf were to be
     * inserted into the tree. If the value already exists in the tree, the leaf with the same value is returned.
     *
     * @param revision The revision to query
     * @param tree_id The ID of the tree
     * @param leaf_key The leaf to find the predecessor of
     * @return GetLowIndexedLeafResponse
     */
    merkle_tree::GetLowIndexedLeafResponse find_low_leaf_index(const WorldStateRevision& revision,
                                                               MerkleTreeId tree_id,
                                                               const fr& leaf_key) const;

    /**
     * @brief Finds the index of a leaf in a tree
     *
     * @param revision The revision to query
     * @param tree_id The ID of the tree
     * @param leaves The leaves to find
     * @param indices The indices to be updated
     * @param start_index The index to start searching from
     */
    template <typename T>
    void find_leaf_indices(const WorldStateRevision& revision,
                           MerkleTreeId tree_id,
                           const std::vector<T>& leaves,
                           std::vector<std::optional<index_t>>& indices,
                           index_t start_index = 0) const;

    /**
     * @brief Finds the sibling paths of leaves in a tree
     *
     * @param revision The revision to query
     * @param tree_id The ID of the tree
     * @param leaves The leaves to find paths for
     * @param paths The paths to be retrieved
     */
    template <typename T>
    void find_sibling_paths(const WorldStateRevision& revision,
                            MerkleTreeId tree_id,
                            const std::vector<T>& leaves,
                            std::vector<std::optional<SiblingPathAndIndex>>& paths) const;

    /**
     * @brief Appends a set of leaves to an existing Merkle Tree.
     *
     * @tparam T The type of the leaves.
     * @param tree_id The ID of the Merkle Tree.
     * @param leaves The leaves to append.
     */
    template <typename T>
    void append_leaves(MerkleTreeId tree_id, const std::vector<T>& leaves, Fork::Id fork_id = CANONICAL_FORK_ID);

    /**
     * @brief Batch inserts a set of leaves into an indexed Merkle Tree.
     *
     * @tparam T The type of the leaves.
     * @param tree_id The ID of the Merkle Tree.
     * @param leaves The leaves to insert.
     * @return BatchInsertionResult<T>
     */
    template <typename T>
    BatchInsertionResult<T> batch_insert_indexed_leaves(MerkleTreeId tree_id,
                                                        const std::vector<T>& leaves,
                                                        uint32_t subtree_depth,
                                                        Fork::Id fork_id = CANONICAL_FORK_ID);

    /**
     * @brief Inserts a set of leaves sequentially into an indexed Merkle Tree.
     *
     * @tparam T The type of the leaves.
     * @param tree_id The ID of the Merkle Tree.
     * @param leaves The leaves to insert.
     * @return SequentialInsertionResult<T>
     */
    template <typename T>
    SequentialInsertionResult<T> insert_indexed_leaves(MerkleTreeId tree_id,
                                                       const std::vector<T>& leaves,
                                                       Fork::Id fork_id = CANONICAL_FORK_ID);

    /**
     * @brief Updates a leaf in an existing Merkle Tree.
     *
     * @param new_value The new value of the leaf.
     */
    void update_public_data(const merkle_tree::PublicDataLeafValue& new_value, Fork::Id fork_id = CANONICAL_FORK_ID);

    /**
     * @brief Updates the archive tree with a new block.
     *
     * @param block_state_ref The state reference of the block.
     * @param block_hash The hash of the block.
     * @param fork_id The fork ID to update.
     */
    void update_archive(const StateReference& block_state_ref,
                        const fr& block_header_hash,
                        Fork::Id fork_id = CANONICAL_FORK_ID);

    /**
     * @brief Commits the current state of the world state.
     */
    std::pair<bool, std::string> commit(WorldStateStatusFull& status);

    /**
     * @brief Rolls back any uncommitted changes made to the world state.
     */
    void rollback();

    uint64_t create_fork(const std::optional<block_number_t>& blockNumber);
    void delete_fork(const uint64_t& forkId);

    WorldStateStatusSummary set_finalized_blocks(const block_number_t& toBlockNumber);
    WorldStateStatusFull unwind_blocks(const block_number_t& toBlockNumber);
    WorldStateStatusFull remove_historical_blocks(const block_number_t& toBlockNumber);

    void get_status_summary(WorldStateStatusSummary& status) const;
    WorldStateStatusFull sync_block(const StateReference& block_state_ref,
                                    const fr& block_header_hash,
                                    const std::vector<fr>& notes,
                                    const std::vector<fr>& l1_to_l2_messages,
                                    const std::vector<merkle_tree::NullifierLeafValue>& nullifiers,
                                    const std::vector<merkle_tree::PublicDataLeafValue>& public_writes,
                                    const std::optional<fr>& expected_archive_root = std::nullopt,
                                    const std::optional<fr>& expected_previous_archive_root = std::nullopt);

    uint32_t checkpoint(const uint64_t& forkId);
    void commit_checkpoint(const uint64_t& forkId);
    void revert_checkpoint(const uint64_t& forkId);
    void commit_all_checkpoints_to(const uint64_t& forkId, uint32_t depth);
    void revert_all_checkpoints_to(const uint64_t& forkId, uint32_t depth);

  private:
    std::shared_ptr<azteclabs::wsdb::ThreadPool> _workers;
    WorldStateStores::Ptr _persistentStores;

    std::unordered_map<MerkleTreeId, uint32_t> _tree_heights;
    std::unordered_map<MerkleTreeId, index_t> _initial_tree_size;
    mutable std::mutex mtx;
    std::unordered_map<uint64_t, Fork::SharedPtr> _forks;
    uint64_t _forkId = 0;
    uint32_t _initial_header_generator_point;
    uint64_t _genesis_timestamp;

    TreeStateReference get_tree_snapshot(MerkleTreeId id);
    void create_canonical_fork(const std::string& dataDir,
                               const std::unordered_map<MerkleTreeId, uint64_t>& dbSize,
                               const std::vector<PublicDataLeafValue>& prefilled_public_data,
                               const std::vector<fr>& prefilled_nullifiers,
                               uint64_t maxReaders,
                               bool ephemeral);

    Fork::SharedPtr retrieve_fork(const uint64_t& forkId) const;
    Fork::SharedPtr create_new_fork(const block_number_t& blockNumber);
    void remove_forks_for_block(const block_number_t& blockNumber);

    bool unwind_block(const block_number_t& blockNumber, WorldStateStatusFull& status);
    bool remove_historical_block(const block_number_t& blockNumber, WorldStateStatusFull& status);
    bool set_finalized_block(const block_number_t& blockNumber);

    void get_all_tree_info(const WorldStateRevision& revision, std::array<TreeMeta, NUM_TREES>& responses) const;

    void validate_trees_are_equally_synched();

    WorldStateStatusFull attempt_tree_resync();

    static bool block_state_matches_world_state(const StateReference& block_state_ref,
                                                const StateReference& tree_state_ref);

    bool is_archive_tip(const WorldStateRevision& revision, const fr& block_header_hash) const;

    bool is_same_state_reference(const WorldStateRevision& revision, const StateReference& state_ref) const;
    static fr compute_initial_block_header_hash(const StateReference& initial_state_ref,
                                                uint32_t generator_point,
                                                uint64_t genesis_timestamp = 0);

    static StateReference get_state_reference(const WorldStateRevision& revision,
                                              Fork::SharedPtr fork,
                                              bool initial_state = false);

    static bool determine_if_synched(std::array<TreeMeta, NUM_TREES>& metaResponses);

    static void get_status_summary_from_meta_responses(WorldStateStatusSummary& status,
                                                       std::array<TreeMeta, NUM_TREES>& metaResponses);

    static void populate_status_summary(WorldStateStatusFull& status);

    /**
     * Runs `insert(on_done)` on `tree` inside a checkpoint of that tree alone, committed if the insertion succeeds and
     * reverted if it fails. An indexed insertion writes leaf preimages and key indices to the tree's cache before it
     * finds a duplicate key, so without the checkpoint a failed insertion would leave the cache out of step with the
     * tree.
     */
    template <typename TreeType, typename Insert> static void insert_atomically(TreeType& tree, Insert&& insert);

    template <typename TreeType>
    void commit_tree(TreeDBStats& dbStats,
                     Signal& signal,
                     TreeType& tree,
                     std::atomic_bool& success,
                     std::string& message,
                     TreeMeta& meta);

    template <typename TreeType>
    void unwind_tree(TreeDBStats& dbStats,
                     Signal& signal,
                     TreeType& tree,
                     std::atomic_bool& success,
                     std::string& message,
                     TreeMeta& meta,
                     const block_number_t& blockNumber);

    template <typename TreeType>
    void remove_historic_block_for_tree(TreeDBStats& dbStats,
                                        Signal& signal,
                                        TreeType& tree,
                                        std::atomic_bool& success,
                                        std::string& message,
                                        TreeMeta& meta,
                                        const block_number_t& blockNumber);
};

template <typename TreeType>
void WorldState::commit_tree(TreeDBStats& dbStats,
                             Signal& signal,
                             TreeType& tree,
                             std::atomic_bool& success,
                             std::string& message,
                             TreeMeta& meta)
{
    tree.commit([&](TypedResponse<CommitResponse>& response) {
        bool expected = true;
        if (!response.success && success.compare_exchange_strong(expected, false)) {
            message = response.message;
        }
        dbStats = std::move(response.inner.stats);
        meta = std::move(response.inner.meta);
        signal.signal_decrement();
    });
}

template <typename TreeType>
void WorldState::unwind_tree(TreeDBStats& dbStats,
                             Signal& signal,
                             TreeType& tree,
                             std::atomic_bool& success,
                             std::string& message,
                             TreeMeta& meta,
                             const block_number_t& blockNumber)
{
    tree.unwind_block(blockNumber, [&](TypedResponse<UnwindResponse>& response) {
        bool expected = true;
        if (!response.success && success.compare_exchange_strong(expected, false)) {
            message = response.message;
        }
        dbStats = std::move(response.inner.stats);
        meta = std::move(response.inner.meta);
        signal.signal_decrement();
    });
}

template <typename TreeType>
void WorldState::remove_historic_block_for_tree(TreeDBStats& dbStats,
                                                Signal& signal,
                                                TreeType& tree,
                                                std::atomic_bool& success,
                                                std::string& message,
                                                TreeMeta& meta,
                                                const block_number_t& blockNumber)
{
    tree.remove_historic_block(blockNumber, [&](TypedResponse<RemoveHistoricResponse>& response) {
        bool expected = true;
        if (!response.success && success.compare_exchange_strong(expected, false)) {
            message = response.message;
        }
        dbStats = std::move(response.inner.stats);
        meta = std::move(response.inner.meta);
        signal.signal_decrement();
    });
}

template <typename T>
std::optional<merkle_tree::IndexedLeaf<T>> WorldState::get_indexed_leaf(const WorldStateRevision& rev,
                                                                        MerkleTreeId id,
                                                                        index_t leaf) const
{
    using Store = ContentAddressedCachedTreeStore<T>;
    using Tree = ContentAddressedIndexedTree<Store, aztec::MerkleHashPolicyForT<T>>;

    Fork::SharedPtr fork = retrieve_fork(rev.forkId);
    TypedResponse<GetIndexedLeafResponse<T>> local;

    if (auto* const wrapper = std::get_if<TreeWithStore<Tree>>(&fork->_trees.at(id))) {

        Signal signal;
        auto callback = [&](TypedResponse<GetIndexedLeafResponse<T>>& response) {
            local = std::move(response);
            signal.signal_level(0);
        };

        if (is_historical(rev)) {
            wrapper->tree->get_leaf(leaf, rev.blockNumber, rev.includeUncommitted, callback);
        } else {
            wrapper->tree->get_leaf(leaf, rev.includeUncommitted, callback);
        }
        signal.wait_for_level();

        if (!local.success) {
            throw std::runtime_error("Failed to find indexed leaf: " + local.message);
        }

        return local.inner.indexed_leaf;
    }

    throw std::runtime_error("Invalid tree type");
}

template <typename T>
std::optional<T> WorldState::get_leaf(const WorldStateRevision& revision,
                                      MerkleTreeId tree_id,
                                      index_t leaf_index) const
{
    using namespace merkle_tree;

    Fork::SharedPtr fork = retrieve_fork(revision.forkId);

    std::optional<T> leaf;
    bool success = true;
    std::string error_msg;
    Signal signal;
    if constexpr (std::is_same_v<fr, T>) {
        auto callback = [&signal, &leaf, &success, &error_msg](const TypedResponse<GetLeafResponse>& response) {
            if (!response.success || !response.inner.leaf.has_value()) {
                // TODO(#17755): Permeate errors to TS? (native_world_state_instance.ts -> call() translates this to
                // null)
                success = false;
                error_msg = response.message;
            } else {
                leaf = response.inner.leaf;
            }
            signal.signal_level();
        };

        with_append_only_tree(fork->_trees.at(tree_id), [&](const auto& wrapper) {
            if (is_historical(revision)) {
                wrapper.tree->get_leaf(leaf_index, revision.blockNumber, revision.includeUncommitted, callback);
            } else {
                wrapper.tree->get_leaf(leaf_index, revision.includeUncommitted, callback);
            }
        });
    } else {
        using Store = ContentAddressedCachedTreeStore<T>;
        using Tree = ContentAddressedIndexedTree<Store, aztec::MerkleHashPolicyForT<T>>;

        auto& wrapper = std::get<TreeWithStore<Tree>>(fork->_trees.at(tree_id));
        auto callback =
            [&signal, &leaf, &success, &error_msg](const TypedResponse<GetIndexedLeafResponse<T>>& response) {
                if (!response.success || !response.inner.indexed_leaf.has_value()) {
                    success = false;
                    error_msg = response.message;
                } else {
                    leaf = response.inner.indexed_leaf.value().leaf;
                }
                signal.signal_level();
            };

        if (is_historical(revision)) {
            wrapper.tree->get_leaf(leaf_index, revision.blockNumber, revision.includeUncommitted, callback);
        } else {
            wrapper.tree->get_leaf(leaf_index, revision.includeUncommitted, callback);
        }
    }

    signal.wait_for_level();

    return leaf;
}

template <typename T>
void WorldState::find_leaf_indices(const WorldStateRevision& rev,
                                   MerkleTreeId id,
                                   const std::vector<T>& leaves,
                                   std::vector<std::optional<index_t>>& indices,
                                   index_t start_index) const
{
    using namespace merkle_tree;

    Fork::SharedPtr fork = retrieve_fork(rev.forkId);
    TypedResponse<FindLeafIndexResponse> local;

    Signal signal;
    auto callback = [&](TypedResponse<FindLeafIndexResponse>& response) {
        local = std::move(response);
        signal.signal_level(0);
    };
    if constexpr (std::is_same_v<fr, T>) {
        with_append_only_tree(fork->_trees.at(id), [&](const auto& wrapper) {
            if (is_historical(rev)) {
                wrapper.tree->find_leaf_indices_from(
                    leaves, start_index, rev.blockNumber, rev.includeUncommitted, callback);
            } else {
                wrapper.tree->find_leaf_indices_from(leaves, start_index, rev.includeUncommitted, callback);
            }
        });

    } else {
        using Store = ContentAddressedCachedTreeStore<T>;
        using Tree = ContentAddressedIndexedTree<Store, aztec::MerkleHashPolicyForT<T>>;

        auto& wrapper = std::get<TreeWithStore<Tree>>(fork->_trees.at(id));
        if (is_historical(rev)) {
            wrapper.tree->find_leaf_indices_from(
                leaves, start_index, rev.blockNumber, rev.includeUncommitted, callback);
        } else {
            wrapper.tree->find_leaf_indices_from(leaves, start_index, rev.includeUncommitted, callback);
        }
    }

    signal.wait_for_level(0);

    if (!local.success || local.inner.leaf_indices.size() != leaves.size()) {
        throw std::runtime_error(local.message);
    }

    indices = std::move(local.inner.leaf_indices);
}

template <typename T>
void WorldState::find_sibling_paths(const WorldStateRevision& rev,
                                    MerkleTreeId id,
                                    const std::vector<T>& leaves,
                                    std::vector<std::optional<SiblingPathAndIndex>>& paths) const
{
    using namespace merkle_tree;

    Fork::SharedPtr fork = retrieve_fork(rev.forkId);
    TypedResponse<FindLeafPathResponse> local;

    Signal signal;
    auto callback = [&](TypedResponse<FindLeafPathResponse>& response) {
        local = std::move(response);
        signal.signal_level(0);
    };
    if constexpr (std::is_same_v<fr, T>) {
        with_append_only_tree(fork->_trees.at(id), [&](const auto& wrapper) {
            if (is_historical(rev)) {
                wrapper.tree->find_leaf_sibling_paths(leaves, rev.blockNumber, rev.includeUncommitted, callback);
            } else {
                wrapper.tree->find_leaf_sibling_paths(leaves, rev.includeUncommitted, callback);
            }
        });

    } else {
        using Store = ContentAddressedCachedTreeStore<T>;
        using Tree = ContentAddressedIndexedTree<Store, aztec::MerkleHashPolicyForT<T>>;

        auto& wrapper = std::get<TreeWithStore<Tree>>(fork->_trees.at(id));
        if (is_historical(rev)) {
            wrapper.tree->find_leaf_sibling_paths(leaves, rev.blockNumber, rev.includeUncommitted, callback);
        } else {
            wrapper.tree->find_leaf_sibling_paths(leaves, rev.includeUncommitted, callback);
        }
    }

    signal.wait_for_level(0);

    if (!local.success || local.inner.leaf_paths.size() != leaves.size()) {
        throw std::runtime_error(local.message);
    }

    paths = std::move(local.inner.leaf_paths);
}

template <typename T> void WorldState::append_leaves(MerkleTreeId id, const std::vector<T>& leaves, Fork::Id fork_id)
{
    using namespace merkle_tree;

    Fork::SharedPtr fork = retrieve_fork(fork_id);

    Signal signal;

    bool success = true;
    std::string error_msg;

    if constexpr (std::is_same_v<fr, T>) {
        auto callback = [&](const auto& resp) {
            if (!resp.success) {
                success = false;
                error_msg = resp.message;
            }
            signal.signal_level(0);
        };
        with_append_only_tree(fork->_trees.at(id), [&](auto& wrapper) { wrapper.tree->add_values(leaves, callback); });
    } else {
        using Store = ContentAddressedCachedTreeStore<T>;
        using Tree = ContentAddressedIndexedTree<Store, aztec::MerkleHashPolicyForT<T>>;
        auto& wrapper = std::get<TreeWithStore<Tree>>(fork->_trees.at(id));
        typename Tree::AddCompletionCallback callback = [&](const auto& resp) {
            if (!resp.success) {
                success = false;
                error_msg = resp.message;
            }
            signal.signal_level(0);
        };
        wrapper.tree->add_or_update_values(leaves, 0, callback);
    }

    signal.wait_for_level(0);

    if (!success) {
        throw std::runtime_error(error_msg);
    }
}

template <typename TreeType, typename Insert> void WorldState::insert_atomically(TreeType& tree, Insert&& insert)
{
    auto await_response = [](auto&& call) {
        Signal signal;
        bool success = true;
        std::string message;
        call([&](const auto& response) {
            success = response.success;
            message = response.message;
            signal.signal_level(0);
        });
        signal.wait_for_level();
        return std::make_pair(success, message);
    };

    auto [checkpointed, checkpoint_error] = await_response([&](auto on_done) {
        tree.checkpoint([&, on_done](TypedResponse<CheckpointResponse>& response) { on_done(response); });
    });
    if (!checkpointed) {
        throw std::runtime_error(checkpoint_error);
    }
    auto [inserted, insert_error] = await_response(insert);
    auto [ended, end_error] = await_response([&](auto on_done) {
        auto callback = [&, on_done](const Response& response) { on_done(response); };
        if (inserted) {
            tree.commit_checkpoint(callback);
        } else {
            tree.revert_checkpoint(callback);
        }
    });
    if (!inserted) {
        throw std::runtime_error(insert_error);
    }
    if (!ended) {
        throw std::runtime_error(end_error);
    }
}

template <typename T>
BatchInsertionResult<T> WorldState::batch_insert_indexed_leaves(MerkleTreeId id,
                                                                const std::vector<T>& leaves,
                                                                uint32_t subtree_depth,
                                                                Fork::Id fork_id)
{
    using namespace merkle_tree;
    using Store = ContentAddressedCachedTreeStore<T>;
    using Tree = ContentAddressedIndexedTree<Store, aztec::MerkleHashPolicyForT<T>>;

    Fork::SharedPtr fork = retrieve_fork(fork_id);

    BatchInsertionResult<T> result;
    const auto& wrapper = std::get<TreeWithStore<Tree>>(fork->_trees.at(id));

    insert_atomically(*wrapper.tree, [&](auto on_done) {
        wrapper.tree->add_or_update_values(
            leaves, subtree_depth, [&, on_done](const TypedResponse<AddIndexedDataResponse<T>>& response) {
                if (response.success) {
                    result.lowLeafWitnessData = *response.inner.lowLeafWitnessData;
                    result.sortedLeaves = *response.inner.sortedLeaves;
                    result.subtreePath = response.inner.subtreePath;
                }
                on_done(response);
            });
    });

    return result;
}

template <typename T>
SequentialInsertionResult<T> WorldState::insert_indexed_leaves(MerkleTreeId id,
                                                               const std::vector<T>& leaves,
                                                               Fork::Id fork_id)
{
    using namespace merkle_tree;
    using Store = ContentAddressedCachedTreeStore<T>;
    using Tree = ContentAddressedIndexedTree<Store, aztec::MerkleHashPolicyForT<T>>;

    Fork::SharedPtr fork = retrieve_fork(fork_id);

    SequentialInsertionResult<T> result;
    const auto& wrapper = std::get<TreeWithStore<Tree>>(fork->_trees.at(id));

    insert_atomically(*wrapper.tree, [&](auto on_done) {
        wrapper.tree->add_or_update_values_sequentially(
            leaves, [&, on_done](const TypedResponse<AddIndexedDataSequentiallyResponse<T>>& response) {
                if (response.success) {
                    result.lowLeafWitnessData = *response.inner.lowLeafWitnessData;
                    result.insertionWitnessData = *response.inner.insertionWitnessData;
                }
                on_done(response);
            });
    });

    return result;
}
} // namespace azteclabs::wsdb::world_state
