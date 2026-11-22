//! Runs of the programs that commit a digest: the Chonk verifier's (`../program/src/bin/chonk.rs`),
//! the Keccak UltraHonk verifier's (`../program/src/bin/honk.rs`), the honk-epoch program
//! (`../program/src/bin/honk-epoch.rs`) and the IPA check's (`../program/src/bin/ipa.rs`). The
//! chonk-epoch program is ZisK's only, for now.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use avm_sim_chonk::host::ArkworksPairing;
use avm_sim_epoch::input::{EpochInput, FrameReader};
use avm_sim_epoch_honk::HonkEpoch;
use avm_sim_guest::advice::InPlace;
use clap::Args;
use sp1_sdk::blocking::{LightProver, Prover, ProverClient};
use sp1_sdk::{Elf, ExecutionReport, HashableKey, ProvingKey, SP1Stdin};

use crate::{Mode, prove_elf};

/// The verifier a batch is for.
#[derive(Clone, Copy)]
pub enum Verifier {
    Chonk,
    Honk,
    Ipa,
}

impl Verifier {
    /// The verifier's program, as `build.rs` built it.
    fn elf(self) -> Elf {
        match self {
            Verifier::Chonk => Elf::Static(include_bytes!(env!("AVM_SIM_SP1_CHONK_ELF"))),
            Verifier::Honk => Elf::Static(include_bytes!(env!("AVM_SIM_SP1_HONK_ELF"))),
            Verifier::Ipa => Elf::Static(include_bytes!(env!("AVM_SIM_SP1_IPA_ELF"))),
        }
    }

    /// The files of a proof's directory, in the order the program reads them.
    fn files(self) -> &'static [&'static str] {
        match self {
            Verifier::Chonk => &["vk", "proof"],
            Verifier::Honk => &["vk", "public_inputs", "proof"],
            // The tx base proof, from which `execute` extracts the claim and the IPA proof.
            Verifier::Ipa => &["proof"],
        }
    }

    /// The native verifier's digest of the batch, each proof's files in [`Verifier::files`] order.
    fn native_digest(self, proofs: &[Vec<Vec<u8>>]) -> Result<[u8; 32], String> {
        let pairing = ArkworksPairing::new();
        let digest = match self {
            Verifier::Ipa => {
                let encoded: Vec<&[u8]> = proofs.iter().map(|f| f[0].as_slice()).collect();
                avm_sim_ipa::verify_encoded(&encoded, &InPlace)
            }
            Verifier::Chonk => {
                let encoded: Vec<(&[u8], &[u8])> =
                    proofs.iter().map(|f| (f[0].as_slice(), f[1].as_slice())).collect();
                let oracle = avm_sim_chonk::PROGRAM_ORACLE;
                avm_sim_chonk::batch::verify_encoded(&encoded, oracle, &pairing, &InPlace)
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
}

#[derive(Args)]
pub struct HonkArgs {
    /// Keccak UltraHonk rollup proofs, each a directory with the `proof`, `public_inputs` and `vk`
    /// (as `scripts/gen_honk_vectors.sh` writes them), verified as one batch.
    #[arg(long = "honk", num_args = 1.., required = true)]
    dirs: Vec<PathBuf>,
}

#[derive(Args)]
pub struct IpaArgs {
    /// Tx base proofs, each a directory with the `proof` (as for --honk), whose IPA claims and IPA
    /// proofs are checked: one alone, several as one batch.
    #[arg(long = "ipa", num_args = 1.., required = true)]
    dirs: Vec<PathBuf>,
}

pub fn execute_chonk(args: &ChonkArgs) -> Result<bool> {
    execute(Verifier::Chonk, &args.dirs)
}

pub fn execute_honk(args: &HonkArgs) -> Result<bool> {
    execute(Verifier::Honk, &args.dirs)
}

pub fn execute_ipa(args: &IpaArgs) -> Result<bool> {
    execute(Verifier::Ipa, &args.dirs)
}

#[derive(Args)]
pub struct EpochArgs {
    /// An epoch fixture directory, as `scripts/gen_epoch_fixture.sh` writes it.
    #[arg(long = "honk-epoch", required = true)]
    dir: PathBuf,
}

/// An epoch fixture as the honk-epoch program takes it, with the native run's result.
struct Epoch {
    /// The fixture's frames, in the order the program reads them.
    stdin: SP1Stdin,
    txs: usize,
    /// The digest the native run commits.
    digest: [u8; 32],
    native_ms: f64,
}

/// Loads the epoch fixture of `dir` and runs the honk-epoch program on it natively.
fn load_epoch(dir: &Path) -> Result<Epoch> {
    let frames = avm_sim_epoch_honk::fixture::load(dir).map_err(|e| anyhow!(e))?;
    let txs = EpochInput::<HonkEpoch>::read(&mut FrameReader::new(&frames))
        .map_err(|e| anyhow!("bad epoch input: {e:?}"))?
        .txs
        .len();
    let route = HonkEpoch::compiled_in().map_err(|e| anyhow!("a tx base VK: {e:?}"))?;
    let start = Instant::now();
    let digest = avm_sim_epoch::run_frames(
        &mut FrameReader::new(&frames),
        &route,
        &ArkworksPairing::new(),
        &InPlace,
    )
    .map_err(|e| anyhow!("the native run rejects the epoch: {e:?}"))?;
    let native_ms = start.elapsed().as_secs_f64() * 1e3;
    let mut stdin = SP1Stdin::new();
    for frame in &frames {
        stdin.write_vec(frame.to_bytes());
    }
    Ok(Epoch { stdin, txs, digest, native_ms })
}

/// Executes the honk-epoch program on the fixture of `args` in SP1's executor and compares its
/// public values with the native run's digest.
pub fn execute_epoch(args: &EpochArgs) -> Result<bool> {
    let epoch = load_epoch(&args.dir)?;
    println!("input: {} ({} transactions)", args.dir.display(), epoch.txs);
    let client = LightProver::new();
    let start = Instant::now();
    let result = client.execute(epoch_elf(), epoch.stdin).calculate_gas(true).run();
    let execute_ms = start.elapsed().as_secs_f64() * 1e3;
    let (public_values, report) = result.map_err(|e| anyhow!("SP1 execution failed: {e}"))?;
    if report.exit_code != 0 {
        println!("SP1: the program exited with code {}", report.exit_code);
        return Ok(false);
    }
    let cycles = report.total_instruction_count();
    println!("native run: {:.1} ms; SP1 executor: {execute_ms:.0} ms", epoch.native_ms);
    println!("cycles: {cycles} ({} per transaction)", cycles / epoch.txs.max(1) as u64);
    for (stage, c) in &report.cycle_tracker {
        println!("  {stage}: {c} cycles");
    }
    print_syscalls_and_gas(&report);
    let matched = public_values.as_slice() == epoch.digest.as_slice();
    if matched {
        println!("public values: equal to the native digest");
    } else {
        println!("public values: DIFFER from the native digest");
    }
    Ok(matched)
}

#[derive(Args)]
pub struct EpochVkeyArgs {
    /// An epoch fixture directory, as `scripts/gen_epoch_fixture.sh` writes it.
    #[arg(long = "honk-epoch", required = true)]
    dir: PathBuf,
    /// Writes the program key, the public values and the digest they are for as JSON.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
}

fn hex(bytes: &[u8]) -> String {
    let digits: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("0x{digits}")
}

/// Prints the honk-epoch program's key as SP1's verifier contract takes it, `vk.bytes32()` of SP1's
/// setup of the program, and the public values the program commits on the fixture of `args`, from
/// an execution in SP1's executor; with `-o`, writes them as JSON. No proof is made.
pub fn vkey_epoch(args: &EpochVkeyArgs) -> Result<bool> {
    let Epoch { stdin, digest, .. } = load_epoch(&args.dir)?;
    let light = LightProver::new();
    let (public_values, report) = light
        .execute(epoch_elf(), stdin)
        .run()
        .map_err(|e| anyhow!("SP1 execution failed: {e}"))?;
    if report.exit_code != 0 {
        println!("SP1: the program exited with code {}", report.exit_code);
        return Ok(false);
    }
    if public_values.as_slice() != digest.as_slice() {
        println!("public values: DIFFER from the native digest");
        return Ok(false);
    }

    // The key is computed by the light node and by the CPU prover, whose setup proving uses; they
    // must agree.
    let light_vkey = light.setup(epoch_elf()).map_err(|e| anyhow!("setup failed: {e}"))?;
    let light_vkey = light_vkey.verifying_key().bytes32();
    let cpu = ProverClient::builder().cpu().build();
    let program_vkey = cpu.setup(epoch_elf()).map_err(|e| anyhow!("setup failed: {e}"))?;
    let program_vkey = program_vkey.verifying_key().bytes32();
    if light_vkey != program_vkey {
        bail!("the light node's key {light_vkey} differs from the CPU prover's {program_vkey}");
    }

    println!("digest: {}", hex(&digest));
    println!("programVKey: {program_vkey}");
    println!("publicValues: {}", hex(public_values.as_slice()));
    if let Some(path) = &args.output {
        let json = format!(
            "{{\n  \"digest\": \"{}\",\n  \"programVKey\": \"{program_vkey}\",\n  \"publicValues\": \
             \"{}\"\n}}\n",
            hex(&digest),
            hex(public_values.as_slice())
        );
        std::fs::write(path, json).with_context(|| format!("cannot write {}", path.display()))?;
        println!("written to {}", path.display());
    }
    Ok(true)
}

#[derive(Args)]
pub struct EpochProveArgs {
    /// An epoch fixture directory, as `scripts/gen_epoch_fixture.sh` writes it.
    #[arg(long = "honk-epoch", required = true)]
    dir: PathBuf,
    #[arg(long, value_enum, default_value = "core")]
    mode: Mode,
    /// Where to save the proof with its public values.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
}

/// Proves the honk-epoch program on the fixture of `args` with the prover `SP1_PROVER` selects,
/// verifies the proof and compares its public values with the native run's digest.
pub fn prove_epoch(args: &EpochProveArgs) -> Result<bool> {
    let epoch = load_epoch(&args.dir)?;
    println!(
        "input: {} ({} transactions); native run: {:.1} ms",
        args.dir.display(),
        epoch.txs,
        epoch.native_ms
    );
    prove_elf(epoch_elf(), epoch.stdin, &epoch.digest, args.mode, args.output.as_deref(), "digest")
}

/// The honk-epoch program, as `build.rs` built it.
fn epoch_elf() -> Elf {
    Elf::Static(include_bytes!(env!("AVM_SIM_SP1_HONK_EPOCH_ELF")))
}

/// Executes the verifier's program on the batch of `dirs` in SP1's executor and compares its public
/// values with the native digest. A batch the native verifier rejects must make the program fail;
/// that is the expected outcome then.
fn execute(verifier: Verifier, dirs: &[PathBuf]) -> Result<bool> {
    let mut proofs = Vec::new();
    for dir in dirs {
        let read = |name: &&str| {
            let path = dir.join(name);
            std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))
        };
        let files = verifier.files().iter().map(read).collect::<Result<Vec<_>>>()?;
        proofs.push(match verifier {
            // The claim and the IPA proof, as the program reads them.
            Verifier::Ipa => files
                .iter()
                .map(|proof| {
                    avm_sim_ipa::encode_tx_base_proof(proof)
                        .map_err(|e| anyhow!("{}: {e:?}", dir.display()))
                })
                .collect::<Result<Vec<_>>>()?,
            _ => files,
        });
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
    print_syscalls_and_gas(&report);
    let matched = public_values.as_slice() == digest.as_slice();
    if matched {
        println!("public values: equal to the native digest");
    } else {
        println!("public values: DIFFER from the native digest");
    }
    Ok(matched)
}

fn print_syscalls_and_gas(report: &ExecutionReport) {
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
}
