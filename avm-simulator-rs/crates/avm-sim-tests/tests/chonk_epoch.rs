//! The chonk-epoch program (`avm_sim_epoch_chonk`) on the committed fixture of `testdata/epoch`,
//! whose transactions hold their Chonk proofs (`chonk_proof`, Poseidon2 transcripts, as the PXE
//! proved them for the tx bases) beside their tx base proofs: both routes run the same epoch.

use std::path::PathBuf;

use avm_sim_chonk::Oracle;
use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_crypto::advice::InPlace;
use avm_sim_epoch::fixture::Loaded;
use avm_sim_epoch::input::{EpochInput, Frame, FrameReader};
use avm_sim_epoch::{EpochError, Outcome, Route};
use avm_sim_epoch_chonk::{ChonkEpoch, tx_base_output};
use avm_sim_epoch_honk::HonkEpoch;
use avm_sim_tests::testdata_dir;

fn fixture_dir() -> PathBuf {
    testdata_dir().join("epoch")
}

fn loaded() -> Loaded {
    avm_sim_epoch::fixture::load(&fixture_dir()).expect("the fixture loads")
}

/// The fixture's Chonk proofs' route.
fn route() -> ChonkEpoch {
    ChonkEpoch::with_oracle(Oracle::Poseidon2).expect("the hiding kernels' VKs parse")
}

fn run<R: Route>(frames: &[Frame], route: &R) -> Result<Outcome, EpochError> {
    let input = EpochInput::<R>::read(&mut FrameReader::new(frames))?;
    avm_sim_epoch::run(&input, route, &ArkworksPairing::new(), &InPlace)
}

fn frames(loaded: &Loaded) -> Vec<Frame> {
    avm_sim_epoch_chonk::fixture::frames(loaded).expect("the frames")
}

/// The first transaction's Chonk proof: the frame after the header.
const FIRST_PROOF: usize = 1;

/// Verifying the Chonk proofs, and computing the two hashes the tx bases add, gives the output
/// that verifying the tx base proofs gives.
#[test]
fn both_routes_give_the_same_output() {
    let loaded = loaded();
    let chonk = run(&frames(&loaded), &route()).expect("the chonk route runs");
    let honk_frames = avm_sim_epoch_honk::fixture::frames(&loaded).expect("the frames");
    let honk = run(&honk_frames, &HonkEpoch::compiled_in().expect("the tx base VKs parse"))
        .expect("the honk route runs");
    assert_eq!(chonk.output, honk.output);
    assert_eq!(chonk.digest, honk.digest);
    assert_eq!((chonk.private_txs, chonk.public_txs), (5, 5));
}

/// Each transaction's tx base output is its hiding kernel's, from its Chonk proof, with the tx hash
/// and the anchor block header's hash that [`tx_base_output`] computes.
#[test]
fn tx_base_output_is_each_tx_bases_public_inputs() {
    let loaded = loaded();
    let route = route();
    let kinds: Vec<_> = loaded.header.txs().map(|(_, kind)| kind).collect();
    let files = loaded.tx_files(&["chonk_proof", "public_inputs"]).expect("the files");
    for (i, (kind, files)) in kinds.iter().zip(&files).enumerate() {
        let proof = avm_sim_chonk::proof::fields_from_bytes(&files[0]).expect("a proof");
        let vk = &route.vks[kind.vk_index()];
        let reduced = avm_sim_chonk::reduce(vk, &proof, route.oracle, &InPlace).expect("reduces");
        let expected = avm_sim_chonk::proof::fields_from_bytes(&files[1]).expect("fields");
        let output = tx_base_output(*kind, reduced.public_inputs).expect("an output");
        assert_eq!(output, expected, "tx {i}");
    }
}

/// The program's oracle is Keccak: it rejects the fixture's Poseidon2 transcripts.
#[test]
fn the_programs_oracle_rejects_poseidon2_transcripts() {
    let program = ChonkEpoch::compiled_in().expect("the hiding kernels' VKs parse");
    assert_eq!(program.oracle, Oracle::Keccak);
    assert!(matches!(run(&frames(&loaded()), &program), Err(EpochError::Proof(_))));
}

#[test]
fn a_tampered_chonk_proof_is_rejected() {
    let mut frames = frames(&loaded());
    let Frame::Bytes(proof) = &mut frames[FIRST_PROOF] else { panic!("a proof is bytes") };
    // The low bit of a field in the middle of the proof, in the shared transcript.
    let at = proof.len() / 64 * 32 + 31;
    proof[at] ^= 1;
    assert!(matches!(run(&frames, &route()), Err(EpochError::Proof(_))));
}

/// With the two hiding kernels' VKs exchanged in the route, every proof is verified against the
/// VK of the other kind, and the epoch is rejected.
#[test]
fn every_proof_fails_against_the_exchanged_vks() {
    let ChonkEpoch { vks: [private, public], oracle } = route();
    let exchanged = ChonkEpoch { vks: [public, private], oracle };
    assert!(matches!(run(&frames(&loaded()), &exchanged), Err(EpochError::Proof(_))));
}
