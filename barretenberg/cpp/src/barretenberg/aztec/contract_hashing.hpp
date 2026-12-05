#pragma once

#include "barretenberg/aztec/aztec_constants.hpp"
#include "barretenberg/common/serialize.hpp"
#include "barretenberg/crypto/poseidon2/poseidon2.hpp"
#ifdef AZTEC_PQ1FR
#include "barretenberg/crypto/pq1fr/pq1fr.hpp"
#endif
#include "barretenberg/crypto/sha256/sha256.hpp"
#include "barretenberg/ecc/curves/bn254/fr.hpp"

#include <cstdint>
#include <span>
#include <vector>

namespace bb::aztec {

/**
 * @brief Encodes @p bytecode as field elements of 31 big-endian bytes each, the last one zero-padded on the right
 *        (TS `bufferAsFields`).
 */
inline std::vector<fr> encode_bytecode(std::span<const uint8_t> bytecode)
{
    std::vector<fr> fields;
    fields.reserve((bytecode.size() + 30) / 31);
    for (size_t i = 0; i < bytecode.size(); i += 31) {
        // Read 32 bytes as a big-endian uint256_t and drop the last one, which belongs to the next field.
        std::array<uint8_t, 32> chunk{};
        std::copy_n(bytecode.begin() + static_cast<std::ptrdiff_t>(i),
                    std::min<size_t>(32, bytecode.size() - i),
                    chunk.begin());
        fields.emplace_back(from_buffer<uint256_t>(chunk, 0) >> 8);
    }
    return fields;
}

/**
 * @brief The canonical packing of @p bytecode: its length in bytes, then its 31-byte fields (encode_bytecode). It has
 *        exactly 1 + ceil(length / 31) fields; for empty bytecode, the single field 0.
 */
inline std::vector<fr> pack_public_bytecode(std::span<const uint8_t> bytecode)
{
    std::vector<fr> packed = { fr(bytecode.size()) };
    auto fields = encode_bytecode(bytecode);
    packed.insert(packed.end(), fields.begin(), fields.end());
    return packed;
}

/**
 * @brief The first 31 bytes of the SHA-256 of @p bytes, as a big-endian field (L1's `sha256ToField`).
 */
inline fr sha256_to_field(std::span<const uint8_t> bytes)
{
    const auto hash = crypto::sha256(bytes);
    return fr(from_buffer<uint256_t>(hash, 0) >> 8);
}

/**
 * @brief A contract class's public bytecode commitment: sha256_to_field over the canonical packing of @p bytecode
 *        (pack_public_bytecode), each field as 32 big-endian bytes.
 */
inline fr compute_public_bytecode_commitment(std::span<const uint8_t> bytecode)
{
    std::vector<uint8_t> preimage;
    for (const fr& field : pack_public_bytecode(bytecode)) {
        const auto bytes = to_buffer(field);
        preimage.insert(preimage.end(), bytes.begin(), bytes.end());
    }
    return sha256_to_field(preimage);
}

inline fr compute_contract_class_id(const fr& artifact_hash,
                                    const fr& private_functions_root,
                                    const fr& public_bytecode_commitment)
{
#ifdef AZTEC_PQ1FR
    static const auto key = crypto::pq1fr::domain_key("CONTRACT_CLASS_ID");
    const std::array<fr, 3> inputs = { artifact_hash, private_functions_root, public_bytecode_commitment };
    return crypto::pq1fr::hash(key, inputs);
#else
    return crypto::Poseidon2<crypto::Poseidon2Bn254ScalarFieldParams>::hash(
        { DOM_SEP__CONTRACT_CLASS_ID, artifact_hash, private_functions_root, public_bytecode_commitment });
#endif
}

inline fr silo_nullifier(const fr& contract_address, const fr& nullifier)
{
#ifdef AZTEC_PQ1FR
    static const auto key = crypto::pq1fr::domain_key("SILOED_NULLIFIER");
    const std::array<fr, 2> inputs = { contract_address, nullifier };
    return crypto::pq1fr::hash(key, inputs);
#else
    return crypto::Poseidon2<crypto::Poseidon2Bn254ScalarFieldParams>::hash(
        { DOM_SEP__SILOED_NULLIFIER, contract_address, nullifier });
#endif
}

} // namespace bb::aztec
