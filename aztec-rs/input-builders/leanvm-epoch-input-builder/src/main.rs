//! Makes the input of the leanvm-epoch guest (`zisk/program/src/bin/leanvm-epoch.rs`) from a
//! chonk-epoch input (`chonk-epoch-input-builder -o`) and the transactions' leanVM proofs: each
//! transaction's Chonk proof and TripleIPA advice are replaced by its kernel public inputs (each
//! field as 32 big-endian bytes) and its leanVM proof, and the IPA tail by none. Every other frame
//! is the chonk-epoch input's, so the program's digest is the chonk-epoch program's.
//!
//! The proofs are `<proofs>/tx-<i>-<private|public>.proof`, `i` the transaction's index in the
//! epoch (as `dump-kernel-pis` names its kernel public inputs). With `--expected-output`, the
//! program runs natively, verifying every proof against `<bytecode>/{private,public}.bin`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, anyhow};
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use aztec_epoch::input::{FrameReader, Input};
use aztec_epoch_leanvm::{LeanVmEpoch, LeanVmVerifier};
use clap::Parser;
use input_builder_common::{OutputArgs, run};
use leanvm_epoch_input_builder::{
    fields_bytes, frames_bytes, kernel_public_inputs, kind_name, read_frames, transcode,
};

#[derive(Parser)]
#[command(
    name = "leanvm-epoch-input-builder",
    about = "Makes the input of the leanvm-epoch guest program from a chonk-epoch input and leanVM proofs"
)]
struct Cli {
    /// The epoch's chonk-epoch input.
    #[arg(long)]
    chonk_input: PathBuf,
    /// The directory of the transactions' leanVM proofs, `tx-<i>-<kind>.proof`.
    #[arg(long)]
    proofs: PathBuf,
    /// The directory of the client programs' bytecodes, `{private,public}.bin`, for
    /// `--expected-output`'s native run.
    #[arg(long)]
    bytecode: Option<PathBuf>,
    #[command(flatten)]
    output: OutputArgs,
}

fn main() -> ExitCode {
    run(|| {
        let cli = Cli::parse();
        let frames = read_frames(&cli.chonk_input)?;
        let input = Input::from_frames(&frames, 2).map_err(|e| anyhow!("{e:?}"))?;
        let kernels = kernel_public_inputs(&input)?;
        let leanvm = transcode(
            &input,
            &kernels,
            |i, tx| {
                let path = cli.proofs.join(format!("tx-{i}-{}.proof", kind_name(tx.kind)));
                let proof = std::fs::read(&path)
                    .with_context(|| format!("cannot read {}", path.display()))?;
                Ok([fields_bytes(&tx.public_inputs), proof])
            },
            Vec::new(),
        )?;
        let frames = leanvm.to_frames().map_err(|e| anyhow!("{e:?}"))?;
        let bytes = frames_bytes(&frames);
        let refs: Vec<&[u8]> = bytes.iter().map(Vec::as_slice).collect();
        let name = format!("{} ({} transactions)", cli.chonk_input.display(), kernels.len());
        cli.output.write(&name, &refs, || {
            let dir = cli.bytecode.as_ref().context("--expected-output needs --bytecode")?;
            let read = |name: &str| input_builder_common::read(&dir.join(name));
            let verifier = LeanVmVerifier::from_bytes(&read("private.bin")?, &read("public.bin")?)
                .map_err(|e| anyhow!("{e:?}"))?;
            let started = Instant::now();
            let digest = aztec_epoch::run_frames(
                &mut FrameReader::new(&frames),
                &LeanVmEpoch { verifier },
                &ArkworksPairing::new(),
                &InPlace,
            )
            .map_err(|e| anyhow!("{e:?}"))?;
            eprintln!("native run: {:.2} s", started.elapsed().as_secs_f64());
            Ok(digest.to_vec())
        })
    })
}
