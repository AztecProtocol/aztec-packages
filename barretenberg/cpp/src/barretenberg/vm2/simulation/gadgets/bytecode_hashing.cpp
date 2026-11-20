#include "barretenberg/vm2/simulation/gadgets/bytecode_hashing.hpp"

#include <utility>

#include "barretenberg/common/bb_bench.hpp"
#include "barretenberg/vm2/common/field.hpp"
#include "barretenberg/vm2/simulation/lib/contract_crypto.hpp"

namespace bb::avm2::simulation {

/**
 * @brief Hashes @p bytecode for the bytecode hashing trace (bc_hashing.pil) and emits a BytecodeHashingEvent under
 *        @p bytecode_id.
 *
 * Encodes the bytecode as field elements, prepends a domain-separated length field, and hashes via Poseidon2. The
 * hash is not compared with @p bytecode_id, the class's bytecode commitment: a class's commitment
 * (aztec::compute_public_bytecode_commitment) is a SHA-256 digest, which this gadget does not compute. The circuit
 * constrains the hash to equal the bytecode id, so it proves only bytecode ids made by compute_avm_bytecode_commitment.
 *
 * @param bytecode_id Unique identifier for this bytecode in the trace (the class's bytecode commitment).
 * @param bytecode Raw bytecode bytes to hash.
 */
void BytecodeHasher::hash_public_bytecode(const BytecodeId& bytecode_id, const std::vector<uint8_t>& bytecode)
{
    BB_BENCH_NAME("BytecodeHasher::hash_public_bytecode");
    auto bytecode_length_in_bytes = bytecode.size();

    std::vector<FF> inputs = { compute_public_bytecode_first_field(bytecode_length_in_bytes) };
    auto bytecode_as_fields = encode_bytecode(bytecode);
    inputs.insert(inputs.end(), bytecode_as_fields.begin(), bytecode_as_fields.end());

    // Emits the Poseidon2 events that the hashing trace looks up.
    hasher.hash(inputs);

    events.emit({ .bytecode_id = bytecode_id,
                  .bytecode_length_in_bytes = static_cast<uint32_t>(bytecode_length_in_bytes),
                  .bytecode_fields = std::move(bytecode_as_fields) });
}

} // namespace bb::avm2::simulation
