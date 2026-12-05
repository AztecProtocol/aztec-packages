#include <cstdint>

#include "barretenberg/aztec/aztec_constants.hpp"
#include "barretenberg/aztec/contract_hashing.hpp"
#include "barretenberg/crypto/poseidon2/poseidon2.hpp"
#include "barretenberg/vm2/common/aztec_types.hpp"
#include "barretenberg/vm2/common/field.hpp"
#ifdef AZTEC_PQ1FR
#include "barretenberg/vm2/simulation/lib/protocol_hash.hpp"
#endif

namespace bb::avm2::simulation {

using Poseidon2 = crypto::Poseidon2<crypto::Poseidon2Bn254ScalarFieldParams>;

namespace {
FF sep_hash(const std::vector<FF>& sep_and_inputs)
{
#ifdef AZTEC_PQ1FR
    if (auto domain = pq1fr_domain_for_separator(sep_and_inputs.at(0))) {
        return pq1fr_hash_named(*domain, std::span<const FF>(sep_and_inputs).subspan(1));
    }
#endif
    return Poseidon2::hash(sep_and_inputs);
}
} // namespace

FF unconstrained_root_from_path(uint64_t domain_separator,
                                const FF& leaf_value,
                                const uint64_t leaf_index,
                                std::span<const FF> path)
{
    FF curr_value = leaf_value;
    uint64_t curr_index = leaf_index;
    for (const auto& i : path) {
        bool index_is_even = (curr_index % 2 == 0);

        curr_value = index_is_even ? sep_hash({ FF(domain_separator), curr_value, i })
                                   : sep_hash({ FF(domain_separator), i, curr_value });
        // Halve the index (to get the parent index) as we move up the tree
        curr_index >>= 1;
    }
    return curr_value;
}

FF unconstrained_compute_leaf_slot(const AztecAddress& contract_address, const FF& slot)
{
    return sep_hash({ DOM_SEP__PUBLIC_LEAF_SLOT, contract_address, slot });
}

FF unconstrained_silo_nullifier(const AztecAddress& contract_address, const FF& nullifier)
{
#ifdef AZTEC_PQ1FR
    return sep_hash({ DOM_SEP__SILOED_NULLIFIER, contract_address, nullifier });
#else
    return aztec::silo_nullifier(contract_address, nullifier);
#endif
}

FF unconstrained_silo_note_hash(const AztecAddress& contract_address, const FF& note_hash)
{
    return sep_hash({ DOM_SEP__SILOED_NOTE_HASH, contract_address, note_hash });
}

FF unconstrained_make_unique_note_hash(const FF& siloed_note_hash,
                                       const FF& first_nullifier,
                                       uint64_t note_hash_counter)
{
    FF nonce = sep_hash({ DOM_SEP__NOTE_HASH_NONCE, first_nullifier, note_hash_counter });
    return sep_hash({ DOM_SEP__UNIQUE_NOTE_HASH, nonce, siloed_note_hash });
}

} // namespace bb::avm2::simulation
