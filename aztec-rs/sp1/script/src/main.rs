//! `aztec-sp1`: the driver of the guest programs in `sp1/program`. It runs a guest ELF on an input
//! file in SP1, measures its cost, proves it, and derives its key. It knows no program: the input
//! comes from the program's input builder (`input-builders/<program>-input-builder`), which can also
//! write the public values the guest must commit, and `--expected-output` then checks them.
//!
//! The input file is a ZisK input file: a list of frames, each its length as 8 little-endian bytes,
//! then its bytes, padded with zeros to a multiple of 8. The driver passes each frame to the guest
//! as one `SP1Stdin::write_vec`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand};
use sp1_sdk::blocking::{LightProver, ProveRequest, Prover, ProverClient};
use sp1_sdk::{Elf, ExecutionReport, HashableKey, ProvingKey, SP1Proof, SP1ProofMode, SP1Stdin};

#[derive(Parser)]
#[command(name = "aztec-sp1", about = "Executes and proves aztec-rs guest programs in SP1")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Executes the guest in SP1's executor (no proof) and prints its cost.
    Execute(GuestArgs),
    /// Proves the guest on its input with the prover `SP1_PROVER` selects (`cpu` by default),
    /// verifies the proof and compares its public values with the expected output.
    Prove(ProveArgs),
    /// Prints the verification key hash of the guest, the program key SP1's verifier contract
    /// takes. With `--input`, also executes the guest on it and prints, or writes as JSON, the
    /// public values it commits. No proof is made.
    Vkey(VkeyArgs),
}

#[derive(Args)]
struct GuestArgs {
    /// The guest ELF, as `sp1.sh build` builds it (`sp1.sh elf` prints its path).
    #[arg(long)]
    elf: PathBuf,
    /// The guest's input, a ZisK input file as the program's input builder writes it.
    #[arg(long)]
    input: PathBuf,
    /// The public values the guest must commit, as the input builder's `--expected-output` writes
    /// them.
    #[arg(long = "expected-output")]
    expected_output: Option<PathBuf>,
    /// Writes the public values the guest committed to this file.
    #[arg(long = "public-values")]
    public_values: Option<PathBuf>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Mode {
    /// One STARK proof per shard; its size grows with the cycle count.
    Core,
    /// The shard proofs recursively compressed into one proof of constant size.
    Compressed,
    /// The compressed proof wrapped in a PLONK proof over BN254, the proof SP1's verifier contract
    /// takes. It needs SP1's PLONK circuit artifacts (in `~/.sp1/circuits/plonk`, downloaded on
    /// first use) and gnark, which `sp1-gpu-server` links; SP1's CPU prover runs it in Docker.
    Plonk,
    /// The compressed proof wrapped in a Groth16 proof over BN254, which SP1's Groth16 verifier
    /// contract takes: a smaller proof, cheaper to verify than PLONK. It needs SP1's Groth16 circuit
    /// artifacts (in `~/.sp1/circuits/groth16`, a 6.2 GB download on first use, from a
    /// circuit-specific trusted setup) and gnark, as `plonk` does. SP1's `groth16-cuda` feature
    /// would run it on the GPU through ICICLE; the prebuilt `sp1-gpu-server` runs it on the CPU.
    Groth16,
}

#[derive(Args)]
struct ProveArgs {
    #[command(flatten)]
    guest: GuestArgs,
    #[arg(long, value_enum, default_value = "core")]
    mode: Mode,
    /// Where to save the proof with its public values.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct VkeyArgs {
    /// The guest ELF, as `sp1.sh build` builds it.
    #[arg(long)]
    elf: PathBuf,
    /// The guest's input: also executes the guest on it, and reports the public values it commits.
    #[arg(long)]
    input: Option<PathBuf>,
    /// With --input: the public values the guest must commit (see `execute --expected-output`).
    #[arg(long = "expected-output", requires = "input")]
    expected_output: Option<PathBuf>,
    /// Writes the program key and the public values, which are also the digest they are for, as
    /// JSON (needs --input).
    #[arg(short = 'o', long = "output", requires = "input")]
    output: Option<PathBuf>,
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

fn hex(bytes: &[u8]) -> String {
    let digits: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("0x{digits}")
}

/// The frames of a ZisK input file: each is its length as 8 little-endian bytes, then its bytes,
/// padded with zeros to a multiple of 8.
fn frames(file: &[u8]) -> Result<Vec<&[u8]>> {
    let mut frames = Vec::new();
    let mut rest = file;
    while !rest.is_empty() {
        let (length, tail) = rest.split_at_checked(8).context("a frame lacks its length")?;
        let length = usize::try_from(u64::from_le_bytes(length.try_into().expect("8 bytes")))?;
        let padded = length.next_multiple_of(8);
        let frame = tail.get(..length).context("a frame is cut short")?;
        rest = tail.get(padded..).context("a frame lacks its padding")?;
        frames.push(frame);
    }
    Ok(frames)
}

/// The guest's ELF, and its input as the stdin it reads.
fn load(elf: &Path, input: &Path) -> Result<(Elf, SP1Stdin, usize)> {
    let file = read(input)?;
    let mut stdin = SP1Stdin::new();
    let frames =
        frames(&file).with_context(|| format!("{} is not an input file", input.display()))?;
    for frame in &frames {
        stdin.write_vec(frame.to_vec());
    }
    Ok((Elf::from(read(elf)?), stdin, file.len()))
}

fn expected(path: &Option<PathBuf>) -> Result<Option<Vec<u8>>> {
    path.as_deref().map(read).transpose()
}

fn write_public_values(path: &Option<PathBuf>, public_values: &[u8]) -> Result<()> {
    match path {
        Some(path) => std::fs::write(path, public_values)
            .with_context(|| format!("cannot write {}", path.display())),
        None => Ok(()),
    }
}

fn print_check(public_values: &[u8], expected: &Option<Vec<u8>>) -> Option<bool> {
    let matched = expected.as_ref().map(|expected| public_values == expected.as_slice());
    match matched {
        Some(true) => {
            println!("public values: equal to the expected output ({} bytes)", public_values.len())
        }
        Some(false) => println!("public values: DIFFER from the expected output"),
        None => println!(
            "public values: {} bytes, not checked (no --expected-output)",
            public_values.len()
        ),
    }
    matched
}

fn print_context() {
    let parallelism = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    eprintln!(
        "aztec-sp1: available parallelism {parallelism}, cuda {}",
        if cfg!(feature = "cuda") { "on" } else { "off" },
    );
}

fn print_syscalls_and_gas(report: &ExecutionReport) {
    let syscalls: Vec<String> = report
        .syscall_counts
        .iter()
        .filter(|(_, count)| **count > 0)
        .map(|(code, count)| format!("{code:?} {count}"))
        .collect();
    println!("precompile calls: {} ({})", report.total_syscall_count(), syscalls.join(", "));
    match report.gas() {
        Some(gas) => println!("SP1 gas: {gas}"),
        None => println!("SP1 gas: -"),
    }
}

fn execute(args: &GuestArgs) -> Result<bool> {
    let (elf, stdin, input_bytes) = load(&args.elf, &args.input)?;
    let expected = expected(&args.expected_output)?;
    let client = LightProver::new();
    let start = Instant::now();
    let (public_values, report) = client
        .execute(elf, stdin)
        .calculate_gas(true)
        .run()
        .map_err(|e| anyhow!("SP1 execution failed: {e}"))?;
    let execute_ms = start.elapsed().as_secs_f64() * 1e3;
    if report.exit_code != 0 {
        bail!("the guest exited with code {}", report.exit_code);
    }
    println!("input: {} ({input_bytes} bytes)", args.input.display());
    println!("cycles: {}", report.total_instruction_count());
    println!("SP1 executor: {execute_ms:.0} ms");
    print_syscalls_and_gas(&report);
    write_public_values(&args.public_values, public_values.as_slice())?;
    Ok(print_check(public_values.as_slice(), &expected).unwrap_or(true))
}

fn prove(args: &ProveArgs) -> Result<bool> {
    let (elf, stdin, input_bytes) = load(&args.guest.elf, &args.guest.input)?;
    println!("input: {} ({input_bytes} bytes)", args.guest.input.display());
    let expected = expected(&args.guest.expected_output)?;
    prove_elf(elf, stdin, &expected, &args.guest.public_values, args.mode, args.output.as_deref())
}

/// Proves `elf` on `stdin` with the prover `SP1_PROVER` selects, verifies the proof, prints the
/// time of each step and the proof's size, and saves it to `output`. Returns whether its public
/// values are `expected`, if given.
fn prove_elf(
    elf: Elf,
    stdin: SP1Stdin,
    expected: &Option<Vec<u8>>,
    public_values: &Option<PathBuf>,
    mode: Mode,
    output: Option<&Path>,
) -> Result<bool> {
    // Declared first, so it drops after the proving key and the client, whose destructors spawn a
    // task: outside a Tokio runtime sp1-cuda panics there, after the proof is done.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .build()
        .context("cannot start a Tokio runtime")?;
    let _entered = runtime.enter();
    let start = Instant::now();
    let client = ProverClient::from_env();
    println!("prover creation: {:.1} s", start.elapsed().as_secs_f64());
    let start = Instant::now();
    let pk = client.setup(elf).map_err(|e| anyhow!("setup failed: {e}"))?;
    println!("setup: {:.1} s", start.elapsed().as_secs_f64());
    println!("verification key hash: {}", pk.verifying_key().bytes32());

    let mode = match mode {
        Mode::Core => SP1ProofMode::Core,
        Mode::Compressed => SP1ProofMode::Compressed,
        Mode::Plonk => SP1ProofMode::Plonk,
        Mode::Groth16 => SP1ProofMode::Groth16,
    };
    let start = Instant::now();
    let proof =
        client.prove(&pk, stdin).mode(mode).run().map_err(|e| anyhow!("proving failed: {e}"))?;
    println!("prove ({mode:?}): {:.1} s", start.elapsed().as_secs_f64());

    let start = Instant::now();
    client
        .verify(&proof, pk.verifying_key(), None)
        .map_err(|e| anyhow!("verification failed: {e}"))?;
    println!("verify: {:.3} s", start.elapsed().as_secs_f64());

    let proof_bytes = bincode::serialized_size(&proof.proof).context("proof size")?;
    match &proof.proof {
        SP1Proof::Core(shards) => {
            println!("proof: {proof_bytes} bytes, {} shards", shards.len());
        }
        _ => println!("proof: {proof_bytes} bytes"),
    }
    if let Some(output) = output {
        proof.save(output).with_context(|| format!("cannot write {}", output.display()))?;
        println!("saved to {}", output.display());
    }
    write_public_values(public_values, proof.public_values.as_slice())?;
    Ok(print_check(proof.public_values.as_slice(), expected).unwrap_or(true))
}

fn vkey(args: &VkeyArgs) -> Result<bool> {
    let elf = Elf::from(read(&args.elf)?);
    let executed = match &args.input {
        Some(input) => {
            let (_, stdin, _) = load(&args.elf, input)?;
            let (public_values, report) = LightProver::new()
                .execute(elf.clone(), stdin)
                .run()
                .map_err(|e| anyhow!("SP1 execution failed: {e}"))?;
            if report.exit_code != 0 {
                bail!("the guest exited with code {}", report.exit_code);
            }
            if print_check(public_values.as_slice(), &expected(&args.expected_output)?)
                == Some(false)
            {
                return Ok(false);
            }
            Some(public_values)
        }
        None => None,
    };

    // The key is computed by the light node and by the CPU prover, whose setup proving uses; they
    // must agree.
    let light = LightProver::new();
    let light_vkey = light.setup(elf.clone()).map_err(|e| anyhow!("setup failed: {e}"))?;
    let light_vkey = light_vkey.verifying_key().bytes32();
    let cpu = ProverClient::builder().cpu().build();
    let program_vkey = cpu.setup(elf).map_err(|e| anyhow!("setup failed: {e}"))?;
    let program_vkey = program_vkey.verifying_key().bytes32();
    if light_vkey != program_vkey {
        bail!("the light node's key {light_vkey} differs from the CPU prover's {program_vkey}");
    }
    println!("programVKey: {program_vkey}");
    let Some(public_values) = executed else {
        return Ok(true);
    };
    println!("publicValues: {}", hex(public_values.as_slice()));
    if let Some(path) = &args.output {
        let json = format!(
            "{{\n  \"digest\": \"{0}\",\n  \"programVKey\": \"{program_vkey}\",\n  \"publicValues\": \
             \"{0}\"\n}}\n",
            hex(public_values.as_slice())
        );
        std::fs::write(path, json).with_context(|| format!("cannot write {}", path.display()))?;
        println!("written to {}", path.display());
    }
    Ok(true)
}

fn main() -> ExitCode {
    // SP1's logs, off unless RUST_LOG is set (for example RUST_LOG=info).
    sp1_sdk::utils::setup_logger();
    let cli = Cli::parse();
    print_context();
    let outcome = match &cli.command {
        Command::Execute(args) => execute(args),
        Command::Prove(args) => prove(args),
        Command::Vkey(args) => vkey(args),
    };
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_read_without_their_padding() {
        let mut file = 3u64.to_le_bytes().to_vec();
        file.extend([1, 2, 3, 0, 0, 0, 0, 0]);
        file.extend(0u64.to_le_bytes());
        file.extend(8u64.to_le_bytes());
        file.extend([9; 8]);
        assert_eq!(frames(&file).unwrap(), [&[1, 2, 3][..], &[][..], &[9; 8][..]]);
    }

    #[test]
    fn a_cut_frame_is_an_error() {
        let mut file = 8u64.to_le_bytes().to_vec();
        file.extend([1, 2, 3]);
        assert!(frames(&file).is_err());
    }
}
