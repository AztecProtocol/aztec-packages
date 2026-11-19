//! `avm-sim`: runs the Rust AVM simulator on the input files of `bb-avm avm_simulate`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use avm_sim_core::types::{AvmProvingInputs, SimulationConfig};
use avm_sim_core::{Fr, simulate_fast_with_hinted_dbs};
use avm_sim_guest::GuestInput;
use clap::{Args, Parser, Subcommand};

#[derive(Parser)]
#[command(name = "avm-sim", about = "Rust AVM fast simulator")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Simulates a transaction from msgpack AvmProvingInputs, as `bb-avm avm_simulate` does.
    #[command(name = "avm_simulate")]
    AvmSimulate(AvmSimulateArgs),
    /// Converts msgpack AvmProvingInputs into the encoded input of the generic guest, recording the
    /// answers of its DBs by simulating the transaction.
    GuestInput(GuestInputArgs),
    /// Runs the generic guest natively on an encoded input.
    GuestRun(GuestRunArgs),
    /// Chonk (client) proofs.
    #[command(subcommand)]
    Chonk(ChonkCommand),
}

#[derive(Subcommand)]
enum ChonkCommand {
    /// Writes the hiding kernel's verification key, the `vk` of the last entry of a flow's
    /// `ivc-inputs.msgpack`, as bb writes it (32 big-endian bytes per field).
    ExtractVk(ExtractVkArgs),
}

#[derive(Args)]
struct ExtractVkArgs {
    /// Path to the flow's ivc-inputs.msgpack.
    #[arg(long = "ivc-inputs")]
    ivc_inputs: PathBuf,
    /// Where to write the verification key.
    #[arg(short = 'o', long = "output")]
    output: PathBuf,
}

#[derive(Args)]
struct GuestInputArgs {
    #[command(flatten)]
    config: ConfigArgs,
    /// Where to write the encoded GuestInput.
    #[arg(short = 'o', long = "output")]
    output: PathBuf,
}

#[derive(Args)]
struct GuestRunArgs {
    /// Path to the encoded GuestInput.
    #[arg(long)]
    input: PathBuf,
    /// Where to write the encoded GuestOutput.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
}

#[derive(Args)]
struct ConfigArgs {
    /// Path to the msgpack AvmProvingInputs.
    #[arg(long = "avm-inputs", default_value = "./target/avm_inputs.bin")]
    avm_inputs: PathBuf,
    /// Let a fee payer without enough balance pay anyway.
    #[arg(long)]
    skip_fee_enforcement: bool,
    /// Prover id for the public inputs (hex). Defaults to the input file's.
    #[arg(long)]
    prover_id: Option<String>,
}

#[derive(Args)]
struct AvmSimulateArgs {
    #[command(flatten)]
    config: ConfigArgs,
    /// Directory to write tx_simulation_result.bin to.
    #[arg(short = 'o', long = "output-dir")]
    output_dir: Option<PathBuf>,
    /// Compare the computed public inputs with the input file's.
    #[arg(long)]
    check_public_inputs: bool,
    /// Print a summary of the result.
    #[arg(short, long)]
    verbose: bool,
}

const MAX_REPORTED_DIFFERENCES: usize = 20;

fn parse_fr_hex(s: &str) -> Result<Fr> {
    let digits = s.strip_prefix("0x").unwrap_or(s);
    if digits.len() > 64 {
        bail!("prover id has more than 64 hex digits");
    }
    let mut bytes = [0u8; 32];
    let padded = format!("{digits:0>64}");
    hex::decode_to_slice(&padded, &mut bytes).context("prover id is not hex")?;
    Fr::from_be_bytes_canonical(&bytes).context("prover id is not a canonical field element")
}

fn load(path: &Path) -> Result<AvmProvingInputs> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    avm_sim_wire::decode_avm_proving_inputs(&bytes)
        .with_context(|| format!("cannot decode {}", path.display()))
}

fn prover_id(args: &ConfigArgs) -> Result<Option<Fr>> {
    args.prover_id.as_deref().map(parse_fr_hex).transpose()
}

fn avm_simulate(args: &AvmSimulateArgs) -> Result<bool> {
    let inputs = load(&args.config.avm_inputs)?;
    let config = SimulationConfig {
        prover_id: prover_id(&args.config)?.unwrap_or(inputs.public_inputs.prover_id),
        skip_fee_enforcement: args.config.skip_fee_enforcement,
        collect_public_inputs: true,
    };
    let result = simulate_fast_with_hinted_dbs(&inputs.hints, &config)
        .map_err(|e| anyhow::anyhow!("simulation failed: {e:?}"))?;
    let recorded_public_inputs = inputs.public_inputs;

    if args.verbose {
        let g = &result.gas_used;
        println!("revert code: {:?}", result.revert_code);
        println!(
            "gas used: total {}/{} (l2/da), teardown {}/{}, public {}/{}, billed {}/{}",
            g.total_gas.l2_gas,
            g.total_gas.da_gas,
            g.teardown_gas.l2_gas,
            g.teardown_gas.da_gas,
            g.public_gas.l2_gas,
            g.public_gas.da_gas,
            g.billed_gas.l2_gas,
            g.billed_gas.da_gas
        );
        println!("transaction fee: {}", result.public_tx_effect.transaction_fee);
        println!("instructions executed: {}", result.instructions_executed);
    }

    if let Some(dir) = &args.output_dir {
        std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let path = dir.join("tx_simulation_result.bin");
        std::fs::write(&path, avm_sim_wire::encode_tx_simulation_result(&result))
            .with_context(|| format!("cannot write {}", path.display()))?;
    }

    if args.check_public_inputs {
        let computed = result.public_inputs.unwrap_or_default();
        let differences =
            avm_sim_wire::diff(&recorded_public_inputs, &computed, MAX_REPORTED_DIFFERENCES);
        if !differences.is_empty() {
            eprintln!("public inputs differ from the input file:");
            for d in &differences {
                eprintln!("  {d}");
            }
            return Ok(false);
        }
        if args.verbose {
            println!("public inputs match the input file");
        }
    }
    Ok(true)
}

fn guest_input(args: &GuestInputArgs) -> Result<bool> {
    let inputs = load(&args.config.avm_inputs)?;
    let input = GuestInput::from_proving_inputs(
        inputs,
        prover_id(&args.config)?,
        args.config.skip_fee_enforcement,
    )
    .map_err(|e| anyhow::anyhow!("cannot build the guest input: {e:?}"))?;
    let bytes = avm_sim_guest::encode_input(&input)
        .map_err(|e| anyhow::anyhow!("cannot encode the guest input: {e:?}"))?;
    std::fs::write(&args.output, bytes)
        .with_context(|| format!("cannot write {}", args.output.display()))?;
    Ok(true)
}

fn guest_run(args: &GuestRunArgs) -> Result<bool> {
    let input = std::fs::read(&args.input)
        .with_context(|| format!("cannot read {}", args.input.display()))?;
    let output = avm_sim_guest::run(&input).map_err(|e| anyhow::anyhow!("guest failed: {e:?}"))?;
    if let Some(path) = &args.output {
        std::fs::write(path, &output)
            .with_context(|| format!("cannot write {}", path.display()))?;
    }
    Ok(true)
}

fn extract_vk(args: &ExtractVkArgs) -> Result<bool> {
    use avm_sim_wire::msgpack::Value;
    let path = &args.ivc_inputs;
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let value = avm_sim_wire::msgpack::read(&bytes)
        .map_err(|e| anyhow::anyhow!("{} is not msgpack: {e}", path.display()))?;
    let Value::Array(stack) = value else { bail!("{} is not a list of circuits", path.display()) };
    let Some(Value::Map(last)) = stack.last() else { bail!("the last circuit is not a map") };
    let vk = last.iter().find_map(|(key, value)| match (key.as_str(), value) {
        (Some("vk"), Value::Binary(vk)) => Some(vk),
        _ => None,
    });
    let Some(vk) = vk else { bail!("the last circuit has no binary vk") };
    std::fs::write(&args.output, vk)
        .with_context(|| format!("cannot write {}", args.output.display()))?;
    Ok(true)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let outcome = match &cli.command {
        Command::AvmSimulate(args) => avm_simulate(args),
        Command::GuestInput(args) => guest_input(args),
        Command::GuestRun(args) => guest_run(args),
        Command::Chonk(ChonkCommand::ExtractVk(args)) => extract_vk(args),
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
    fn prover_id_parsing() {
        assert_eq!(parse_fr_hex("0x2a").ok(), Some(Fr::from_u64(42)));
        assert_eq!(parse_fr_hex("2a").ok(), Some(Fr::from_u64(42)));
        assert!(parse_fr_hex(&"ff".repeat(32)).is_err());
        assert!(parse_fr_hex("xyz").is_err());
    }
}
