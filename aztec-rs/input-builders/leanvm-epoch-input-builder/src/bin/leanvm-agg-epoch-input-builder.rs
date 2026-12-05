//! Makes the input of the leanvm-agg-epoch guest (`zisk/program/src/bin/leanvm-agg-epoch.rs`)
//! from a chonk-epoch input (`chonk-epoch-input-builder -o`) and the epoch's aggregate proof
//! (leanvm-bake's `leanvm-bench turbo-agg`, `agg_n<n>.proof`): each transaction's Chonk proof and
//! TripleIPA advice are replaced by its kernel public inputs (each field as 32 big-endian bytes),
//! and the IPA tail by the aggregate. Every other frame is the chonk-epoch input's, so the
//! program's digest is the chonk-epoch program's.
//!
//! With `--expected-output`, the program runs natively, verifying the aggregate against the key
//! in `--key` (leanvm-bench `turbo-agg-key`).

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, anyhow};
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use aztec_epoch::input::{FrameReader, Input};
use aztec_epoch_leanvm::{LeanVmAggEpoch, LeanVmAggVerifier};
use clap::Parser;
use input_builder_common::{OutputArgs, run};
use leanvm_epoch_input_builder::{agg_transcode, frames_bytes, kernel_public_inputs, read_frames};

#[derive(Parser)]
#[command(
    name = "leanvm-agg-epoch-input-builder",
    about = "Makes the input of the leanvm-agg-epoch guest program from a chonk-epoch input and the epoch's aggregate"
)]
struct Cli {
    /// The epoch's chonk-epoch input.
    #[arg(long)]
    chonk_input: PathBuf,
    /// The epoch's aggregate proof (`AggregateProof::to_bytes`).
    #[arg(long)]
    aggregate: PathBuf,
    /// The aggregate's verification key directory, for `--expected-output`'s native run.
    #[arg(long)]
    key: Option<PathBuf>,
    #[command(flatten)]
    output: OutputArgs,
}

fn main() -> ExitCode {
    run(|| {
        let cli = Cli::parse();
        let frames = read_frames(&cli.chonk_input)?;
        let input = Input::from_frames(&frames, 2).map_err(|e| anyhow!("{e:?}"))?;
        let kernels = kernel_public_inputs(&input)?;
        let aggregate = input_builder_common::read(&cli.aggregate)?;
        let agg = agg_transcode(&input, &kernels, aggregate)?;
        let frames = agg.to_frames().map_err(|e| anyhow!("{e:?}"))?;
        let bytes = frames_bytes(&frames);
        let refs: Vec<&[u8]> = bytes.iter().map(Vec::as_slice).collect();
        let name = format!("{} ({} transactions)", cli.chonk_input.display(), kernels.len());
        cli.output.write(&name, &refs, || {
            let dir = cli.key.as_ref().context("--expected-output needs --key")?;
            let verifier = LeanVmAggVerifier::from_dir(dir).map_err(|e| anyhow!("{e:?}"))?;
            let started = Instant::now();
            let digest = aztec_epoch::run_frames(
                &mut FrameReader::new(&frames),
                &LeanVmAggEpoch { verifier },
                &ArkworksPairing::new(),
                &InPlace,
            )
            .map_err(|e| anyhow!("{e:?}"))?;
            eprintln!("native run: {:.2} s", started.elapsed().as_secs_f64());
            Ok(digest.to_vec())
        })
    })
}
