//! `dump-kernel-pis --input <chonk-epoch input> --out <dir> [--check]`: writes, for every
//! transaction of a chonk-epoch input in order, its kernel public inputs (each field as 32
//! big-endian bytes) to `<dir>/tx-<i>-<private|public>.bin`, and `<dir>/index.json`. With
//! `--check`, first runs the chonk-epoch program natively on the input (every proof, pairing and
//! IPA check) and prints its digest.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, anyhow};
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::advice::InPlace;
use aztec_epoch::input::Input;
use aztec_epoch_builder::file::FileFrames;
use aztec_epoch_chonk::ChonkEpoch;
use clap::Parser;
use leanvm_epoch_input_builder::{fields_bytes, kernel_public_inputs, kind_name, read_frames};

#[derive(Parser)]
struct Cli {
    /// A chonk-epoch input (`chonk-epoch-input-builder -o`).
    #[arg(long)]
    input: PathBuf,
    /// The directory to write the kernel public inputs to.
    #[arg(long)]
    out: PathBuf,
    /// Runs the chonk-epoch program natively on the input first.
    #[arg(long)]
    check: bool,
}

fn main() -> ExitCode {
    input_builder_common::run(|| {
        let cli = Cli::parse();
        let frames = read_frames(&cli.input)?;
        let input = Input::from_frames(&frames, 2).map_err(|e| anyhow!("{e:?}"))?;
        if cli.check {
            let started = Instant::now();
            let route = ChonkEpoch::compiled_in().map_err(|e| anyhow!("{e:?}"))?;
            let file = FileFrames::read(&cli.input).map_err(|e| anyhow!(e))?;
            let outcome = aztec_epoch::run_frames_outcome(
                &mut file.reader(),
                &route,
                &ArkworksPairing::new(),
                &InPlace,
            )
            .map_err(|e| anyhow!("the chonk-epoch program rejects the input: {e:?}"))?;
            println!(
                "chonk-epoch digest {} ({} private, {} public txs) in {:.1} s",
                hex::encode(outcome.digest),
                outcome.private_txs,
                outcome.public_txs,
                started.elapsed().as_secs_f64()
            );
        }
        let txs = kernel_public_inputs(&input)?;
        std::fs::create_dir_all(&cli.out)
            .with_context(|| format!("cannot create {}", cli.out.display()))?;
        let mut index = Vec::new();
        for (i, tx) in txs.iter().enumerate() {
            let name = format!("tx-{i}-{}.bin", kind_name(tx.kind));
            std::fs::write(cli.out.join(&name), fields_bytes(&tx.public_inputs))?;
            index.push(serde_json::json!({
                "index": i,
                "file": name,
                "kind": kind_name(tx.kind),
                "kind_byte": tx.kind as u8,
                "block_number": tx.block_number,
                "n_fields": tx.public_inputs.len(),
                "tx_hash": hex::encode(tx.tx_hash.to_be_bytes()),
            }));
        }
        let index = serde_json::json!({
            "source": cli.input.display().to_string(),
            "encoding": "each field 32 bytes big-endian (canonical BN254 Fr), concatenated",
            "kinds": {"private": {"kind_byte": 0, "n_fields": aztec_epoch::kernel::TxKind::Private.kernel_length()},
                      "public": {"kind_byte": 1, "n_fields": aztec_epoch::kernel::TxKind::Public.kernel_length()}},
            "txs": index,
        });
        std::fs::write(cli.out.join("index.json"), serde_json::to_string_pretty(&index)?)?;
        println!("{} transactions' kernel public inputs in {}", txs.len(), cli.out.display());
        Ok(())
    })
}
