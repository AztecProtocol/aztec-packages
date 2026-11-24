//! The TripleIPA check of Chonk proofs (`aztec_ipa::triple_ipa`: one opening, the fold of their
//! claims, and the fold of claims left as their terms with the host's advice) against real proofs:
//! the committed vectors always (`testdata/chonk-sha256`, made with bb's default SHA-256 transcript),
//! and every flow of a directory made by `scripts/gen_chonk_vectors.sh` when
//! `AZTEC_CHONK_VECTORS_DIR` names one.

use std::path::Path;

use aztec_chonk::proof::fields_from_bytes;
use aztec_chonk::{DeferredTripleIpa, HidingVk, Oracle};
use aztec_crypto::advice::{InPlace, SlopeTape};
use aztec_crypto::{Fq, Fr, Point};
use aztec_epoch::EpochError;
use aztec_epoch_chonk::{TripleIpaTail, check_triple_ipa};
use aztec_ipa::triple_ipa::{
    self, AdvisedOpening, PROOF_FIELDS as TRIPLE_IPA_PROOF_FIELDS, verify_folded,
    verify_folded_advised,
};
use aztec_ipa_prover::{
    folded_advised_slopes, folded_triple_ipa_slopes, prove_folded_advised, prove_folded_triple_ipa,
};
use aztec_tests::{read, testdata_dir};

const PRIVATE_ONLY: &str = "ecdsar1+transfer_0_recursions+sponsored_fpc";
const PUBLIC: &str = "ecdsar1+transfer_0_recursions+private_fpc";

/// The committed vectors' directories, each with its transcript's oracle.
const COMMITTED: [(&str, Oracle); 1] = [("chonk-sha256", Oracle::Sha256)];

fn load(dir: &Path) -> (HidingVk, Vec<Fr>) {
    let vk = HidingVk::from_bytes(&read(&dir.join("vk")))
        .unwrap_or_else(|e| panic!("{}: bad VK: {e:?}", dir.display()));
    let proof = fields_from_bytes(&read(&dir.join("proof")))
        .unwrap_or_else(|e| panic!("{}: bad proof: {e:?}", dir.display()));
    (vk, proof)
}

/// The TripleIPA opening of the proof in `dir`, which reduces with `oracle`.
fn opening(dir: &Path, oracle: Oracle) -> DeferredTripleIpa {
    let (vk, proof) = load(dir);
    aztec_chonk::reduce(&vk, &proof, oracle, &InPlace)
        .unwrap_or_else(|e| panic!("{}: does not reduce: {e:?}", dir.display()))
        .triple_ipa
}

/// The TripleIPA opening of the proof in `dir` with its claim left as its terms, its proof's
/// binding challenge and the host's advice.
fn advised(dir: &Path, oracle: Oracle) -> AdvisedOpening {
    let (vk, proof) = load(dir);
    let reduced = aztec_chonk::reduce_deferred(&vk, &proof, oracle, &InPlace)
        .unwrap_or_else(|e| panic!("{}: does not reduce: {e:?}", dir.display()));
    let advice = triple_ipa::advice(&reduced.triple_ipa, oracle, &InPlace)
        .unwrap_or_else(|e| panic!("{}: no advice: {e:?}", dir.display()));
    AdvisedOpening { opening: reduced.triple_ipa, binding: reduced.pairing_terms.binding, advice }
}

fn committed(dir: &str, oracle: Oracle, flows: &[&str]) -> Vec<DeferredTripleIpa> {
    flows.iter().map(|flow| opening(&testdata_dir().join(dir).join(flow), oracle)).collect()
}

/// The oracles but `oracle`.
fn others(oracle: Oracle) -> impl Iterator<Item = Oracle> {
    Oracle::ALL.into_iter().filter(move |o| *o != oracle)
}

/// Where the TripleIPA proof holds its parts: three cross-sums of two fields each, then the IPA
/// proof's `L_j` and `R_j` (two fields each) for 15 rounds, `G_0` and `a_0`.
const CROSS_F_SHIFT: usize = 0;
const L_7_Y: usize = 6 + 4 * 7 + 1;
const A_0: usize = TRIPLE_IPA_PROOF_FIELDS - 2;

fn flip_low_bit(proof: &mut [Fr], at: usize) {
    let mut limbs = proof[at].to_canonical_limbs();
    limbs[0] ^= 1;
    proof[at] = Fr::from_canonical_limbs(limbs).expect("still below the modulus");
}

fn negated(p: &Point) -> Point {
    Point::new(p.x, -p.y)
}

/// Openings that must be rejected, each with what was changed: one field of each part of the
/// proof (a cross-sum's low limb, `a_0`'s, and an `L_j` negated, still on the curve), each of the
/// claim's evaluations and challenges, a commitment negated, and a proof one field short.
fn tampered(opening: &DeferredTripleIpa) -> Vec<(&'static str, DeferredTripleIpa)> {
    let mut variants = Vec::new();
    let mut with = |name, change: &dyn Fn(&mut DeferredTripleIpa)| {
        let mut bad = opening.clone();
        change(&mut bad);
        assert_ne!(&bad, opening, "{name}");
        variants.push((name, bad));
    };
    with("a cross-sum", &|o| flip_low_bit(&mut o.proof, CROSS_F_SHIFT));
    with("a_0", &|o| flip_low_bit(&mut o.proof, A_0));
    with("L_7", &|o| o.proof[L_7_Y] = -o.proof[L_7_Y]);
    with("the proof's length", &|o| {
        o.proof.pop();
    });
    with("the unshifted evaluation", &|o| o.claim.unshifted_evaluation += Fq::ONE);
    with("the shifted evaluation", &|o| o.claim.shifted_evaluation += Fq::ONE);
    with("the univariate evaluation", &|o| o.claim.univariate_evaluation += Fq::ONE);
    with("the univariate challenge", &|o| o.claim.univariate_challenge += Fq::ONE);
    with("the multilinear challenge", &|o| o.claim.multilinear_challenge[3] += Fq::ONE);
    with("the shifted commitment", &|o| {
        o.claim.shifted_commitment = negated(&o.claim.shifted_commitment);
    });
    variants
}

/// Each committed vector's TripleIPA proof proves its claim, as `bb verify` checks it, with its
/// transcript's oracle and no other.
#[test]
fn committed_vectors_verify_with_their_transcripts_only() {
    for (dir, oracle) in COMMITTED {
        for (flow, o) in
            [PRIVATE_ONLY, PUBLIC].iter().zip(committed(dir, oracle, &[PRIVATE_ONLY, PUBLIC]))
        {
            assert_eq!(o.proof.len(), TRIPLE_IPA_PROOF_FIELDS, "{dir}/{flow}");
            assert_eq!(triple_ipa::verify(&o, oracle, &InPlace), Ok(()), "{dir}/{flow}");
            for other in others(oracle) {
                let verdict = triple_ipa::verify(&o, other, &InPlace);
                assert!(verdict.is_err(), "{dir}/{flow}: accepted with the {other:?} transcript");
            }
        }
    }
}

#[test]
fn tampered_openings_are_rejected() {
    for (dir, oracle) in COMMITTED {
        let [o] = &committed(dir, oracle, &[PUBLIC])[..] else { unreachable!() };
        for (name, bad) in tampered(o) {
            let verdict = triple_ipa::verify(&bad, oracle, &InPlace);
            assert!(verdict.is_err(), "{dir}: {name} was accepted");
        }
    }
}

/// Several openings checked through their fold, with the host's proof of the folded claim, with or
/// without the slopes it records; another fold's proof, the other transcripts and any one changed
/// member are rejected.
#[test]
fn folded_openings_verify_and_reject_a_bad_member_or_proof() {
    for (dir, oracle) in COMMITTED {
        let openings = committed(dir, oracle, &[PRIVATE_ONLY, PUBLIC, PRIVATE_ONLY]);
        let proof = prove_folded_triple_ipa(&openings, oracle, 4).expect("the openings fold");
        assert_eq!(verify_folded(&openings, oracle, &proof, &InPlace), Ok(()), "{dir}");
        for other in others(oracle) {
            assert!(verify_folded(&openings, other, &proof, &InPlace).is_err(), "{dir}: {other:?}");
        }
        let one = prove_folded_triple_ipa(&openings[..1], oracle, 4).expect("one opening folds");
        assert_eq!(verify_folded(&openings[..1], oracle, &one, &InPlace), Ok(()));
        assert!(verify_folded(&openings, oracle, &one, &InPlace).is_err(), "{dir}");
        let slopes =
            folded_triple_ipa_slopes(&openings, oracle, &proof).expect("the fold verifies");
        let tape = SlopeTape::new(InPlace, &slopes);
        assert_eq!(verify_folded(&openings, oracle, &proof, &tape), Ok(()), "{dir}");
        for (name, bad) in tampered(&openings[1]) {
            let mut set = openings.clone();
            set[1] = bad;
            assert!(prove_folded_triple_ipa(&set, oracle, 4).is_err(), "{dir}: {name} is proven");
            let verdict = verify_folded(&set, oracle, &proof, &InPlace);
            assert!(verdict.is_err(), "{dir}: a fold with a changed {name} verifies");
        }
    }
}

/// Advised openings that must be rejected in a fold, each with what was changed: each advised point
/// alone (negated, still on the curve), the advice of another proof, a point and a scalar of the
/// claim's terms, and an evaluation of the claim.
fn tampered_advice(openings: &[AdvisedOpening]) -> Vec<(String, Vec<AdvisedOpening>)> {
    let mut variants = Vec::new();
    let mut with = |name: String, change: &dyn Fn(&mut Vec<AdvisedOpening>)| {
        let mut bad = openings.to_vec();
        change(&mut bad);
        assert_ne!(bad, openings, "{name}");
        variants.push((name, bad));
    };
    for k in 0..4 {
        with(format!("advised point {k}"), &|o| o[1].advice[k] = negated(&o[1].advice[k]));
    }
    with("another proof's advice".into(), &|o| o[1].advice = o[0].advice);
    with("a point of the terms".into(), &|o| {
        let points = &mut o[1].opening.claim.points;
        points[100] = negated(&points[100]);
    });
    with("a scalar of the terms".into(), &|o| o[1].opening.claim.scalars[2][100] += Fq::ONE);
    with("the unshifted evaluation".into(), &|o| {
        o[1].opening.claim.unshifted_evaluation += Fq::ONE;
    });
    variants
}

/// The host's advice is the claim's commitments as the in-place reduction computes them, and
/// advised openings verify through their fold with the host's proof, with or without its slopes.
/// Each change of [`tampered_advice`] is rejected, by the host's prover and by the verifier.
#[test]
fn advised_openings_fold_and_reject_wrong_advice() {
    for (dir, oracle) in COMMITTED {
        let flows = [PRIVATE_ONLY, PUBLIC, PRIVATE_ONLY];
        let openings: Vec<_> = flows
            .iter()
            .map(|flow| advised(&testdata_dir().join(dir).join(flow), oracle))
            .collect();
        let [in_place] = &committed(dir, oracle, &[PUBLIC])[..] else { unreachable!() };
        let claim = &in_place.claim;
        let commitments =
            [claim.unshifted_commitment, claim.shifted_commitment, claim.univariate_commitment];
        assert_eq!(openings[1].advice[..3], commitments, "{dir}");

        let proof = prove_folded_advised(&openings, oracle, 4).expect("the openings fold");
        assert_eq!(verify_folded_advised(&openings, oracle, &proof, &InPlace), Ok(()), "{dir}");
        for other in others(oracle) {
            let verdict = verify_folded_advised(&openings, other, &proof, &InPlace);
            assert!(verdict.is_err(), "{dir}: {other:?}");
        }
        let slopes = folded_advised_slopes(&openings, oracle, &proof).expect("the fold verifies");
        let tape = SlopeTape::new(InPlace, &slopes);
        assert_eq!(verify_folded_advised(&openings, oracle, &proof, &tape), Ok(()), "{dir}");
        for (name, bad) in tampered_advice(&openings) {
            assert!(prove_folded_advised(&bad, oracle, 4).is_err(), "{dir}: {name} is proven");
            let verdict = verify_folded_advised(&bad, oracle, &proof, &InPlace);
            assert!(verdict.is_err(), "{dir}: a fold with {name} changed verifies");
        }
    }
}

/// The epoch program's check of the fold takes the proof's SRS MSM slopes exactly: without them,
/// and with slopes beyond the MSM's, the input is refused, and with the MSM's own it passes.
#[test]
fn the_epoch_checks_the_folds_slopes_exactly() {
    let oracle = Oracle::Sha256;
    let openings: Vec<_> = [PRIVATE_ONLY, PUBLIC]
        .iter()
        .map(|flow| advised(&testdata_dir().join("chonk-sha256").join(flow), oracle))
        .collect();
    let proof = prove_folded_advised(&openings, oracle, 4).expect("the openings fold");
    let bytes = aztec_ipa::encode_proof(&proof);
    let slopes = folded_advised_slopes(&openings, oracle, &proof).expect("the fold verifies");
    let check = |slopes: &[[u64; 4]]| {
        check_triple_ipa(&openings, oracle, &TripleIpaTail { proof: &bytes, slopes }, &InPlace)
    };

    assert_eq!(check(&slopes), Ok(()));
    assert_eq!(check(&[]), Err(EpochError::Input("an IPA proof without its SRS MSM's slopes")));
    let mut more = slopes.clone();
    more.push([1, 2, 3, 4]);
    assert_eq!(check(&more), Err(EpochError::Input("slopes beyond the SRS MSM's")));

    let empty = |slopes: &[[u64; 4]]| {
        check_triple_ipa(&[], oracle, &TripleIpaTail { proof: &[], slopes }, &InPlace)
    };
    assert_eq!(empty(&[]), Ok(()));
    assert_eq!(empty(&[[1, 2, 3, 4]]), Err(EpochError::Input("slopes beyond the SRS MSM's")));
}

/// The environment variable naming a directory of vectors made by `scripts/gen_chonk_vectors.sh`.
const VECTORS_DIR_VAR: &str = "AZTEC_CHONK_VECTORS_DIR";

#[test]
fn generated_vectors_verify() {
    let Some(dir) = std::env::var_os(VECTORS_DIR_VAR) else {
        eprintln!(
            "{VECTORS_DIR_VAR} is not set: skipping the generated Chonk vectors (see scripts/gen_chonk_vectors.sh)"
        );
        return;
    };
    let mut flows: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", Path::new(&dir).display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.join("proof").is_file() && path.join("vk").is_file())
        .collect();
    flows.sort();
    assert!(!flows.is_empty(), "no vectors in {}", Path::new(&dir).display());
    let oracle = Oracle::Sha256;
    let openings: Vec<_> = flows.iter().map(|flow| opening(flow, oracle)).collect();
    for (flow, o) in flows.iter().zip(&openings) {
        assert_eq!(triple_ipa::verify(o, oracle, &InPlace), Ok(()), "{}", flow.display());
        eprintln!("ok {}", flow.display());
    }
    let proof = prove_folded_triple_ipa(&openings, oracle, 8).expect("the openings fold");
    assert_eq!(verify_folded(&openings, oracle, &proof, &InPlace), Ok(()));
    eprintln!("ok: the fold of all {}", openings.len());
    let advised: Vec<_> = flows.iter().map(|flow| advised(flow, oracle)).collect();
    let proof = prove_folded_advised(&advised, oracle, 8).expect("the advised openings fold");
    assert_eq!(verify_folded_advised(&advised, oracle, &proof, &InPlace), Ok(()));
    eprintln!("ok: the advised fold of all {}", advised.len());
}
