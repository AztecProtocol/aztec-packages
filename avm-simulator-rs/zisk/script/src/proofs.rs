//! Inputs and runs of the programs that commit a digest: the Chonk verifier's
//! (`zisk/program/src/bin/chonk.rs`), the Keccak UltraHonk verifier's (`.../honk.rs`), the epoch
//! program (`.../epoch.rs`) and the IPA check's (`.../ipa.rs`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_epoch::input::{EpochInput, Frame, FrameReader};
use avm_sim_guest::advice::InPlace;

use crate::{GuestArgs, InputArgs, outputs_match, parse_report, read, run, write_zisk_input};

/// The program a batch is for.
#[derive(Clone, Copy)]
pub enum Verifier {
    Chonk,
    Honk,
    Epoch,
    Ipa,
}

impl Verifier {
    /// The files of a proof's directory, in the order the program reads them.
    fn files(self) -> &'static [&'static str] {
        match self {
            Verifier::Chonk => &["vk", "proof"],
            Verifier::Honk => &["vk", "public_inputs", "proof"],
            Verifier::Epoch => &[],
            // The tx base proof, from which `load` extracts the claim and the IPA proof.
            Verifier::Ipa => &["proof"],
        }
    }

    /// The start of the program's panic message on a rejected proof.
    fn rejection(self) -> &'static str {
        match self {
            Verifier::Chonk => "Chonk verification failed",
            Verifier::Honk => "Honk verification failed",
            Verifier::Epoch => "epoch program failed",
            Verifier::Ipa => "IPA verification failed",
        }
    }

    /// What the batch's items are.
    fn unit(self) -> &'static str {
        match self {
            Verifier::Chonk | Verifier::Honk => "proof",
            Verifier::Epoch => "transaction",
            Verifier::Ipa => "claim",
        }
    }
}

/// A batch of proofs with their VKs (and public inputs), as bb writes them, or an epoch.
pub struct Batch {
    pub verifier: Verifier,
    pub name: String,
    /// Each proof's files, in [`Verifier::files`] order; for an epoch, its transactions' count.
    pub proofs: Vec<Vec<Vec<u8>>>,
    /// An epoch's input.
    pub epoch: Vec<Frame>,
}

/// The batch of `--chonk`, `--honk`, `--epoch` or `--ipa`, if one is given.
pub fn from_args(input: &InputArgs) -> Result<Option<Batch>> {
    if !input.chonk.is_empty() {
        load(Verifier::Chonk, &input.chonk).map(Some)
    } else if !input.honk.is_empty() {
        load(Verifier::Honk, &input.honk).map(Some)
    } else if let Some(fixture) = &input.epoch {
        load_epoch(fixture).map(Some)
    } else if !input.ipa.is_empty() {
        load(Verifier::Ipa, &input.ipa).map(Some)
    } else {
        Ok(None)
    }
}

/// The epoch of the fixture directory `fixture`.
pub fn load_epoch(fixture: &Path) -> Result<Batch> {
    let epoch = avm_sim_epoch::fixture::load(fixture).map_err(|e| anyhow!(e))?;
    let input = EpochInput::read(&mut FrameReader::new(&epoch))
        .map_err(|e| anyhow!("bad epoch input: {e:?}"))?;
    let txs = input.txs.len();
    let name = format!("{} ({txs} transactions)", fixture.display());
    Ok(Batch { verifier: Verifier::Epoch, name, proofs: vec![Vec::new(); txs], epoch })
}

/// The vectors of `dirs`, each with the verifier's files; for the IPA check, each with its tx base
/// proof's claim and IPA proof, as the program reads them.
pub fn load(verifier: Verifier, dirs: &[PathBuf]) -> Result<Batch> {
    let proofs = dirs
        .iter()
        .map(|dir| {
            let files = verifier.files().iter().map(|f| read(&dir.join(f)));
            match verifier {
                Verifier::Ipa => files
                    .map(|proof| {
                        avm_sim_ipa::encode_tx_base_proof(&proof?)
                            .map_err(|e| anyhow!("{}: {e:?}", dir.display()))
                    })
                    .collect(),
                _ => files.collect(),
            }
        })
        .collect::<Result<Vec<Vec<_>>>>()?;
    let given: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    let name = format!("{} ({} proofs)", given.join(" "), proofs.len());
    Ok(Batch { verifier, name, proofs, epoch: Vec::new() })
}

/// Writes the program's input: the number of proofs as 8 little-endian bytes, then each proof's
/// files; or an epoch's frames.
pub fn write_input(batch: &Batch, work_dir: &Path) -> Result<PathBuf> {
    let count = (batch.proofs.len() as u64).to_le_bytes();
    let epoch: Vec<Vec<u8>> = batch.epoch.iter().map(Frame::to_bytes).collect();
    let mut frames: Vec<&[u8]> = Vec::new();
    if let Verifier::Epoch = batch.verifier {
        frames.extend(epoch.iter().map(Vec::as_slice));
    } else {
        frames.push(&count);
        for files in &batch.proofs {
            frames.extend(files.iter().map(Vec::as_slice));
        }
    }
    std::fs::create_dir_all(work_dir)
        .with_context(|| format!("cannot create {}", work_dir.display()))?;
    let path = work_dir.join("input.bin");
    write_zisk_input(&path, &frames)?;
    Ok(path)
}

/// The digest the program commits, from a native run, or the native verifier's error; and that
/// run's time in milliseconds.
pub fn native_digest(batch: &Batch) -> (Result<[u8; 32]>, f64) {
    let pairing = ArkworksPairing::new();
    let start = Instant::now();
    let digest = match batch.verifier {
        Verifier::Chonk => {
            let encoded: Vec<(&[u8], &[u8])> =
                batch.proofs.iter().map(|f| (f[0].as_slice(), f[1].as_slice())).collect();
            avm_sim_chonk::batch::verify_encoded(&encoded, &pairing, &InPlace)
                .map_err(|e| format!("{e:?}"))
        }
        Verifier::Honk => {
            let encoded: Vec<(&[u8], &[u8], &[u8])> = batch
                .proofs
                .iter()
                .map(|f| (f[0].as_slice(), f[1].as_slice(), f[2].as_slice()))
                .collect();
            avm_sim_honk::batch::verify_encoded(&encoded, &pairing, &InPlace)
                .map_err(|e| format!("{e:?}"))
        }
        Verifier::Epoch => avm_sim_epoch::tx_base_vks()
            .and_then(|vks| {
                avm_sim_epoch::run_frames(
                    &mut FrameReader::new(&batch.epoch),
                    &vks,
                    &pairing,
                    &InPlace,
                )
            })
            .map_err(|e| format!("{e:?}")),
        Verifier::Ipa => {
            let encoded: Vec<&[u8]> = batch.proofs.iter().map(|f| f[0].as_slice()).collect();
            avm_sim_ipa::verify_encoded(&encoded, &InPlace).map_err(|e| format!("{e:?}"))
        }
    };
    let digest = digest.map_err(|e| anyhow!("the native verifier rejects the batch: {e}"));
    (digest, start.elapsed().as_secs_f64() * 1e3)
}

/// Executes the program on the batch in ziskemu, prints its cost and compares its public output
/// with the native digest; returns the input file and whether they are equal. A batch the native
/// verifier rejects must make the program fail; that is the expected outcome then.
pub fn execute(batch: &Batch, guest: &GuestArgs) -> Result<(PathBuf, bool)> {
    let input_file = write_input(batch, &guest.work_dir)?;
    let (digest, native_ms) = native_digest(batch);
    let digest = match digest {
        Ok(digest) => digest,
        Err(rejection) => {
            println!("input: {}", batch.name);
            println!("{rejection}");
            let output = Command::new("ziskemu")
                .arg("-e")
                .arg(&guest.elf)
                .arg("-i")
                .arg(&input_file)
                .output()
                .context("cannot run ziskemu")?;
            let stdout = String::from_utf8_lossy(&output.stdout);
            let panic = stdout
                .lines()
                .chain(String::from_utf8_lossy(&output.stderr).lines())
                .find(|l| l.contains(batch.verifier.rejection()))
                .map(str::to_string);
            println!(
                "ziskemu: {} ({})",
                if output.status.success() { "ACCEPTED" } else { "rejected" },
                panic.as_deref().unwrap_or("no panic message")
            );
            return Ok((input_file, !output.status.success()));
        }
    };
    let outputs_file = guest.work_dir.join("outputs.bin");
    let start = Instant::now();
    let stats = run(Command::new("ziskemu")
        .arg("-e")
        .arg(&guest.elf)
        .arg("-i")
        .arg(&input_file)
        .arg("-X")
        .arg("-o")
        .arg(&outputs_file))?;
    let wall_ms = start.elapsed().as_secs_f64() * 1e3;
    let report = parse_report(&stats)?;
    let matched = outputs_match(&read(&outputs_file)?, &digest);
    let proofs = batch.proofs.len() as u64;
    println!("input: {}", batch.name);
    println!("native verifier: {native_ms:.1} ms; ziskemu with statistics: {wall_ms:.0} ms");
    println!(
        "steps: {} ({} per {})",
        report.steps,
        report.steps / proofs.max(1),
        batch.verifier.unit()
    );
    let precompiles: Vec<String> =
        report.precompiles.iter().map(|(name, n)| format!("{name} {n}")).collect();
    println!("precompiled opcodes: {}", precompiles.join(", "));
    println!("free calls: {}", report.fcalls);
    println!("ZisK cost: {} variable, {} total", report.variable_cost, report.total_cost);
    if matched {
        println!("public output: equal to the native digest");
    } else {
        println!("public output: DIFFERS from the native digest");
    }
    if report.steps == 0 {
        bail!("no steps");
    }
    Ok((input_file, matched))
}
