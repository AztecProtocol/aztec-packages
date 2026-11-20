//! Contract instances: every instance the node recorded derives its address.

use std::path::{Path, PathBuf};

use avm_sim_core::constants::MAX_PROTOCOL_CONTRACTS;
use avm_sim_core::crypto::advice::InPlace;
use avm_sim_core::hashing::{compute_contract_address, contract_update_hash_leaf_slot};
use avm_sim_core::types::{AztecAddress, ContractInstance, ExecutionHints, SimulationConfig};
use avm_sim_core::{Fr, Point};
use avm_sim_core::{SimulationError, simulate_fast_with_hinted_dbs};
use avm_sim_tests::{
    CORPUS_DIR_VAR, corpus_inputs, epoch_fixture_public_txs, load_inputs, public_tx_fixtures,
    testdata_dir,
};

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
fn the_fixtures_instances_derive_their_addresses() {
    let mut inputs = epoch_fixture_public_txs(&testdata_dir().join("epoch"));
    if let Some(dir) = std::env::var_os("AVM_SIM_EPOCH_FIXTURE") {
        inputs.extend(epoch_fixture_public_txs(&PathBuf::from(dir)));
    }
    // The fixtures' public transfers call no protocol contract; the corpus has some.
    assert!(check_all(&inputs).1 > 0);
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

/// A contract instance of the committed fixture that is not a protocol contract.
fn fixture_instance() -> (AztecAddress, ContractInstance) {
    let path = public_tx_fixtures().remove(0);
    let hints = load_inputs(&path).hints;
    hints
        .contract_instances
        .iter()
        .find(|h| expected_address(&hints, &h.address) == h.address)
        .map(|h| (h.address, h.instance))
        .expect("the fixture calls a contract that is not a protocol contract")
}

#[test]
fn every_field_of_an_instance_changes_its_address() {
    let (address, instance) = fixture_instance();
    assert_eq!(compute_contract_address(&instance, &InPlace), Some(address));
    type Change = (&'static str, fn(&mut ContractInstance));
    let changes: [Change; 10] = [
        ("salt", |i| i.salt += Fr::ONE),
        ("deployer", |i| i.deployer += Fr::ONE),
        ("initialization hash", |i| i.initialization_hash += Fr::ONE),
        ("immutables hash", |i| i.immutables_hash += Fr::ONE),
        ("original class id", |i| i.original_contract_class_id += Fr::ONE),
        ("nullifier key hash", |i| i.public_keys.nullifier_key_hash += Fr::ONE),
        ("outgoing viewing key hash", |i| i.public_keys.outgoing_viewing_key_hash += Fr::ONE),
        ("tagging key hash", |i| i.public_keys.tagging_key_hash += Fr::ONE),
        ("message signing key hash", |i| i.public_keys.message_signing_key_hash += Fr::ONE),
        ("fallback key hash", |i| i.public_keys.fallback_key_hash += Fr::ONE),
    ];
    for (name, change) in changes {
        let mut changed = instance;
        change(&mut changed);
        let derived = compute_contract_address(&changed, &InPlace);
        assert!(derived.is_some_and(|d| d != address), "{name}");
    }
    let mut other_key = instance;
    other_key.public_keys.incoming_viewing_key = Point::GENERATOR;
    assert!(compute_contract_address(&other_key, &InPlace).is_some_and(|d| d != address));

    // The current class id is not part of the address.
    let mut updated = instance;
    updated.current_contract_class_id += Fr::ONE;
    assert_eq!(compute_contract_address(&updated, &InPlace), Some(address));
}

#[test]
fn an_incoming_viewing_key_off_the_curve_has_no_address() {
    let (_, mut instance) = fixture_instance();
    instance.public_keys.incoming_viewing_key.y += Fr::ONE;
    assert_eq!(compute_contract_address(&instance, &InPlace), None);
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

/// Simulates the fixture's first public transaction with each contract instance hint changed by
/// `change`.
fn simulate_with_changed_instances(
    change: fn(&mut ContractInstance),
) -> Result<avm_sim_core::types::TxSimulationResult, SimulationError> {
    let mut inputs = load_inputs(&public_tx_fixtures().remove(0));
    for hint in &mut inputs.hints.contract_instances {
        change(&mut hint.instance);
    }
    let config =
        SimulationConfig { prover_id: inputs.public_inputs.prover_id, ..Default::default() };
    simulate_fast_with_hinted_dbs(&inputs.hints, &config)
}

#[test]
fn a_call_to_an_instance_with_another_current_class_is_rejected() {
    assert!(simulate_with_changed_instances(|_| {}).is_ok());
    assert_eq!(
        simulate_with_changed_instances(|i| i.current_contract_class_id += Fr::ONE).err(),
        Some(SimulationError::InvalidContractInstance(
            "the current class id is not the one the class updates give"
        ))
    );
    assert_eq!(
        simulate_with_changed_instances(|i| i.salt += Fr::ONE).err(),
        Some(SimulationError::InvalidContractInstance("the instance does not derive its address"))
    );
}
