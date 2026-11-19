//! UltraFlavor's entity layout and the sizes of a Keccak rollup proof.
//!
//! The layout is bb's `flavor/generated/ultra_flavor_generated.hpp` `EntityId`, the order of the VK's
//! commitments and of the claimed sumcheck evaluations (and of the Solidity verifier's `WIRE`).

/// UltraFlavor's entities: precomputed, witness, then the shifts of [`SHIFTED`].
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Ent {
    sigma_1,
    sigma_2,
    sigma_3,
    sigma_4,
    id_1,
    id_2,
    id_3,
    id_4,
    lagrange_first,
    lagrange_last,
    q_lookup,
    table_1,
    table_2,
    table_3,
    table_4,
    q_m,
    q_r,
    q_o,
    q_c,
    q_l,
    q_4,
    q_arith,
    q_delta_range,
    q_elliptic,
    q_memory,
    q_nnf,
    q_poseidon2_external,
    q_poseidon2_internal,
    w_l,
    w_r,
    w_o,
    w_4,
    z_perm,
    lookup_inverses,
    lookup_read_counts,
    lookup_read_tags,
    w_l_shift,
    w_r_shift,
    w_o_shift,
    w_4_shift,
    z_perm_shift,
}

pub const NUM_PRECOMPUTED: usize = 28;
pub const NUM_WITNESS: usize = 8;
pub const NUM_UNSHIFTED: usize = NUM_PRECOMPUTED + NUM_WITNESS;
pub const NUM_ALL: usize = Ent::z_perm_shift as usize + 1;
/// The to-be-shifted entities, whose shifts end the layout in this order.
pub const SHIFTED: [Ent; 5] = [Ent::w_l, Ent::w_r, Ent::w_o, Ent::w_4, Ent::z_perm];

/// The subrelations of Ultra's relations, batched with powers of one challenge.
pub const NUM_SUBRELATIONS: usize = 31;
/// The number of evaluations of each sumcheck round univariate.
pub const BATCHED_RELATION_PARTIAL_LENGTH: usize = 8;

/// bb `RollupIO::PUBLIC_INPUTS_SIZE`: the pairing points (8 fields) and the IPA claim (6), at the end
/// of the public inputs.
pub const ROLLUP_IO_SIZE: usize = 14;
/// bb `IPA_PROOF_LENGTH`: the IPA proof appended to the proof.
pub const IPA_PROOF_LENGTH: usize = 64;

/// The number of 32-byte words of the Honk proof proper for a circuit of `2^log_n` rows (bb
/// `ProofLength::Honk<UltraKeccakFlavor>::LENGTH_WITHOUT_PUB_INPUTS`): the witness commitments, the
/// sumcheck univariates and evaluations, the Gemini folds and evaluations, Shplonk's Q and KZG's W.
pub const fn honk_proof_length(log_n: usize) -> usize {
    NUM_WITNESS * 2
        + log_n * BATCHED_RELATION_PARTIAL_LENGTH
        + NUM_ALL
        + (log_n - 1) * 2
        + log_n
        + 2 * 2
}

/// The number of words of a proof as bb writes it: RollupIO's public inputs, the Honk proof and the
/// IPA proof.
pub const fn rollup_proof_length(log_n: usize) -> usize {
    ROLLUP_IO_SIZE + honk_proof_length(log_n) + IPA_PROOF_LENGTH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_counts() {
        assert_eq!(Ent::w_l as usize, NUM_PRECOMPUTED);
        assert_eq!(Ent::w_l_shift as usize, NUM_UNSHIFTED);
        assert_eq!(NUM_ALL, NUM_UNSHIFTED + SHIFTED.len());
        // The committed vectors: log_n = 21, 368 words.
        assert_eq!(rollup_proof_length(21), 368);
    }
}
