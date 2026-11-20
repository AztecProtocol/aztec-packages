//! Shared helpers for the fixture and corpus tests.

use std::path::{Path, PathBuf};

use avm_sim_core::types::AvmProvingInputs;

/// The root of the aztec-packages repository.
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// The committed minimal transaction: no setup, one app-logic call, no teardown.
pub fn minimal_tx_fixture() -> PathBuf {
    repo_root().join("barretenberg/cpp/src/barretenberg/vm2/testing/minimal_tx.testdata.bin")
}

/// Small fixtures committed with this workspace.
pub fn testdata_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata")
}

/// The AVM inputs of the public transactions of the epoch fixture in `dir`, in their order in the
/// epoch. Each has its C++ result next to it.
pub fn epoch_fixture_public_txs(dir: &Path) -> Vec<PathBuf> {
    let mut txs: Vec<(u32, PathBuf)> = std::fs::read_dir(dir.join("txs"))
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let n = path.file_name()?.to_str()?.parse().ok()?;
            let input = path.join("avm_inputs.bin");
            input.exists().then_some((n, input))
        })
        .collect();
    txs.sort();
    txs.into_iter().map(|(_, input)| input).collect()
}

/// The AVM inputs of the committed epoch fixture's public transactions.
pub fn public_tx_fixtures() -> Vec<PathBuf> {
    epoch_fixture_public_txs(&testdata_dir().join("epoch"))
}

pub fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

pub fn load_inputs(path: &Path) -> AvmProvingInputs {
    avm_sim_wire::decode_avm_proving_inputs(&read(path))
        .unwrap_or_else(|e| panic!("cannot decode {}: {e}", path.display()))
}

use avm_sim_core::simulate_fast_with_hinted_dbs;
use avm_sim_core::types::{SimulationConfig, TxSimulationResult};

/// The environment variable naming the precomputed corpus directory.
pub const CORPUS_DIR_VAR: &str = "AVM_SIM_CORPUS_DIR";

const RESULT_SUFFIX: &str = ".cpp_result.bin";
const MAX_REPORTED_DIFFERENCES: usize = 10;

/// The simulator inputs of a corpus directory, sorted by name.
pub fn corpus_inputs(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.ends_with(".bin") && !name.ends_with(RESULT_SUFFIX)
        })
        .collect();
    files.sort();
    files
}

/// The C++ result file stored next to an input.
pub fn cpp_result_path(input: &Path) -> PathBuf {
    let name = input.file_name().and_then(|n| n.to_str()).unwrap_or("").trim_end_matches(".bin");
    input.with_file_name(format!("{name}{RESULT_SUFFIX}"))
}

/// Simulates an input file and compares it with the public inputs it embeds and, when present,
/// with the C++ result next to it. Returns the differences found.
pub fn check_parity(input: &Path) -> Result<TxSimulationResult, Vec<String>> {
    let inputs = avm_sim_wire::decode_avm_proving_inputs(&read(input))
        .map_err(|e| vec![format!("decode: {e}")])?;
    let config = SimulationConfig {
        prover_id: inputs.public_inputs.prover_id,
        skip_fee_enforcement: false,
        collect_public_inputs: true,
    };
    let result = simulate_fast_with_hinted_dbs(&inputs.hints, &config)
        .map_err(|e| vec![format!("simulate: {e:?}")])?;

    let mut differences = Vec::new();
    let public_inputs = result.public_inputs.clone().unwrap_or_default();
    for d in avm_sim_wire::diff(&inputs.public_inputs, &public_inputs, MAX_REPORTED_DIFFERENCES) {
        differences.push(format!("publicInputs.{d}"));
    }

    let cpp_path = cpp_result_path(input);
    if cpp_path.exists() {
        let cpp = avm_sim_wire::decode_tx_simulation_result(&read(&cpp_path))
            .map_err(|e| vec![format!("decode {}: {e}", cpp_path.display())])?;
        for d in avm_sim_wire::diff(&cpp.gas_used, &result.gas_used, MAX_REPORTED_DIFFERENCES) {
            differences.push(format!("gasUsed.{d}"));
        }
        if cpp.revert_code != result.revert_code {
            differences.push(format!(
                "revertCode: expected {:?}, found {:?}",
                cpp.revert_code, result.revert_code
            ));
        }
        for d in avm_sim_wire::diff(
            &cpp.public_tx_effect,
            &result.public_tx_effect,
            MAX_REPORTED_DIFFERENCES,
        ) {
            differences.push(format!("publicTxEffect.{d}"));
        }
        if cpp.instructions_executed != result.instructions_executed {
            differences.push(format!(
                "instructions executed: expected {}, found {}",
                cpp.instructions_executed, result.instructions_executed
            ));
        }
    } else {
        differences.push(format!("missing C++ result {}", cpp_path.display()));
    }
    if differences.is_empty() { Ok(result) } else { Err(differences) }
}

/// Runs `input` through the generic guest (encoded input, encoded output) and compares its output with
/// a direct simulation. Returns the differences found.
pub fn check_guest_equivalence(input: &Path) -> Result<(), Vec<String>> {
    let inputs = avm_sim_wire::decode_avm_proving_inputs(&read(input))
        .map_err(|e| vec![format!("decode: {e}")])?;
    let guest_input = avm_sim_guest::GuestInput::from_proving_inputs(inputs.clone(), None, false)
        .map_err(|e| vec![format!("guest input: {e:?}")])?;
    let direct = simulate_fast_with_hinted_dbs(&inputs.hints, &guest_input.config)
        .map_err(|e| vec![format!("simulate: {e:?}")])?;

    let encoded =
        avm_sim_guest::encode_input(&guest_input).map_err(|e| vec![format!("encode: {e:?}")])?;
    let output = avm_sim_guest::run(&encoded).map_err(|e| vec![format!("guest: {e:?}")])?;
    let output =
        avm_sim_guest::decode_output(&output).map_err(|e| vec![format!("decode output: {e:?}")])?;

    let mut differences = Vec::new();
    if output.revert_code != direct.revert_code {
        differences
            .push(format!("revert code: {:?} != {:?}", output.revert_code, direct.revert_code));
    }
    for d in avm_sim_wire::diff(&direct.gas_used, &output.gas_used, MAX_REPORTED_DIFFERENCES) {
        differences.push(format!("gasUsed.{d}"));
    }
    let direct_public_inputs = direct.public_inputs.unwrap_or_default();
    for d in
        avm_sim_wire::diff(&direct_public_inputs, &output.public_inputs, MAX_REPORTED_DIFFERENCES)
    {
        differences.push(format!("publicInputs.{d}"));
    }
    if differences.is_empty() { Ok(()) } else { Err(differences) }
}
