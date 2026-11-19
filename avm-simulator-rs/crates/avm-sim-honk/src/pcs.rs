//! Shplemini without ZK or padding (bb `ShpleminiVerifier_::compute_batch_opening_claim`, the
//! Solidity verifier's `verifyShplemini`) and the KZG reduction: the opening of every entity at the
//! sumcheck challenge becomes the scalars of an MSM `P0` and the point `P1 = -[W]` of a pairing
//! check `e(P0, [1]₂) · e(P1, [x]₂) = 1`.

use alloc::vec::Vec;

use avm_sim_chonk::field::batch_invert;
use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fr, G1};

use crate::VerifyError;
use crate::flavor::{NUM_ALL, NUM_UNSHIFTED, SHIFTED};
use crate::transcript::Transcript;

/// The batched opening as the terms of `P0 = [Q] + Σ unshifted_scalars_i·[C_i] +
/// Σ fold_scalars_j·[F_j] + constant_term·[1] + z·[W]`, where `C_i` are the commitments to the
/// unshifted entities in layout order, and `P1 = -[W]`.
pub struct KzgClaim {
    /// Shplonk's quotient, whose scalar is 1.
    pub q: G1,
    /// The shifts' scalars are folded into those of the commitments they shift.
    pub unshifted_scalars: [Fr; NUM_UNSHIFTED],
    /// Gemini's fold commitments and their scalars.
    pub folds: Vec<G1>,
    pub fold_scalars: Vec<Fr>,
    /// The scalar of the generator `[1]`.
    pub constant_term: Fr,
    /// KZG's quotient `W` and the evaluation point `z`, its scalar in `P0`.
    pub quotient: G1,
    pub z: Fr,
}

/// Reads the Gemini, Shplonk and KZG rounds and returns the batched opening of the unshifted
/// entities and of their shifts, whose claimed values at `u` are `evaluations`.
pub fn shplemini_verify(
    t: &mut Transcript,
    evaluations: &[Fr; NUM_ALL],
    u: &[Fr],
    advisor: &dyn Advisor,
) -> Result<KzgClaim, VerifyError> {
    let log_n = u.len();
    let rho = t.challenge("rho");
    let mut folds = Vec::with_capacity(log_n - 1);
    for _ in 1..log_n {
        folds.push(t.receive_g1("Gemini:FOLD")?);
    }
    let gemini_r = t.challenge("Gemini:r");
    let gemini_neg_evals = t.receive_frs("Gemini:a", log_n)?;
    let nu = t.challenge("Shplonk:nu");
    let q = t.receive_g1("Shplonk:Q")?;
    let z = t.challenge("Shplonk:z");
    let w = t.receive_g1("KZG:W")?;

    // r^{2^l} for l < log_n.
    let mut r_powers = Vec::with_capacity(log_n);
    r_powers.push(gemini_r);
    for l in 1..log_n {
        r_powers.push(r_powers[l - 1].square());
    }

    // Every inverse at once: 1/(z - r^{2^l}) and 1/(z + r^{2^l}) for each l, 1/r, and the
    // denominators r^{2^l}(1 - u_l) + u_l of the folds' positive evaluations.
    let mut inverses = Vec::with_capacity(3 * log_n + 1);
    for rp in &r_powers {
        inverses.push(z - rp);
        inverses.push(z + rp);
    }
    inverses.push(gemini_r);
    for (rp, u_l) in r_powers.iter().zip(u) {
        inverses.push(*rp * (Fr::ONE - u_l) + u_l);
    }
    batch_invert(&mut inverses, advisor);
    let (vanishing, rest) = inverses.split_at(2 * log_n);
    let (r_inverse, fold_denominators) = (rest[0], &rest[1..]);
    let pos = |l: usize| vanishing[2 * l];
    let neg = |l: usize| vanishing[2 * l + 1];

    let unshifted_scalar = pos(0) + nu * neg(0);
    let shifted_scalar = r_inverse * (pos(0) - nu * neg(0));

    // The unshifted entities, then the shifts folded into their originals' scalars: both batched
    // with consecutive powers of rho.
    let mut unshifted_scalars = [Fr::ZERO; NUM_UNSHIFTED];
    let mut batching = Fr::ONE;
    let mut batched_evaluation = Fr::ZERO;
    for (scalar, e) in unshifted_scalars.iter_mut().zip(evaluations) {
        *scalar = -unshifted_scalar * batching;
        batched_evaluation += *e * batching;
        batching *= rho;
    }
    for (s, e) in SHIFTED.iter().zip(&evaluations[NUM_UNSHIFTED..]) {
        unshifted_scalars[*s as usize] -= shifted_scalar * batching;
        batched_evaluation += *e * batching;
        batching *= rho;
    }

    // Gemini's folds at r^{2^l}, from the last to the first (bb `compute_fold_pos_evaluations`).
    let mut fold_pos = alloc::vec![Fr::ZERO; log_n];
    let mut eval_pos = batched_evaluation;
    for l in (0..log_n).rev() {
        let (rp, u_l) = (r_powers[l], u[l]);
        eval_pos = (rp * eval_pos.double() - gemini_neg_evals[l] * (rp * (Fr::ONE - u_l) - u_l))
            * fold_denominators[l];
        fold_pos[l] = eval_pos;
    }

    let mut constant_term = fold_pos[0] * pos(0) + gemini_neg_evals[0] * nu * neg(0);
    let nu_sqr = nu * nu;
    let mut nu_power = nu_sqr;
    let mut fold_scalars = Vec::with_capacity(log_n - 1);
    for l in 1..log_n {
        let scaling_pos = nu_power * pos(l);
        let scaling_neg = nu_power * nu * neg(l);
        fold_scalars.push(-(scaling_neg + scaling_pos));
        constant_term += scaling_neg * gemini_neg_evals[l] + scaling_pos * fold_pos[l];
        nu_power *= nu_sqr;
    }

    Ok(KzgClaim { q, unshifted_scalars, folds, fold_scalars, constant_term, quotient: w, z })
}
