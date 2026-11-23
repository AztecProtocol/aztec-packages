//! The IPA prover, for the host: the proof of a claim that [`crate::verify`] checks, as bb's
//! `IPA::compute_opening_proof` makes it, with arkworks' Grumpkin arithmetic. It makes the proof
//! of the claims' fold ([`crate::fold`]) that [`crate::verify_folded`] takes, and of TripleIPA
//! openings' ([`crate::triple_ipa`]).

use alloc::vec::Vec;

use std::sync::atomic::{AtomicUsize, Ordering};

use ark_ec::{AffineRepr, CurveGroup, VariableBaseMSM};
use ark_ff::{BigInteger, Field, PrimeField};
use ark_grumpkin::{Affine, Projective};
use aztec_chonk::claim::TripleIpaTerms;
use aztec_chonk::codec::Transcriptable;
use aztec_chonk::transcript::{Oracle, Transcript};
use aztec_chonk::{DeferredTripleIpa, VerifyError};
use aztec_crypto::advice::{BatchedSlopeRecorder, InPlace};
use aztec_crypto::{Fq, Fr, Point};

use crate::triple_ipa::{self, AdvisedOpening};
use crate::{Claim, Folded, LOG_N, N, PROOF_FIELDS, fold, srs};

type Scalar = ark_grumpkin::Fr;

/// The IPA proof ([`PROOF_FIELDS`] fields) that `polynomial`, whose commitment is
/// `claim.commitment`, evaluates to `claim.evaluation` at `claim.challenge`. Each round halves the
/// vectors with the classical fold: `a' = a_lo + u·a_hi`, `b' = b_lo + u^-1·b_hi` and
/// `G' = G_lo + u^-1·G_hi`, the generators' fold on `threads` threads.
pub fn prove(claim: &Claim, polynomial: &[Fq; N], threads: usize) -> Vec<Fr> {
    let mut t = Transcript::new(Oracle::Poseidon2);
    t.add_to_hash_buffer("IPA:commitment", &claim.commitment);
    t.add_to_hash_buffer("IPA:challenge", &claim.challenge);
    t.add_to_hash_buffer("IPA:evaluation", &claim.evaluation);
    let generator_challenge: Fq = t.challenge("IPA:generator_challenge");
    let aux_generator = affine(&Point::GENERATOR) * scalar(&generator_challenge);

    let mut a: Vec<Scalar> = polynomial.iter().map(scalar).collect();
    let x = scalar(&claim.challenge);
    let mut b: Vec<Scalar> =
        core::iter::successors(Some(Scalar::from(1u64)), |p| Some(*p * x)).take(N).collect();
    let mut g: Vec<Affine> = srs::table().iter().map(|entries| affine(&entries[0])).collect();

    let mut proof = Vec::with_capacity(PROOF_FIELDS);
    for round in 0..LOG_N {
        let len = N >> round;
        let half = len / 2;
        let (a_lo, a_hi) = a[..len].split_at(half);
        let (b_lo, b_hi) = b[..len].split_at(half);
        let (g_lo, g_hi) = g[..len].split_at(half);
        let (l, r) = std::thread::scope(|s| {
            let l = s.spawn(|| msm(g_hi, a_lo) + aux_generator * inner_product(a_lo, b_hi));
            let r = msm(g_lo, a_hi) + aux_generator * inner_product(a_hi, b_lo);
            (l.join().unwrap_or_else(|_| panic!("the L_j thread panicked")), r)
        });
        for p in [l, r] {
            let p = point(p.into_affine());
            t.add_to_hash_buffer("IPA:L_R", &p);
            p.to_fields(&mut proof);
        }
        let [u] = t.short_challenges::<Fq>(&["IPA:round_challenge"])[..] else {
            unreachable!("one label, one challenge")
        };
        let u = scalar(&u);
        let u_inv = u.inverse().unwrap_or_else(|| panic!("a round challenge is zero"));
        for i in 0..half {
            let (a_hi, b_hi) = (a[half + i], b[half + i]);
            a[i] += u * a_hi;
            b[i] += u_inv * b_hi;
        }
        fold_generators(&mut g[..len], u_inv, threads);
    }
    point(g[0]).to_fields(&mut proof);
    fq(a[0]).to_fields(&mut proof);
    proof
}

/// [`crate::fold`] of the claims, natively, and the IPA proof of the folded claim
/// ([`prove`]), for [`crate::verify_folded`].
pub fn prove_folded(claims: &[(Claim, &[Fr])], threads: usize) -> Result<Vec<Fr>, VerifyError> {
    Ok(prove_fold(&fold(claims, &InPlace)?, threads))
}

/// [`prove_folded`] for TripleIPA openings ([`triple_ipa::fold`]), for
/// [`triple_ipa::verify_folded`].
pub fn prove_folded_triple_ipa(
    openings: &[DeferredTripleIpa],
    oracle: Oracle,
    threads: usize,
) -> Result<Vec<Fr>, VerifyError> {
    Ok(prove_fold(&triple_ipa::fold(openings, oracle, &InPlace)?, threads))
}

/// [`prove_folded`] for advised TripleIPA openings ([`triple_ipa::fold_advised`]), for
/// [`triple_ipa::verify_folded_advised`].
pub fn prove_folded_advised(
    openings: &[AdvisedOpening],
    oracle: Oracle,
    threads: usize,
) -> Result<Vec<Fr>, VerifyError> {
    Ok(prove_fold(&fold_advised(openings, oracle)?, threads))
}

/// [`triple_ipa::fold_advised`] on the host, the fold that [`prove_fold`] and
/// [`folded_claim_slopes`] take, so that a prover folds once for both: the openings' transcripts
/// are read by one thread for each core ([`parallel_map`]), and the fold's two MSMs (the check of
/// the advice and the folded commitment) are arkworks' parallel ones.
pub fn fold_advised(openings: &[AdvisedOpening], oracle: Oracle) -> Result<Folded, VerifyError> {
    let reads =
        parallel_map(openings.len(), |i| triple_ipa::read_advised(&openings[i], oracle, &InPlace))
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
    triple_ipa::fold_advised_reads(openings, reads, |points, scalars| {
        let bases: Vec<Affine> = points.iter().map(affine).collect();
        let scalars: Vec<Scalar> = scalars.iter().map(scalar).collect();
        point(msm(&bases, &scalars).into_affine())
    })
}

/// `f(0), ..., f(len - 1)`, in that order, computed by one thread for each core, each taking the
/// next index not taken yet. Each thread runs `f` in a rayon pool of its own with one thread:
/// `f` calls arkworks' MSMs, which split into rayon tasks, and on a pool shared by all the
/// threads small MSMs would spend more on handing out tasks, and on their waiting tasks taking
/// other indices' work, than on the multiplications.
pub fn parallel_map<T: Send>(len: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(len.max(1));
    let next = AtomicUsize::new(0);
    let mut results: Vec<(usize, T)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let pool = rayon::ThreadPoolBuilder::new()
                        .num_threads(1)
                        .build()
                        .unwrap_or_else(|e| panic!("a thread pool: {e}"));
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= len {
                            return done;
                        }
                        done.push((i, pool.install(|| f(i))));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|_| panic!("a worker thread panicked")))
            .collect()
    });
    results.sort_unstable_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, value)| value).collect()
}

/// The IPA proof of a fold's claim ([`prove`] of [`folded_polynomial`]), on `threads` threads.
pub fn prove_fold(folded: &Folded, threads: usize) -> Vec<Fr> {
    prove(&folded.claim, &folded_polynomial(folded, threads), threads)
}

/// [`Folded::polynomial`] on `threads` threads: each takes a run of the openings and sums their
/// challenge polynomials with their powers of `alpha`, and the threads' sums are added. Field
/// arithmetic is exact, so the result is the same.
pub fn folded_polynomial(folded: &Folded, threads: usize) -> alloc::boxed::Box<[Fq; N]> {
    let openings = folded.challenges_inv.len();
    let run = openings.div_ceil(threads.clamp(1, openings.max(1))).max(1);
    let partial_sums: Vec<_> = std::thread::scope(|scope| {
        let mut power = Fq::ONE;
        let mut workers = Vec::new();
        for challenges in folded.challenges_inv.chunks(run) {
            let first = power;
            for _ in challenges {
                power *= folded.alpha;
            }
            workers.push(scope.spawn(move || {
                let mut sum = crate::zeros();
                let mut scaled = crate::zeros();
                let mut power = first;
                for (i, challenges_inv) in challenges.iter().enumerate() {
                    let target = if i == 0 { &mut sum } else { &mut scaled };
                    crate::challenge_poly(challenges_inv, power, target);
                    if i > 0 {
                        for (c, s) in sum.iter_mut().zip(scaled.iter()) {
                            *c += *s;
                        }
                    }
                    power *= folded.alpha;
                }
                sum
            }));
        }
        workers
            .into_iter()
            .map(|w| w.join().unwrap_or_else(|_| panic!("a worker thread panicked")))
            .collect()
    });
    let mut sums = partial_sums.into_iter();
    let mut combined = sums.next().unwrap_or_else(crate::zeros);
    for sum in sums {
        for (c, s) in combined.iter_mut().zip(sum.iter()) {
            *c += *s;
        }
    }
    combined
}

/// [`triple_ipa::advice`] on the host: the same three commitments and `C`, each as one arkworks
/// MSM instead of the guest's bucket method.
pub fn advice(
    opening: &DeferredTripleIpa<TripleIpaTerms>,
    oracle: Oracle,
) -> Result<triple_ipa::Advice, VerifyError> {
    let terms = &opening.claim;
    let points: Vec<Affine> = terms.points.iter().map(affine).collect();
    let commitments = terms.scalars.each_ref().map(|scalars| {
        let scalars: Vec<Scalar> = scalars.iter().map(scalar).collect();
        point(msm(&points, &scalars).into_affine())
    });
    let claim = terms.claim(commitments);
    let combined = |claim: &aztec_chonk::claim::TripleIpaClaim, zetas: &[Fq; 3]| {
        let bases = [
            affine(&claim.unshifted_commitment),
            affine(&claim.shifted_commitment),
            affine(&claim.univariate_commitment),
        ];
        point(msm(&bases, &zetas.map(|z| scalar(&z))).into_affine())
    };
    let (reduced, _) = triple_ipa::read(&claim, &opening.proof, oracle, combined, &InPlace)?;
    let [unshifted, shifted, univariate] = commitments;
    Ok([unshifted, shifted, univariate, reduced.commitment])
}

/// The slopes [`crate::verify_folded`] asks its advisor for when the advisor gives slopes, in
/// order: a native run of it with [`BatchedSlopeRecorder`] (which records the same list as
/// [`aztec_crypto::advice::SlopeRecorder`], faster), for a guest to run it with the same claims and
/// proof and a [`aztec_crypto::advice::SlopeTape`] of these slopes.
pub fn folded_slopes(
    claims: &[(Claim, &[Fr])],
    proof: &[Fr],
) -> Result<Vec<[u64; 4]>, VerifyError> {
    let recorder = BatchedSlopeRecorder::new(InPlace);
    crate::verify_folded(claims, proof, &recorder)?;
    Ok(recorder.into_slopes())
}

/// [`folded_slopes`] for TripleIPA openings: those of [`triple_ipa::verify_folded`].
pub fn folded_triple_ipa_slopes(
    openings: &[DeferredTripleIpa],
    oracle: Oracle,
    proof: &[Fr],
) -> Result<Vec<[u64; 4]>, VerifyError> {
    let recorder = BatchedSlopeRecorder::new(InPlace);
    triple_ipa::verify_folded(openings, oracle, proof, &recorder)?;
    Ok(recorder.into_slopes())
}

/// [`folded_slopes`] for advised TripleIPA openings: those of
/// [`triple_ipa::verify_folded_advised`].
pub fn folded_advised_slopes(
    openings: &[AdvisedOpening],
    oracle: Oracle,
    proof: &[Fr],
) -> Result<Vec<[u64; 4]>, VerifyError> {
    folded_claim_slopes(&fold_advised(openings, oracle)?.claim, proof)
}

/// The slopes of [`crate::verify`] of a folded claim and its IPA proof: what
/// [`folded_advised_slopes`] records after its fold, for a fold made once.
pub fn folded_claim_slopes(claim: &Claim, proof: &[Fr]) -> Result<Vec<[u64; 4]>, VerifyError> {
    let recorder = BatchedSlopeRecorder::new(InPlace);
    crate::verify(claim, proof, &recorder)?;
    Ok(recorder.into_slopes())
}

/// `g_lo[i] = g_lo[i] + u_inv·g_hi[i]` for the two halves of `g`, on `threads` threads.
fn fold_generators(g: &mut [Affine], u_inv: Scalar, threads: usize) {
    let half = g.len() / 2;
    let (lo, hi) = g.split_at_mut(half);
    let chunk = half.div_ceil(threads.max(1));
    std::thread::scope(|s| {
        for (lo, hi) in lo.chunks_mut(chunk).zip(hi.chunks(chunk)) {
            s.spawn(move || {
                let folded: Vec<Projective> =
                    lo.iter().zip(hi).map(|(l, h)| *h * u_inv + l).collect();
                lo.copy_from_slice(&Projective::normalize_batch(&folded));
            });
        }
    });
}

fn msm(bases: &[Affine], scalars: &[Scalar]) -> Projective {
    Projective::msm(bases, scalars).unwrap_or_else(|_| panic!("as many scalars as bases"))
}

fn inner_product(a: &[Scalar], b: &[Scalar]) -> Scalar {
    a.iter().zip(b).map(|(a, b)| *a * b).sum()
}

/// A Grumpkin scalar in arkworks' form.
pub(crate) fn scalar(v: &Fq) -> Scalar {
    Scalar::from_be_bytes_mod_order(&v.to_be_bytes())
}

fn fq(v: Scalar) -> Fq {
    let bytes: [u8; 32] = v.into_bigint().to_bytes_be().try_into().unwrap_or_default();
    Fq::from_be_bytes_canonical(&bytes).unwrap_or_default()
}

/// A Grumpkin point in arkworks' form.
pub(crate) fn affine(p: &Point) -> Affine {
    if p.is_infinity() {
        Affine::zero()
    } else {
        let coordinate = |v: Fr| ark_grumpkin::Fq::from_be_bytes_mod_order(&v.to_be_bytes());
        Affine::new_unchecked(coordinate(p.x), coordinate(p.y))
    }
}

/// A Grumpkin point from arkworks' form.
pub(crate) fn point(p: Affine) -> Point {
    match p.xy() {
        Some((x, y)) => {
            let coordinate = |v: ark_grumpkin::Fq| {
                let bytes: [u8; 32] = v.into_bigint().to_bytes_be().try_into().unwrap_or_default();
                Fr::from_be_bytes_canonical(&bytes).unwrap_or_default()
            };
            Point::new(coordinate(x), coordinate(y))
        }
        None => Point::INFINITY,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{srs_msm, verify, zeros};

    /// A claim about a pseudo-random polynomial, with the polynomial.
    fn random_claim() -> (Claim, alloc::boxed::Box<[Fq; N]>) {
        let mut state = aztec_crypto::sha256(b"prover");
        let mut next = || {
            state = aztec_crypto::sha256(&state);
            let mut bytes = state;
            bytes[0] &= 0x1f;
            Fq::from_be_bytes_canonical(&bytes).unwrap_or_default()
        };
        let mut polynomial = zeros();
        for c in polynomial.iter_mut() {
            *c = next();
        }
        let challenge = next();
        let evaluation = polynomial.iter().rev().fold(Fq::ZERO, |v, c| v * challenge + *c);
        let claim = Claim { challenge, evaluation, commitment: srs_msm(&polynomial, &InPlace) };
        (claim, polynomial)
    }

    #[test]
    fn a_proof_of_a_random_polynomial_verifies() {
        let (claim, polynomial) = random_claim();
        let proof = prove(&claim, &polynomial, 4);
        assert_eq!(verify(&claim, &proof, &InPlace), Ok(()));
        let wrong = Claim { evaluation: claim.evaluation + Fq::ONE, ..claim };
        assert!(verify(&wrong, &prove(&wrong, &polynomial, 4), &InPlace).is_err());
    }

    #[test]
    fn the_proof_does_not_depend_on_the_threads() {
        let (claim, polynomial) = random_claim();
        let proof = prove(&claim, &polynomial, 1);
        for threads in [2, 7, 32] {
            assert_eq!(prove(&claim, &polynomial, threads), proof, "{threads} threads");
        }
    }

    #[test]
    fn the_folded_polynomial_does_not_depend_on_the_threads() {
        let mut state = aztec_crypto::sha256(b"folded polynomial");
        let mut next = || {
            state = aztec_crypto::sha256(&state);
            let mut bytes = state;
            bytes[0] &= 0x1f;
            Fq::from_be_bytes_canonical(&bytes).unwrap_or_default()
        };
        let challenges_inv: Vec<[Fq; LOG_N]> =
            (0..13).map(|_| core::array::from_fn(|_| next())).collect();
        let alpha = next();
        let claim = Claim { challenge: next(), evaluation: next(), commitment: Point::GENERATOR };
        let folded = Folded { claim, alpha, challenges_inv };
        let expected = folded.polynomial();
        for threads in [1, 2, 4, 7, 13, 32] {
            assert!(folded_polynomial(&folded, threads) == expected, "{threads} threads");
        }
    }
}
