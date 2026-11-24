//! Contract instances: every instance the node recorded derives its address.

use std::path::{Path, PathBuf};

use aztec_core::Fr;
use aztec_core::constants::MAX_PROTOCOL_CONTRACTS;
use aztec_core::crypto::advice::InPlace;
use aztec_core::hashing::{compute_contract_address, contract_update_hash_leaf_slot};
use aztec_core::types::{AztecAddress, ExecutionHints};
use aztec_tests::{CORPUS_DIR_VAR, corpus_inputs, load_inputs};

/// The address `address` must derive to: a protocol contract's canonical address stands for its
/// entry in the protocol contracts' derived addresses.
fn expected_address(hints: &ExecutionHints, address: &AztecAddress) -> AztecAddress {
    match (*address - Fr::ONE).to_u32().map(|i| i as usize) {
        Some(index) if index < MAX_PROTOCOL_CONTRACTS => {
            hints.protocol_contracts.derived_addresses.get(index).copied().unwrap_or_default()
        }
        _ => *address,
    }
}

/// Checks that every contract instance of the input at `path` derives its address, and returns
/// how many protocol and other contracts there are.
fn check_instances(path: &Path) -> (usize, usize) {
    let hints = load_inputs(path).hints;
    let mut counts = (0, 0);
    for hint in &hints.contract_instances {
        let expected = expected_address(&hints, &hint.address);
        if expected == hint.address {
            counts.1 += 1;
        } else {
            counts.0 += 1;
        }
        assert_eq!(
            compute_contract_address(&hint.instance, &InPlace),
            Some(expected),
            "{}: instance at {:?}",
            path.display(),
            hint.address
        );
    }
    counts
}

/// Checks every input's instances, and returns how many protocol and other contracts they hold.
fn check_all(inputs: &[PathBuf]) -> (usize, usize) {
    let (protocol, other) =
        inputs.iter().map(|p| check_instances(p)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    eprintln!("{} inputs: {protocol} protocol and {other} other contract instances", inputs.len());
    (protocol, other)
}

#[test]
fn the_corpus_instances_derive_their_addresses() {
    let Some(dir) = std::env::var_os(CORPUS_DIR_VAR) else {
        eprintln!("{CORPUS_DIR_VAR} is not set: skipping the corpus instance test");
        return;
    };
    let (protocol, other) = check_all(&corpus_inputs(&PathBuf::from(dir)));
    assert!(protocol > 0 && other > 0);
}

/// The corpus has contracts whose class was updated: their instances carry a current class id
/// other than the original one, which the corpus test's simulations accept through the update
/// check, with the updates' preimage the hints hold.
#[test]
fn the_corpus_has_updated_contracts() {
    let Some(dir) = std::env::var_os(CORPUS_DIR_VAR) else {
        eprintln!("{CORPUS_DIR_VAR} is not set: skipping the corpus update test");
        return;
    };
    let mut updated = 0;
    for path in corpus_inputs(&PathBuf::from(dir)) {
        let hints = load_inputs(&path).hints;
        for hint in &hints.contract_instances {
            let leaf_slot = contract_update_hash_leaf_slot(&hint.address);
            let stored = hints.get_leaf_preimage_hints_public_data_tree.iter().any(|h| {
                h.leaf_preimage.leaf.slot == leaf_slot && !h.leaf_preimage.leaf.value.is_zero()
            });
            if stored
                && hint.instance.current_contract_class_id
                    != hint.instance.original_contract_class_id
            {
                updated += 1;
            }
        }
    }
    eprintln!("{updated} updated contract instances in the corpus");
    assert!(updated > 0);
}
