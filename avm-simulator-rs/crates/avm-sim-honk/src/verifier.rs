//! Verification of a Keccak rollup proof (bb `UltraVerifier_<UltraKeccakFlavor, RollupIO>::verify_proof`)
//! up to its pairing check, without the IPA check.

use alloc::vec::Vec;

use avm_sim_chonk::codec::Transcriptable;
use avm_sim_chonk::field::FieldLike;
use avm_sim_chonk::group::{KzgPairingCheck, PairingPoints};
use avm_sim_chonk::oink::PERMUTATION_ARGUMENT_VALUE_SEPARATOR;
use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::msm::msm_unmerged;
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

/// The pairing check a proof reduces to, as the terms of its two MSMs. The public inputs' pairing
/// points `(A0, A1)` and the proof's KZG pairing points `(P0, P1)` are aggregated into
/// `(A0 + s·P0, A1 + s·P1)`, where `s` is a challenge drawn after the proof's last element (bb's
/// native verifier draws it at random); the scalars below include `s`.
#[derive(Clone, Debug, PartialEq)]
pub struct PairingTerms {
    /// The scalars of the VK's commitments, in VK order.
    pub vk_scalars: [Fr; NUM_PRECOMPUTED],
    /// The scalar of the generator `[1]`.
    pub generator_scalar: Fr,
    /// The proof's own points of the first MSM (`A0`, Shplonk's `Q`, the witness commitments,
    /// Gemini's folds and KZG's `W`) and their scalars.
    pub points: Vec<G1>,
    pub scalars: Vec<Fr>,
    /// The second MSM: `A1 - s·W`.
    pub p1_points: [G1; 2],
    pub p1_scalars: [Fr; 2],
    /// The challenge `s`, which binds the proof's whole transcript.
    pub binding: Fr,
}

/// bb `compute_public_input_delta`: the public inputs' contribution to the permutation argument,
/// `Π_i (γ + x_i + β·(SEPARATOR + offset + i)) / Π_i (γ + x_i - β·(offset + 1 + i))`.
///
/// The terms' `β·i` parts advance by `STRIDE·β` once per `STRIDE` inputs, and in between by
/// `k·β` (`k < STRIDE`), added unreduced into the multiplication with `x_i`: a sum of three values
/// below `p` fits the multiplication's operands, so most inputs take no modular addition.
fn public_input_delta(
    public_inputs: &[Fr],
    beta: Fr,
    gamma: Fr,
    offset: Fr,
    advisor: &dyn Advisor,
) -> Fr {
    const STRIDE: usize = 4;
    let mut steps = [Fr::ZERO; STRIDE];
    for k in 1..STRIDE {
        steps[k] = steps[k - 1] + beta;
    }
    let stride = steps[STRIDE - 1] + beta;
    let negated_steps = steps.map(|step| -step);
    let mut numerator = Fr::ONE;
    let mut denominator = Fr::ONE;
    let mut numerator_base =
        gamma + beta * (Fr::from_u64(PERMUTATION_ARGUMENT_VALUE_SEPARATOR) + offset);
    let mut denominator_base = gamma - beta * (offset + Fr::ONE);
    for chunk in public_inputs.chunks(STRIDE) {
        for ((x, step), negated_step) in chunk.iter().zip(&steps).zip(&negated_steps) {
            // Most public inputs are zero padding.
            if x.is_zero() {
                numerator = numerator.mul_sum(numerator_base, *step);
                denominator = denominator.mul_sum(denominator_base, *negated_step);
            } else {
                numerator = numerator.mul_sum3(numerator_base, *step, *x);
                denominator = denominator.mul_sum3(denominator_base, *negated_step, *x);
            }
        }
        numerator_base += stride;
        denominator_base -= stride;
    }
    numerator.div(&denominator, advisor)
}

/// What a proof reduces to.
#[derive(Clone, Debug, PartialEq)]
pub struct Reduced {
    pub vk_hash: Fr,
    /// The circuit's public inputs, without RollupIO's.
    pub public_inputs: Vec<Fr>,
    pub rollup_io: RollupIo,
    /// The pairing check left ([`pairing_points`]).
    pub pairing_terms: PairingTerms,
    /// The IPA proof of [`RollupIo::ipa_claim`], not read.
    pub ipa_proof: Vec<Word>,
}

/// bb `UltraVerifier_::verify_proof` up to the pairing check and without the IPA check:
/// `proof` (RollupIO's public inputs, the Honk proof and the IPA proof, as bb's `proof` file) of a
/// circuit with the public inputs `public_inputs` (bb's `public_inputs` file) against `vk`.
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
    let mut all_public_inputs = Vec::with_capacity(public_inputs.len() + ROLLUP_IO_SIZE);
    t.receive_frs_into("public_input", public_inputs.len(), &mut all_public_inputs)?;
    t.load(honk_proof)?;
    t.receive_frs_into("public_input", ROLLUP_IO_SIZE, &mut all_public_inputs)?;
    let io_fields = &all_public_inputs[public_inputs.len()..];
    let rollup_io = RollupIo::from_public_inputs(&core::array::from_fn(|i| io_fields[i]))?;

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
    let public_input_delta = public_input_delta(
        &all_public_inputs,
        beta,
        gamma,
        Fr::from_u64(vk.vk.pub_inputs_offset),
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
    let claim = shplemini_verify(&mut t, &sumcheck.evaluations, &sumcheck.challenge, advisor)?;
    if claim.quotient.is_infinity() {
        return Err(VerifyError::Rejected("KZG quotient at infinity"));
    }
    t.enforce_fully_consumed()?;

    let s = t.challenge("pairing_point_separator");
    let pi_points = rollup_io.pairing_points;
    let mut points = Vec::with_capacity(NUM_UNSHIFTED - NUM_PRECOMPUTED + claim.folds.len() + 3);
    let mut scalars = Vec::with_capacity(points.capacity());
    points.push(pi_points.p0);
    scalars.push(Fr::ONE);
    points.push(claim.q);
    scalars.push(s);
    let witness_scalars = &claim.unshifted_scalars[NUM_PRECOMPUTED..];
    for (c, scalar) in comms[NUM_PRECOMPUTED..].iter().zip(witness_scalars) {
        points.push(*c);
        scalars.push(*scalar * s);
    }
    points.extend_from_slice(&claim.folds);
    scalars.extend(claim.fold_scalars.iter().map(|f| *f * s));
    points.push(claim.quotient);
    scalars.push(claim.z * s);
    let pairing_terms = PairingTerms {
        vk_scalars: core::array::from_fn(|i| claim.unshifted_scalars[i] * s),
        generator_scalar: claim.constant_term * s,
        points,
        scalars,
        p1_points: [pi_points.p1, claim.quotient],
        p1_scalars: [Fr::ONE, -s],
        binding: s,
    };

    all_public_inputs.truncate(public_inputs.len());
    Ok(Reduced {
        vk_hash: vk.hash,
        public_inputs: all_public_inputs,
        rollup_io,
        pairing_terms,
        ipa_proof: ipa_proof.to_vec(),
    })
}

/// The pairing points of proofs reduced against their VKs: `Σ c_i·(P0_i, P1_i)`, with `c_0 = 1`
/// and 127-bit `c_i` from a Keccak transcript of every proof's binding challenge, each point one
/// MSM. The proofs share the MSM's doublings, and the proofs of one VK share its commitments'
/// terms, as all share the generator's. One pairing check of the result stands for the checks of
/// all the proofs.
pub fn pairing_points(proofs: &[(&HonkVk, &PairingTerms)], advisor: &dyn Advisor) -> PairingPoints {
    let mut coefficients = alloc::vec![Fr::ONE];
    if proofs.len() > 1 {
        let mut t = Transcript::new();
        for (_, terms) in proofs {
            t.add_fr("binding", &terms.binding);
        }
        coefficients.extend(t.short_challenges("batch_coefficient", proofs.len() - 1));
    }
    let own_terms: usize = proofs.iter().map(|(_, terms)| terms.points.len()).sum();
    let mut points = Vec::with_capacity(own_terms + proofs.len() * NUM_PRECOMPUTED + 1);
    let mut scalars = Vec::with_capacity(points.capacity());
    let mut p1_points = Vec::with_capacity(2 * proofs.len());
    let mut p1_scalars = Vec::with_capacity(2 * proofs.len());
    let mut vks: Vec<(&HonkVk, [Fr; NUM_PRECOMPUTED])> = Vec::new();
    let mut generator_scalar = Fr::ZERO;
    for ((vk, terms), c) in proofs.iter().zip(&coefficients) {
        let slot = match vks.iter().position(|(v, _)| v.hash == vk.hash) {
            Some(slot) => slot,
            None => {
                vks.push((vk, [Fr::ZERO; NUM_PRECOMPUTED]));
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
        p0: g1_msm(&points, &scalars, advisor),
        p1: g1_msm(&p1_points, &p1_scalars, advisor),
    }
}

/// An MSM without merging the terms with equal points (`msm_unmerged`), counted in the stats.
fn g1_msm(points: &[G1], scalars: &[Fr], advisor: &dyn Advisor) -> G1 {
    avm_sim_chonk::stats::msm::<G1>(points.len());
    msm_unmerged(points, scalars, advisor)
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
    if !pairing_points(&[(vk, &reduced.pairing_terms)], advisor).check(pairing) {
        return Err(VerifyError::Rejected("pairing"));
    }
    Ok(reduced)
}
