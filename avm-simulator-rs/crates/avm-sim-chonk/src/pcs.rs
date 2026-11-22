//! Polynomial commitment verification: Shplemini (Gemini + Shplonk batched into one MSM),
//! SmallSubgroupIPA consistency for ZK, and the final KZG reduction to pairing points.
//! Sources: `commitment_schemes/shplonk/shplemini.hpp`, `gemini/gemini.hpp`, `shplonk/shplonk.hpp`,
//! `claim_batcher.hpp`, `small_subgroup_ipa/*`, `kzg/kzg.hpp`.
//!
//! From bb-ref `src/honk/pcs.rs`, verifier side only.
#![allow(clippy::clone_on_copy, clippy::op_ref, clippy::too_many_arguments)]

use alloc::vec;
use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fr, G1};

use crate::VerifyError;
use crate::field::{FieldLike, batch_invert};
use crate::group::{Bn254, Curve};
use crate::transcript::Transcript;

pub const NUM_SMALL_IPA_COMMITMENTS: usize = 3;
pub const NUM_SMALL_IPA_OPENING_CLAIMS: usize = 5;
/// (commitment index, evaluation point kind, transmitted, label suffix) for the 5 small-IPA claims.
const SMALL_IPA_CLAIMS: [(usize, EvalPoint, bool, &str); NUM_SMALL_IPA_OPENING_CLAIMS] = [
    (0, EvalPoint::Challenge, true, "concatenation_eval"),
    (1, EvalPoint::ChallengeShifted, true, "shifted_grand_sum_eval"),
    (1, EvalPoint::Challenge, true, "grand_sum_eval"),
    (1, EvalPoint::One, false, "grand_sum_at_one_eval"),
    (2, EvalPoint::Challenge, true, "quotient_eval"),
];
#[derive(Clone, Copy)]
enum EvalPoint {
    Challenge,
    ChallengeShifted,
    One,
}

/// The five small-IPA evaluation points for challenge `r`: `r`, `g r`, `r`, `1`, `r`.
fn small_ipa_points<C: Curve>(r: &C::Fr) -> [C::Fr; NUM_SMALL_IPA_OPENING_CLAIMS] {
    let g = C::SUBGROUP_GENERATOR;
    core::array::from_fn(|i| match SMALL_IPA_CLAIMS[i].1 {
        EvalPoint::Challenge => r.clone(),
        EvalPoint::ChallengeShifted => r.clone() * &g,
        EvalPoint::One => C::Fr::one(),
    })
}

/// bb `make_small_ipa_verifier_opening_claims`: receive the transmitted evaluations and pair them
/// with the witness commitments.
pub fn small_ipa_verifier_claims<C: Curve>(
    commitments: &[C::G; NUM_SMALL_IPA_COMMITMENTS],
    r: &C::Fr,
    t: &mut Transcript,
) -> Result<Vec<VerifierOpeningClaim<C>>, VerifyError> {
    // bb receives all the evaluations first, then computes the evaluation points.
    let mut evaluations = [C::Fr::zero(); NUM_SMALL_IPA_OPENING_CLAIMS];
    for (e, (_, _, transmitted, suffix)) in evaluations.iter_mut().zip(SMALL_IPA_CLAIMS) {
        if transmitted {
            *e = t.receive(suffix)?;
        }
    }
    let points = small_ipa_points::<C>(r);
    Ok(SMALL_IPA_CLAIMS
        .iter()
        .zip(evaluations)
        .enumerate()
        .map(|(i, ((comm_idx, _, _, _), evaluation))| VerifierOpeningClaim {
            commitment: commitments[*comm_idx].clone(),
            challenge: points[i].clone(),
            evaluation,
        })
        .collect())
}

/// bb `SmallSubgroupIPAVerifier::check_consistency`: the grand-sum identity at `r`, with the
/// challenge polynomial given by its Lagrange coefficients over the subgroup.
pub fn small_ipa_check_consistency<C: Curve>(
    evals: &[C::Fr],
    r: &C::Fr,
    challenge_coeffs: &[C::Fr],
    inner_product_claim: &C::Fr,
    vanishing_poly_eval: C::Fr,
    advisor: &dyn Advisor,
) -> bool {
    type F<C> = <C as Curve>::Fr;
    let n = C::SUBGROUP_SIZE;
    // bb rejects a challenge in the subgroup.
    if vanishing_poly_eval.is_zero() {
        return false;
    }
    // compute_batched_barycentric_evaluations: F(r), L_1(r), L_{|H|}(r); every denominator first,
    // then the inversions.
    let one = F::<C>::one();
    let g_inv = C::SUBGROUP_GENERATOR_INVERSE;
    let mut denominators = Vec::with_capacity(n);
    let mut running_power = one.clone();
    for _ in 0..n {
        denominators.push(running_power.clone() * r - &one);
        running_power *= &g_inv;
    }
    batch_invert(&mut denominators, advisor);
    let numerator = vanishing_poly_eval.clone() * &F::<C>::from_u64(n as u64).invert(advisor);
    let mut challenge_poly = F::<C>::zero();
    for (c, d) in challenge_coeffs.iter().zip(&denominators) {
        challenge_poly += &(c.clone() * d);
    }
    let challenge_poly = challenge_poly * &numerator;
    let lagrange_first = denominators[0].clone() * &numerator;
    let lagrange_last = denominators[n - 1].clone() * &numerator;

    let concatenated_at_r = &evals[0];
    let grand_sum_shifted_eval = &evals[1];
    let grand_sum_eval = &evals[2];
    let quotient_eval = &evals[4];
    let mut diff = lagrange_first * grand_sum_eval;
    diff += &((r.clone() - &g_inv)
        * &(grand_sum_shifted_eval.clone()
            - grand_sum_eval
            - &(concatenated_at_r.clone() * &challenge_poly)));
    diff += &(lagrange_last * &(grand_sum_eval.clone() - inner_product_claim)
        - &(vanishing_poly_eval * quotient_eval));
    diff.is_zero()
}

/// bb `compute_challenge_polynomial_coeffs`: `(1, 1, u_0, ..., u_0^{L-1}, 1, u_1, ...)` over the subgroup.
pub fn libra_challenge_coeffs<C: Curve>(multivariate_challenge: &[C::Fr]) -> Vec<C::Fr> {
    let n = C::SUBGROUP_SIZE;
    let libra_len = C::LIBRA_UNIVARIATES_LENGTH;
    let mut coeffs = vec![C::Fr::zero(); n];
    coeffs[0] = C::Fr::one();
    for (round, u) in multivariate_challenge.iter().enumerate() {
        let start = 1 + libra_len * round;
        coeffs[start] = C::Fr::one();
        for idx in start + 1..start + libra_len {
            coeffs[idx] = coeffs[idx - 1].clone() * u;
        }
    }
    coeffs
}

/// bb `compute_eccvm_challenge_coeffs`: `(v^i x^j)` for `i < num_polys`, `j < coeffs_per_poly`.
pub fn eccvm_challenge_coeffs<C: Curve>(
    x: &C::Fr,
    v: &C::Fr,
    num_polys: usize,
    coeffs_per_poly: usize,
) -> Vec<C::Fr> {
    let n = C::SUBGROUP_SIZE;
    let mut coeffs = vec![C::Fr::zero(); n];
    let mut v_power = C::Fr::one();
    for poly_idx in 0..num_polys {
        let start = coeffs_per_poly * poly_idx;
        coeffs[start] = v_power.clone();
        for idx in start + 1..start + coeffs_per_poly {
            coeffs[idx] = coeffs[idx - 1].clone() * x;
        }
        v_power *= v;
    }
    coeffs
}

/// Commitments to be opened at the sumcheck challenge with their claimed evaluations.
pub struct ClaimBatcher<C: Curve> {
    pub unshifted_comms: Vec<C::G>,
    pub unshifted_evals: Vec<C::Fr>,
    /// Commitments of the to-be-shifted polynomials, and claimed evaluations of their shifts.
    pub shifted_comms: Vec<C::G>,
    pub shifted_evals: Vec<C::Fr>,
}

/// `(commitments, scalars, z)` such that the KZG check is on `sum scalars_i * commitments_i` at `z`.
pub struct BatchOpeningClaim<C: Curve> {
    pub commitments: Vec<C::G>,
    pub scalars: Vec<C::Fr>,
    pub evaluation_point: C::Fr,
    /// The value the batched claim opens to.
    pub evaluation: C::Fr,
}

pub struct ShpleminiOutput<C: Curve> {
    pub claim: BatchOpeningClaim<C>,
    /// ZK only: the Libra evaluation consistency check.
    pub consistency_checked: bool,
}

fn powers<F: FieldLike>(base: &F, n: usize) -> Vec<F> {
    let mut out = Vec::with_capacity(n);
    if n > 0 {
        out.push(F::one());
        for i in 1..n {
            let next = out[i - 1].clone() * base;
            out.push(next);
        }
    }
    out
}

/// bb `ShpleminiVerifier_::compute_batch_opening_claim`, with ZK and a committed sumcheck (the
/// joint proof's).
pub fn shplemini_verify<C: Curve>(
    batcher: &ClaimBatcher<C>,
    multivariate_challenge: &[C::Fr],
    g1_identity: &C::G,
    t: &mut Transcript,
    // (original, duplicate) index pairs into `[unshifted..., shifted...]` sharing one commitment.
    repeated: &[(usize, usize)],
    libra_commitments: &[C::G],
    libra_univariate_evaluation: &C::Fr,
    // The round univariate commitments and their values at 0, 1, u_i.
    sumcheck_round_commitments: &[C::G],
    sumcheck_round_evaluations: &[[C::Fr; 3]],
    advisor: &dyn Advisor,
) -> Result<ShpleminiOutput<C>, VerifyError> {
    type F<C> = <C as Curve>::Fr;
    let virtual_log_n = multivariate_challenge.len();

    let rho: F<C> = t.challenge("rho");
    let fold_commitments: Vec<C::G> = t.receive_vec("Gemini:FOLD", virtual_log_n - 1)?;
    let gemini_r: F<C> = t.challenge("Gemini:r");
    let gemini_neg_evals: Vec<F<C>> = t.receive_vec("Gemini:a", virtual_log_n)?;
    // r, r^2, r^4, ...
    let mut r_powers = Vec::with_capacity(virtual_log_n);
    r_powers.push(gemini_r.clone());
    for j in 1..virtual_log_n {
        let sq = r_powers[j - 1].sqr();
        r_powers.push(sq);
    }

    let mut libra_evaluations = [F::<C>::zero(); NUM_SMALL_IPA_OPENING_CLAIMS];
    for (i, (_, _, transmitted, suffix)) in SMALL_IPA_CLAIMS.iter().enumerate() {
        if *transmitted {
            libra_evaluations[i] = t.receive(suffix)?;
        }
    }

    let nu: F<C> = t.challenge("Shplonk:nu");
    let num_nu_powers = 2 * virtual_log_n + NUM_SMALL_IPA_OPENING_CLAIMS + 3 * virtual_log_n;
    let nu_powers = powers(&nu, num_nu_powers);
    let q_commitment: C::G = t.receive("Shplonk:Q")?;
    let z: F<C> = t.challenge("Shplonk:z");

    let mut commitments = vec![q_commitment];
    let mut scalars = vec![F::<C>::one()];
    let mut constant_term_accumulator = F::<C>::zero();

    // 1/(z - r^{2^j}), 1/(z + r^{2^j}): every denominator first, then the inversions
    // (bb `compute_inverted_gemini_denominators`)
    let mut inverse_vanishing_evals = Vec::with_capacity(2 * virtual_log_n);
    for rp in &r_powers {
        inverse_vanishing_evals.push(z.clone() - rp);
        inverse_vanishing_evals.push(z.clone() + rp);
    }
    batch_invert(&mut inverse_vanishing_evals, advisor);

    // ClaimBatcher::compute_scalars_for_each_batch
    let unshifted_scalar =
        inverse_vanishing_evals[0].clone() + &(nu.clone() * &inverse_vanishing_evals[1]);
    let shifted_scalar = gemini_r.invert(advisor)
        * &(inverse_vanishing_evals[0].clone() - &(nu.clone() * &inverse_vanishing_evals[1]));

    // ClaimBatcher::update_batch_mul_inputs_and_batched_evaluation
    let mut batched_evaluation = F::<C>::zero();
    let num_powers = batcher.unshifted_comms.len() + batcher.shifted_comms.len();
    let mut rho_power = F::<C>::one();
    let mut power_idx = 0;
    let mut aggregate = |comms: &[C::G],
                         evals: &[F<C>],
                         batch_scalar: &F<C>,
                         commitments: &mut Vec<C::G>,
                         scalars: &mut Vec<F<C>>| {
        for (c, e) in comms.iter().zip(evals) {
            commitments.push(c.clone());
            scalars.push(-batch_scalar.clone() * &rho_power);
            batched_evaluation += &(e.clone() * &rho_power);
            power_idx += 1;
            if power_idx < num_powers {
                rho_power *= &rho;
            }
        }
    };
    aggregate(
        &batcher.unshifted_comms,
        &batcher.unshifted_evals,
        &unshifted_scalar,
        &mut commitments,
        &mut scalars,
    );
    aggregate(
        &batcher.shifted_comms,
        &batcher.shifted_evals,
        &shifted_scalar,
        &mut commitments,
        &mut scalars,
    );

    // GeminiVerifier::compute_fold_pos_evaluations
    let mut fold_pos_evals = Vec::with_capacity(virtual_log_n);
    let mut eval_pos_prev = batched_evaluation;
    for l in (1..=virtual_log_n).rev() {
        let rp = &r_powers[l - 1];
        let u = &multivariate_challenge[l - 1];
        let eval_neg = &gemini_neg_evals[l - 1];
        let one_minus_u = F::<C>::one() - u;
        let mut eval_pos = (rp.clone() * &eval_pos_prev * &F::<C>::from_u64(2))
            - &(eval_neg.clone() * &(rp.clone() * &one_minus_u - u));
        eval_pos *= &(rp.clone() * &one_minus_u + u).invert(advisor);
        eval_pos_prev = eval_pos.clone();
        fold_pos_evals.push(eval_pos);
    }
    fold_pos_evals.reverse();

    // batch_gemini_claims_received_from_prover
    for j in 1..virtual_log_n {
        let pos = 2 * j;
        let neg = 2 * j + 1;
        let scaling_factor_pos = nu_powers[pos].clone() * &inverse_vanishing_evals[pos];
        let scaling_factor_neg = nu_powers[neg].clone() * &inverse_vanishing_evals[neg];
        constant_term_accumulator += &(scaling_factor_neg.clone() * &gemini_neg_evals[j]
            + &(scaling_factor_pos.clone() * &fold_pos_evals[j]));
        scalars.push(-(scaling_factor_neg + &scaling_factor_pos));
        commitments.push(fold_commitments[j - 1].clone());
    }
    constant_term_accumulator += &(fold_pos_evals[0].clone() * &inverse_vanishing_evals[0]);
    constant_term_accumulator += &(gemini_neg_evals[0].clone() * &nu * &inverse_vanishing_evals[1]);

    // remove_repeated_commitments: fold each duplicate's scalar into its original, then drop the
    // duplicates (highest index first). Indices are into [unshifted..., shifted...]; +1 for Shplonk:Q.
    let mut to_erase: Vec<usize> = Vec::with_capacity(repeated.len());
    for (original, duplicate) in repeated {
        let (o, d) = (original + 1, duplicate + 1);
        let dup = scalars[d].clone();
        scalars[o] += &dup;
        to_erase.push(d);
    }
    to_erase.sort_unstable();
    for d in to_erase.into_iter().rev() {
        scalars.remove(d);
        commitments.remove(d);
    }

    // batch_small_ipa_opening_claims
    for c in libra_commitments {
        commitments.push(c.clone());
    }
    let g = C::SUBGROUP_GENERATOR;
    let inv_z_minus_r = F::<C>::one().div(&(z.clone() - &gemini_r), advisor);
    let inv_z_minus_gr = F::<C>::one().div(&(z.clone() - &(g.clone() * &gemini_r)), advisor);
    let inv_z_minus_one = F::<C>::one().div(&(z.clone() - &F::<C>::one()), advisor);
    let mut grouped = [F::<C>::zero(), F::<C>::zero(), F::<C>::zero()];
    for (idx, (comm_idx, point, _, _)) in SMALL_IPA_CLAIMS.iter().enumerate() {
        let denom = match point {
            EvalPoint::Challenge => &inv_z_minus_r,
            EvalPoint::ChallengeShifted => &inv_z_minus_gr,
            EvalPoint::One => &inv_z_minus_one,
        };
        let scaling_factor = denom.clone() * &nu_powers[2 * virtual_log_n + idx];
        grouped[*comm_idx] -= &scaling_factor;
        constant_term_accumulator += &(scaling_factor * &libra_evaluations[idx]);
    }
    scalars.extend(grouped);

    let consistency_checked = check_libra_evaluations_consistency::<C>(
        &libra_evaluations,
        &gemini_r,
        multivariate_challenge,
        libra_univariate_evaluation,
        advisor,
    );

    // bb `batch_sumcheck_round_claims`: the constant denominators come first, then every
    // `(z - u_i)` (pushing the round commitments), then all the inversions, then the per-round
    // scalars with a local constant-term contribution added once per round.
    let const_denominators =
        [F::<C>::one().div(&z, advisor), F::<C>::one().div(&(z.clone() - &F::<C>::one()), advisor)];
    let mut denominators = Vec::with_capacity(virtual_log_n);
    for (challenge, comm) in multivariate_challenge.iter().zip(sumcheck_round_commitments) {
        denominators.push(z.clone() - challenge);
        commitments.push(comm.clone());
    }
    batch_invert(&mut denominators, advisor);
    let mut power = 2 * virtual_log_n + NUM_SMALL_IPA_OPENING_CLAIMS;
    for (evals, denominator) in sumcheck_round_evaluations.iter().zip(&denominators) {
        let mut batched_scalar = F::<C>::zero();
        let mut const_term_contribution = F::<C>::zero();
        for idx in 0..2 {
            let scaling_factor = const_denominators[idx].clone() * &nu_powers[power];
            power += 1;
            batched_scalar -= &scaling_factor;
            const_term_contribution += &(scaling_factor * &evals[idx]);
        }
        let scaling_factor = denominator.clone() * &nu_powers[power];
        power += 1;
        batched_scalar -= &scaling_factor;
        const_term_contribution += &(scaling_factor * &evals[2]);
        constant_term_accumulator += &const_term_contribution;
        scalars.push(batched_scalar);
    }

    commitments.push(g1_identity.clone());
    scalars.push(constant_term_accumulator);
    Ok(ShpleminiOutput {
        claim: BatchOpeningClaim {
            commitments,
            scalars,
            evaluation_point: z,
            evaluation: F::<C>::zero(),
        },
        consistency_checked,
    })
}

/// bb `SmallSubgroupIPAVerifier::check_libra_evaluations_consistency`.
pub fn check_libra_evaluations_consistency<C: Curve>(
    evals: &[C::Fr; NUM_SMALL_IPA_OPENING_CLAIMS],
    r: &C::Fr,
    multivariate_challenge: &[C::Fr],
    inner_product_claim: &C::Fr,
    advisor: &dyn Advisor,
) -> bool {
    // bb computes the vanishing evaluation before the challenge-polynomial coefficients.
    let vanishing_poly_eval = r.pow_u64(C::SUBGROUP_SIZE as u64) - &C::Fr::one();
    small_ipa_check_consistency::<C>(
        evals,
        r,
        &libra_challenge_coeffs::<C>(multivariate_challenge),
        inner_product_claim,
        vanishing_poly_eval,
        advisor,
    )
}

/// An opening claim `f(x) = v` on a commitment, as seen by the verifier.
pub struct VerifierOpeningClaim<C: Curve> {
    pub commitment: C::G,
    pub challenge: C::Fr,
    pub evaluation: C::Fr,
}

/// What bb `ShplonkVerifier_` reads from the transcript: the batching challenge `nu`, the quotient
/// `[Q]` and the evaluation challenge `z`.
pub struct ShplonkChallenges<C: Curve> {
    pub nu: C::Fr,
    pub q: C::G,
    pub z: C::Fr,
}

pub fn shplonk_challenges<C: Curve>(
    t: &mut Transcript,
) -> Result<ShplonkChallenges<C>, VerifyError> {
    let nu: C::Fr = t.challenge("Shplonk:nu");
    let q: C::G = t.receive("Shplonk:Q")?;
    let z: C::Fr = t.challenge("Shplonk:z");
    Ok(ShplonkChallenges { nu, q, z })
}

/// The scalars of bb `ShplonkVerifier_::compute_partially_evaluated_quotient_claim`'s batched
/// claim `[Q] - Σ_i nu^i/(z - x_i)·[f_i] + (Σ_i nu^i·v_i/(z - x_i))·[1]`: each claim's commitment's,
/// `-nu^i/(z - x_i)`, in order, and the scalar of `[1]`. `[Q]`'s is one.
pub fn shplonk_scalars<C: Curve>(
    claims: &[VerifierOpeningClaim<C>],
    challenges: &ShplonkChallenges<C>,
    advisor: &dyn Advisor,
) -> (Vec<C::Fr>, C::Fr) {
    let ShplonkChallenges { nu, z, .. } = challenges;
    let mut nu_pows = vec![C::Fr::one(), nu.clone()];
    for i in 2..claims.len() {
        let next = nu_pows[i - 1].clone() * &nu_pows[1];
        nu_pows.push(next);
    }
    let mut identity_scalar = C::Fr::zero();
    // bb `accumulate_claims`: every inverse first, then the batching
    let mut inverse_vanishing_evals: Vec<C::Fr> =
        claims.iter().map(|c| z.clone() - &c.challenge).collect();
    batch_invert(&mut inverse_vanishing_evals, advisor);
    let scalars = claims
        .iter()
        .zip(&nu_pows)
        .zip(&inverse_vanishing_evals)
        .map(|((c, nu_pow), inv)| {
            let factor = nu_pow.clone() * inv;
            identity_scalar += factor.clone() * &c.evaluation;
            C::Fr::zero() - &factor
        })
        .collect();
    (scalars, identity_scalar)
}

/// bb `ShplonkVerifier_::reduce_verification_no_finalize` + `export_batch_opening_claim`: the batched
/// claim of [`shplonk_scalars`] opened at `z` with value 0, as the terms of its commitment's MSM, with
/// `g1_identity` for `[1]`.
pub fn shplonk_batch_claim<C: Curve>(
    claims: &[VerifierOpeningClaim<C>],
    challenges: &ShplonkChallenges<C>,
    g1_identity: C::G,
    advisor: &dyn Advisor,
) -> BatchOpeningClaim<C> {
    let (claim_scalars, identity_scalar) = shplonk_scalars(claims, challenges, advisor);
    let mut commitments = Vec::with_capacity(claims.len() + 2);
    commitments.push(challenges.q.clone());
    let mut scalars = Vec::with_capacity(claims.len() + 2);
    scalars.push(C::Fr::one());
    // The claims on one commitment come one after another (a sumcheck round's univariate at 0, 1
    // and its challenge; the small IPA's claims on its grand sum): one MSM term for all of them.
    for (c, scalar) in claims.iter().zip(claim_scalars) {
        if commitments.last() == Some(&c.commitment) {
            if let Some(last) = scalars.last_mut() {
                *last += &scalar;
            }
        } else {
            commitments.push(c.commitment.clone());
            scalars.push(scalar);
        }
    }
    commitments.push(g1_identity);
    scalars.push(identity_scalar);
    BatchOpeningClaim {
        commitments,
        scalars,
        evaluation_point: challenges.z.clone(),
        evaluation: C::Fr::zero(),
    }
}

/// The pairing points `P0 = C + z·[W]` and `P1 = -[W]` of a KZG opening, as the terms of `P0`:
/// whoever checks them makes the MSM, with the terms of other openings.
pub struct KzgTerms {
    /// The claim's commitments but the generator `[1]`, then `[W]`, and their scalars.
    pub points: Vec<G1>,
    pub scalars: Vec<Fr>,
    /// The scalar of the generator `[1]`.
    pub generator_scalar: Fr,
    /// KZG's quotient `[W]`.
    pub quotient: G1,
}

/// bb `KZG::reduce_verify_batch_opening_claim` without its MSM: `P0 = C + z·[W]`, `P1 = -[W]`.
pub fn kzg_reduce_verify_batch_opening_claim(
    claim: BatchOpeningClaim<Bn254>,
    t: &mut Transcript,
    expected_final_msm_size: usize,
) -> Result<KzgTerms, VerifyError> {
    let w: G1 = t.receive("KZG:W")?;
    if claim.commitments.len() + 1 != expected_final_msm_size {
        return Err(VerifyError::Malformed("unexpected final MSM size"));
    }
    let mut points = Vec::with_capacity(expected_final_msm_size);
    let mut scalars = Vec::with_capacity(expected_final_msm_size);
    let mut generator_scalar = Fr::ZERO;
    for (point, scalar) in claim.commitments.into_iter().zip(claim.scalars) {
        if point == G1::GENERATOR {
            generator_scalar += scalar;
        } else {
            points.push(point);
            scalars.push(scalar);
        }
    }
    points.push(w);
    scalars.push(claim.evaluation_point);
    Ok(KzgTerms { points, scalars, generator_scalar, quotient: w })
}
