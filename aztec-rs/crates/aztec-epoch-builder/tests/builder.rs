//! The epoch builder on the local chonk fixtures (`corpus/epoch-32-sha256`, and `epoch-72-sha256`
//! for the class deployment), converted to requests and a seed: the input it makes is the previous
//! loader's, the program accepts it, and what is wrong is reported where it is.

use std::fs;
use std::path::{Path, PathBuf};

use aztec_core::constants::CONTRACT_CLASS_LOG_SIZE_IN_FIELDS;
use aztec_core::trees::LeafPreimage;
use aztec_crypto::Fr;
use aztec_epoch::input::Frame;
use aztec_epoch_builder::builder::{BuildError, EpochBuilder, Options, Sources, frame_bytes};
use aztec_epoch_builder::convert::convert;
use aztec_epoch_builder::file::FileFrames;
use aztec_epoch_builder::inputs::{Record, TxInput};
use aztec_epoch_builder::seed::Seed;
use aztec_epoch_chonk::host::HostChonkEpoch;

/// The digest of epoch-32-sha256's output, which the previous loader's input gives.
const EPOCH_32_DIGEST: &str = "242d29d994c4e66f42ddb3fb57d95dba0fe8324c9fed6f18c861d8c56aeb8dcf";
/// The digest of epoch-72-sha256's output.
const EPOCH_72_DIGEST: &str = "d21521d320baa064b1ef55a060a5977f4c9b1f2634e18dab90c445348aa0fa47";

fn fixture(name: &str) -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus").join(name);
    if dir.join("fixture.json").exists() {
        return Some(dir);
    }
    eprintln!("{} is not there: skipping (see scripts/gen_epoch_fixture.sh)", dir.display());
    None
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aztec-epoch-builder-test-{name}"));
    fs::create_dir_all(&dir).expect("creates a scratch directory");
    dir
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sources(seed: &Seed) -> Sources {
    let (start, base) = seed.sources();
    Sources { start: Box::new(start), base: Box::new(base) }
}

/// A builder that has taken `records` (the first being the start).
fn drive<'r>(
    route: &'r HostChonkEpoch,
    records: &[Record],
    seed: &Seed,
    options: Options,
) -> Result<EpochBuilder<'r>, BuildError> {
    let mut records = records.iter().cloned();
    let Some(Record::Start(start)) = records.next() else { panic!("no start") };
    let mut builder = EpochBuilder::start(route, *start, sources(seed), options)?;
    for record in records {
        builder.apply(record)?;
    }
    Ok(builder)
}

/// The records up to and including the first checkpoint's end.
fn first_checkpoint(records: &[Record]) -> Vec<Record> {
    let end =
        records.iter().position(|r| matches!(r, Record::EndCheckpoint(_))).expect("a checkpoint");
    records[..=end].to_vec()
}

fn previous_input(dir: &Path) -> Vec<u8> {
    let frames: Vec<Frame> = aztec_epoch_chonk::fixture::load(dir).expect("the previous loader");
    frames.iter().flat_map(frame_bytes).collect()
}

fn same_input_as_the_previous_loader(name: &str, digest: &str) {
    let Some(dir) = fixture(name) else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch(name);
    let mut options = Options::new(scratch.join("frames"));
    options.preflight = true;
    let builder = drive(&route, &converted.records, &converted.seed, options).expect("builds");
    let out = scratch.join("input.bin");
    let report = builder.finish(&out).expect("finishes, and the program accepts the input");
    assert_eq!(hex(&report.digest), digest);
    let built = fs::read(&out).expect("reads");
    assert_eq!(built, previous_input(&dir), "the input differs from the previous loader's");
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn epoch_32_is_the_previous_loaders_input() {
    same_input_as_the_previous_loader("epoch-32-sha256", EPOCH_32_DIGEST);
}

#[test]
fn epoch_72_is_the_previous_loaders_input() {
    same_input_as_the_previous_loader("epoch-72-sha256", EPOCH_72_DIGEST);
}

#[test]
fn finishing_does_not_consume_the_builder_and_proofs_ahead_of_a_block_are_kept() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("prefix");
    let mut options = Options::new(scratch.join("frames"));
    options.preflight = true;
    let mut records = converted.records.iter().cloned();
    let Some(Record::Start(start)) = records.next() else { panic!("no start") };
    let mut builder =
        EpochBuilder::start(&route, *start, sources(&converted.seed), options).expect("starts");
    let rest: Vec<Record> = records.collect();
    let first =
        rest.iter().position(|r| matches!(r, Record::EndCheckpoint(_))).expect("a checkpoint");

    let mut frames_len = fs::metadata(scratch.join("frames")).expect("the frame file").len();
    for (i, record) in rest[..=first].iter().cloned().enumerate() {
        if let Record::Block(block) = &record {
            for tx in &block.txs {
                builder.add_tx(tx).expect("reduces ahead");
            }
        }
        let applied = builder.apply(record).expect("applies");
        if let aztec_epoch_builder::builder::Applied::Block(report) = applied {
            assert_eq!(report.reduced, 0, "the proofs were reduced ahead of the block");
        }
        let len = fs::metadata(scratch.join("frames")).expect("the frame file").len();
        assert!(len > frames_len, "request {i} appended no frames");
        frames_len = len;
    }

    let prefix = scratch.join("prefix.bin");
    let at_prefix = builder.finish(&prefix).expect("finishes the first checkpoint");
    let again = scratch.join("again.bin");
    let twice = builder.finish(&again).expect("finishes again");
    assert_eq!(at_prefix.digest, twice.digest);
    assert_eq!(fs::read(&prefix).expect("reads"), fs::read(&again).expect("reads"));

    for record in rest[first + 1..].iter().cloned() {
        builder.apply(record).expect("goes on after a finish");
    }
    let full = scratch.join("full.bin");
    let report = builder.finish(&full).expect("finishes");
    assert_eq!(hex(&report.digest), EPOCH_32_DIGEST);
    assert_ne!(at_prefix.digest, report.digest);
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn a_changed_seed_answer_is_rejected_as_the_program_rejects_it() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("seed");
    let records = first_checkpoint(&converted.records);
    let run = |seed: &Seed| {
        drive(&route, &records, seed, Options::new(scratch.join("frames"))).map(|_| ())
    };
    run(&converted.seed).expect("the seed's own answers are accepted");

    let mut sibling = converted.seed.clone();
    sibling.start.paths[0].2[0] += Fr::ONE;
    let mut index = converted.seed.clone();
    index.start.low_leaves[0].2 += 1;
    let mut leaf = converted.seed.clone();
    match &mut leaf.start.leaves[0].2 {
        LeafPreimage::Nullifier(l) => l.leaf.nullifier += Fr::ONE,
        LeafPreimage::PublicData(l) => l.leaf.value += Fr::ONE,
        LeafPreimage::Value(v) => *v += Fr::ONE,
    }
    for (name, seed) in [("a sibling", sibling), ("a low leaf index", index), ("a leaf", leaf)] {
        let error = run(&seed).err().unwrap_or_else(|| panic!("{name} is accepted"));
        eprintln!("{name}: {error}");
        assert!(
            matches!(error, BuildError::Start(_) | BuildError::Block { .. }),
            "{name}: {error}"
        );
    }
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn a_changed_witness_in_the_input_is_rejected_by_the_program() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("witness");
    let builder = drive(
        &route,
        &first_checkpoint(&converted.records),
        &converted.seed,
        Options::new(scratch.join("frames")),
    )
    .expect("builds");
    let out = scratch.join("input.bin");
    builder.finish(&out).expect("finishes");

    let pre = HostChonkEpoch::compiled_in().expect("route").route;
    let run = |frames: &FileFrames| {
        aztec_epoch::run_frames(
            &mut frames.reader(),
            &pre,
            &aztec_chonk::host::ArkworksPairing::new(),
            &aztec_crypto::advice::InPlace,
        )
    };
    let mut frames = FileFrames::read(&out).expect("reads");
    run(&frames).expect("the input is accepted");
    // Frame 1 is the start's witness.
    assert!(frames.set_word(1, 0, 1));
    assert!(run(&frames).is_err(), "a changed word of the start witness is accepted");
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn a_wrong_blob_proof_fails_the_kzg_check_in_finish() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("kzg");
    let mut options = Options::new(scratch.join("frames"));
    options.blob_opener = Some(Box::new(|data| {
        let mut opening = aztec_kzg::open(&data.fields, data).map_err(|e| e.0)?;
        opening.proof = opening.commitments[0];
        Ok(opening)
    }));
    let builder = drive(&route, &first_checkpoint(&converted.records), &converted.seed, options)
        .expect("the checkpoint ends: the proof is only checked at the finish");
    let error = builder.finish(&scratch.join("input.bin")).expect_err("a wrong Q");
    eprintln!("{error}");
    assert!(matches!(&error, BuildError::Finish(m) if m.contains("KZG")), "{error}");
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn a_block_header_that_differs_is_reported_at_its_block() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("block-header");
    let mut records = converted.records.clone();
    let blocks: Vec<usize> = records
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r, Record::Block(_)))
        .map(|(i, _)| i)
        .collect();
    let second = blocks[1];
    let Record::Block(block) = &mut records[second] else { unreachable!() };
    let number = block.header.global_variables.block_number;
    block.header.total_fees += Fr::ONE;
    let upto = records[..=second].to_vec();
    let error = drive(&route, &upto, &converted.seed, Options::new(scratch.join("frames")))
        .err()
        .expect("the header is not the node's");
    match &error {
        BuildError::BlockHeader { number: at, differences } => {
            assert_eq!(*at, number);
            assert!(differences.contains("total fees"), "{differences}");
        }
        other => panic!("{other}"),
    }
    assert!(error.to_string().contains(&format!("block {number}")));
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn a_checkpoint_header_that_differs_is_reported_at_its_checkpoint() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("checkpoint-header");
    let ends: Vec<usize> = converted
        .records
        .iter()
        .enumerate()
        .filter(|(_, r)| matches!(r, Record::EndCheckpoint(_)))
        .map(|(i, _)| i)
        .collect();
    let run = |change: &dyn Fn(&mut aztec_epoch::checkpoint::CheckpointHeader)| {
        let mut records = converted.records.clone();
        let Record::EndCheckpoint(end) = &mut records[ends[1]] else { unreachable!() };
        change(&mut end.header);
        let upto = records[..=ends[1]].to_vec();
        drive(&route, &upto, &converted.seed, Options::new(scratch.join("frames")))
            .err()
            .expect("the header is not the node's")
    };

    let error = run(&|header| header.coinbase += Fr::ONE);
    match &error {
        BuildError::CheckpointHeader { index, differences } => {
            assert_eq!(*index, 1);
            assert!(differences.contains("coinbase"), "{differences}");
        }
        other => panic!("{other}"),
    }

    let error = run(&|header| header.blobs_hash += Fr::ONE);
    match &error {
        BuildError::CheckpointHeader { index, differences } => {
            assert_eq!(*index, 1);
            assert!(differences.contains("commitments hash"), "{differences}");
        }
        other => panic!("{other}"),
    }
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn a_failed_request_poisons_the_builder() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("poison");
    let mut records = converted.records.iter().cloned();
    let Some(Record::Start(start)) = records.next() else { panic!("no start") };
    let mut builder = EpochBuilder::start(
        &route,
        *start,
        sources(&converted.seed),
        Options::new(scratch.join("frames")),
    )
    .expect("starts");
    let Some(Record::Block(block)) = records.next() else { panic!("no block") };
    let mut bad: aztec_epoch_builder::inputs::BlockInput = *block.clone();
    let TxInput { proof, .. } = &mut bad.txs[0];
    proof[40] ^= 1;
    assert!(builder.add_block(bad).is_err());
    let error = builder.add_block(*block).expect_err("refused");
    assert!(matches!(error, BuildError::Failed(_)), "{error}");
    fs::remove_dir_all(&scratch).expect("removes");
}

/// The start and the records of each checkpoint (its blocks, then its end).
fn by_checkpoint(records: &[Record]) -> (Record, Vec<Vec<Record>>) {
    let mut checkpoints = vec![Vec::new()];
    for record in &records[1..] {
        checkpoints.last_mut().expect("a checkpoint").push(record.clone());
        if matches!(record, Record::EndCheckpoint(_)) {
            checkpoints.push(Vec::new());
        }
    }
    assert!(checkpoints.pop().is_some_and(|open| open.is_empty()), "an open checkpoint");
    (records[0].clone(), checkpoints)
}

fn last_block_number(checkpoint: &[Record]) -> u32 {
    checkpoint
        .iter()
        .rev()
        .find_map(|r| match r {
            Record::Block(b) => Some(b.header.global_variables.block_number),
            _ => None,
        })
        .expect("a block")
}

fn builder_at<'r>(
    route: &'r HostChonkEpoch,
    start: &Record,
    seed: &Seed,
    options: Options,
) -> EpochBuilder<'r> {
    let Record::Start(start) = start else { panic!("no start") };
    EpochBuilder::start(route, (**start).clone(), sources(seed), options).expect("starts")
}

fn feed(builder: &mut EpochBuilder, checkpoints: &[Vec<Record>]) {
    for record in checkpoints.iter().flatten() {
        builder.apply(record.clone()).expect("applies");
    }
}

fn input_of(builder: &EpochBuilder, out: &Path) -> Vec<u8> {
    builder.finish(out).expect("finishes");
    fs::read(out).expect("reads")
}

#[test]
fn a_prefix_finish_equals_the_input_of_a_builder_fed_only_those_checkpoints() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("prefixes");
    let (start, checkpoints) = by_checkpoint(&converted.records);
    assert_eq!(checkpoints.len(), 4);

    let mut continuous =
        builder_at(&route, &start, &converted.seed, Options::new(scratch.join("continuous")));
    for k in 1..=3 {
        feed(&mut continuous, &checkpoints[k - 1..k]);
        let prefix = input_of(&continuous, &scratch.join(format!("prefix-{k}.bin")));

        let mut fresh = builder_at(
            &route,
            &start,
            &converted.seed,
            Options::new(scratch.join(format!("fresh-{k}"))),
        );
        feed(&mut fresh, &checkpoints[..k]);
        let alone = input_of(&fresh, &scratch.join(format!("alone-{k}.bin")));
        assert_eq!(prefix, alone, "the prefix of {k} checkpoints differs");
    }
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn rolling_back_and_feeding_again_gives_the_input_of_a_builder_fed_only_what_is_kept() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("rollback");
    let (start, checkpoints) = by_checkpoint(&converted.records);
    let mut options = Options::new(scratch.join("rolled"));
    options.snapshots = 2;
    let mut rolled = builder_at(&route, &start, &converted.seed, options);
    feed(&mut rolled, &checkpoints);
    assert_eq!(rolled.snapshot_blocks(), vec![3, 4]);
    let whole = input_of(&rolled, &scratch.join("whole.bin"));

    let mut straight =
        builder_at(&route, &start, &converted.seed, Options::new(scratch.join("straight")));
    let mut straight_inputs = Vec::new();
    for (k, checkpoint) in checkpoints.iter().enumerate() {
        feed(&mut straight, std::slice::from_ref(checkpoint));
        straight_inputs.push(input_of(&straight, &scratch.join(format!("straight-{k}.bin"))));
    }
    assert_eq!(whole, straight_inputs[3], "the builder with snapshots differs from a straight one");
    assert_eq!(whole, previous_input(&dir));

    // Two checkpoints back is older than the retained snapshots: the epoch's start is restored.
    let to = last_block_number(&checkpoints[1]);
    let report = rolled.rollback(to).expect("rolls back");
    assert!(report.from_start);
    assert_eq!(
        (report.kept_blocks, report.replayed_blocks, report.replayed_checkpoints),
        (2, 2, 2)
    );
    assert_eq!(rolled.checkpoint_headers().len(), 2);
    assert_eq!(rolled.snapshot_blocks(), vec![1, 2]);
    assert_eq!(input_of(&rolled, &scratch.join("rolled-1.bin")), straight_inputs[1]);

    feed(&mut rolled, &checkpoints[2..]);
    assert_eq!(input_of(&rolled, &scratch.join("rolled-3.bin")), whole);

    // The last two checkpoints' snapshots were made again by feeding: no replay.
    let to = last_block_number(&checkpoints[2]);
    let report = rolled.rollback(to).expect("rolls back");
    assert!(!report.from_start);
    assert_eq!(
        (report.restored_blocks, report.replayed_blocks, report.replayed_checkpoints),
        (3, 0, 0)
    );
    assert_eq!(input_of(&rolled, &scratch.join("rolled-2.bin")), straight_inputs[2]);
    feed(&mut rolled, &checkpoints[3..]);
    assert_eq!(input_of(&rolled, &scratch.join("rolled-3b.bin")), whole);

    // A rollback to the last block is a no-op, to a block it does not hold or before the epoch is an error.
    let to = last_block_number(&checkpoints[3]);
    assert_eq!(rolled.rollback(to).expect("no-op").replayed_blocks, 0);
    assert!(matches!(rolled.rollback(to + 1), Err(BuildError::Rollback(_))));
    let Record::Start(start_input) = &start else { panic!("no start") };
    let before = start_input.first_block() - 1;
    assert!(matches!(rolled.rollback(before), Err(BuildError::MustRestart(_))));
    assert_eq!(input_of(&rolled, &scratch.join("rolled-4.bin")), whole);

    // The first block's checkpoint is the oldest the epoch can roll back to.
    let to = last_block_number(&checkpoints[0]);
    let report = rolled.rollback(to).expect("rolls back");
    assert!(report.from_start);
    assert_eq!(input_of(&rolled, &scratch.join("rolled-0.bin")), straight_inputs[0]);
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn a_rollback_clears_a_failure_and_replays_the_open_checkpoint() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("rollback-failure");
    let (start, checkpoints) = by_checkpoint(&converted.records);
    let mut builder =
        builder_at(&route, &start, &converted.seed, Options::new(scratch.join("frames")));
    feed(&mut builder, &checkpoints[..3]);

    let last = &checkpoints[3];
    let (Some(Record::Block(block)), Some(Record::EndCheckpoint(end))) =
        (last.first(), last.last())
    else {
        panic!("a block and an end")
    };
    builder.add_block((**block).clone()).expect("the block");
    let mut wrong = (**end).clone();
    wrong.header.coinbase += Fr::ONE;
    assert!(matches!(
        builder.end_checkpoint(wrong),
        Err(BuildError::CheckpointHeader { index: 3, .. })
    ));
    assert!(matches!(builder.add_tx(&block_tx(block)), Err(BuildError::Failed(_))));
    assert!(matches!(builder.finish(&scratch.join("never.bin")), Err(BuildError::Failed(_))));

    let report = builder.rollback(block.header.global_variables.block_number).expect("rolls back");
    assert_eq!(
        (report.restored_blocks, report.replayed_blocks, report.replayed_checkpoints),
        (3, 1, 0)
    );
    builder.end_checkpoint((**end).clone()).expect("the right end");
    let out = scratch.join("input.bin");
    assert_eq!(input_of(&builder, &out), previous_input(&dir));
    fs::remove_dir_all(&scratch).expect("removes");
}

fn block_tx(block: &aztec_epoch_builder::inputs::BlockInput) -> TxInput {
    block.txs.first().expect("a transaction").clone()
}

#[test]
fn a_rollback_across_a_class_deployment_restores_the_contract_overlay() {
    let Some(dir) = fixture("epoch-72-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("deployment");
    let (start, checkpoints) = by_checkpoint(&converted.records);
    let deployed = checkpoints
        .iter()
        .position(|c| {
            c.iter().any(|r| match r {
                Record::Block(b) => b
                    .txs
                    .iter()
                    .any(|tx| tx.contract_class_log.as_ref().is_some_and(|l| !l.is_empty())),
                _ => false,
            })
        })
        .expect("a class deployment");
    let target = (deployed + 2).max(20).min(checkpoints.len() - 3);
    assert!(target > deployed);

    let mut builder =
        builder_at(&route, &start, &converted.seed, Options::new(scratch.join("frames")));
    feed(&mut builder, &checkpoints);
    let whole = input_of(&builder, &scratch.join("whole.bin"));
    assert_eq!(whole, previous_input(&dir));

    let report = builder.rollback(last_block_number(&checkpoints[target])).expect("rolls back");
    assert!(report.from_start, "the newest snapshots are not that old");
    assert_eq!(report.replayed_checkpoints, target + 1);
    let replayed = input_of(&builder, &scratch.join("replayed.bin"));
    let mut prefix =
        builder_at(&route, &start, &converted.seed, Options::new(scratch.join("prefix-frames")));
    feed(&mut prefix, &checkpoints[..=target]);
    assert_eq!(replayed, input_of(&prefix, &scratch.join("prefix.bin")));

    let report =
        builder.rollback(last_block_number(&checkpoints[target - 2])).expect("rolls back again");
    assert!(!report.from_start);
    assert_eq!(report.replayed_blocks, 0);
    feed(&mut builder, &checkpoints[target - 1..]);
    assert_eq!(input_of(&builder, &scratch.join("restored.bin")), whole);
    fs::remove_dir_all(&scratch).expect("removes");
}

#[test]
fn a_class_log_carried_in_full_gives_the_input_of_the_log_cut_at_its_emitted_length() {
    let Some(dir) = fixture("epoch-32-sha256") else { return };
    let converted = convert(&dir).expect("converts");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("padded-class-log");
    let build = |records: &[Record], name: &str| {
        let builder = drive(
            &route,
            records,
            &converted.seed,
            Options::new(scratch.join(format!("{name}-frames"))),
        )
        .expect("builds");
        input_of(&builder, &scratch.join(format!("{name}.bin")))
    };
    let mut padded = converted.records.clone();
    let mut logs = 0;
    for record in &mut padded {
        let Record::Block(block) = record else { continue };
        for tx in &mut block.txs {
            if let Some(log) = tx.contract_class_log.as_mut().filter(|l| !l.is_empty()) {
                log.resize(CONTRACT_CLASS_LOG_SIZE_IN_FIELDS, Fr::from_u64(0));
                logs += 1;
            }
        }
    }
    assert!(logs > 0, "the fixture has a class log");
    assert_eq!(build(&padded, "padded"), build(&converted.records, "cut"));
    fs::remove_dir_all(&scratch).expect("removes");
}
