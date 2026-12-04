#pragma once

#include "barretenberg/aztec/aztec_constants.hpp"
#include "barretenberg/crypto/merkle_tree/hash.hpp"
#include "barretenberg/crypto/merkle_tree/indexed_leaf.hpp"
#ifdef AZTEC_PQ1FR
#include "barretenberg/crypto/pq1fr/pq1fr.hpp"
#endif
#include <type_traits>

namespace bb::aztec {

/**
 * @brief Aztec-specific hash policy for Merkle trees, parameterised by a tree-specific domain
 *        separator for internal-node hashing.
 *
 * Append-only trees (note-hash, L1->L2 message, archive) instantiate this template with
 * DOM_SEP__MERKLE_HASH. Indexed trees instantiate it with a tree-specific constant
 * (DOM_SEP__NULLIFIER_MERKLE, DOM_SEP__PUBLIC_DATA_MERKLE, DOM_SEP__WRITTEN_SLOTS_MERKLE,
 * DOM_SEP__RETRIEVED_BYTECODES_MERKLE), so that sibling paths cannot be transported across
 * trees even if two leaves happen to collide.
 */
template <uint64_t Separator> struct AztecMerkleHashPolicyT : public crypto::merkle_tree::Poseidon2HashPolicy {
    static bb::fr hash_pair(const bb::fr& lhs, const bb::fr& rhs)
    {
        return Poseidon2HashPolicy::hash_pair_with_separator(Separator, lhs, rhs);
    }
};

// Per-tree instantiations for the 4 indexed trees.
using NullifierMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP__NULLIFIER_MERKLE>;
using PublicDataMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP__PUBLIC_DATA_MERKLE>;
using WrittenSlotsMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP__WRITTEN_SLOTS_MERKLE>;
using RetrievedBytecodesMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP__RETRIEVED_BYTECODES_MERKLE>;

// Default policy, shared by the 3 append-only trees (note-hash, L1->L2, archive).
using AztecMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP__MERKLE_HASH>;

// Leaf-type -> hash policy trait. Lets generic world-state template code pick the right per-tree
// policy without hard-coding HashPolicy at every instantiation.
template <typename Leaf> struct MerkleHashPolicyFor;
template <> struct MerkleHashPolicyFor<crypto::merkle_tree::NullifierLeafValue> {
    using type = NullifierMerkleHashPolicy;
};
template <> struct MerkleHashPolicyFor<crypto::merkle_tree::PublicDataLeafValue> {
    using type = PublicDataMerkleHashPolicy;
};
// Append-only tree leaves are bare fr (hash directly stored); they use the baseline policy.
template <> struct MerkleHashPolicyFor<bb::fr> {
    using type = AztecMerkleHashPolicy;
};

template <typename Leaf> using MerkleHashPolicyForT = typename MerkleHashPolicyFor<Leaf>::type;

#ifdef AZTEC_PQ1FR
/**
 * @brief pq1-fr tree hashing (BLAKE3, T253): internal nodes under the tree's node domain, indexed leaves under its
 *        leaf domain. LeafDomain is void for the append-only trees, whose leaves are values, not hashes.
 */
template <typename NodeDomain, typename LeafDomain = void> struct Pq1FrHashPolicy {
    static bb::fr hash(const std::vector<bb::fr>& inputs)
    {
        static_assert(!std::is_void_v<LeafDomain>, "this tree has no pq1-fr leaf domain");
        return crypto::pq1fr::hash<LeafDomain>(inputs);
    }
    static bb::fr hash_pair(const bb::fr& lhs, const bb::fr& rhs)
    {
        const std::array<bb::fr, 2> in{ lhs, rhs };
        return crypto::pq1fr::hash<NodeDomain>(in);
    }
    static bb::fr zero_hash() { return bb::fr::zero(); }
};
#endif

/**
 * @brief The world state's per-tree hash policies, switched by AZTEC_PQ1FR (default off: Poseidon2, as above).
 * @details With AZTEC_PQ1FR the note hash, nullifier, public data and L1-to-L2 trees hash with pq1-fr, each under its
 * own node domain, and the indexed leaves under NULLIFIER_LEAF / PUBLIC_DATA_LEAF. The archive stays Poseidon2 (it
 * is Turbo's, the client never computes it). The AVM's own policies above (written slots, retrieved bytecodes) and
 * the private-function tree are not world-state trees and do not switch.
 */
#ifdef AZTEC_PQ1FR
using NoteHashTreeHashPolicy = Pq1FrHashPolicy<crypto::pq1fr::NoteHashNode>;
using NullifierTreeHashPolicy = Pq1FrHashPolicy<crypto::pq1fr::NullifierNode, crypto::pq1fr::NullifierLeaf>;
using PublicDataTreeHashPolicy = Pq1FrHashPolicy<crypto::pq1fr::PublicDataNode, crypto::pq1fr::PublicDataLeaf>;
using L1ToL2TreeHashPolicy = Pq1FrHashPolicy<crypto::pq1fr::L1ToL2Node>;
#else
using NoteHashTreeHashPolicy = AztecMerkleHashPolicy;
using NullifierTreeHashPolicy = NullifierMerkleHashPolicy;
using PublicDataTreeHashPolicy = PublicDataMerkleHashPolicy;
using L1ToL2TreeHashPolicy = AztecMerkleHashPolicy;
#endif
using ArchiveTreeHashPolicy = AztecMerkleHashPolicy;

/**
 * @brief The `next` key of the last leaf of an indexed tree's genesis chain (its next index is 0 either way). Under
 * Poseidon2 the chain wraps: the key of leaf 0, `wrap_key`. Under pq1-fr it is the sentinel r - 1. Inserts copy the
 * low leaf's next, so this is a genesis-only rule.
 */
inline bb::fr indexed_tree_genesis_tail_key([[maybe_unused]] const bb::fr& wrap_key)
{
#ifdef AZTEC_PQ1FR
    return crypto::pq1fr::indexed_tail_sentinel();
#else
    return wrap_key;
#endif
}

} // namespace bb::aztec
