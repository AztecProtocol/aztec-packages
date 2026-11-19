//! The Goblin merge verifier (bb `goblin/merge_verifier.cpp`): the hiding kernel's subtable `R` is
//! appended at the fixed offset `k` to the aggregate table `L`, giving the merged table `M`. Checks
//! `M_j = L_j + X^k R_j` and `deg(L_j) < k` for the four columns, batched with a hand-rolled Shplonk
//! at `κ` / `κ⁻¹`, and reduces the opening to pairing points with KZG.
//!
//! From bb-ref `src/goblin/merge.rs`, verifier side only.
#![allow(clippy::clone_on_copy, clippy::op_ref)]

use alloc::vec;
use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fr, G1};

use crate::VerifyError;
use crate::field::FieldLike;
use crate::group::{Bn254, PairingPoints};
use crate::pcs::{BatchOpeningClaim, kzg_reduce_verify_batch_opening_claim};
use crate::transcript::Transcript;

const NUM_WIRES: usize = 4;
const DEGREE_LABELS: [&str; NUM_WIRES] = [
    "LEFT_TABLE_DEGREE_CHECK_0",
    "LEFT_TABLE_DEGREE_CHECK_1",
    "LEFT_TABLE_DEGREE_CHECK_2",
    "LEFT_TABLE_DEGREE_CHECK_3",
];
const SHPLONK_LABELS: [&str; 3 * NUM_WIRES + 1] =
    ["SHPLONK_MERGE_BATCHING_CHALLENGE"; 3 * NUM_WIRES + 1];
/// Field elements in a merge proof.
pub const MERGE_PROOF_SIZE: usize = 41;

/// bb `ZK_ULTRA_OPS`: rows of the ZK prefix (1 no-op, 3 random ops, 1 hiding op, two rows each)
/// that masks the merged Chonk table.
const ZK_ULTRA_OPS: usize = 10;
/// bb `OP_QUEUE_SIZE`: the fixed number of ops of the merged table.
const OP_QUEUE_SIZE: usize = 1 << 12;
/// bb `HIDING_KERNEL_ULTRA_OPS`: the ops the hiding kernel appends.
const HIDING_KERNEL_ULTRA_OPS: usize = 363;
/// The leading zero rows of the appended subtable, and the rows each op takes.
const APPEND_TRACE_OFFSET: usize = 4;
const NUM_ROWS_PER_OP: usize = 2;

/// The shift `k` of the final merge, fixed by the hiding kernel's op count (bb
/// `compute_fixed_append_offset(get_append_offset(HIDING_KERNEL_ULTRA_OPS), true)`).
pub const fn fixed_shift_size() -> usize {
    let append_offset = OP_QUEUE_SIZE
        - HIDING_KERNEL_ULTRA_OPS
        - APPEND_TRACE_OFFSET / NUM_ROWS_PER_OP
        - ZK_ULTRA_OPS / NUM_ROWS_PER_OP;
    ZK_ULTRA_OPS + append_offset * NUM_ROWS_PER_OP
}

pub struct MergeInputs {
    /// The subtable being appended (the hiding kernel's ecc op wire commitments).
    pub t_commitments: [G1; NUM_WIRES],
    /// The aggregate table up to and including the tail subtable.
    pub t_prev_commitments: [G1; NUM_WIRES],
}

pub struct MergeOutput {
    pub pairing_points: PairingPoints,
    pub merged_commitments: [G1; NUM_WIRES],
    /// Concatenation and degree identities hold.
    pub ok: bool,
}

pub fn merge_verify(
    inputs: &MergeInputs,
    t: &mut Transcript,
    advisor: &dyn Advisor,
) -> Result<MergeOutput, VerifyError> {
    let shift = fixed_shift_size();
    // [L_1..4], [R_1..4], [M_1..4], [G]
    let mut commitments: Vec<G1> =
        inputs.t_prev_commitments.iter().chain(&inputs.t_commitments).cloned().collect();
    let mut merged_commitments = [G1::INFINITY; NUM_WIRES];
    for m in merged_commitments.iter_mut() {
        *m = t.receive("MERGED_TABLE")?;
    }
    commitments.extend(merged_commitments.iter().cloned());
    let alphas: Vec<Fr> = t.challenges(&DEGREE_LABELS);
    commitments.push(t.receive("REVERSED_BATCHED_LEFT_TABLES")?);

    let kappa: Fr = t.challenge("kappa");
    let kappa_inv = kappa.invert(advisor);
    let pow_kappa = kappa.pow_u64(shift as u64);
    let pow_kappa_minus_one = pow_kappa.clone() * &kappa_inv;
    let evals: Vec<Fr> = t.receive_vec("TABLE_EVAL", 3 * NUM_WIRES + 1)?;

    // L(κ) + κ^k R(κ) = M(κ) per column; Σ_j α_j L_j(κ) = κ^{k-1} G(κ⁻¹).
    let mut ok = true;
    for j in 0..NUM_WIRES {
        let diff = evals[j].clone() + (pow_kappa.clone() * &evals[j + NUM_WIRES])
            - &evals[j + 2 * NUM_WIRES];
        ok &= diff.is_zero();
    }
    let mut degree_diff = Fr::zero();
    for j in 0..NUM_WIRES {
        degree_diff += evals[j].clone() * &alphas[j];
    }
    degree_diff -= evals[3 * NUM_WIRES].clone() * &pow_kappa_minus_one;
    ok &= degree_diff.is_zero();

    let betas: Vec<Fr> = t.short_challenges(&SHPLONK_LABELS);
    let quotient: G1 = t.receive("SHPLONK_BATCHED_QUOTIENT")?;
    let z: Fr = t.challenge("shplonk_opening_challenge");

    // [Q'] = -(z - κ)[Q] + Σ_i β_i [F_i] + β_12 (z - κ)/(z - κ⁻¹) [G] - (Σ_i β_i f_i + β_12 (z - κ)/(z - κ⁻¹) g) [1]
    let mut msm_commitments = vec![quotient];
    msm_commitments.extend(commitments);
    msm_commitments.push(G1::GENERATOR);
    let mut scalars = vec![Fr::zero() - (z.clone() - &kappa)];
    scalars.extend(betas.iter().cloned());
    let ratio = (z.clone() - &kappa) * (z.clone() - &kappa_inv).invert(advisor);
    if let Some(last) = scalars.last_mut() {
        *last *= &ratio;
    }
    let mut constant = Fr::zero();
    for i in 0..3 * NUM_WIRES {
        constant -= evals[i].clone() * &betas[i];
    }
    constant -= betas[3 * NUM_WIRES].clone() * &evals[3 * NUM_WIRES] * &ratio;
    scalars.push(constant);
    let claim = BatchOpeningClaim::<Bn254> {
        commitments: msm_commitments,
        scalars,
        evaluation_point: z,
        evaluation: Fr::zero(),
    };
    let pairing_points =
        kzg_reduce_verify_batch_opening_claim(claim, t, 3 * NUM_WIRES + 4, advisor)?;
    Ok(MergeOutput { pairing_points, merged_commitments, ok })
}

#[cfg(test)]
mod tests {
    #[test]
    fn shift_size() {
        assert_eq!(super::fixed_shift_size(), 7462);
    }
}
