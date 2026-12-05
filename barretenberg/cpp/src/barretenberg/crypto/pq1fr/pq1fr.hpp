#pragma once
/**
 * pq1-fr: the BLAKE3 protocol hashes that fit BN254 Fr (spec: leanvm-bake aztec_state/pq1fr/SPEC.md, rev 1).
 *
 *   K_D       = BLAKE3("aztec-pq/fr1/" || D)                                   (unkeyed, 32 bytes)
 *   H_D(x..)  = T253(BLAKE3.keyed_hash(K_D, LE32(x_1) || ... || LE32(x_n)))
 *   T253(b)   = the 32-byte output read little-endian, & (2^253 - 1)            (always < r, no reduction)
 *
 * LE32(x) is the canonical integer's little-endian encoding (never barretenberg's Montgomery limbs).
 * This header covers the tree domains the world state needs; every input is at most one BLAKE3 chunk.
 */

#include "barretenberg/crypto/blake3s/blake3s.hpp"
#include "barretenberg/ecc/curves/bn254/fr.hpp"
#include "barretenberg/numeric/uint256/uint256.hpp"

#include <array>
#include <cstddef>
#include <cstdint>
#include <span>
#include <string_view>
#include <vector>

namespace bb::crypto::pq1fr {

using Key = std::array<uint8_t, 32>;
using Bytes32 = std::array<uint8_t, 32>;

inline constexpr std::string_view PREFIX = "aztec-pq/fr1/";
/** Inputs per hash this implementation takes: one BLAKE3 chunk of 32-byte fields. */
inline constexpr size_t MAX_INPUTS = blake3::BLAKE3_CHUNK_LEN / 32;

/** K_D = BLAKE3(PREFIX || D). */
inline Key domain_key(std::string_view domain)
{
    std::vector<uint8_t> msg(PREFIX.begin(), PREFIX.end());
    msg.insert(msg.end(), domain.begin(), domain.end());
    return blake3::blake3s_constexpr(msg.data(), msg.size());
}

/** The untruncated keyed BLAKE3 of the little-endian input bytes. */
inline Bytes32 raw_keyed(const Key& key, std::span<const uint8_t> le_input)
{
    return blake3::blake3s_keyed_constexpr(key, le_input.data(), le_input.size());
}

/** T253, in place on a little-endian 32-byte digest: clear the top three bits of byte 31. */
inline void truncate_t253_le(Bytes32& le)
{
    le[31] &= 0x1f;
}

/**
 * H_D over n big-endian canonical 32-byte fields (barretenberg's field serialisation, wsdb's FieldElement),
 * returning the big-endian canonical output. The byte-level form behind the C ABI.
 */
inline Bytes32 hash_be(const Key& key, const uint8_t* elems_be, size_t n)
{
    if (n > MAX_INPUTS) {
        __builtin_trap();
    }
    std::array<uint8_t, blake3::BLAKE3_CHUNK_LEN> buf{};
    for (size_t i = 0; i < n; ++i) {
        for (size_t j = 0; j < 32; ++j) {
            buf[(i * 32) + j] = elems_be[(i * 32) + (31 - j)];
        }
    }
    Bytes32 le = raw_keyed(key, std::span<const uint8_t>(buf.data(), n * 32));
    truncate_t253_le(le);
    Bytes32 be;
    for (size_t j = 0; j < 32; ++j) {
        be[j] = le[31 - j];
    }
    return be;
}

/** LE32 of a field element's canonical integer (not its Montgomery limbs). */
inline void write_le32(const bb::fr& x, uint8_t* out)
{
    const uint256_t v(x); // from_montgomery_form
    for (size_t limb = 0; limb < 4; ++limb) {
        for (size_t b = 0; b < 8; ++b) {
            out[(limb * 8) + b] = static_cast<uint8_t>(v.data[limb] >> (8 * b));
        }
    }
}

inline bb::fr read_le_t253(const Bytes32& le_in)
{
    Bytes32 le = le_in;
    truncate_t253_le(le);
    uint256_t v;
    for (size_t limb = 0; limb < 4; ++limb) {
        uint64_t w = 0;
        for (size_t b = 0; b < 8; ++b) {
            w |= static_cast<uint64_t>(le[(limb * 8) + b]) << (8 * b);
        }
        v.data[limb] = w;
    }
    return bb::fr(v); // < 2^253 < r: no reduction happens
}

/** H_D(inputs) with an explicit key. */
inline bb::fr hash(const Key& key, std::span<const bb::fr> inputs)
{
    if (inputs.size() > MAX_INPUTS) {
        __builtin_trap();
    }
    std::array<uint8_t, blake3::BLAKE3_CHUNK_LEN> buf{};
    for (size_t i = 0; i < inputs.size(); ++i) {
        write_le32(inputs[i], buf.data() + (i * 32));
    }
    return read_le_t253(raw_keyed(key, std::span<const uint8_t>(buf.data(), inputs.size() * 32)));
}

// The tree domains (SPEC §3). Each names its domain string; its key is computed once.
#define BB_PQ1FR_DOMAIN(Type, NAME)                                                                                    \
    struct Type {                                                                                                      \
        static constexpr std::string_view name = NAME;                                                                 \
        static const Key& key()                                                                                        \
        {                                                                                                              \
            static const Key k = domain_key(name);                                                                     \
            return k;                                                                                                  \
        }                                                                                                              \
    };
BB_PQ1FR_DOMAIN(NoteHashNode, "NOTE_HASH_NODE")
BB_PQ1FR_DOMAIN(NullifierNode, "NULLIFIER_NODE")
BB_PQ1FR_DOMAIN(PublicDataNode, "PUBLIC_DATA_NODE")
BB_PQ1FR_DOMAIN(L1ToL2Node, "L1_TO_L2_NODE")
BB_PQ1FR_DOMAIN(NullifierLeaf, "NULLIFIER_LEAF")
BB_PQ1FR_DOMAIN(PublicDataLeaf, "PUBLIC_DATA_LEAF")
// Contract address derivation (SPEC §3-4), used by the AVM's address check under AZTEC_PQ1FR.
BB_PQ1FR_DOMAIN(SaltedInitializationHash, "SALTED_INITIALIZATION_HASH")
BB_PQ1FR_DOMAIN(PartialAddress, "PARTIAL_ADDRESS")
BB_PQ1FR_DOMAIN(PublicKeysHash, "PUBLIC_KEYS_HASH")
BB_PQ1FR_DOMAIN(ContractAddress, "CONTRACT_ADDRESS")
#undef BB_PQ1FR_DOMAIN

template <typename Domain> bb::fr hash(std::span<const bb::fr> inputs)
{
    return hash(Domain::key(), inputs);
}

/** The indexed trees' tail sentinel: next = r - 1, the largest Field (SPEC §1 rule 4). */
inline bb::fr indexed_tail_sentinel()
{
    return -bb::fr::one();
}

} // namespace bb::crypto::pq1fr
