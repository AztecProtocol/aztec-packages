#pragma once

#include <cstdint>
#include <optional>
#include <string_view>
#include <vector>

#include "barretenberg/aztec/aztec_constants.hpp"
#include "barretenberg/vm2/common/field.hpp"
#include "barretenberg/vm2/simulation/interfaces/poseidon2.hpp"
#ifdef AZTEC_PQ1FR
#include "barretenberg/crypto/pq1fr/pq1fr.hpp"
#endif

namespace bb::avm2::simulation {

// Aztec shares DOM_SEP__MERKLE_HASH between the note hash, L1-to-L2 and archive trees. pq1-fr gives the first two their
// own node domains and keeps the archive on Poseidon2, so their call sites pass these tags instead.
#ifdef AZTEC_PQ1FR
inline constexpr uint64_t NOTE_HASH_TREE_MERKLE_SEP = 0x7071316e6f746531ULL;
inline constexpr uint64_t L1_TO_L2_TREE_MERKLE_SEP = 0x7071316c316c3231ULL;
#else
inline constexpr uint64_t NOTE_HASH_TREE_MERKLE_SEP = DOM_SEP__MERKLE_HASH;
inline constexpr uint64_t L1_TO_L2_TREE_MERKLE_SEP = DOM_SEP__MERKLE_HASH;
#endif

#ifdef AZTEC_PQ1FR
/** The pq1-fr domain that replaces a Poseidon2 separator for a hash the client also computes; nullopt keeps Poseidon2. */
inline std::optional<std::string_view> pq1fr_domain_for_separator(const FF& sep)
{
    const uint256_t s = static_cast<uint256_t>(sep);
    if (s.data[1] != 0 || s.data[2] != 0 || s.data[3] != 0) {
        return std::nullopt;
    }
    switch (s.data[0]) {
    case DOM_SEP__SILOED_NULLIFIER:
        return "SILOED_NULLIFIER";
    case DOM_SEP__SILOED_NOTE_HASH:
        return "SILOED_NOTE_HASH";
    case DOM_SEP__NOTE_HASH_NONCE:
        return "NOTE_HASH_NONCE";
    case DOM_SEP__UNIQUE_NOTE_HASH:
        return "UNIQUE_NOTE_HASH";
    case DOM_SEP__PUBLIC_LEAF_SLOT:
        return "PUBLIC_LEAF_SLOT";
    case DOM_SEP__PUBLIC_STORAGE_MAP_SLOT:
        return "PUBLIC_STORAGE_MAP_SLOT";
    case DOM_SEP__CONTRACT_CLASS_ID:
        return "CONTRACT_CLASS_ID";
    case DOM_SEP__NULLIFIER_MERKLE:
        return "NULLIFIER_NODE";
    case DOM_SEP__PUBLIC_DATA_MERKLE:
        return "PUBLIC_DATA_NODE";
    case NOTE_HASH_TREE_MERKLE_SEP:
        return "NOTE_HASH_NODE";
    case L1_TO_L2_TREE_MERKLE_SEP:
        return "L1_TO_L2_NODE";
    default:
        return std::nullopt;
    }
}

inline FF pq1fr_hash_named(std::string_view domain, std::span<const FF> inputs)
{
    // One key per domain string; the set of domains is small and fixed.
    static thread_local std::vector<std::pair<std::string_view, crypto::pq1fr::Key>> keys;
    for (const auto& [name, key] : keys) {
        if (name == domain) {
            return crypto::pq1fr::hash(key, inputs);
        }
    }
    keys.emplace_back(domain, crypto::pq1fr::domain_key(domain));
    return crypto::pq1fr::hash(keys.back().second, inputs);
}
#endif

/**
 * @brief Poseidon2(sep, inputs...) as Aztec defines it, or under AZTEC_PQ1FR the pq1-fr hash H_D(inputs...) when `sep`
 * names a protocol hash the client proof also computes (leanvm-bake aztec_state/pq1fr/SPEC.md §3).
 */
inline FF protocol_hash(Poseidon2Interface& poseidon2, const std::vector<FF>& sep_and_inputs)
{
#ifdef AZTEC_PQ1FR
    if (auto domain = pq1fr_domain_for_separator(sep_and_inputs.at(0))) {
        return pq1fr_hash_named(*domain, std::span<const FF>(sep_and_inputs).subspan(1));
    }
#endif
    return poseidon2.hash(sep_and_inputs);
}

/** An indexed tree leaf's hash: Poseidon2 of its preimage, or under AZTEC_PQ1FR the tree's pq1-fr leaf domain. */
inline FF indexed_leaf_hash(Poseidon2Interface& poseidon2, uint64_t merkle_sep, const std::vector<FF>& preimage)
{
#ifdef AZTEC_PQ1FR
    if (merkle_sep == DOM_SEP__NULLIFIER_MERKLE) {
        return pq1fr_hash_named("NULLIFIER_LEAF", preimage);
    }
    if (merkle_sep == DOM_SEP__PUBLIC_DATA_MERKLE) {
        return pq1fr_hash_named("PUBLIC_DATA_LEAF", preimage);
    }
#else
    static_cast<void>(merkle_sep);
#endif
    return poseidon2.hash(preimage);
}

} // namespace bb::avm2::simulation
