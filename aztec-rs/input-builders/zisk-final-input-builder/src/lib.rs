//! Makes the input of the guests that verify a ZisK proof of the blake3 key
//! (`zisk/program/src/bin/zisk-final.rs`, the final STARK of the `vadcop_final` stage, and
//! `zisk-final-compressed.rs`, the compressed stage): the saved proof without its seed trailer, in
//! one frame. The stage of the proof decides which of the two programs can run it; the input is made
//! the same way, so one builder serves both and is installed under both names.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;
use input_builder_common::{OutputArgs, read, run};

#[derive(Parser)]
#[command(about = "Makes the input of the guest programs that verify a ZisK proof")]
struct Cli {
    /// A saved ZisK proof of the blake3 key, as `cargo-zisk prove` or `wrap` writes it. The seed
    /// trailer is stripped.
    #[arg(long = "zisk-proof")]
    zisk_proof: PathBuf,
    #[command(flatten)]
    output: OutputArgs,
}

fn build(cli: &Cli) -> Result<()> {
    let path = &cli.zisk_proof;
    let bytes = read(path)?;
    let saved = zisk_verifier::decode_saved(&bytes)
        .map_err(|e| anyhow!("{}: not a flat ZisK proof: {e}", path.display()))?;
    let flat = match saved.random_seed {
        Some(_) => &bytes[..bytes.len() - (zisk_verifier::SEED_LEN_WORDS + 1) * 8],
        None => &bytes[..],
    };
    let stage = if saved.proof.compressed { "compressed" } else { "vadcop_final" };
    let name = format!(
        "{} ({} stage, {} hash, {} publics, {} proof words)",
        path.display(),
        stage,
        saved.proof.hash,
        saved.proof.public_values.len(),
        saved.proof.proof.len()
    );
    cli.output.write(&name, &[flat], || {
        if saved.proof.hash != "blake3" {
            bail!("a {} proof, not blake3", saved.proof.hash);
        }
        let verified = zisk_verifier::verify_saved(&bytes, None)
            .map_err(|e| anyhow!("{e}"))
            .context("the proof does not verify")?;
        let mut digest = [0u8; 32];
        for (chunk, word) in digest.chunks_exact_mut(8).zip(verified.program_vk) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        Ok(digest.to_vec())
    })
}

/// The command line of both builders.
pub fn main() -> ExitCode {
    let cli = Cli::parse();
    run(|| build(&cli))
}
