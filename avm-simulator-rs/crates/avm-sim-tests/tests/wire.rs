use avm_sim_core::types::{AvmProvingInputs, MerkleTreeId, PublicInputs};
use avm_sim_tests::{load_inputs, minimal_tx_fixture};

#[test]
fn minimal_tx_decodes_with_expected_hint_counts() {
    let inputs = load_inputs(&minimal_tx_fixture());
    let hints = &inputs.hints;
    let tx = &hints.tx;
    assert!(tx.setup_enqueued_calls.is_empty());
    assert_eq!(tx.app_logic_enqueued_calls.len(), 1);
    assert!(tx.teardown_enqueued_call.is_none());
    assert_eq!(tx.non_revertible_accumulated_data.nullifiers.len(), 1);

    assert_eq!(hints.contract_instances.len(), 1);
    assert_eq!(hints.contract_classes.len(), 1);
    assert_eq!(hints.bytecode_commitments.len(), 1);
    assert_eq!(hints.get_sibling_path_hints.len(), 3);
    assert_eq!(hints.get_previous_value_index_hints.len(), 4);
    assert_eq!(hints.get_leaf_preimage_hints_public_data_tree.len(), 2);
    assert_eq!(hints.get_leaf_preimage_hints_nullifier_tree.len(), 1);
    assert_eq!(hints.sequential_insert_hints_public_data_tree.len(), 1);
    assert_eq!(hints.sequential_insert_hints_nullifier_tree.len(), 1);
    assert!(hints.append_leaves_hints.is_empty());
    assert_eq!(hints.create_checkpoint_hints.len(), 1);
    assert_eq!(hints.commit_checkpoint_hints.len(), 1);
    assert!(hints.revert_checkpoint_hints.is_empty());
    assert_eq!(hints.contract_db_create_checkpoint_hints.len(), 1);
    assert_eq!(hints.contract_db_commit_checkpoint_hints.len(), 1);
    assert!(hints.contract_db_revert_checkpoint_hints.is_empty());

    assert_eq!(
        hints.sequential_insert_hints_nullifier_tree[0].tree_id,
        MerkleTreeId::NullifierTree
    );
    assert_eq!(hints.starting_tree_roots.nullifier_tree.next_available_leaf_index, 129);
    assert_eq!(inputs.public_inputs.start_tree_snapshots, hints.starting_tree_roots);
    assert_eq!(inputs.public_inputs.end_gas_used.l2_gas, 540075);
    assert_eq!(inputs.public_inputs.accumulated_data_array_lengths.public_data_writes, 1);
}

#[test]
fn public_inputs_msgpack_round_trip() {
    let inputs = load_inputs(&minimal_tx_fixture());
    let encoded = avm_sim_wire::encode_public_inputs(&inputs.public_inputs);
    let decoded: PublicInputs = avm_sim_wire::decode_public_inputs(&encoded).expect("decode");
    assert_eq!(decoded, inputs.public_inputs);
}

#[test]
fn proving_inputs_msgpack_round_trip() {
    let inputs = load_inputs(&minimal_tx_fixture());
    let encoded = avm_sim_wire::encode(&inputs);
    let decoded: AvmProvingInputs = avm_sim_wire::decode(&encoded).expect("decode");
    assert_eq!(decoded, inputs);
}

#[test]
fn proving_inputs_guest_encoding_round_trip() {
    let inputs = load_inputs(&minimal_tx_fixture());
    let encoded = avm_sim_guest::codec::encode(&inputs).expect("encode");
    let decoded: AvmProvingInputs = avm_sim_guest::codec::decode(&encoded).expect("decode");
    assert_eq!(decoded, inputs);
}
