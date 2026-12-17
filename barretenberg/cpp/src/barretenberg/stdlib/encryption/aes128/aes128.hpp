// === AUDIT STATUS ===
// internal:    { status: Complete, auditors: [Khashayar], commit: 21476601b111f046f023474465598843e4cfd8ac}
// external_1:  { status: not started, auditors: [], commit: }
// external_2:  { status: not started, auditors: [], commit: }
// =====================

#pragma once

#include <array>
#include <span>
#include <vector>

#include "../../primitives/field/field.hpp"
#include "../../primitives/witness/witness.hpp"
#include "barretenberg/stdlib/primitives/circuit_builders/circuit_builders_fwd.hpp"

namespace bb::stdlib::aes128 {

// Constants
constexpr uint32_t AES128_BASE = 9;
constexpr size_t BLOCK_SIZE = 16; // AES block size in bytes
constexpr size_t COLUMN_SIZE = 4; // Bytes per column in AES state (4x4 byte matrix)

/**
 * @brief Parameters of an AES variant, by key length in bits (FIPS 197, Section 5).
 * @details Keys are passed to the gadget as 128-bit blocks, one field element each, so only key lengths that are a
 * multiple of 128 bits are supported (AES-128 and AES-256; not AES-192).
 */
template <size_t KEY_BITS> struct AesParams {
    static_assert(KEY_BITS == 128 || KEY_BITS == 256, "only AES-128 and AES-256 are supported");
    static constexpr size_t KEY_WORDS = KEY_BITS / 32;   // Nk
    static constexpr size_t KEY_BLOCKS = KEY_BITS / 128; // 128-bit field elements holding the key
    static constexpr size_t NUM_ROUNDS = KEY_WORDS + 6;  // Nr: 10 for AES-128, 14 for AES-256
    static constexpr size_t EXTENDED_KEY_LENGTH = BLOCK_SIZE * (NUM_ROUNDS + 1); // Nr + 1 round keys, in bytes
};

template <typename Builder, size_t KEY_BITS>
using aes_key = std::array<stdlib::field_t<Builder>, AesParams<KEY_BITS>::KEY_BLOCKS>;

/**
 * @brief AES CBC encryption for a 128- or 256-bit key, without padding.
 *
 * @tparam KEY_BITS 128 or 256
 * @param input Plaintext blocks, each a field element holding 16 bytes, big-endian
 * @param iv Initialization vector, 16 bytes big-endian
 * @param key The key as KEY_BITS / 128 field elements of 16 bytes each, big-endian; key[0] holds the first 16 key
 * bytes
 * @return The ciphertext blocks, in the same encoding as the input
 */
template <size_t KEY_BITS, typename Builder>
std::vector<stdlib::field_t<Builder>> encrypt_buffer_cbc(const std::vector<stdlib::field_t<Builder>>& input,
                                                         const stdlib::field_t<Builder>& iv,
                                                         const aes_key<Builder, KEY_BITS>& key);

/**
 * @brief Main public interface: AES-128 CBC encryption
 */
template <typename Builder>
std::vector<stdlib::field_t<Builder>> encrypt_buffer_cbc(const std::vector<stdlib::field_t<Builder>>& input,
                                                         const stdlib::field_t<Builder>& iv,
                                                         const stdlib::field_t<Builder>& key);

/**
 * @brief Converts a 128-bit block into 16 sparse-form bytes via AES_INPUT plookup table
 */
template <typename Builder>
std::array<stdlib::field_t<Builder>, BLOCK_SIZE> convert_into_sparse_bytes(Builder* ctx,
                                                                           const stdlib::field_t<Builder>& block_data);

/**
 * @brief Converts 16 sparse-form bytes back to a 128-bit field element
 */
template <typename Builder>
stdlib::field_t<Builder> convert_from_sparse_bytes(Builder* ctx,
                                                   std::span<stdlib::field_t<Builder>, BLOCK_SIZE> sparse_bytes);

} // namespace bb::stdlib::aes128
