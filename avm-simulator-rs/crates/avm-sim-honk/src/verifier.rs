//! Verification of a Keccak rollup proof (bb `UltraVerifier_<UltraKeccakFlavor, RollupIO>::verify_proof`)
//! up to its pairing check, without the IPA check.

use alloc::vec::Vec;

use avm_sim_chonk::codec::Transcriptable;
use avm_sim_chonk::group::{GroupLike, KzgPairingCheck, PairingPoints};
use avm_sim_chonk::oink::compute_public_input_delta;
use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fq, Fr, G1, Point};

use crate::VerifyError;
use crate::codec::Word;
use crate::flavor::{
    Ent, IPA_PROOF_LENGTH, NUM_PRECOMPUTED, NUM_SUBRELATIONS, NUM_UNSHIFTED, ROLLUP_IO_SIZE,
    rollup_proof_length,
};
use crate::pcs::shplemini_verify;
use crate::relations::RelationParams;
use crate::sumcheck::verify_sumcheck;
use crate::transcript::Transcript;
use crate::vk::HonkVk;

/// The IPA opening claim a rollup proof defers (bb `OpeningClaim<curve::Grumpkin>`): Grumpkin's
/// commitment opens at the challenge to the evaluation, both in Grumpkin's scalar field, BN254's
/// base field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IpaClaim {
    pub challenge: Fq,
    pub evaluation: Fq,
    pub commitment: Point,
    /// The claim as the public inputs carry it: the challenge and the evaluation as two limbs each
    /// (split at bit 136), then the commitment's coordinates.
    pub fields: [Fr; 6],
}

/// bb `RollupIO::reconstruct_from_public`: the last [`ROLLUP_IO_SIZE`] public inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RollupIo {
    /// The pairing check the circuit's own recursive verifications deferred.
    pub pairing_points: PairingPoints,
    pub ipa_claim: IpaClaim,
}

impl RollupIo {
    pub fn from_public_inputs(io: &[Fr; ROLLUP_IO_SIZE]) -> Result<RollupIo, VerifyError> {
        let p0 = G1::from_fields(&io[0..4])?;
        let p1 = G1::from_fields(&io[4..8])?;
        if p0.is_infinity() != p1.is_infinity() {
            return Err(VerifyError::Rejected("public inputs' pairing points are mixed-infinity"));
        }
        let mut fields = [Fr::ZERO; 6];
        fields.copy_from_slice(&io[8..]);
        Ok(RollupIo {
            pairing_points: PairingPoints { p0, p1 },
            ipa_claim: IpaClaim {
                challenge: Fq::from_fields(&fields[0..2])?,
                evaluation: Fq::from_fields(&fields[2..4])?,
                commitment: Point::from_fields(&fields[4..6])?,
                fields,
            },
        })
    }
}

/// What a proof reduces to.
#[derive(Clone, Debug, PartialEq)]
pub struct Reduced {
    pub vk_hash: Fr,
    /// The circuit's public inputs, without RollupIO's.
    pub public_inputs: Vec<Fr>,
    pub rollup_io: RollupIo,
    /// The pairing check left: the public inputs' pairing points aggregated with the proof's.
    pub pairing_points: PairingPoints,
    /// The IPA proof of [`RollupIo::ipa_claim`], not read.
    pub ipa_proof: Vec<Word>,
}

/// bb `UltraVerifier_::verify_proof` up to the pairing check and without the IPA check:
/// `proof` (RollupIO's public inputs, the Honk proof and the IPA proof, as bb's `proof` file) of a
/// circuit with the public inputs `public_inputs` (bb's `public_inputs` file) against `vk`.
///
/// The public inputs' pairing points `(A0, A1)` and the proof's `(P0, P1)` are aggregated into
/// `(A0 + s·P0, A1 + s·P1)` with a challenge `s` drawn after the proof's last element, so that
/// `s·P0` joins the MSM computing `P0`. bb's native verifier draws `s` at random.
pub fn reduce(
    vk: &HonkVk,
    public_inputs: &[Word],
    proof: &[Word],
    advisor: &dyn Advisor,
) -> Result<Reduced, VerifyError> {
    let log_n = vk.vk.log_circuit_size as usize;
    if proof.len() != rollup_proof_length(log_n) {
        return Err(VerifyError::Malformed("proof length does not match the VK's circuit size"));
    }
    let num_public_inputs = public_inputs.len() + ROLLUP_IO_SIZE;
    if vk.vk.num_public_inputs != num_public_inputs as u64 {
        return Err(VerifyError::Rejected("number of public inputs differs from the VK's"));
    }
    let (honk_proof, ipa_proof) = proof.split_at(proof.len() - IPA_PROOF_LENGTH);

    // Oink (bb `OinkVerifier::verify`).
    let mut t = Transcript::new();
    t.add_fr("vk_hash", &vk.hash);
    t.load(public_inputs)?;
    let mut all_public_inputs = t.receive_frs("public_input", public_inputs.len())?;
    t.load(honk_proof)?;
    let io_fields = t.receive_frs("public_input", ROLLUP_IO_SIZE)?;
    let rollup_io = RollupIo::from_public_inputs(&core::array::from_fn(|i| io_fields[i]))?;
    all_public_inputs.extend(io_fields);

    let mut comms = [G1::INFINITY; NUM_UNSHIFTED];
    comms[..NUM_PRECOMPUTED].copy_from_slice(&vk.vk.comms);
    let mut receive = |t: &mut Transcript, e: Ent| -> Result<(), VerifyError> {
        comms[e as usize] = t.receive_g1("commitment")?;
        Ok(())
    };
    receive(&mut t, Ent::w_l)?;
    receive(&mut t, Ent::w_r)?;
    receive(&mut t, Ent::w_o)?;
    let [eta, rom_logup_gamma] = t.challenges(["eta", "rom_logup_gamma"]);
    receive(&mut t, Ent::lookup_read_counts)?;
    receive(&mut t, Ent::lookup_read_tags)?;
    receive(&mut t, Ent::w_4)?;
    let [beta, gamma] = t.challenges(["beta", "gamma"]);
    receive(&mut t, Ent::lookup_inverses)?;
    receive(&mut t, Ent::z_perm)?;
    let public_input_delta = compute_public_input_delta(
        &all_public_inputs,
        &beta,
        &gamma,
        &Fr::from_u64(vk.vk.pub_inputs_offset),
        advisor,
    );
    let eta_two = eta * eta;
    let params = RelationParams {
        eta,
        eta_two,
        eta_three: eta_two * eta,
        rom_logup_gamma,
        beta,
        gamma,
        public_input_delta,
    };
    let alpha = t.challenge("alpha");

    // Sumcheck.
    let gate_challenges = t.dyadic_powers("Sumcheck:gate_challenge", log_n);
    let mut alphas = [Fr::ONE; NUM_SUBRELATIONS];
    for i in 1..NUM_SUBRELATIONS {
        alphas[i] = alphas[i - 1] * alpha;
    }
    let sumcheck = verify_sumcheck(&mut t, log_n, &params, &alphas, &gate_challenges, advisor)?;
    if !sumcheck.verified {
        return Err(VerifyError::Rejected("sumcheck"));
    }

    // Shplemini and KZG.
    let claim =
        shplemini_verify(&mut t, &comms, &sumcheck.evaluations, &sumcheck.challenge, advisor)?;
    if claim.quotient.is_infinity() {
        return Err(VerifyError::Rejected("KZG quotient at infinity"));
    }
    t.enforce_fully_consumed()?;

    let separator = t.challenge("pairing_point_separator");
    let pi_points = rollup_io.pairing_points;
    let mut commitments = claim.commitments;
    let mut scalars: Vec<Fr> = claim.scalars.iter().map(|s| *s * separator).collect();
    commitments.push(pi_points.p0);
    scalars.push(Fr::ONE);
    let pairing_points = PairingPoints {
        p0: G1::batch_mul(&commitments, &scalars, advisor),
        p1: G1::batch_mul(&[pi_points.p1, claim.quotient], &[Fr::ONE, -separator], advisor),
    };

    all_public_inputs.truncate(public_inputs.len());
    Ok(Reduced {
        vk_hash: vk.hash,
        public_inputs: all_public_inputs,
        rollup_io,
        pairing_points,
        ipa_proof: ipa_proof.to_vec(),
    })
}

/// [`reduce`], then the pairing check.
pub fn verify(
    vk: &HonkVk,
    public_inputs: &[Word],
    proof: &[Word],
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<Reduced, VerifyError> {
    let reduced = reduce(vk, public_inputs, proof, advisor)?;
    if !reduced.pairing_points.check(pairing) {
        return Err(VerifyError::Rejected("pairing"));
    }
    Ok(reduced)
}
