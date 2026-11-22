//! The honk-epoch program (`aztec_epoch_honk`) on the committed fixture of `testdata/epoch`, made
//! by `scripts/gen_epoch_fixture.sh`: three checkpoints of one block each, with real tx base
//! proofs, the node's block and checkpoint headers and blob fields, the versioned hashes of the
//! blobs L1 saw, witnesses of the world state the epoch starts from, and the blobs' commitments and
//! KZG proofs. The chonk-epoch program's tests (`chonk_epoch.rs`) run the same epoch from its
//! transactions' Chonk proofs.
//!
//! - The first block holds a private and a public transfer, a transaction that publishes the Child
//!   contract's class and deploys an instance of it, and a private-only transaction that sends three
//!   L2-to-L1 messages. It appends two L1-to-L2 messages.
//! - The second holds a private and a public transfer, a call of the Child instance's public
//!   function, a public transaction that consumes the first block's first L1-to-L2 message, and two
//!   transactions that send one L2-to-L1 message each, one from a private function and one from a
//!   public one. It appends no L1-to-L2 message.
//! - The third is empty, and appends one L1-to-L2 message.
//!
//! The epoch starts from an inbox rolling hash of one message, which a block before it appended.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use avm_guest::{GuestError, GuestInput, codec};
use avm_simulator::{BatchCache, SimulationError};
use aztec_chonk::host::ArkworksPairing;
use aztec_core::constants::EMPTY_EPOCH_OUT_HASH;
use aztec_core::hashing::{contract_class_log_hash, contract_class_log_payload_digest};
use aztec_core::trees::TreeError;
use aztec_core::types::{
    AvmProvingInputs, L2ToL1Message, MerkleTreeId, PublicDataWrite, PublicLog, ScopedL2ToL1Message,
    Tx,
};
use aztec_crypto::Fr;
use aztec_crypto::advice::InPlace;
use aztec_crypto::bls12_381::G1;
use aztec_epoch::blob_data::{BLOCK_END_FIELDS, ClassLog, TxEffect};
use aztec_epoch::blobs::versioned_hash;
use aztec_epoch::input::BlsPoint;
use aztec_epoch::input::{EpochInput, Frame, FrameReader, Header};
use aztec_epoch::kernel::{Half, Kernel, TxKind};
use aztec_epoch::out_hash::{EpochTree, block_out_hash, checkpoint_out_hash, tx_out_hash};
use aztec_epoch::{EpochError, Outcome, tx_effects};
use aztec_epoch_honk::HonkEpoch;
use aztec_honk::batch::verify_with_vks;
use aztec_tests::{check_parity, load_inputs, public_tx_fixtures, testdata_dir};

/// The digest of the committed fixture's output.
const DIGEST: &str = "9e4ee2dc8f65820206829055fc9b74eadfa46ecee003110cbdea688ca61be824";

fn fixture_dir() -> PathBuf {
    testdata_dir().join("epoch")
}

/// The fixture of the tests that compare the program's data with the node's and L1's:
/// `$AZTEC_EPOCH_FIXTURE` (an absolute path, as the tests run in their crate's directory) if set,
/// else the committed one.
fn node_fixture_dir() -> PathBuf {
    std::env::var_os("AZTEC_EPOCH_FIXTURE").map(PathBuf::from).unwrap_or_else(fixture_dir)
}

fn node_fixture() -> Vec<Frame> {
    aztec_epoch_honk::fixture::load(&node_fixture_dir()).expect("the fixture loads")
}

/// The frames of the fixture: the header, each transaction's, the IPA proof of their claims' fold
/// and its SRS MSM's slopes, then the witness.
fn fixture() -> Vec<Frame> {
    aztec_epoch_honk::fixture::load(&fixture_dir()).expect("the fixture loads")
}

const HEADER: usize = 0;
/// The first transaction's first frame, its public inputs.
const FIRST_TX: usize = 1;
const FIRST_PROOF: usize = 2;

fn header(frames: &[Frame]) -> Header {
    let Frame::Words(words) = &frames[HEADER] else { panic!("the header is words") };
    codec::decode(words).expect("the header decodes")
}

/// The index of the frame of the first public transaction's simulation input.
fn first_simulation(frames: &[Frame]) -> usize {
    let mut at = FIRST_TX;
    for (_, kind) in header(frames).txs() {
        at += 2;
        if kind == TxKind::Public {
            return at;
        }
    }
    panic!("the fixture has no public transaction")
}

fn witness(frames: &mut [Frame]) -> &mut Vec<u64> {
    let Some(Frame::Words(words)) = frames.last_mut() else { panic!("the witness is words") };
    words
}

/// The route with the compiled-in tx base VKs.
fn route() -> HonkEpoch {
    HonkEpoch::compiled_in().expect("the tx base VKs parse")
}

fn run(frames: &[Frame]) -> Result<Outcome, EpochError> {
    let input = EpochInput::<HonkEpoch>::read(&mut FrameReader::new(frames))?;
    aztec_epoch::run(&input, &route(), &ArkworksPairing::new(), &InPlace)
}

fn with_header(frames: &mut [Frame], change: impl FnOnce(&mut Header)) {
    let mut h = header(frames);
    change(&mut h);
    frames[HEADER] = Frame::Words(codec::encode(&h).expect("the header encodes"));
}

/// The fixture with the first public transaction's simulation input changed by `change`.
fn with_simulation(change: impl FnOnce(&mut GuestInput<'static>)) -> Vec<Frame> {
    let mut frames = fixture();
    let at = first_simulation(&frames);
    let Frame::Words(words) = &frames[at] else { panic!("a simulation is words") };
    let mut input = avm_guest::decode_input(words).expect("the input decodes").into_owned();
    change(&mut input);
    let bytes = avm_guest::encode_input(&input).expect("the input encodes");
    frames[at] = Frame::Words(codec::from_bytes(&bytes).expect("whole words"));
    frames
}

fn with_tx(change: impl FnOnce(&mut Tx)) -> Vec<Frame> {
    with_simulation(|input| change(&mut input.tx))
}

fn json(dir: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join("fixture.json")).expect("reads"))
        .expect("parses")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn field(v: &serde_json::Value) -> String {
    v.as_str().expect("a field").trim_start_matches("0x").to_string()
}

/// The tx base VKs the program has compiled in are the committed fixture's, which its proofs were
/// made with.
#[test]
fn the_compiled_in_tx_base_vks_are_the_fixtures() {
    for (kind, vk) in ["private", "public"].into_iter().zip(aztec_epoch_honk::TX_BASE_VKS) {
        let fixture = std::fs::read(fixture_dir().join("vks").join(kind)).expect("reads");
        assert!(
            vk == fixture.as_slice(),
            "the compiled-in {kind} tx base VK differs from testdata/epoch/vks/{kind}: run \
             scripts/gen_tx_base_vks.sh"
        );
    }
}

#[test]
fn the_fixture_runs_to_its_pinned_digest() {
    let frames = fixture();
    let outcome = run(&frames).expect("the fixture runs");
    assert_eq!(hex(&outcome.digest), DIGEST);
    assert_eq!((outcome.private_txs, outcome.public_txs), (5, 5));
    // The header, two frames per transaction and a simulation input per public one, the IPA
    // proof and slopes, the witness: no VK.
    assert_eq!(frames.len(), 1 + 2 * 10 + 5 + 2 + 1);
    assert_eq!(outcome.transition.reverted_txs, 0);
    assert_eq!(outcome.output.checkpoint_header_hashes.len(), 3);
    assert_eq!(outcome.digest, outcome.output.digest());
}

/// The headers built from the trees' roots are the node's, and so is the archive after them.
#[test]
fn the_computed_blocks_are_the_nodes() {
    let outcome = run(&node_fixture()).expect("the fixture runs");
    let fixture = json(&node_fixture_dir());
    let node_hashes: Vec<String> = fixture["checkpoints"]
        .as_array()
        .expect("checkpoints")
        .iter()
        .flat_map(|c| {
            c["blocks"].as_array().expect("blocks").iter().map(|b| field(&b["headerHash"]))
        })
        .collect();
    let computed: Vec<String> =
        outcome.transition.headers.iter().map(|h| hex(&h.hash().to_be_bytes())).collect();
    assert_eq!(computed, node_hashes);
    assert_eq!(
        hex(&outcome.output.new_archive_root.to_be_bytes()),
        field(&fixture["newArchiveRoot"])
    );
}

/// The blob fields the program computes are the node's (`Checkpoint.toBlobFields()`), field for
/// field.
#[test]
fn the_blob_fields_are_the_nodes() {
    let loaded = aztec_epoch::fixture::load_with_report(&node_fixture_dir()).expect("loads");
    assert!(loaded.mismatches.is_empty(), "{:?}", loaded.mismatches);
    let node = aztec_epoch::fixture::node_blob_fields(&node_fixture_dir()).expect("blob fields");
    let computed: Vec<_> = loaded.transition.blobs.iter().map(|d| d.fields.clone()).collect();
    assert_eq!(computed, node);
}

/// Each checkpoint header the program builds is the node's, its out hash and inbox rolling hash
/// included, and so are the fees and the out and inbox hashes the output takes from the last one.
#[test]
fn the_checkpoint_headers_are_the_nodes() {
    let outcome = run(&node_fixture()).expect("the fixture runs");
    let fixture = json(&node_fixture_dir());
    let checkpoints = fixture["checkpoints"].as_array().expect("checkpoints");
    let out = &outcome.output;
    assert_eq!(out.checkpoint_header_hashes.len(), checkpoints.len());
    for (k, c) in checkpoints.iter().enumerate() {
        let header = &outcome.checkpoint_headers[k];
        assert_eq!(hex(&header.blobs_hash.to_be_bytes()), field(&c["header"]["blobsHash"]));
        assert_eq!(
            hex(&header.block_headers_hash.to_be_bytes()),
            field(&c["header"]["blockHeadersHash"])
        );
        assert_eq!(hex(&header.epoch_out_hash.to_be_bytes()), field(&c["header"]["epochOutHash"]));
        assert_eq!(
            hex(&header.inbox_rolling_hash.to_be_bytes()),
            field(&c["header"]["inboxRollingHash"])
        );
        assert_eq!(hex(&out.checkpoint_header_hashes[k].to_be_bytes()), field(&c["headerHash"]));
        assert_eq!(hex(&out.fees[k].amount.to_be_bytes()), field(&c["fees"]));
        assert_eq!(hex(&out.fees[k].coinbase.to_be_bytes()), field(&c["coinbase"]));
    }
    assert_eq!(hex(&out.out_hash.to_be_bytes()), field(&fixture["outHash"]));
    assert_eq!(
        hex(&out.end_inbox_rolling_hash.to_be_bytes()),
        field(&fixture["endInboxRollingHash"])
    );
}

/// The commitments the program opens are those of the blobs L1 saw: their versioned hashes are
/// the CheckpointProposed event's.
#[test]
fn the_versioned_blob_hashes_are_l1s() {
    let frames = node_fixture();
    let fixture = json(&node_fixture_dir());
    for (c, json) in header(&frames)
        .checkpoints
        .iter()
        .zip(fixture["checkpoints"].as_array().expect("checkpoints"))
    {
        let computed: Vec<String> = c
            .blob_commitments
            .iter()
            .map(|p| hex(&versioned_hash(&p.to_g1().expect("on the curve"))))
            .collect();
        let l1: Vec<String> = json["versionedBlobHashes"]
            .as_array()
            .expect("versioned hashes")
            .iter()
            .map(field)
            .collect();
        assert!(!l1.is_empty());
        assert_eq!(computed, l1);
    }
}

fn l1_accepts(outcome: &Outcome) -> bool {
    aztec_kzg::verify(&outcome.output.blob_d, &outcome.output.blob_e).expect("the library runs")
}

/// L1's point-evaluation precompile, on `(D, 0, 0, E)`, accepts the program's opening of the
/// blobs whose commitments the node's blob fields make.
#[test]
fn l1s_check_of_the_blobs_passes() {
    assert!(l1_accepts(&run(&node_fixture()).expect("the fixture runs")));
}

/// The data availability property on the real fixture: commitments and proofs made for blobs that
/// differ in one field from the program's blob data give an opening L1 rejects. (Changing a
/// transaction's effects instead would fail its tx base proof first.)
#[test]
fn blobs_that_differ_from_the_programs_data_fail_l1s_check() {
    let loaded = aztec_epoch::fixture::load_with_report(&node_fixture_dir()).expect("loads");
    let last = loaded.transition.blobs.len() - 1;
    for k in [0, last] {
        let data = &loaded.transition.blobs[k];
        let i = if k == 0 { 1 } else { 40.min(data.fields.len() - 1) };
        let mut published = data.fields.clone();
        published[i] += Fr::ONE;
        let opening = aztec_kzg::open(&published, data).expect("opens");
        let mut frames = node_fixture();
        with_header(&mut frames, |h| {
            h.checkpoints[k].blob_commitments =
                opening.commitments.iter().map(BlsPoint::from_g1).collect();
            h.checkpoints[k].blob_proof = BlsPoint::from_g1(&opening.proof);
        });
        let outcome = run(&frames).expect("the program runs");
        assert!(!l1_accepts(&outcome), "checkpoint {k}, field {i}");
    }
}

#[test]
fn blob_hints_off_the_curve_or_miscounted_are_rejected() {
    let off = |p: &mut BlsPoint| p.y[0] ^= 1;
    let mut frames = fixture();
    with_header(&mut frames, |h| off(&mut h.checkpoints[0].blob_commitments[0]));
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Input("a blob commitment is not a point of the curve"))
    );
    let mut frames = fixture();
    with_header(&mut frames, |h| off(&mut h.checkpoints[1].blob_proof));
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Input("a blob proof is not a point of the curve"))
    );
    let mut frames = fixture();
    with_header(&mut frames, |h| {
        h.checkpoints[0].blob_commitments.push(BlsPoint::from_g1(&G1::GENERATOR))
    });
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Input("a checkpoint's blob commitments are not one per blob"))
    );
}

/// An epoch has at most `MAX_CHECKPOINTS_PER_EPOCH` (32) checkpoints, the leaves of its out hash
/// tree: the fixture with checkpoints without transactions added up to 32 reads, and with one more
/// it is rejected.
#[test]
fn an_input_of_more_than_32_checkpoints_is_rejected() {
    let read = |checkpoints: usize| {
        let mut frames = fixture();
        with_header(&mut frames, |h| {
            let mut empty = h.checkpoints[0].clone();
            empty.blocks.iter_mut().for_each(|b| b.txs.clear());
            let extra = checkpoints - h.checkpoints.len();
            h.checkpoints.extend(std::iter::repeat_n(empty, extra));
        });
        EpochInput::<HonkEpoch>::read(&mut FrameReader::new(&frames))
            .map(|input| input.header.checkpoints.len())
    };
    assert_eq!(read(32), Ok(32));
    assert_eq!(read(33).err(), Some(EpochError::Input("more checkpoints than an epoch holds")));
}

/// A checkpoint has at most `MAX_BLOCKS_PER_CHECKPOINT` (72) blocks, as the checkpoint root
/// allows: the fixture with blocks without transactions added to its first checkpoint up to 72
/// reads, and with one more it is rejected.
#[test]
fn a_checkpoint_of_more_than_72_blocks_is_rejected() {
    let read = |count: usize| {
        let mut frames = fixture();
        with_header(&mut frames, |h| {
            let blocks = &mut h.checkpoints[0].blocks;
            let mut empty = blocks[0].clone();
            empty.txs.clear();
            let extra = count - blocks.len();
            blocks.extend(std::iter::repeat_n(empty, extra));
        });
        EpochInput::<HonkEpoch>::read(&mut FrameReader::new(&frames))
            .map(|input| input.header.checkpoints[0].blocks.len())
    };
    assert_eq!(read(72), Ok(72));
    assert_eq!(read(73).err(), Some(EpochError::Input("more blocks than a checkpoint holds")));
}

/// A block appends at most `MAX_L1_TO_L2_MSGS_PER_BLOCK` (256) L1-to-L2 messages, as the block
/// root's message bundle holds: the fixture with its first block's messages extended to 256 reads,
/// and with one more it is rejected.
#[test]
fn a_block_of_more_than_256_l1_to_l2_messages_is_rejected() {
    let read = |count: usize| {
        let mut frames = fixture();
        with_header(&mut frames, |h| {
            h.checkpoints[0].blocks[0].l1_to_l2_messages.resize(count, Fr::ONE);
        });
        EpochInput::<HonkEpoch>::read(&mut FrameReader::new(&frames))
            .map(|input| input.header.checkpoints[0].blocks[0].l1_to_l2_messages.len())
    };
    assert_eq!(read(256), Ok(256));
    assert_eq!(
        read(257).err(),
        Some(EpochError::Input("more L1-to-L2 messages than a block holds"))
    );
}

/// The committed fixture with the transactions of its last block with transactions changed by
/// `change`, loaded with the witness the change needs.
fn with_last_block_txs(name: &str, change: impl FnOnce(&mut Vec<serde_json::Value>)) -> Vec<Frame> {
    let dir = std::env::temp_dir().join(format!("aztec-epoch-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("creates");
    for entry in ["vks", "txs", "blobs.json"] {
        let link = dir.join(entry);
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(fixture_dir().join(entry), &link).expect("links");
    }
    let mut variant = json(&fixture_dir());
    let checkpoints = variant["checkpoints"].as_array_mut().expect("checkpoints");
    let last = checkpoints
        .iter_mut()
        .flat_map(|c| c["blocks"].as_array_mut().expect("blocks"))
        .filter(|b| !b["txs"].as_array().expect("txs").is_empty())
        .last()
        .expect("a block with transactions");
    change(last["txs"].as_array_mut().expect("txs"));
    std::fs::write(dir.join("fixture.json"), variant.to_string()).expect("writes");

    let loaded = aztec_epoch::fixture::load_with_report(&dir).expect("the variant loads");
    assert!(!loaded.mismatches.is_empty(), "the variant's last block cannot be the node's");
    let frames = aztec_epoch_honk::fixture::frames(&loaded).expect("the variant's frames");
    let _ = std::fs::remove_dir_all(&dir);
    frames
}

/// Without the last transaction the epoch still runs, to another archive and digest: the output
/// depends on the transactions.
#[test]
fn the_output_depends_on_the_transactions() {
    let frames = with_last_block_txs("without-last", |txs| {
        assert_eq!(txs.pop().expect("a transaction")["kind"], "public");
    });
    let outcome = run(&frames).expect("the variant runs");
    let original = run(&fixture()).expect("the fixture runs");
    assert_eq!(outcome.public_txs, original.public_txs - 1);
    assert_ne!(outcome.output.new_archive_root, original.output.new_archive_root);
    assert_ne!(outcome.digest, original.digest);
}

/// A block's timestamp is an input that L1 checks through the checkpoint header's hash, and the
/// program against every public transaction's simulation. In a block of private-only
/// transactions, a timestamp after a transaction's expiration reaches the expiration rule.
#[test]
fn a_block_after_a_private_only_transactions_expiration_is_rejected() {
    let mut frames = with_last_block_txs("private-only", |txs| {
        txs.retain(|t| t["kind"] == "private");
    });
    let h = header(&frames);
    let blocks: Vec<_> = h.blocks().collect();
    let last = blocks.iter().rposition(|b| !b.txs.is_empty()).expect("a block with transactions");
    let in_last = blocks[..last].iter().map(|b| b.txs.len()).sum::<usize>();
    let in_next = in_last + blocks[last].txs.len();
    let mut at = FIRST_TX;
    let mut expirations = Vec::new();
    for (i, (_, kind)) in h.txs().enumerate() {
        if (in_last..in_next).contains(&i) {
            let Frame::Bytes(bytes) = &frames[at] else { panic!("public inputs are bytes") };
            let fields: Vec<Fr> = bytes
                .chunks(32)
                .map(|c| Fr::from_be_bytes_canonical(c.try_into().expect("32")).expect("a field"))
                .collect();
            let kernel = Kernel::new(kind, &fields).expect("a kernel");
            expirations.push(kernel.expiration_timestamp().expect("a timestamp"));
        }
        at += if kind == TxKind::Public { 3 } else { 2 };
    }
    let expiration = *expirations.iter().min().expect("a private-only transaction");
    let set_timestamp = |frames: &mut [Frame], timestamp: u64| {
        with_header(frames, |h| {
            let block = h.checkpoints.iter_mut().flat_map(|c| &mut c.blocks).nth(last);
            block.expect("the block").global_variables.timestamp = timestamp;
        })
    };
    set_timestamp(&mut frames, expiration);
    run(&frames).expect("a block at the expiration runs");
    set_timestamp(&mut frames, expiration + 1);
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Mismatch("a transaction that expired before its block"))
    );
}

#[test]
fn a_tampered_proof_is_rejected() {
    let mut frames = fixture();
    let Frame::Bytes(proof) = &mut frames[FIRST_PROOF] else { panic!("a proof is bytes") };
    // A sumcheck univariate's evaluation, well inside the proof.
    proof[32 * 200 + 31] ^= 1;
    assert!(matches!(run(&frames), Err(EpochError::Proof(_))));
}

/// Each transaction's first frame.
fn tx_frames(frames: &[Frame]) -> Vec<usize> {
    let mut at = FIRST_TX;
    let mut starts = Vec::new();
    for (_, kind) in header(frames).txs() {
        starts.push(at);
        at += if kind == TxKind::Public { 3 } else { 2 };
    }
    starts
}

fn set_kind(frames: &mut [Frame], tx: usize, kind: TxKind) {
    with_header(frames, |h| {
        let mut txs = h.checkpoints.iter_mut().flat_map(|c| &mut c.blocks).flat_map(|b| &mut b.txs);
        *txs.nth(tx).expect("the transaction") = kind;
    });
}

/// A transaction's proof given as one of the other kind is verified against the other tx base VK,
/// and rejected: a public tx base proof as a private-only transaction's, without its simulation
/// input, and a private one as a public transaction's, with another's simulation input.
#[test]
fn a_proof_of_the_other_kind_is_rejected() {
    let kinds: Vec<TxKind> = header(&fixture()).txs().map(|(_, kind)| kind).collect();
    let public = kinds.iter().position(|k| *k == TxKind::Public).expect("a public transaction");
    let private = kinds.iter().position(|k| *k == TxKind::Private).expect("a private one");

    let mut frames = fixture();
    frames.remove(tx_frames(&frames)[public] + 2);
    set_kind(&mut frames, public, TxKind::Private);
    assert!(matches!(run(&frames), Err(EpochError::Proof(_))), "{:?}", run(&frames).err());

    let mut frames = fixture();
    let simulation = frames[first_simulation(&frames)].clone();
    frames.insert(tx_frames(&frames)[private] + 2, simulation);
    set_kind(&mut frames, private, TxKind::Public);
    assert!(matches!(run(&frames), Err(EpochError::Proof(_))), "{:?}", run(&frames).err());
}

/// With the two tx base VKs exchanged in the route, the epoch is rejected:
/// every transaction's proof fails to verify against the VK of the other kind, and verifies
/// against its own.
#[test]
fn every_proof_fails_against_the_exchanged_tx_base_vks() {
    let frames = fixture();
    let input = EpochInput::<HonkEpoch>::read(&mut FrameReader::new(&frames)).expect("reads");
    let HonkEpoch { vks: [private, public] } = route();
    let exchanged = HonkEpoch { vks: [public, private] };
    let pairing = ArkworksPairing::new();
    assert!(matches!(
        aztec_epoch::run(&input, &exchanged, &pairing, &InPlace),
        Err(EpochError::Proof(_))
    ));
    for (i, ((_, kind), tx)) in input.header.txs().zip(&input.txs).enumerate() {
        let proof = [(kind.vk_index(), tx.proof.public_inputs, tx.proof.proof)];
        assert!(verify_with_vks(&exchanged.vks, &proof, &pairing, &InPlace).is_err(), "tx {i}");
        assert!(verify_with_vks(&route().vks, &proof, &pairing, &InPlace).is_ok(), "tx {i}");
    }
}

#[test]
fn a_transaction_with_other_constants_is_rejected() {
    let mut frames = fixture();
    with_header(&mut frames, |h| h.constants.vk_tree_root += Fr::ONE);
    assert_eq!(run(&frames).err(), Some(EpochError::Mismatch("a transaction's VK tree root")));

    let mut frames = fixture();
    with_header(&mut frames, |h| h.constants.protocol_contracts_hash += Fr::ONE);
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Mismatch("a transaction's protocol contracts hash"))
    );

    // Another chain id for the epoch and its blocks: the transactions' kernels still have theirs.
    let mut frames = fixture();
    with_header(&mut frames, |h| {
        h.constants.chain_id += Fr::ONE;
        for c in &mut h.checkpoints {
            for b in &mut c.blocks {
                b.global_variables.chain_id += Fr::ONE;
            }
        }
    });
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Mismatch("a transaction's chain id or version"))
    );

    let mut frames = fixture();
    with_header(&mut frames, |h| h.constants.version += Fr::ONE);
    assert_eq!(run(&frames).err(), Some(EpochError::Mismatch("a block's chain id or version")));
}

#[test]
fn a_simulation_that_differs_from_its_kernel_is_rejected() {
    let mismatch = |frames: Vec<Frame>| match run(&frames) {
        Err(EpochError::Mismatch(what)) => what.to_string(),
        Err(EpochError::MismatchIn(what, part)) => format!("{what} ({part})"),
        other => panic!("not a mismatch: {other:?}"),
    };
    let one = Fr::ONE;
    let cases: Vec<(&str, Vec<Frame>)> = vec![
        ("tx hash", with_tx(|tx| tx.hash = "0x01".into())),
        ("gas settings", with_tx(|tx| tx.gas_settings.gas_limits.l2_gas += 1)),
        ("effective gas fees", with_tx(|tx| tx.effective_gas_fees.fee_per_l2_gas += 1)),
        ("fee payer", with_tx(|tx| tx.fee_payer += one)),
        ("gas used by private", with_tx(|tx| tx.gas_used_by_private.da_gas += 1)),
        (
            "note hashes (revertible)",
            with_tx(|tx| tx.revertible_accumulated_data.note_hashes.push(one)),
        ),
        (
            "nullifiers (non-revertible)",
            with_tx(|tx| tx.non_revertible_accumulated_data.nullifiers[0] += one),
        ),
        (
            "L2 to L1 messages (non-revertible)",
            with_tx(|tx| {
                tx.non_revertible_accumulated_data.l2_to_l1_messages.push(ScopedL2ToL1Message {
                    message: L2ToL1Message { recipient: one, content: one },
                    contract_address: one,
                })
            }),
        ),
        (
            "public call requests (app logic)",
            with_tx(|tx| tx.app_logic_enqueued_calls[0].request.is_static_call ^= true),
        ),
        (
            "public call requests (setup)",
            with_tx(|tx| tx.setup_enqueued_calls.push(tx.app_logic_enqueued_calls[0].clone())),
        ),
        (
            "public call requests (teardown)",
            with_tx(|tx| tx.teardown_enqueued_call = Some(tx.app_logic_enqueued_calls[0].clone())),
        ),
        ("calldata hash", with_tx(|tx| tx.app_logic_enqueued_calls[0].calldata[1] += one)),
        (
            "a simulation's global variables",
            with_simulation(|input| input.global_variables.timestamp += 1),
        ),
        ("a simulation's configuration", with_simulation(|input| input.config.prover_id += one)),
        (
            "a simulation's configuration",
            with_simulation(|input| input.config.skip_fee_enforcement = true),
        ),
        (
            "a simulation's configuration",
            with_simulation(|input| input.config.collect_public_inputs = true),
        ),
    ];
    for (expected, frames) in cases {
        assert_eq!(mismatch(frames), expected);
    }
}

#[test]
fn a_simulation_with_other_protocol_contracts_is_rejected() {
    let frames = with_simulation(|input| {
        let mut addresses = input.protocol_contracts.derived_addresses.clone().into_vec();
        addresses[0] += Fr::ONE;
        input.protocol_contracts.derived_addresses =
            aztec_core::fixed_vec::FixedVec::from_vec(addresses).expect("same length");
    });
    assert_eq!(run(&frames).err(), Some(EpochError::Mismatch("a simulation's protocol contracts")));
}

/// The trees start from the previous block's header, which must be the last leaf of the archive
/// the epoch starts from.
#[test]
fn a_previous_header_not_in_the_archive_is_rejected() {
    let mut frames = fixture();
    with_header(&mut frames, |h| h.previous_block.total_fees += Fr::ONE);
    assert_eq!(run(&frames).err(), Some(EpochError::Mismatch("the previous block's header")));
}

/// The witness opens with the archive's leaf of the previous block (4 words) and its 30 siblings,
/// then the first transaction's first low leaf: its first nullifier's.
#[test]
fn a_wrong_witness_is_rejected() {
    let mut frames = fixture();
    witness(&mut frames)[4] ^= 1;
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Tree(TreeError::WitnessMismatch(MerkleTreeId::Archive)))
    );

    // After the archive's path to the previous block's header and the siblings of the L1-to-L2
    // message tree's first append, the first nullifier's low leaf index.
    let mut frames = fixture();
    witness(&mut frames)[4 + 30 * 4 + 36 * 4] = 1 << 40;
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Tree(TreeError::InvalidLowLeaf(MerkleTreeId::NullifierTree)))
    );

    let mut frames = fixture();
    witness(&mut frames).pop();
    assert!(matches!(run(&frames), Err(EpochError::Tree(TreeError::WitnessMissing(_)))));

    let mut frames = fixture();
    witness(&mut frames).push(0);
    assert_eq!(
        run(&frames).err(),
        Some(EpochError::Input("the trees' witness has items left over"))
    );
}

/// The fixture with `change` made to the contract class log hints of the block that publishes a
/// class.
fn with_class_logs(change: impl FnOnce(&mut Vec<(u32, Vec<Fr>)>)) -> Vec<Frame> {
    let mut frames = fixture();
    with_header(&mut frames, |h| {
        let logs = h
            .checkpoints
            .iter_mut()
            .flat_map(|c| &mut c.blocks)
            .map(|b| &mut b.contract_class_logs)
            .find(|logs| !logs.is_empty())
            .expect("the fixture publishes a class");
        change(logs);
    });
    frames
}

#[test]
fn a_contract_class_log_hint_that_is_not_its_kernels_log_is_rejected() {
    let not_the_kernels =
        || Some(EpochError::Mismatch("a contract class log that is not the kernel's"));
    let other_length =
        || Some(EpochError::Input("a contract class log hint of another length than its log"));
    let cases = [
        (
            "a payload field",
            with_class_logs(|logs| *logs[0].1.last_mut().expect("a payload") += Fr::ONE),
            not_the_kernels(),
        ),
        ("a header field", with_class_logs(|logs| logs[0].1[3] += Fr::ONE), not_the_kernels()),
        (
            "one field short",
            with_class_logs(|logs| {
                logs[0].1.pop();
            }),
            other_length(),
        ),
        ("one field long", with_class_logs(|logs| logs[0].1.push(Fr::ZERO)), other_length()),
        (
            "no hint",
            with_class_logs(|logs| {
                logs.remove(0);
            }),
            Some(EpochError::Input("a contract class log without its hint")),
        ),
    ];
    for (change, frames, expected) in cases {
        assert_eq!(run(&frames).err(), expected, "{change}");
    }
}

/// The id of the class the fixture publishes: the second field of its contract class log, and the
/// index of the block that publishes it.
fn published_class(frames: &[Frame]) -> (Fr, usize) {
    let h = header(frames);
    let mut logs = h.blocks().enumerate().flat_map(|(block, b)| {
        b.contract_class_logs.iter().map(move |(_, fields)| (fields[1], block))
    });
    let published = logs.next().expect("the fixture publishes a class");
    assert!(logs.next().is_none(), "the fixture publishes one class");
    published
}

/// The index of the block of each public transaction of the fixture.
fn public_tx_blocks(frames: &[Frame]) -> Vec<usize> {
    let h = header(frames);
    let blocks = h.blocks().enumerate().flat_map(|(block, b)| {
        b.txs.iter().filter(|kind| **kind == TxKind::Public).map(move |_| block)
    });
    blocks.collect()
}

/// The current class of the contract that each public transaction's first app logic call calls.
fn called_classes(txs: &[PathBuf]) -> Vec<Fr> {
    txs.iter()
        .map(|path| {
            let hints = load_inputs(path).hints;
            let address = hints.tx.app_logic_enqueued_calls[0].request.contract_address;
            let called = hints.contract_instances.iter().find(|h| h.address == address);
            called.expect("the called instance").instance.current_contract_class_id
        })
        .collect()
}

/// The indices of the frames of the public transactions' simulation inputs.
fn simulations(frames: &[Frame]) -> Vec<usize> {
    let mut at = FIRST_TX;
    let mut simulations = Vec::new();
    for (_, kind) in header(frames).txs() {
        at += 2;
        if kind == TxKind::Public {
            simulations.push(at);
            at += 1;
        }
    }
    simulations
}

/// The fixture with its public transactions' simulation inputs recorded again from their AVM
/// inputs, as the fixture's loader records them, after `change` to the `n`th one's.
fn with_avm_inputs(n: usize, change: impl FnOnce(&mut AvmProvingInputs)) -> Vec<Frame> {
    let mut frames = fixture();
    let prover_id = header(&frames).constants.prover_id;
    let mut change = Some(change);
    let mut batch = BatchCache::default();
    for (i, (at, path)) in simulations(&frames).into_iter().zip(public_tx_fixtures()).enumerate() {
        let mut inputs = load_inputs(&path);
        if i == n
            && let Some(change) = change.take()
        {
            change(&mut inputs);
        }
        let mut input =
            GuestInput::from_proving_inputs_in_batch(inputs, Some(prover_id), false, &mut batch)
                .expect("the answers record");
        input.config.collect_public_inputs = false;
        input.db_answers.merkle_db = Cow::Owned(Vec::new());
        let bytes = avm_guest::encode_input(&input).expect("the input encodes");
        frames[at] = Frame::Words(codec::from_bytes(&bytes).expect("whole words"));
    }
    frames
}

/// A class's payload must be the one its id derives from: one byte changed in the bytecode the
/// contract DB gives for the class the epoch publishes, or for the token's, is rejected.
#[test]
fn a_class_whose_payload_differs_in_one_byte_is_rejected() {
    let frames = fixture();
    let (published, _) = published_class(&frames);
    let txs = public_tx_fixtures();
    let called = called_classes(&txs);
    let token = *called.iter().find(|class| **class != published).expect("a call to the token");
    assert_eq!(run(&with_avm_inputs(usize::MAX, |_| {})), run(&frames));
    for class in [published, token] {
        let first = txs
            .iter()
            .position(|path| {
                load_inputs(path).hints.contract_classes.iter().any(|h| h.class.id == class)
            })
            .expect("a transaction retrieves the class");
        let frames = with_avm_inputs(first, |inputs| {
            for hint in inputs.hints.contract_classes.iter_mut().filter(|h| h.class.id == class) {
                hint.class.packed_bytecode[0] ^= 1;
            }
        });
        assert_eq!(
            run(&frames).err(),
            Some(EpochError::Simulation(GuestError::Simulation(
                SimulationError::InvalidContractClass("class id does not derive from the class")
            ))),
            "class {class:?}"
        );
    }
}

/// A transaction in a later block calls the class the epoch publishes, and its simulation is the
/// node's.
#[test]
fn the_class_published_in_the_epoch_runs_as_the_node_ran_it() {
    let frames = fixture();
    let (published, publishing_block) = published_class(&frames);
    let txs = public_tx_fixtures();
    let at = called_classes(&txs)
        .iter()
        .position(|class| *class == published)
        .expect("a public transaction calls the class the epoch publishes");
    assert!(public_tx_blocks(&frames)[at] > publishing_block);
    if let Err(differences) = check_parity(&txs[at]) {
        panic!("{}: {differences:#?}", txs[at].display());
    }
    assert!(!load_inputs(&txs[at]).public_inputs.reverted);
    run(&frames).expect("the fixture runs");
}

fn fr(v: &serde_json::Value) -> Fr {
    let text = v.as_str().expect("a field").trim_start_matches("0x");
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
        .collect();
    Fr::from_be_bytes_canonical(&bytes.try_into().expect("32 bytes")).expect("a field")
}

/// The hashes of each transaction's L2-to-L1 messages as the node's tx effects hold them, by
/// checkpoint and block, from the fixture in `dir`.
fn recorded_messages(dir: &Path) -> Vec<Vec<Vec<Vec<Fr>>>> {
    let fixture = json(dir);
    let list = |v: &serde_json::Value| v.as_array().expect("an array").clone();
    list(&fixture["checkpoints"])
        .iter()
        .map(|c| {
            list(&c["blocks"])
                .iter()
                .map(|b| {
                    list(&b["txs"])
                        .iter()
                        .map(|t| list(&t["l2ToL1Msgs"]).iter().map(fr).collect())
                        .collect()
                })
                .collect()
        })
        .collect()
}

/// The epoch tree's root after each checkpoint, from each transaction's message hashes.
fn epoch_out_hashes(messages: &[Vec<Vec<Vec<Fr>>>]) -> Vec<Fr> {
    let mut tree = EpochTree::default();
    messages
        .iter()
        .map(|blocks| {
            let blocks: Vec<Fr> = blocks
                .iter()
                .map(|txs| block_out_hash(&txs.iter().map(|m| tx_out_hash(m)).collect::<Vec<_>>()))
                .collect();
            tree.append(checkpoint_out_hash(&blocks)).expect("at most 32 checkpoints")
        })
        .collect()
}

/// The committed fixture holds messages in both directions: its out hash is not the empty epoch's
/// and moves with its second checkpoint, and its inbox rolling hash starts from a message a block
/// before the epoch appended and moves within it. These fail if a regeneration loses the messages.
#[test]
fn the_fixture_holds_messages_in_both_directions() {
    let frames = fixture();
    let outcome = run(&frames).expect("the fixture runs");
    let out = &outcome.output;
    let headers = &outcome.checkpoint_headers;
    assert_ne!(out.out_hash, EMPTY_EPOCH_OUT_HASH);
    assert_ne!(headers[0].epoch_out_hash, EMPTY_EPOCH_OUT_HASH);
    assert_ne!(headers[0].epoch_out_hash, headers[1].epoch_out_hash);
    assert_ne!(out.previous_inbox_rolling_hash, Fr::ZERO);
    assert_ne!(out.end_inbox_rolling_hash, out.previous_inbox_rolling_hash);
    let consumed: Vec<usize> = header(&frames)
        .checkpoints
        .iter()
        .map(|c| c.blocks.iter().map(|b| b.l1_to_l2_messages.len()).sum())
        .collect();
    assert_eq!(consumed, [2, 0, 1]);
}

/// Each checkpoint header's out hash is the tree of the message hashes the node's tx effects hold,
/// computed apart from the program.
#[test]
fn the_out_hash_is_the_tree_of_the_nodes_message_hashes() {
    let outcome = run(&node_fixture()).expect("the fixture runs");
    let roots = epoch_out_hashes(&recorded_messages(&node_fixture_dir()));
    let headers: Vec<Fr> = outcome.checkpoint_headers.iter().map(|h| h.epoch_out_hash).collect();
    assert_eq!(headers, roots);
}

/// From the fixture's message hashes: one changed hash, two swapped hashes, and the first message
/// of three moved to the next transaction each give another out hash. (Not every move does: see
/// `out_hash`'s `the_out_hash_does_not_commit_to_which_transaction_sent_a_message`.)
#[test]
fn the_out_hash_depends_on_every_message_and_its_order() {
    let messages = recorded_messages(&fixture_dir());
    let root = |m: &[Vec<Vec<Vec<Fr>>>]| *epoch_out_hashes(m).last().expect("a checkpoint");
    let original = root(&messages);
    let mut senders = Vec::new();
    for (c, blocks) in messages.iter().enumerate() {
        for (b, txs) in blocks.iter().enumerate() {
            senders.extend((0..txs.len()).filter(|&t| !txs[t].is_empty()).map(|t| (c, b, t)));
        }
    }
    let counts: Vec<usize> = senders.iter().map(|&(c, b, t)| messages[c][b][t].len()).collect();
    assert_eq!(counts, [3, 1, 1]);

    for &(c, b, t) in &senders {
        for i in 0..messages[c][b][t].len() {
            let mut changed = messages.clone();
            changed[c][b][t][i] += Fr::ONE;
            assert_ne!(root(&changed), original, "message {i} of {c}, {b}, {t}");
        }
    }
    let (c, b, t) = senders[0];
    let mut swapped = messages.clone();
    swapped[c][b][t].swap(0, 1);
    assert_ne!(root(&swapped), original);
    let [(c1, b1, t1), (c2, b2, t2)] = [senders[1], senders[2]];
    let mut swapped = messages.clone();
    swapped[c1][b1][t1][0] = messages[c2][b2][t2][0];
    swapped[c2][b2][t2][0] = messages[c1][b1][t1][0];
    assert_ne!(root(&swapped), original);
    let txs: Vec<(usize, usize, usize)> = messages
        .iter()
        .enumerate()
        .flat_map(|(c, blocks)| {
            blocks
                .iter()
                .enumerate()
                .flat_map(move |(b, txs)| (0..txs.len()).map(move |t| (c, b, t)))
        })
        .collect();
    let (nc, nb, nt) = txs[txs.iter().position(|p| *p == (c, b, t)).expect("the sender") + 1];
    let mut moved = messages.clone();
    let message = moved[c][b][t].remove(0);
    moved[nc][nb][nt].insert(0, message);
    assert_ne!(root(&moved), original);
}

fn l1_to_l2_messages(h: &mut Header, checkpoint: usize) -> &mut Vec<Fr> {
    &mut h.checkpoints[checkpoint].blocks[0].l1_to_l2_messages
}

/// The input's L1-to-L2 messages go into the message tree, whose root each block header holds, and
/// into their checkpoint header's inbox rolling hash. One changed, two swapped, one dropped, or one
/// moved to the next checkpoint, in the first block: the second block's transactions are anchored
/// to it, so their anchor check rejects the epoch. One changed or dropped in the last block, or
/// moved to the checkpoint before it: the epoch runs to other checkpoint header hashes, which L1
/// does not have. A move between checkpoints leaves the chain's end where it was.
#[test]
fn changed_l1_to_l2_messages_are_rejected_or_change_their_checkpoints_header() {
    let original = run(&fixture()).expect("the fixture runs");
    let changed = |change: &dyn Fn(&mut Header)| {
        let mut frames = fixture();
        with_header(&mut frames, change);
        run(&frames)
    };
    let first: [&dyn Fn(&mut Header); 4] = [
        &|h| l1_to_l2_messages(h, 0)[1] += Fr::ONE,
        &|h| l1_to_l2_messages(h, 0).swap(0, 1),
        &|h| {
            l1_to_l2_messages(h, 0).remove(1);
        },
        &|h| {
            let leaf = l1_to_l2_messages(h, 0).remove(1);
            l1_to_l2_messages(h, 1).push(leaf);
        },
    ];
    for (i, change) in first.into_iter().enumerate() {
        let anchor = EpochError::Mismatch("a transaction's anchor block");
        assert_eq!(changed(change).err(), Some(anchor), "change {i}");
    }

    let hashes = |o: &Outcome| o.output.checkpoint_header_hashes.clone();
    let last: [&dyn Fn(&mut Header); 2] = [&|h| l1_to_l2_messages(h, 2)[0] += Fr::ONE, &|h| {
        l1_to_l2_messages(h, 2).remove(0);
    }];
    for change in last {
        let outcome = changed(change).expect("the epoch runs");
        assert_eq!(hashes(&outcome)[..2], hashes(&original)[..2]);
        assert_ne!(hashes(&outcome)[2], hashes(&original)[2]);
        assert_ne!(outcome.output.end_inbox_rolling_hash, original.output.end_inbox_rolling_hash);
    }
    let moved = changed(&|h| {
        let leaf = l1_to_l2_messages(h, 2).remove(0);
        l1_to_l2_messages(h, 1).push(leaf);
    })
    .expect("the epoch runs");
    assert_eq!(moved.output.end_inbox_rolling_hash, original.output.end_inbox_rolling_hash);
    assert_ne!(hashes(&moved)[1], hashes(&original)[1]);
    assert_ne!(hashes(&moved)[2], hashes(&original)[2]);
}

/// A public transaction consumes an L1-to-L2 message that an earlier block of the epoch appended:
/// the simulator reads its leaf from the trees the program built, and the transaction runs as the
/// node ran it.
#[test]
fn the_public_consumption_of_an_epoch_message_runs_as_the_node_ran_it() {
    let fixture_json = json(&fixture_dir());
    let start: u64 = fixture_json["start"]["l1ToL2"]["paths"][0]["index"]
        .as_str()
        .expect("an index")
        .parse()
        .expect("a number");
    let mut appended = Vec::new();
    let mut consumer = None;
    for c in fixture_json["checkpoints"].as_array().expect("checkpoints") {
        for b in c["blocks"].as_array().expect("blocks") {
            for t in b["txs"].as_array().expect("txs") {
                let message = &t["consumesL1ToL2Message"];
                if message.is_object() {
                    let index: u64 =
                        message["index"].as_str().expect("an index").parse().expect("n");
                    let in_epoch = usize::try_from(index - start).expect("appended in the epoch");
                    assert_eq!(appended.get(in_epoch), Some(&fr(&message["msgHash"])));
                    consumer = Some(t["dir"].as_str().expect("a directory").to_string());
                }
            }
            appended.extend(b["l1ToL2Messages"].as_array().expect("messages").iter().map(fr));
        }
    }
    let input = fixture_dir().join(consumer.expect("a consumer")).join("avm_inputs.bin");
    if let Err(differences) = check_parity(&input) {
        panic!("{}: {differences:#?}", input.display());
    }
    assert!(!load_inputs(&input).public_inputs.reverted);
    run(&fixture()).expect("the fixture runs");
}

/// A private-only transaction's L2-to-L1 messages are its kernel's, which its tx base proof
/// commits to: one message's content changed in the public inputs breaks the proof.
#[test]
fn a_changed_l2_to_l1_message_in_a_kernel_breaks_its_proof() {
    let mut frames = fixture();
    let mut at = FIRST_TX;
    let mut changed = false;
    for (_, kind) in header(&frames).txs() {
        let Frame::Bytes(bytes) = &frames[at] else { panic!("public inputs are bytes") };
        let fields: Vec<Fr> = bytes
            .chunks(32)
            .map(|c| Fr::from_be_bytes_canonical(c.try_into().expect("32")).expect("a field"))
            .collect();
        let kernel = Kernel::new(kind, &fields).expect("a kernel");
        if kind == TxKind::Private
            && let Some(message) = kernel.l2_to_l1_msgs(Half::NonRevertible).next()
        {
            let i = fields.iter().position(|f| *f == message.message.content).expect("its content");
            let Frame::Bytes(bytes) = &mut frames[at] else { panic!("public inputs are bytes") };
            bytes[32 * i + 31] ^= 1;
            changed = true;
            break;
        }
        at += if kind == TxKind::Public { 3 } else { 2 };
    }
    assert!(changed, "a private-only transaction sends a message");
    assert!(matches!(run(&frames), Err(EpochError::Proof(_))));
}

/// A transaction's effects, decoded from its blob fields.
#[derive(Clone)]
struct Effects {
    reverted: bool,
    tx_hash: Fr,
    fee: Fr,
    note_hashes: Vec<Fr>,
    nullifiers: Vec<Fr>,
    messages: Vec<Fr>,
    writes: Vec<PublicDataWrite>,
    private_logs: Vec<Vec<Fr>>,
    public_logs: Vec<PublicLog>,
    class_log: Option<(Fr, Vec<Fr>)>,
}

/// `count` bits of `f` from bit `from`.
fn bits(f: &Fr, from: u32, count: u32) -> usize {
    let limbs = f.to_canonical_limbs();
    (from..from + count)
        .rev()
        .fold(0, |v, at| (v << 1) | ((limbs[(at / 64) as usize] >> (at % 64)) & 1) as usize)
}

impl Effects {
    /// The effects of the transaction whose blob fields start `fields`, and its number of fields.
    fn decode(fields: &[Fr]) -> (Effects, usize) {
        let marker = &fields[0];
        let mut at = 3;
        let mut take = |n: usize| {
            at += n;
            fields[at - n..at].to_vec()
        };
        let note_hashes = take(bits(marker, 168, 16));
        let nullifiers = take(bits(marker, 152, 16));
        let messages = take(bits(marker, 136, 16));
        let writes = take(2 * bits(marker, 120, 16))
            .chunks(2)
            .map(|w| PublicDataWrite { leaf_slot: w[0], value: w[1] })
            .collect();
        let private_logs = (0..bits(marker, 104, 16))
            .map(|_| {
                let length = take(1)[0].to_canonical_limbs()[0] as usize;
                take(length)
            })
            .collect();
        let mut public_logs = Vec::new();
        let mut left = bits(marker, 56, 32);
        while left > 0 {
            let head = take(2);
            let length = head[0].to_canonical_limbs()[0] as usize;
            public_logs.push(PublicLog { fields: take(length), contract_address: head[1] });
            left -= 2 + length;
        }
        let class_log_length = bits(marker, 40, 16);
        let class_log = (class_log_length > 0).then(|| (take(1)[0], take(class_log_length)));
        let effects = Effects {
            reverted: bits(marker, 32, 8) != 0,
            tx_hash: fields[1],
            fee: fields[2],
            note_hashes,
            nullifiers,
            messages,
            writes,
            private_logs,
            public_logs,
            class_log,
        };
        (effects, bits(marker, 0, 32))
    }

    /// The transaction's blob fields and its leaf of the tx effects tree.
    fn write(&self) -> (Vec<Fr>, Fr) {
        let private_logs: Vec<&[Fr]> = self.private_logs.iter().map(Vec::as_slice).collect();
        let class_log = self.class_log.as_ref().map(|(address, fields)| {
            let (header, payload) = fields.split_first_chunk().expect("a header");
            ClassLog {
                contract_address: *address,
                hash: contract_class_log_hash(header, &contract_class_log_payload_digest(payload)),
                fields,
            }
        });
        let effect = TxEffect {
            reverted: self.reverted,
            tx_hash: self.tx_hash,
            transaction_fee: self.fee,
            note_hashes: &self.note_hashes,
            nullifiers: &self.nullifiers,
            l2_to_l1_msgs: &self.messages,
            public_data_writes: &self.writes,
            private_logs: &private_logs,
            public_logs: &self.public_logs,
            contract_class_log: class_log,
        };
        let mut fields = Vec::new();
        let leaf = effect.write(&mut fields).expect("fits");
        (fields, leaf)
    }
}

/// Each block's transactions' effects, decoded from the blob fields the program computed.
fn blocks_effects(outcome: &Outcome) -> Vec<Vec<Effects>> {
    let mut blocks = Vec::new();
    for data in &outcome.transition.blobs {
        let mut start = 0;
        for end in &data.block_ends {
            let mut txs = Vec::new();
            let mut at = start;
            while at < end - BLOCK_END_FIELDS {
                let (effects, length) = Effects::decode(&data.fields[at..]);
                assert_eq!(effects.write().0, &data.fields[at..at + length], "a transaction");
                txs.push(effects);
                at += length;
            }
            assert_eq!(at, end - BLOCK_END_FIELDS);
            blocks.push(txs);
            start = *end;
        }
    }
    blocks
}

fn effects_root(txs: &[Effects]) -> Fr {
    let leaves: Vec<Fr> = txs.iter().map(|t| t.write().1).collect();
    tx_effects::root(&leaves)
}

/// Each block header's tx effects tree root is the tree of its transactions' effects as the blob
/// fields hold them, and its sponge blob hash is zero.
#[test]
fn the_tx_effects_roots_are_of_the_blob_fields_and_the_sponge_blob_hashes_zero() {
    let outcome = run(&node_fixture()).expect("the fixture runs");
    let blocks = blocks_effects(&outcome);
    assert_eq!(blocks.len(), outcome.transition.headers.len());
    for (txs, header) in blocks.iter().zip(&outcome.transition.headers) {
        assert_eq!(effects_root(txs), header.tx_effects_tree_root);
        assert_eq!(txs.is_empty(), header.tx_effects_tree_root.is_zero());
        assert_eq!(header.sponge_blob_hash, Fr::ZERO);
    }
}

/// A block's tx effects tree root changes with one field of any category of one of its
/// transactions, its fee, its revert code, or the order of two transactions.
#[test]
fn the_tx_effects_root_depends_on_every_category_the_fee_the_revert_code_and_the_order() {
    let blocks = blocks_effects(&run(&fixture()).expect("the fixture runs"));
    fn bump(f: &mut Fr) {
        *f += Fr::ONE;
    }
    type Change = (&'static str, fn(&Effects) -> bool, fn(&mut Effects));
    let changes: [Change; 9] = [
        ("note hashes", |e| !e.note_hashes.is_empty(), |e| bump(&mut e.note_hashes[0])),
        ("nullifiers", |e| !e.nullifiers.is_empty(), |e| bump(&mut e.nullifiers[0])),
        ("L2-to-L1 messages", |e| !e.messages.is_empty(), |e| bump(&mut e.messages[0])),
        ("public data writes", |e| !e.writes.is_empty(), |e| bump(&mut e.writes[0].value)),
        ("private logs", |e| !e.private_logs.is_empty(), |e| bump(&mut e.private_logs[0][0])),
        (
            "public logs",
            |e| e.public_logs.iter().any(|l| !l.fields.is_empty()),
            |e| {
                let log = e.public_logs.iter_mut().find(|l| !l.fields.is_empty());
                bump(&mut log.expect("a log").fields[0]);
            },
        ),
        (
            "contract class log",
            |e| e.class_log.is_some(),
            |e| bump(e.class_log.as_mut().and_then(|(_, f)| f.last_mut()).expect("a log")),
        ),
        ("fee", |_| true, |e| bump(&mut e.fee)),
        ("revert code", |_| true, |e| e.reverted = !e.reverted),
    ];
    for (name, applies, change) in changes {
        let (b, t) = blocks
            .iter()
            .enumerate()
            .find_map(|(b, txs)| txs.iter().position(applies).map(|t| (b, t)))
            .unwrap_or_else(|| panic!("the fixture has {name}"));
        let mut txs = blocks[b].clone();
        change(&mut txs[t]);
        assert_ne!(effects_root(&txs), effects_root(&blocks[b]), "{name}");
    }
    let mut txs = blocks.iter().find(|txs| txs.len() >= 2).expect("a block of two").clone();
    let original = effects_root(&txs);
    txs.swap(0, 1);
    assert_ne!(effects_root(&txs), original, "two transactions swapped");
}

/// The IPA proof of the fold of the tx base proofs' IPA claims is checked: one with a changed
/// `a_0` is rejected.
#[test]
fn a_wrong_ipa_proof_is_rejected() {
    let mut frames = fixture();
    let at = frames.len() - 3;
    let Frame::Bytes(proof) = &mut frames[at] else { panic!("the IPA proof is bytes") };
    // The low bit of `a_0`'s low limb, the 63rd of the proof's 64 fields.
    proof[32 * 62 + 31] ^= 1;
    assert!(matches!(run(&frames), Err(EpochError::Proof(_))), "{:?}", run(&frames).err());
}
