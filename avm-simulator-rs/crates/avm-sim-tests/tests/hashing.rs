//! The simulator's hashes give the values the inputs record, which the TypeScript and C++ code
//! computed.

use std::path::{Path, PathBuf};

use avm_sim_core::contracts::canonical_bytecode_payload;
use avm_sim_core::hashing::sha256_to_field;
use avm_sim_tests::{
    CORPUS_DIR_VAR, corpus_inputs, epoch_fixture_public_txs, load_inputs, public_tx_fixtures,
};

/// Checks that each bytecode commitment hint of the input at `path` is the digest of the payload
/// that publishes its class's bytecode, and returns how many there are.
fn check_bytecode_commitments(path: &Path) -> usize {
    let hints = load_inputs(path).hints;
    for hint in &hints.bytecode_commitments {
        let class = hints
            .contract_classes
            .iter()
            .map(|h| &h.class)
            .find(|class| class.id == hint.class_id)
            .unwrap_or_else(|| panic!("{}: no class for a bytecode commitment", path.display()));
        assert_eq!(
            sha256_to_field(&canonical_bytecode_payload(&class.packed_bytecode)),
            hint.commitment,
            "{}: bytecode of {} bytes",
            path.display(),
            class.packed_bytecode.len()
        );
    }
    hints.bytecode_commitments.len()
}

#[test]
fn bytecode_commitments_match_the_fixtures() {
    let mut inputs = public_tx_fixtures();
    if let Some(dir) = std::env::var_os("AVM_SIM_EPOCH_FIXTURE") {
        inputs.extend(epoch_fixture_public_txs(&PathBuf::from(dir)));
    }
    let checked: usize = inputs.iter().map(|path| check_bytecode_commitments(path)).sum();
    assert!(checked > 0);
}

#[test]
fn bytecode_commitments_match_the_corpus() {
    let Some(dir) = std::env::var_os(CORPUS_DIR_VAR) else {
        eprintln!(
            "{CORPUS_DIR_VAR} is not set: skipping the corpus bytecode test (see scripts/gen_corpus.sh)"
        );
        return;
    };
    let checked: usize = corpus_inputs(&PathBuf::from(dir))
        .iter()
        .map(|path| check_bytecode_commitments(path))
        .sum();
    assert!(checked > 0);
}
