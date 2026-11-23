//! Makes the input of the Chonk verifier's guest (`zisk/program/src/bin/chonk.rs`): the number of
//! proofs, then the hiding kernel's `vk` and the `proof` of each.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use clap::Parser;
use input_builder_common::{OutputArgs, counted_files, names, run};

#[derive(Parser)]
#[command(
    name = "chonk-input-builder",
    about = "Makes the input of the Chonk verifier's guest program"
)]
struct Cli {
    /// Chonk proofs, each a directory with the `proof` and the hiding kernel's `vk` (as
    /// `scripts/gen_chonk_vectors.sh` writes them), verified as one batch.
    #[arg(long = "chonk", num_args = 1.., required = true)]
    chonk: Vec<PathBuf>,
    #[command(flatten)]
    output: OutputArgs,
}

fn build(cli: &Cli) -> Result<()> {
    let frames = counted_files(&cli.chonk, &["vk", "proof"])?;
    let frames: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
    let name = format!("{} ({} proofs)", names(&cli.chonk), cli.chonk.len());
    cli.output.write(&name, &frames, || {
        let encoded: Vec<(&[u8], &[u8])> =
            frames[1..].chunks_exact(2).map(|pair| (pair[0], pair[1])).collect();
        aztec_chonk::batch::verify_encoded(
            &encoded,
            aztec_chonk::PROGRAM_ORACLE,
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
