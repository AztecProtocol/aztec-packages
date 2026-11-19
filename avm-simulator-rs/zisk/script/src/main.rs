//! `avm-sim-zisk`: runs the AVM simulator's guest in ZisK, measures its cost and checks that the
//! public outputs it commits are the summary of the same guest run natively
//! (`avm_sim_guest::summarize_output`).
//!
//! It drives ZisK's command-line tools, which must be on the `PATH` (`scripts/zisk.sh` puts
//! `~/.zisk/bin` there): `ziskemu` executes the guest, `cargo-zisk` and `cargo-zisk-dev` prove it.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use avm_sim_core::types::TxSimulationResult;
use avm_sim_guest::GuestInput;
use avm_sim_guest::advice::InPlace;
use clap::{Args, Parser, Subcommand};

/// ZisK's public outputs: 64 words of 32 bits.
const PUBLIC_OUTPUT_BYTES: usize = 256;

#[derive(Parser)]
#[command(name = "avm-sim-zisk", about = "The AVM simulator guest in ZisK")]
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
    /// Proves the guest on an input with ZisK's CPU prover, verifies the proof and compares the
    /// public outputs of an emulator run with the native guest's summary.
    Prove(ProveArgs),
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct InputArgs {
    /// msgpack AvmProvingInputs, the input file of `bb-avm avm_simulate`.
    #[arg(long = "avm-inputs")]
    avm_inputs: Option<PathBuf>,
    /// Encoded GuestInput, as `avm-sim guest-input` writes it.
    #[arg(long = "guest-input")]
    guest_input: Option<PathBuf>,
}

#[derive(Args)]
struct GuestArgs {
    /// The guest ELF, as `cargo-zisk build --release` builds it from `zisk/program`.
    #[arg(long)]
    elf: PathBuf,
    /// Where to write ZisK's input files, outputs and proofs.
    #[arg(long = "work-dir", default_value_os_t = std::env::temp_dir().join("avm-sim-zisk"))]
    work_dir: PathBuf,
}

#[derive(Args)]
struct RepeatArgs {
    /// Simulate the transaction this many times in one run of the guest, one after the other, as a
    /// batch of as many transactions of its size would.
    #[arg(long = "repeat", default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
    times: u64,
}

#[derive(Args)]
struct ExecuteArgs {
    #[command(flatten)]
    input: InputArgs,
    #[command(flatten)]
    guest: GuestArgs,
    #[command(flatten)]
    repeat: RepeatArgs,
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
    guest: GuestArgs,
    #[command(flatten)]
    repeat: RepeatArgs,
    /// Aggregate the proofs of the execution's segments into one final proof
    /// (`cargo-zisk prove`), as SP1's compressed mode does. By default each segment is proven and
    /// verified on its own (`cargo-zisk-dev prove --no-aggregation`), as in SP1's core mode.
    #[arg(long)]
    aggregate: bool,
    /// ZisK's `--minimal-memory`: less memory, slower proving.
    #[arg(long = "minimal-memory")]
    minimal_memory: bool,
    /// ZisK's `--max-witness-stored`: the most memory, in bytes, for stored witnesses.
    #[arg(long = "max-witness-stored")]
    max_witness_stored: Option<u64>,
    /// ZisK's `--number-threads-witness`: the threads of each witness computation (ZisK's default
    /// is 8). Without aggregation only.
    #[arg(long = "number-threads-witness", conflicts_with = "aggregate")]
    number_threads_witness: Option<usize>,
    /// ZisK's `-v`, repeated: more of the prover's log, with the time of each step.
    #[arg(short = 'v', action = clap::ArgAction::Count)]
    verbose: u8,
}

const CSV_HEADER: &str = "input,guest_input_bytes,public_values_bytes,revert_code,avm_instructions,\
l2_gas_used,steps,steps_per_avm_instruction,steps_per_l2_gas,arith256_mod_calls,fcalls,\
variable_cost,total_cost,emulate_ms,emulator_wall_ms";

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

/// Reads msgpack AvmProvingInputs as a guest input with the recorded prover id, which records
/// the DB answers by simulating the transaction natively.
fn load_avm_inputs(path: &Path) -> Result<GuestInput<'static>> {
    let inputs = avm_sim_wire::decode_avm_proving_inputs(&read(path)?)
        .with_context(|| format!("cannot decode {}", path.display()))?;
    GuestInput::from_proving_inputs(inputs, None, false)
        .map_err(|e| anyhow!("cannot build the guest input of {}: {e:?}", path.display()))
}

fn load_input(args: &InputArgs) -> Result<(PathBuf, GuestInput<'static>)> {
    match (&args.avm_inputs, &args.guest_input) {
        (Some(path), _) => Ok((path.clone(), load_avm_inputs(path)?)),
        (None, Some(path)) => {
            let words = avm_sim_guest::codec::from_bytes(&read(path)?)
                .map_err(|e| anyhow!("cannot decode {}: {e:?}", path.display()))?;
            let input = avm_sim_guest::decode_input(&words)
                .map_err(|e| anyhow!("cannot decode {}: {e:?}", path.display()))?;
            Ok((path.clone(), input.into_owned()))
        }
        (None, None) => bail!("no input given"),
    }
}

/// The summary the guest commits for the encoded input `bytes`, from a native run.
fn native_summary(bytes: &[u8]) -> Result<Vec<u8>> {
    let words = avm_sim_guest::codec::from_bytes(bytes)
        .map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    let input = avm_sim_guest::decode_input(&words)
        .map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    let output =
        avm_sim_guest::simulate(&input).map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    Ok(avm_sim_guest::summarize_output(&output).to_vec())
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

/// One execution of the guest in ZisK's emulator, with the native run it is compared with.
struct Execution {
    guest_input_bytes: usize,
    /// How many times the guest simulated the transaction.
    repetitions: u64,
    public_values_bytes: usize,
    /// The simulation result of the native run, for the instruction count and the gas used.
    native: TxSimulationResult,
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

/// Writes the ZisK input file of `input`, to be simulated `repetitions` times, in `work_dir`, and
/// returns its path and the encoded input.
fn prepare_input(
    input: &GuestInput<'_>,
    repetitions: u64,
    work_dir: &Path,
) -> Result<(PathBuf, Vec<u8>)> {
    let bytes = avm_sim_guest::encode_input(input)
        .map_err(|e| anyhow!("cannot encode the input: {e:?}"))?;
    std::fs::create_dir_all(work_dir)
        .with_context(|| format!("cannot create {}", work_dir.display()))?;
    let path = work_dir.join("input.bin");
    write_zisk_input(&path, &[&bytes, &repetitions.to_le_bytes()])?;
    Ok((path, bytes))
}

fn execute_input(input: &GuestInput<'_>, repetitions: u64, guest: &GuestArgs) -> Result<Execution> {
    let (input_file, bytes) = prepare_input(input, repetitions, &guest.work_dir)?;

    let start = Instant::now();
    let summary = native_summary(&bytes)?;
    let native_ms = start.elapsed().as_secs_f64() * 1e3;
    let native = avm_sim_guest::simulate_transaction(input, &InPlace)
        .map_err(|e| anyhow!("the native simulation failed: {e:?}"))?;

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
        guest_input_bytes: bytes.len(),
        repetitions,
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
    /// Public L2 gas: setup, app logic and teardown, as used rather than as billed.
    fn l2_gas_used(&self) -> u32 {
        self.native.gas_used.public_gas.l2_gas
    }
}

fn print_execution(name: &Path, e: &Execution) {
    let steps = e.report.steps;
    println!("input: {}", name.display());
    println!(
        "guest input {} bytes, public values (summary) {} bytes",
        e.guest_input_bytes, e.public_values_bytes
    );
    println!(
        "revert code {:?}, {} AVM instructions, {} public L2 gas",
        e.native.revert_code,
        e.native.instructions_executed,
        e.l2_gas_used()
    );
    println!(
        "native guest: {:.1} ms; ZisK emulation: {:.1} ms ({:.1} ms for the whole ziskemu process)",
        e.native_ms, e.emulate_ms, e.emulator_wall_ms
    );
    if e.repetitions > 1 {
        println!(
            "the guest simulated the transaction {} times: the steps, calls, cost and emulation \
             time below are for all of them, the native guest's time above for one",
            e.repetitions
        );
    }
    println!("steps: {steps} ({:.0} per transaction)", ratio(steps, e.repetitions));
    println!(
        "steps per AVM instruction: {:.1}; steps per L2 gas: {:.2}",
        ratio(steps, e.repetitions * e.native.instructions_executed),
        ratio(steps, e.repetitions * u64::from(e.l2_gas_used()))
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
        e.native.revert_code as u8,
        e.native.instructions_executed,
        e.l2_gas_used(),
        ratio(steps, e.native.instructions_executed),
        ratio(steps, u64::from(e.l2_gas_used())),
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
        let outcome = load_avm_inputs(path).and_then(|input| execute_input(&input, 1, &args.guest));
        match outcome {
            Ok(e) => {
                eprintln!(
                    "[{}/{}] {name}: {} steps, {} AVM instructions, {:.1} ms{}",
                    i + 1,
                    inputs.len(),
                    e.report.steps,
                    e.native.instructions_executed,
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
    let total_instructions: u64 = executions.iter().map(|e| e.native.instructions_executed).sum();
    let total_gas: u64 = executions.iter().map(|e| u64::from(e.l2_gas_used())).sum();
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
    let (path, input) = load_input(&args.input)?;
    let execution = execute_input(&input, args.repeat.times, &args.guest)?;
    print_execution(&path, &execution);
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
/// `Proof Time: <s> seconds` (cargo-zisk-dev prove).
fn proving_seconds(lines: &[String]) -> Option<f64> {
    lines.iter().find_map(|line| {
        ["Proof generated in ", "Proof Time: "].iter().find_map(|prefix| {
            let rest = &line[line.find(prefix)? + prefix.len()..];
            rest.split(|c: char| c != '.' && !c.is_ascii_digit()).next()?.parse().ok()
        })
    })
}

fn prove(args: &ProveArgs) -> Result<bool> {
    let (path, input) = load_input(&args.input)?;
    let execution = execute_input(&input, args.repeat.times, &args.guest)?;
    println!(
        "input: {} ({} bytes as a guest input), simulated {} times, {} steps",
        path.display(),
        execution.guest_input_bytes,
        execution.repetitions,
        execution.report.steps
    );
    let input_file = args.guest.work_dir.join("input.bin");
    let proof = args.guest.work_dir.join("proof");

    let mut command = if args.aggregate {
        let mut command = Command::new("cargo-zisk");
        command.arg("prove");
        command
    } else {
        let mut command = Command::new("cargo-zisk-dev");
        command.args(["prove", "--no-aggregation"]);
        command
    };
    command.arg("-e").arg(&args.guest.elf).arg("-i").arg(&input_file).arg("-o").arg(&proof);
    command.arg("-y");
    if args.minimal_memory {
        command.arg("--minimal-memory");
    }
    if let Some(max) = args.max_witness_stored {
        command.arg("--max-witness-stored").arg(max.to_string());
    }
    if let Some(threads) = args.number_threads_witness {
        command.arg("--number-threads-witness").arg(threads.to_string());
    }
    if args.verbose > 0 {
        command.arg(format!("-{}", "v".repeat(usize::from(args.verbose))));
    }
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
    if execution.public_values_match {
        println!("public values: equal to the native guest's summary (emulator run)");
    } else {
        println!("public values: DIFFER from the native guest's summary (emulator run)");
    }
    Ok(execution.public_values_match)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let outcome = match &cli.command {
        Action::Execute(args) => execute(args),
        Action::Corpus(args) => corpus(args),
        Action::Prove(args) => prove(args),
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
