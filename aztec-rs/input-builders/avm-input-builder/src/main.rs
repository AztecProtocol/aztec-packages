//! Makes the input of the AVM guest (`zisk/program/src/bin/avm.rs`): the number of transactions,
//! then the encoded `GuestInput` of each, which holds the transaction's public execution request and
//! the advice the guest only checks (the answers of the world state and contract DBs, recorded by
//! simulating the transaction natively).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow, bail};
use avm_guest::GuestInput;
use avm_guest::advice::InPlace;
use avm_simulator::BatchCache;
use aztec_core::types::AvmProvingInputs;
use clap::{ArgGroup, Parser};
use input_builder_common::{OutputArgs, read, run};

#[derive(Parser)]
#[command(name = "avm-input-builder", about = "Makes the input of the AVM guest program")]
#[command(group(ArgGroup::new("input").required(true).args(["avm_inputs", "guest_input"])))]
struct Cli {
    /// msgpack AvmProvingInputs, input files of `bb avm_simulate`; a directory stands for its
    /// `*.bin` files (except `*.cpp_result.bin`), sorted by name. With several, the guest simulates
    /// their transactions in order, as one batch, and commits the summary of the first.
    #[arg(long = "avm-inputs", num_args = 1..)]
    avm_inputs: Vec<PathBuf>,
    /// Encoded GuestInput, as `aztec-rs guest-input` writes it.
    #[arg(long = "guest-input")]
    guest_input: Option<PathBuf>,
    #[command(flatten)]
    output: OutputArgs,
}

fn decode_avm_inputs(path: &Path) -> Result<AvmProvingInputs> {
    aztec_wire::decode_avm_proving_inputs(&read(path)?)
        .with_context(|| format!("cannot decode {}", path.display()))
}

/// The `*.bin` files of a corpus directory, except the C++ results, sorted by name.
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

/// The guest inputs of the arguments' transactions, in order, made for one batch, and a name for
/// them.
fn load_batch(cli: &Cli) -> Result<(String, Vec<GuestInput<'static>>)> {
    if let Some(path) = &cli.guest_input {
        let words = avm_guest::codec::from_bytes(&read(path)?)
            .map_err(|e| anyhow!("cannot decode {}: {e:?}", path.display()))?;
        let input = avm_guest::decode_input(&words)
            .map_err(|e| anyhow!("cannot decode {}: {e:?}", path.display()))?;
        return Ok((path.display().to_string(), vec![input.into_owned()]));
    }
    let mut paths = Vec::new();
    for path in &cli.avm_inputs {
        if path.is_dir() {
            paths.extend(corpus_inputs(path)?);
        } else {
            paths.push(path.clone());
        }
    }
    let given: Vec<String> = cli.avm_inputs.iter().map(|p| p.display().to_string()).collect();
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

/// The summary the guest commits for the encoded inputs of a batch, from a native run, which also
/// prints the batch's instructions and public L2 gas.
fn native_summary(inputs: &[GuestInput<'_>], encoded: &[Vec<u8>]) -> Result<Vec<u8>> {
    let words = encoded
        .iter()
        .map(|bytes| avm_guest::codec::from_bytes(bytes))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    let words: Vec<&[u64]> = words.iter().map(Vec::as_slice).collect();
    let summary = avm_guest::summarize_batch(&words, &InPlace)
        .map_err(|e| anyhow!("the native guest failed: {e:?}"))?;
    let mut batch = BatchCache::default();
    let results = inputs
        .iter()
        .map(|input| {
            avm_guest::simulate_transaction_in_batch(input, &InPlace, &mut batch)
                .map_err(|e| anyhow!("the native simulation failed: {e:?}"))
        })
        .collect::<Result<Vec<_>>>()?;
    println!(
        "native run: {} transactions, {} of them reverted, {} AVM instructions, {} public L2 gas",
        results.len(),
        results.iter().filter(|r| r.revert_code as u8 != 0).count(),
        results.iter().map(|r| r.instructions_executed).sum::<u64>(),
        results.iter().map(|r| u64::from(r.gas_used.public_gas.l2_gas)).sum::<u64>()
    );
    Ok(summary.to_vec())
}

fn build(cli: &Cli) -> Result<()> {
    let (name, inputs) = load_batch(cli)?;
    let encoded = inputs
        .iter()
        .map(|input| {
            avm_guest::encode_input(input).map_err(|e| anyhow!("cannot encode an input: {e:?}"))
        })
        .collect::<Result<Vec<_>>>()?;
    let transactions = (inputs.len() as u64).to_le_bytes();
    let frames: Vec<&[u8]> =
        std::iter::once(transactions.as_slice()).chain(encoded.iter().map(Vec::as_slice)).collect();
    cli.output.write(&name, &frames, || native_summary(&inputs, &encoded))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    run(|| build(&cli))
}
