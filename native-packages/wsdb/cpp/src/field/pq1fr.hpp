#pragma once

#include "field/field_element.hpp"
#include <array>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <stdexcept>
#include <string_view>
#include <vector>

// Flat C ABI into barretenberg's pq1-fr (crypto/pq1fr/pq1fr_capi.cpp, in the wsdb-ref library), beside
// bb_poseidon2_hash: fields cross as 32 canonical big-endian bytes; the spec's LE32 encoding is applied inside.
extern "C" {
void bb_pq1fr_domain_key(const char* domain, size_t len, uint8_t* key_out);
void bb_pq1fr_hash(const uint8_t* key, const uint8_t* elems, size_t n, uint8_t* out);
}

namespace azteclabs::wsdb::pq1fr {

using Key = std::array<uint8_t, 32>;

inline Key domain_key(std::string_view domain)
{
    Key key;
    bb_pq1fr_domain_key(domain.data(), domain.size(), key.data());
    return key;
}

/** H_D(inputs) = T253(BLAKE3.keyed_hash(K_D, LE32(x_1) || ...)); at most 32 inputs. */
inline FieldElement hash(const Key& key, const std::vector<FieldElement>& inputs)
{
    if (inputs.size() > 32) {
        throw std::runtime_error("pq1fr: more than one BLAKE3 chunk of inputs");
    }
    std::array<uint8_t, 32 * 32> buf{};
    for (size_t i = 0; i < inputs.size(); ++i) {
        std::memcpy(buf.data() + (i * 32), inputs[i].data(), 32);
    }
    FieldElement out;
    bb_pq1fr_hash(key.data(), buf.data(), inputs.size(), out.data());
    return out;
}

#define WSDB_PQ1FR_DOMAIN(Type, NAME)                                                                                  \
    struct Type {                                                                                                      \
        static constexpr std::string_view name = NAME;                                                                 \
        static const Key& key()                                                                                        \
        {                                                                                                              \
            static const Key k = domain_key(name);                                                                     \
            return k;                                                                                                  \
        }                                                                                                              \
    };
WSDB_PQ1FR_DOMAIN(NoteHashNode, "NOTE_HASH_NODE")
WSDB_PQ1FR_DOMAIN(NullifierNode, "NULLIFIER_NODE")
WSDB_PQ1FR_DOMAIN(PublicDataNode, "PUBLIC_DATA_NODE")
WSDB_PQ1FR_DOMAIN(L1ToL2Node, "L1_TO_L2_NODE")
WSDB_PQ1FR_DOMAIN(NullifierLeaf, "NULLIFIER_LEAF")
WSDB_PQ1FR_DOMAIN(PublicDataLeaf, "PUBLIC_DATA_LEAF")
#undef WSDB_PQ1FR_DOMAIN

/** The indexed trees' genesis tail: next = r - 1 (BN254 scalar field modulus minus one). */
inline FieldElement indexed_tail_sentinel()
{
    return FieldElement(std::string("0x30644e72e131a029b85045b68181585d2833e84879b9709143e1f593f0000000"));
}

} // namespace azteclabs::wsdb::pq1fr
