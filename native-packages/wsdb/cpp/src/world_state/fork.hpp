#pragma once

#include "field/hash_policy.hpp"
#include "merkle_tree/append_only_tree/content_addressed_append_only_tree.hpp"
#include "merkle_tree/indexed_tree/content_addressed_indexed_tree.hpp"
#include "merkle_tree/node_store/cached_content_addressed_tree_store.hpp"
#include "world_state/tree_with_store.hpp"
#include "world_state/types.hpp"
#include <memory>
#include <stdexcept>
#include <type_traits>
#include <unordered_map>
#include <variant>

namespace azteclabs::wsdb::world_state {

// The append-only trees (note hash, L1->L2 message, archive) are distinct types, one hash policy each
// (field/hash_policy.hpp: all Poseidon2 with the baseline separator by default; pq1-fr for the first two under
// AZTEC_PQ1FR).
using FrStore = merkle_tree::ContentAddressedCachedTreeStore<fr>;
using NoteHashTree = merkle_tree::ContentAddressedAppendOnlyTree<FrStore, aztec::NoteHashTreeHashPolicy>;
using L1ToL2Tree = merkle_tree::ContentAddressedAppendOnlyTree<FrStore, aztec::L1ToL2TreeHashPolicy>;
using ArchiveTree = merkle_tree::ContentAddressedAppendOnlyTree<FrStore, aztec::ArchiveTreeHashPolicy>;

using NullifierStore = merkle_tree::ContentAddressedCachedTreeStore<merkle_tree::NullifierLeafValue>;
using NullifierTree = merkle_tree::ContentAddressedIndexedTree<NullifierStore, aztec::NullifierTreeHashPolicy>;

using PublicDataStore = merkle_tree::ContentAddressedCachedTreeStore<merkle_tree::PublicDataLeafValue>;
using PublicDataTree = merkle_tree::ContentAddressedIndexedTree<PublicDataStore, aztec::PublicDataTreeHashPolicy>;

using Tree = std::variant<TreeWithStore<NoteHashTree>,
                          TreeWithStore<L1ToL2Tree>,
                          TreeWithStore<ArchiveTree>,
                          TreeWithStore<NullifierTree>,
                          TreeWithStore<PublicDataTree>>;

template <typename W> inline constexpr bool is_append_only_tree_v = false;
template <> inline constexpr bool is_append_only_tree_v<TreeWithStore<NoteHashTree>> = true;
template <> inline constexpr bool is_append_only_tree_v<TreeWithStore<L1ToL2Tree>> = true;
template <> inline constexpr bool is_append_only_tree_v<TreeWithStore<ArchiveTree>> = true;

/** Calls `f` with the append-only tree `tree` holds (whichever of the three); throws for an indexed tree. */
template <typename TreeVariant, typename F> void with_append_only_tree(TreeVariant& tree, F&& f)
{
    std::visit(
        [&](auto& wrapper) {
            if constexpr (is_append_only_tree_v<std::remove_cvref_t<decltype(wrapper)>>) {
                f(wrapper);
            } else {
                throw std::runtime_error("Invalid tree type: not an append-only tree");
            }
        },
        tree);
}

struct Fork {
    using Id = uint64_t;
    using SharedPtr = std::shared_ptr<Fork>;
    Id _forkId;
    std::unordered_map<MerkleTreeId, Tree> _trees;
    index_t _blockNumber;
};
} // namespace azteclabs::wsdb::world_state
