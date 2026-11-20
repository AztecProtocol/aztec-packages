// GENERATED FILE - DO NOT EDIT.
// Regenerate with noir-projects/fnd/scripts/regenerate_genesis_constants.sh.
#pragma once

#include "barretenberg/ecc/curves/bn254/fr.hpp"

#include <vector>

namespace bb::world_state {

/**
 * @brief The protocol contracts' registration nullifiers, seeded into the nullifier tree of a production genesis.
 *
 * Derived from the protocol contract artifacts: per protocol contract, the class registration nullifier siloed by
 * ContractClassRegistry and the instance publication nullifier siloed by ContractInstanceRegistry. Sorted ascending
 * because the indexed nullifier tree requires unique, strictly increasing prefilled leaves. These determine the
 * three roots below, and GENESIS_NULLIFIER_TREE_ROOT, GENESIS_BLOCK_HEADER_HASH and GENESIS_ARCHIVE_ROOT in
 * constants.nr, so all of them are rewritten together and never on their own.
 */
inline std::vector<bb::fr> genesis_protocol_nullifiers()
{
    return {
        bb::fr("0x0d99507b7ecac720c73bf197a0e7366a5ed80c1c1b0afe8ff8c6ecc7b5a7aefe"),
        bb::fr("0x0dd0556bec1896dc62c5db9453bd3d535c4519e33e54511bb3a95f8d66e0eb1a"),
        bb::fr("0x0eb50b367fb754d3a7d1238bfc105cc9b391a02e187be69038876ae9a502e877"),
        bb::fr("0x12bb6e517ffcc25f3b57810be6c8c869882d1a7e65d65caae62b80df669e4173"),
        bb::fr("0x1cea539e01abaa5db980e7ff52ef0d2a7772310306ac625783ae435756ee326d"),
        bb::fr("0x2cb22965d0cc53e09a76ea18ac76553a1ab0cbfbc57679b1a8cee72b1407d0da"),
    };
}

/**
 * @brief The genesis roots the seed vector above produces.
 *
 * Measured from the protocol contract artifacts together with the seeds, so that this package can check its tree
 * implementation against them without reaching for the protocol constants: the GENESIS_* macros in
 * common/aztec_constants.hpp come from the release named in foundation.pin, which lags this tree whenever the genesis
 * moves. constants.nr remains the protocol's source of truth, and is held to this same measurement by the script that
 * writes this file.
 */
inline bb::fr genesis_nullifier_tree_root()
{
    return bb::fr("0x106b2761ad59971beb4b06220d2f8d6e8550141598246c5d6d10fcb5163fa71a");
}

inline bb::fr genesis_block_header_hash()
{
    return bb::fr("0x2ccbe7e76891b407f1c3dfac79ad840ee64a82c8bb40ec6a5654f7a1a92f76dc");
}

inline bb::fr genesis_archive_root()
{
    return bb::fr("0x0cc711033ffda2018007e81e75303578c2789d13c0e91f8dfd44cf3709d11e94");
}

} // namespace bb::world_state
