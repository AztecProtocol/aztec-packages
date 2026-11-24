//! `aztec-zisk`: the driver of the guest programs in `zisk/program`. It runs a guest ELF on a ZisK
//! input file in ZisK, measures its cost, proves it, and derives its keys. It knows no program: the
//! input comes from the program's input builder (`input-builders/<program>-input-builder`), which
//! can also write the public output the guest must commit, and `--expected-output` then checks it.
//!
//! It drives ZisK's command-line tools, which must be on the `PATH` (`scripts/zisk.sh` puts
//! `~/.zisk/bin` there): `ziskemu` executes the guest, `cargo-zisk` and `cargo-zisk-dev` prove it.

mod keys;
mod profile;
mod verify;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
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
    /// Executes the guest in ZisK's emulator (no proof) and prints its cost.
    Execute(ExecuteArgs),
    /// Proves the guest on its input with ZisK's prover, on the CPU or with `--gpu` on the GPU,
    /// verifies the proof, and with `--expected-output` first checks the guest's public output in
    /// an emulator run.
    Prove(ProveArgs),
    /// Executes the guest in ZisK's emulator with the count of every instruction, and prints where
    /// the steps go: by function, by part of `Machine::step` (fetch and opcodes), by source line
    /// and by inlined function. The ELF needs line tables (`zisk.sh profile` builds one).
    Profile(ProfileArgs),
    /// Prints the keys ZisK's Solidity verifier takes for the guest, without proving: its program
    /// key, from ZisK's ROM setup of the ELF, and the key of the release's final aggregation
    /// circuit, from the proving key. With `--input`, also executes the guest on it and prints, or
    /// writes as JSON, the public values it commits, as the verifier takes them.
    Vkey(keys::VkeyArgs),
    /// Verifies a proof in the JSON `cargo-zisk-dev export-solidity-calldata` writes against the
    /// program key of a VK file (`vkey -o`), on the host and without ZisK's tools, and writes the
    /// bytes L1's verifier takes and the digest the program committed.
    Verify(verify::VerifyArgs),
}

#[derive(Args)]
struct GuestArgs {
    /// The guest ELF, as `cargo-zisk build --release` builds it from `zisk/program`.
    #[arg(long)]
    elf: PathBuf,
    /// Where to write ZisK's outputs and proofs.
    #[arg(long = "work-dir", default_value_os_t = std::env::temp_dir().join("aztec-zisk"))]
    work_dir: PathBuf,
}

/// The guest's input and what its public output must be.
#[derive(Args)]
struct InputArgs {
    /// The guest's input, a ZisK input file as the program's input builder writes it.
    #[arg(long)]
    input: PathBuf,
    /// The public output the guest must commit, as the input builder's `--expected-output` writes
    /// it: its bytes, which the guest's 256 bytes of public output must start with, followed by
    /// zeros.
    #[arg(long = "expected-output")]
    expected_output: Option<PathBuf>,
}

#[derive(Args)]
struct ExecuteArgs {
    #[command(flatten)]
    input: InputArgs,
    #[command(flatten)]
    guest: GuestArgs,
    /// Only the steps and the emulation time, from ziskemu's metrics, without its statistics
    /// (precompile counts, free calls and cost), which take about twice as long to emulate.
    #[arg(long = "steps-only")]
    steps_only: bool,
}

#[derive(Args)]
struct ProveArgs {
    #[command(flatten)]
    input: InputArgs,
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
    /// ZisK's `--proving-key`: the proving key to use, `~/.zisk/provingKey` by default. A key of
    /// another hash than the default blake3 is a directory of its own (`ziskup.sh --poseidon1`).
    #[arg(long = "proving-key")]
    proving_key: Option<PathBuf>,
    /// ZisK's `--proving-key-snark`: the SNARK proving key, which must be of the proving key's
    /// hash, `~/.zisk/provingKeySnark` by default.
    #[arg(long = "proving-key-snark")]
    proving_key_snark: Option<PathBuf>,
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
    guest: GuestArgs,
    /// LLVM's symbolizer, which maps each executed address to its function, line and inlined calls.
    #[arg(long, default_value = "llvm-symbolizer")]
    symbolizer: PathBuf,
    /// The rows of each part of the report.
    #[arg(long, default_value_t = 25)]
    top: usize,
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

/// Whether the public outputs ZisK wrote are `expected`, with the words after it zero.
fn outputs_match(outputs: &[u8], expected: &[u8]) -> bool {
    outputs.len() == PUBLIC_OUTPUT_BYTES
        && expected.len() <= PUBLIC_OUTPUT_BYTES
        && outputs[..expected.len()] == *expected
        && outputs[expected.len()..].iter().all(|b| *b == 0)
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

/// What one execution of the guest in ZisK's emulator reported.
struct Emulation {
    report: EmulatorReport,
    /// The public outputs ZisK wrote, `outputs.bin` of the work directory.
    outputs: Vec<u8>,
    /// The emulator's own time for the execution, without loading the ELF.
    emulate_ms: f64,
    /// The whole ziskemu process, which also converts the ELF to ZisK's ROM.
    wall_ms: f64,
}

/// Executes the guest on the input in ziskemu, with its statistics (`-X`: steps, precompile counts,
/// free calls and cost) if `stats`, else with its metrics (`-m`: steps and time), which it emulates
/// about twice as fast. The statistics slow the emulator down, so with them the time comes from a
/// second run without them.
fn emulate(guest: &GuestArgs, input: &Path, stats: bool) -> Result<Emulation> {
    std::fs::create_dir_all(&guest.work_dir)
        .with_context(|| format!("cannot create {}", guest.work_dir.display()))?;
    let outputs_file = guest.work_dir.join("outputs.bin");
    let ziskemu = |flag: &str, outputs: bool| {
        let mut command = Command::new("ziskemu");
        command.arg("-e").arg(&guest.elf).arg("-i").arg(input).arg(flag);
        if outputs {
            command.arg("-o").arg(&outputs_file);
        }
        command
    };
    let mut report = None;
    if stats {
        report = Some(parse_report(&run(&mut ziskemu("-X", true))?)?);
    }
    let start = Instant::now();
    let metrics = run(&mut ziskemu("-m", !stats))?;
    let wall_ms = start.elapsed().as_secs_f64() * 1e3;
    let timed = parse_metrics(&metrics)?;
    Ok(Emulation {
        emulate_ms: timed.emulation_ms,
        report: report.unwrap_or(timed),
        outputs: read(&outputs_file)?,
        wall_ms,
    })
}

/// Whether `outputs` are the expected public output in the file `expected`, if one is given.
fn check_outputs(expected: Option<&Path>, outputs: &[u8]) -> Result<Option<bool>> {
    let Some(path) = expected else {
        return Ok(None);
    };
    Ok(Some(outputs_match(outputs, &read(path)?)))
}

fn print_check(checked: Option<bool>) {
    match checked {
        Some(true) => println!("public output: equal to the expected output"),
        Some(false) => println!("public output: DIFFERS from the expected output"),
        None => println!("public output: not checked (no --expected-output)"),
    }
}

fn execute(args: &ExecuteArgs) -> Result<bool> {
    let input_bytes = read(&args.input.input)?.len();
    let emulation = emulate(&args.guest, &args.input.input, !args.steps_only)?;
    let report = &emulation.report;
    println!("input: {} ({input_bytes} bytes)", args.input.input.display());
    println!("steps: {}", report.steps);
    println!(
        "emulation: {:.1} ms ({:.1} ms for the whole ziskemu process)",
        emulation.emulate_ms, emulation.wall_ms
    );
    if !args.steps_only {
        let precompiles: Vec<String> =
            report.precompiles.iter().map(|(name, n)| format!("{name} {n}")).collect();
        println!("precompiled opcodes: {}", precompiles.join(", "));
        println!("free calls: {}", report.fcalls);
        println!("ZisK cost: {} variable, {} total", report.variable_cost, report.total_cost);
    }
    let checked = check_outputs(args.input.expected_output.as_deref(), &emulation.outputs)?;
    print_check(checked);
    Ok(checked.unwrap_or(true))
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
    let input_file = &args.input.input;
    println!("input: {}", input_file.display());
    let checked = if args.input.expected_output.is_some() {
        let emulation = emulate(&args.guest, input_file, false)?;
        println!("steps: {}", emulation.report.steps);
        check_outputs(args.input.expected_output.as_deref(), &emulation.outputs)?
    } else {
        std::fs::create_dir_all(&args.guest.work_dir)
            .with_context(|| format!("cannot create {}", args.guest.work_dir.display()))?;
        None
    };
    let proof = args.guest.work_dir.join("proof");
    let mut command = prover_command(args, input_file, &proof);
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
    print_check(checked);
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
    if let Some(key) = &args.proving_key {
        command.arg("--proving-key").arg(key);
    }
    if let Some(key) = &args.proving_key_snark {
        command.arg("--proving-key-snark").arg(key);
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
    let input_file = &args.input.input;
    std::fs::create_dir_all(&args.guest.work_dir)
        .with_context(|| format!("cannot create {}", args.guest.work_dir.display()))?;
    let disassembly = args.guest.work_dir.join("profile.dis");
    let stats = run(Command::new("ziskemu")
        .arg("-e")
        .arg(&args.guest.elf)
        .arg("-i")
        .arg(input_file)
        .args(["-X", "-S", "--disasm"])
        .arg(&disassembly))?;
    let report = parse_report(&stats)?;
    let report_file = args.guest.work_dir.join("profile-report.txt");
    std::fs::write(&report_file, &stats)
        .with_context(|| format!("cannot write {}", report_file.display()))?;
    let disassembly_text = std::fs::read_to_string(&disassembly)
        .with_context(|| format!("cannot read {}", disassembly.display()))?;

    println!("input: {}", input_file.display());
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
        Action::Prove(args) => prove(args),
        Action::Profile(args) => profile(args),
        Action::Vkey(args) => keys::vkey(args),
        Action::Verify(args) => verify::verify(args),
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
        let base = ["aztec-zisk", "prove", "--elf", "guest.elf", "--input", "input.bin"];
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
    fn the_keys_are_passed_to_zisk() {
        let (_, args) = prover(&["--proving-key", "k", "--proving-key-snark", "s", "--pilfflonk"]);
        let at = |flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].as_str());
        assert_eq!(at("--proving-key"), Some("k"));
        assert_eq!(at("--proving-key-snark"), Some("s"));
        let (_, args) = prover(&[]);
        assert!(!args.iter().any(|a| a.starts_with("--proving-key")), "{args:?}");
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
