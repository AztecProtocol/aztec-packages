use avm_sim_core::simulate_fast_with_hinted_dbs;
use avm_sim_core::types::{RevertCode, SimulationConfig};
use avm_sim_tests::{load_inputs, minimal_tx_fixture, read, testdata_dir};

#[test]
fn minimal_tx_public_inputs_match_the_fixture() {
    let inputs = load_inputs(&minimal_tx_fixture());
    let config = SimulationConfig {
        prover_id: inputs.public_inputs.prover_id,
        skip_fee_enforcement: false,
        collect_public_inputs: true,
    };
    let result =
        simulate_fast_with_hinted_dbs(&inputs.hints, &config).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(result.revert_code, RevertCode::Ok);
    let public_inputs = result.public_inputs.unwrap_or_default();
    assert_eq!(public_inputs, inputs.public_inputs);
}

#[test]
fn minimal_tx_matches_the_cpp_result() {
    let inputs = load_inputs(&minimal_tx_fixture());
    let cpp = avm_sim_wire::decode_tx_simulation_result(&read(
        &testdata_dir().join("minimal_tx.cpp_result.bin"),
    ))
    .unwrap_or_else(|e| panic!("{e}"));
    let config =
        SimulationConfig { prover_id: inputs.public_inputs.prover_id, ..Default::default() };
    let result =
        simulate_fast_with_hinted_dbs(&inputs.hints, &config).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(result.gas_used, cpp.gas_used);
    assert_eq!(result.revert_code, cpp.revert_code);
    assert_eq!(result.public_tx_effect, cpp.public_tx_effect);
    assert_eq!(result.instructions_executed, cpp.instructions_executed);
}
