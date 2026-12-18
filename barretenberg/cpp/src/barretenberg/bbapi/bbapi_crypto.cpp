// === AUDIT STATUS ===
// internal:    { status: not started, auditors: [], commit: dd03c4a23ab067274b4964cacb36d1545f73fb14}
// external_1:  { status: not started, auditors: [], commit: }
// external_2:  { status: not started, auditors: [], commit: }
// =====================

/**
 * @file bbapi_crypto.cpp
 * @brief Implementation of cryptographic command execution for the Barretenberg RPC API
 */
#include "barretenberg/bbapi/bbapi_crypto.hpp"
#include "barretenberg/common/assert.hpp"
#include "barretenberg/common/serialize.hpp"
#include "barretenberg/common/throw_or_abort.hpp"
#include "barretenberg/crypto/aes128/aes128.hpp"
#include "barretenberg/crypto/blake2s/blake2s.hpp"
#include "barretenberg/crypto/pedersen_commitment/pedersen.hpp"
#include "barretenberg/crypto/pedersen_hash/pedersen.hpp"
#include "barretenberg/crypto/poseidon2/poseidon2.hpp"
#include "barretenberg/crypto/poseidon2/poseidon2_permutation.hpp"
#include <tuple>

namespace bb::bbapi {

Poseidon2Hash::Response Poseidon2Hash::execute(BB_UNUSED BBApiRequest& request) &&
{
    return { crypto::Poseidon2<crypto::Poseidon2Bn254ScalarFieldParams>::hash(inputs) };
}

Poseidon2Permutation::Response Poseidon2Permutation::execute(BB_UNUSED BBApiRequest& request) &&
{
    using Permutation = crypto::Poseidon2Permutation<crypto::Poseidon2Bn254ScalarFieldParams>;

    // inputs is already std::array<fr, 4>, direct use
    return { Permutation::permutation(inputs) };
}

Poseidon2AbsorbChain::Response Poseidon2AbsorbChain::execute(BB_UNUSED BBApiRequest& request) &&
{
    constexpr size_t FIELD_BYTES = sizeof(fr::data);
    constexpr size_t BLOCK_BYTES = std::tuple_size_v<Sponge::Block> * FIELD_BYTES;
    static_assert(sizeof(Sponge::Block) == BLOCK_BYTES,
                  "Blocks must have no padding: many_from_buffer strides by sizeof(Block), while serialization writes "
                  "every field limb");

    BB_ASSERT(inputs.size() % BLOCK_BYTES == 0,
              "Poseidon2AbsorbChain: input size must be a multiple of " << BLOCK_BYTES << " bytes");

    return { Sponge::absorb_blocks(state, many_from_buffer<Sponge::Block>(inputs)) };
}

PedersenCommit::Response PedersenCommit::execute(BB_UNUSED BBApiRequest& request) &&
{
    crypto::GeneratorContext<curve::Grumpkin> ctx;
    ctx.offset = static_cast<size_t>(hash_index);
    return { crypto::pedersen_commitment::commit_native(inputs, ctx) };
}

PedersenHash::Response PedersenHash::execute(BB_UNUSED BBApiRequest& request) &&
{
    crypto::GeneratorContext<curve::Grumpkin> ctx;
    ctx.offset = static_cast<size_t>(hash_index);
    return { crypto::pedersen_hash::hash(inputs, ctx) };
}

PedersenHashBuffer::Response PedersenHashBuffer::execute(BB_UNUSED BBApiRequest& request) &&
{
    crypto::GeneratorContext<curve::Grumpkin> ctx;
    ctx.offset = static_cast<size_t>(hash_index);
    return { crypto::pedersen_hash::hash_buffer(input, ctx) };
}

Blake2s::Response Blake2s::execute(BB_UNUSED BBApiRequest& request) &&
{
    return { crypto::blake2s(data) };
}

Blake2sToField::Response Blake2sToField::execute(BB_UNUSED BBApiRequest& request) &&
{
    auto hash_result = crypto::blake2s(data);
    return { fr::from_bytes_reduced(hash_result) };
}

AesEncrypt::Response AesEncrypt::execute(BB_UNUSED BBApiRequest& request) &&
{
    BB_ASSERT(length == plaintext.size(), "AesEncrypt: length must equal plaintext.size()");
    BB_ASSERT(length % 16 == 0, "AesEncrypt: length must be a multiple of 16");

    // Copy plaintext as AES encrypts in-place
    std::vector<uint8_t> result = plaintext;
    result.resize(length);

    crypto::aes128_encrypt_buffer_cbc(result.data(), iv.data(), key.data(), length);

    return { std::move(result) };
}

AesDecrypt::Response AesDecrypt::execute(BB_UNUSED BBApiRequest& request) &&
{
    BB_ASSERT(length == ciphertext.size(), "AesDecrypt: length must equal ciphertext.size()");
    BB_ASSERT(length % 16 == 0, "AesDecrypt: length must be a multiple of 16");

    // Copy ciphertext as AES decrypts in-place
    std::vector<uint8_t> result = ciphertext;
    result.resize(length);

    crypto::aes128_decrypt_buffer_cbc(result.data(), iv.data(), key.data(), length);

    return { std::move(result) };
}

Aes256Encrypt::Response Aes256Encrypt::execute(BB_UNUSED BBApiRequest& request) &&
{
    BB_ASSERT(length == plaintext.size(), "Aes256Encrypt: length must equal plaintext.size()");
    BB_ASSERT(length % 16 == 0, "Aes256Encrypt: length must be a multiple of 16");

    // Copy plaintext as AES encrypts in-place
    std::vector<uint8_t> result = plaintext;

    crypto::aes256_encrypt_buffer_cbc(result.data(), iv.data(), key.data(), length);

    return { std::move(result) };
}

Aes256Decrypt::Response Aes256Decrypt::execute(BB_UNUSED BBApiRequest& request) &&
{
    BB_ASSERT(length == ciphertext.size(), "Aes256Decrypt: length must equal ciphertext.size()");
    BB_ASSERT(length % 16 == 0, "Aes256Decrypt: length must be a multiple of 16");

    // Copy ciphertext as AES decrypts in-place
    std::vector<uint8_t> result = ciphertext;

    crypto::aes256_decrypt_buffer_cbc(result.data(), iv.data(), key.data(), length);

    return { std::move(result) };
}

} // namespace bb::bbapi
