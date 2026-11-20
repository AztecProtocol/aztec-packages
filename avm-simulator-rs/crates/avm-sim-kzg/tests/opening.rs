//! The blob evaluation and the opening scheme against c-kzg, on synthetic blob data.

use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::InPlace;
use avm_sim_crypto::bls12_381::blob::BlobPoint;
use avm_sim_crypto::bls12_381::{G1, Scalar};
use avm_sim_epoch::blobs::{Accumulator, Challenges, CheckpointData, DataChain, blobs_hash};
use avm_sim_kzg::{Opening, commitment, commitments, open, proof, verify};

fn fields(n: u64, seed: u64) -> Vec<Fr> {
    (0..n).map(|i| Fr::from_u64(i * i + seed)).collect()
}

/// A checkpoint whose blocks hold `blocks` fields each.
fn checkpoint(blocks: &[u64], seed: u64) -> CheckpointData {
    let mut chain = DataChain::new();
    for (b, n) in blocks.iter().enumerate() {
        chain.absorb(&fields(*n, seed + 1000 * b as u64));
        chain.end_block();
    }
    chain.end_checkpoint().expect("ends with a block")
}

/// Folds each checkpoint, with its hints, in order, and returns L1's verdict on `D` and `E`.
fn check(checkpoints: &[(&CheckpointData, &Opening)]) -> bool {
    let mut acc = Accumulator::default();
    for (data, opening) in checkpoints {
        let challenges = Challenges::new(data, &opening.commitments, &InPlace).expect("challenges");
        acc.fold(&challenges, &opening.commitments, &opening.proof);
    }
    let (d, e) = acc.finish(&InPlace);
    verify(&d, &e).expect("the library accepts the points")
}

fn honest(data: &CheckpointData) -> Opening {
    open(&data.fields, data).expect("opens")
}

#[test]
fn evaluation_matches_the_library() {
    let z = Scalar::from_be_bytes_31(&[0x3b; 31]);
    for blob in [fields(4096, 7), fields(100, 7), vec![Fr::ZERO; 4096], vec![Fr::ZERO; 3]] {
        let point = BlobPoint::new(z, blob.len(), &InPlace).expect("not a root of unity");
        let (_, y) = proof(&blob, &z).expect("the library evaluates");
        assert_eq!(point.evaluate(&blob), y, "{} fields", blob.len());
    }
}

/// Commitments and `blobs_hash` from `blob-lib` (`getBlobsPerL1Block`, `computeBlobsHash`), for
/// blobs of the fields `i² + 7`.
#[test]
fn commitments_and_blobs_hash_match_blob_lib() {
    let cases: [(u64, &[&str], &str); 2] = [
        (
            10,
            &[
                "851c4460782c286cb606a9ecad03a4600e1ac36c7449075cedae303fe7caffcc8cb7855635466222f5c9562f82d519a4",
            ],
            "006439cec845d69895102cf8a06f6890a8bc58819fcd999c205db68b695864c9",
        ),
        (
            5000,
            &[
                "9557ada58d1ea7f48806d66720bb05d148ce52dfab866d26b638e3c838db4d390a37ff3ea7fedf29e9c9181b3ea9e589",
                "a2952318d51268accc3869e0fd49d5b955623c1850b6ce60a3ce68754542d524305330b9eac03666ad600f775bf119ca",
            ],
            "00a50f01748fa4da70496e98d1fe4fd5cc560330ccfcda91a6ae1d73fd8c8073",
        ),
    ];
    for (n, expected, hash) in cases {
        let cs = commitments(&fields(n, 7)).expect("commits");
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let got: Vec<String> = cs.iter().map(|c| hex(&c.compress())).collect();
        assert_eq!(got, expected, "{n} fields");
        assert_eq!(hex(&blobs_hash(&cs).to_be_bytes()), hash, "{n} fields");
    }
}

#[test]
fn the_empty_blob_commits_to_infinity() {
    assert_eq!(commitment(&[Fr::ZERO; 5]).expect("commits"), G1::INFINITY);
}

#[test]
fn honest_openings_pass() {
    let one_blob = checkpoint(&[30, 50], 1);
    let three_blobs = checkpoint(&[4000, 4000, 300], 2);
    assert_eq!(three_blobs.blob_count(), 3);
    let small = checkpoint(&[7], 3);
    assert!(check(&[(&one_blob, &honest(&one_blob))]));
    assert!(check(&[(&three_blobs, &honest(&three_blobs))]));
    assert!(check(&[
        (&one_blob, &honest(&one_blob)),
        (&three_blobs, &honest(&three_blobs)),
        (&small, &honest(&small)),
    ]));
}

/// The data availability property: blobs that differ from the program's data in one field fail,
/// whatever slot it is in.
#[test]
fn published_blobs_that_differ_from_the_data_fail() {
    let data = checkpoint(&[4000, 4000, 300], 2);
    let other = checkpoint(&[12], 9);
    for index in [0, 4095, 4096, data.fields.len() - 1] {
        let mut published = data.fields.clone();
        published[index] += Fr::ONE;
        let opening = open(&published, &data).expect("opens");
        assert!(!check(&[(&data, &opening)]), "field {index}");
        assert!(!check(&[(&other, &honest(&other)), (&data, &opening)]), "field {index}, second");
    }
}

#[test]
fn a_wrong_proof_fails() {
    let data = checkpoint(&[100], 4);
    let mut opening = honest(&data);
    opening.proof = opening.proof.add(&G1::GENERATOR, &InPlace);
    assert!(!check(&[(&data, &opening)]));
    let opening = Opening { proof: G1::INFINITY, ..honest(&data) };
    assert!(!check(&[(&data, &opening)]));
}

#[test]
fn swapped_commitments_fail() {
    let data = checkpoint(&[4000, 4000, 300], 2);
    let mut opening = honest(&data);
    opening.commitments.swap(0, 2);
    assert!(!check(&[(&data, &opening)]));
}

/// `D` and `E` must come from the same checkpoints. A checkpoint the program leaves out entirely
/// still gives a valid pair, since each honest checkpoint adds a zero term: what binds the
/// checkpoints the program opened to L1's is its output's checkpoint header hashes.
#[test]
fn d_and_e_of_different_checkpoints_fail() {
    let a = checkpoint(&[20], 5);
    let b = checkpoint(&[40], 6);
    let fold = |list: &[&CheckpointData]| {
        let mut acc = Accumulator::default();
        for data in list {
            let opening = honest(data);
            let challenges = Challenges::new(data, &opening.commitments, &InPlace).expect("ok");
            acc.fold(&challenges, &opening.commitments, &opening.proof);
        }
        acc.finish(&InPlace)
    };
    let both = fold(&[&a, &b]);
    let first = fold(&[&a]);
    assert!(verify(&both.0, &both.1).expect("verifies"));
    assert!(!verify(&both.0, &first.1).expect("verifies"));
    assert!(!verify(&first.0, &both.1).expect("verifies"));
    let only_b = fold(&[&b]);
    assert!(verify(&only_b.0, &only_b.1).expect("verifies"));
}
