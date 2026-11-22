//! The files that the tests of other components read, exported from the committed epoch fixture
//! (`testdata/epoch`): each committed file equals what its `avm-sim epoch` command writes.

use std::path::PathBuf;

use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_crypto::advice::InPlace;
use avm_sim_epoch::input::{EpochInput, FrameReader};
use avm_sim_epoch_honk::HonkEpoch;
use avm_sim_kzg::vectors::{self, Block};
use avm_sim_tests::{repo_root, testdata_dir};

fn fixture_dir() -> PathBuf {
    testdata_dir().join("epoch")
}

/// Fails, naming the command that writes `path`, unless the file holds `expected`.
fn assert_current(path: &str, expected: &str, command: &str) {
    let full = repo_root().join(path);
    let committed = std::fs::read_to_string(&full).unwrap_or_else(|e| {
        panic!("{}: {e}; write it with `{command}` in avm-simulator-rs", full.display())
    });
    assert!(
        committed == expected,
        "{path} is stale: write it with `{command}` in avm-simulator-rs"
    );
}

#[test]
fn the_nodes_blob_opening_vectors_are_current() {
    let cases = vectors::cases(&fixture_dir()).expect("the cases");
    let file = vectors::file(&cases).expect("the vectors");
    assert_current(
        vectors::PATH,
        &file,
        &format!(
            "cargo run --release -p avm-sim-cli -- epoch blob-vectors testdata/epoch -o ../{}",
            vectors::PATH
        ),
    );
}

#[test]
fn the_l1_contracts_epoch_program_values_are_current() {
    let frames = avm_sim_epoch_honk::fixture::load(&fixture_dir()).expect("the fixture loads");
    let input = EpochInput::<HonkEpoch>::read(&mut FrameReader::new(&frames)).expect("reads");
    let route = HonkEpoch::compiled_in().expect("the tx base VKs parse");
    let outcome = avm_sim_epoch::run(&input, &route, &ArkworksPairing::new(), &InPlace)
        .expect("the fixture runs");
    let file = avm_sim_epoch::l1_fixture::file(&fixture_dir(), &outcome).expect("the file");
    assert_current(
        avm_sim_epoch::l1_fixture::PATH,
        &file,
        &format!(
            "cargo run --release -p avm-sim-cli -- epoch l1-fixture testdata/epoch -o ../{}",
            avm_sim_epoch::l1_fixture::PATH
        ),
    );
}

/// The vectors' fixture case is the program's opening of the fixture's blobs: the same blob data,
/// challenges, `alpha`s, `D` and `E`.
#[test]
fn the_blob_vectors_fixture_case_is_the_programs_opening() {
    let frames = avm_sim_epoch_honk::fixture::load(&fixture_dir()).expect("the fixture loads");
    let input = EpochInput::<HonkEpoch>::read(&mut FrameReader::new(&frames)).expect("reads");
    let route = HonkEpoch::compiled_in().expect("the tx base VKs parse");
    let outcome = avm_sim_epoch::run(&input, &route, &ArkworksPairing::new(), &InPlace)
        .expect("the fixture runs");

    let case = &vectors::cases(&fixture_dir()).expect("the cases")[0];
    let values = vectors::compute(case).expect("the values");
    assert_eq!(case.checkpoints.len(), outcome.transition.blobs.len());
    for (k, (blocks, v)) in case.checkpoints.iter().zip(&values.checkpoints).enumerate() {
        let data = &outcome.transition.blobs[k];
        let fields: Vec<_> = blocks.iter().flat_map(Block::fields).collect();
        assert_eq!(fields, data.fields[..data.fields.len() - 1], "checkpoint {k}");
        assert_eq!(Some(&v.end_marker), data.fields.last());
        assert_eq!(v.block_hashes, data.block_hashes);
        assert_eq!(v.data_hash, data.data_hash);
        let (challenges, alpha) = &outcome.blob_challenges[k];
        assert_eq!(
            (&v.z, &v.ys, &v.gamma, &v.alpha),
            (&challenges.z, &challenges.ys, &challenges.gamma, alpha)
        );
        let hints = &input.header.checkpoints[k];
        let commitments: Vec<_> =
            hints.blob_commitments.iter().map(|c| c.to_g1().expect("a point")).collect();
        assert_eq!(v.commitments, commitments);
        assert_eq!(Some(v.q), hints.blob_proof.to_g1());
    }
    assert_eq!((values.d, values.e), (outcome.output.blob_d, outcome.output.blob_e));
}
