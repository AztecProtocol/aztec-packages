//! The IPA check of Grumpkin opening claims over the first `2^15` points of bb's Grumpkin SRS, for
//! Aztec's zkVM guests: bb's `IPA<curve::Grumpkin>::reduce_verify` ([`verify`]) and
//! `batch_verify_accumulators` ([`verify_batch`]), in
//! `barretenberg/cpp/src/barretenberg/commitment_schemes/ipa/ipa.hpp`.
//!
//! A tx base proof defers one such claim: its public inputs carry the claim and the proof ends
//! with the claim's IPA proof ([`encode_tx_base_proof`]). The costly part of the check is the
//! multi-scalar multiplication over the SRS ([`srs_msm`]), whose points are compiled in (see
//! `srs`). Several claims share one: [`verify_batch`] and [`verify_combined`] still add each
//! claim's `2^15`-coefficient challenge polynomial into its scalars, while [`verify_folded`] checks
//! one claim that folds them all, whose IPA proof the host makes (the `aztec-ipa-prover` crate).
//!
//! A Chonk proof defers a TripleIPA opening instead: three claims, which its proof's own transcript
//! reduces to one IPA opening ([`triple_ipa`]). The fold takes those openings too.
#![no_std]

extern crate alloc;

mod msm;
pub mod srs;
pub mod triple_ipa;

use alloc::vec::Vec;

use aztec_chonk::VerifyError;
use aztec_chonk::codec::Transcriptable;
use aztec_chonk::field::batch_invert;
use aztec_chonk::transcript::{Oracle, Transcript};
use aztec_crypto::advice::Advisor;
use aztec_crypto::buckets::{BucketPoint, SlopeAdder};
use aztec_crypto::msm::{msm, msm_buckets};
use aztec_crypto::{Fq, Fr, Point, sha256};

/// The number of rounds of an IPA proof, `log2` of the SRS's size (bb `CONST_ECCVM_LOG_N`).
pub const LOG_N: usize = 15;
/// The number of SRS points, the length of the committed vectors.
pub const N: usize = 1 << LOG_N;
/// The fields of a claim: its challenge and its evaluation, two limbs each, then its commitment's
/// coordinates.
pub const CLAIM_FIELDS: usize = 6;
/// The fields of an IPA proof: `L_j` and `R_j` for each round (two fields each), `G_0` and `a_0`.
pub const PROOF_FIELDS: usize = 4 * LOG_N + 4;
/// The bytes of a claim with its proof as the guests receive them ([`decode`]).
pub const ENCODED_BYTES: usize = (CLAIM_FIELDS + PROOF_FIELDS) * 32;

/// An opening claim (bb `OpeningClaim<curve::Grumpkin>`): the polynomial `commitment` commits to
/// evaluates to `evaluation` at `challenge`. Both are in Grumpkin's scalar field, BN254's base
/// field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Claim {
    pub challenge: Fq,
    pub evaluation: Fq,
    pub commitment: Point,
}

impl Claim {
    /// The claim as a tx base proof's public inputs carry it: the challenge and the evaluation as
    /// two limbs each (split at bit 136), then the commitment's coordinates. Rejects limbs out of
    /// range, values not below their modulus and a commitment not on the curve.
    pub fn from_fields(fields: &[Fr; CLAIM_FIELDS]) -> Result<Claim, VerifyError> {
        Ok(Claim {
            challenge: Fq::from_fields(&fields[0..2])?,
            evaluation: Fq::from_fields(&fields[2..4])?,
            commitment: Point::from_fields(&fields[4..6])?,
        })
    }

    /// The fields [`Claim::from_fields`] reads.
    pub fn to_fields(&self) -> [Fr; CLAIM_FIELDS] {
        let mut fields = Vec::with_capacity(CLAIM_FIELDS);
        self.challenge.to_fields(&mut fields);
        self.evaluation.to_fields(&mut fields);
        self.commitment.to_fields(&mut fields);
        core::array::from_fn(|i| fields[i])
    }
}

/// What a proof's transcript gives (bb `read_inner_product_transcript_data`): every check but the
/// SRS's MSM can be made from it.
struct Reduction {
    /// The auxiliary generator `U = u·G`.
    aux_generator: Point,
    /// `C_0 = C + v·U + Σ (u_j^-1·L_j + u_j·R_j)`.
    c_zero: Point,
    /// The challenge polynomial at the claim's challenge.
    b_zero: Fq,
    /// The round challenges' inverses, which define the challenge polynomial.
    challenges_inv: [Fq; LOG_N],
    /// The prover's `G_0`, the commitment to the challenge polynomial that [`srs_msm`] checks.
    g_zero: Point,
    a_zero: Fq,
}

impl Reduction {
    /// bb's check `C_0 == a_0·G_0 + a_0·b_0·U`, with the prover's `G_0`.
    fn relation_holds(&self, advisor: &dyn Advisor) -> bool {
        let right = msm(
            &[self.g_zero, self.aux_generator],
            &[self.a_zero, self.a_zero * self.b_zero],
            advisor,
        );
        right == self.c_zero
    }
}

/// What a proof's transcript gives, before any check: its challenges and the prover's messages.
struct Rounds {
    /// The challenge of the auxiliary generator `U = u·G`.
    generator_challenge: Fq,
    /// Each round's `L_j` and `R_j`.
    points: [[Point; 2]; LOG_N],
    challenges: [Fq; LOG_N],
    /// The round challenges' inverses, which define the challenge polynomial.
    challenges_inv: [Fq; LOG_N],
    /// The prover's `G_0`, the commitment to the challenge polynomial.
    g_zero: Point,
    a_zero: Fq,
}

/// bb `add_claim_to_hash_buffer` and the transcript part of `read_inner_product_transcript_data`:
/// runs the proof's transcript, which starts empty.
fn read_rounds(claim: &Claim, proof: &[Fr], advisor: &dyn Advisor) -> Result<Rounds, VerifyError> {
    if proof.len() != PROOF_FIELDS {
        return Err(VerifyError::Malformed("IPA proof length"));
    }
    let mut t = Transcript::from_proof(proof, Oracle::Poseidon2);
    t.add_to_hash_buffer("IPA:commitment", &claim.commitment);
    t.add_to_hash_buffer("IPA:challenge", &claim.challenge);
    t.add_to_hash_buffer("IPA:evaluation", &claim.evaluation);
    read_inner_product(&mut t, advisor)
}

/// The transcript part of bb `read_inner_product_transcript_data`, on `t` once it holds the opening
/// it proves: from the generator challenge to `a_0`, which must end the proof.
fn read_inner_product(
    t: &mut Transcript<'_>,
    advisor: &dyn Advisor,
) -> Result<Rounds, VerifyError> {
    let generator_challenge: Fq = t.challenge("IPA:generator_challenge");
    if generator_challenge.is_zero() {
        return Err(VerifyError::Rejected("IPA generator challenge is zero"));
    }
    let mut points = [[Point::INFINITY; 2]; LOG_N];
    let mut challenges = [Fq::ZERO; LOG_N];
    for (round, challenge) in points.iter_mut().zip(&mut challenges) {
        *round = [t.receive::<Point>("IPA:L")?, t.receive::<Point>("IPA:R")?];
        let [c] = t.short_challenges::<Fq>(&["IPA:round_challenge"])[..] else {
            unreachable!("one label, one challenge")
        };
        if c.is_zero() {
            return Err(VerifyError::Rejected("IPA round challenge is zero"));
        }
        *challenge = c;
    }
    let g_zero: Point = t.receive("IPA:G_0")?;
    let a_zero: Fq = t.receive("IPA:a_0")?;
    t.enforce_proof_fully_consumed()?;

    let mut challenges_inv = challenges;
    batch_invert(&mut challenges_inv, advisor);
    Ok(Rounds { generator_challenge, points, challenges, challenges_inv, g_zero, a_zero })
}

/// What an IPA proves, with its proof's transcript run: `<a, b> = evaluation` for the vector `a`
/// that `commitment` commits to and the opening vector `b`, which the verifier knows only through
/// `b_zero`, its inner product with the challenge polynomial's coefficients.
pub struct Opening {
    /// The commitment to the vector `a`.
    pub commitment: Point,
    evaluation: Fq,
    b_zero: Fq,
    rounds: Rounds,
}

impl Opening {
    /// A standard claim's: `b` is the powers of its challenge, so `b_zero` is the challenge
    /// polynomial at the challenge.
    fn of_claim(
        claim: &Claim,
        proof: &[Fr],
        advisor: &dyn Advisor,
    ) -> Result<Opening, VerifyError> {
        let rounds = read_rounds(claim, proof, advisor)?;
        Ok(Opening {
            commitment: claim.commitment,
            evaluation: claim.evaluation,
            b_zero: evaluate_challenge_poly(&rounds.challenges_inv, claim.challenge),
            rounds,
        })
    }
}

/// The rest of bb `read_inner_product_transcript_data`: what the checks need.
fn reduce(opening: Opening, advisor: &dyn Advisor) -> Reduction {
    let rounds = opening.rounds;
    let aux_generator = msm(&[Point::GENERATOR], &[rounds.generator_challenge], advisor);
    let mut points = Vec::with_capacity(2 + 2 * LOG_N);
    let mut scalars = Vec::with_capacity(2 + 2 * LOG_N);
    points.extend([opening.commitment, aux_generator]);
    scalars.extend([Fq::ONE, opening.evaluation]);
    for ([l, r], (inverse, challenge)) in
        rounds.points.iter().zip(rounds.challenges_inv.iter().zip(&rounds.challenges))
    {
        points.extend([*l, *r]);
        scalars.extend([*inverse, *challenge]);
    }
    Reduction {
        aux_generator,
        c_zero: msm(&points, &scalars, advisor),
        b_zero: opening.b_zero,
        challenges_inv: rounds.challenges_inv,
        g_zero: rounds.g_zero,
        a_zero: rounds.a_zero,
    }
}

/// The terms an opening adds to [`Terms`]: its commitment, each round's `L_j` and `R_j`, and `G_0`.
const OPENING_TERMS: usize = 2 + 2 * LOG_N;

/// The terms of one multi-scalar multiplication that adds up weighted checks of several claims.
struct Terms {
    points: Vec<Point>,
    scalars: Vec<Fq>,
    /// The scalar of Grumpkin's generator `G`, which every claim's `U = u·G` adds to.
    generator: Fq,
}

impl Terms {
    fn new(capacity: usize) -> Terms {
        Terms {
            points: Vec::with_capacity(capacity + 1),
            scalars: Vec::with_capacity(capacity + 1),
            generator: Fq::ZERO,
        }
    }

    /// Adds `Σ scalars_i·points_i`.
    fn add(&mut self, points: &[Point], scalars: impl IntoIterator<Item = Fq>) {
        let before = self.scalars.len();
        self.points.extend_from_slice(points);
        self.scalars.extend(scalars);
        debug_assert_eq!(self.scalars.len() - before, points.len(), "a scalar for each point");
    }

    /// Adds `weight·(C + Σ (u_j^-1·L_j + u_j·R_j) + (v − a_0·b_0)·U − a_0·G_0)`, which is zero
    /// when bb's check `C_0 == a_0·G_0 + a_0·b_0·U` holds, and `g_zero_weight·G_0`.
    fn add_opening(&mut self, opening: &Opening, weight: Fq, g_zero_weight: Fq) {
        let rounds = &opening.rounds;
        self.points.push(opening.commitment);
        self.scalars.push(weight);
        for ([l, r], (inverse, challenge)) in
            rounds.points.iter().zip(rounds.challenges_inv.iter().zip(&rounds.challenges))
        {
            self.points.extend([*l, *r]);
            self.scalars.extend([weight * *inverse, weight * *challenge]);
        }
        self.points.push(rounds.g_zero);
        self.scalars.push(g_zero_weight - weight * rounds.a_zero);
        self.generator += weight
            * (opening.evaluation - rounds.a_zero * opening.b_zero)
            * rounds.generator_challenge;
    }

    /// The sum of the terms, by the bucket method when there are enough of them.
    fn sum(self, advisor: &dyn Advisor) -> Point {
        self.sum_with(|points, scalars| msm_buckets(points, scalars, advisor))
    }

    /// The sum of the terms, as `msm` computes `Σ scalars_i·points_i`.
    fn sum_with(mut self, msm: impl FnOnce(&[Point], &[Fq]) -> Point) -> Point {
        self.points.push(Point::GENERATOR);
        self.scalars.push(self.generator);
        msm(&self.points, &self.scalars)
    }
}

/// `1, x, x^2, ...`: the weights of a random linear combination.
struct Powers {
    base: Fq,
    next: Fq,
}

impl Powers {
    fn of(base: Fq) -> Powers {
        Powers { base, next: Fq::ONE }
    }

    fn take(&mut self) -> Fq {
        let power = self.next;
        self.next *= self.base;
        power
    }
}

/// Each claim's transcript ([`read_rounds`]).
fn read_all(claims: &[(Claim, &[Fr])], advisor: &dyn Advisor) -> Result<Vec<Opening>, VerifyError> {
    claims.iter().map(|(claim, proof)| Opening::of_claim(claim, proof, advisor)).collect()
}

/// The challenges that combine and fold claims, from SHA-256 of every claim's fields and its
/// proof's, each as 32 big-endian bytes, which must fix everything the claims' checks read: a
/// standard claim's are its [`Claim::to_fields`]. Challenge `k` is SHA-256 of that digest and the
/// byte `k`, with its top three bits cleared: uniform below `2^253`, so below Grumpkin's scalar
/// modulus.
struct Challenges([u8; 32]);

impl Challenges {
    fn new(claims: &[(Claim, &[Fr])]) -> Challenges {
        Challenges::of(claims.iter().map(|(claim, proof)| (claim.to_fields().to_vec(), *proof)))
    }

    fn of<'a>(claims: impl ExactSizeIterator<Item = (Vec<Fr>, &'a [Fr])>) -> Challenges {
        let mut bytes = Vec::with_capacity(claims.len() * (CLAIM_FIELDS + PROOF_FIELDS) * 32);
        for (claim, proof) in claims {
            for field in claim.iter().chain(proof) {
                bytes.extend_from_slice(&field.to_be_bytes());
            }
        }
        Challenges(sha256(&bytes))
    }

    /// The fold's: `rho`, the weight of its random linear combination, then `alpha` and `r`
    /// ([`Folded`]).
    fn fold(&self) -> (Fq, Fq, Fq) {
        (self.get(0), self.get(1), self.get(2))
    }

    fn get(&self, k: u8) -> Fq {
        let mut input = [0u8; 33];
        input[..32].copy_from_slice(&self.0);
        input[32] = k;
        let mut challenge = sha256(&input);
        challenge[0] &= 0x1f;
        Fq::from_be_bytes_canonical(&challenge).unwrap_or_else(|| unreachable!("below 2^253"))
    }
}

/// bb `evaluate_challenge_poly`: `Π_i (1 + u_{k-1-i}^-1·r^(2^i))`.
fn evaluate_challenge_poly(challenges_inv: &[Fq; LOG_N], r: Fq) -> Fq {
    let mut value = Fq::ONE;
    let mut power = r;
    for (i, inverse) in challenges_inv.iter().rev().enumerate() {
        value *= Fq::ONE + *inverse * power;
        if i + 1 < LOG_N {
            power = power.square();
        }
    }
    value
}

/// bb `construct_poly_from_u_challenges_inv`, times `scale`: the coefficients of
/// `scale·Π_i (1 + u_{k-1-i}^-1·X^(2^i))`, so coefficient `j` is `scale` times the product of the
/// `u_{k-1-b}^-1` over the bits `b` set in `j`.
pub fn challenge_poly(challenges_inv: &[Fq; LOG_N], scale: Fq, s: &mut [Fq; N]) {
    s[0] = scale;
    let mut len = 1;
    for inverse in challenges_inv {
        // From the top down, so that `s[j]` is read before `s[2j]` and `s[2j + 1]` are written.
        for j in (0..len).rev() {
            s[2 * j + 1] = s[j] * *inverse;
            s[2 * j] = s[j];
        }
        len *= 2;
    }
}

/// A vector of `N` zeros on the heap.
pub fn zeros() -> alloc::boxed::Box<[Fq; N]> {
    alloc::vec![Fq::ZERO; N].into_boxed_slice().try_into().unwrap_or_else(|_| unreachable!())
}

/// `<scalars, SRS>`: the multi-scalar multiplication of the `2^15` SRS points, a fixed-base MSM,
/// by the bucket method over the compiled-in tables of the points' multiples. The bucket additions
/// take their slopes from `advisor` if it gives them ([`Advisor::gives_slopes`]); otherwise their
/// field inverses come through it. An advisor that records the slopes in batches
/// ([`Advisor::slope_log`], on the host) has them recorded in the order a guest takes them.
pub fn srs_msm<A: Advisor + ?Sized>(scalars: &[Fq; N], advisor: &A) -> Point {
    if aztec_crypto::buckets::records_slopes_in_batches(advisor) {
        return msm::msm::<aztec_crypto::buckets::RecordingAdder<'static>, A>(
            srs::table(),
            scalars,
            advisor,
        );
    }
    if advisor.gives_slopes() {
        msm::msm::<SlopeAdder, A>(srs::table(), scalars, advisor)
    } else {
        msm::msm::<<Point as BucketPoint>::Adder<'static>, A>(srs::table(), scalars, advisor)
    }
}

/// bb `IPA::reduce_verify`: whether `proof` ([`PROOF_FIELDS`] fields) proves `claim`.
pub fn verify<A: Advisor + ?Sized>(
    claim: &Claim,
    proof: &[Fr],
    advisor: &A,
) -> Result<(), VerifyError> {
    check(Opening::of_claim(claim, proof, &advisor)?, advisor)
}

/// bb's checks of an opening: `G_0 == <s, SRS>` and `C_0 == a_0·G_0 + a_0·b_0·U`.
fn check<A: Advisor + ?Sized>(opening: Opening, advisor: &A) -> Result<(), VerifyError> {
    let reduction = reduce(opening, &advisor);
    let mut s = zeros();
    challenge_poly(&reduction.challenges_inv, Fq::ONE, &mut s);
    if srs_msm(&s, advisor) != reduction.g_zero {
        return Err(VerifyError::Rejected("IPA G_0 is not the challenge polynomial's commitment"));
    }
    if !reduction.relation_holds(&advisor) {
        return Err(VerifyError::Rejected("IPA C_0 != a_0·G_0 + a_0·b_0·U"));
    }
    Ok(())
}

/// bb `IPA::batch_verify_accumulators` of the proofs' accumulators: each proof is checked as in
/// [`verify`] but with its `G_0` taken as given, then one challenge `rho`, drawn from a transcript
/// of every proof's round challenges' inverses and `G_0`, combines them into one MSM:
/// `<Σ rho^i·s_i, SRS> == Σ rho^i·G_0,i`.
pub fn verify_batch<A: Advisor + ?Sized>(
    claims: &[(Claim, &[Fr])],
    advisor: &A,
) -> Result<(), VerifyError> {
    let dynamic: &dyn Advisor = &advisor;
    if claims.is_empty() {
        return Ok(());
    }
    let reductions: Vec<Reduction> =
        read_all(claims, dynamic)?.into_iter().map(|o| reduce(o, dynamic)).collect();
    if !reductions.iter().all(|r| r.relation_holds(dynamic)) {
        return Err(VerifyError::Rejected("IPA C_0 != a_0·G_0 + a_0·b_0·U"));
    }

    let mut t = Transcript::new(Oracle::Poseidon2);
    for r in &reductions {
        for inverse in &r.challenges_inv {
            t.add_to_hash_buffer("IPA:batch_u", inverse);
        }
        t.add_to_hash_buffer("IPA:batch_U", &r.g_zero);
    }
    let rho: Fq = t.challenge("IPA:batch_rho");

    let mut combined = zeros();
    let mut scaled = zeros();
    let mut powers = Vec::with_capacity(reductions.len());
    let mut power = Fq::ONE;
    for (i, r) in reductions.iter().enumerate() {
        if i == 0 {
            challenge_poly(&r.challenges_inv, power, &mut combined);
        } else {
            challenge_poly(&r.challenges_inv, power, &mut scaled);
            for (c, s) in combined.iter_mut().zip(scaled.iter()) {
                *c += *s;
            }
        }
        powers.push(power);
        power *= rho;
    }
    let g_zeros: Vec<Point> = reductions.iter().map(|r| r.g_zero).collect();
    if srs_msm(&combined, advisor) != msm(&g_zeros, &powers, dynamic) {
        return Err(VerifyError::Rejected("IPA combined G_0 is not the combined commitment"));
    }
    Ok(())
}

/// Every check bb's verifier makes of each claim, as one random linear combination: with `rho`
/// drawn from SHA-256 of every claim and its proof ([`Challenges`]), claim `i`'s
/// `C_0 == a_0·G_0 + a_0·b_0·U` is weighted by `rho^(2i)` and its `G_0 == <s_i, SRS>` by
/// `rho^(2i + 1)`, and the sum is checked as
/// `Σ rho^(2i)·(C_i + Σ (u_j^-1·L_j + u_j·R_j) + (v_i − a_0·b_0)·U_i − a_0·G_0,i) + rho^(2i+1)·G_0,i
/// == <Σ rho^(2i+1)·s_i, SRS>`: one MSM over the proofs' points and one over the SRS. Each claim
/// still adds its challenge polynomial's `2^15` coefficients into the SRS's scalars.
pub fn verify_combined<A: Advisor + ?Sized>(
    claims: &[(Claim, &[Fr])],
    advisor: &A,
) -> Result<(), VerifyError> {
    let dynamic: &dyn Advisor = &advisor;
    if claims.is_empty() {
        return Ok(());
    }
    let openings = read_all(claims, dynamic)?;
    let rho = Challenges::new(claims).get(0);

    let mut terms = Terms::new(claims.len() * OPENING_TERMS);
    let mut combined = zeros();
    let mut scaled = zeros();
    let mut weight = Fq::ONE;
    for (i, opening) in openings.iter().enumerate() {
        let g_zero_weight = weight * rho;
        terms.add_opening(opening, weight, g_zero_weight);
        let challenges_inv = &opening.rounds.challenges_inv;
        if i == 0 {
            challenge_poly(challenges_inv, g_zero_weight, &mut combined);
        } else {
            challenge_poly(challenges_inv, g_zero_weight, &mut scaled);
            for (c, s) in combined.iter_mut().zip(scaled.iter()) {
                *c += *s;
            }
        }
        weight = g_zero_weight * rho;
    }
    if terms.sum(dynamic) != srs_msm(&combined, advisor) {
        return Err(VerifyError::Rejected("IPA claims' combined check"));
    }
    Ok(())
}

/// Claims folded into one (bb `IPA::accumulate`, for any number of claims): the claim
/// `Σ alpha^i·G_0,i` opens at `r` to `Σ alpha^i·s_i(r)`, where `s_i` is claim `i`'s challenge
/// polynomial and `G_0,i` its prover's commitment to it. An IPA proof of the folded claim checks
/// every `G_0,i == <s_i, SRS>`; the rest of each claim's check is made by [`fold`], or by
/// [`triple_ipa`]'s folds.
#[derive(Clone, Debug, PartialEq)]
pub struct Folded {
    pub claim: Claim,
    /// The random linear combination's challenge.
    pub alpha: Fq,
    /// Each claim's inverse challenges, in order.
    pub challenges_inv: Vec<[Fq; LOG_N]>,
}

impl Folded {
    /// The fold of `openings`, whose relations the caller has checked.
    fn new(openings: &[Opening], alpha: Fq, r: Fq, advisor: &dyn Advisor) -> Folded {
        Folded::with_msm(openings, alpha, r, |points, scalars| {
            msm_buckets(points, scalars, advisor)
        })
    }

    /// [`Folded::new`], with the folded commitment's MSM `Σ scalars_i·points_i` made by `msm`.
    fn with_msm(
        openings: &[Opening],
        alpha: Fq,
        r: Fq,
        msm: impl FnOnce(&[Point], &[Fq]) -> Point,
    ) -> Folded {
        let mut powers = Powers::of(alpha);
        let mut g_zeros = Vec::with_capacity(openings.len());
        let mut scalars = Vec::with_capacity(openings.len());
        let mut evaluation = Fq::ZERO;
        for opening in openings {
            let power = powers.take();
            evaluation += power * evaluate_challenge_poly(&opening.rounds.challenges_inv, r);
            g_zeros.push(opening.rounds.g_zero);
            scalars.push(power);
        }
        Folded {
            claim: Claim { challenge: r, evaluation, commitment: msm(&g_zeros, &scalars) },
            alpha,
            challenges_inv: openings.iter().map(|o| o.rounds.challenges_inv).collect(),
        }
    }

    /// The coefficients of `Σ alpha^i·s_i`, the polynomial that the folded claim opens.
    pub fn polynomial(&self) -> alloc::boxed::Box<[Fq; N]> {
        let mut combined = zeros();
        let mut scaled = zeros();
        let mut power = Fq::ONE;
        for (i, challenges_inv) in self.challenges_inv.iter().enumerate() {
            if i == 0 {
                challenge_poly(challenges_inv, power, &mut combined);
            } else {
                challenge_poly(challenges_inv, power, &mut scaled);
                for (c, s) in combined.iter_mut().zip(scaled.iter()) {
                    *c += *s;
                }
            }
            power *= self.alpha;
        }
        combined
    }
}

/// Folds the claims into one ([`Folded`]), after checking each claim's `C_0 == a_0·G_0 + a_0·b_0·U`
/// with its prover's `G_0`, all as one random linear combination. `rho` (the combination's),
/// `alpha` and `r` are drawn from SHA-256 of every claim and its proof ([`Challenges`]), so after
/// every `G_0`. Each claim costs its transcript, its points in one MSM and an evaluation of its
/// challenge polynomial, but none of the SRS.
pub fn fold<A: Advisor + ?Sized>(
    claims: &[(Claim, &[Fr])],
    advisor: &A,
) -> Result<Folded, VerifyError> {
    let dynamic: &dyn Advisor = &advisor;
    if claims.is_empty() {
        return Err(VerifyError::Malformed("no IPA claims to fold"));
    }
    fold_openings(&read_all(claims, dynamic)?, &Challenges::new(claims), dynamic)
}

/// [`fold`] of openings, with `challenges` drawn after everything their checks read.
fn fold_openings(
    openings: &[Opening],
    challenges: &Challenges,
    advisor: &dyn Advisor,
) -> Result<Folded, VerifyError> {
    let (rho, alpha, r) = challenges.fold();
    let mut weights = Powers::of(rho);
    let mut terms = Terms::new(openings.len() * OPENING_TERMS);
    for opening in openings {
        terms.add_opening(opening, weights.take(), Fq::ZERO);
    }
    if !terms.sum(advisor).is_infinity() {
        return Err(VerifyError::Rejected("IPA C_0 != a_0·G_0 + a_0·b_0·U"));
    }
    Ok(Folded::new(openings, alpha, r, advisor))
}

/// The claims checked through their fold: [`fold`], then [`verify`] of the folded claim with
/// `proof`, its IPA proof ([`PROOF_FIELDS`] fields), which the claims' prover makes from
/// [`Folded::polynomial`].
pub fn verify_folded<A: Advisor + ?Sized>(
    claims: &[(Claim, &[Fr])],
    proof: &[Fr],
    advisor: &A,
) -> Result<(), VerifyError> {
    let folded = fold(claims, advisor)?;
    verify(&folded.claim, proof, advisor)
}

/// Fields as bb writes them, 32 big-endian bytes each.
fn fields(bytes: &[u8]) -> Result<Vec<Fr>, VerifyError> {
    let (words, rest) = bytes.as_chunks::<32>();
    if !rest.is_empty() {
        return Err(VerifyError::Malformed("length is not a multiple of 32 bytes"));
    }
    words
        .iter()
        .map(|w| {
            Fr::from_be_bytes_canonical(w).ok_or(VerifyError::Malformed("field not canonical"))
        })
        .collect()
}

/// A claim with its proof as the guests receive them: the claim's [`CLAIM_FIELDS`] fields
/// ([`Claim::from_fields`]), then the proof's [`PROOF_FIELDS`], each as 32 big-endian bytes, as bb
/// writes fields.
pub fn decode(bytes: &[u8]) -> Result<(Claim, Vec<Fr>), VerifyError> {
    if bytes.len() != ENCODED_BYTES {
        return Err(VerifyError::Malformed("encoded IPA claim length"));
    }
    let fields = fields(bytes)?;
    let (claim, proof) = fields.split_at(CLAIM_FIELDS);
    let claim = Claim::from_fields(&core::array::from_fn(|i| claim[i]))?;
    Ok((claim, proof.to_vec()))
}

/// An IPA proof's fields as [`decode_proof`] reads them: 32 big-endian bytes each.
pub fn encode_proof(proof: &[Fr]) -> Vec<u8> {
    proof.iter().flat_map(Fr::to_be_bytes).collect()
}

/// An IPA proof of [`PROOF_FIELDS`] fields, each as 32 big-endian bytes.
pub fn decode_proof(bytes: &[u8]) -> Result<Vec<Fr>, VerifyError> {
    if bytes.len() != PROOF_FIELDS * 32 {
        return Err(VerifyError::Malformed("encoded IPA proof length"));
    }
    fields(bytes)
}

/// The SHA-256 of the claims' fields ([`Claim::to_fields`]), in order, each as 32 big-endian
/// bytes: what the guests commit for the claims they verified.
pub fn digest(claims: &[Claim]) -> [u8; 32] {
    let mut bytes = Vec::with_capacity(claims.len() * CLAIM_FIELDS * 32);
    for claim in claims {
        for field in claim.to_fields() {
            bytes.extend_from_slice(&field.to_be_bytes());
        }
    }
    sha256(&bytes)
}

/// Verifies encoded claims ([`decode`]) and returns their [`digest`]: one claim with [`verify`],
/// several with [`verify_combined`].
pub fn verify_encoded<A: Advisor + ?Sized>(
    encoded: &[&[u8]],
    advisor: &A,
) -> Result<[u8; 32], VerifyError> {
    let decoded = decode_all(encoded)?;
    let claims: Vec<(Claim, &[Fr])> =
        decoded.iter().map(|(claim, proof)| (*claim, proof.as_slice())).collect();
    match claims.as_slice() {
        [(claim, proof)] => verify(claim, proof, advisor)?,
        _ => verify_combined(&claims, advisor)?,
    }
    Ok(digest_of(&decoded))
}

/// Verifies encoded claims ([`decode`]) through their fold ([`verify_folded`]), with
/// `folded_proof` the folded claim's IPA proof ([`decode_proof`]), and returns their [`digest`].
pub fn verify_encoded_folded<A: Advisor + ?Sized>(
    encoded: &[&[u8]],
    folded_proof: &[u8],
    advisor: &A,
) -> Result<[u8; 32], VerifyError> {
    let decoded = decode_all(encoded)?;
    let claims: Vec<(Claim, &[Fr])> =
        decoded.iter().map(|(claim, proof)| (*claim, proof.as_slice())).collect();
    verify_folded(&claims, &decode_proof(folded_proof)?, advisor)?;
    Ok(digest_of(&decoded))
}

fn decode_all(encoded: &[&[u8]]) -> Result<Vec<(Claim, Vec<Fr>)>, VerifyError> {
    encoded.iter().map(|bytes| decode(bytes)).collect()
}

fn digest_of(decoded: &[(Claim, Vec<Fr>)]) -> [u8; 32] {
    let claims: Vec<Claim> = decoded.iter().map(|(claim, _)| *claim).collect();
    digest(&claims)
}

/// Where a tx base proof file (bb's `proof` of a rollup circuit with `RollupIO`) holds its IPA
/// claim: `RollupIO`'s public inputs start the file, the pairing points (8 fields) then the claim.
const TX_BASE_CLAIM_START: usize = 8;

/// The claim and the IPA proof of a tx base proof file, encoded as [`decode`] reads them: the
/// claim from the file's `RollupIO` public inputs, the proof from its last [`PROOF_FIELDS`] fields.
pub fn encode_tx_base_proof(proof_file: &[u8]) -> Result<Vec<u8>, VerifyError> {
    let (words, rest) = proof_file.as_chunks::<32>();
    if !rest.is_empty() || words.len() < TX_BASE_CLAIM_START + CLAIM_FIELDS + PROOF_FIELDS {
        return Err(VerifyError::Malformed("tx base proof length"));
    }
    let claim = &words[TX_BASE_CLAIM_START..TX_BASE_CLAIM_START + CLAIM_FIELDS];
    let proof = &words[words.len() - PROOF_FIELDS..];
    Ok(claim.iter().chain(proof).flatten().copied().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ark_ec::{AffineRepr, CurveGroup, VariableBaseMSM};
    use ark_ff::{BigInteger, PrimeField};
    use aztec_crypto::advice::{BatchedSlopeRecorder, InPlace, SlopeRecorder, SlopeTape};

    fn to_ark(p: &Point) -> ark_grumpkin::Affine {
        if p.is_infinity() {
            ark_grumpkin::Affine::zero()
        } else {
            let coordinate = |v: Fr| ark_grumpkin::Fq::from_be_bytes_mod_order(&v.to_be_bytes());
            ark_grumpkin::Affine::new_unchecked(coordinate(p.x), coordinate(p.y))
        }
    }

    fn from_ark(p: ark_grumpkin::Affine) -> Point {
        match p.xy() {
            Some((x, y)) => {
                let coordinate = |v: ark_grumpkin::Fq| {
                    let bytes: [u8; 32] =
                        v.into_bigint().to_bytes_be().try_into().unwrap_or_default();
                    Fr::from_be_bytes_canonical(&bytes).unwrap_or_default()
                };
                Point::new(coordinate(x), coordinate(y))
            }
            None => Point::INFINITY,
        }
    }

    fn ark_scalar(s: &Fq) -> ark_grumpkin::Fr {
        ark_grumpkin::Fr::from_be_bytes_mod_order(&s.to_be_bytes())
    }

    /// `<scalars, SRS>` with arkworks.
    fn reference(scalars: &[Fq; N]) -> Point {
        let bases: Vec<_> = srs::table().iter().map(|entries| to_ark(&entries[0])).collect();
        let scalars: Vec<_> = scalars.iter().map(ark_scalar).collect();
        from_ark(ark_grumpkin::Projective::msm(&bases, &scalars).unwrap_or_default().into_affine())
    }

    /// A deterministic sequence of field elements.
    fn pseudo_random(seed: u64) -> impl FnMut() -> Fq {
        let mut state = sha256(&seed.to_le_bytes());
        move || {
            state = sha256(&state);
            let mut bytes = state;
            bytes[0] &= 0x1f;
            Fq::from_be_bytes_canonical(&bytes).unwrap_or_default()
        }
    }

    #[test]
    fn the_table_holds_the_points_multiples() {
        let table = srs::table();
        assert!(table.iter().flatten().all(|p| p.is_on_curve() && !p.is_infinity()));
        // The first point of bb's file.
        assert_eq!(
            table[0][0].x.to_be_bytes()[..4],
            [0x12, 0xf2, 0x6f, 0x06],
            "the points are read in the file's order"
        );
        let step = ark_grumpkin::Fr::from(1u64 << msm::WINDOW);
        for i in [0, 1, 12345, N - 1] {
            for j in 1..msm::TABLE_WINDOWS {
                let expected = (to_ark(&table[i][j - 1]) * step).into_affine();
                assert_eq!(table[i][j], from_ark(expected), "entry ({i}, {j})");
            }
        }
    }

    #[test]
    fn srs_msm_matches_arkworks_on_random_scalars() {
        let mut next = pseudo_random(1);
        let mut scalars = zeros();
        for s in scalars.iter_mut() {
            *s = next();
        }
        assert_eq!(srs_msm(&scalars, &InPlace), reference(&scalars));
    }

    #[test]
    fn srs_msm_edge_cases() {
        let largest = -Fq::ONE;
        let mut scalars = zeros();
        // All zero.
        assert_eq!(srs_msm(&scalars, &InPlace), Point::INFINITY);
        // One term.
        scalars[5] = Fq::ONE;
        assert_eq!(srs_msm(&scalars, &InPlace), srs::table()[5][0]);
        // All one, all the largest scalar, and a repeated scalar with zeros between.
        for value in [Fq::ONE, largest] {
            let all =
                alloc::vec![value; N].into_boxed_slice().try_into().unwrap_or_else(|_| zeros());
            assert_eq!(srs_msm(&all, &InPlace), reference(&all));
        }
        let mut next = pseudo_random(2);
        let repeated = next();
        let mut sparse = zeros();
        for (i, s) in sparse.iter_mut().enumerate() {
            *s = match i % 3 {
                0 => repeated,
                1 => Fq::ZERO,
                _ => largest,
            };
        }
        assert_eq!(srs_msm(&sparse, &InPlace), reference(&sparse));
    }

    /// The slopes of `srs_msm(scalars)` as the guest asks for them (`SlopeRecorder`, which asks
    /// for each one) and as the host records them in batches, after checking that both give the
    /// same point and that the guest's code takes the recorded slopes to it.
    fn slopes_both_ways(scalars: &[Fq; N]) -> usize {
        let reference = SlopeRecorder::new(InPlace);
        let point = srs_msm(scalars, &reference);
        let batched = BatchedSlopeRecorder::new(InPlace);
        assert_eq!(srs_msm(scalars, &batched), point);
        let (reference, batched) = (reference.into_slopes(), batched.into_slopes());
        assert_eq!(batched, reference);
        assert_eq!(srs_msm(scalars, &SlopeTape::new(InPlace, &batched)), point);
        batched.len()
    }

    #[test]
    fn batched_slopes_are_the_guests_on_random_scalars() {
        let mut next = pseudo_random(1);
        let mut scalars = zeros();
        for s in scalars.iter_mut() {
            *s = next();
        }
        // About 557k slopes: those of the fills and of the two passes' weighted sums.
        assert!(slopes_both_ways(&scalars) > 500_000);
    }

    #[test]
    fn batched_slopes_are_the_guests_on_edge_cases() {
        let largest = -Fq::ONE;
        let mut scalars = zeros();
        assert_eq!(slopes_both_ways(&scalars), 0);
        scalars[5] = Fq::ONE;
        assert_eq!(slopes_both_ways(&scalars), 0);
        scalars[6] = largest;
        slopes_both_ways(&scalars);
        for value in [Fq::ONE, largest] {
            let all =
                alloc::vec![value; N].into_boxed_slice().try_into().unwrap_or_else(|_| zeros());
            slopes_both_ways(&all);
        }
        let mut next = pseudo_random(2);
        let repeated = next();
        let mut sparse = zeros();
        for (i, s) in sparse.iter_mut().enumerate() {
            *s = match i % 3 {
                0 => repeated,
                1 => Fq::ZERO,
                _ => largest,
            };
        }
        slopes_both_ways(&sparse);
    }

    #[test]
    fn challenge_poly_matches_its_evaluation() {
        let mut next = pseudo_random(3);
        let challenges_inv: [Fq; LOG_N] = core::array::from_fn(|_| next());
        let r = next();
        let mut s = zeros();
        challenge_poly(&challenges_inv, Fq::ONE, &mut s);
        let mut value = Fq::ZERO;
        for c in s.iter().rev() {
            value = value * r + *c;
        }
        assert_eq!(value, evaluate_challenge_poly(&challenges_inv, r));
        let scale = next();
        let mut scaled = zeros();
        challenge_poly(&challenges_inv, scale, &mut scaled);
        assert!(scaled.iter().zip(s.iter()).all(|(a, b)| *a == scale * *b));
    }
}
