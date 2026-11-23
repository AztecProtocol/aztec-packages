//! `aztec-zisk`: the host tool of the guest programs in `zisk/program`. It makes a program's ZisK
//! input from its input files, runs the guest in ZisK, measures its cost, proves it, and checks that
//! the public outputs it commits are those of the same program run natively: for the AVM
//! simulator's guest the summary of the output (`avm_guest::summarize_output`), for the other
//! programs a digest of their results (see `proofs`).
//!
//! It drives ZisK's command-line tools, which must be on the `PATH` (`scripts/zisk.sh` puts
//! `~/.zisk/bin` there): `ziskemu` executes the guest, `cargo-zisk` and `cargo-zisk-dev` prove it.

mod keys;
mod profile;
mod proofs;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use avm_guest::GuestInput;
use avm_guest::advice::InPlace;
use avm_simulator::BatchCache;
use aztec_core::types::{AvmProvingInputs, TxSimulationResult};
use clap::{Args, Parser, Subcommand};

/// ZisK's public outputs: 64 words of 32 bits.
const PUBLIC_OUTPUT_BYTES: usize = 256;

#[derive(Parser)]
#[command(name = "aztec-zisk", about = "Executes and proves aztec-rs guest programs in ZisK")]
struct Cli {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Executes the guest in ZisK's emulator (no proof) and compares its public outputs with the
    /// native guest's summary.
    Execute(ExecuteArgs),
    /// Executes every input of a directory (`*.bin`, except `*.cpp_result.bin`) as `execute`
    /// does, and writes one CSV row per input.
    Corpus(CorpusArgs),
    /// Proves the guest on its inputs with ZisK's prover, on the CPU or with `--gpu` on the GPU,
    /// verifies the proof and compares the public outputs of an emulator run with the native
    /// guest's summary.
    Prove(ProveArgs),
    /// Executes the guest in ZisK's emulator with the count of every instruction, and prints where
    /// the steps go: by function, by part of `Machine::step` (fetch and opcodes), by source line
    /// and by inlined function. The ELF needs line tables (`zisk.sh profile` builds one).
    Profile(ProfileArgs),
    /// Prints the keys ZisK's Solidity verifier takes for the guest, without proving: its program
    /// key, from ZisK's ROM setup of the ELF, and the key of the release's final aggregation
    /// circuit, from the proving key. With --honk-epoch or --chonk-epoch, also executes that epoch
    /// program on the fixture and prints, or writes as JSON, the public values it commits, as the
    /// verifier takes them.
    Vkey(keys::VkeyArgs),
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct InputArgs {
    /// msgpack AvmProvingInputs, input files of `bb avm_simulate`; a directory stands for its
    /// inputs, as `corpus` finds them. With several, the guest simulates their transactions in
    /// order, as one batch, and commits the summary of the first.
    #[arg(long = "avm-inputs", num_args = 1..)]
    avm_inputs: Vec<PathBuf>,
    /// Encoded GuestInput, as `aztec-rs guest-input` writes it.
    #[arg(long = "guest-input")]
    guest_input: Option<PathBuf>,
    /// For the Chonk verifier's program: Chonk proofs, each a directory with the `proof` and the
    /// hiding kernel's `vk` (as `scripts/gen_chonk_vectors.sh` writes them), verified as one batch.
    #[arg(long = "chonk", num_args = 1..)]
    chonk: Vec<PathBuf>,
    /// For the Keccak UltraHonk verifier's program: rollup proofs, each a directory with the
    /// `proof`, `public_inputs` and `vk` (as `scripts/gen_honk_vectors.sh` writes them), verified
    /// as one batch.
    #[arg(long = "honk", num_args = 1..)]
    honk: Vec<PathBuf>,
    /// For the honk-epoch program: an epoch fixture directory, as `scripts/gen_epoch_fixture.sh`
    /// writes it, whose transactions have their tx base proofs.
    #[arg(long = "honk-epoch")]
    honk_epoch: Option<PathBuf>,
    /// For the chonk-epoch program: an epoch fixture directory, whose transactions have their Chonk
    /// proofs with SHA-256 transcripts (`gen_epoch_fixture.sh -c` with BB_CHONK_TRANSCRIPT=sha256).
    #[arg(long = "chonk-epoch")]
    chonk_epoch: Option<PathBuf>,
    /// For the IPA check's program: tx base proofs, each a directory with the `proof` (as for
    /// --honk), whose IPA claims and IPA proofs it checks: one alone, several as one batch.
    #[arg(long = "ipa", num_args = 1..)]
    ipa: Vec<PathBuf>,
    /// For the zisk-final and zisk-final-compressed programs: a saved ZisK proof of the blake3
    /// key, as `cargo-zisk prove` or `wrap` writes it. The seed trailer is stripped and the proof
    /// verified natively; the stage (final or compressed) picks the program that must run it.
    #[arg(long = "zisk-proof")]
    zisk_proof: Option<PathBuf>,
    /// For the pilfflonk verifier's program: a JSON file of ZisK's pilfflonk proof, as the release's
    /// sample `l1-contracts/test/vendor/zisk/blake3_pilfflonk.json` (hex strings `programVK`,
    /// `publicValues` and `proofBytes`), which the program verifies.
    #[arg(long = "pilfflonk-proof")]
    pilfflonk_proof: Option<PathBuf>,
    /// Only for `prove`: a ZisK input file as `execute` or `prove` writes it (`<work dir>/input.bin`),
    /// proven as it is: nothing is loaded, executed or checked. It depends on the input alone, not
    /// on the guest, so it can be written once and checked on another machine.
    #[arg(long = "prepared-input")]
    prepared_input: Option<PathBuf>,
}

/// How the IPA check's program checks several claims (`--ipa`).
#[derive(Args)]
struct IpaArgs {
    /// Check the claims through their fold (`aztec_ipa::verify_folded`): the host folds them,
    /// proves the folded claim and passes its IPA proof to the program, which checks the fold.
    /// Without it, several claims are checked as one combination (`aztec_ipa::verify_combined`).
    #[arg(long = "ipa-fold")]
    fold: bool,
    /// The threads of the folded claim's prover.
    #[arg(long = "ipa-fold-threads", default_value_t = 8)]
    fold_threads: usize,
    /// With --ipa-fold: the host also records the slopes of the SRS MSM's bucket additions
    /// (`aztec_ipa::prover::folded_slopes`) and passes them to the program, whose bucket
    /// additions then take them instead of inverses.
    #[arg(long = "ipa-slopes", requires = "fold")]
    slopes: bool,
}

#[derive(Args)]
struct GuestArgs {
    /// The guest ELF, as `cargo-zisk build --release` builds it from `zisk/program`.
    #[arg(long)]
    elf: PathBuf,
    /// Where to write ZisK's input files, outputs and proofs.
    #[arg(long = "work-dir", default_value_os_t = std::env::temp_dir().join("aztec-zisk"))]
    work_dir: PathBuf,
}

#[derive(Args)]
struct ExecuteArgs {
    #[command(flatten)]
    input: InputArgs,
    #[command(flatten)]
    ipa: IpaArgs,
    #[command(flatten)]
    guest: GuestArgs,
    /// For the programs that commit a digest (all but the AVM simulator's): only the steps
    /// and the emulation time, from ziskemu's metrics, without its statistics (precompile counts,
    /// free calls and cost), which take about twice as long to emulate.
    #[arg(long = "steps-only")]
    steps_only: bool,
}

#[derive(Args)]
struct CorpusArgs {
    /// Directory of msgpack AvmProvingInputs, as `scripts/gen_corpus.sh` writes them.
    dir: PathBuf,
    /// Where to write the CSV; standard output by default.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
    #[command(flatten)]
    guest: GuestArgs,
}

#[derive(Args)]
struct ProveArgs {
    #[command(flatten)]
    input: InputArgs,
    #[command(flatten)]
    ipa: IpaArgs,
    #[command(flatten)]
    guest: GuestArgs,
    /// Aggregate the proofs of the execution's segments into one final proof
    /// (`cargo-zisk prove`), as SP1's compressed mode does. By default each segment is proven and
    /// verified on its own (`cargo-zisk-dev prove --no-aggregation`), as in SP1's core mode.
    #[arg(long)]
    aggregate: bool,
    /// Aggregate the proofs and wrap the final one in ZisK's pilfflonk SNARK, the proof its
    /// Solidity verifier takes (`cargo-zisk-dev prove --pilfflonk`). Needs the SNARK proving key
    /// (`ziskup setup_snark`).
    #[arg(long, conflicts_with = "aggregate")]
    pilfflonk: bool,
    /// With --aggregate: ZisK's `--minimal`, which proves the final proof once more, in a smaller
    /// STARK (its vadcop_final_compressed stage, `cargo-zisk prove --minimal`), at the cost of
    /// more proving time. Not with --pilfflonk: the wrap takes the uncompressed final proof.
    #[arg(long, requires = "aggregate", conflicts_with = "pilfflonk")]
    minimal: bool,
    /// ZisK's `--minimal-memory`: less memory, slower proving.
    #[arg(long = "minimal-memory")]
    minimal_memory: bool,
    /// ZisK's `--max-witness-stored`: the most memory, in bytes, for stored witnesses.
    #[arg(long = "max-witness-stored")]
    max_witness_stored: Option<u64>,
    /// ZisK's `--number-threads-witness`: the threads of each witness computation (ZisK's default
    /// is 8). Not with `--aggregate`, whose `cargo-zisk prove` lacks it.
    #[arg(long = "number-threads-witness", conflicts_with = "aggregate")]
    number_threads_witness: Option<usize>,
    /// ZisK's `--gpu`: prove on the GPU. Only ZisK's GPU build (`ziskup --gpu`) has it.
    #[arg(long)]
    gpu: bool,
    /// ZisK's `--asm`: execute with the assembly emulator instead of the Rust one.
    #[arg(long)]
    asm: bool,
    /// ZisK's `--unlock-mapped-memory`: unlock the memory map of the ROM file. With `--asm` only.
    #[arg(long = "unlock-mapped-memory", requires = "asm")]
    unlock_mapped_memory: bool,
    /// ZisK's `-v`, repeated: more of the prover's log, with the time of each step.
    #[arg(short = 'v', action = clap::ArgAction::Count)]
    verbose: u8,
    /// Prove with this many processes under OpenMPI's `mpirun` on this machine, which share the
    /// proofs of the execution's segments. ZisK gives each process a GPU of its own while there
    /// are enough. Each process runs the whole emulation, so host memory grows about as many
    /// times. The processes take `OMP_NUM_THREADS` and `RAYON_NUM_THREADS` from the environment,
    /// which should be their share of the CPUs.
    #[arg(long, value_parser = clap::value_parser!(u32).range(2..))]
    mpi: Option<u32>,
}

#[derive(Args)]
struct ProfileArgs {
    #[command(flatten)]
    input: InputArgs,
    #[command(flatten)]
    ipa: IpaArgs,
    #[command(flatten)]
    guest: GuestArgs,
    /// LLVM's symbolizer, which maps each executed address to its function, line and inlined calls.
    #[arg(long, default_value = "llvm-symbolizer")]
    symbolizer: PathBuf,
    /// The rows of each part of the report.
    #[arg(long, default_value_t = 25)]
    top: usize,
}

const CSV_HEADER: &str = "input,guest_input_bytes,public_values_bytes,revert_code,avm_instructions,\
l2_gas_used,steps,steps_per_avm_instruction,steps_per_l2_gas,arith256_mod_calls,fcalls,\
variable_cost,total_cost,emulate_ms,emulator_wall_ms";

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

fn decode_avm_inputs(path: &Path) -> Result<AvmProvingInputs> {
    aztec_wire::decode_avm_proving_inputs(&read(path)?)
        .with_context(|| format!("cannot decode {}", path.display()))
}

/// Reads msgpack AvmProvingInputs as a guest input with the recorded prover id, which records
/// the DB answers by simulating the transaction natively.
fn load_avm_inputs(path: &Path) -> Result<GuestInput<'static>> {
    GuestInput::from_proving_inputs(decode_avm_inputs(path)?, None, false)
        .map_err(|e| anyhow!("cannot build the guest input of {}: {e:?}", path.display()))
}

/// The guest inputs of the arguments' transactions, in order, made for one batch, and a name for
/// them.
fn load_batch(args: &InputArgs) -> Result<(String, Vec<GuestInput<'static>>)> {
    if args.prepared_input.is_some() {
        bail!("--prepared-input is only for prove");
    }
    if let Some(path) = &args.guest_input {
        let words = avm_guest::codec::from_bytes(&read(path)?)
            .map_err(|e| anyhow!("cannot decode {}: {e:?}", path.display()))?;
        let input = avm_guest::decode_input(&words)
            .map_err(|e| anyhow!("cannot decode {}: {e:?}", path.display()))?;
        return Ok((path.display().to_string(), vec![input.into_owned()]));
    }
    let mut paths = Vec::new();
    for path in &args.avm_inputs {
        if path.is_dir() {
            paths.extend(corpus_inputs(path)?);
        } else {
            paths.push(path.clone());
        }
    }
    let given: Vec<String> = args.avm_inputs.iter().map(|p| p.display().to_string()).collect();
    let name = match paths.as_slice() {
        [] => bail!("no inputs in {}", given.join(" ")),
        [path] => path.display().to_string(),
        _ => format!("{} ({} transactions)", given.join(" "), paths.len()),
    };
    let decoded = paths.iter().map(|path| decode_avm_inputs(path)).collect::<Result<Vec<_>>>()?;
    let mut batch = BatchCache::default();
    let inputs = paths
        .iter()
        .zip(decoded)
        .map(|(path, avm_inputs)| {
            GuestInput::from_proving_inputs_in_batch(avm_inputs, None, false, &mut batch)
                .map_err(|e| anyhow!("cannot build the guest input of {}: {e:?}", path.display()))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((name, inputs))
}

/// The summary the guest commits for the encoded inputs of a batch, from a native run.
fn native_summary(encoded: &[Vec<u8>]) -> Result<Vec<u8>> {
    let words = encoded
        .iter()
        .map(|bytes| avm_guest::codec::from_bytes(bytes))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    let inputs: Vec<&[u64]> = words.iter().map(Vec::as_slice).collect();
    let summary = avm_guest::summarize_batch(&inputs, &InPlace)
        .map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    Ok(summary.to_vec())
}

/// Writes a ZisK input file of `frames`, which the guest reads in order: each is its length as 8
/// little-endian bytes, then its bytes, padded with zeros to a multiple of 8. ZisK maps the file
/// after one word of its own, so the guest reads each frame at an address aligned for words.
fn write_zisk_input(path: &Path, frames: &[&[u8]]) -> Result<()> {
    let mut file = Vec::new();
    for frame in frames {
        file.extend_from_slice(&(frame.len() as u64).to_le_bytes());
        file.extend_from_slice(frame);
        file.resize(file.len().next_multiple_of(8), 0);
    }
    std::fs::write(path, file).with_context(|| format!("cannot write {}", path.display()))
}

/// Whether the public outputs ZisK wrote are `summary`, with the words after it zero.
fn outputs_match(outputs: &[u8], summary: &[u8]) -> bool {
    outputs.len() == PUBLIC_OUTPUT_BYTES
        && outputs[..summary.len()] == *summary
        && outputs[summary.len()..].iter().all(|b| *b == 0)
}

/// What ziskemu's statistics (`-X`) and metrics (`-m`) report of one execution.
#[derive(Default)]
struct EmulatorReport {
    steps: u64,
    /// ZisK's estimate of the proving cost of what the execution used, without the fixed base.
    variable_cost: u64,
    total_cost: u64,
    /// Calls by precompiled opcode, in the report's order.
    precompiles: Vec<(String, u64)>,
    /// Free calls (advice computed by the emulator, and checks that the input is ready).
    fcalls: u64,
    /// The emulation's time, from ziskemu's metrics.
    emulation_ms: f64,
}

impl EmulatorReport {
    fn precompile_calls(&self, name: &str) -> u64 {
        self.precompiles.iter().find(|(n, _)| n == name).map_or(0, |(_, c)| *c)
    }
}

/// The number at the start of `text`, written with thousands separators.
fn parse_count(text: &str) -> Option<u64> {
    text.split_whitespace().next()?.replace(',', "").parse().ok()
}

/// The steps and the emulation time of ziskemu's metrics (`-m`), whose last line holds
/// `steps=<n> duration=<seconds>`.
fn parse_metrics(stdout: &str) -> Result<EmulatorReport> {
    let field = |name: &str| {
        stdout.split_whitespace().find_map(|f| f.strip_prefix(name)).map(str::to_string)
    };
    Ok(EmulatorReport {
        steps: field("steps=").and_then(|s| s.parse().ok()).context("no steps in the metrics")?,
        emulation_ms: field("duration=")
            .and_then(|d| d.parse::<f64>().ok())
            .context("no duration in the metrics")?
            * 1e3,
        ..EmulatorReport::default()
    })
}

fn parse_report(stdout: &str) -> Result<EmulatorReport> {
    let mut report = EmulatorReport::default();
    let mut in_precompiles = false;
    for line in stdout.lines() {
        if line.starts_with("COST BY PRECOMPILED OPCODE") {
            in_precompiles = true;
        } else if line.trim().is_empty() {
            in_precompiles = false;
        }
        if let Some(rest) = line.strip_prefix("STEPS") {
            report.steps = parse_count(rest).context("STEPS")?;
        } else if let Some(rest) = line.strip_prefix("VARIABLE") {
            report.variable_cost = parse_count(rest).context("VARIABLE")?;
        } else if let Some(rest) = line.strip_prefix("TOTAL") {
            report.total_cost = parse_count(rest).context("TOTAL")?;
        } else if let Some(rest) = line.strip_prefix("OP ") {
            let mut fields = rest.split_whitespace();
            let (Some(name), Some(count)) = (fields.next(), fields.next().and_then(parse_count))
            else {
                continue;
            };
            if in_precompiles {
                report.precompiles.push((name.to_string(), count));
            } else if name == "fcall" {
                report.fcalls = count;
            }
        }
    }
    if report.steps == 0 {
        bail!("no step count in ziskemu's report");
    }
    Ok(report)
}

/// Runs `command`, failing with its output if it fails, and returns its standard output.
fn run(command: &mut Command) -> Result<String> {
    let output = command.output().with_context(|| format!("cannot run {command:?}"))?;
    if !output.status.success() {
        bail!(
            "{command:?} failed ({}):\n{}{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// One execution of the guest in ZisK's emulator, with the native runs it is compared with.
struct Execution {
    /// The bytes of all the encoded guest inputs.
    guest_input_bytes: usize,
    public_values_bytes: usize,
    /// The simulation results of a native run of the batch, one per transaction, for the
    /// instruction counts and the gas used.
    native: Vec<TxSimulationResult>,
    /// The native guest's time for the batch.
    native_ms: f64,
    report: EmulatorReport,
    /// The emulator's own time for the execution, without loading the ELF.
    emulate_ms: f64,
    /// The whole ziskemu process, which also converts the ELF to ZisK's ROM.
    emulator_wall_ms: f64,
    /// Whether the public outputs are the native guest's summary.
    public_values_match: bool,
}

fn ratio(numerator: u64, denominator: u64) -> f64 {
    if denominator == 0 { 0.0 } else { numerator as f64 / denominator as f64 }
}

/// Writes the ZisK input file of the batch `inputs` in `work_dir`, and returns its path and the
/// encoded inputs. Its first frame is the number of transactions, which the guest reads first.
fn prepare_input(inputs: &[GuestInput<'_>], work_dir: &Path) -> Result<(PathBuf, Vec<Vec<u8>>)> {
    let encoded = inputs
        .iter()
        .map(|input| {
            avm_guest::encode_input(input).map_err(|e| anyhow!("cannot encode an input: {e:?}"))
        })
        .collect::<Result<Vec<_>>>()?;
    let transactions = (inputs.len() as u64).to_le_bytes();
    let frames: Vec<&[u8]> =
        std::iter::once(transactions.as_slice()).chain(encoded.iter().map(Vec::as_slice)).collect();
    std::fs::create_dir_all(work_dir)
        .with_context(|| format!("cannot create {}", work_dir.display()))?;
    let path = work_dir.join("input.bin");
    write_zisk_input(&path, &frames)?;
    Ok((path, encoded))
}

fn execute_input(inputs: &[GuestInput<'_>], guest: &GuestArgs) -> Result<Execution> {
    let (input_file, encoded) = prepare_input(inputs, &guest.work_dir)?;

    let start = Instant::now();
    let summary = native_summary(&encoded)?;
    let native_ms = start.elapsed().as_secs_f64() * 1e3;
    let mut batch = BatchCache::default();
    let native = inputs
        .iter()
        .map(|input| {
            avm_guest::simulate_transaction_in_batch(input, &InPlace, &mut batch)
                .map_err(|e| anyhow!("the native simulation failed: {e:?}"))
        })
        .collect::<Result<Vec<_>>>()?;

    // The statistics slow the emulator down, so the time comes from a second run without them.
    let outputs_file = guest.work_dir.join("outputs.bin");
    let stats = run(Command::new("ziskemu")
        .arg("-e")
        .arg(&guest.elf)
        .arg("-i")
        .arg(&input_file)
        .arg("-X")
        .arg("-o")
        .arg(&outputs_file))?;
    let report = parse_report(&stats)?;
    let outputs = read(&outputs_file)?;

    let start = Instant::now();
    let metrics = run(Command::new("ziskemu")
        .arg("-e")
        .arg(&guest.elf)
        .arg("-i")
        .arg(&input_file)
        .arg("-m"))?;
    let emulator_wall_ms = start.elapsed().as_secs_f64() * 1e3;
    let emulate_ms = metrics
        .split_whitespace()
        .find_map(|field| field.strip_prefix("duration="))
        .and_then(|d| d.parse::<f64>().ok())
        .context("no duration in ziskemu's metrics")?
        * 1e3;

    Ok(Execution {
        guest_input_bytes: encoded.iter().map(Vec::len).sum(),
        public_values_bytes: summary.len(),
        native,
        native_ms,
        public_values_match: outputs_match(&outputs, &summary),
        report,
        emulate_ms,
        emulator_wall_ms,
    })
}

impl Execution {
    /// The transactions of the batch, which the guest simulated.
    fn simulations(&self) -> u64 {
        self.native.len() as u64
    }

    /// The AVM instructions of the batch.
    fn instructions(&self) -> u64 {
        self.native.iter().map(|r| r.instructions_executed).sum()
    }

    /// The batch's public L2 gas: setup, app logic and teardown, as used rather than as billed.
    fn l2_gas_used(&self) -> u64 {
        self.native.iter().map(|r| u64::from(r.gas_used.public_gas.l2_gas)).sum()
    }
}

fn print_execution(name: &str, e: &Execution) {
    let steps = e.report.steps;
    println!("input: {name}");
    println!(
        "guest input {} bytes, public values (summary) {} bytes",
        e.guest_input_bytes, e.public_values_bytes
    );
    match e.native.as_slice() {
        [one] => println!(
            "revert code {:?}, {} AVM instructions, {} public L2 gas",
            one.revert_code,
            e.instructions(),
            e.l2_gas_used()
        ),
        all => println!(
            "{} transactions, {} of them reverted, {} AVM instructions, {} public L2 gas",
            all.len(),
            all.iter().filter(|r| r.revert_code as u8 != 0).count(),
            e.instructions(),
            e.l2_gas_used()
        ),
    }
    println!(
        "native guest: {:.1} ms; ZisK emulation: {:.1} ms ({:.1} ms for the whole ziskemu process)",
        e.native_ms, e.emulate_ms, e.emulator_wall_ms
    );
    if e.simulations() > 1 {
        println!(
            "the guest simulated a batch of {} transactions: the counts and times above and below \
             are for all of them",
            e.simulations()
        );
    }
    println!("steps: {steps} ({:.0} per transaction)", ratio(steps, e.simulations()));
    println!(
        "steps per AVM instruction: {:.1}; steps per L2 gas: {:.2}",
        ratio(steps, e.instructions()),
        ratio(steps, e.l2_gas_used())
    );
    let precompiles: Vec<String> =
        e.report.precompiles.iter().map(|(name, n)| format!("{name} {n}")).collect();
    println!("precompiled opcodes: {}", precompiles.join(", "));
    println!("free calls: {}", e.report.fcalls);
    println!("ZisK cost: {} variable, {} total", e.report.variable_cost, e.report.total_cost);
    if e.public_values_match {
        println!("public values: equal to the native guest's summary");
    } else {
        println!("public values: DIFFER from the native guest's summary");
    }
}

fn csv_row(name: &str, e: &Execution) -> String {
    let steps = e.report.steps;
    format!(
        "{name},{},{},{},{},{},{steps},{:.2},{:.3},{},{},{},{},{:.1},{:.1}",
        e.guest_input_bytes,
        e.public_values_bytes,
        e.native.first().map_or(0, |r| r.revert_code as u8),
        e.instructions(),
        e.l2_gas_used(),
        ratio(steps, e.instructions()),
        ratio(steps, e.l2_gas_used()),
        e.report.precompile_calls("arith256_mod"),
        e.report.fcalls,
        e.report.variable_cost,
        e.report.total_cost,
        e.emulate_ms,
        e.emulator_wall_ms,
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
    let mut rows = vec![CSV_HEADER.to_string()];
    let mut failures = Vec::new();
    let mut executions = Vec::new();
    for (i, path) in inputs.iter().enumerate() {
        let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("").to_string();
        let outcome = load_avm_inputs(path)
            .and_then(|input| execute_input(std::slice::from_ref(&input), &args.guest));
        match outcome {
            Ok(e) => {
                eprintln!(
                    "[{}/{}] {name}: {} steps, {} AVM instructions, {:.1} ms{}",
                    i + 1,
                    inputs.len(),
                    e.report.steps,
                    e.instructions(),
                    e.emulate_ms,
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

    let total_steps: u64 = executions.iter().map(|e| e.report.steps).sum();
    let total_instructions: u64 = executions.iter().map(Execution::instructions).sum();
    let total_gas: u64 = executions.iter().map(Execution::l2_gas_used).sum();
    let total_ms: f64 = executions.iter().map(|e| e.emulate_ms).sum();
    eprintln!(
        "{} inputs, {} executed, {} failed; {total_steps} steps for {total_instructions} AVM \
         instructions ({:.1} per instruction, {:.2} per L2 gas); {:.1} s of ZisK emulation",
        inputs.len(),
        executions.len(),
        failures.len(),
        ratio(total_steps, total_instructions),
        ratio(total_steps, total_gas),
        total_ms / 1e3,
    );
    for failure in &failures {
        eprintln!("  {failure}");
    }
    Ok(failures.is_empty())
}

fn execute(args: &ExecuteArgs) -> Result<bool> {
    if let Some(batch) = proofs::from_args(&args.input, &args.ipa)? {
        return Ok(proofs::execute(&batch, &args.guest, !args.steps_only)?.1);
    }
    let (name, inputs) = load_batch(&args.input)?;
    let execution = execute_input(&inputs, &args.guest)?;
    print_execution(&name, &execution);
    Ok(execution.public_values_match)
}

/// Runs `command`, printing its output as it comes, and returns the lines it printed.
fn run_streaming(command: &mut Command) -> Result<(bool, Vec<String>)> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("cannot run {command:?}"))?;
    let stderr = child.stderr.take().context("no stderr")?;
    let errors = std::thread::spawn(move || {
        BufReader::new(stderr)
            .lines()
            .map_while(Result::ok)
            .inspect(|line| eprintln!("{line}"))
            .collect::<Vec<_>>()
    });
    let mut lines: Vec<String> = BufReader::new(child.stdout.take().context("no stdout")?)
        .lines()
        .map_while(Result::ok)
        .inspect(|line| println!("{line}"))
        .collect();
    lines.extend(errors.join().map_err(|_| anyhow!("stderr reader panicked"))?);
    let status = child.wait()?;
    Ok((status.success(), lines))
}

/// The proving time ZisK reports: `Proof generated in <s>s` (cargo-zisk prove) or
/// `Proof Time: <s> seconds` (cargo-zisk-dev prove). Under `mpirun` each process reports its own,
/// and the longest is the proof's.
fn proving_seconds(lines: &[String]) -> Option<f64> {
    lines
        .iter()
        .filter_map(|line| {
            ["Proof generated in ", "Proof Time: "].iter().find_map(|prefix| {
                let rest = &line[line.find(prefix)? + prefix.len()..];
                rest.split(|c: char| c != '.' && !c.is_ascii_digit()).next()?.parse().ok()
            })
        })
        .reduce(f64::max)
}

fn prove(args: &ProveArgs) -> Result<bool> {
    let (input_file, checked) = if let Some(prepared) = &args.input.prepared_input {
        println!("input: {} (prepared: not executed or checked here)", prepared.display());
        std::fs::create_dir_all(&args.guest.work_dir)
            .with_context(|| format!("cannot create {}", args.guest.work_dir.display()))?;
        (prepared.clone(), None)
    } else {
        let public_values_match = if let Some(batch) = proofs::from_args(&args.input, &args.ipa)? {
            proofs::execute(&batch, &args.guest, true)?.1
        } else {
            let (name, inputs) = load_batch(&args.input)?;
            let execution = execute_input(&inputs, &args.guest)?;
            println!(
                "input: {name} ({} bytes as guest inputs), a batch of {} transactions, {} steps",
                execution.guest_input_bytes,
                execution.simulations(),
                execution.report.steps
            );
            execution.public_values_match
        };
        (args.guest.work_dir.join("input.bin"), Some(public_values_match))
    };
    let proof = args.guest.work_dir.join("proof");
    let mut command = prover_command(args, &input_file, &proof);
    println!("running {command:?}");
    let start = Instant::now();
    let (success, lines) = run_streaming(&mut command)?;
    let wall = start.elapsed().as_secs_f64();
    if !success {
        bail!("proving failed");
    }
    match proving_seconds(&lines) {
        Some(seconds) => println!("prove: {seconds:.1} s (as ZisK reports it)"),
        None => println!("prove: - (ZisK reported no proving time)"),
    }
    println!("prover process: {wall:.1} s");
    println!("proofs: {}", proof.display());
    match checked {
        Some(true) => println!("public values: equal to the native run's (emulator run)"),
        Some(false) => println!("public values: DIFFER from the native run's (emulator run)"),
        None => println!("public values: not checked (the input was prepared)"),
    }
    Ok(checked.unwrap_or(true))
}

/// The ZisK command that proves `input_file` into `proof` as `args` ask.
fn prover_command(args: &ProveArgs, input_file: &Path, proof: &Path) -> Command {
    let (program, mode): (&str, &[&str]) = if args.pilfflonk {
        ("cargo-zisk-dev", &["prove", "--pilfflonk"])
    } else if args.aggregate {
        ("cargo-zisk", &["prove"])
    } else {
        ("cargo-zisk-dev", &["prove", "--no-aggregation"])
    };
    let mut command = match args.mpi {
        Some(processes) => {
            // As ZisK documents it: no CPU binding, and each process gets the thread counts.
            let mut command = Command::new("mpirun");
            command.args(["--bind-to", "none", "-np"]).arg(processes.to_string());
            for name in ["PATH", "OMP_NUM_THREADS", "RAYON_NUM_THREADS"] {
                if std::env::var_os(name).is_some() {
                    command.args(["-x", name]);
                }
            }
            command.arg(program);
            command
        }
        None => Command::new(program),
    };
    command.args(mode);
    command.arg("-e").arg(&args.guest.elf).arg("-i").arg(input_file).arg("-o").arg(proof);
    command.arg("-y");
    if args.minimal {
        command.arg("--minimal");
    }
    if args.minimal_memory {
        command.arg("--minimal-memory");
    }
    if let Some(max) = args.max_witness_stored {
        command.arg("--max-witness-stored").arg(max.to_string());
    }
    if let Some(threads) = args.number_threads_witness {
        command.arg("--number-threads-witness").arg(threads.to_string());
    }
    if args.gpu {
        command.arg("--gpu");
    }
    if args.asm {
        command.arg("--asm");
    }
    if args.unlock_mapped_memory {
        command.arg("--unlock-mapped-memory");
    }
    if args.verbose > 0 {
        command.arg(format!("-{}", "v".repeat(usize::from(args.verbose))));
    }
    command
}

fn profile(args: &ProfileArgs) -> Result<bool> {
    let (name, input_file) = if let Some(batch) = proofs::from_args(&args.input, &args.ipa)? {
        let input_file = proofs::write_input(&batch, &args.guest.work_dir)?;
        (batch.name, input_file)
    } else {
        let (name, inputs) = load_batch(&args.input)?;
        let (input_file, _) = prepare_input(&inputs, &args.guest.work_dir)?;
        (format!("{name}, a batch of {} transactions", inputs.len()), input_file)
    };
    let disassembly = args.guest.work_dir.join("profile.dis");
    let stats = run(Command::new("ziskemu")
        .arg("-e")
        .arg(&args.guest.elf)
        .arg("-i")
        .arg(&input_file)
        .args(["-X", "-S", "--disasm"])
        .arg(&disassembly))?;
    let report = parse_report(&stats)?;
    let report_file = args.guest.work_dir.join("profile-report.txt");
    std::fs::write(&report_file, &stats)
        .with_context(|| format!("cannot write {}", report_file.display()))?;
    let disassembly_text = std::fs::read_to_string(&disassembly)
        .with_context(|| format!("cannot read {}", disassembly.display()))?;

    println!("input: {name}");
    let counted = profile::print(&args.guest.elf, &args.symbolizer, &disassembly_text, args.top)?;
    println!(
        "\nziskemu's report, with the steps of each function and of what it calls: {}",
        report_file.display()
    );
    if counted != report.steps {
        bail!("the disassembly counts {counted} steps, the report {}", report.steps);
    }
    Ok(true)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let outcome = match &cli.command {
        Action::Execute(args) => execute(args),
        Action::Corpus(args) => corpus(args),
        Action::Prove(args) => prove(args),
        Action::Profile(args) => profile(args),
        Action::Vkey(args) => keys::vkey(args),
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

    /// The arguments of `aztec-zisk prove` on a prepared input, with `extra` after them.
    fn prove_args(extra: &[&str]) -> Result<ProveArgs, clap::Error> {
        let base = ["aztec-zisk", "prove", "--elf", "guest.elf", "--prepared-input", "input.bin"];
        match Cli::try_parse_from(base.iter().chain(extra))?.command {
            Action::Prove(args) => Ok(args),
            _ => unreachable!("prove parses as prove"),
        }
    }

    /// The program and arguments of the ZisK command that `extra` makes `prove` run.
    fn prover(extra: &[&str]) -> (String, Vec<String>) {
        let args = prove_args(extra).unwrap();
        let command = prover_command(&args, Path::new("input.bin"), Path::new("proof"));
        let program = command.get_program().to_string_lossy().into_owned();
        (program, command.get_args().map(|a| a.to_string_lossy().into_owned()).collect())
    }

    #[test]
    fn each_mode_runs_its_zisk_command() {
        let (program, args) = prover(&[]);
        assert_eq!(program, "cargo-zisk-dev");
        assert_eq!(args[..2], ["prove", "--no-aggregation"]);
        let (program, args) = prover(&["--aggregate"]);
        assert_eq!(program, "cargo-zisk");
        assert_eq!(args[0], "prove");
        assert!(!args.iter().any(|a| a == "--minimal"));
        let (program, args) = prover(&["--pilfflonk"]);
        assert_eq!(program, "cargo-zisk-dev");
        assert_eq!(args[..2], ["prove", "--pilfflonk"]);
    }

    #[test]
    fn minimal_compresses_the_aggregated_proof() {
        let (program, args) = prover(&["--aggregate", "--minimal"]);
        assert_eq!((program.as_str(), args[0].as_str()), ("cargo-zisk", "prove"));
        assert!(args.iter().any(|a| a == "--minimal"), "{args:?}");
    }

    #[test]
    fn minimal_needs_aggregation_without_the_wrap() {
        assert!(prove_args(&["--minimal"]).is_err());
        assert!(prove_args(&["--pilfflonk", "--minimal"]).is_err());
    }
}
