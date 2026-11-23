//! Makes the input of the honk-epoch guest (`zisk/program/src/bin/honk-epoch.rs`): the frames of
//! an epoch fixture (`aztec_epoch_honk::fixture`), which hold the block header and the
//! transactions' proofs, and the advice the program only checks: the public transactions' AVM
//! inputs, the route tail, the tree witness, and the IPA proof of the proofs' fold with the slopes
//! of its SRS MSM.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use aztec_epoch::Route;
use aztec_epoch::input::{FrameReader, Input};
use aztec_epoch_honk::HonkEpoch;
use clap::Parser;
use input_builder_common::{OutputArgs, run};

#[derive(Parser)]
#[command(
    name = "honk-epoch-input-builder",
    about = "Makes the input of the honk-epoch guest program"
)]
struct Cli {
    /// An epoch fixture directory, as `scripts/gen_epoch_fixture.sh` writes it, whose transactions
    /// have their tx base proofs.
    #[arg(long = "honk-epoch")]
    honk_epoch: PathBuf,
    #[command(flatten)]
    output: OutputArgs,
}

fn build(cli: &Cli) -> Result<()> {
    let fixture = &cli.honk_epoch;
    let epoch = aztec_epoch_honk::fixture::load(fixture).map_err(|e| anyhow!(e))?;
    let transactions = Input::from_frames(&epoch, <HonkEpoch as Route>::TX_FRAMES)
        .map_err(|e| anyhow!("bad epoch input: {e:?}"))?
        .txs()
        .count();
    let bytes: Vec<Vec<u8>> = epoch.iter().map(aztec_epoch::input::Frame::to_bytes).collect();
    let frames: Vec<&[u8]> = bytes.iter().map(Vec::as_slice).collect();
    let name = format!("{} ({transactions} transactions)", fixture.display());
    cli.output.write(&name, &frames, || {
        let route = HonkEpoch::compiled_in().map_err(|e| anyhow!("{e:?}"))?;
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
