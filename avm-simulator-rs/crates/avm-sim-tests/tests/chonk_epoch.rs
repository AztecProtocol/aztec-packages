//! The chonk-epoch program (`avm_sim_epoch_chonk`) on the committed fixture of `testdata/epoch`,
//! whose transactions hold their Chonk proofs (`chonk_proof`, Poseidon2 transcripts, as the PXE
//! proved them for the tx bases) beside their tx base proofs.
//!
//! The fixture's node computed Poseidon2 tx hashes, as the tx bases do; chonk-epoch computes the
//! node's SHA-256 ones (`compute_tx_hash`). So its route verifies the fixture's proofs, to the tx
//! bases' outputs but for the tx hash, and the program then rejects the epoch at its first public
//! transaction, whose AVM input holds the old hash.

use std::path::PathBuf;

use avm_sim_chonk::Oracle;
use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_crypto::advice::InPlace;
use avm_sim_epoch::fixture::Loaded;
use avm_sim_epoch::input::{EpochInput, Frame, FrameReader};
use avm_sim_epoch::kernel::compute_tx_hash;
use avm_sim_epoch::{EpochError, Outcome, Route};
use avm_sim_epoch_chonk::ChonkEpoch;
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

/// Verifying the Chonk proofs, with one pairing check for all, gives each tx base's output with
/// the node's tx hash in place of the tx base's: the kernel's public inputs and the anchor block
/// header's hash are the tx base's, and the tx hash is [`compute_tx_hash`] of the kernel's.
#[test]
fn the_kernel_outputs_are_the_tx_bases_with_the_sha256_tx_hash() {
    let loaded = loaded();
    let frames = frames(&loaded);
    let input = EpochInput::<ChonkEpoch>::read(&mut FrameReader::new(&frames)).expect("reads");
    let outputs = route().verify(&input, &ArkworksPairing::new(), &InPlace).expect("verifies");
    let tx_bases = loaded.tx_files(&["public_inputs"]).expect("the tx bases' public inputs");
    let kinds = loaded.header.txs().map(|(_, kind)| kind);
    assert_eq!(outputs.len(), 10);
    for (i, ((kind, output), tx_base)) in kinds.zip(&outputs).zip(&tx_bases).enumerate() {
        let tx_base = avm_sim_chonk::proof::fields_from_bytes(&tx_base[0]).expect("fields");
        let n = kind.kernel_length();
        assert_eq!(output.len(), n + 2, "tx {i}");
        assert_eq!(output[..n], tx_base[..n], "tx {i}: the kernel's public inputs");
        assert_eq!(Ok(output[n]), compute_tx_hash(kind, &output[..n]), "tx {i}: the tx hash");
        assert_ne!(output[n], tx_base[n], "tx {i}: the tx base's Poseidon2 tx hash");
        assert_eq!(output[n + 1], tx_base[n + 1], "tx {i}: the anchor block header's hash");
    }
}

/// A public transaction's AVM input holds the fixture's Poseidon2 tx hash, which is not the one
/// the program computes.
#[test]
fn an_avm_input_with_another_tx_hash_is_rejected() {
    assert_eq!(run(&frames(&loaded()), &route()).err(), Some(EpochError::Mismatch("tx hash")));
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
