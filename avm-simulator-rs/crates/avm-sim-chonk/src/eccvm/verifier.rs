//! The ECCVM verifier (bb `eccvm/eccvm_verifier.cpp`): reduces the proof on the (shared) transcript
//! to one TripleIPA claim, and produces the Translator's inputs. [`eccvm_verify`] computes the
//! claim's three commitments, as bb does; [`eccvm_verify_deferred`] leaves them as their terms
//! ([`TripleIpaTerms`]).
//!
//! From bb-ref `src/goblin/eccvm/verifier.rs`.
#![allow(clippy::clone_on_copy, clippy::op_ref)]

use alloc::vec;
use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fq, Point};

use super::relations::EccvmRelations;
use super::*;
use crate::VerifyError;
use crate::claim::{
    TripleIpaClaim, TripleIpaClaims, TripleIpaTerms, batch_evaluations, rho_powers,
};
use crate::field::FieldLike;
use crate::group::{Curve, GroupLike, Grumpkin};
use crate::pcs::{
    ShplonkChallenges, VerifierOpeningClaim, check_libra_evaluations_consistency,
    eccvm_challenge_coeffs, shplonk_batch_claim, shplonk_challenges, shplonk_scalars,
    small_ipa_check_consistency, small_ipa_verifier_claims,
};
use crate::sumcheck::{RelationSet, alpha_powers, verify_sumcheck};
use crate::transcript::Transcript;

pub struct EccvmVerifierOutput<Claim = TripleIpaClaim<Grumpkin>> {
    /// Sumcheck, Libra and translation consistency checks passed.
    pub ok: bool,
    pub triple_ipa_claim: Claim,
    pub evaluation_challenge_x: Fq,
    pub batching_challenge_v: Fq,
    /// The batched translation evaluation with the masking term removed, divided by `x^{TRACE_OFFSET+1}`.
    pub accumulated_result: Fq,
}

/// bb `ECCVMVerifier_::reduce_to_triple_ipa_claim`; the proof must already be loaded into `t`.
pub fn eccvm_verify(
    t: &mut Transcript,
    advisor: &dyn Advisor,
) -> Result<EccvmVerifierOutput, VerifyError> {
    let mut read = read_eccvm(t, advisor)?;
    let columns = TRANSLATION_ENTITIES.map(|e| read.commitments[e as usize]);
    read.claims[read.translation_claim].commitment =
        Point::batch_mul(&columns, &read.v_powers, advisor);
    let batch = shplonk_batch_claim(&read.claims, &read.shplonk, GRUMPKIN_G1_FIRST, advisor);
    let univariate_commitment = Point::batch_mul(&batch.commitments, &batch.scalars, advisor);
    let rho = &read.rho;
    let claim = TripleIpaClaims::<Grumpkin> {
        unshifted_commitments: read.commitments.clone(),
        unshifted_evaluations: read.evaluations[..FIRST_SHIFTED].to_vec(),
        unshifted_rho_powers: rho_powers(rho, FIRST_SHIFTED, 0),
        shifted_commitments: TO_BE_SHIFTED.iter().map(|e| read.commitments[*e as usize]).collect(),
        shifted_evaluations: read.evaluations[FIRST_SHIFTED..].to_vec(),
        shifted_rho_powers: rho_powers(rho, NUM_SHIFTED, FIRST_SHIFTED),
        multilinear_challenge: read.multilinear_challenge.clone(),
        univariate_commitment,
        univariate_challenge: batch.evaluation_point,
        univariate_evaluation: batch.evaluation,
    }
    .batch(advisor);
    Ok(read.output(claim))
}

/// [`eccvm_verify`] without the TripleIPA claim's commitments: their terms instead, over the
/// ECCVM's [`FIRST_SHIFTED`] unshifted commitments, then the points of Shplonk's batch but the
/// translation commitment, which is expanded onto its columns.
pub fn eccvm_verify_deferred(
    t: &mut Transcript,
    advisor: &dyn Advisor,
) -> Result<EccvmVerifierOutput<TripleIpaTerms>, VerifyError> {
    let read = read_eccvm(t, advisor)?;
    let (claim_scalars, identity_scalar) = shplonk_scalars(&read.claims, &read.shplonk, advisor);
    let mut points = read.commitments.clone();
    let mut univariate = vec![Fq::zero(); FIRST_SHIFTED];
    points.push(read.shplonk.q);
    univariate.push(Fq::one());
    for (i, (claim, scalar)) in read.claims.iter().zip(claim_scalars).enumerate() {
        if i == read.translation_claim {
            for (column, v_power) in TRANSLATION_ENTITIES.iter().zip(&read.v_powers) {
                univariate[*column as usize] += scalar * v_power;
            }
        } else if points.last() == Some(&claim.commitment) {
            // As in Shplonk's batch: one term for the claims on one commitment.
            if let Some(last) = univariate.last_mut() {
                *last += scalar;
            }
        } else {
            points.push(claim.commitment);
            univariate.push(scalar);
        }
    }
    points.push(GRUMPKIN_G1_FIRST);
    univariate.push(identity_scalar);

    let rho_powers = rho_powers(&read.rho, FIRST_SHIFTED + NUM_SHIFTED, 0);
    let (unshifted_powers, shifted_powers) = rho_powers.split_at(FIRST_SHIFTED);
    let mut unshifted = unshifted_powers.to_vec();
    unshifted.resize(points.len(), Fq::zero());
    let mut shifted = vec![Fq::zero(); points.len()];
    for (source, power) in TO_BE_SHIFTED.iter().zip(shifted_powers) {
        shifted[*source as usize] += *power;
    }
    let (unshifted_evaluations, shifted_evaluations) = read.evaluations.split_at(FIRST_SHIFTED);
    let terms = TripleIpaTerms {
        points,
        scalars: [unshifted, shifted, univariate],
        unshifted_evaluation: batch_evaluations(unshifted_evaluations, unshifted_powers),
        shifted_evaluation: batch_evaluations(shifted_evaluations, shifted_powers),
        univariate_challenge: read.shplonk.z,
        univariate_evaluation: Fq::zero(),
        multilinear_challenge: read.multilinear_challenge.clone(),
    };
    Ok(read.output(terms))
}

/// What the ECCVM proof gives once its transcript is read and its checks made: everything of the
/// TripleIPA claim but its commitments.
struct EccvmRead {
    ok: bool,
    /// The unshifted commitments: Gemini's masking polynomial's, the VK's, then the proof's.
    commitments: Vec<Point>,
    /// The claims Shplonk batches into the univariate claim. The commitment of the translation
    /// claim (at `translation_claim`), `Σ_k v^k·[column_k]`, is left at the point at infinity for
    /// the caller to compute or expand.
    claims: Vec<VerifierOpeningClaim<Grumpkin>>,
    translation_claim: usize,
    v_powers: Vec<Fq>,
    shplonk: ShplonkChallenges<Grumpkin>,
    rho: Fq,
    /// The sumcheck's evaluations, the unshifted then the shifted.
    evaluations: Vec<Fq>,
    multilinear_challenge: Vec<Fq>,
    x: Fq,
    v: Fq,
    accumulated_result: Fq,
}

impl EccvmRead {
    fn output<Claim>(self, triple_ipa_claim: Claim) -> EccvmVerifierOutput<Claim> {
        EccvmVerifierOutput {
            ok: self.ok,
            triple_ipa_claim,
            evaluation_challenge_x: self.x,
            batching_challenge_v: self.v,
            accumulated_result: self.accumulated_result,
        }
    }
}

/// The ECCVM proof's transcript, every check and every evaluation, up to the TripleIPA claim's
/// commitments ([`EccvmRead`]).
fn read_eccvm(t: &mut Transcript, advisor: &dyn Advisor) -> Result<EccvmRead, VerifyError> {
    type C = Grumpkin;
    t.add_to_hash_buffer("vk_hash", &FIXED_VK_HASH);
    let mut commitments: Vec<Point> = vec![Point::INFINITY; FIRST_SHIFTED];
    commitments[0] = t.receive("Gemini:masking_poly_comm")?;
    commitments[1..1 + NUM_PRECOMPUTED].copy_from_slice(&FIXED_VK);
    for c in commitments[NUM_PRECOMPUTED + 1..FIRST_SHIFTED - 2].iter_mut() {
        *c = t.receive("wire")?;
    }
    let bg: Vec<Fq> = t.challenges(&["beta", "gamma"]);
    let params = eccvm_relation_params(bg[0], bg[1], advisor);
    for e in [Ent::lookup_inverses, Ent::z_perm] {
        commitments[e as usize] = t.receive("commitment")?;
    }
    let alpha: Fq = t.challenge("Sumcheck:alpha");
    // bb constructs `SumcheckVerifier` — computing the subrelation separators — BEFORE drawing
    // the gate challenges here, unlike Ultra/HyperNova where the challenges come first.
    let alphas = alpha_powers(&alpha, RelationSet::<Fq>::total_subrelations(&EccvmRelations) - 1);
    let gate_challenges: Vec<Fq> = t.dyadic_powers("Sumcheck:gate_challenge", CONST_ECCVM_LOG_N);
    let libra_concatenation: Point = t.receive("Libra:concatenation_commitment")?;
    let sc = verify_sumcheck::<C>(
        &EccvmRelations,
        &sumcheck_spec(),
        t,
        &alphas,
        &params,
        &gate_challenges,
    )?;
    let libra_grand_sum: Point = t.receive("Libra:grand_sum_commitment")?;
    let libra_quotient: Point = t.receive("Libra:quotient_commitment")?;
    let libra_commitments = [libra_concatenation, libra_grand_sum, libra_quotient];

    let mut claims: Vec<VerifierOpeningClaim<C>> = Vec::with_capacity(64);
    let libra_r: Fq = t.challenge("Libra:small_ipa_evaluation_challenge");
    let libra_claims = small_ipa_verifier_claims::<C>(&libra_commitments, &libra_r, t)?;
    let libra_evals: [Fq; 5] = core::array::from_fn(|i| libra_claims[i].evaluation.clone());
    let libra_ok = check_libra_evaluations_consistency::<C>(
        &libra_evals,
        &libra_r,
        &sc.challenge,
        &sc.libra_evaluation,
        advisor,
    );
    claims.extend(libra_claims);

    // Translation
    let translation_masking: Point =
        t.receive("Translation:concatenated_masking_term_commitment")?;
    let x: Fq = t.challenge("Translation:evaluation_challenge_x");
    let translation_evaluations: Vec<Fq> =
        t.receive_vec("Translation:evaluations", NUM_TRANSLATION_EVALUATIONS)?;
    let v: Fq = t.challenge("Translation:batching_challenge_v");
    let masking_term_eval: Fq = t.receive("Translation:masking_term_eval")?;
    let translation_grand_sum: Point = t.receive("Translation:grand_sum_commitment")?;
    let translation_quotient: Point = t.receive("Translation:quotient_commitment")?;
    let translation_commitments =
        [translation_masking, translation_grand_sum, translation_quotient];
    let translation_r: Fq = t.challenge("Translation:small_ipa_evaluation_challenge");
    let translation_claims =
        small_ipa_verifier_claims::<C>(&translation_commitments, &translation_r, t)?;
    let translation_evals: Vec<Fq> =
        translation_claims.iter().map(|c| c.evaluation.clone()).collect();
    let translation_vanishing = translation_r.pow_u64(Grumpkin::SUBGROUP_SIZE as u64) - &Fq::one();
    let translation_ok = small_ipa_check_consistency::<C>(
        &translation_evals,
        &translation_r,
        &eccvm_challenge_coeffs::<C>(&x, &v, NUM_TRANSLATION_EVALUATIONS, TRACE_OFFSET),
        &masking_term_eval,
        translation_vanishing,
        advisor,
    );
    claims.extend(translation_claims);
    let v_powers = rho_powers(&v, NUM_TRANSLATION_EVALUATIONS, 0);
    let batched_evaluation = batch_evaluations(&translation_evaluations, &v_powers);
    let translation_claim = claims.len();
    claims.push(VerifierOpeningClaim {
        commitment: Point::INFINITY,
        challenge: x.clone(),
        evaluation: batched_evaluation.clone(),
    });

    // Sumcheck round univariates at 0, 1, u_i
    for (i, comm) in sc.round_commitments.iter().enumerate() {
        for (point, eval) in [
            (Fq::zero(), sc.round_evaluations[i][0].clone()),
            (Fq::one(), sc.round_evaluations[i][1].clone()),
            (sc.challenge[i].clone(), sc.round_evaluations[i][2].clone()),
        ] {
            claims.push(VerifierOpeningClaim {
                commitment: comm.clone(),
                challenge: point,
                evaluation: eval,
            });
        }
    }
    let mask_commitment: Point = t.receive("TripleIPA:pow_mask_commitment")?;
    let mask_challenge: Fq = t.challenge("TripleIPA:pow_mask_challenge");
    let mask_evaluation: Fq = t.receive("TripleIPA:pow_mask_evaluation")?;
    claims.push(VerifierOpeningClaim {
        commitment: mask_commitment,
        challenge: mask_challenge,
        evaluation: mask_evaluation,
    });

    let shplonk = shplonk_challenges::<C>(t)?;
    let rho: Fq = t.challenge("TripleIPA:rho");

    // bb `compute_accumulated_result` recomputes the batched evaluation from scratch: v^2, v^3, v^4,
    // then the left-associated sum minus the masking evaluation, divided by x^{1 + TRACE_OFFSET}.
    let v_squared = v.mul_self();
    let v_cubed = v_squared.clone() * &v;
    let v_fourth = v_cubed.clone() * &v;
    let batched_eval_minus_masking = translation_evaluations[0].clone()
        + &(v.clone() * &translation_evaluations[1])
        + &(v_squared * &translation_evaluations[2])
        + &(v_cubed * &translation_evaluations[3])
        + &(v_fourth * &translation_evaluations[4])
        - &masking_term_eval;
    let mut x_power = x.clone();
    for _ in 0..TRACE_OFFSET {
        x_power *= &x;
    }
    let accumulated_result = batched_eval_minus_masking.div(&x_power, advisor);
    Ok(EccvmRead {
        ok: sc.verified && libra_ok && translation_ok,
        commitments,
        claims,
        translation_claim,
        v_powers,
        shplonk,
        rho,
        evaluations: sc.evals,
        multilinear_challenge: sc.challenge,
        x,
        v,
        accumulated_result,
    })
}
