//! Contract instances: every instance the node recorded derives its address.

use std::path::{Path, PathBuf};

use avm_sim_core::constants::MAX_PROTOCOL_CONTRACTS;
use avm_sim_core::crypto::advice::InPlace;
use avm_sim_core::hashing::compute_contract_address;
use avm_sim_core::types::{AztecAddress, ContractInstance, ExecutionHints};
use avm_sim_core::{Fr, Point};
use avm_sim_tests::{CORPUS_DIR_VAR, corpus_inputs, load_inputs, testdata_dir};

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

/// The AVM inputs of an epoch fixture's public transactions.
fn epoch_fixture_inputs(dir: &Path) -> Vec<PathBuf> {
    let mut inputs: Vec<PathBuf> = std::fs::read_dir(dir.join("txs"))
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path().join("avm_inputs.bin")))
        .filter(|p| p.exists())
        .collect();
    inputs.sort();
    inputs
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
    let mut inputs = epoch_fixture_inputs(&testdata_dir().join("epoch"));
    if let Some(dir) = std::env::var_os("AVM_SIM_EPOCH_FIXTURE") {
        inputs.extend(epoch_fixture_inputs(&PathBuf::from(dir)));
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
    let path = epoch_fixture_inputs(&testdata_dir().join("epoch")).remove(0);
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
