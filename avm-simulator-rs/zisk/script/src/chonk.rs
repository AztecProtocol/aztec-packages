//! Inputs and runs of the Chonk verifier's program (`zisk/program/src/bin/chonk.rs`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_guest::advice::InPlace;

use crate::{GuestArgs, outputs_match, parse_report, read, run, write_zisk_input};

/// A batch of Chonk proofs with their VKs, as bb writes them.
pub struct Batch {
    pub name: String,
    pub proofs: Vec<(Vec<u8>, Vec<u8>)>,
}

/// The vectors of `dirs` (each with a `vk` and a `proof`), `times` times over.
pub fn load(dirs: &[PathBuf], times: u64) -> Result<Batch> {
    let mut proofs = Vec::new();
    for _ in 0..times {
        for dir in dirs {
            proofs.push((read(&dir.join("vk"))?, read(&dir.join("proof"))?));
        }
    }
    let given: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    let name = format!("{} ({} proofs)", given.join(" "), proofs.len());
    Ok(Batch { name, proofs })
}

/// Writes the program's input: the number of proofs as 8 little-endian bytes, then for each its VK
/// and its proof.
pub fn write_input(batch: &Batch, work_dir: &Path) -> Result<PathBuf> {
    let count = (batch.proofs.len() as u64).to_le_bytes();
    let mut frames: Vec<&[u8]> = vec![&count];
    for (vk, proof) in &batch.proofs {
        frames.push(vk);
        frames.push(proof);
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
    let encoded: Vec<(&[u8], &[u8])> =
        batch.proofs.iter().map(|(vk, p)| (vk.as_slice(), p.as_slice())).collect();
    let start = Instant::now();
    let digest = avm_sim_chonk::batch::verify_encoded(&encoded, &ArkworksPairing::new(), &InPlace)
        .map_err(|e| anyhow!("the native verifier rejects the batch: {e:?}"));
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
                .find(|l| l.contains("Chonk verification failed"))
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
    println!("steps: {} ({} per proof)", report.steps, report.steps / proofs.max(1));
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
