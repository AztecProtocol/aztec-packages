//! The TripleIPA check of Chonk proofs (`avm_sim_ipa::verify_triple_ipa`, and through their fold)
//! against real proofs: the committed vectors always (`testdata/chonk` with Poseidon2 transcripts,
//! `testdata/chonk-keccak` with Keccak ones), and every flow of a directory made by
//! `scripts/gen_chonk_vectors.sh` when `AVM_SIM_CHONK_VECTORS_DIR` names one, with the transcript
//! `BB_CHONK_TRANSCRIPT` selects.

use std::path::Path;

use avm_sim_chonk::proof::fields_from_bytes;
use avm_sim_chonk::{DeferredTripleIpa, HidingVk, Oracle};
use avm_sim_crypto::advice::{InPlace, SlopeTape};
use avm_sim_crypto::{Fq, Fr, Point};
use avm_sim_ipa::prover::{folded_triple_ipa_slopes, prove_folded_triple_ipa};
use avm_sim_ipa::{TRIPLE_IPA_PROOF_FIELDS, verify_folded_triple_ipa, verify_triple_ipa};
use avm_sim_tests::{read, testdata_dir};

const PRIVATE_ONLY: &str = "ecdsar1+transfer_0_recursions+sponsored_fpc";
const PUBLIC: &str = "ecdsar1+transfer_0_recursions+private_fpc";

/// The committed vectors' directories, each with its transcript's oracle.
const COMMITTED: [(&str, Oracle); 2] =
    [("chonk", Oracle::Poseidon2), ("chonk-keccak", Oracle::Keccak)];

/// The TripleIPA opening of the proof in `dir`, which reduces with `oracle`.
fn opening(dir: &Path, oracle: Oracle) -> DeferredTripleIpa {
    let vk = HidingVk::from_bytes(&read(&dir.join("vk")))
        .unwrap_or_else(|e| panic!("{}: bad VK: {e:?}", dir.display()));
    let proof = fields_from_bytes(&read(&dir.join("proof")))
        .unwrap_or_else(|e| panic!("{}: bad proof: {e:?}", dir.display()));
    avm_sim_chonk::reduce(&vk, &proof, oracle, &InPlace)
        .unwrap_or_else(|e| panic!("{}: does not reduce: {e:?}", dir.display()))
        .triple_ipa
}

fn committed(dir: &str, oracle: Oracle, flows: &[&str]) -> Vec<DeferredTripleIpa> {
    flows.iter().map(|flow| opening(&testdata_dir().join(dir).join(flow), oracle)).collect()
}

fn other(oracle: Oracle) -> Oracle {
    match oracle {
        Oracle::Poseidon2 => Oracle::Keccak,
        Oracle::Keccak => Oracle::Poseidon2,
    }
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
/// transcript's oracle and not the other.
#[test]
fn committed_vectors_verify_with_their_transcripts_only() {
    for (dir, oracle) in COMMITTED {
        for (flow, o) in
            [PRIVATE_ONLY, PUBLIC].iter().zip(committed(dir, oracle, &[PRIVATE_ONLY, PUBLIC]))
        {
            assert_eq!(o.proof.len(), TRIPLE_IPA_PROOF_FIELDS, "{dir}/{flow}");
            assert_eq!(verify_triple_ipa(&o, oracle, &InPlace), Ok(()), "{dir}/{flow}");
            let verdict = verify_triple_ipa(&o, other(oracle), &InPlace);
            assert!(verdict.is_err(), "{dir}/{flow}: accepted with the other transcript");
        }
    }
}

#[test]
fn tampered_openings_are_rejected() {
    for (dir, oracle) in COMMITTED {
        let [o] = &committed(dir, oracle, &[PUBLIC])[..] else { unreachable!() };
        for (name, bad) in tampered(o) {
            let verdict = verify_triple_ipa(&bad, oracle, &InPlace);
            assert!(verdict.is_err(), "{dir}: {name} was accepted");
        }
    }
}

/// Several openings checked through their fold, with the host's proof of the folded claim, with or
/// without the slopes it records; another fold's proof, the other transcript and any one changed
/// member are rejected.
#[test]
fn folded_openings_verify_and_reject_a_bad_member_or_proof() {
    for (dir, oracle) in COMMITTED {
        let openings = committed(dir, oracle, &[PRIVATE_ONLY, PUBLIC, PRIVATE_ONLY]);
        let proof = prove_folded_triple_ipa(&openings, oracle, 4).expect("the openings fold");
        assert_eq!(verify_folded_triple_ipa(&openings, oracle, &proof, &InPlace), Ok(()), "{dir}");
        assert!(verify_folded_triple_ipa(&openings, other(oracle), &proof, &InPlace).is_err());
        let one = prove_folded_triple_ipa(&openings[..1], oracle, 4).expect("one opening folds");
        assert_eq!(verify_folded_triple_ipa(&openings[..1], oracle, &one, &InPlace), Ok(()));
        assert!(verify_folded_triple_ipa(&openings, oracle, &one, &InPlace).is_err(), "{dir}");
        if oracle != avm_sim_chonk::PROGRAM_ORACLE {
            continue;
        }
        let slopes =
            folded_triple_ipa_slopes(&openings, oracle, &proof).expect("the fold verifies");
        let tape = SlopeTape::new(InPlace, &slopes);
        assert_eq!(verify_folded_triple_ipa(&openings, oracle, &proof, &tape), Ok(()), "{dir}");
        for (name, bad) in tampered(&openings[1]) {
            let mut set = openings.clone();
            set[1] = bad;
            assert!(prove_folded_triple_ipa(&set, oracle, 4).is_err(), "{dir}: {name} is proven");
            let verdict = verify_folded_triple_ipa(&set, oracle, &proof, &InPlace);
            assert!(verdict.is_err(), "{dir}: a fold with a changed {name} verifies");
        }
    }
}

/// The environment variable naming a directory of vectors made by `scripts/gen_chonk_vectors.sh`.
const VECTORS_DIR_VAR: &str = "AVM_SIM_CHONK_VECTORS_DIR";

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
    let oracle = avm_sim_chonk::host::oracle_from_env();
    let openings: Vec<_> = flows.iter().map(|flow| opening(flow, oracle)).collect();
    for (flow, o) in flows.iter().zip(&openings) {
        assert_eq!(verify_triple_ipa(o, oracle, &InPlace), Ok(()), "{}", flow.display());
        eprintln!("ok {}", flow.display());
    }
    let proof = prove_folded_triple_ipa(&openings, oracle, 8).expect("the openings fold");
    assert_eq!(verify_folded_triple_ipa(&openings, oracle, &proof, &InPlace), Ok(()));
    eprintln!("ok: the fold of all {}", openings.len());
}
