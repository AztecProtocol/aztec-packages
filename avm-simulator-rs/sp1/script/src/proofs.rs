//! Runs of the Chonk verifier's program (`../program/src/bin/chonk.rs`).

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_guest::advice::InPlace;
use clap::Args;
use sp1_sdk::blocking::{LightProver, Prover};
use sp1_sdk::{Elf, SP1Stdin};

/// The Chonk verifier's program, as `build.rs` built it.
fn elf() -> Elf {
    Elf::Static(include_bytes!(env!("AVM_SIM_SP1_CHONK_ELF")))
}

#[derive(Args)]
pub struct ChonkArgs {
    /// Chonk proofs, each a directory with the `proof` and the hiding kernel's `vk` (as
    /// `scripts/gen_chonk_vectors.sh` writes them), verified as one batch.
    #[arg(long = "chonk", num_args = 1.., required = true)]
    dirs: Vec<PathBuf>,
    /// Verify the proofs this many times over in one run.
    #[arg(long = "repeat", default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
    times: u64,
}

/// Executes the program on the batch in SP1's executor and compares its public values with the
/// native digest. A batch the native verifier rejects must make the program fail; that is the
/// expected outcome then.
pub fn execute(args: &ChonkArgs) -> Result<bool> {
    let mut proofs = Vec::new();
    for _ in 0..args.times {
        for dir in &args.dirs {
            let read = |name: &str| {
                let path = dir.join(name);
                std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))
            };
            proofs.push((read("vk")?, read("proof")?));
        }
    }
    let given: Vec<String> = args.dirs.iter().map(|d| d.display().to_string()).collect();
    println!("input: {} ({} proofs)", given.join(" "), proofs.len());

    let encoded: Vec<(&[u8], &[u8])> =
        proofs.iter().map(|(vk, p)| (vk.as_slice(), p.as_slice())).collect();
    let start = Instant::now();
    let native = avm_sim_chonk::batch::verify_encoded(&encoded, &ArkworksPairing::new(), &InPlace);
    let native_ms = start.elapsed().as_secs_f64() * 1e3;

    let mut stdin = SP1Stdin::new();
    stdin.write_vec((proofs.len() as u64).to_le_bytes().to_vec());
    for (vk, proof) in &proofs {
        stdin.write_vec(vk.clone());
        stdin.write_vec(proof.clone());
    }
    let client = LightProver::new();
    let start = Instant::now();
    let result = client.execute(elf(), stdin).calculate_gas(true).run();
    let execute_ms = start.elapsed().as_secs_f64() * 1e3;

    let digest = match native {
        Ok(digest) => digest,
        Err(e) => {
            println!("the native verifier rejects the batch: {e:?}");
            let failed = match &result {
                Ok((_, report)) => report.exit_code != 0,
                Err(_) => true,
            };
            println!("SP1: {}", if failed { "rejected" } else { "ACCEPTED" });
            return Ok(failed);
        }
    };
    let (public_values, report) = result.map_err(|e| anyhow!("SP1 execution failed: {e}"))?;
    if report.exit_code != 0 {
        println!("SP1: the program exited with code {}", report.exit_code);
        return Ok(false);
    }
    let cycles = report.total_instruction_count();
    println!("native verifier: {native_ms:.1} ms; SP1 executor: {execute_ms:.0} ms");
    println!("cycles: {cycles} ({} per proof)", cycles / proofs.len().max(1) as u64);
    if let Some(verify) = report.cycle_tracker.get("verify") {
        println!("cycles in verification: {verify}");
    }
    let syscalls: Vec<String> = report
        .syscall_counts
        .iter()
        .filter(|(_, count)| **count > 0)
        .map(|(code, count)| format!("{code:?} {count}"))
        .collect();
    println!("precompile calls: {}", syscalls.join(", "));
    if let Some(gas) = report.gas() {
        println!("SP1 gas: {gas}");
    }
    let matched = public_values.as_slice() == digest.as_slice();
    if matched {
        println!("public values: equal to the native digest");
    } else {
        println!("public values: DIFFER from the native digest");
    }
    Ok(matched)
}
