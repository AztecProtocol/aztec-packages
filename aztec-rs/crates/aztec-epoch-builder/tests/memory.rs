//! What the epoch builder holds in memory on the local chonk fixture `corpus/epoch-72-sha256`,
//! counted by a global allocator: each structure per transaction and per checkpoint, a snapshot's
//! size and the time to take it, and the peak of the process. Run with `--nocapture` for the table.

#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use aztec_crypto::advice::BatchedSlopeRecorder;
use aztec_crypto::advice::InPlace;
use aztec_epoch::Route;
use aztec_epoch_builder::builder::{Applied, EpochBuilder, Options, Sources};
use aztec_epoch_builder::inputs::{Record, read_records};
use aztec_epoch_builder::seed::Seed;
use aztec_epoch_chonk::host::FoldSink;
use aztec_epoch_chonk::host::HostChonkEpoch;

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grow(by: usize) {
    let now = LIVE.fetch_add(by, Ordering::Relaxed) + by;
    PEAK.fetch_max(now, Ordering::Relaxed);
}

// SAFETY: every call is forwarded to the system allocator unchanged; only counters are added.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size >= layout.size() {
            grow(new_size - layout.size());
        } else {
            LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn live() -> usize {
    LIVE.load(Ordering::Relaxed)
}

fn mb(bytes: usize) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

fn kb(bytes: usize) -> String {
    format!("{:.1} KB", bytes as f64 / 1e3)
}

fn rss_kb(field: &str) -> usize {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|l| l.strip_prefix(field))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap_or(0)
}

fn sources(seed: &Seed) -> Sources {
    let (start, base) = seed.sources();
    Sources { start: Box::new(start), base: Box::new(base) }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("aztec-epoch-builder-test-{name}"));
    fs::create_dir_all(&dir).expect("creates a scratch directory");
    dir
}

/// The live bytes after each checkpoint's end, the snapshot times, and the allocator's peak
/// during the run.
struct Run {
    start: usize,
    after_checkpoint: Vec<usize>,
    snapshot_micros: Vec<u128>,
    peak: usize,
}

fn run(
    route: &HostChonkEpoch,
    records: &[Record],
    seed: &Seed,
    dir: &Path,
    k: usize,
    finish_after: &[usize],
) -> Run {
    let Record::Start(start) = &records[0] else { panic!("no start") };
    let mut options = Options::new(dir.join("frames"));
    options.snapshots = k;
    PEAK.store(live(), Ordering::Relaxed);
    let mut builder =
        EpochBuilder::start(route, (**start).clone(), sources(seed), options).expect("starts");
    let mut out =
        Run { start: live(), after_checkpoint: Vec::new(), snapshot_micros: Vec::new(), peak: 0 };
    let mut txs_so_far = 0;
    for record in &records[1..] {
        if let Record::Block(b) = record {
            txs_so_far += b.txs.len();
        }
        if let Applied::Checkpoint(report) = builder.apply(record.clone()).expect("applies") {
            out.after_checkpoint.push(live());
            out.snapshot_micros.push(report.snapshot.as_micros());
            if finish_after.contains(&(out.after_checkpoint.len() - 1)) {
                let before = live();
                let peak = PEAK.load(Ordering::Relaxed);
                PEAK.store(before, Ordering::Relaxed);
                builder.finish(&dir.join("input.bin")).expect("finishes");
                eprintln!(
                    "  K={k}: finish after checkpoint {} ({} txs): transient peak +{}, left behind {}",
                    out.after_checkpoint.len() - 1,
                    txs_so_far,
                    mb(PEAK.load(Ordering::Relaxed) - before),
                    kb(live().saturating_sub(before)),
                );
                PEAK.fetch_max(peak, Ordering::Relaxed);
                out.after_checkpoint.pop();
                out.after_checkpoint.push(before);
            }
        }
    }
    out.peak = PEAK.load(Ordering::Relaxed);
    out
}

#[test]
#[ignore = "a measurement: cargo test --release -p aztec-epoch-builder --test memory -- --ignored --nocapture"]
fn memory_per_structure_and_per_snapshot() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/epoch-72-sha256");
    if !dir.join("run.bin").exists() {
        eprintln!("{} is not there: skipping", dir.display());
        return;
    }
    let records = read_records(&dir.join("run.bin")).expect("reads the request log");
    let seed = Seed::read(&dir.join("seed.bin")).expect("reads the seed");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let scratch = scratch("memory");
    let records = &records;

    let before = live();
    let copy = records.clone();
    let inputs = live() - before;
    drop(copy);
    let txs: Vec<_> = records
        .iter()
        .filter_map(|r| match r {
            Record::Block(b) => Some(b.txs.iter()),
            _ => None,
        })
        .flatten()
        .collect();
    let checkpoints = records.iter().filter(|r| matches!(r, Record::EndCheckpoint(_))).count();
    eprintln!("epoch-72: {} txs, {checkpoints} checkpoints", txs.len());
    let proofs: usize = txs.iter().map(|t| t.proof.len()).sum();
    eprintln!(
        "inputs the builder logs: {} in all ({} of proofs), {} per tx",
        mb(inputs),
        mb(proofs),
        kb(inputs / txs.len())
    );

    let _ = route.route.prepare(txs[0].kind, &txs[0].proof).expect("warms up");
    let (mut cache, mut advice, mut reduced_total, mut kernel_total) = (0, 0, 0, 0);
    for tx in &txs {
        let before = live();
        let prepared = route.route.prepare(tx.kind, &tx.proof).expect("prepares");
        cache += live() - before;
        advice += prepared.advice.len();
        kernel_total += prepared.kernel.len() * 32;
        let before = live();
        let copy = prepared.reduced.clone();
        reduced_total += live() - before;
        drop(copy);
    }
    eprintln!(
        "proof cache: {} in all, {} per tx: advice {} per tx, reduced opening + pairing terms {} per tx, kernel {} per tx",
        mb(cache),
        kb(cache / txs.len()),
        kb(advice / txs.len()),
        kb(reduced_total / txs.len()),
        kb(kernel_total / txs.len()),
    );

    let before = live();
    let held_sources = sources(&seed);
    eprintln!("the seeded sources: {}", mb(live() - before));
    drop(held_sources);
    let inputs_by_tx: Vec<_> = txs.iter().map(|t| (*t).clone()).collect();
    let cache_in_builder = {
        let Record::Start(start) = &records[0] else { panic!("no start") };
        let mut options = Options::new(scratch.join("cache-frames"));
        options.snapshots = 0;
        let mut builder = EpochBuilder::start(&route, (**start).clone(), sources(&seed), options)
            .expect("starts");
        let before = live();
        builder.add_txs(&inputs_by_tx).expect("prepares");
        live() - before
    };
    eprintln!(
        "proof cache as the builder holds it: {} for {} proofs, {} per tx",
        mb(cache_in_builder),
        txs.len(),
        kb(cache_in_builder / txs.len())
    );
    drop(inputs_by_tx);

    let rss_before = rss_kb("VmHWM:");
    eprintln!("warm-up run (loads the statics: trusted setup, SRS tables)");
    run(&route, records, &seed, &scratch, 0, &[checkpoints - 1]);
    let none = run(&route, records, &seed, &scratch, 0, &[]);
    let all = run(&route, records, &seed, &scratch, usize::MAX, &[]);
    let four = run(&route, records, &seed, &scratch, 4, &[1, 5, 9, 13, 17, 21, 25, 29, 31]);
    eprintln!(
        "process peak RSS {} MB (before the runs {} MB)",
        rss_kb("VmHWM:") / 1024,
        rss_before / 1024
    );

    let mut txs_so_far = 0;
    let mut per_block = Vec::new();
    for record in &records[1..] {
        match record {
            Record::Block(b) => txs_so_far += b.txs.len(),
            Record::EndCheckpoint(_) => per_block.push(txs_so_far),
            Record::Start(_) => {}
        }
    }
    eprintln!("checkpoint | txs | live K=0 | K=all | snapshot | clone");
    let mut previous = none.start;
    #[allow(clippy::needless_range_loop)]
    for c in 0..none.after_checkpoint.len() {
        let snapshot = all.after_checkpoint[c]
            - none.after_checkpoint[c]
            - if c == 0 { 0 } else { all.after_checkpoint[c - 1] - none.after_checkpoint[c - 1] };
        eprintln!(
            "{c:>10} | {:>3} | {} (+{}) | {} | {} | {} us",
            per_block[c],
            mb(none.after_checkpoint[c]),
            mb(none.after_checkpoint[c].saturating_sub(previous)),
            mb(all.after_checkpoint[c]),
            mb(snapshot),
            all.snapshot_micros[c],
        );
        previous = none.after_checkpoint[c];
    }
    let n = per_block.len() - 1;
    let growth = none.after_checkpoint[n] - none.start;
    let rest = format!("{:.1} MB", (growth as f64 - (inputs + cache_in_builder) as f64) / 1e6);
    eprintln!(
        "start {} ; K=0 at the end {} ; growth {} = inputs {} + cache {} + the rest {}",
        mb(none.start),
        mb(none.after_checkpoint[n]),
        mb(growth),
        mb(inputs),
        mb(cache_in_builder),
        rest,
    );
    eprintln!(
        "allocator peak during the run (before finish): K=0 {}, K=4 {}, K=all {}",
        mb(none.peak),
        mb(four.peak),
        mb(all.peak)
    );
    {
        let mut by_checkpoint: Vec<Vec<&Record>> = vec![Vec::new()];
        for record in &records[1..] {
            by_checkpoint.last_mut().expect("a checkpoint").push(record);
            if matches!(record, Record::EndCheckpoint(_)) {
                by_checkpoint.push(Vec::new());
            }
        }
        by_checkpoint.pop();
        let Record::Start(start) = &records[0] else { panic!("no start") };
        let mut options = Options::new(scratch.join("rollback-frames"));
        options.snapshots = 4;
        let mut builder = EpochBuilder::start(&route, (**start).clone(), sources(&seed), options)
            .expect("starts");
        for record in by_checkpoint.iter().flatten() {
            builder.apply((*record).clone()).expect("applies");
        }
        for back in [0usize, 2, 3, 8, 24] {
            let kept = by_checkpoint.len() - 1 - back;
            let Some(Record::Block(last)) = by_checkpoint[kept].iter().rev().nth(1) else {
                panic!("a block")
            };
            let report =
                builder.rollback(last.header.global_variables.block_number).expect("rolls back");
            eprintln!("rollback {back} checkpoints back: {report:?}");
            for record in by_checkpoint[kept + 1..].iter().flatten() {
                builder.apply((*record).clone()).expect("feeds again");
            }
        }
    }
    assert!(all.after_checkpoint[n] > none.after_checkpoint[n]);
    fs::remove_dir_all(&scratch).expect("removes");
}

/// The route's finish alone, on copies of the fixture's reduced proofs: what it allocates at the
/// peak for a number of transactions that no fixture has.
#[test]
#[ignore = "a measurement: cargo test --release -p aztec-epoch-builder --test memory -- --ignored --nocapture"]
fn the_route_finish_peak_at_thousands_of_transactions() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/epoch-72-sha256");
    if !dir.join("run.bin").exists() {
        eprintln!("{} is not there: skipping", dir.display());
        return;
    }
    let records = read_records(&dir.join("run.bin")).expect("reads the request log");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let prepared: Vec<_> = records
        .iter()
        .filter_map(|r| match r {
            Record::Block(b) => Some(b.txs.iter()),
            _ => None,
        })
        .flatten()
        .map(|tx| route.route.prepare(tx.kind, &tx.proof).expect("prepares"))
        .collect();
    let finish = |n: usize| {
        let reduced: Vec<_> =
            (0..n).map(|i| prepared[i % prepared.len()].reduced.clone()).collect();
        let held = live();
        PEAK.store(held, Ordering::Relaxed);
        let started = std::time::Instant::now();
        let sink = FoldSink::default();
        let recorder = BatchedSlopeRecorder::new(InPlace);
        route
            .finish(reduced, &sink, &aztec_chonk::host::ArkworksPairing::new(), &recorder)
            .expect("finishes");
        let slopes: usize = recorder.into_slopes().into_iter().map(|s| s.len()).sum();
        eprintln!(
            "{n:>5} proofs: peak +{} over the {} the reduced proofs hold, {:.1} s, {slopes} slope words",
            mb(PEAK.load(Ordering::Relaxed) - held),
            mb(held),
            started.elapsed().as_secs_f64()
        );
    };
    finish(prepared.len());
    for n in [79, 316, 790, 1580, 3000] {
        finish(n);
    }
}

/// The route's finish by phase on copies of the fixture's reduced proofs, for the transaction
/// counts of a long epoch: the pairing points of the proofs grow with every proof, the fold and
/// the polynomial too, and the IPA proof and the slopes are fixed by the SRS.
#[test]
#[ignore = "a measurement: cargo test --release -p aztec-epoch-builder --test memory -- --ignored --nocapture"]
fn the_route_finish_phases_at_thousands_of_transactions() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/epoch-72-sha256");
    if !dir.join("run.bin").exists() {
        eprintln!("{} is not there: skipping", dir.display());
        return;
    }
    let records = read_records(&dir.join("run.bin")).expect("reads the request log");
    let route = HostChonkEpoch::compiled_in().expect("route");
    let prepared: Vec<_> = records
        .iter()
        .filter_map(|r| match r {
            Record::Block(b) => Some(b.txs.iter()),
            _ => None,
        })
        .flatten()
        .map(|tx| route.route.prepare(tx.kind, &tx.proof).expect("prepares"))
        .collect();
    let points: usize = prepared.iter().map(|p| p.reduced.pairing_msm_len()).sum();
    eprintln!(
        "{} proofs, {points} points of their own in the first pairing MSM ({:.1} per proof)",
        prepared.len(),
        points as f64 / prepared.len() as f64
    );
    let finish = |n: usize| {
        let reduced: Vec<_> =
            (0..n).map(|i| prepared[i % prepared.len()].reduced.clone()).collect();
        let sink = FoldSink::default();
        let recorder = BatchedSlopeRecorder::new(InPlace);
        route
            .finish(reduced, &sink, &aztec_chonk::host::ArkworksPairing::new(), &recorder)
            .expect("finishes");
        let phases: Vec<String> = sink
            .take()
            .timings
            .iter()
            .map(|(name, time)| format!("{name} {:.0} ms", time.as_secs_f64() * 1e3))
            .collect();
        eprintln!("{n:>5} proofs: {}", phases.join(", "));
    };
    finish(prepared.len());
    for n in [79, 790, 2300, 3000] {
        for _ in 0..3 {
            finish(n);
        }
    }
}
