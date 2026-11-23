//! The TripleIPA check of Chonk proofs' openings (bb `TripleIPA`, in
//! `commitment_schemes/triple_ipa/triple_ipa.hpp`). An opening's proof has its own transcript,
//! which reduces its claim's three openings, of `F` against the eq tensor `eq(u)`, of `F'` against
//! the shifted one and of `P` against the powers of `x`, to one IPA opening of their
//! zeta-combination `C = Σ zeta_k·C_k`. The parent module's checks then take that opening.
//!
//! - [`verify`] checks one opening, as bb's verifier does.
//! - [`fold`] and [`verify_folded`] check several through the fold.
//! - [`fold_advised`] and [`verify_folded_advised`] do the same for claims whose commitments are
//!   left as their terms ([`TripleIpaTerms`], from `aztec_chonk::reduce_deferred`). The host
//!   gives each claim's three commitments and `C` ([`advice`]), the transcripts absorb them, and
//!   the fold's one MSM also checks them against their terms, so no proof computes its own.

use alloc::vec::Vec;

use aztec_chonk::claim::{TripleIpaClaim, TripleIpaTerms};
use aztec_chonk::codec::Transcriptable;
use aztec_chonk::transcript::{Oracle, Transcript};
use aztec_chonk::{DeferredTripleIpa, VerifyError};
use aztec_crypto::advice::Advisor;
use aztec_crypto::msm::{msm, msm_buckets};
use aztec_crypto::{Fq, Fr, Point};

use crate::{
    Challenges, Folded, LOG_N, OPENING_TERMS, Opening, Powers, Terms, check,
    evaluate_challenge_poly, fields, fold_openings, read_inner_product,
};

/// The fields of a TripleIPA proof ([`DeferredTripleIpa::proof`]): its three cross-sums, then the
/// IPA proof of its combined opening.
pub const PROOF_FIELDS: usize = 3 * 2 + crate::PROOF_FIELDS;

/// bb `TripleIPA::reduce_verify`: whether `opening`'s proof proves its claim, its transcript derived
/// with `oracle`.
pub fn verify<A: Advisor + ?Sized>(
    opening: &DeferredTripleIpa,
    oracle: Oracle,
    advisor: &A,
) -> Result<(), VerifyError> {
    let dynamic: &dyn Advisor = &advisor;
    let (reduced, _) = read(&opening.claim, &opening.proof, oracle, combine(dynamic), dynamic)?;
    check(reduced, advisor)
}

/// The fold of TripleIPA openings ([`crate::fold`]), their transcripts derived with `oracle`: each
/// is reduced as [`verify`] reduces it, and the challenges are drawn from every claim and its
/// proof.
pub fn fold<A: Advisor + ?Sized>(
    openings: &[DeferredTripleIpa],
    oracle: Oracle,
    advisor: &A,
) -> Result<Folded, VerifyError> {
    let dynamic: &dyn Advisor = &advisor;
    if openings.is_empty() {
        return Err(VerifyError::Malformed("no IPA claims to fold"));
    }
    let reduced = openings
        .iter()
        .map(|o| {
            read(&o.claim, &o.proof, oracle, combine(dynamic), dynamic).map(|(reduced, _)| reduced)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let challenges =
        Challenges::of(openings.iter().map(|o| (claim_fields(&o.claim), &o.proof[..])));
    fold_openings(&reduced, &challenges, dynamic)
}

/// The openings checked through their fold: [`fold`], then [`crate::verify`] of the folded claim
/// with `proof`, its IPA proof.
pub fn verify_folded<A: Advisor + ?Sized>(
    openings: &[DeferredTripleIpa],
    oracle: Oracle,
    proof: &[Fr],
    advisor: &A,
) -> Result<(), VerifyError> {
    let folded = fold(openings, oracle, advisor)?;
    crate::verify(&folded.claim, proof, advisor)
}

/// What the host gives for an opening whose claim is left as its terms: the claim's three
/// commitments (unshifted, shifted, univariate), then their zeta-combination `C`.
pub type Advice = [Point; 4];

/// An opening whose claim is left as its terms, with its [`Advice`].
#[derive(Clone, Debug, PartialEq)]
pub struct AdvisedOpening {
    pub opening: DeferredTripleIpa<TripleIpaTerms>,
    /// The binding challenge of the proof that the opening comes from
    /// (`aztec_chonk::PairingTerms::binding`). It is drawn after the proof's whole main
    /// transcript, so it fixes every point and scalar of the claim's terms.
    pub binding: Fr,
    pub advice: Advice,
}

impl AdvisedOpening {
    /// The claim, with the advised commitments.
    fn claim(&self) -> TripleIpaClaim {
        let [unshifted, shifted, univariate, _] = self.advice;
        self.opening.claim.claim([unshifted, shifted, univariate])
    }
}

/// The [`Advice`] for `opening`: its claim's commitments from their terms, and `C` from its
/// transcript.
pub fn advice(
    opening: &DeferredTripleIpa<TripleIpaTerms>,
    oracle: Oracle,
    advisor: &dyn Advisor,
) -> Result<Advice, VerifyError> {
    let commitments = opening.claim.commitments(advisor);
    let claim = opening.claim.claim(commitments);
    let (reduced, _) = read(&claim, &opening.proof, oracle, combine(advisor), advisor)?;
    let [unshifted, shifted, univariate] = commitments;
    Ok([unshifted, shifted, univariate, reduced.commitment])
}

/// [`fold`] of advised openings. Each transcript absorbs its advised commitments and `C`, and the
/// fold's random linear combination adds, for each opening, the equations that the advice is
/// right, each weighted by its own power of `rho`:
/// - each advised commitment minus its terms (three equations);
/// - `C − Σ zeta_k·C_k` on the advised points.
///
/// The challenges are drawn from every opening's binding challenge, advice, claim and proof.
pub fn fold_advised<A: Advisor + ?Sized>(
    openings: &[AdvisedOpening],
    oracle: Oracle,
    advisor: &A,
) -> Result<Folded, VerifyError> {
    let dynamic: &dyn Advisor = &advisor;
    let reads =
        openings.iter().map(|o| read_advised(o, oracle, dynamic)).collect::<Result<Vec<_>, _>>()?;
    fold_advised_reads(openings, reads, |points, scalars| msm_buckets(points, scalars, dynamic))
}

/// An advised opening's transcript ([`read`]), with its advice as `C`: its reduced opening and its
/// zetas.
pub(crate) fn read_advised(
    opening: &AdvisedOpening,
    oracle: Oracle,
    advisor: &dyn Advisor,
) -> Result<(Opening, [Fq; 3]), VerifyError> {
    read(&opening.claim(), &opening.opening.proof, oracle, |_, _| opening.advice[3], advisor)
}

/// [`fold_advised`] of openings whose transcripts have been read ([`read_advised`]), in order,
/// with its two MSMs (`Σ scalars_i·points_i`) made by `msm`.
pub(crate) fn fold_advised_reads(
    openings: &[AdvisedOpening],
    reads: Vec<(Opening, [Fq; 3])>,
    msm: impl Fn(&[Point], &[Fq]) -> Point,
) -> Result<Folded, VerifyError> {
    if openings.is_empty() {
        return Err(VerifyError::Malformed("no IPA claims to fold"));
    }
    let (reduced, zetas): (Vec<Opening>, Vec<[Fq; 3]>) = reads.into_iter().unzip();
    let claims: Vec<TripleIpaClaim> = openings.iter().map(AdvisedOpening::claim).collect();
    let challenges = Challenges::of(openings.iter().zip(&claims).map(|(o, claim)| {
        let mut fields = alloc::vec![o.binding];
        fields.extend(claim_fields(claim));
        o.advice[3].to_fields(&mut fields);
        (fields, &o.opening.proof[..])
    }));
    let (rho, alpha, r) = challenges.fold();

    let mut weights = Powers::of(rho);
    let capacity = openings.iter().map(|o| OPENING_TERMS + 7 + o.opening.claim.points.len()).sum();
    let mut terms = Terms::new(capacity);
    for ((o, opening), zeta) in openings.iter().zip(&reduced).zip(&zetas) {
        terms.add_opening(opening, weights.take(), Fq::ZERO);
        let w = [weights.take(), weights.take(), weights.take()];
        terms.add(&o.advice[..3], w);
        terms.add(&o.opening.claim.points, o.opening.claim.combine(&w).into_iter().map(|s| -s));
        let w = weights.take();
        terms.add(&o.advice, [-w * zeta[0], -w * zeta[1], -w * zeta[2], w]);
    }
    if !terms.sum_with(&msm).is_infinity() {
        return Err(VerifyError::Rejected("TripleIPA advice or IPA C_0 != a_0·G_0 + a_0·b_0·U"));
    }
    Ok(Folded::with_msm(&reduced, alpha, r, msm))
}

/// [`verify_folded`] of advised openings ([`fold_advised`]).
pub fn verify_folded_advised<A: Advisor + ?Sized>(
    openings: &[AdvisedOpening],
    oracle: Oracle,
    proof: &[Fr],
    advisor: &A,
) -> Result<(), VerifyError> {
    let folded = fold_advised(openings, oracle, advisor)?;
    crate::verify(&folded.claim, proof, advisor)
}

/// The bytes of [`Advice`]s, in order: each point's coordinates, 32 big-endian bytes each.
pub fn encode_advice(advice: &[Advice]) -> Vec<u8> {
    let mut fields = Vec::with_capacity(advice.len() * 8);
    for point in advice.iter().flatten() {
        point.to_fields(&mut fields);
    }
    crate::encode_proof(&fields)
}

/// [`Advice`]s from their bytes ([`encode_advice`]); every point must be on the curve.
pub fn decode_advice(bytes: &[u8]) -> Result<Vec<Advice>, VerifyError> {
    let fields = fields(bytes)?;
    let (advice, rest) = fields.as_chunks::<8>();
    if !rest.is_empty() {
        return Err(VerifyError::Malformed("the advice is not whole"));
    }
    advice
        .iter()
        .map(|fields| {
            let point = |i: usize| Point::from_fields(&fields[2 * i..2 * i + 2]);
            Ok([point(0)?, point(1)?, point(2)?, point(3)?])
        })
        .collect()
}

/// `C = Σ zeta_k·C_k` over the claim's commitments, by `advisor`'s MSM: what [`read`] takes to
/// compute `C` itself.
pub(crate) fn combine(
    advisor: &dyn Advisor,
) -> impl FnOnce(&TripleIpaClaim, &[Fq; 3]) -> Point + '_ {
    move |claim, zetas| {
        msm(
            &[claim.unshifted_commitment, claim.shifted_commitment, claim.univariate_commitment],
            zetas,
            advisor,
        )
    }
}

/// The fields of a TripleIPA claim, in the order bb `TripleIPA::add_claim_to_hash_buffer` absorbs
/// them: each commitment then its evaluation, the univariate challenge, then the multilinear
/// challenge.
fn claim_fields(claim: &TripleIpaClaim) -> Vec<Fr> {
    let mut fields = Vec::with_capacity(6 * 2 + 2 + 2 * claim.multilinear_challenge.len());
    claim.unshifted_commitment.to_fields(&mut fields);
    claim.unshifted_evaluation.to_fields(&mut fields);
    claim.shifted_commitment.to_fields(&mut fields);
    claim.shifted_evaluation.to_fields(&mut fields);
    claim.univariate_commitment.to_fields(&mut fields);
    claim.univariate_evaluation.to_fields(&mut fields);
    claim.univariate_challenge.to_fields(&mut fields);
    for u in &claim.multilinear_challenge {
        u.to_fields(&mut fields);
    }
    fields
}

/// bb `TripleIPA::compute_ipa_verifier_claim` and the transcript of `reduce_to_accumulator_internal`:
/// runs the proof's own transcript, which starts empty, and reduces the claim to one IPA opening:
/// of `C` against `Σ zeta_k·b_k`, to `v = Σ zeta_k²·v_k + Σ_{j<k} zeta_j·zeta_k·cross_jk` (bb
/// `combined_inner_product`), with the prover's cross-sums `cross_jk = <A_j, b_k> + <A_k, b_j>`.
/// `C` is what `combined` makes of the claim and the zetas: [`combine`] computes it from the
/// claim's commitments, or it is advice, which the caller checks. Returns the opening and the
/// zetas.
pub(crate) fn read(
    claim: &TripleIpaClaim,
    proof: &[Fr],
    oracle: Oracle,
    combined: impl FnOnce(&TripleIpaClaim, &[Fq; 3]) -> Point,
    advisor: &dyn Advisor,
) -> Result<(Opening, [Fq; 3]), VerifyError> {
    if proof.len() != PROOF_FIELDS {
        return Err(VerifyError::Malformed("TripleIPA proof length"));
    }
    let u: &[Fq; LOG_N] = claim.multilinear_challenge[..]
        .try_into()
        .map_err(|_| VerifyError::Malformed("TripleIPA multilinear challenge length"))?;
    let mut t = Transcript::from_proof(proof, oracle);
    for field in claim_fields(claim) {
        t.add_to_hash_buffer("TripleIPA:claim", &field);
    }
    let cross: [Fq; 3] = [
        t.receive("TripleIPA:cross_F_shift")?,
        t.receive("TripleIPA:cross_F_P")?,
        t.receive("TripleIPA:cross_shift_P")?,
    ];
    let [zeta_f, zeta_shift, zeta_p] =
        t.challenges::<Fq>(&["TripleIPA:zeta_F", "TripleIPA:zeta_shift", "TripleIPA:zeta_P"])[..]
    else {
        unreachable!("three labels, three challenges")
    };
    let commitment = combined(claim, &[zeta_f, zeta_shift, zeta_p]);
    let evaluation = zeta_f.square() * claim.unshifted_evaluation
        + zeta_shift.square() * claim.shifted_evaluation
        + zeta_p.square() * claim.univariate_evaluation
        + zeta_f * zeta_shift * cross[0]
        + zeta_f * zeta_p * cross[1]
        + zeta_shift * zeta_p * cross[2];
    t.add_to_hash_buffer("TripleIPA:combined:commitment", &commitment);
    t.add_to_hash_buffer("TripleIPA:combined:evaluation", &evaluation);
    let rounds = read_inner_product(&mut t, advisor)?;
    let s = &rounds.challenges_inv;
    let b_zero = zeta_f * eq_folded(u, s)
        + zeta_shift * shifted_eq_folded(u, s)
        + zeta_p * evaluate_challenge_poly(s, claim.univariate_challenge);
    Ok((Opening { commitment, evaluation, b_zero, rounds }, [zeta_f, zeta_shift, zeta_p]))
}

/// bb `GateSeparatorPolynomial::univariate_factor`: `(1 − u) + u·s`.
fn eq_factor(u: Fq, s: Fq) -> Fq {
    Fq::ONE + u * (s - Fq::ONE)
}

/// bb `ShiftedEqPolynomial::evaluate_eq_folded`: `<eq(u), s>` for the challenge polynomial's
/// coefficients `s`, `Π_i ((1 − u_i) + u_i·s_i)`, where coordinate `i` (bit `i` of a coefficient's
/// index) has `s_i = u_{k-1-i}^-1`.
fn eq_folded(u: &[Fq; LOG_N], challenges_inv: &[Fq; LOG_N]) -> Fq {
    u.iter().zip(challenges_inv.iter().rev()).fold(Fq::ONE, |acc, (u, s)| acc * eq_factor(*u, *s))
}

/// bb `ShiftedEqPolynomial::evaluate_folded`: `<b_sh, s>`, where `b_sh[j + 1] = eq(u)[j]`, as a sum
/// over the lowest zero bit `i` of `j`: `Σ_i (Π_{j<i} u_j)·(1 − u_i)·s_i·Π_{j>i} ((1 − u_j) + u_j·s_j)`.
fn shifted_eq_folded(u: &[Fq; LOG_N], challenges_inv: &[Fq; LOG_N]) -> Fq {
    let s = |i: usize| challenges_inv[LOG_N - 1 - i];
    let mut suffixes = [Fq::ONE; LOG_N];
    let mut suffix = Fq::ONE;
    for i in (0..LOG_N).rev() {
        suffixes[i] = suffix;
        suffix *= eq_factor(u[i], s(i));
    }
    let mut prefix = Fq::ONE;
    let mut sum = Fq::ZERO;
    for i in 0..LOG_N {
        sum += prefix * (Fq::ONE - u[i]) * s(i) * suffixes[i];
        prefix *= u[i];
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{N, challenge_poly, zeros};

    /// A deterministic sequence of field elements.
    fn pseudo_random(seed: u64) -> impl FnMut() -> Fq {
        let mut state = aztec_crypto::sha256(&seed.to_le_bytes());
        move || {
            state = aztec_crypto::sha256(&state);
            let mut bytes = state;
            bytes[0] &= 0x1f;
            Fq::from_be_bytes_canonical(&bytes).unwrap_or_default()
        }
    }

    /// The TripleIPA's `b_0` terms against the explicit tensors: `eq(u)[j] = Π_i (u_i if bit i of
    /// j is set, else 1 − u_i)` and `b_sh[j + 1] = eq(u)[j]`, contracted with the challenge
    /// polynomial's coefficients.
    #[test]
    fn the_folded_tensors_match_the_explicit_ones() {
        let mut next = pseudo_random(4);
        let challenges_inv: [Fq; LOG_N] = core::array::from_fn(|_| next());
        let u: [Fq; LOG_N] = core::array::from_fn(|_| next());
        let mut s = zeros();
        challenge_poly(&challenges_inv, Fq::ONE, &mut s);
        let mut eq = zeros();
        for (j, e) in eq.iter_mut().enumerate() {
            *e = (0..LOG_N).fold(Fq::ONE, |acc, i| {
                acc * if (j >> i) & 1 == 1 { u[i] } else { Fq::ONE - u[i] }
            });
        }
        let eq_s = eq.iter().zip(s.iter()).fold(Fq::ZERO, |acc, (e, s)| acc + *e * *s);
        let shifted_s = eq[..N - 1].iter().zip(&s[1..]).fold(Fq::ZERO, |acc, (e, s)| acc + *e * *s);
        assert_eq!(eq_folded(&u, &challenges_inv), eq_s);
        assert_eq!(shifted_eq_folded(&u, &challenges_inv), shifted_s);
    }
}
