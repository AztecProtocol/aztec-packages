//! The recorded epoch `testdata/epoch-72` (79 transactions) through the leanVM route: its
//! chonk-epoch input (`AZTEC_EPOCH72_INPUT`, which `chonk-epoch-input-builder` makes from
//! `run.bin` and `seed.bin`) with each transaction's Chonk proof and TripleIPA advice replaced by
//! its kernel public inputs and a leanVM proof of them, and no tail. The tx base outputs are the
//! Chonk route's, so the epoch's digest must be `input.out`'s, the one the chonk-epoch program
//! commits.
//!
//! With a mock proof system always; with real leanVM proofs when `AZTEC_LEANVM_FIXTURES` holds the
//! bytecodes and a proof of each transaction (`proofs/epoch-72/tx-<i>-<kind>.proof`, or
//! `proofs/tx-<i>-<kind>.proof`). Without the input, the tests say so and pass.

use std::path::{Path, PathBuf};
use std::time::Instant;

use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use aztec_epoch::input::{Frame, FrameReader, Input};
use aztec_epoch::kernel::TxKind;
use aztec_epoch::{EpochError, Outcome, Route};
use aztec_epoch_builder::file::FileFrames;
use aztec_epoch_chonk::ChonkEpoch;
use aztec_epoch_leanvm::{
    LeanVmEpoch, LeanVmVerifier, MockVerifier, PROOF_REJECTED, encode_fields, statement_digest,
};
use leanvm_epoch_input_builder::{
    KernelTx, kernel_public_inputs, kind_name, read_frames, transcode,
};

fn expected_digest() -> [u8; 32] {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/epoch-72/input.out");
    std::fs::read(path).unwrap().try_into().unwrap()
}

/// The chonk-epoch input and its transactions' kernels.
fn epoch() -> Option<(PathBuf, Input, Vec<KernelTx>)> {
    let Some(path) = std::env::var_os("AZTEC_EPOCH72_INPUT").map(PathBuf::from) else {
        eprintln!("AZTEC_EPOCH72_INPUT is not set: skipped");
        return None;
    };
    let input = Input::from_frames(&read_frames(&path).unwrap(), ChonkEpoch::TX_FRAMES).unwrap();
    let kernels = kernel_public_inputs(&input).unwrap();
    Some((path, input, kernels))
}

fn run<R: Route>(input: &Input, route: &R) -> Result<Outcome, EpochError> {
    let frames = input.to_frames()?;
    aztec_epoch::run_frames_outcome(
        &mut FrameReader::new(&frames),
        route,
        &ArkworksPairing::new(),
        &InPlace,
    )
}

fn mock_input(input: &Input, kernels: &[KernelTx]) -> Input {
    transcode(
        input,
        kernels,
        |_, tx| {
            let statement = statement_digest(tx.kind, &tx.public_inputs);
            Ok([encode_fields(&tx.public_inputs), MockVerifier::prove(tx.kind, &statement)])
        },
        Vec::new(),
    )
    .unwrap()
}

/// The Chonk route and the leanVM route (mock proofs) give the same digest, `input.out`'s.
#[test]
fn the_leanvm_route_gives_the_chonk_routes_digest_mock_proofs() {
    let Some((path, input, kernels)) = epoch() else { return };
    assert_eq!(kernels.len(), 79);
    let started = Instant::now();
    let chonk = FileFrames::read(&path).unwrap();
    let chonk = aztec_epoch::run_frames_outcome(
        &mut chonk.reader(),
        &ChonkEpoch::compiled_in().unwrap(),
        &ArkworksPairing::new(),
        &InPlace,
    )
    .unwrap();
    eprintln!(
        "chonk route: {} in {:.2} s",
        hex::encode(chonk.digest),
        started.elapsed().as_secs_f64()
    );
    assert_eq!(chonk.digest, expected_digest());

    let leanvm = mock_input(&input, &kernels);
    let started = Instant::now();
    let outcome = run(&leanvm, &LeanVmEpoch { verifier: MockVerifier }).unwrap();
    eprintln!(
        "leanVM route (mock proofs): {} in {:.2} s, {} private, {} public",
        hex::encode(outcome.digest),
        started.elapsed().as_secs_f64(),
        outcome.private_txs,
        outcome.public_txs
    );
    assert_eq!(outcome.digest, chonk.digest);
    assert_eq!(outcome.output, chonk.output);
    assert_eq!((outcome.private_txs, outcome.public_txs), (40, 39));
}

/// An epoch with one transaction's kernel changed, or two transactions' proofs swapped, is refused.
#[test]
fn a_changed_kernel_or_swapped_proofs_are_refused_mock_proofs() {
    let Some((_, input, kernels)) = epoch() else { return };
    let route = LeanVmEpoch { verifier: MockVerifier };
    let honest = mock_input(&input, &kernels);
    let mut changed = honest.clone();
    let tx = &mut changed.checkpoints[3].blocks[0].txs[0].route[0];
    let Frame::Bytes(bytes) = tx else { panic!() };
    bytes[32 * 40 + 31] ^= 1;
    assert_eq!(run(&changed, &route).err(), Some(PROOF_REJECTED));
    let same_kind: Vec<usize> =
        (0..kernels.len()).filter(|&i| kernels[i].kind == TxKind::Private).take(2).collect();
    let swapped = transcode(
        &input,
        &kernels,
        |i, tx| {
            let j = if i == same_kind[0] {
                same_kind[1]
            } else if i == same_kind[1] {
                same_kind[0]
            } else {
                i
            };
            let other = &kernels[j];
            let statement = statement_digest(other.kind, &other.public_inputs);
            Ok([encode_fields(&tx.public_inputs), MockVerifier::prove(other.kind, &statement)])
        },
        Vec::new(),
    )
    .unwrap();
    assert_eq!(run(&swapped, &route).err(), Some(PROOF_REJECTED));
}

/// The real leanVM proofs of the epoch's transactions, if the fixtures hold them all.
fn real_proofs(kernels: &[KernelTx]) -> Option<(LeanVmVerifier, Vec<Vec<u8>>)> {
    let Some(dir) = std::env::var_os("AZTEC_LEANVM_FIXTURES").map(PathBuf::from) else {
        eprintln!("AZTEC_LEANVM_FIXTURES is not set: skipped");
        return None;
    };
    let proof = |i: usize, kind: TxKind| {
        let file = format!("tx-{i}-{}.proof", kind_name(kind));
        [dir.join("proofs/epoch-72").join(&file), dir.join("proofs").join(&file)]
            .into_iter()
            .find_map(|path| std::fs::read(path).ok())
    };
    let Some(proofs) = kernels.iter().enumerate().map(|(i, tx)| proof(i, tx.kind)).collect() else {
        eprintln!(
            "the fixtures do not hold a leanVM proof of every transaction of epoch-72: skipped"
        );
        return None;
    };
    let read = |name: &str| std::fs::read(dir.join("bytecode").join(name)).unwrap();
    let verifier = LeanVmVerifier::from_bytes(&read("private.bin"), &read("public.bin")).unwrap();
    Some((verifier, proofs))
}

/// THE test: the epoch through the leanVM route with real zero-knowledge leanVM proofs, under the
/// default policy, commits the chonk-epoch program's digest.
#[test]
fn the_leanvm_route_gives_the_chonk_routes_digest_real_proofs() {
    let Some((_, input, kernels)) = epoch() else { return };
    let Some((verifier, proofs)) = real_proofs(&kernels) else { return };
    let leanvm = transcode(
        &input,
        &kernels,
        |i, tx| Ok([encode_fields(&tx.public_inputs), proofs[i].clone()]),
        Vec::new(),
    )
    .unwrap();
    let route = LeanVmEpoch { verifier };
    let started = Instant::now();
    let outcome = run(&leanvm, &route).unwrap();
    let total = started.elapsed().as_secs_f64();
    eprintln!(
        "leanVM route (real ZK proofs): {} in {total:.2} s, {} private, {} public, {} proof bytes",
        hex::encode(outcome.digest),
        outcome.private_txs,
        outcome.public_txs,
        proofs.iter().map(Vec::len).sum::<usize>()
    );
    assert_eq!(outcome.digest, expected_digest());

    // Each proof's verification alone.
    let mut times = Vec::new();
    for (tx, proof) in kernels.iter().zip(&proofs) {
        let statement = statement_digest(tx.kind, &tx.public_inputs);
        let started = Instant::now();
        aztec_epoch_leanvm::TxProofVerifier::verify(&route.verifier, tx.kind, &statement, proof)
            .unwrap();
        times.push(started.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    eprintln!(
        "native verify per tx proof: min {:.1} median {:.1} max {:.1} ms, total {:.0} ms",
        times[0],
        times[times.len() / 2],
        times[times.len() - 1],
        times.iter().sum::<f64>()
    );

    // A proof of another transaction's kernel (same kind) in its place is refused.
    let same_kind: Vec<usize> =
        (0..kernels.len()).filter(|&i| kernels[i].kind == TxKind::Public).take(2).collect();
    let swapped = transcode(
        &input,
        &kernels,
        |i, tx| {
            let j = if i == same_kind[0] { same_kind[1] } else { i };
            Ok([encode_fields(&tx.public_inputs), proofs[j].clone()])
        },
        Vec::new(),
    )
    .unwrap();
    assert_eq!(run(&swapped, &route).err(), Some(PROOF_REJECTED));
}
