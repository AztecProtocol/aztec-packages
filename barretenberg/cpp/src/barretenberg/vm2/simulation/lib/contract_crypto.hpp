#pragma once

#include <cstdint>
#include <span>

#include "barretenberg/vm2/common/aztec_types.hpp"
#include "barretenberg/vm2/common/field.hpp"

namespace bb::avm2::simulation {

std::vector<FF> encode_bytecode(std::span<const uint8_t> bytecode);

/**
 * @brief The field prepended to the bytecode fields in the AVM's bytecode hashing (bc_hashing.pil): the domain
 *        separator plus the bytecode length in bytes shifted by 32, which keeps it small.
 */
FF compute_public_bytecode_first_field(size_t bytecode_size);

/**
 * @brief The bytecode commitment that the AVM circuit's bytecode hashing (bc_hashing.pil) constrains a bytecode id to:
 *        Poseidon2 over compute_public_bytecode_first_field and the bytecode's 31-byte fields.
 *
 * It is not a contract class's protocol commitment (aztec::compute_public_bytecode_commitment): the circuit proves the
 * retrieval of a class's bytecode only when the class's commitment is this one.
 */
FF compute_avm_bytecode_commitment(std::span<const uint8_t> bytecode);
FF compute_contract_class_id(const FF& artifact_hash, const FF& private_fn_root, const FF& public_bytecode_commitment);
FF hash_public_keys(const PublicKeys& public_keys);
FF compute_contract_address(const ContractInstance& contract_instance);
#ifdef AZTEC_PQ1FR
// pq1-fr address preimage steps (SPEC §3-4): H_SALTED_INITIALIZATION_HASH(salt, init_hash, deployer, immutables_hash)
// and H_PARTIAL_ADDRESS(original_class_id, salted_initialization_hash).
FF compute_salted_initialization_hash(const ContractInstance& contract_instance);
FF compute_partial_address(const ContractInstance& contract_instance, const FF& salted_initialization_hash);
#endif
FF compute_calldata_hash(std::span<const FF> calldata);

} // namespace bb::avm2::simulation
