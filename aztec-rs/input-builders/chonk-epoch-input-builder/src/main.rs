//! Makes the input of the chonk-epoch guest (`zisk/program/src/bin/chonk-epoch.rs`): the frames of
//! an epoch fixture (`aztec_epoch_chonk::fixture`), which hold the block header and the
//! transactions' proofs, and the advice the program only checks: the public transactions' AVM
//! inputs, the route tail, the tree witness, and the IPA proof of the proofs' fold with the slopes
//! of its SRS MSM.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Result, anyhow};
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use aztec_epoch::Route;
use aztec_epoch::fixture::Timings;
use aztec_epoch::input::{FrameReader, Input};
use aztec_epoch_chonk::ChonkEpoch;
use clap::Parser;
use input_builder_common::{OutputArgs, run};

#[derive(Parser)]
#[command(
    name = "chonk-epoch-input-builder",
    about = "Makes the input of the chonk-epoch guest program"
)]
struct Cli {
    /// An epoch fixture directory, whose transactions have their Chonk proofs with SHA-256
    /// transcripts (`gen_epoch_fixture.sh -c` with BB_CHONK_TRANSCRIPT=sha256).
    #[arg(long = "chonk-epoch")]
    chonk_epoch: PathBuf,
    /// Prints how long each phase of making the input took, to stderr.
    #[arg(long)]
    timings: bool,
    #[command(flatten)]
    output: OutputArgs,
}

fn build(cli: &Cli) -> Result<()> {
    let fixture = &cli.chonk_epoch;
    let mut timings = Timings::default();
    let epoch =
        aztec_epoch_chonk::fixture::load_timed(fixture, &mut timings).map_err(|e| anyhow!(e))?;
    let transactions = Input::from_frames(&epoch, <ChonkEpoch as Route>::TX_FRAMES)
        .map_err(|e| anyhow!("bad epoch input: {e:?}"))?
        .txs()
        .count();
    let bytes: Vec<Vec<u8>> = epoch.iter().map(aztec_epoch::input::Frame::to_bytes).collect();
    let frames: Vec<&[u8]> = bytes.iter().map(Vec::as_slice).collect();
    let name = format!("{} ({transactions} transactions)", fixture.display());
    let mut native_run = None;
    let written = cli.output.write(&name, &frames, || {
        let started = Instant::now();
        let route = ChonkEpoch::compiled_in().map_err(|e| anyhow!("{e:?}"))?;
        let digest = aztec_epoch::run_frames(
            &mut FrameReader::new(&epoch),
            &route,
            &ArkworksPairing::new(),
            &InPlace,
        )
        .map(|digest| digest.to_vec())
        .map_err(|e| anyhow!("{e:?}"));
        native_run = Some(started.elapsed());
        digest
    });
    if cli.timings {
        eprintln!("{}", timings.table());
        if let Some(time) = native_run {
            eprintln!("native run of the program: {:.1} ms", time.as_secs_f64() * 1e3);
        }
    }
    written
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    run(|| build(&cli))
}
