//! Converts an epoch fixture directory of the previous loader to the builder's inputs and seed.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use aztec_epoch_builder::convert::{convert, write};
use clap::Parser;

#[derive(Parser)]
#[command(
    name = "epoch-run-convert",
    about = "Converts an epoch fixture directory to the epoch builder's requests and seed"
)]
struct Cli {
    /// The fixture directory (`fixture.json`, `blobs.json` and the transactions' directories).
    fixture: PathBuf,
    /// Where to write the converted fixture (`run.bin` and `seed.bin`).
    #[arg(short = 'o', long = "output")]
    output: PathBuf,
}

fn run(cli: &Cli) -> Result<()> {
    let converted = convert(&cli.fixture).map_err(|e| anyhow!(e))?;
    let r = &converted.report;
    println!(
        "{}: {} checkpoints, {} blocks, {} txs ({} public), {} witness words, {:.1} s",
        cli.fixture.display(),
        r.checkpoints,
        r.blocks,
        r.txs,
        r.public_txs,
        r.witness_words,
        r.seconds
    );
    let s = &converted.seed;
    println!(
        "seed: {} low leaves, {} leaves, {} paths, {} public data values, {} instances, {} classes",
        s.start.low_leaves.len(),
        s.start.leaves.len(),
        s.start.paths.len(),
        s.start.public_data_values.len(),
        s.contracts.instances.len(),
        s.contracts.classes.len()
    );
    for difference in &r.differences {
        eprintln!("differs from the previous input: {difference}");
    }
    write(&cli.output, &converted).map_err(|e| anyhow!(e))?;
    if !r.differences.is_empty() {
        return Err(anyhow!("{} differences", r.differences.len()));
    }
    Ok(())
}

fn main() -> ExitCode {
    match run(&Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}
