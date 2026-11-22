//! Chonk verification (bb `ChonkVerifier<false>`): the hiding kernel's Oink, its IO consistency,
//! the merge, the ECCVM and the joint MegaZK + Translator proof, each reduced to a pairing check,
//! the three aggregated into one; the TripleIPA claim the ECCVM reduces to is returned, for
//! `avm-sim-ipa` to check.
//!
//! From bb-ref `src/chonk/verifier.rs` (`chonk_verify` without `triple_ipa_verify`).

use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fr, G1};

use crate::VerifyError;
use crate::claim::{TripleIpaClaim, TripleIpaTerms};
use crate::codec::Transcriptable;
use crate::eccvm::verifier::{EccvmVerifierOutput, eccvm_verify, eccvm_verify_deferred};
use crate::field::fr_hex;
use crate::flavor::{Ent, Layout};
use crate::group::{GroupLike, Grumpkin, KzgPairingCheck, PairingPoints};
use crate::joint::joint_verify;
use crate::merge::{MergeInputs, merge_verify};
use crate::oink::verify_oink;
use crate::proof::{ChonkProof, fields_from_bytes, mega_zk_oink_length_without_public_inputs};
use crate::transcript::{Oracle, Transcript};
use crate::vk::Vk;

/// bb `HidingKernelIO::PUBLIC_INPUTS_SIZE`: pairing points, the kernel return data commitment and
/// the four merged op-queue table commitments.
pub const HIDING_KERNEL_PUBLIC_INPUTS_SIZE: usize = 8 + 4 + 4 * 4;

/// The hiding kernel's VKs as bb's `vk` files, compiled in with their hashes: the kernel of
/// private-only transactions and the kernel of transactions with public calls, which every Chonk
/// proof of its kind ends with, whatever the app circuits before it (copies of the committed test
/// vectors' `vk`, from bb at [`crate::BB_COMMIT`]).
pub const EMBEDDED_VKS: [(&[u8], Fr); 2] = [
    (
        include_bytes!("../vks/private-only"),
        fr_hex("0x15d84b93ab1f848427957fa2926e131dc36c27c470da14af6e1cad014900625f"),
    ),
    (
        include_bytes!("../vks/public"),
        fr_hex("0x0d025486a6b38c76d6065750c894ee826b92d0c874f7ab79275c9037792abac7"),
    ),
];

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

    /// From bb's `vk` file: every field element as 32 big-endian bytes. A VK of
    /// [`EMBEDDED_VKS`] takes its hash from there, without hashing (40 Poseidon2 permutations).
    pub fn from_bytes(bytes: &[u8]) -> Result<HidingVk, VerifyError> {
        let fields = fields_from_bytes(bytes)?;
        let vk = Vk::from_fields(&fields, Layout::NUM_PRECOMPUTED)?;
        Ok(match EMBEDDED_VKS.iter().find(|(embedded, _)| *embedded == bytes) {
            Some((_, hash)) => HidingVk { vk, hash: *hash },
            None => HidingVk::new(vk),
        })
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
/// The claim is a [`TripleIpaClaim`], or its [`TripleIpaTerms`] from [`reduce_deferred`].
#[derive(Clone, Debug, PartialEq)]
pub struct DeferredTripleIpa<Claim = TripleIpaClaim<Grumpkin>> {
    pub claim: Claim,
    pub proof: Vec<Fr>,
}

/// The pairing check a proof reduces to, as the terms of its two MSMs. The pairing points of the
/// hiding kernel's public inputs `(A0, A1)`, of the merge's KZG opening `(M0, M1)` and of the joint
/// proof's `(J0, J1)` are aggregated into `(A0 + s·M0 + s²·J0, A1 + s·M1 + s²·J1)`, where `s` is a
/// challenge drawn after the proof's last element (bb's native verifier checks the three pairs
/// separately); the scalars below include `s` and `s²`.
#[derive(Clone, Debug, PartialEq)]
pub struct PairingTerms {
    /// The scalars of the hiding kernel VK's commitments, in VK order.
    pub vk_scalars: [Fr; Layout::NUM_PRECOMPUTED],
    /// The scalar of the generator `[1]`.
    pub generator_scalar: Fr,
    /// The proof's own points of the first MSM and their scalars.
    pub points: Vec<G1>,
    pub scalars: Vec<Fr>,
    /// The second MSM: `A1 - s·[W_merge] - s²·[W_joint]`.
    pub p1_points: [G1; 3],
    pub p1_scalars: [Fr; 3],
    /// The challenge `s`, which binds the proof's whole transcript.
    pub binding: Fr,
}

/// What a proof reduces to.
#[derive(Clone, Debug, PartialEq)]
pub struct Reduced<Claim = TripleIpaClaim<Grumpkin>> {
    pub vk_hash: Fr,
    /// The kernel's output: the public inputs without the last [`HIDING_KERNEL_PUBLIC_INPUTS_SIZE`].
    pub public_inputs: Vec<Fr>,
    pub hiding_kernel_io: HidingKernelIo,
    /// What is left to check with a pairing ([`pairing_points`]).
    pub pairing_terms: PairingTerms,
    pub triple_ipa: DeferredTripleIpa<Claim>,
}

/// bb `ChonkVerifier<false>::verify` up to the pairing checks and without the TripleIPA check:
/// `proof` against the hiding kernel's VK, its transcript derived with `oracle`.
pub fn reduce(
    vk: &HidingVk,
    proof: &[Fr],
    oracle: Oracle,
    advisor: &dyn Advisor,
) -> Result<Reduced, VerifyError> {
    reduce_with(vk, proof, oracle, advisor, eccvm_verify)
}

/// [`reduce`] with the TripleIPA claim's commitments left as their terms
/// ([`eccvm_verify_deferred`]): the ECCVM's MSMs are left to the caller.
pub fn reduce_deferred(
    vk: &HidingVk,
    proof: &[Fr],
    oracle: Oracle,
    advisor: &dyn Advisor,
) -> Result<Reduced<TripleIpaTerms>, VerifyError> {
    reduce_with(vk, proof, oracle, advisor, eccvm_verify_deferred)
}

/// [`reduce`] with `eccvm` for the ECCVM's reduction to its TripleIPA claim.
fn reduce_with<Claim>(
    vk: &HidingVk,
    proof: &[Fr],
    oracle: Oracle,
    advisor: &dyn Advisor,
    eccvm: impl FnOnce(&mut Transcript, &dyn Advisor) -> Result<EccvmVerifierOutput<Claim>, VerifyError>,
) -> Result<Reduced<Claim>, VerifyError> {
    let proof = ChonkProof::from_fields(proof)?;
    let num_public_inputs =
        proof.hiding_oink_proof.len() - mega_zk_oink_length_without_public_inputs();
    let mut t = Transcript::from_proof(proof.hiding_oink_proof, oracle);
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
    let eccvm = eccvm(&mut t, advisor)?;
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

    let s: Fr = t.challenge("pairing_point_separator");
    let s_squared = s * s;
    let (merge, joint_kzg) = (merge.kzg, joint.kzg);
    let mut points = Vec::with_capacity(1 + merge.points.len() + joint_kzg.points.len());
    let mut scalars = Vec::with_capacity(points.capacity());
    points.push(io.pairing_points.p0);
    scalars.push(Fr::ONE);
    points.extend_from_slice(&merge.points);
    scalars.extend(merge.scalars.iter().map(|scalar| *scalar * s));
    points.extend_from_slice(&joint_kzg.points);
    scalars.extend(joint_kzg.scalars.iter().map(|scalar| *scalar * s_squared));
    let pairing_terms = PairingTerms {
        vk_scalars: joint.vk_scalars.map(|scalar| scalar * s_squared),
        generator_scalar: merge.generator_scalar * s + joint_kzg.generator_scalar * s_squared,
        points,
        scalars,
        p1_points: [io.pairing_points.p1, merge.quotient, joint_kzg.quotient],
        p1_scalars: [Fr::ONE, -s, -s_squared],
        binding: s,
    };

    let mut public_inputs = oink.public_inputs;
    public_inputs.truncate(public_inputs.len() - HIDING_KERNEL_PUBLIC_INPUTS_SIZE);
    Ok(Reduced {
        vk_hash: vk.hash,
        public_inputs,
        hiding_kernel_io: io,
        pairing_terms,
        triple_ipa: DeferredTripleIpa {
            claim: eccvm.triple_ipa_claim,
            proof: proof.ipa_proof.to_vec(),
        },
    })
}

/// The pairing points of proofs reduced against their VKs: `Σ c_i·(P0_i, P1_i)`, with `c_0 = 1`
/// and 127-bit `c_i` from a transcript of every proof's binding challenge, each point one MSM. The
/// proofs share the MSM's doublings, and the proofs of one VK share its commitments' terms, as all
/// share the generator's. One pairing check of the result stands for the checks of all the proofs.
/// The coefficients' transcript is derived with `oracle`.
pub fn pairing_points(
    proofs: &[(&HidingVk, &PairingTerms)],
    oracle: Oracle,
    advisor: &dyn Advisor,
) -> PairingPoints {
    let mut coefficients = alloc::vec![Fr::ONE];
    if proofs.len() > 1 {
        let mut t = Transcript::new(oracle);
        for (_, terms) in proofs {
            t.add_to_hash_buffer("binding", &terms.binding);
        }
        let labels = alloc::vec!["batch_coefficient"; proofs.len() - 1];
        coefficients.extend(t.short_challenges::<Fr>(&labels));
    }
    let own_terms: usize = proofs.iter().map(|(_, terms)| terms.points.len()).sum();
    let mut points = Vec::with_capacity(own_terms + proofs.len() * Layout::NUM_PRECOMPUTED + 1);
    let mut scalars = Vec::with_capacity(points.capacity());
    let mut p1_points = Vec::with_capacity(3 * proofs.len());
    let mut p1_scalars = Vec::with_capacity(3 * proofs.len());
    let mut vks: Vec<(&HidingVk, [Fr; Layout::NUM_PRECOMPUTED])> = Vec::new();
    let mut generator_scalar = Fr::ZERO;
    for ((vk, terms), c) in proofs.iter().zip(&coefficients) {
        let slot = match vks.iter().position(|(v, _)| v.hash == vk.hash) {
            Some(slot) => slot,
            None => {
                vks.push((vk, [Fr::ZERO; Layout::NUM_PRECOMPUTED]));
                vks.len() - 1
            }
        };
        for (sum, scalar) in vks[slot].1.iter_mut().zip(&terms.vk_scalars) {
            *sum += *c * scalar;
        }
        generator_scalar += *c * terms.generator_scalar;
        points.extend_from_slice(&terms.points);
        scalars.extend(terms.scalars.iter().map(|scalar| *c * scalar));
        p1_points.extend_from_slice(&terms.p1_points);
        p1_scalars.extend(terms.p1_scalars.iter().map(|scalar| *c * scalar));
    }
    for (vk, sums) in &vks {
        points.extend_from_slice(&vk.vk.comms);
        scalars.extend_from_slice(sums);
    }
    points.push(G1::GENERATOR);
    scalars.push(generator_scalar);
    PairingPoints {
        p0: G1::batch_mul(&points, &scalars, advisor),
        p1: G1::batch_mul(&p1_points, &p1_scalars, advisor),
    }
}

/// [`reduce`], then the pairing check.
pub fn verify(
    vk: &HidingVk,
    proof: &[Fr],
    oracle: Oracle,
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<Reduced, VerifyError> {
    let reduced = reduce(vk, proof, oracle, advisor)?;
    if !pairing_points(&[(vk, &reduced.pairing_terms)], oracle, advisor).check(pairing) {
        return Err(VerifyError::Rejected("pairing"));
    }
    Ok(reduced)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_vks_hash_to_their_hashes() {
        for (bytes, hash) in EMBEDDED_VKS {
            let fields = fields_from_bytes(bytes).unwrap_or_default();
            let vk = Vk::from_fields(&fields, Layout::NUM_PRECOMPUTED);
            assert_eq!(vk.map(|vk| vk.hash()), Ok(hash));
        }
    }
}
