//! Runs of the proof verifiers' programs: the Chonk verifier's (`../program/src/bin/chonk.rs`) and
//! the Keccak UltraHonk verifier's (`../program/src/bin/honk.rs`).

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, anyhow};
use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_guest::advice::InPlace;
use clap::Args;
use sp1_sdk::blocking::{LightProver, Prover};
use sp1_sdk::{Elf, SP1Stdin};

/// The verifier a batch is for.
#[derive(Clone, Copy)]
pub enum Verifier {
    Chonk,
    Honk,
}

impl Verifier {
    /// The verifier's program, as `build.rs` built it.
    fn elf(self) -> Elf {
        match self {
            Verifier::Chonk => Elf::Static(include_bytes!(env!("AVM_SIM_SP1_CHONK_ELF"))),
            Verifier::Honk => Elf::Static(include_bytes!(env!("AVM_SIM_SP1_HONK_ELF"))),
        }
    }

    /// The files of a proof's directory, in the order the program reads them.
    fn files(self) -> &'static [&'static str] {
        match self {
            Verifier::Chonk => &["vk", "proof"],
            Verifier::Honk => &["vk", "public_inputs", "proof"],
        }
    }

    /// The native verifier's digest of the batch, each proof's files in [`Verifier::files`] order.
    fn native_digest(self, proofs: &[Vec<Vec<u8>>]) -> Result<[u8; 32], String> {
        let pairing = ArkworksPairing::new();
        let digest = match self {
            Verifier::Chonk => {
                let encoded: Vec<(&[u8], &[u8])> =
                    proofs.iter().map(|f| (f[0].as_slice(), f[1].as_slice())).collect();
                avm_sim_chonk::batch::verify_encoded(&encoded, &pairing, &InPlace)
            }
            Verifier::Honk => {
                let encoded: Vec<(&[u8], &[u8], &[u8])> = proofs
                    .iter()
                    .map(|f| (f[0].as_slice(), f[1].as_slice(), f[2].as_slice()))
                    .collect();
                avm_sim_honk::batch::verify_encoded(&encoded, &pairing, &InPlace)
            }
        };
        digest.map_err(|e| format!("{e:?}"))
    }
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

#[derive(Args)]
pub struct HonkArgs {
    /// Keccak UltraHonk rollup proofs, each a directory with the `proof`, `public_inputs` and `vk`
    /// (as `scripts/gen_honk_vectors.sh` writes them), verified as one batch.
    #[arg(long = "honk", num_args = 1.., required = true)]
    dirs: Vec<PathBuf>,
    /// Verify the proofs this many times over in one run.
    #[arg(long = "repeat", default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
    times: u64,
}

pub fn execute_chonk(args: &ChonkArgs) -> Result<bool> {
    execute(Verifier::Chonk, &args.dirs, args.times)
}

pub fn execute_honk(args: &HonkArgs) -> Result<bool> {
    execute(Verifier::Honk, &args.dirs, args.times)
}

/// Executes the verifier's program on the batch of `dirs` (`times` times over) in SP1's executor
/// and compares its public values with the native digest. A batch the native verifier rejects must
/// make the program fail; that is the expected outcome then.
fn execute(verifier: Verifier, dirs: &[PathBuf], times: u64) -> Result<bool> {
    let mut proofs = Vec::new();
    for _ in 0..times {
        for dir in dirs {
            let read = |name: &&str| {
                let path = dir.join(name);
                std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))
            };
            proofs.push(verifier.files().iter().map(read).collect::<Result<Vec<_>>>()?);
        }
    }
    let given: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    println!("input: {} ({} proofs)", given.join(" "), proofs.len());

    let start = Instant::now();
    let native = verifier.native_digest(&proofs);
    let native_ms = start.elapsed().as_secs_f64() * 1e3;

    let mut stdin = SP1Stdin::new();
    stdin.write_vec((proofs.len() as u64).to_le_bytes().to_vec());
    for files in &proofs {
        for file in files {
            stdin.write_vec(file.clone());
        }
    }
    let client = LightProver::new();
    let start = Instant::now();
    let result = client.execute(verifier.elf(), stdin).calculate_gas(true).run();
    let execute_ms = start.elapsed().as_secs_f64() * 1e3;

    let digest = match native {
        Ok(digest) => digest,
        Err(e) => {
            println!("the native verifier rejects the batch: {e}");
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
