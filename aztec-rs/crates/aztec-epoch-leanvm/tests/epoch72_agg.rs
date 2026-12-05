//! The recorded epoch `testdata/epoch-72` (79 transactions) through the aggregate route
//! ([`LeanVmAggEpoch`]): its chonk-epoch input (`AZTEC_EPOCH72_INPUT`) with each transaction's
//! Chonk proof and advice replaced by its kernel public inputs, and the tail by the epoch's
//! aggregate of leanVM client proofs (`AZTEC_LEANVM_AGG`: leanvm-bake's `agg_n79.proof` and
//! `agg_n32.proof`, `agg_n79.statement.txt`), checked with the key `AZTEC_LEANVM_AGG_KEY`
//! (leanvm-bench `turbo-agg-key`). The digest must be `input.out`'s, the chonk-epoch program's.
//! Without the three variables the tests say so and pass.

use std::path::{Path, PathBuf};
use std::time::Instant;

use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use aztec_epoch::input::{Frame, FrameReader, Input};
use aztec_epoch::kernel::TxKind;
use aztec_epoch::{EpochError, Outcome, Route};
use aztec_epoch_chonk::ChonkEpoch;
use aztec_epoch_leanvm::agg::{
    AGGREGATE_DOES_NOT_DECODE, AGGREGATE_REJECTED, BAD_AGG_KEY, LeanVmAggEpoch, LeanVmAggVerifier,
    MockAggregateVerifier, TxStatement, tx_statement,
};
use leanvm_epoch_input_builder::{KernelTx, agg_transcode, kernel_public_inputs, read_frames};

fn expected_digest() -> [u8; 32] {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/epoch-72/input.out");
    std::fs::read(path).unwrap().try_into().unwrap()
}

struct Setup {
    input: Input,
    kernels: Vec<KernelTx>,
    agg_dir: PathBuf,
    key_dir: PathBuf,
}

fn setup() -> Option<Setup> {
    let vars = ["AZTEC_EPOCH72_INPUT", "AZTEC_LEANVM_AGG", "AZTEC_LEANVM_AGG_KEY"];
    let Some([path, agg_dir, key_dir]) = vars
        .iter()
        .map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect::<Option<Vec<_>>>()
        .map(|v| <[PathBuf; 3]>::try_from(v).unwrap())
    else {
        eprintln!("{vars:?} are not all set: skipped");
        return None;
    };
    let input = Input::from_frames(&read_frames(&path).unwrap(), ChonkEpoch::TX_FRAMES).unwrap();
    let kernels = kernel_public_inputs(&input).unwrap();
    Some(Setup { input, kernels, agg_dir, key_dir })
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

/// Where the aggregate itself starts: past a key v2 aggregate's bytecode opening (`BCOPEN01`).
fn plain_start(aggregate: &[u8]) -> usize {
    if aggregate.starts_with(b"BCOPEN01") {
        16 + u64::from_le_bytes(aggregate[8..16].try_into().unwrap()) as usize
    } else {
        0
    }
}

/// The key's program words: v2 (`turbo-agg-key v2`) the merge header alone, v1 the four programs.
fn key_programs(key_dir: &Path, text: &str) -> Vec<&'static [u64]> {
    let names: &[&str] = if text.starts_with("turbo-agg-key v2") { &["merge.hdr"] } else { &["leaf.prep", "merge.prep", "lib0.prep", "lib1.prep"] };
    names.iter().map(|n| turbo_agg_verifier::leak_words(&std::fs::read(key_dir.join(n)).unwrap())).collect()
}

fn unhex(s: &str) -> [u8; 32] {
    std::array::from_fn(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
}

/// The aggregator's `(kind, D)` per transaction (its statement file).
fn aggregator_statements(path: &Path) -> Vec<TxStatement> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.first() == Some(&"tx"))
                .then(|| TxStatement { kind: f[2].parse().unwrap(), digest: unhex(f[3]) })
        })
        .collect()
}

/// The aggregate route with mock aggregates gives the Chonk route's digest.
#[test]
fn the_aggregate_route_gives_the_chonk_routes_digest_mock_aggregate() {
    let Some(s) = setup() else { return };
    let statements: Vec<TxStatement> =
        s.kernels.iter().map(|k| tx_statement(k.kind, &k.public_inputs)).collect();
    let input =
        agg_transcode(&s.input, &s.kernels, MockAggregateVerifier::prove(&statements)).unwrap();
    let outcome = run(&input, &LeanVmAggEpoch { verifier: MockAggregateVerifier }).unwrap();
    assert_eq!(outcome.digest, expected_digest());
}

/// THE test: epoch-72 through the aggregate route with the real aggregate of its 79 client
/// proofs, and the negatives, each refused at the check meant for it.
#[test]
fn the_aggregate_route_gives_the_chonk_routes_digest_real_aggregate() {
    let Some(s) = setup() else { return };
    let started = Instant::now();
    let verifier = LeanVmAggVerifier::from_dir(&s.key_dir).unwrap();
    eprintln!("key loaded in {:.1} ms", started.elapsed().as_secs_f64() * 1e3);
    let route = LeanVmAggEpoch { verifier };
    let aggregate = std::fs::read(s.agg_dir.join("agg_n79.proof")).unwrap();

    // The route's (kind, D) are the aggregator's, in order.
    let statements: Vec<TxStatement> =
        s.kernels.iter().map(|k| tx_statement(k.kind, &k.public_inputs)).collect();
    assert_eq!(statements, aggregator_statements(&s.agg_dir.join("agg_n79.statement.txt")));

    let input = agg_transcode(&s.input, &s.kernels, aggregate.clone()).unwrap();
    let started = Instant::now();
    let outcome = run(&input, &route).unwrap();
    eprintln!(
        "aggregate route (real aggregate, {} B): {} in {:.2} s, {} private, {} public",
        aggregate.len(),
        hex::encode(outcome.digest),
        started.elapsed().as_secs_f64(),
        outcome.private_txs,
        outcome.public_txs
    );
    assert_eq!(outcome.digest, expected_digest());
    assert_eq!((outcome.private_txs, outcome.public_txs), (40, 39));

    // The epoch statement's check alone (finish), against permuted, shortened, lengthened and
    // re-kinded transaction lists: each is another statement, which the aggregate does not prove.
    let finish = |reduced: Vec<TxStatement>, tail: &[u8]| {
        route.finish(reduced, &tail, &ArkworksPairing::new(), &InPlace)
    };
    assert_eq!(finish(statements.clone(), &aggregate), Ok(()));
    let mut swapped = statements.clone();
    swapped.swap(10, 11);
    assert_eq!(finish(swapped, &aggregate), Err(AGGREGATE_REJECTED), "two txs swapped");
    assert_eq!(finish(statements[..78].to_vec(), &aggregate), Err(AGGREGATE_REJECTED), "dropped");
    let mut added = statements.clone();
    added.push(statements[5]);
    assert_eq!(finish(added, &aggregate), Err(AGGREGATE_REJECTED), "added (a duplicate D)");
    let mut dup = statements.clone();
    dup.insert(31, statements[30]);
    assert_eq!(finish(dup, &aggregate), Err(AGGREGATE_REJECTED), "a duplicate D in place");
    let mut dup = statements.clone();
    dup[31] = statements[30];
    assert_eq!(finish(dup, &aggregate), Err(AGGREGATE_REJECTED), "a tx replaced by a duplicate");
    let mut extra = statements.clone();
    extra.insert(0, TxStatement { kind: 0, digest: [9; 32] });
    assert_eq!(finish(extra, &aggregate), Err(AGGREGATE_REJECTED), "an extra tx first");
    let mut kind = statements.clone();
    kind[7].kind ^= 1;
    assert_eq!(finish(kind, &aggregate), Err(AGGREGATE_REJECTED), "the other kind's seed");
    let mut flipped = s.kernels.clone();
    flipped[20].public_inputs[100] += aztec_crypto::Fr::ONE;
    let flipped_statements: Vec<TxStatement> =
        flipped.iter().map(|k| tx_statement(k.kind, &k.public_inputs)).collect();
    assert_eq!(finish(flipped_statements, &aggregate), Err(AGGREGATE_REJECTED), "a PI changed");

    // The whole epoch with a kernel public input flipped: refused (by whichever check sees it
    // first; the aggregate's when nothing else does).
    let mut changed = input.clone();
    let Frame::Words(words) = &mut changed.checkpoints[3].blocks[0].txs[0].route[0] else {
        panic!()
    };
    words[4 * 40 + 3] ^= 1 << 56;
    let r = run(&changed, &route);
    eprintln!("kernel public input flipped, whole epoch: {r:?}");
    assert!(r.is_err());

    // Two transactions' kernels swapped in the input (same kind).
    let same: Vec<usize> =
        (0..s.kernels.len()).filter(|&i| s.kernels[i].kind == TxKind::Private).take(2).collect();
    let mut swapped_kernels = s.kernels.clone();
    swapped_kernels.swap(same[0], same[1]);
    let r = run(&agg_transcode(&s.input, &swapped_kernels, aggregate.clone()).unwrap(), &route);
    eprintln!("two kernels swapped, whole epoch: {r:?}");
    assert!(r.is_err());

    // The aggregate: a byte flipped, truncated, another epoch's (the first 32 txs), none.
    let tail = |bytes: Vec<u8>| run(&agg_transcode(&s.input, &s.kernels, bytes).unwrap(), &route);
    let mut bad = aggregate.clone();
    bad[aggregate.len() / 2] ^= 1;
    assert_eq!(tail(bad).err(), Some(AGGREGATE_REJECTED), "a byte of the VM proof flipped");
    let p0 = plain_start(&aggregate);
    let mut bad = aggregate.clone();
    bad[p0 + 1250] ^= 0x10;
    assert_eq!(tail(bad).err(), Some(AGGREGATE_REJECTED), "a deferred point coordinate flipped");
    if p0 > 0 {
        // Key v2: the opening's values and its WHIR proof flipped, the opening stripped.
        for at in [24 + 5, 24 + 16 * 2 + 3, p0 / 2, p0 - 1] {
            let mut bad = aggregate.clone();
            bad[at] ^= 1;
            let r = tail(bad).err();
            assert!(r.is_some(), "opening byte {at} flipped is refused");
            eprintln!("opening byte {at} flipped: {r:?}");
        }
        assert_eq!(
            tail(aggregate[p0..].to_vec()).err(),
            Some(AGGREGATE_DOES_NOT_DECODE),
            "a key v2 refuses an aggregate without its opening"
        );
    }
    assert_eq!(
        tail(aggregate[..aggregate.len() - 1].to_vec()).err(),
        Some(AGGREGATE_DOES_NOT_DECODE)
    );
    assert_eq!(tail(Vec::new()).err(), Some(AGGREGATE_DOES_NOT_DECODE));
    let other = std::fs::read(s.agg_dir.join("agg_n32.proof")).unwrap();
    assert_eq!(tail(other).err(), Some(AGGREGATE_REJECTED), "another epoch's aggregate");
    if let Some(standin) = std::env::var_os("AZTEC_LEANVM_AGG_OTHER_LIBRARY") {
        // (A plain one: a key v2 refuses it before, for its missing opening.)
        let r = tail(std::fs::read(standin).unwrap());
        let want = if p0 > 0 { AGGREGATE_DOES_NOT_DECODE } else { AGGREGATE_REJECTED };
        assert_eq!(r.err(), Some(want), "another library's aggregate");
    }
}

/// A key whose client seeds are swapped verifies nothing of this epoch; a key made under other
/// switches does not load.
#[test]
fn a_wrong_key_is_refused() {
    let Some(s) = setup() else { return };
    let text = std::fs::read_to_string(s.key_dir.join("key.txt")).unwrap();
    let programs = key_programs(&s.key_dir, &text);
    let seeds: Vec<&str> = text.lines().filter(|l| l.starts_with("seed ")).collect();
    let swapped = text
        .replace(seeds[0], "SEED0")
        .replace(seeds[1], &seeds[0].replacen("seed 0", "seed 1", 1))
        .replace("SEED0", &seeds[1].replacen("seed 1", "seed 0", 1));
    let route =
        LeanVmAggEpoch { verifier: LeanVmAggVerifier::from_parts(&swapped, &programs).unwrap() };
    let aggregate = std::fs::read(s.agg_dir.join("agg_n79.proof")).unwrap();
    let r = run(&agg_transcode(&s.input, &s.kernels, aggregate).unwrap(), &route);
    assert_eq!(r.err(), Some(AGGREGATE_REJECTED), "the kinds' seeds swapped");
    for (from, to) in [
        ("flag BAKE_T7_FUSE 1", "flag BAKE_T7_FUSE 0"),
        ("flag BAKE_FP 1\n", ""),
        ("flag BAKE_NCHILD 1", "flag BAKE_NCHILD 0"),
    ] {
        let other = text.replace(from, to);
        assert_ne!(other, text);
        assert_eq!(LeanVmAggVerifier::from_parts(&other, &programs).err(), Some(BAD_AGG_KEY));
    }
}
