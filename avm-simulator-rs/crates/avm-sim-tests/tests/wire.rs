//! The wire encodings of the epoch fixture's public transactions' AVM inputs.

use avm_sim_core::types::{AvmProvingInputs, PublicInputs};
use avm_sim_tests::{load_inputs, public_tx_fixtures};

fn fixtures() -> Vec<AvmProvingInputs> {
    let paths = public_tx_fixtures();
    assert!(!paths.is_empty(), "the epoch fixture has no public transaction");
    paths.iter().map(|p| load_inputs(p)).collect()
}

/// Each input's public inputs start from the trees its hints start from, and its hints hold the
/// contracts it calls.
#[test]
fn the_inputs_decode_consistently() {
    for inputs in fixtures() {
        let hints = &inputs.hints;
        assert_eq!(inputs.public_inputs.start_tree_snapshots, hints.starting_tree_roots);
        let tx = &hints.tx;
        let calls = tx.setup_enqueued_calls.len()
            + tx.app_logic_enqueued_calls.len()
            + usize::from(tx.teardown_enqueued_call.is_some());
        assert!(calls > 0);
        assert!(!hints.contract_instances.is_empty());
        assert!(!hints.contract_classes.is_empty());
    }
}

#[test]
fn public_inputs_msgpack_round_trip() {
    for inputs in fixtures() {
        let encoded = avm_sim_wire::encode_public_inputs(&inputs.public_inputs);
        let decoded: PublicInputs = avm_sim_wire::decode_public_inputs(&encoded).expect("decode");
        assert_eq!(decoded, inputs.public_inputs);
    }
}

#[test]
fn proving_inputs_msgpack_round_trip() {
    for inputs in fixtures() {
        let encoded = avm_sim_wire::encode(&inputs);
        let decoded: AvmProvingInputs = avm_sim_wire::decode(&encoded).expect("decode");
        assert_eq!(decoded, inputs);
    }
}

#[test]
fn proving_inputs_guest_encoding_round_trip() {
    for inputs in fixtures() {
        let encoded = avm_sim_guest::codec::encode(&inputs).expect("encode");
        let decoded: AvmProvingInputs = avm_sim_guest::codec::decode(&encoded).expect("decode");
        assert_eq!(decoded, inputs);
    }
}
