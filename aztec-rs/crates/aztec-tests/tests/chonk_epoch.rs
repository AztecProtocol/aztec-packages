//! The chonk-epoch program (`aztec_epoch_chonk`) on the committed fixture of `testdata/epoch`,
//! whose transactions hold their Chonk proofs (`chonk_proof`, Poseidon2 transcripts, as the PXE
//! proved them for the tx bases) beside their tx base proofs.
//!
//! The fixture's node computed Poseidon2 tx hashes, as the tx bases do; chonk-epoch computes the
//! node's SHA-256 ones (`compute_tx_hash`). So its route verifies the fixture's proofs, with their
//! TripleIPA openings through their fold, to the tx bases' outputs but for the tx hash, and the
//! program then rejects the epoch at its first public transaction, whose AVM input holds the old
//! hash.

use std::path::PathBuf;
use std::sync::OnceLock;

use aztec_chonk::host::ArkworksPairing;
use aztec_chonk::{Oracle, VerifyError};
use aztec_crypto::Fr;
use aztec_crypto::Point;
use aztec_crypto::advice::{InPlace, SlopeRecorder};
use aztec_epoch::fixture::Loaded;
use aztec_epoch::input::{Frame, FrameReader, Input};
use aztec_epoch::kernel::compute_tx_hash;
use aztec_epoch::{EpochError, Outcome, Route};
use aztec_epoch_chonk::{ChonkEpoch, ChonkTx, TripleIpaTail};
use aztec_ipa::triple_ipa::{AdvisedOpening, decode_advice, encode_advice};
use aztec_tests::testdata_dir;

fn fixture_dir() -> PathBuf {
    testdata_dir().join("epoch")
}

fn loaded() -> Loaded {
    aztec_epoch::fixture::load(&fixture_dir()).expect("the fixture loads")
}

/// The fixture's Chonk proofs' route.
fn route() -> ChonkEpoch {
    ChonkEpoch::with_oracle(Oracle::Poseidon2).expect("the hiding kernels' VKs parse")
}

fn run<R: Route>(frames: &[Frame], route: &R) -> Result<Outcome, EpochError> {
    aztec_epoch::run_frames_outcome(
        &mut FrameReader::new(frames),
        route,
        &ArkworksPairing::new(),
        &InPlace,
    )
}

/// The fixture's input for [`route`], made once: the loader reduces every Chonk proof and proves
/// the fold of their TripleIPA openings.
fn frames() -> Vec<Frame> {
    static FRAMES: OnceLock<Vec<Frame>> = OnceLock::new();
    FRAMES
        .get_or_init(|| aztec_epoch_chonk::fixture::frames(&loaded(), &route()).expect("frames"))
        .clone()
}

fn input_of(frames: &[Frame]) -> Input {
    Input::from_frames(frames, <ChonkEpoch as Route>::TX_FRAMES).expect("the frames are an input")
}

/// `frames` with `change` made to their input.
fn edit(frames: &mut Vec<Frame>, change: impl FnOnce(&mut Input)) {
    let mut input = input_of(frames);
    change(&mut input);
    *frames = input.to_frames().expect("the input's frames");
}

/// The first transaction's proof frames: its Chonk proof, then its advice.
fn first_tx(input: &mut Input) -> &mut [Frame] {
    &mut input.checkpoints[0].blocks[0].txs[0].route
}

/// What verifying the transactions' proofs gives, as the program's route does it before and after
/// the blocks: each transaction's kernel output, and the check of what they reduce to with the
/// tail. The epoch itself is rejected at its first public transaction, so the proofs' checks are
/// run apart from it.
fn verify(frames: &[Frame], route: &ChonkEpoch) -> Result<Vec<Vec<Fr>>, EpochError> {
    let input = input_of(frames);
    let mut outputs = Vec::new();
    let mut reduced = Vec::new();
    for (kind, tx) in input.blocks().flat_map(|b| b.block.txs.iter().zip(&b.txs)) {
        let [Frame::Bytes(proof), Frame::Bytes(advice)] = &tx.route[..] else {
            panic!("a transaction's proof frames are bytes")
        };
        let (output, r) = route.reduce(&ChonkTx { proof, advice }, *kind, &InPlace)?;
        outputs.push(output);
        reduced.push(r);
    }
    let [Frame::Bytes(proof), Frame::Words(slopes)] = &input.tail[..] else {
        panic!("the tail is a proof and slopes")
    };
    let (slopes, rest) = slopes.as_chunks::<4>();
    assert!(rest.is_empty());
    let tail = TripleIpaTail { proof, slopes };
    route.finish(reduced, &tail, &ArkworksPairing::new(), &InPlace)?;
    Ok(outputs)
}

/// The error of an input that the route verifies: the fixture's Poseidon2 tx hash in a public
/// transaction's AVM input.
const VERIFIED: Option<EpochError> = Some(EpochError::Mismatch("tx hash"));

/// Verifying the Chonk proofs, with one pairing check for all, gives each tx base's output with
/// the node's tx hash in place of the tx base's: the kernel's public inputs and the anchor block
/// header's hash are the tx base's, and the tx hash is [`compute_tx_hash`] of the kernel's.
#[test]
fn the_kernel_outputs_are_the_tx_bases_with_the_sha256_tx_hash() {
    let loaded = loaded();
    let frames = frames();
    let outputs = verify(&frames, &route()).expect("verifies");
    let tx_bases = loaded.tx_files(&["public_inputs"]).expect("the tx bases' public inputs");
    let kinds = loaded.kinds();
    assert_eq!(outputs.len(), 10);
    for (i, ((kind, output), tx_base)) in kinds.into_iter().zip(&outputs).zip(&tx_bases).enumerate()
    {
        let tx_base = aztec_chonk::proof::fields_from_bytes(&tx_base[0]).expect("fields");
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
    assert_eq!(run(&frames(), &route()).err(), VERIFIED);
}

/// The program's oracle is SHA-256: it rejects the fixture's Poseidon2 transcripts.
#[test]
fn the_programs_oracle_rejects_poseidon2_transcripts() {
    let program = ChonkEpoch::compiled_in().expect("the hiding kernels' VKs parse");
    assert_eq!(program.oracle, Oracle::Sha256);
    assert!(matches!(run(&frames(), &program), Err(EpochError::Proof(_))));
}

/// Without the slopes, the folded claim's SRS MSM takes inverses, and the route verifies the same.
#[test]
fn the_slopes_are_optional() {
    let mut frames = frames();
    edit(&mut frames, |input| {
        let [_, slopes] = &mut input.tail[..] else { panic!("the tail is a proof and slopes") };
        assert!(matches!(slopes, Frame::Words(words) if !words.is_empty()));
        *slopes = Frame::Words(Vec::new());
    });
    assert!(verify(&frames, &route()).is_ok());
}

/// A changed field of one transaction's TripleIPA proof, a cross-sum, which the Chonk proof's main
/// transcript does not hash: its opening no longer folds.
#[test]
fn a_changed_triple_ipa_proof_is_rejected() {
    let mut frames = frames();
    edit(&mut frames, |input| {
        let Frame::Bytes(proof) = &mut first_tx(input)[0] else { panic!("a proof is bytes") };
        // The TripleIPA proof (70 fields) comes before the joint proof's 478, which end the proof.
        let cross_sum = proof.len() / 32 - 478 - 70;
        proof[cross_sum * 32 + 31] ^= 1;
    });
    assert!(matches!(verify(&frames, &route()), Err(EpochError::Proof(VerifyError::Rejected(_)))));
}

#[test]
fn a_changed_folded_ipa_proof_is_rejected() {
    let mut frames = frames();
    edit(&mut frames, |input| {
        let Frame::Bytes(proof) = &mut input.tail[0] else { panic!("an IPA proof is bytes") };
        // The low bit of `a_0`, the proof's last field.
        *proof.last_mut().expect("a proof") ^= 1;
    });
    assert!(matches!(verify(&frames, &route()), Err(EpochError::Proof(VerifyError::Rejected(_)))));
}

/// The host's advice (arkworks' MSMs) is the guest code's (`triple_ipa::advice`, the bucket
/// method) for each of the fixture's Chonk proofs, and the loader's frames carry it.
#[test]
fn the_hosts_advice_is_the_guest_codes() {
    let loaded = loaded();
    let route = route();
    let files = loaded.tx_files(&["chonk_proof"]).expect("the Chonk proofs");
    let mut advice = Vec::new();
    for (kind, file) in loaded.kinds().into_iter().zip(&files) {
        let proof = aztec_chonk::proof::fields_from_bytes(&file[0]).expect("fields");
        let reduced = aztec_chonk::reduce_deferred(
            &route.vks[kind.vk_index()],
            &proof,
            route.oracle,
            &InPlace,
        )
        .expect("the proof reduces");
        let expected = aztec_ipa::triple_ipa::advice(&reduced.triple_ipa, route.oracle, &InPlace)
            .expect("the guest code's advice");
        let host = aztec_ipa::prover::advice(&reduced.triple_ipa, route.oracle)
            .expect("the host's advice");
        assert_eq!(host, expected);
        advice.push(host);
    }
    assert_eq!(advice.len(), 10);
    assert_eq!(framed_advice(), advice);
}

/// The fixture's Chonk proofs' TripleIPA openings, each with its advice.
fn advised_openings(
    loaded: &Loaded,
    route: &ChonkEpoch,
    advice: Vec<aztec_ipa::triple_ipa::Advice>,
) -> Vec<AdvisedOpening> {
    let files = loaded.tx_files(&["chonk_proof"]).expect("the Chonk proofs");
    loaded
        .kinds()
        .into_iter()
        .zip(&files)
        .zip(advice)
        .map(|((kind, file), advice)| {
            let proof = aztec_chonk::proof::fields_from_bytes(&file[0]).expect("fields");
            let vk = &route.vks[kind.vk_index()];
            let reduced = aztec_chonk::reduce_deferred(vk, &proof, route.oracle, &InPlace)
                .expect("the proof reduces");
            let binding = reduced.pairing_terms.binding;
            AdvisedOpening { opening: reduced.triple_ipa, binding, advice }
        })
        .collect()
}

/// The advice in the fixture's frames.
fn framed_advice() -> Vec<aztec_ipa::triple_ipa::Advice> {
    let input = input_of(&frames());
    input
        .blocks()
        .flat_map(|b| &b.txs)
        .map(|tx| {
            let Frame::Bytes(advice) = &tx.route[1] else { panic!("the advice is bytes") };
            let advice = decode_advice(advice).expect("the advice decodes");
            assert_eq!(advice.len(), 1);
            advice[0]
        })
        .collect()
}

/// The host's fold (arkworks' MSMs, the transcripts read on every core) is the guest code's
/// (`fold_advised` in place: the bucket method), in its claim and in what the proof of it is made
/// from.
#[test]
fn the_hosts_fold_is_the_guest_codes() {
    let route = route();
    let openings = advised_openings(&loaded(), &route, framed_advice());
    assert_eq!(openings.len(), 10);
    let expected = aztec_ipa::triple_ipa::fold_advised(&openings, route.oracle, &InPlace)
        .expect("the guest code's fold");
    let host = aztec_ipa::prover::fold_advised(&openings, route.oracle).expect("the host's fold");
    assert_eq!(host, expected);
}

/// The host's fold checks the advice: each of a commitment, `C`, a point and a scalar of the
/// terms, changed, is rejected.
#[test]
fn the_hosts_fold_rejects_wrong_advice() {
    let route = route();
    let openings = advised_openings(&loaded(), &route, framed_advice());
    let negated = |p: &Point| Point::new(p.x, -p.y);
    let with = |name: &str, change: &dyn Fn(&mut Vec<AdvisedOpening>)| {
        let mut bad = openings.clone();
        change(&mut bad);
        assert_ne!(bad, openings, "{name}");
        assert!(
            matches!(
                aztec_ipa::prover::fold_advised(&bad, route.oracle),
                Err(VerifyError::Rejected(_))
            ),
            "{name} is folded"
        );
    };
    with("a commitment", &|o| o[3].advice[1] = negated(&o[3].advice[1]));
    with("C", &|o| o[3].advice[3] = negated(&o[3].advice[3]));
    with("a point of the terms", &|o| {
        let points = &mut o[2].opening.claim.points;
        points[100] = negated(&points[100]);
    });
    with("a scalar of the terms", &|o| o[2].opening.claim.scalars[0][100] += aztec_crypto::Fq::ONE);
}

/// The slopes the loader records, in batches, are the list the guest's code asks for one by one
/// (`SlopeRecorder`) when it checks the fixture's folded claim.
#[test]
fn the_recorded_slopes_are_the_ones_the_guest_asks_for() {
    let loaded = loaded();
    let route = route();
    let input = input_of(&frames());
    let [Frame::Bytes(proof), Frame::Words(slopes)] = &input.tail[..] else {
        panic!("the tail is a proof and slopes")
    };
    let openings = advised_openings(&loaded, &route, framed_advice());
    let proof = aztec_chonk::proof::fields_from_bytes(proof).expect("the IPA proof's fields");
    let recorder = SlopeRecorder::new(InPlace);
    aztec_ipa::triple_ipa::verify_folded_advised(&openings, route.oracle, &proof, &recorder)
        .expect("the folded claim verifies");
    let expected: Vec<u64> = recorder.into_slopes().into_iter().flatten().collect();
    assert!(expected.len() > 1_000_000, "{} words", expected.len());
    assert_eq!(*slopes, expected);
}

/// One transaction's advice, a point negated: still on the curve, but not its claim's.
#[test]
fn changed_advice_is_rejected() {
    let mut frames = frames();
    edit(&mut frames, |input| {
        let mut txs =
            input.checkpoints.iter_mut().flat_map(|c| &mut c.blocks).flat_map(|b| &mut b.txs);
        let tx = txs.nth(3).expect("a fourth transaction");
        let Frame::Bytes(bytes) = &mut tx.route[1] else { panic!("the advice is bytes") };
        let mut advice = decode_advice(bytes).expect("the advice decodes");
        assert_eq!(advice.len(), 1);
        let point = &mut advice[0][1];
        *point = Point::new(point.x, -point.y);
        *bytes = encode_advice(&advice);
    });
    assert!(matches!(verify(&frames, &route()), Err(EpochError::Proof(VerifyError::Rejected(_)))));
}

#[test]
fn advice_for_another_number_of_points_than_one_is_rejected() {
    let mut frames = frames();
    edit(&mut frames, |input| {
        let Frame::Bytes(bytes) = &mut first_tx(input)[1] else { panic!("the advice is bytes") };
        bytes.truncate(bytes.len() - 256);
    });
    assert!(matches!(verify(&frames, &route()), Err(EpochError::Input(_))));
    let mut frames = self::frames();
    edit(&mut frames, |input| {
        let Frame::Bytes(bytes) = &mut first_tx(input)[1] else { panic!("the advice is bytes") };
        bytes.extend_from_within(..);
    });
    assert!(matches!(verify(&frames, &route()), Err(EpochError::Input(_))));
}

#[test]
fn a_tampered_chonk_proof_is_rejected() {
    let mut frames = frames();
    edit(&mut frames, |input| {
        let Frame::Bytes(proof) = &mut first_tx(input)[0] else { panic!("a proof is bytes") };
        // The low bit of a field in the middle of the proof, in the shared transcript.
        let at = proof.len() / 64 * 32 + 31;
        proof[at] ^= 1;
    });
    assert!(matches!(verify(&frames, &route()), Err(EpochError::Proof(_))));
}

/// With the two hiding kernels' VKs exchanged in the route, every proof is verified against the
/// VK of the other kind, and the epoch is rejected.
#[test]
fn every_proof_fails_against_the_exchanged_vks() {
    let ChonkEpoch { vks: [private, public], oracle } = route();
    let exchanged = ChonkEpoch { vks: [public, private], oracle };
    assert!(matches!(verify(&frames(), &exchanged), Err(EpochError::Proof(_))));
}
