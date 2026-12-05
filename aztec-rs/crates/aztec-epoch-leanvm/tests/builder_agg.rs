//! The epoch builder ([`EpochBuilder`]) with the leanVM aggregate host route ([`HostLeanVmAgg`]):
//! a `leanvm-agg-epoch` input built from blocks directly, no Chonk input converted.
//!
//! 1. The recorded epoch `testdata/epoch-72` through the stand-in route ([`LeanVmAggEpoch`]): each
//!    transaction's payload is its kernel public inputs. The builder's digest is the Chonk route's
//!    (`input.out`), with a mock aggregate and, with `AZTEC_LEANVM_AGG` / `AZTEC_LEANVM_AGG_KEY`
//!    (as `epoch72_agg.rs`), with the real aggregate of its 79 stand-in client proofs; with
//!    `AZTEC_AGG_EPOCH72_INPUT` (the transcoded input `leanvm-agg-epoch-input-builder` wrote) the
//!    input is byte for byte that one.
//! 2. A synthetic epoch around the four REAL client transactions (gen.py's pq1-fr transfers a, b,
//!    c, d, TxStatement v1a) through the real-client route ([`LeanVmAggEpochV1a`]), from an
//!    in-memory start state ([`MemoryStart`]) whose archive holds their anchor headers. The node's
//!    block and checkpoint headers are made by running the stepper itself (there is no node here).
//!    The builder's finish verifies the real aggregate of the four client proofs with the key v3,
//!    and the program's own run of the written input gives the builder's digest. Variables:
//!    `AZTEC_LEANVM_REAL_{DIR,AGG,KEY}` (as `real_clients.rs`), `AZTEC_LEANVM_REAL_AGG1` (the
//!    aggregate of client a alone), `AZTEC_LEANVM_REAL_INPUT_OUT` (where to keep the input).
//! 3. Several real client transactions with distinct nullifiers (gen.py's configs under
//!    `GEN_SEED`) in one block, with the real aggregate of their client proofs, and the guest's
//!    negatives (`AZTEC_LEANVM_MULTI_{DIR,AGG,KEY,OUT}`).
//!
//! Without the variables the parts that need them say so and pass.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use aztec_core::constants::FEE_JUICE_ADDRESS;
use aztec_core::hashing::{compute_leaf_slot, fee_juice_balance_slot};
use aztec_core::trees::{LeafPreimage, LoadedLeaves, TreeError, WitnessSource};
use aztec_core::types::GasFees;
use aztec_core::types::MerkleTreeId;
use aztec_crypto::Fr;
use aztec_crypto::advice::InPlace;
use aztec_epoch::header::BlockHeader;
use aztec_epoch::input::{BlsPoint, CheckpointEnd, Constants, EpochFrame, FORMAT_VERSION};
use aztec_epoch::{Epoch, TxStep};
use aztec_epoch_builder::builder::{BuildError, EpochBuilder, Options, Sources};
use aztec_epoch_builder::contracts::EpochContracts;
use aztec_epoch_builder::env::RecordingEnv;
use aztec_epoch_builder::genesis::MemoryStart;
use aztec_epoch_builder::inputs::{
    BlockInput, CheckpointInput, EpochStart, Record, read_records, write_records,
};
use aztec_epoch_builder::leanvm::{HostLeanVmAgg, V1aTx, standin_payload};
use aztec_epoch_builder::route::{HostChonkEpoch, HostRoute, prepare};
use aztec_epoch_builder::seed::{ContractSeed, Hinting, Seed, SeededContracts, StartState};
use aztec_epoch_leanvm::agg::{
    AggregateVerifier, LeanVmAggEpoch, LeanVmAggEpochV1a, LeanVmAggVerifier, MockAggregateVerifier,
    TxStatement,
};
use aztec_epoch_leanvm::stmt_v1a::{ANCHOR_FIELDS, HEADER_TIMESTAMP, MAX_TX_LIFETIME, decode_v1a};

const EPOCH_72_DIGEST: &str = "ee5ad00bac1e647e9420d151a7e05f8c582442c5803c6e342a689df33033d7ab";

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/epoch-72")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aztec-epoch-leanvm-builder-{name}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// epoch-72's request log with each transaction's Chonk proof replaced by the stand-in payload of
/// the kernel public inputs it binds (the hiding kernel's, without the tx hash and anchor hash the
/// tx base adds), and its seed.
fn standin_records() -> &'static (Vec<Record>, Seed) {
    static RECORDS: OnceLock<(Vec<Record>, Seed)> = OnceLock::new();
    RECORDS.get_or_init(|| {
        let chonk = HostChonkEpoch::compiled_in().unwrap();
        let mut records = read_records(&testdata().join("run.bin")).unwrap();
        for record in &mut records {
            if let Record::Block(block) = record {
                for tx in &mut block.txs {
                    let kernel = prepare(&chonk.route, tx.kind, &tx.proof).unwrap().kernel;
                    tx.proof = standin_payload(&kernel[..kernel.len() - 2]);
                }
            }
        }
        (records, Seed::read(&testdata().join("seed.bin")).unwrap())
    })
}

fn build_standin<'h, V: AggregateVerifier + Sync>(
    host: &'h HostLeanVmAgg<LeanVmAggEpoch<V>>,
    name: &str,
) -> (EpochBuilder<'h, HostLeanVmAgg<LeanVmAggEpoch<V>>>, Vec<TxStatement>, PathBuf) {
    let (records, seed) = standin_records();
    let dir = scratch(name);
    let mut options = Options::new(dir.join("frames"));
    options.preflight = true;
    let mut records = records.iter().cloned();
    let Some(Record::Start(start)) = records.next() else { panic!("no start") };
    let (s, b) = seed.sources();
    let sources = Sources { start: Box::new(s), base: Box::new(b) };
    let mut builder = EpochBuilder::start(host, *start, sources, options).unwrap();
    let mut statements = Vec::new();
    for record in records {
        if let Record::Block(block) = &record {
            for tx in &block.txs {
                builder.add_tx(tx).unwrap();
            }
            statements.extend(host.statements(&block.txs).unwrap());
        }
        builder.apply(record).unwrap();
    }
    (builder, statements, dir)
}

/// The stand-in route through the builder, mock aggregate: the Chonk route's digest.
#[test]
fn epoch_72_standin_through_the_builder_mock_aggregate() {
    let host = HostLeanVmAgg { route: LeanVmAggEpoch { verifier: MockAggregateVerifier } };
    let (builder, statements, dir) = build_standin(&host, "standin-mock");
    assert_eq!(statements.len(), 79);
    let out = dir.join("input.bin");
    let report = builder.finish_with(&out, &MockAggregateVerifier::prove(&statements)).unwrap();
    eprintln!(
        "epoch-72 stand-in route, builder, mock aggregate: {} ({} B)",
        hex::encode(report.digest),
        report.input_bytes
    );
    assert_eq!(hex::encode(report.digest), EPOCH_72_DIGEST);
    let mut swapped = statements.clone();
    swapped.swap(3, 4);
    let refused =
        builder.finish_with(&dir.join("bad.bin"), &MockAggregateVerifier::prove(&swapped));
    assert!(matches!(refused, Err(BuildError::Finish(_))), "{refused:?}");
    fs::remove_dir_all(&dir).unwrap();
}

/// The stand-in route through the builder with the real aggregate of epoch-72's 79 client proofs.
#[test]
fn epoch_72_standin_through_the_builder_real_aggregate() {
    let (Some(agg_dir), Some(key)) =
        (std::env::var_os("AZTEC_LEANVM_AGG"), std::env::var_os("AZTEC_LEANVM_AGG_KEY"))
    else {
        eprintln!("AZTEC_LEANVM_AGG / AZTEC_LEANVM_AGG_KEY not set: skipped");
        return;
    };
    let verifier = LeanVmAggVerifier::from_dir(Path::new(&key)).unwrap();
    let host = HostLeanVmAgg { route: LeanVmAggEpoch { verifier } };
    let (builder, _, dir) = build_standin(&host, "standin-real");
    let aggregate = fs::read(Path::new(&agg_dir).join("agg_n79.proof")).unwrap();
    let out = dir.join("input.bin");
    let report = builder.finish_with(&out, &aggregate).unwrap();
    eprintln!(
        "epoch-72 stand-in route, builder, real aggregate ({} B): {} ({} B input)",
        aggregate.len(),
        hex::encode(report.digest),
        report.input_bytes
    );
    assert_eq!(hex::encode(report.digest), EPOCH_72_DIGEST);
    if let Some(transcoded) = std::env::var_os("AZTEC_AGG_EPOCH72_INPUT") {
        assert!(fs::read(&out).unwrap() == fs::read(transcoded).unwrap(), "the inputs differ");
        eprintln!("the input is byte for byte the transcoded one (AZTEC_AGG_EPOCH72_INPUT)");
    }
    let other = fs::read(Path::new(&agg_dir).join("agg_n32.proof")).unwrap();
    let refused = builder.finish_with(&dir.join("bad.bin"), &other);
    assert!(
        matches!(refused, Err(BuildError::Finish(_))),
        "another epoch's aggregate: {refused:?}"
    );
    fs::remove_dir_all(&dir).unwrap();
}

fn fr_hex(s: &str) -> Fr {
    let h = s.trim_start_matches("0x");
    let b = hex::decode(format!("{h:0>64}")).unwrap();
    Fr::from_be_bytes_canonical(&b.try_into().unwrap()).unwrap()
}

fn fr_le(b: &[u8; 32]) -> Fr {
    let mut be = *b;
    be.reverse();
    Fr::from_be_bytes_canonical(&be).unwrap()
}

/// The anchor block's number in the header (`header.rs`'s field order).
const HEADER_BLOCK_NUMBER: usize = 14;
const PREVIOUS: u32 = 8;

/// The real transactions, each anchored to its own block 1, 2, ...: a Turbo header whose fields
/// 0, 4, 6, 8 and 16 (the timestamp) are the five the client's anchor hash opens, its block
/// number, and other fields arbitrary (the archive membership of its hash binds them).
fn real_txs(dir: &Path) -> Vec<V1aTx> {
    let j: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("turbo_txs.json")).unwrap()).unwrap();
    j.as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let anchor: Vec<Fr> = t["anchor"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| fr_hex(x.as_str().unwrap()))
                .collect();
            let mut header: Vec<Fr> =
                (0..23u64).map(|f| Fr::from_u64(1000 * (i as u64 + 1) + f)).collect();
            assert_eq!(anchor.len(), ANCHOR_FIELDS.len(), "a 5-field anchor (with its timestamp)");
            for (at, f) in ANCHOR_FIELDS.into_iter().zip(&anchor) {
                header[at] = *f;
            }
            header[HEADER_BLOCK_NUMBER] = Fr::from_u64(i as u64 + 1);
            V1aTx {
                program: t["program"].as_u64().unwrap() as u8,
                statement: hex::decode(t["statement"].as_str().unwrap()).unwrap(),
                anchor_header: header,
            }
        })
        .collect()
}

/// The synthetic block's timestamp: an hour after the latest anchor's, which is within every
/// transaction's lifetime (each expires `MAX_TX_LIFETIME` after its anchor).
fn block_timestamp(txs: &[V1aTx]) -> u64 {
    let anchor =
        txs.iter().map(|t| t.anchor_header[HEADER_TIMESTAMP].to_u64().unwrap()).max().unwrap();
    let ts = anchor + 3600;
    for (i, t) in txs.iter().enumerate() {
        let s = decode_v1a(&t.statement).unwrap();
        let at = t.anchor_header[HEADER_TIMESTAMP].to_u64().unwrap();
        assert_eq!(
            s.expiration_timestamp,
            at + MAX_TX_LIFETIME,
            "tx {i}: the PXE's default expiration"
        );
        assert!(ts <= s.expiration_timestamp, "tx {i} expires before the block");
    }
    ts
}

/// What a node would have: the block's and the checkpoint's headers, by running the stepper over
/// a copy of the start state, as the sequencer's world state would.
fn node_headers<R: HostRoute>(
    host: &R,
    start: &EpochStart,
    trees: &MemoryStart,
    block: &BlockInput,
) -> (BlockHeader, CheckpointInput) {
    node_headers_checked(host, start, trees, block).unwrap()
}

/// [`node_headers`], with the stepper's refusal of the block as an error.
fn node_headers_checked<R: HostRoute>(
    host: &R,
    start: &EpochStart,
    trees: &MemoryStart,
    block: &BlockInput,
) -> Result<(BlockHeader, CheckpointInput), aztec_epoch::EpochError> {
    let mut trees = trees.clone();
    let mut base = SeededContracts::new(&ContractSeed::default());
    let mut contracts = EpochContracts::default();
    let mut env = RecordingEnv::new(&mut trees, &mut base, &mut contracts);
    let frame = EpochFrame {
        format_version: FORMAT_VERSION,
        constants: start.constants.clone(),
        hints: start.hints.clone(),
        previous_block: start.previous_block.clone(),
    };
    let mut epoch = Epoch::start(host.route(), &frame, &mut env).unwrap();
    let steps = block
        .txs
        .iter()
        .map(|tx| {
            let p = host.prepare(tx).unwrap();
            TxStep {
                kernel: R::kernel(&p).to_vec(),
                reduced: R::reduced(&p),
                class_log: None,
                simulation: None,
            }
        })
        .collect();
    let block_frame = aztec_epoch::input::BlockFrame {
        global_variables: block.header.global_variables.clone(),
        l1_to_l2_messages: block.l1_to_l2_messages.clone(),
        txs: block.txs.iter().map(|t| t.kind).collect(),
    };
    epoch.block(&block_frame, steps, &mut env, &InPlace)?;
    let header = epoch.transition().headers.last().unwrap().clone();
    let data = epoch.open_checkpoint_data().unwrap();
    let opening = aztec_kzg::open(&data.fields, &data).unwrap();
    let end = CheckpointEnd {
        blob_commitments: opening.commitments.iter().map(BlsPoint::from_g1).collect(),
        blob_proof: BlsPoint::from_g1(&opening.proof),
    };
    epoch.end_checkpoint(&end, &InPlace).unwrap();
    let checkpoint = CheckpointInput { header: epoch.checkpoint_headers().last().unwrap().clone() };
    Ok((header, checkpoint))
}

/// The four real client transactions in a synthetic epoch, through the builder, finished with the
/// real aggregate of their client proofs.
#[test]
fn real_v1a_clients_in_a_synthetic_epoch_through_the_builder() {
    let vars = ["AZTEC_LEANVM_REAL_DIR", "AZTEC_LEANVM_REAL_AGG", "AZTEC_LEANVM_REAL_KEY"];
    let Some([dir, agg, key]) = vars
        .iter()
        .map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect::<Option<Vec<_>>>()
        .map(|v| <[PathBuf; 3]>::try_from(v).unwrap())
    else {
        eprintln!("{vars:?} are not all set: skipped");
        return;
    };
    let txs = real_txs(&dir);
    let s0 = decode_v1a(&txs[0].statement).unwrap();
    let constants = Constants {
        chain_id: fr_le(&s0.chain_id),
        version: fr_le(&s0.version),
        vk_tree_root: fr_le(&s0.kernel_id),
        protocol_contracts_hash: fr_le(&s0.protocol_contracts_hash),
        prover_id: Fr::from_u64(0x9707),
    };
    let verifier = LeanVmAggVerifier::from_dir_any(&key).expect("the key v3 loads");
    let host = HostLeanVmAgg {
        route: LeanVmAggEpochV1a { verifier, vk_tree_root: constants.vk_tree_root },
    };
    let inputs: Vec<_> = txs.iter().map(V1aTx::tx_input).collect();

    // The start state: the anchors' header hashes in the archive at their block numbers, and each
    // fee payer funded.
    let mut trees = MemoryStart::new();
    let mut anchors = Vec::new();
    for (i, tx) in inputs.iter().enumerate() {
        let p = host.prepare(tx).expect("the route reduces the real statement");
        anchors.push((i as u32 + 1, *p.kernel.last().unwrap()));
        let s = decode_v1a(&txs[i].statement).unwrap();
        let payer = fr_le(&s.fee_payer);
        let slot = compute_leaf_slot(&FEE_JUICE_ADDRESS, &fee_juice_balance_slot(&payer));
        trees.write_public_data(slot, Fr::from_u64(1 << 60));
        eprintln!(
            "tx {i}: program {}, {} note hashes, {} nullifiers, {} logs, expiration {}, max fees {:?}",
            txs[i].program,
            s.note_hashes.len(),
            s.nullifiers.len(),
            s.logs.len(),
            s.expiration_timestamp,
            s.max_fees_per_gas
        );
    }
    let mut previous = BlockHeader::default();
    previous.global_variables.chain_id = constants.chain_id;
    previous.global_variables.version = constants.version;
    previous.global_variables.block_number = PREVIOUS;
    previous.global_variables.slot_number = Fr::from_u64(u64::from(PREVIOUS));
    let start = trees.epoch_start(constants.clone(), previous, &anchors).unwrap();
    let trees_at_start = trees;

    let mut header = BlockHeader::default();
    header.global_variables = start.previous_block.global_variables.clone();
    header.global_variables.block_number = PREVIOUS + 1;
    header.global_variables.slot_number = Fr::from_u64(u64::from(PREVIOUS) + 1);
    // The statements carry a real expiration (anchor timestamp + MAX_TX_LIFETIME); the block is an
    // hour after the anchors, which Turbo's tx base checks against it (only block 1 is exempt).
    header.global_variables.timestamp = block_timestamp(&txs);
    header.global_variables.gas_fees = GasFees { fee_per_da_gas: 0, fee_per_l2_gas: 0 };
    // gen.py's four transfers spend from the same synthetic state: b, c and d spend notes a, b and c
    // spend too, so they share nullifiers and no valid block holds two of them. The builder refuses
    // the four together, at the repeated nullifier, as the program would.
    let sources = |trees: &MemoryStart| Sources {
        start: Box::new(trees.clone()),
        base: Box::new(SeededContracts::new(&ContractSeed::default())),
    };
    let out_dir = scratch("real-v1a");
    let all =
        BlockInput { header: header.clone(), l1_to_l2_messages: Vec::new(), txs: inputs.clone() };
    let mut builder = EpochBuilder::start(
        &host,
        start.clone(),
        sources(&trees_at_start),
        Options::new(out_dir.join("all")),
    )
    .unwrap();
    builder.add_txs(&inputs).unwrap();
    let refused = builder.add_block(all).err().expect("a double spend is refused");
    eprintln!("the four real transactions in one block: {refused}");
    assert!(format!("{refused}").contains("nullifier exists"), "{refused}");
    // The aggregator's leaves are the route's (program, D), in order.
    let statements = host.statements(&inputs).unwrap();
    let expect: Vec<String> =
        fs::read_to_string(dir.join("txs.txt")).unwrap().lines().map(String::from).collect();
    for (i, (s, line)) in statements.iter().zip(&expect).enumerate() {
        assert_eq!(format!("{i} {} {}", s.kind, hex::encode(s.digest)), *line);
    }

    // Transaction a alone: one block, one checkpoint, finished with the real aggregate of its
    // client proof (`AZTEC_LEANVM_REAL_AGG1`: run_real.sh --n 1).
    let one = vec![inputs[0].clone()];
    let mut block = BlockInput { header, l1_to_l2_messages: Vec::new(), txs: one.clone() };
    let (node_header, checkpoint) = node_headers(&host, &start, &trees_at_start, &block);
    block.header = node_header;
    let mut options = Options::new(out_dir.join("frames"));
    options.preflight = true;
    let mut builder =
        EpochBuilder::start(&host, start.clone(), sources(&trees_at_start), options).unwrap();
    builder.add_txs(&one).unwrap();
    let report = builder.add_block(block.clone()).unwrap();
    assert_eq!((report.txs, report.reduced), (1, 0));
    builder.end_checkpoint(checkpoint.clone()).unwrap();
    let out = out_dir.join("input.bin");
    let aggregate = match std::env::var_os("AZTEC_LEANVM_REAL_AGG1") {
        Some(path) => fs::read(path).unwrap(),
        None => {
            eprintln!(
                "AZTEC_LEANVM_REAL_AGG1 not set: the 4-tx aggregate stands in, and is refused"
            );
            let r = builder.finish_with(&out, &fs::read(&agg).unwrap());
            assert!(matches!(r, Err(BuildError::Finish(_))), "{r:?}");
            fs::remove_dir_all(&out_dir).unwrap();
            return;
        }
    };
    let report = builder.finish_with(&out, &aggregate).expect("the real aggregate verifies");
    eprintln!(
        "synthetic epoch, real v1a client a, real aggregate ({} B): digest {} ({} B input, preflight ok)",
        aggregate.len(),
        hex::encode(report.digest),
        report.input_bytes
    );
    if let Some(record) = std::env::var_os("AZTEC_LEANVM_REAL_RECORD_DIR") {
        record_epoch(
            Path::new(&record),
            &host,
            &start,
            &trees_at_start,
            &block,
            &checkpoint,
            &report,
        );
    }
    if let Some(keep) = std::env::var_os("AZTEC_LEANVM_REAL_INPUT_OUT") {
        fs::copy(&out, &keep).unwrap();
        fs::write(Path::new(&keep).with_extension("out"), report.digest).unwrap();
    }
    for (name, t) in &report.timings {
        eprintln!("  {name}: {:.1} ms", t.as_secs_f64() * 1e3);
    }
    // The 4-tx epoch's aggregate is not this epoch's.
    let r = builder.finish_with(&out_dir.join("bad.bin"), &fs::read(&agg).unwrap());
    assert!(matches!(r, Err(BuildError::Finish(_))), "{r:?}");

    // Negatives at the finish: a flipped aggregate byte, an empty one.
    let mut bad = aggregate.clone();
    bad[aggregate.len() / 2] ^= 1;
    assert!(matches!(
        builder.finish_with(&out_dir.join("bad.bin"), &bad),
        Err(BuildError::Finish(_))
    ));
    assert!(matches!(
        builder.finish_with(&out_dir.join("bad.bin"), &[]),
        Err(BuildError::Finish(_))
    ));
    // A transaction whose anchor header no longer opens its statement is refused at add_tx.
    let mut tampered = txs[1].clone();
    tampered.anchor_header[4] += Fr::ONE;
    assert!(matches!(builder.add_tx(&tampered.tx_input()), Err(BuildError::Block { .. })));
    fs::remove_dir_all(&out_dir).unwrap();
}

/// A verifier with a key's seeds that accepts every aggregate: it lets the builder write an epoch
/// whose aggregate the real key refuses, for the guest's negatives.
struct AcceptAny<'a>(&'a LeanVmAggVerifier);

impl AggregateVerifier for AcceptAny<'_> {
    fn seeds(&self) -> &[[u8; 32]] {
        self.0.seeds()
    }

    fn verify(&self, _: &[u8; 32], _: &[u8]) -> Result<(), aztec_epoch::EpochError> {
        Ok(())
    }
}

/// The start state of a synthetic epoch around real v1a transactions: each anchor's header hash in
/// the archive at its block number (1, 2, ...) and each fee payer funded; and the first block's
/// header before the node's run (timestamp [`block_timestamp`], within every tx's expiration).
fn synthetic_start<V: AggregateVerifier + Sync>(
    host: &HostLeanVmAgg<LeanVmAggEpochV1a<V>>,
    txs: &[V1aTx],
    constants: &Constants,
) -> (EpochStart, MemoryStart, BlockHeader) {
    let mut trees = MemoryStart::new();
    let mut anchors = Vec::new();
    for (i, tx) in txs.iter().enumerate() {
        let p = host.prepare(&tx.tx_input()).expect("the route reduces the real statement");
        anchors.push((i as u32 + 1, *p.kernel.last().unwrap()));
        let s = decode_v1a(&tx.statement).unwrap();
        let payer = fr_le(&s.fee_payer);
        let slot = compute_leaf_slot(&FEE_JUICE_ADDRESS, &fee_juice_balance_slot(&payer));
        trees.write_public_data(slot, Fr::from_u64(1 << 60));
    }
    let mut previous = BlockHeader::default();
    previous.global_variables.chain_id = constants.chain_id;
    previous.global_variables.version = constants.version;
    previous.global_variables.block_number = PREVIOUS;
    previous.global_variables.slot_number = Fr::from_u64(u64::from(PREVIOUS));
    let start = trees.epoch_start(constants.clone(), previous, &anchors).unwrap();
    let mut header = BlockHeader {
        global_variables: start.previous_block.global_variables.clone(),
        ..Default::default()
    };
    header.global_variables.block_number = PREVIOUS + 1;
    header.global_variables.slot_number = Fr::from_u64(u64::from(PREVIOUS) + 1);
    header.global_variables.timestamp = block_timestamp(txs);
    header.global_variables.gas_fees = GasFees { fee_per_da_gas: 0, fee_per_l2_gas: 0 };
    (start, trees, header)
}

/// Builds one block of `txs` (in this order) and its checkpoint, and finishes with `aggregate`.
fn build_one_block<V: AggregateVerifier + Sync>(
    host: &HostLeanVmAgg<LeanVmAggEpochV1a<V>>,
    start: &EpochStart,
    trees: &MemoryStart,
    header: &BlockHeader,
    txs: &[V1aTx],
    aggregate: &[u8],
    out: &Path,
) -> Result<aztec_epoch_builder::builder::FinishReport, BuildError> {
    let inputs: Vec<_> = txs.iter().map(V1aTx::tx_input).collect();
    let mut block =
        BlockInput { header: header.clone(), l1_to_l2_messages: Vec::new(), txs: inputs.clone() };
    let (node_header, checkpoint) = node_headers(host, start, trees, &block);
    block.header = node_header;
    let mut options = Options::new(out.with_extension("frames"));
    options.preflight = true;
    let sources = Sources {
        start: Box::new(trees.clone()),
        base: Box::new(SeededContracts::new(&ContractSeed::default())),
    };
    let mut builder = EpochBuilder::start(host, start.clone(), sources, options).unwrap();
    builder.add_txs(&inputs)?;
    let report = builder.add_block(block)?;
    assert_eq!(report.txs, txs.len());
    builder.end_checkpoint(checkpoint)?;
    let r = builder.finish_with(out, aggregate);
    let _ = fs::remove_file(out.with_extension("frames"));
    r
}

/// Several REAL client transactions with distinct nullifiers (gen.py's configs under `GEN_SEED`:
/// the same programs, other witnesses) in one block of a synthetic epoch, finished with the real
/// aggregate of their plain library-form client proofs. Variables: `AZTEC_LEANVM_MULTI_{DIR,AGG,KEY}`
/// (gen_real_clients.py's output, the aggregate, the key v3), `AZTEC_LEANVM_MULTI_OUT` (a directory
/// for `input.bin` and `input.out`, and the guest's negatives: `flipped.bin`, the aggregate with a
/// byte flipped, and `swapped.bin`, the first two transactions swapped with the honest aggregate,
/// both written through a builder whose verifier accepts any aggregate).
#[test]
fn real_v1a_multi_tx_epoch_through_the_builder() {
    let vars = ["AZTEC_LEANVM_MULTI_DIR", "AZTEC_LEANVM_MULTI_AGG", "AZTEC_LEANVM_MULTI_KEY"];
    let Some([dir, agg, key]) = vars
        .iter()
        .map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect::<Option<Vec<_>>>()
        .map(|v| <[PathBuf; 3]>::try_from(v).unwrap())
    else {
        eprintln!("{vars:?} are not all set: skipped");
        return;
    };
    let txs = real_txs(&dir);
    assert!(txs.len() >= 2, "a multi-tx epoch");
    let s0 = decode_v1a(&txs[0].statement).unwrap();
    let constants = Constants {
        chain_id: fr_le(&s0.chain_id),
        version: fr_le(&s0.version),
        vk_tree_root: fr_le(&s0.kernel_id),
        protocol_contracts_hash: fr_le(&s0.protocol_contracts_hash),
        prover_id: Fr::from_u64(0x9707),
    };
    let verifier = LeanVmAggVerifier::from_dir_any(&key).expect("the key v3 loads");
    let host = HostLeanVmAgg {
        route: LeanVmAggEpochV1a { verifier, vk_tree_root: constants.vk_tree_root },
    };
    let mut nullifiers = std::collections::HashSet::new();
    for (i, tx) in txs.iter().enumerate() {
        let s = decode_v1a(&tx.statement).unwrap();
        eprintln!(
            "tx {i}: program {}, {} note hashes, {} nullifiers, {} logs, expiration {}",
            tx.program,
            s.note_hashes.len(),
            s.nullifiers.len(),
            s.logs.len(),
            s.expiration_timestamp
        );
        for n in &s.nullifiers {
            assert!(nullifiers.insert(*n), "tx {i} repeats a nullifier");
        }
    }
    let statements = host.statements(&txs.iter().map(V1aTx::tx_input).collect::<Vec<_>>()).unwrap();
    let expect: Vec<String> =
        fs::read_to_string(dir.join("txs.txt")).unwrap().lines().map(String::from).collect();
    for (i, (s, line)) in statements.iter().zip(&expect).enumerate() {
        assert_eq!(format!("{i} {} {}", s.kind, hex::encode(s.digest)), *line);
    }

    let (start, trees, header) = synthetic_start(&host, &txs, &constants);
    let aggregate = fs::read(&agg).unwrap();
    let out_dir = match std::env::var_os("AZTEC_LEANVM_MULTI_OUT") {
        Some(d) => PathBuf::from(d),
        None => scratch("real-v1a-multi"),
    };
    fs::create_dir_all(&out_dir).unwrap();
    let out = out_dir.join("input.bin");
    let report = build_one_block(&host, &start, &trees, &header, &txs, &aggregate, &out)
        .expect("the real aggregate verifies");
    fs::write(out_dir.join("input.out"), report.digest).unwrap();
    eprintln!(
        "synthetic epoch, {} real v1a txs in one block, real aggregate ({} B): digest {} ({} B \
         input, preflight ok)",
        txs.len(),
        aggregate.len(),
        hex::encode(report.digest),
        report.input_bytes
    );

    // Negatives: refused by the real key natively; written for the guest by an accepting builder.
    let mut flipped = aggregate.clone();
    flipped[aggregate.len() / 2] ^= 1;
    let bad = out_dir.join("bad.bin");
    let r = build_one_block(&host, &start, &trees, &header, &txs, &flipped, &bad);
    assert!(matches!(r, Err(BuildError::Finish(_))), "flipped: {r:?}");
    let mut swapped = txs.clone();
    swapped.swap(0, 1);
    let r = build_one_block(&host, &start, &trees, &header, &swapped, &aggregate, &bad);
    assert!(matches!(r, Err(BuildError::Finish(_))), "swapped: {r:?}");
    let _ = fs::remove_file(&bad);

    // Expiry: the block (timestamp an hour after the anchors) is within every tx's lifetime. At
    // the earliest expiration it is still valid; one second later Turbo's tx base refuses it, in
    // the stepper and in the builder. A tampered anchor timestamp no longer opens the statement.
    let inputs: Vec<_> = txs.iter().map(V1aTx::tx_input).collect();
    let min_exp =
        txs.iter().map(|t| decode_v1a(&t.statement).unwrap().expiration_timestamp).min().unwrap();
    eprintln!(
        "block timestamp {}, anchors {:?}, earliest expiration {min_exp}",
        header.global_variables.timestamp,
        txs.iter().map(|t| t.anchor_header[HEADER_TIMESTAMP].to_u64().unwrap()).collect::<Vec<_>>()
    );
    let at_ts = |ts: u64| {
        let mut h = header.clone();
        h.global_variables.timestamp = ts;
        BlockInput { header: h, l1_to_l2_messages: Vec::new(), txs: inputs.clone() }
    };
    node_headers_checked(&host, &start, &trees, &at_ts(min_exp)).expect("valid at the expiration");
    let e = node_headers_checked(&host, &start, &trees, &at_ts(min_exp + 1))
        .err()
        .expect("an expired transaction is refused");
    assert!(format!("{e:?}").contains("expired before its block"), "{e:?}");
    let mut b = EpochBuilder::start(
        &host,
        start.clone(),
        Sources {
            start: Box::new(trees.clone()),
            base: Box::new(SeededContracts::new(&ContractSeed::default())),
        },
        Options::new(out_dir.join("expired.frames")),
    )
    .unwrap();
    b.add_txs(&inputs).unwrap();
    let e = b.add_block(at_ts(min_exp + 1)).err().expect("the builder refuses the expired block");
    assert!(format!("{e}").contains("expired before its block"), "{e}");
    eprintln!("NEG expired (block ts {} > expiration {min_exp}): {e}", min_exp + 1);
    for d in [1u64, 3600] {
        let mut t = txs[0].clone();
        t.anchor_header[HEADER_TIMESTAMP] += Fr::from_u64(d);
        let e = host.prepare(&t.tx_input()).err().expect("a tampered anchor timestamp is refused");
        eprintln!("NEG anchor timestamp +{d}: {e:?}");
    }
    let _ = fs::remove_file(out_dir.join("expired.frames"));
    // The guest's expiry negatives, from the honest input (the builder refuses to write them):
    // `expired.bin`, the block frame's timestamp (its one u64 little-endian occurrence) set one
    // second past the earliest expiration; `at_expiration.bin`, set to it (valid); `anchor_ts.bin`,
    // tx 0's anchor header timestamp (its first 32-byte field occurrence) one second later.
    let honest = fs::read(&out).unwrap();
    let find = |pat: &[u8]| -> Vec<usize> {
        honest.windows(pat.len()).enumerate().filter(|(_, w)| *w == pat).map(|(i, _)| i).collect()
    };
    let ts_at = find(&header.global_variables.timestamp.to_le_bytes());
    assert_eq!(ts_at.len(), 1, "the block timestamp's occurrences: {ts_at:?}");
    for (name, ts) in [("expired.bin", min_exp + 1), ("at_expiration.bin", min_exp)] {
        let mut b = honest.clone();
        b[ts_at[0]..ts_at[0] + 8].copy_from_slice(&ts.to_le_bytes());
        fs::write(out_dir.join(name), b).unwrap();
    }
    let anchor_ts = txs[0].anchor_header[HEADER_TIMESTAMP];
    let anchor_at = find(&anchor_ts.to_be_bytes());
    assert!(!anchor_at.is_empty() && anchor_at.len() <= txs.len(), "{anchor_at:?}");
    let mut b = honest.clone();
    b[anchor_at[0]..anchor_at[0] + 32].copy_from_slice(&(anchor_ts + Fr::ONE).to_be_bytes());
    fs::write(out_dir.join("anchor_ts.bin"), b).unwrap();

    let accepting = HostLeanVmAgg {
        route: LeanVmAggEpochV1a {
            verifier: AcceptAny(&host.route.verifier),
            vk_tree_root: constants.vk_tree_root,
        },
    };
    let f = build_one_block(
        &accepting,
        &start,
        &trees,
        &header,
        &txs,
        &flipped,
        &out_dir.join("flipped.bin"),
    )
    .unwrap();
    let w = build_one_block(
        &accepting,
        &start,
        &trees,
        &header,
        &swapped,
        &aggregate,
        &out_dir.join("swapped.bin"),
    )
    .unwrap();
    eprintln!(
        "negatives written (accepting builder): flipped.bin digest {}, swapped.bin digest {}",
        hex::encode(f.digest),
        hex::encode(w.digest)
    );
}

/// A start state shared with the test, which records the answers it gives (the epoch's seed).
#[derive(Clone)]
struct SharedHinting(std::rc::Rc<std::cell::RefCell<Hinting<MemoryStart>>>);

impl WitnessSource for SharedHinting {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        self.0.borrow_mut().low_leaf_index(tree, key, loaded)
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        self.0.borrow_mut().leaf(tree, index)
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        self.0.borrow_mut().siblings(tree, index, out)
    }
}

impl StartState for SharedHinting {}

/// Writes the epoch as the service's tests replay it: `run.bin` (its requests), `seed.bin` (the
/// answers of its start state, recorded by a builder run), `input.out` (the digest).
fn record_epoch<R: HostRoute<FinishInput = [u8]>>(
    dir: &Path,
    host: &R,
    start: &EpochStart,
    trees: &MemoryStart,
    block: &BlockInput,
    checkpoint: &CheckpointInput,
    report: &aztec_epoch_builder::builder::FinishReport,
) {
    fs::create_dir_all(dir).unwrap();
    let shared =
        SharedHinting(std::rc::Rc::new(std::cell::RefCell::new(Hinting::new(trees.clone()))));
    let sources = Sources {
        start: Box::new(shared.clone()),
        base: Box::new(SeededContracts::new(&ContractSeed::default())),
    };
    let mut builder =
        EpochBuilder::start(host, start.clone(), sources, Options::new(dir.join("frames")))
            .unwrap();
    builder.add_block(block.clone()).unwrap();
    builder.end_checkpoint(checkpoint.clone()).unwrap();
    let seed = Seed { start: shared.0.borrow().seed(), contracts: ContractSeed::default() };
    seed.write(&dir.join("seed.bin")).unwrap();
    let records = [
        Record::Start(Box::new(start.clone())),
        Record::Block(Box::new(block.clone())),
        Record::EndCheckpoint(Box::new(checkpoint.clone())),
    ];
    write_records(&dir.join("run.bin"), &records).unwrap();
    fs::write(dir.join("input.out"), report.digest).unwrap();
    let _ = fs::remove_file(dir.join("frames"));
    eprintln!("recorded the epoch in {}", dir.display());
}
