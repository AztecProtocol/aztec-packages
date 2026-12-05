// The canonical genesis this build serves: pq1-fr's under AZTEC_PQ1FR, the protocol's (Poseidon2) otherwise. Both
// headers declare the same functions (genesis_protocol_nullifiers, genesis_nullifier_tree_root,
// genesis_block_header_hash, genesis_archive_root) in the same namespace; include this one, never either directly.
#pragma once

#ifdef AZTEC_PQ1FR
#include "barretenberg/world_state_reference/genesis_protocol_nullifiers_pq1fr.hpp"
#else
#include "barretenberg/world_state_reference/genesis_protocol_nullifiers.hpp"
#endif
