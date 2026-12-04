#include "barretenberg/crypto/pq1fr/pq1fr.hpp"
#include <cstddef>
#include <cstdint>
#include <cstring>

// Flat C ABI over pq1-fr, beside bb_poseidon2_hash (crypto/poseidon2/poseidon2_capi.cpp), for the standalone
// world-state DB service (native-packages/wsdb), which includes no barretenberg header. Fields cross as 32
// canonical big-endian bytes; the LE32 encoding of the spec is applied inside.
extern "C" {

// K_D = BLAKE3("aztec-pq/fr1/" || domain). `domain` is `len` bytes, no terminator needed.
void bb_pq1fr_domain_key(const char* domain, size_t len, uint8_t* key_out)
{
    auto key = bb::crypto::pq1fr::domain_key(std::string_view(domain, len));
    std::memcpy(key_out, key.data(), key.size());
}

// H_D over `n` (at most 32) fields with the 32-byte key K_D. `elems` is n*32 canonical bytes; `out` receives 32.
void bb_pq1fr_hash(const uint8_t* key, const uint8_t* elems, size_t n, uint8_t* out)
{
    bb::crypto::pq1fr::Key k;
    std::memcpy(k.data(), key, k.size());
    auto be = bb::crypto::pq1fr::hash_be(k, elems, n);
    std::memcpy(out, be.data(), be.size());
}

} // extern "C"
