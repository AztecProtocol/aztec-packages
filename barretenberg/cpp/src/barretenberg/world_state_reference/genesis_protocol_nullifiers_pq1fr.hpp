// pq1-fr canonical genesis (PLAN H5). Written from leanVM-bake aztec_state/pq1fr/genesis.py; not touched by
// noir-projects/fnd/scripts/regenerate_genesis_constants.sh, which writes the Poseidon2
// genesis_protocol_nullifiers.hpp. canonical_genesis.hpp selects this file when AZTEC_PQ1FR is defined.
#pragma once

#include "barretenberg/ecc/curves/bn254/fr.hpp"

#include <vector>

namespace bb::world_state {

/**
 * @brief The protocol contracts' registration nullifiers under pq1-fr, ascending.
 *
 * Derived as Turbo's generate_data.ts derives them, with every hash pq1-fr: per protocol contract, its class id siloed
 * by ContractClassRegistry (H_SILOED_NULLIFIER(1, class_id)) and its magic address siloed by ContractInstanceRegistry
 * (H_SILOED_NULLIFIER(2, magic_address)). The class ids are H_CONTRACT_CLASS_ID over Turbo's artifact hash and bytecode
 * commitment (protocol-contracts-artifacts 7.0.0-nightly.20261110) and a pq1-fr private functions root. PROVISIONAL:
 * that root takes each private function's Aztec vk hash as its program id until the protocol contracts are compiled to
 * VM programs, so the three class nullifiers will move again.
 */
inline std::vector<bb::fr> genesis_protocol_nullifiers()
{
    return {
        bb::fr("0x0113346feff32862c71f186856842c68a0b6900133577253007c80de8b149396"),
        bb::fr("0x0d401e49df8142360d75ff3e476b59258130bb5df767295d431551b729114f2f"),
        bb::fr("0x0ebc8d4e4f64cb13c3c499e649ac2b91767a06f1c0e074365e1eab413ce77bf5"),
        bb::fr("0x0f0db0d45cb1b4e0a92a53b58b3332957694dfbc8165627b80a7509584086f1f"),
        bb::fr("0x100bc87a86c15958c25491609a5402b198beba25fa7c63bfca29b7f1f00c4f2c"),
        bb::fr("0x1e7bf2e875b80e9cbe94c2ffb57dd5a150d207925909ab7302ae405353c96eec"),
    };
}

/**
 * @brief The genesis roots the seeds above give under pq1-fr: the nullifier root is genesis.py's (122 padding keys, the
 * six seeds, tail next r - 1); the block header hash and archive root are Poseidon2 over the pq1-fr roots, measured by
 * aztec-rs (aztec-epoch tests/genesis.rs), wsdb-ref and aztec-wsdb alike.
 */
inline bb::fr genesis_nullifier_tree_root()
{
    return bb::fr("0x0351f36bdfd7d9a1f18f8ec786ce477b50af6d38d5bfe7afb8110b7ddbffbb27");
}

inline bb::fr genesis_block_header_hash()
{
    return bb::fr("0x07e15d1e3054328caadf04729f8804ecfba6dfca113acdbfdd0a85c35e4cc477");
}

inline bb::fr genesis_archive_root()
{
    return bb::fr("0x049a3161e244565178aff2ca7946621d2b5152bfabe0c6e32629fb0683edb47a");
}

} // namespace bb::world_state
