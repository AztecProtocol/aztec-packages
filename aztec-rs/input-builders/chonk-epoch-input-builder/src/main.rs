//! Makes the input of the chonk-epoch guest (`zisk/program/src/bin/chonk-epoch.rs`) with the epoch
//! builder (`aztec_epoch_builder`), in seeded mode: the epoch's requests (`run.bin`, the start,
//! each block and each checkpoint end as the node has them) are run through the program's own
//! stepper, whose world-state and contract queries a seed (`seed.bin`) answers. The input holds
//! what the program replays: the proofs and their advice, the simulations' contract answers, the
//! tree witness, the blobs' hints, and the IPA proof of the proofs' fold with the slopes of its SRS
//! MSM.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use aztec_epoch_builder::builder::{
    Applied, BlockReport, CheckpointReport, EpochBuilder, FinishReport, Options, Sources,
};
use aztec_epoch_builder::inputs::{Record, read_records};
use aztec_epoch_builder::route::HostChonkEpoch;
use aztec_epoch_builder::seed::Seed;
use clap::Parser;
use input_builder_common::{OutputArgs, run};

#[derive(Parser)]
#[command(
    name = "chonk-epoch-input-builder",
    about = "Makes the input of the chonk-epoch guest program from an epoch's requests and seed"
)]
struct Cli {
    /// The epoch's requests: its start, then each block and checkpoint end, as the node has them
    /// (`epoch-run-convert` writes one from an epoch fixture directory).
    #[arg(long)]
    run: PathBuf,
    /// The seed that answers the builder's queries of the world outside the epoch.
    #[arg(long)]
    seed: PathBuf,
    /// Prints how long each block, each checkpoint and the finish took, to stderr.
    #[arg(long)]
    timings: bool,
    /// Also runs the program's own code on the finished input, and fails if its digest is not the
    /// builder's.
    #[arg(long)]
    preflight: bool,
    /// Reduces every transaction's proof before the first block, in parallel, as a service does
    /// as the transactions arrive, instead of when each transaction's block comes.
    #[arg(long)]
    prefetch: bool,
    /// How many checkpoint-start snapshots the builder keeps for rollbacks (the newest ones).
    #[arg(long, default_value_t = aztec_epoch_builder::builder::DEFAULT_SNAPSHOTS)]
    snapshots: usize,
    #[command(flatten)]
    output: OutputArgs,
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

#[derive(Default)]
struct Totals {
    blocks: BlockTotals,
    checkpoint_opening: Duration,
    checkpoint_end: Duration,
    checkpoint_append: Duration,
}

#[derive(Default)]
struct BlockTotals {
    reduce: Duration,
    derive: Duration,
    transition: Duration,
    checks: Duration,
    append: Duration,
}

fn print_block(report: &BlockReport) {
    let t = &report.timings;
    eprintln!(
        "block {:>3}: {:>2} txs ({} public, {} reduced) reduce {:>7.1} derive {:>6.1} \
         transition {:>7.1} checks {:>6.1} append {:>6.1} ms, witness {} words",
        report.number,
        report.txs,
        report.public_txs,
        report.reduced,
        ms(t.reduce),
        ms(t.derive),
        ms(t.transition),
        ms(t.checks),
        ms(t.append),
        report.witness_words
    );
}

fn print_checkpoint(report: &CheckpointReport) {
    eprintln!(
        "checkpoint {:>2}: {} blobs, opening {:>7.1} end {:>6.1} append {:>6.1} snapshot {:>6.2} ms",
        report.index,
        report.blobs,
        ms(report.opening),
        ms(report.end),
        ms(report.append),
        ms(report.snapshot)
    );
}

fn print_finish(report: &FinishReport) {
    for (name, time) in &report.timings {
        eprintln!("finish: {name}: {:.1} ms", ms(*time));
    }
}

fn frames_path(output: &Path) -> PathBuf {
    let mut name = output.as_os_str().to_owned();
    name.push(".frames");
    PathBuf::from(name)
}

fn build(cli: &Cli) -> Result<()> {
    let total = Instant::now();
    let reading = Instant::now();
    let records = read_records(&cli.run).map_err(|e| anyhow!(e))?;
    let seed = Seed::read(&cli.seed).map_err(|e| anyhow!(e))?;
    let reading = reading.elapsed();
    let mut records = records.into_iter();
    let Some(Record::Start(start)) = records.next() else {
        return Err(anyhow!(
            "{}: the requests do not begin with the epoch's start",
            cli.run.display()
        ));
    };
    let (start_state, contracts_base) = seed.sources();
    let route =
        HostChonkEpoch::compiled_in().map_err(|e| anyhow!("a hiding kernel's VK: {e:?}"))?;
    let frames = frames_path(&cli.output.output);
    let mut options = Options::new(&frames);
    options.preflight = cli.preflight || cli.output.expected_output.is_some();
    options.snapshots = cli.snapshots;

    let starting = Instant::now();
    let mut builder = EpochBuilder::start(
        &route,
        *start,
        Sources { start: Box::new(start_state), base: Box::new(contracts_base) },
        options,
    )
    .map_err(|e| anyhow!(e))?;
    let starting = starting.elapsed();

    let mut totals = Totals::default();
    let mut txs = 0;
    let records: Vec<Record> = records.collect();
    let prefetching = Instant::now();
    if cli.prefetch {
        let all: Vec<_> = records
            .iter()
            .filter_map(|r| match r {
                Record::Block(block) => Some(block.txs.iter().cloned()),
                _ => None,
            })
            .flatten()
            .collect();
        builder.add_txs(&all).map_err(|e| anyhow!(e))?;
    }
    let prefetching = prefetching.elapsed();
    for record in records {
        match builder.apply(record).map_err(|e| anyhow!(e))? {
            Applied::Block(report) => {
                if cli.timings {
                    print_block(&report);
                }
                txs += report.txs;
                let b = &mut totals.blocks;
                b.reduce += report.timings.reduce;
                b.derive += report.timings.derive;
                b.transition += report.timings.transition;
                b.checks += report.timings.checks;
                b.append += report.timings.append;
            }
            Applied::Checkpoint(report) => {
                if cli.timings {
                    print_checkpoint(&report);
                }
                totals.checkpoint_opening += report.opening;
                totals.checkpoint_end += report.end;
                totals.checkpoint_append += report.append;
            }
        }
    }
    let finished = builder.finish(&cli.output.output).map_err(|e| anyhow!(e));
    std::fs::remove_file(&frames).ok();
    let report = finished?;
    let total = total.elapsed();

    if cli.timings {
        print_finish(&report);
        let b = &totals.blocks;
        eprintln!(
            "totals (ms): read requests and seed {:.1}, start {:.1}, prefetch {:.1}, blocks: reduce \
             {:.1} derive {:.1} transition {:.1} checks {:.1} append {:.1}, checkpoints: opening {:.1} end \
             {:.1} append {:.1}, finish {:.1}; total {:.1}",
            ms(reading),
            ms(starting),
            ms(prefetching),
            ms(b.reduce),
            ms(b.derive),
            ms(b.transition),
            ms(b.checks),
            ms(b.append),
            ms(totals.checkpoint_opening),
            ms(totals.checkpoint_end),
            ms(totals.checkpoint_append),
            ms(report.timings.iter().map(|(_, t)| *t).sum()),
            ms(total),
        );
    }
    println!(
        "input: {} ({txs} transactions), {} bytes in {}",
        cli.run.display(),
        report.input_bytes,
        cli.output.output.display()
    );
    if let Some(path) = &cli.output.expected_output {
        std::fs::write(path, report.digest)
            .with_context(|| format!("cannot write {}", path.display()))?;
        println!("expected output: 32 bytes in {}", path.display());
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    run(|| build(&cli))
}
