#pragma once

#include "common/aztec_constants.hpp"
#include "field/field_element.hpp"
#include "field/poseidon2.hpp"
#ifdef AZTEC_PQ1FR
#include "field/pq1fr.hpp"
#endif
#include <cstdint>
#include <type_traits>
#include <vector>

namespace azteclabs::wsdb {

// Protocol domain separators - CONSENSUS constants sourced from the generated
// aztec_constants.hpp (single source of truth; the AVM hashes internal nodes with the same
// values). Per-tree separators stop sibling paths being transported across trees.
inline constexpr uint64_t DOM_SEP_MERKLE_HASH = DOM_SEP__MERKLE_HASH;
inline constexpr uint64_t DOM_SEP_NULLIFIER_MERKLE = DOM_SEP__NULLIFIER_MERKLE;
inline constexpr uint64_t DOM_SEP_PUBLIC_DATA_MERKLE = DOM_SEP__PUBLIC_DATA_MERKLE;
inline constexpr uint64_t DOM_SEP_WRITTEN_SLOTS_MERKLE = DOM_SEP__WRITTEN_SLOTS_MERKLE;
inline constexpr uint64_t DOM_SEP_RETRIEVED_BYTECODES_MERKLE = DOM_SEP__RETRIEVED_BYTECODES_MERKLE;

// Baseline Poseidon2 policy (no domain separator), routed through the bb c_bind.
struct Poseidon2HashPolicy {
    static FieldElement hash(const std::vector<FieldElement>& inputs) { return poseidon2_hash(inputs); }
    static FieldElement hash_pair(const FieldElement& lhs, const FieldElement& rhs)
    {
        return poseidon2_hash({ lhs, rhs });
    }
    static FieldElement hash_pair_with_separator(uint64_t separator, const FieldElement& lhs, const FieldElement& rhs)
    {
        return poseidon2_hash_pair_with_separator(separator, lhs, rhs);
    }
    static FieldElement zero_hash() { return FieldElement::zero(); }
};

// Domain-separated internal-node hashing (mirrors azteclabs::wsdb::aztec::AztecMerkleHashPolicyT). `Tag` only makes
// policies with the same separator distinct types, so the three append-only trees are distinct tree types.
template <uint64_t Separator, int Tag = 0> struct AztecMerkleHashPolicyT : public Poseidon2HashPolicy {
    static FieldElement hash_pair(const FieldElement& lhs, const FieldElement& rhs)
    {
        return Poseidon2HashPolicy::hash_pair_with_separator(Separator, lhs, rhs);
    }
};

using NullifierMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP_NULLIFIER_MERKLE>;
using PublicDataMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP_PUBLIC_DATA_MERKLE>;
using WrittenSlotsMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP_WRITTEN_SLOTS_MERKLE>;
using RetrievedBytecodesMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP_RETRIEVED_BYTECODES_MERKLE>;
// Append-only trees (note-hash, L1->L2 message, archive) share the baseline separator.
using AztecMerkleHashPolicy = AztecMerkleHashPolicyT<DOM_SEP_MERKLE_HASH>;

#ifdef AZTEC_PQ1FR
// pq1-fr tree hashing (BLAKE3, T253; native-packages' copy of barretenberg's aztec::Pq1FrHashPolicy): internal nodes
// under the tree's node domain, indexed leaves under its leaf domain (LeafDomain is void for the append-only trees).
// Indexed trees built with it end their genesis chain at next = r - 1 (indexed_tail_key).
template <typename NodeDomain, typename LeafDomain = void> struct Pq1FrHashPolicy {
    static FieldElement hash(const std::vector<FieldElement>& inputs)
    {
        static_assert(!std::is_void_v<LeafDomain>, "this tree has no pq1-fr leaf domain");
        return pq1fr::hash(LeafDomain::key(), inputs);
    }
    static FieldElement hash_pair(const FieldElement& lhs, const FieldElement& rhs)
    {
        return pq1fr::hash(NodeDomain::key(), { lhs, rhs });
    }
    static FieldElement zero_hash() { return FieldElement::zero(); }
    static FieldElement indexed_tail_key() { return pq1fr::indexed_tail_sentinel(); }
};
#endif

// The world state's per-tree policies, switched by AZTEC_PQ1FR (default off: Poseidon2). With it the note hash,
// nullifier, public data and L1-to-L2 trees hash with pq1-fr under their own domains; the archive stays Poseidon2.
// Must match barretenberg's aztec::*TreeHashPolicy (aztec_hash_policy.hpp), which wsdb-ref uses.
#ifdef AZTEC_PQ1FR
using NoteHashTreeHashPolicy = Pq1FrHashPolicy<pq1fr::NoteHashNode>;
using NullifierTreeHashPolicy = Pq1FrHashPolicy<pq1fr::NullifierNode, pq1fr::NullifierLeaf>;
using PublicDataTreeHashPolicy = Pq1FrHashPolicy<pq1fr::PublicDataNode, pq1fr::PublicDataLeaf>;
using L1ToL2TreeHashPolicy = Pq1FrHashPolicy<pq1fr::L1ToL2Node>;
#else
using NoteHashTreeHashPolicy = AztecMerkleHashPolicyT<DOM_SEP_MERKLE_HASH, 1>;
using NullifierTreeHashPolicy = NullifierMerkleHashPolicy;
using PublicDataTreeHashPolicy = PublicDataMerkleHashPolicy;
using L1ToL2TreeHashPolicy = AztecMerkleHashPolicyT<DOM_SEP_MERKLE_HASH, 2>;
#endif
using ArchiveTreeHashPolicy = AztecMerkleHashPolicyT<DOM_SEP_MERKLE_HASH, 3>;

} // namespace azteclabs::wsdb

// In the decoupled build, the forked merkle code refers to these under barretenberg's
// original namespaces (merkle_tree::Poseidon2HashPolicy, aztec::*). Inject them.
namespace azteclabs::wsdb::merkle_tree {
using ::azteclabs::wsdb::Poseidon2HashPolicy;
} // namespace azteclabs::wsdb::merkle_tree
namespace azteclabs::wsdb::aztec {
using ::azteclabs::wsdb::ArchiveTreeHashPolicy;
using ::azteclabs::wsdb::AztecMerkleHashPolicy;
using ::azteclabs::wsdb::L1ToL2TreeHashPolicy;
using ::azteclabs::wsdb::NoteHashTreeHashPolicy;
using ::azteclabs::wsdb::NullifierMerkleHashPolicy;
using ::azteclabs::wsdb::NullifierTreeHashPolicy;
using ::azteclabs::wsdb::PublicDataMerkleHashPolicy;
using ::azteclabs::wsdb::PublicDataTreeHashPolicy;
using ::azteclabs::wsdb::RetrievedBytecodesMerkleHashPolicy;
using ::azteclabs::wsdb::WrittenSlotsMerkleHashPolicy;
} // namespace azteclabs::wsdb::aztec
