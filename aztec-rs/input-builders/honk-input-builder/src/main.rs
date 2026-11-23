//! Makes the input of the Keccak UltraHonk verifier's guest (`zisk/program/src/bin/honk.rs`): the
//! number of proofs, then the `vk`, `public_inputs` and `proof` of each.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, anyhow};
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use clap::Parser;
use input_builder_common::{OutputArgs, counted_files, names, run};

#[derive(Parser)]
#[command(
    name = "honk-input-builder",
    about = "Makes the input of the Keccak UltraHonk verifier's guest program"
)]
struct Cli {
    /// Rollup proofs, each a directory with the `proof`, `public_inputs` and `vk` (as
    /// `scripts/gen_honk_vectors.sh` writes them), verified as one batch.
    #[arg(long = "honk", num_args = 1.., required = true)]
    honk: Vec<PathBuf>,
    #[command(flatten)]
    output: OutputArgs,
}

fn build(cli: &Cli) -> Result<()> {
    let frames = counted_files(&cli.honk, &["vk", "public_inputs", "proof"])?;
    let frames: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
    let name = format!("{} ({} proofs)", names(&cli.honk), cli.honk.len());
    cli.output.write(&name, &frames, || {
        let encoded: Vec<(&[u8], &[u8], &[u8])> =
            frames[1..].chunks_exact(3).map(|f| (f[0], f[1], f[2])).collect();
        aztec_honk::batch::verify_encoded(&encoded, &ArkworksPairing::new(), &InPlace)
            .map(|digest| digest.to_vec())
            .map_err(|e| anyhow!("{e:?}"))
    })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    run(|| build(&cli))
}
