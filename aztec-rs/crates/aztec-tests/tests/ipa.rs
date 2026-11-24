//! The IPA check against real claims: those of the tx base proofs of `testdata/honk` and of the
//! ten in `testdata/ipa/txs` (`$AZTEC_EPOCH_FIXTURE`, an absolute path to a fixture directory with
//! `txs/<n>/proof`, if set, in their place).

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;

use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::Fr;
use aztec_crypto::advice::{InPlace, SlopeTape};
use aztec_honk::HonkVk;
use aztec_honk::codec::words;
use aztec_ipa::{
    CLAIM_FIELDS, Claim, decode, encode_proof, encode_tx_base_proof, verify_encoded,
    verify_encoded_folded,
};
use aztec_tests::{read, testdata_dir};

fn tx_base_proofs_dir() -> PathBuf {
    std::env::var_os("AZTEC_EPOCH_FIXTURE")
        .map(PathBuf::from)
        .unwrap_or_else(|| testdata_dir().join("ipa"))
}

/// The tx base proof directories: `testdata/honk`'s two, then the others', in order.
fn proof_dirs() -> Vec<PathBuf> {
    let honk = testdata_dir().join("honk");
    let mut dirs = vec![honk.join("private-only"), honk.join("public")];
    let txs = tx_base_proofs_dir().join("txs");
    let mut epoch: Vec<(u32, PathBuf)> = std::fs::read_dir(&txs)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", txs.display()))
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            Some((path.file_name()?.to_str()?.parse().ok()?, path))
        })
        .collect();
    epoch.sort();
    dirs.extend(epoch.into_iter().map(|(_, dir)| dir));
    dirs
}

/// Each directory's claim and IPA proof, encoded as the guests receive them.
fn encoded(dirs: &[PathBuf]) -> Vec<Vec<u8>> {
    dirs.iter()
        .map(|dir| {
            encode_tx_base_proof(&read(&dir.join("proof")))
                .unwrap_or_else(|e| panic!("{}: {e:?}", dir.display()))
        })
        .collect()
}

fn verifies(items: &[Vec<u8>]) -> Result<[u8; 32], String> {
    let items: Vec<&[u8]> = items.iter().map(Vec::as_slice).collect();
    verify_encoded(&items, &InPlace).map_err(|e| format!("{e:?}"))
}

/// The field at `index` of an encoded claim with its proof.
fn field(item: &[u8], index: usize) -> Fr {
    let word: &[u8; 32] = item[32 * index..32 * index + 32].try_into().expect("32 bytes");
    Fr::from_be_bytes_canonical(word).expect("canonical")
}

fn set_field(item: &mut [u8], index: usize, value: Fr) {
    item[32 * index..32 * index + 32].copy_from_slice(&value.to_be_bytes());
}

/// The point whose coordinates are the fields at `index` and `index + 1`, negated: still on the
/// curve.
fn negate_point(item: &mut [u8], index: usize) {
    set_field(item, index + 1, -field(item, index + 1));
}

/// Flips the lowest bit of the field at `index`: for the low limb of a scalar, a value still in
/// range.
fn flip_low_bit(item: &mut [u8], index: usize) {
    item[32 * index + 31] ^= 1;
}

/// The fields of an encoded claim with its proof: the claim's challenge, evaluation and commitment,
/// then each round's `L_j` and `R_j`, `G_0` and `a_0`.
const CHALLENGE: usize = 0;
const EVALUATION: usize = 2;
const COMMITMENT: usize = 4;
const L_0: usize = CLAIM_FIELDS;
const L_7: usize = CLAIM_FIELDS + 4 * 7;
const R_14: usize = CLAIM_FIELDS + 4 * 14 + 2;
const G_0: usize = CLAIM_FIELDS + 4 * 15;
const A_0: usize = G_0 + 2;

#[test]
fn the_claim_and_proof_are_those_the_honk_verifier_returns() {
    for kind in ["private-only", "public"] {
        let dir = testdata_dir().join("honk").join(kind);
        let vk = HonkVk::from_bytes(&read(&dir.join("vk"))).expect("the VK decodes");
        let public_inputs = read(&dir.join("public_inputs"));
        let proof = read(&dir.join("proof"));
        let reduced = aztec_honk::verify(
            &vk,
            words(&public_inputs).expect("words"),
            words(&proof).expect("words"),
            &ArkworksPairing::new(),
            &InPlace,
        )
        .expect("the proof verifies");
        let item = encode_tx_base_proof(&proof).expect("the claim and proof extract");
        let claim = aztec_ipa::decode(&item).expect("decodes").0;
        assert_eq!(claim.to_fields(), reduced.rollup_io.ipa_claim.fields, "{kind}");
        assert_eq!(claim.commitment, reduced.rollup_io.ipa_claim.commitment, "{kind}");
        assert_eq!(&item[32 * CLAIM_FIELDS..], reduced.ipa_proof.concat().as_slice(), "{kind}");
    }
}

#[test]
fn every_claim_verifies() {
    let dirs = proof_dirs();
    for (dir, item) in dirs.iter().zip(encoded(&dirs)) {
        verifies(&[item]).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    }
}

/// A change to an encoded claim with its proof.
type Tamper = fn(&mut Vec<u8>);

#[test]
fn tampered_claims_and_proofs_are_rejected() {
    let item = encoded(&proof_dirs()[..1]).remove(0);
    let tampered: [(&str, Tamper); 8] = [
        ("an L_j", |i| negate_point(i, L_7)),
        ("the first L_j", |i| negate_point(i, L_0)),
        ("an R_j", |i| negate_point(i, R_14)),
        ("G_0", |i| negate_point(i, G_0)),
        ("a_0", |i| flip_low_bit(i, A_0)),
        ("the evaluation", |i| flip_low_bit(i, EVALUATION)),
        ("the challenge", |i| flip_low_bit(i, CHALLENGE)),
        ("the commitment", |i| negate_point(i, COMMITMENT)),
    ];
    for (what, tamper) in tampered {
        let mut bad = item.clone();
        tamper(&mut bad);
        assert!(verifies(&[bad]).is_err(), "a changed {what} is accepted");
    }
}

#[test]
fn batches_accept_valid_sets_and_reject_one_bad_member() {
    let items = encoded(&proof_dirs());
    let one = verifies(&items[..1]).expect("one claim verifies");
    let two = verifies(&items[..2]).expect("two claims verify");
    assert_ne!(one, two, "the digest covers every claim");
    verifies(&items).expect("all the claims verify as one batch");

    let mut bad_a_0 = items[..3].to_vec();
    flip_low_bit(&mut bad_a_0[2], A_0);
    assert!(verifies(&bad_a_0).is_err(), "a batch with a changed a_0 is accepted");
    let mut bad_g_0 = items[..3].to_vec();
    negate_point(&mut bad_g_0[1], G_0);
    assert!(verifies(&bad_g_0).is_err(), "a batch with a changed G_0 is accepted");
    let mut bad_l = items[..2].to_vec();
    negate_point(&mut bad_l[0], L_7);
    assert!(verifies(&bad_l).is_err(), "a batch with a changed L_j is accepted");
}

/// The claims and IPA proofs of encoded items.
fn decoded(items: &[Vec<u8>]) -> Vec<(Claim, Vec<Fr>)> {
    items.iter().map(|item| decode(item).expect("decodes")).collect()
}

fn claims(decoded: &[(Claim, Vec<Fr>)]) -> Vec<(Claim, &[Fr])> {
    decoded.iter().map(|(claim, proof)| (*claim, proof.as_slice())).collect()
}

/// The IPA proof of the items' fold, as the host makes it, encoded.
fn folded_proof(items: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    let decoded = decoded(items);
    aztec_ipa::prover::prove_folded(&claims(&decoded), 4)
        .map(|proof| encode_proof(&proof))
        .map_err(|e| format!("{e:?}"))
}

fn verifies_folded(items: &[Vec<u8>], proof: &[u8]) -> Result<[u8; 32], String> {
    let items: Vec<&[u8]> = items.iter().map(Vec::as_slice).collect();
    verify_encoded_folded(&items, proof, &InPlace).map_err(|e| format!("{e:?}"))
}

#[test]
fn bbs_batch_check_accepts_the_claims_and_rejects_a_bad_member() {
    let decoded = decoded(&encoded(&proof_dirs()));
    aztec_ipa::verify_batch(&claims(&decoded), &InPlace).expect("the claims verify");
    let mut bad = decoded[..3].to_vec();
    let g_0_y = G_0 + 1 - CLAIM_FIELDS;
    bad[1].1[g_0_y] = -bad[1].1[g_0_y];
    assert!(aztec_ipa::verify_batch(&claims(&bad), &InPlace).is_err(), "a changed G_0");
}

#[test]
fn folded_claims_verify_and_reject_a_bad_member_or_proof() {
    let items = encoded(&proof_dirs());
    let proof = folded_proof(&items).expect("the claims fold");
    let digest = verifies_folded(&items, &proof).expect("the fold verifies");
    assert_eq!(Ok(digest), verifies(&items), "both methods commit the same digest");

    let one = folded_proof(&items[..1]).expect("one claim folds");
    verifies_folded(&items[..1], &one).expect("one claim's fold verifies");
    assert!(verifies_folded(&items, &one).is_err(), "another fold's proof is accepted");
    let mut bad_proof = proof.clone();
    flip_low_bit(&mut bad_proof, 4 * 15 + 2);
    assert!(verifies_folded(&items, &bad_proof).is_err(), "a changed folded a_0 is accepted");

    for (what, tamper) in [
        ("a_0", (|i| flip_low_bit(i, A_0)) as Tamper),
        ("G_0", |i| negate_point(i, G_0)),
        ("L_j", |i| negate_point(i, L_7)),
        ("the evaluation", |i| flip_low_bit(i, EVALUATION)),
    ] {
        let mut bad = items[..3].to_vec();
        tamper(&mut bad[1]);
        assert!(folded_proof(&bad).is_err(), "a fold with a changed {what} is proven");
        assert!(verifies_folded(&bad, &proof).is_err(), "a fold with a changed {what} verifies");
    }
}

/// The slopes the host records for the fold's SRS MSM replay, and a changed one is rejected.
#[test]
fn recorded_slopes_replay_and_a_changed_one_is_rejected() {
    let decoded = decoded(&encoded(&proof_dirs()));
    let claims = claims(&decoded);
    let proof = aztec_ipa::prover::prove_folded(&claims, 4).expect("the claims fold");
    let slopes = aztec_ipa::prover::folded_slopes(&claims, &proof).expect("the fold verifies");
    assert!(slopes.len() > 500_000, "one slope for each bucket addition: {}", slopes.len());
    let tape = SlopeTape::new(InPlace, &slopes);
    aztec_ipa::verify_folded(&claims, &proof, &tape).expect("the slopes replay");

    let mut changed = slopes.clone();
    changed[1000][0] ^= 1;
    let replay = std::panic::catch_unwind(AssertUnwindSafe(|| {
        aztec_ipa::verify_folded(&claims, &proof, &SlopeTape::new(InPlace, &changed))
    }));
    assert!(replay.is_err(), "a changed slope is accepted");
}
