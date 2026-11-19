//! Chonk verification (bb `ChonkVerifier<false>`): the hiding kernel's Oink, its IO consistency,
//! the merge, the ECCVM and the joint MegaZK + Translator proof, each reduced to a pairing check;
//! the TripleIPA claim the ECCVM reduces to is returned, not checked.
//!
//! From bb-ref `src/chonk/verifier.rs` (`chonk_verify` without `triple_ipa_verify`).

use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fr, G1};

use crate::VerifyError;
use crate::claim::TripleIpaClaim;
use crate::codec::Transcriptable;
use crate::eccvm::verifier::eccvm_verify;
use crate::flavor::{Ent, Layout};
use crate::group::{Grumpkin, KzgPairingCheck, PairingPoints};
use crate::joint::joint_verify;
use crate::merge::{MergeInputs, merge_verify};
use crate::oink::verify_oink;
use crate::proof::{ChonkProof, fields_from_bytes, mega_zk_oink_length_without_public_inputs};
use crate::transcript::Transcript;
use crate::vk::Vk;

/// bb `HidingKernelIO::PUBLIC_INPUTS_SIZE`: pairing points, the kernel return data commitment and
/// the four merged op-queue table commitments.
pub const HIDING_KERNEL_PUBLIC_INPUTS_SIZE: usize = 8 + 4 + 4 * 4;

/// The hiding kernel's VK and its hash, which binds every proof's transcript. Hashing a VK once
/// serves every proof verified against it.
#[derive(Clone, Debug, PartialEq)]
pub struct HidingVk {
    pub vk: Vk,
    pub hash: Fr,
}

impl HidingVk {
    pub fn new(vk: Vk) -> HidingVk {
        let hash = vk.hash();
        HidingVk { vk, hash }
    }

    /// From bb's `vk` file: every field element as 32 big-endian bytes.
    pub fn from_bytes(bytes: &[u8]) -> Result<HidingVk, VerifyError> {
        let fields = fields_from_bytes(bytes)?;
        Ok(HidingVk::new(Vk::from_fields(&fields, Layout::NUM_PRECOMPUTED)?))
    }
}

/// bb `HidingKernelIO::reconstruct_from_public` (the trailing public inputs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HidingKernelIo {
    pub pairing_points: PairingPoints,
    pub kernel_return_data: G1,
    pub ecc_op_tables: [G1; 4],
}

impl HidingKernelIo {
    /// From the last [`HIDING_KERNEL_PUBLIC_INPUTS_SIZE`] public inputs.
    pub fn from_public_inputs(public_inputs: &[Fr]) -> Result<HidingKernelIo, VerifyError> {
        let tail = public_inputs
            .len()
            .checked_sub(HIDING_KERNEL_PUBLIC_INPUTS_SIZE)
            .map(|start| &public_inputs[start..])
            .ok_or(VerifyError::Malformed("public inputs too few for HidingKernelIO"))?;
        let point = |i: usize| G1::from_fields(&tail[i..i + G1::NUM_FIELDS]);
        Ok(HidingKernelIo {
            pairing_points: PairingPoints { p0: point(0)?, p1: point(4)? },
            kernel_return_data: point(8)?,
            ecc_op_tables: [point(12)?, point(16)?, point(20)?, point(24)?],
        })
    }
}

/// The TripleIPA claim and the proof's TripleIPA segment, for whoever checks or accumulates it.
#[derive(Clone, Debug, PartialEq)]
pub struct DeferredTripleIpa {
    pub claim: TripleIpaClaim<Grumpkin>,
    pub proof: Vec<Fr>,
}

/// What a proof reduces to.
#[derive(Clone, Debug, PartialEq)]
pub struct Reduced {
    pub vk_hash: Fr,
    /// The kernel's output: the public inputs without the last [`HIDING_KERNEL_PUBLIC_INPUTS_SIZE`].
    pub public_inputs: Vec<Fr>,
    pub hiding_kernel_io: HidingKernelIo,
    /// What is left to check with pairings: the pairs of the hiding kernel's public inputs, of the
    /// merge and of the joint proof.
    pub pairing_points: [PairingPoints; 3],
    pub triple_ipa: DeferredTripleIpa,
}

/// bb `ChonkVerifier<false>::verify` up to the pairing checks and without the TripleIPA check:
/// `proof` against the hiding kernel's VK.
pub fn reduce(vk: &HidingVk, proof: &[Fr], advisor: &dyn Advisor) -> Result<Reduced, VerifyError> {
    let proof = ChonkProof::from_fields(proof)?;
    let num_public_inputs =
        proof.hiding_oink_proof.len() - mega_zk_oink_length_without_public_inputs();
    let mut t = Transcript::from_proof(proof.hiding_oink_proof);
    let oink = verify_oink(&vk.vk, &vk.hash, &mut t, num_public_inputs, advisor)?;
    let io = HidingKernelIo::from_public_inputs(&oink.public_inputs)?;
    if oink.commitments[Layout.idx(Ent::kernel_calldata)] != io.kernel_return_data {
        return Err(VerifyError::Rejected("databus consistency"));
    }
    let ecc_op_wires =
        [Ent::ecc_op_wire_1, Ent::ecc_op_wire_2, Ent::ecc_op_wire_3, Ent::ecc_op_wire_4]
            .map(|e| oink.commitments[Layout.idx(e)]);

    t.load_proof(proof.merge_proof)?;
    let merge = merge_verify(
        &MergeInputs { t_commitments: ecc_op_wires, t_prev_commitments: io.ecc_op_tables },
        &mut t,
        advisor,
    )?;
    if !merge.ok {
        return Err(VerifyError::Rejected("merge"));
    }

    t.load_proof(proof.eccvm_proof)?;
    let eccvm = eccvm_verify(&mut t, advisor)?;
    if !eccvm.ok {
        return Err(VerifyError::Rejected("ECCVM"));
    }

    let joint = joint_verify(
        &oink,
        proof.joint_proof,
        &eccvm.evaluation_challenge_x,
        &eccvm.batching_challenge_v,
        &eccvm.accumulated_result,
        &merge.merged_commitments,
        &mut t,
        advisor,
    )?;
    if !joint.verified {
        return Err(VerifyError::Rejected("joint sumcheck"));
    }
    t.enforce_proof_fully_consumed()?;

    let mut public_inputs = oink.public_inputs;
    public_inputs.truncate(public_inputs.len() - HIDING_KERNEL_PUBLIC_INPUTS_SIZE);
    Ok(Reduced {
        vk_hash: vk.hash,
        public_inputs,
        hiding_kernel_io: io,
        pairing_points: [io.pairing_points, merge.pairing_points, joint.pairing_points],
        triple_ipa: DeferredTripleIpa {
            claim: eccvm.triple_ipa_claim,
            proof: proof.ipa_proof.to_vec(),
        },
    })
}

/// [`reduce`], then the pairing checks.
pub fn verify(
    vk: &HidingVk,
    proof: &[Fr],
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<Reduced, VerifyError> {
    let reduced = reduce(vk, proof, advisor)?;
    const STEPS: [&str; 3] = ["hiding kernel pairing points", "merge pairing", "joint pairing"];
    for (points, step) in reduced.pairing_points.iter().zip(STEPS) {
        if !points.check(pairing) {
            return Err(VerifyError::Rejected(step));
        }
    }
    Ok(reduced)
}
