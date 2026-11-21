//! The joint MegaZK (hiding kernel) + Translator proof (bb `chonk/batched_honk_translator/`): one
//! committed ZK sumcheck of `CONST_TRANSLATOR_LOG_N` rounds over both circuits' relations, then one
//! Shplemini/KZG opening of all their polynomials. The MegaZK polynomials are zero-extended from
//! `2^16` to `2^17` variables.
//!
//! From bb-ref `src/chonk/batched.rs` (`joint_verify`).
#![allow(clippy::clone_on_copy, clippy::op_ref, clippy::too_many_arguments)]

use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fq, Fr, G1};

use crate::VerifyError;
use crate::field::FieldLike;
use crate::flavor::{Layout, MEGA_ZK};
use crate::group::Bn254;
use crate::oink::OinkOutput;
use crate::pcs::{ClaimBatcher, KzgTerms, kzg_reduce_verify_batch_opening_claim, shplemini_verify};
use crate::relations::HonkConstants;
use crate::sumcheck::{
    HonkRelations, RelationSet, alpha_powers, full_relation_value, gate_separator_factor,
};
use crate::transcript::Transcript;
use crate::translator::proof::{PreSumcheck, receive_pre_sumcheck};
use crate::translator::relations::TranslatorRelations;
use crate::translator::{
    CONST_TRANSLATOR_LOG_N, FULL_CIRCUIT_ENTITIES, LOG_MINI_CIRCUIT_SIZE,
    NUM_MINICIRCUIT_EVALUATIONS, NUM_OP_QUEUE_WIRES, PCS_SHIFTED, PCS_TO_BE_SHIFTED, PCS_UNSHIFTED,
    complete_evaluations,
};

pub const JOINT_LOG_N: usize = CONST_TRANSLATOR_LOG_N;

pub struct JointVerification {
    /// The KZG opening's terms, without those of the hiding kernel VK's commitments.
    pub kzg: KzgTerms,
    /// The scalars of the hiding kernel VK's commitments in the KZG opening, in VK order.
    pub vk_scalars: [Fr; Layout::NUM_PRECOMPUTED],
    /// Sumcheck and Libra consistency checks.
    pub verified: bool,
}

/// bb `BatchedHonkTranslatorVerifier_::verify`. `mega_oink` is the output of `verify_oink` on the
/// same transcript `t`; `joint_proof` is loaded here.
pub fn joint_verify<'a>(
    mega_oink: &OinkOutput,
    joint_proof: &'a [Fr],
    evaluation_input_x: &Fq,
    batching_challenge_v: &Fq,
    accumulated_result: &Fq,
    op_queue_wire_commitments: &[G1; NUM_OP_QUEUE_WIRES],
    t: &mut Transcript<'a>,
    advisor: &dyn Advisor,
) -> Result<JointVerification, VerifyError> {
    t.load_proof(joint_proof)?;
    let layout = Layout;
    let constants = HonkConstants::new(advisor);
    let mega_rels = HonkRelations { flavor: &MEGA_ZK, layout: &layout, constants: &constants };
    let trans_rels = TranslatorRelations;

    // --- translator oink (bb `TranslatorVerifier_::receive_pre_sumcheck`) ---
    let PreSumcheck {
        params: trans_params,
        unshifted: trans_unshifted,
        to_be_shifted: trans_to_be_shifted,
    } = receive_pre_sumcheck(
        evaluation_input_x,
        batching_challenge_v,
        accumulated_result,
        op_queue_wire_commitments,
        t,
    )?;

    // --- joint sumcheck ---
    let alpha: Fr = t.challenge("Sumcheck:alpha");
    let num_mega_subrelations = RelationSet::<Fr>::total_subrelations(&mega_rels);
    // bb computes alpha^{K_H} by K_H sequential multiplications from FF(1), not a pow gadget.
    let mut alpha_kh = Fr::one();
    for _ in 0..num_mega_subrelations {
        alpha_kh *= &alpha;
    }
    let mega_alphas = alpha_powers(&alpha, num_mega_subrelations - 1);
    let trans_alphas = alpha_powers(&alpha, RelationSet::<Fr>::total_subrelations(&trans_rels) - 1);
    let gate_challenges: Vec<Fr> = t.dyadic_powers("Sumcheck:gate_challenge", JOINT_LOG_N);
    let mut libra_commitments: Vec<G1> = Vec::with_capacity(3);
    libra_commitments.push(t.receive("Libra:concatenation_commitment")?);
    let libra_total_sum: Fr = t.receive("Libra:Sum")?;
    let libra_challenge: Fr = t.challenge("Libra:Challenge");
    let target_sum = libra_total_sum * &libra_challenge;
    let mut challenge = Vec::with_capacity(JOINT_LOG_N);
    let mut round_commitments = Vec::with_capacity(JOINT_LOG_N);
    let mut round_evaluations: Vec<[Fr; 3]> = Vec::with_capacity(JOINT_LOG_N);
    let mut minicircuit = Vec::new();
    for round in 0..JOINT_LOG_N {
        round_commitments.push(t.receive::<G1>("Sumcheck:univariate_comm")?);
        let e0: Fr = t.receive("Sumcheck:univariate_eval_0")?;
        let e1: Fr = t.receive("Sumcheck:univariate_eval_1")?;
        round_evaluations.push([e0, e1, Fr::zero()]);
        let u: Fr = t.challenge("Sumcheck:u");
        challenge.push(u);
        if round == LOG_MINI_CIRCUIT_SIZE - 1 {
            minicircuit =
                t.receive_vec("Sumcheck:minicircuit_evaluations", NUM_MINICIRCUIT_EVALUATIONS)?;
        }
    }
    let mega_evals: Vec<Fr> = t.receive_vec("Sumcheck:evaluations", layout.num_all())?;
    let trans_full: Vec<Fr> =
        t.receive_vec("Sumcheck:evaluations_translator", FULL_CIRCUIT_ENTITIES.len())?;
    let trans_evals = complete_evaluations(&trans_full, &minicircuit, &challenge, advisor);

    // bb builds a fresh `GateSeparatorPolynomial(gate_challenges, joint_challenge)` for the FRV
    // calls, computing the partial evaluation after the receives.
    let mut final_partial_eval = Fr::one();
    for (round, u) in challenge.iter().enumerate() {
        final_partial_eval *= gate_separator_factor(u, &gate_challenges[round]);
    }

    let frv_mega = full_relation_value(
        &mega_rels,
        &mega_evals,
        &mega_oink.params,
        &final_partial_eval,
        &mega_alphas,
        Some(challenge.as_slice()),
    );
    let frv_trans = full_relation_value(
        &trans_rels,
        &trans_evals,
        &trans_params,
        &final_partial_eval,
        &trans_alphas,
        None,
    );
    let mut full_value = frv_mega + &(alpha_kh * &frv_trans);
    let libra_evaluation: Fr = t.receive("Libra:claimed_evaluation")?;
    libra_commitments.push(t.receive("Libra:grand_sum_commitment")?);
    libra_commitments.push(t.receive("Libra:quotient_commitment")?);
    full_value += libra_evaluation.clone() * &libra_challenge;
    // committed sumcheck: the first sum is checked here, the chain and the last value through the openings
    let first_round_sum = round_evaluations[0][0].clone() + &round_evaluations[0][1];
    let sumcheck_verified = first_round_sum == target_sum;
    for i in 1..JOINT_LOG_N {
        let chained = round_evaluations[i][0].clone() + &round_evaluations[i][1];
        round_evaluations[i - 1][2] = chained;
    }
    round_evaluations[JOINT_LOG_N - 1][2] = full_value;

    // --- joint PCS ---
    let concat_shift_evals =
        crate::translator::concat_shift_evaluations(&trans_evals, &challenge, advisor);
    let n_mega_unshifted = layout.num_unshifted();
    let trans_shifted_evals =
        PCS_SHIFTED.iter().map(|e| trans_evals[*e].clone()).chain(concat_shift_evals);
    let batcher = ClaimBatcher::<Bn254> {
        unshifted_comms: trans_unshifted
            .iter()
            .cloned()
            .chain(mega_oink.commitments.iter().cloned())
            .collect(),
        unshifted_evals: PCS_UNSHIFTED
            .iter()
            .map(|e| trans_evals[*e].clone())
            .chain(mega_evals[..n_mega_unshifted].iter().cloned())
            .collect(),
        shifted_comms: Layout::SHIFTED
            .iter()
            .map(|e| mega_oink.commitments[layout.idx(*e)].clone())
            .chain(trans_to_be_shifted)
            .collect(),
        shifted_evals: mega_evals[n_mega_unshifted..]
            .iter()
            .cloned()
            .chain(trans_shifted_evals)
            .collect(),
    };
    // bb `REPEATED_COMMITMENTS`: indices into [unshifted..., shifted...]
    let n_unshifted = batcher.unshifted_comms.len();
    let n_mega_shifted = layout.num_shifted();
    let mut repeated: Vec<(usize, usize)> = (0..PCS_TO_BE_SHIFTED.len())
        .map(|j| (2 + 1 + j, n_unshifted + n_mega_shifted + j))
        .collect();
    repeated.extend(
        Layout::SHIFTED
            .iter()
            .enumerate()
            .map(|(j, e)| (PCS_UNSHIFTED.len() + layout.idx(*e), n_unshifted + j)),
    );
    let shplemini = shplemini_verify::<Bn254>(
        &batcher,
        &challenge,
        &G1::GENERATOR,
        t,
        &repeated,
        &libra_commitments,
        &libra_evaluation,
        &round_commitments,
        &round_evaluations,
        advisor,
    )?;
    // Shplonk's Q, then the unshifted commitments in the batcher's order: the hiding kernel VK's
    // commitments follow the Translator's.
    let mut claim = shplemini.claim;
    let vk_terms = 1 + PCS_UNSHIFTED.len()..1 + PCS_UNSHIFTED.len() + Layout::NUM_PRECOMPUTED;
    debug_assert!(
        claim.commitments[vk_terms.clone()] == mega_oink.commitments[..Layout::NUM_PRECOMPUTED]
    );
    claim.commitments.drain(vk_terms.clone());
    let mut vk_scalars = [Fr::zero(); Layout::NUM_PRECOMPUTED];
    for (sum, scalar) in vk_scalars.iter_mut().zip(claim.scalars.drain(vk_terms)) {
        *sum = scalar;
    }
    let msm_size = claim.commitments.len() + 1;
    let kzg = kzg_reduce_verify_batch_opening_claim(claim, t, msm_size)?;
    Ok(JointVerification {
        kzg,
        vk_scalars,
        verified: sumcheck_verified && shplemini.consistency_checked,
    })
}
