#include "barretenberg/aztec/contract_hashing.hpp"

#include <gtest/gtest.h>

#include <cstdint>
#include <vector>

namespace bb::aztec {
namespace {

// bytecode[i] = (7 * i + 3) % 256: 300 bytes, not a multiple of 31.
std::vector<uint8_t> test_vector_bytecode()
{
    std::vector<uint8_t> bytecode(300);
    for (size_t i = 0; i < bytecode.size(); i++) {
        bytecode[i] = static_cast<uint8_t>((7 * i + 3) % 256);
    }
    return bytecode;
}

TEST(ContractHashingTest, PackPublicBytecode)
{
    const std::vector<fr> expected = {
        fr("0x000000000000000000000000000000000000000000000000000000000000012c"),
        fr("0x00030a11181f262d343b424950575e656c737a81888f969da4abb2b9c0c7ced5"),
        fr("0x00dce3eaf1f8ff060d141b222930373e454c535a61686f767d848b9299a0a7ae"),
        fr("0x00b5bcc3cad1d8dfe6edf4fb020910171e252c333a41484f565d646b72798087"),
        fr("0x008e959ca3aab1b8bfc6cdd4dbe2e9f0f7fe050c131a21282f363d444b525960"),
        fr("0x00676e757c838a91989fa6adb4bbc2c9d0d7dee5ecf3fa01080f161d242b3239"),
        fr("0x0040474e555c636a71787f868d949ba2a9b0b7bec5ccd3dae1e8eff6fd040b12"),
        fr("0x001920272e353c434a51585f666d747b828990979ea5acb3bac1c8cfd6dde4eb"),
        fr("0x00f2f900070e151c232a31383f464d545b626970777e858c939aa1a8afb6bdc4"),
        fr("0x00cbd2d9e0e7eef5fc030a11181f262d343b424950575e656c737a81888f969d"),
        fr("0x00a4abb2b9c0c7ced5dce3eaf1f8ff060d141b22293000000000000000000000"),
    };
    EXPECT_EQ(pack_public_bytecode(test_vector_bytecode()), expected);
}

TEST(ContractHashingTest, PublicBytecodeCommitmentAndClassId)
{
    const fr commitment = compute_public_bytecode_commitment(test_vector_bytecode());
    EXPECT_EQ(commitment, fr("0x00b81dfb8c7874d6ae26a777cc9f5834820d7614750982a7e2237d847cae25f4"));
    EXPECT_EQ(
        compute_contract_class_id(/*artifact_hash=*/fr(0xa11ce), /*private_functions_root=*/fr(0xb0b), commitment),
        fr("0x068a9ef81fff9fea058de0cd1dea0fef6c41d0452e78ed8ed301892db6921343"));
}

TEST(ContractHashingTest, EmptyBytecode)
{
    const std::vector<uint8_t> empty;
    EXPECT_EQ(pack_public_bytecode(empty), std::vector<fr>{ fr(0) });
    // The first 31 bytes of SHA-256 over the single zero field's 32 bytes.
    EXPECT_EQ(compute_public_bytecode_commitment(empty),
              fr("0x0066687aadf862bd776c8fc18b8e9f8e20089714856ee233b3902a591d0d5f29"));
}

} // namespace
} // namespace bb::aztec
