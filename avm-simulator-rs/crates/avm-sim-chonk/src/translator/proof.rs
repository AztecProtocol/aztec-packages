//! The Translator's Oink (bb `TranslatorVerifier_::receive_pre_sumcheck`) and its relation
//! parameters.
//!
//! From bb-ref `src/goblin/translator/proof.rs`, verifier side only.
#![allow(clippy::clone_on_copy, clippy::op_ref)]

use alloc::vec::Vec;

use avm_sim_crypto::{Fq, Fr, G1};

use super::{FIXED_VK, FIXED_VK_HASH, NUM_OP_QUEUE_WIRES, split_fq_into_limbs};
use crate::VerifyError;
use crate::relations::RelationParams;
use crate::transcript::Transcript;

/// The concatenated range-constraint polynomials and the ordered ones, five of each.
const NUM_CONCATENATED: usize = 5;
const NUM_ORDERED: usize = 5;

/// A base-field value as the Translator's relations see it: its four 68-bit limbs and its value
/// modulo the scalar field.
fn five_limbs(v: &Fq) -> [Fr; 5] {
    let l = split_fq_into_limbs(v);
    [l[0], l[1], l[2], l[3], Fr::from_be_bytes_reduce(&v.to_be_bytes())]
}

/// bb `TranslatorVerifier_` relation parameters from the ECCVM's `x`, `v` and accumulated result.
fn translator_params(v: &Fq, x: &Fq, accumulated_result: &Fq) -> RelationParams<Fr> {
    let mut params = RelationParams { evaluation_input_x: five_limbs(x), ..Default::default() };
    let mut v_power = *v;
    for i in 0..4 {
        params.batching_challenge_v[i] = five_limbs(&v_power);
        v_power *= v;
    }
    params.accumulated_result = split_fq_into_limbs(accumulated_result);
    params
}

pub struct PreSumcheck {
    pub params: RelationParams<Fr>,
    /// bb `get_pcs_unshifted` / `get_pcs_to_be_shifted` in commitment form.
    pub unshifted: Vec<G1>,
    pub to_be_shifted: Vec<G1>,
}

pub fn receive_pre_sumcheck(
    evaluation_input_x: &Fq,
    batching_challenge_v: &Fq,
    accumulated_result: &Fq,
    op_queue_wire_commitments: &[G1; NUM_OP_QUEUE_WIRES],
    t: &mut Transcript,
) -> Result<PreSumcheck, VerifyError> {
    t.add_to_hash_buffer("vk_hash", &FIXED_VK_HASH);
    // bb computes the translation-data relation parameters right after the vk hash, before any
    // commitment is received; beta/gamma are filled in after their challenges.
    let mut params =
        translator_params(batching_challenge_v, evaluation_input_x, accumulated_result);
    let masking: G1 = t.receive("Gemini:masking_poly_comm")?;
    let concatenated: Vec<G1> = t.receive_vec("CONCATENATED", NUM_CONCATENATED)?;
    let ordered: Vec<G1> = t.receive_vec("ORDERED_RANGE_CONSTRAINTS", NUM_ORDERED)?;
    params.beta = t.challenge("beta");
    params.gamma = t.challenge("gamma");
    let z_perm: G1 = t.receive("Z_PERM")?;
    let opq = op_queue_wire_commitments;
    let unshifted = [masking, FIXED_VK, opq[0], opq[1], opq[2], opq[3]]
        .into_iter()
        .chain(ordered.iter().cloned())
        .chain([z_perm])
        .chain(concatenated.iter().cloned())
        .collect();
    let to_be_shifted = [opq[1], opq[2], opq[3]]
        .into_iter()
        .chain(ordered.iter().cloned())
        .chain([z_perm])
        .chain(concatenated.iter().cloned())
        .collect();
    Ok(PreSumcheck { params, unshifted, to_be_shifted })
}
