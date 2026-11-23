//! `aztec-sp1`: the host tool of the guest programs in `sp1/program`. It runs a guest in SP1,
//! measures its cost and checks that the public values it commits equal those of the same program
//! run natively: for the AVM simulator's guest the output's summary, or the whole output with the
//! `full-output` feature, for the other programs a digest of their results (see `proofs`).

mod proofs;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use avm_guest::GuestInput;
use avm_guest::advice::InPlace;
use aztec_core::types::TxSimulationResult;
use clap::{Args, Parser, Subcommand};
use sp1_sdk::blocking::{LightProver, ProveRequest, Prover, ProverClient};
use sp1_sdk::{Elf, ExecutionReport, HashableKey, ProvingKey, SP1Proof, SP1ProofMode, SP1Stdin};

/// The guest's stages, as named by its cycle-tracker lines, in the order it runs them.
const STAGES: [&str; 4] = ["decode", "simulate", "encode", "commit"];

/// The guest, as `build.rs` built it for this build's features.
fn elf() -> Elf {
    Elf::Static(include_bytes!(env!("AZTEC_SP1_ELF")))
}

#[derive(Parser)]
#[command(name = "aztec-sp1", about = "Executes and proves aztec-rs guest programs in SP1")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Executes the guest in SP1's executor (no proof) and compares its public values with the
    /// native guest's.
    Execute(ExecuteArgs),
    /// Executes every input of a directory (`*.bin`, except `*.cpp_result.bin`) as `execute`
    /// does, and writes one CSV row per input.
    Corpus(CorpusArgs),
    /// Proves the guest on an input with the prover `SP1_PROVER` selects (`cpu` by default),
    /// verifies the proof and compares its public values with the native guest's.
    Prove(ProveArgs),
    /// Prints the verification key hash of the embedded guest.
    Vkey,
    /// Executes the Chonk verifier's program on Chonk proofs in SP1's executor (no proof) and
    /// compares its public values with a native run's digest.
    ChonkExecute(proofs::ChonkArgs),
    /// Executes the Keccak UltraHonk verifier's program on rollup proofs in SP1's executor (no
    /// proof) and compares its public values with a native run's digest.
    HonkExecute(proofs::HonkArgs),
    /// Executes the honk-epoch program on an epoch fixture in SP1's executor (no proof) and
    /// compares its public values with a native run's digest.
    HonkEpochExecute(proofs::EpochArgs),
    /// Prints the honk-epoch program's verification key hash and the public values it commits on
    /// an epoch fixture (an execution, no proof), as SP1's verifier contract takes them.
    HonkEpochVkey(proofs::EpochVkeyArgs),
    /// Proves the honk-epoch program on an epoch fixture with the prover `SP1_PROVER` selects
    /// (`cpu` by default, `cuda` with the `cuda` feature), verifies the proof and compares its
    /// public values with a native run's digest.
    HonkEpochProve(proofs::EpochProveArgs),
    /// Executes the IPA check's program on the IPA claims of tx base proofs in SP1's executor (no
    /// proof) and compares its public values with a native run's digest.
    IpaExecute(proofs::IpaArgs),
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct InputArgs {
    /// msgpack AvmProvingInputs, the input file of `bb avm_simulate`.
    #[arg(long = "avm-inputs")]
    avm_inputs: Option<PathBuf>,
    /// Encoded GuestInput, as `aztec-rs guest-input` writes it.
    #[arg(long = "guest-input")]
    guest_input: Option<PathBuf>,
}

#[derive(Args)]
struct ExecuteArgs {
    #[command(flatten)]
    input: InputArgs,
}

#[derive(Args)]
struct CorpusArgs {
    /// Directory of msgpack AvmProvingInputs, as `scripts/gen_corpus.sh` writes them.
    dir: PathBuf,
    /// Where to write the CSV; standard output by default.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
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
    input: InputArgs,
    #[arg(long, value_enum, default_value = "core")]
    mode: Mode,
    /// Where to save the proof with its public values.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
}

const CSV_HEADER: &str = "input,guest_input_bytes,public_values_bytes,revert_code,avm_instructions,\
l2_gas_used,cycles,cycles_per_avm_instruction,cycles_per_l2_gas,cycles_decode,cycles_simulate,\
cycles_encode,cycles_commit,precompile_calls,sp1_gas,execute_ms";

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

/// Reads msgpack AvmProvingInputs as a guest input with the recorded prover id, which records
/// the DB answers by simulating the transaction natively.
fn load_avm_inputs(path: &Path) -> Result<GuestInput<'static>> {
    let inputs = aztec_wire::decode_avm_proving_inputs(&read(path)?)
        .with_context(|| format!("cannot decode {}", path.display()))?;
    GuestInput::from_proving_inputs(inputs, None, false)
        .map_err(|e| anyhow!("cannot build the guest input of {}: {e:?}", path.display()))
}

fn load_input(args: &InputArgs) -> Result<(PathBuf, GuestInput<'static>)> {
    match (&args.avm_inputs, &args.guest_input) {
        (Some(path), _) => Ok((path.clone(), load_avm_inputs(path)?)),
        (None, Some(path)) => {
            let words = avm_guest::codec::from_bytes(&read(path)?)
                .map_err(|e| anyhow!("cannot decode {}: {e:?}", path.display()))?;
            let input = avm_guest::decode_input(&words)
                .map_err(|e| anyhow!("cannot decode {}: {e:?}", path.display()))?;
            Ok((path.clone(), input.into_owned()))
        }
        (None, None) => bail!("no input given"),
    }
}

/// What the guest commits as public values: its output's summary, or with `full-output` the whole
/// encoded output.
const PUBLIC_VALUES: &str = if cfg!(feature = "full-output") { "output" } else { "summary" };

/// The public values the guest commits for the encoded input `bytes`, from a native run.
fn native_public_values(bytes: &[u8]) -> Result<Vec<u8>> {
    let words = avm_guest::codec::from_bytes(bytes)
        .map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    let input =
        avm_guest::decode_input(&words).map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    let output =
        avm_guest::simulate(&input).map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    if cfg!(feature = "full-output") {
        avm_guest::encode_output(&output).map_err(|e| anyhow!("the native guest failed: {e:?}"))
    } else {
        Ok(avm_guest::summarize_output(&output).to_vec())
    }
}

/// One execution of the guest in SP1, with the native run it is compared with.
struct Execution {
    guest_input_bytes: usize,
    public_values_bytes: usize,
    /// The simulation result of the native run, for the instruction count and the gas used.
    native: TxSimulationResult,
    native_ms: f64,
    report: ExecutionReport,
    execute_ms: f64,
    /// Whether the committed public values equal the native guest's byte for byte.
    public_values_match: bool,
}

impl Execution {
    fn cycles(&self) -> u64 {
        self.report.total_instruction_count()
    }

    /// Public L2 gas: setup, app logic and teardown, as used rather than as billed.
    fn l2_gas_used(&self) -> u32 {
        self.native.gas_used.public_gas.l2_gas
    }

    fn stage_cycles(&self, stage: &str) -> Option<u64> {
        self.report.cycle_tracker.get(stage).copied()
    }

    /// Precompile calls by kind. SP1 6.10 counts only syscalls that have their own chip, so the
    /// guest's input, output and halt calls are not included.
    fn nonzero_syscalls(&self) -> Vec<(String, u64)> {
        self.report
            .syscall_counts
            .iter()
            .filter(|(_, count)| **count > 0)
            .map(|(code, count)| (format!("{code:?}"), *count))
            .collect()
    }
}

fn ratio(numerator: u64, denominator: u64) -> f64 {
    if denominator == 0 { 0.0 } else { numerator as f64 / denominator as f64 }
}

fn execute_input(client: &impl Prover, input: &GuestInput<'_>) -> Result<Execution> {
    let bytes =
        avm_guest::encode_input(input).map_err(|e| anyhow!("cannot encode the input: {e:?}"))?;

    let start = Instant::now();
    let native_values = native_public_values(&bytes)?;
    let native_ms = start.elapsed().as_secs_f64() * 1e3;
    let native = avm_guest::simulate_transaction(input, &InPlace)
        .map_err(|e| anyhow!("the native simulation failed: {e:?}"))?;

    let mut stdin = SP1Stdin::new();
    stdin.write_vec(bytes.clone());
    let start = Instant::now();
    let (public_values, report) = client
        .execute(elf(), stdin)
        .calculate_gas(true)
        .run()
        .map_err(|e| anyhow!("SP1 execution failed: {e}"))?;
    let execute_ms = start.elapsed().as_secs_f64() * 1e3;
    if report.exit_code != 0 {
        bail!("the guest exited with code {}", report.exit_code);
    }

    Ok(Execution {
        guest_input_bytes: bytes.len(),
        public_values_bytes: native_values.len(),
        native,
        native_ms,
        public_values_match: public_values.as_slice() == native_values.as_slice(),
        report,
        execute_ms,
    })
}

fn print_execution(name: &Path, e: &Execution) {
    let cycles = e.cycles();
    println!("input: {}", name.display());
    println!(
        "guest input {} bytes, public values ({PUBLIC_VALUES}) {} bytes",
        e.guest_input_bytes, e.public_values_bytes
    );
    println!(
        "revert code {:?}, {} AVM instructions, {} public L2 gas",
        e.native.revert_code,
        e.native.instructions_executed,
        e.l2_gas_used()
    );
    println!("native guest: {:.1} ms; SP1 execution: {:.1} ms", e.native_ms, e.execute_ms);
    println!("cycles: {cycles}");
    let mut staged = 0;
    for stage in STAGES {
        match e.stage_cycles(stage) {
            Some(c) => {
                staged += c;
                println!("  {stage:<9} {c:>14}  {:5.1}%", 100.0 * ratio(c, cycles));
            }
            None => println!("  {stage:<9} {:>14}", "-"),
        }
    }
    if staged > 0 {
        let other = cycles.saturating_sub(staged);
        println!("  {:<9} {other:>14}  {:5.1}%", "other", 100.0 * ratio(other, cycles));
    } else {
        println!("  (no stage breakdown: build with the `profiling` feature)");
    }
    println!(
        "cycles per AVM instruction: {:.1}; cycles per L2 gas: {:.2}",
        ratio(cycles, e.native.instructions_executed),
        ratio(cycles, u64::from(e.l2_gas_used()))
    );
    let syscalls: Vec<String> =
        e.nonzero_syscalls().iter().map(|(code, n)| format!("{code} {n}")).collect();
    println!("precompile calls: {} ({})", e.report.total_syscall_count(), syscalls.join(", "));
    match e.report.gas() {
        Some(gas) => println!("SP1 gas: {gas}"),
        None => println!("SP1 gas: -"),
    }
    if e.public_values_match {
        println!("public values: equal to the native guest's {PUBLIC_VALUES}");
    } else {
        println!("public values: DIFFER from the native guest's {PUBLIC_VALUES}");
    }
}

fn csv_row(name: &str, e: &Execution) -> String {
    let cycles = e.cycles();
    let optional = |v: Option<u64>| v.map(|v| v.to_string()).unwrap_or_default();
    let stages: Vec<String> = STAGES.iter().map(|s| optional(e.stage_cycles(s))).collect();
    format!(
        "{name},{},{},{},{},{},{cycles},{:.2},{:.3},{},{},{},{:.1}",
        e.guest_input_bytes,
        e.public_values_bytes,
        e.native.revert_code as u8,
        e.native.instructions_executed,
        e.l2_gas_used(),
        ratio(cycles, e.native.instructions_executed),
        ratio(cycles, u64::from(e.l2_gas_used())),
        stages.join(","),
        e.report.total_syscall_count(),
        optional(e.report.gas()),
        e.execute_ms,
    )
}

/// The inputs of a corpus directory, sorted by name.
fn corpus_inputs(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut inputs = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".bin") && !name.ends_with(".cpp_result.bin") {
            inputs.push(path);
        }
    }
    inputs.sort();
    Ok(inputs)
}

fn corpus(args: &CorpusArgs) -> Result<bool> {
    let inputs = corpus_inputs(&args.dir)?;
    if inputs.is_empty() {
        bail!("no inputs in {}", args.dir.display());
    }
    let client = LightProver::new();
    let mut rows = vec![CSV_HEADER.to_string()];
    let mut failures = Vec::new();
    let mut executions = Vec::new();
    for (i, path) in inputs.iter().enumerate() {
        let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let outcome = load_avm_inputs(path).and_then(|input| execute_input(&client, &input));
        match outcome {
            Ok(e) => {
                eprintln!(
                    "[{}/{}] {name}: {} cycles, {} AVM instructions, {:.1} ms{}",
                    i + 1,
                    inputs.len(),
                    e.cycles(),
                    e.native.instructions_executed,
                    e.execute_ms,
                    if e.public_values_match { "" } else { ", public values DIFFER" }
                );
                if !e.public_values_match {
                    failures.push(format!("{name}: public values differ from the native guest's"));
                }
                rows.push(csv_row(&name, &e));
                executions.push(e);
            }
            Err(err) => {
                eprintln!("[{}/{}] {name}: FAILED: {err:#}", i + 1, inputs.len());
                failures.push(format!("{name}: {err:#}"));
            }
        }
    }

    let csv = rows.join("\n") + "\n";
    match &args.output {
        Some(path) => {
            std::fs::write(path, csv).with_context(|| format!("cannot write {}", path.display()))?
        }
        None => print!("{csv}"),
    }

    let total_cycles: u64 = executions.iter().map(Execution::cycles).sum();
    let total_instructions: u64 = executions.iter().map(|e| e.native.instructions_executed).sum();
    let total_gas: u64 = executions.iter().map(|e| u64::from(e.l2_gas_used())).sum();
    let total_ms: f64 = executions.iter().map(|e| e.execute_ms).sum();
    eprintln!(
        "{} inputs, {} executed, {} failed; {total_cycles} cycles for {total_instructions} AVM \
         instructions ({:.1} per instruction, {:.2} per L2 gas); {:.1} s of SP1 execution",
        inputs.len(),
        executions.len(),
        failures.len(),
        ratio(total_cycles, total_instructions),
        ratio(total_cycles, total_gas),
        total_ms / 1e3,
    );
    for failure in &failures {
        eprintln!("  {failure}");
    }
    Ok(failures.is_empty())
}

fn print_context() {
    let parallelism = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    eprintln!(
        "aztec-sp1: available parallelism {parallelism}, allocator {}, profiling {}, cuda {}, \
         public values {PUBLIC_VALUES}",
        if cfg!(feature = "bump") { "bump" } else { "default" },
        if cfg!(feature = "profiling") { "on" } else { "off" },
        if cfg!(feature = "cuda") { "on" } else { "off" },
    );
}

fn execute(args: &ExecuteArgs) -> Result<bool> {
    let (path, input) = load_input(&args.input)?;
    let client = LightProver::new();
    let execution = execute_input(&client, &input)?;
    print_execution(&path, &execution);
    Ok(execution.public_values_match)
}

fn prove(args: &ProveArgs) -> Result<bool> {
    let (path, input) = load_input(&args.input)?;
    let bytes =
        avm_guest::encode_input(&input).map_err(|e| anyhow!("cannot encode the input: {e:?}"))?;
    let native_values = native_public_values(&bytes)?;
    println!("input: {} ({} bytes as a guest input)", path.display(), bytes.len());
    let mut stdin = SP1Stdin::new();
    stdin.write_vec(bytes);
    let what = format!("guest's {PUBLIC_VALUES}");
    prove_elf(elf(), stdin, &native_values, args.mode, args.output.as_deref(), &what)
}

/// Proves `elf` on `stdin` with the prover `SP1_PROVER` selects, verifies the proof, prints the
/// time of each step and the proof's size, and saves it to `output`. Returns whether its public
/// values are `expected`, the native run's `what`.
fn prove_elf(
    elf: Elf,
    stdin: SP1Stdin,
    expected: &[u8],
    mode: Mode,
    output: Option<&Path>,
    what: &str,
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

    let public_values = proof.public_values.as_slice();
    if public_values == expected {
        println!("public values: {} bytes, equal to the native {what}", public_values.len());
        Ok(true)
    } else {
        println!("public values: DIFFER from the native {what}");
        Ok(false)
    }
}

fn vkey() -> Result<bool> {
    let client = ProverClient::from_env();
    let pk = client.setup(elf()).map_err(|e| anyhow!("setup failed: {e}"))?;
    println!("{}", pk.verifying_key().bytes32());
    Ok(true)
}

fn main() -> ExitCode {
    // SP1's logs, off unless RUST_LOG is set (for example RUST_LOG=info).
    sp1_sdk::utils::setup_logger();
    let cli = Cli::parse();
    print_context();
    let outcome = match &cli.command {
        Command::Execute(args) => execute(args),
        Command::Corpus(args) => corpus(args),
        Command::Prove(args) => prove(args),
        Command::Vkey => vkey(),
        Command::ChonkExecute(args) => proofs::execute_chonk(args),
        Command::HonkExecute(args) => proofs::execute_honk(args),
        Command::HonkEpochExecute(args) => proofs::execute_epoch(args),
        Command::HonkEpochVkey(args) => proofs::vkey_epoch(args),
        Command::HonkEpochProve(args) => proofs::prove_epoch(args),
        Command::IpaExecute(args) => proofs::execute_ipa(args),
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
