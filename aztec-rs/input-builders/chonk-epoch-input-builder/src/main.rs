//! Makes the input of the chonk-epoch guest (`zisk/program/src/bin/chonk-epoch.rs`): the frames of
//! an epoch fixture (`aztec_epoch_chonk::fixture`), which hold the block header and the
//! transactions' proofs, and the advice the program only checks: the public transactions' AVM
//! inputs, the route tail, the tree witness, and the IPA proof of the proofs' fold with the slopes
//! of its SRS MSM.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use aztec_epoch::input::{EpochInput, FrameReader};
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
    #[command(flatten)]
    output: OutputArgs,
}

fn build(cli: &Cli) -> Result<()> {
    let fixture = &cli.chonk_epoch;
    let epoch = aztec_epoch_chonk::fixture::load(fixture).map_err(|e| anyhow!(e))?;
    let transactions = EpochInput::<ChonkEpoch>::read(&mut FrameReader::new(&epoch))
        .map_err(|e| anyhow!("bad epoch input: {e:?}"))?
        .txs
        .len();
    let bytes: Vec<Vec<u8>> = epoch.iter().map(aztec_epoch::input::Frame::to_bytes).collect();
    let frames: Vec<&[u8]> = bytes.iter().map(Vec::as_slice).collect();
    let name = format!("{} ({transactions} transactions)", fixture.display());
    cli.output.write(&name, &frames, || {
        let route = ChonkEpoch::compiled_in().map_err(|e| anyhow!("{e:?}"))?;
        aztec_epoch::run_frames(
            &mut FrameReader::new(&epoch),
            &route,
            &ArkworksPairing::new(),
            &InPlace,
        )
        .map(|digest| digest.to_vec())
        .map_err(|e| anyhow!("{e:?}"))
    })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    run(|| build(&cli))
}
