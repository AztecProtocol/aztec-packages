//! Oink verifier (bb `ultra_honk/oink_verifier.cpp`) for MegaZK: binds the VK, reads the public
//! inputs and the witness commitments, samples the relation-parameter challenges.
//!
//! From bb-ref `src/honk/oink.rs`, for the hiding kernel's flavor only.
#![allow(clippy::clone_on_copy, clippy::op_ref)]

use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fr, G1};

use crate::VerifyError;
use crate::field::FieldLike;
use crate::flavor::{BUS_SPECS, Ent, Layout};
use crate::relations::RelationParams;
use crate::transcript::Transcript;
use crate::vk::Vk;

/// bb `PERMUTATION_ARGUMENT_VALUE_SEPARATOR`: the column separator in sigma/id polynomials.
pub const PERMUTATION_ARGUMENT_VALUE_SEPARATOR: u64 = 1 << 28;

pub struct OinkOutput {
    pub public_inputs: Vec<Fr>,
    /// Commitments to all unshifted entities in layout order (precomputed from the VK, witness from
    /// the proof).
    pub commitments: Vec<G1>,
    pub params: RelationParams<Fr>,
}

/// bb `honk/library/grand_product_delta.hpp`.
pub fn compute_public_input_delta<F: FieldLike>(
    public_inputs: &[F],
    beta: &F,
    gamma: &F,
    offset: &F,
    advisor: &dyn Advisor,
) -> F {
    let separator = F::from_u64(PERMUTATION_ARGUMENT_VALUE_SEPARATOR);
    let mut numerator = F::one();
    let mut denominator = F::one();
    let mut numerator_acc = gamma.clone() + &(beta.clone() * &(separator + offset));
    let mut denominator_acc = gamma.clone() - &(beta.clone() * &(offset.clone() + &F::one()));
    for (i, x) in public_inputs.iter().enumerate() {
        numerator *= &(numerator_acc.clone() + x);
        denominator *= &(denominator_acc.clone() + x);
        if i + 1 < public_inputs.len() {
            numerator_acc += beta;
            denominator_acc -= beta;
        }
    }
    numerator.div(&denominator, advisor)
}

/// bb `OinkVerifier::verify` for the hiding kernel, whose MegaZK flavor has no lookup or memory
/// relation and one databus column; the alpha challenge is drawn later, by the joint sumcheck.
pub fn verify_oink(
    vk: &Vk,
    vk_hash: &Fr,
    t: &mut Transcript,
    num_public_inputs: usize,
    advisor: &dyn Advisor,
) -> Result<OinkOutput, VerifyError> {
    let layout = Layout;
    t.add_to_hash_buffer("vk_hash", vk_hash);
    if vk.num_public_inputs != Fr::from_u64(num_public_inputs as u64) {
        return Err(VerifyError::Rejected("number of public inputs differs from the VK's"));
    }
    if vk.comms.len() != Layout::NUM_PRECOMPUTED {
        return Err(VerifyError::Malformed("VK commitment count does not match the flavor"));
    }

    let public_inputs: Vec<Fr> = t.receive_vec("public_input", num_public_inputs)?;

    let mut comms = [G1::INFINITY; Layout::NUM_UNSHIFTED];
    comms[..Layout::NUM_PRECOMPUTED].copy_from_slice(&vk.comms);
    let recv = |t: &mut Transcript, comms: &mut [G1], e: Ent| -> Result<(), VerifyError> {
        comms[layout.idx(e)] = t.receive("commitment")?;
        Ok(())
    };

    recv(t, &mut comms, Ent::w_l)?;
    recv(t, &mut comms, Ent::w_r)?;
    recv(t, &mut comms, Ent::w_o)?;
    for e in [Ent::ecc_op_wire_1, Ent::ecc_op_wire_2, Ent::ecc_op_wire_3, Ent::ecc_op_wire_4] {
        recv(t, &mut comms, e)?;
    }
    for b in &BUS_SPECS {
        recv(t, &mut comms, b.value)?;
        recv(t, &mut comms, b.read_counts)?;
    }
    recv(t, &mut comms, Ent::w_4)?;

    let c: Vec<Fr> = t.challenges(&["beta", "gamma"]);
    let mut params = RelationParams::<Fr> { beta: c[0], gamma: c[1], ..Default::default() };
    for b in &BUS_SPECS {
        recv(t, &mut comms, b.inverses)?;
    }

    params.public_input_delta = compute_public_input_delta(
        &public_inputs,
        &params.beta,
        &params.gamma,
        &vk.pub_inputs_offset,
        advisor,
    );
    recv(t, &mut comms, Ent::z_perm)?;

    Ok(OinkOutput { public_inputs, commitments: comms.to_vec(), params })
}
