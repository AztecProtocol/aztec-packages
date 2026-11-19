//! Level 3: the generic guest gives the same result as a direct simulation.

use std::path::PathBuf;

use avm_sim_guest::advice::InPlace;
use avm_sim_guest::{
    GuestError, GuestInput, codec, decode_input, encode_input, simulate, summarize_output,
    summarize_repeated,
};
use avm_sim_tests::{
    CORPUS_DIR_VAR, check_guest_equivalence, corpus_inputs, load_inputs, minimal_tx_fixture,
};

#[test]
fn guest_matches_direct_simulation_on_the_fixture() {
    if let Err(differences) = check_guest_equivalence(&minimal_tx_fixture()) {
        panic!("{differences:#?}");
    }
}

#[test]
fn a_repeated_simulation_summarizes_as_one() {
    let inputs = load_inputs(&minimal_tx_fixture());
    let guest_input = GuestInput::from_proving_inputs(inputs, None, false).unwrap();
    let words = codec::from_bytes(&encode_input(&guest_input).unwrap()).unwrap();
    let once = summarize_output(&simulate(&decode_input(&words).unwrap()).unwrap());

    assert_eq!(summarize_repeated(&words, 3, &InPlace), Ok(once));
    assert_eq!(summarize_repeated(&words, 0, &InPlace), Err(GuestError::InvalidInput));
}

#[test]
fn guest_matches_direct_simulation_on_the_corpus() {
    let Some(dir) = std::env::var_os(CORPUS_DIR_VAR) else {
        eprintln!(
            "{CORPUS_DIR_VAR} is not set: skipping the corpus guest test (see scripts/gen_corpus.sh)"
        );
        return;
    };
    let mut failures = Vec::new();
    for input in corpus_inputs(&PathBuf::from(dir)) {
        if let Err(differences) = check_guest_equivalence(&input) {
            eprintln!("FAIL {}: {differences:#?}", input.display());
            failures.push(input);
        }
    }
    assert!(failures.is_empty(), "guest differs on {failures:?}");
}
