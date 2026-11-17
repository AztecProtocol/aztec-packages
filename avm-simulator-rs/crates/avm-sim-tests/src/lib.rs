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

pub fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

pub fn load_inputs(path: &Path) -> AvmProvingInputs {
    avm_sim_wire::decode_avm_proving_inputs(&read(path))
        .unwrap_or_else(|e| panic!("cannot decode {}: {e}", path.display()))
}
