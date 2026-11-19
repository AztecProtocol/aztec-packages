//! Level 3: the generic guest gives the same result as a direct simulation.

use std::path::PathBuf;

use avm_sim_guest::advice::InPlace;
use avm_sim_guest::{
    GuestError, GuestInput, codec, decode_input, encode_input, simulate, summarize_batch,
    summarize_output,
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

fn guest_words(path: &std::path::Path) -> Vec<u64> {
    let guest_input = GuestInput::from_proving_inputs(load_inputs(path), None, false).unwrap();
    codec::from_bytes(&encode_input(&guest_input).unwrap()).unwrap()
}

fn summary_of(words: &[u64]) -> [u8; avm_sim_guest::SUMMARY_BYTES] {
    summarize_output(&simulate(&decode_input(words).unwrap()).unwrap())
}

#[test]
fn a_batch_summarizes_as_its_first_transaction() {
    let fixture = guest_words(&minimal_tx_fixture());
    assert_eq!(summarize_batch(&[&fixture], 3, &InPlace), Ok(summary_of(&fixture)));
    assert_eq!(summarize_batch(&[&fixture], 0, &InPlace), Err(GuestError::InvalidInput));
    assert_eq!(summarize_batch(&[], 1, &InPlace), Err(GuestError::InvalidInput));

    // With a corpus, a batch of two different transactions summarizes as the first one.
    let Some(dir) = std::env::var_os(CORPUS_DIR_VAR) else {
        return;
    };
    let other = guest_words(&corpus_inputs(&PathBuf::from(dir))[0]);
    assert_ne!(summary_of(&other), summary_of(&fixture));
    assert_eq!(summarize_batch(&[&other, &fixture], 2, &InPlace), Ok(summary_of(&other)));
    assert_eq!(summarize_batch(&[&fixture, &other], 2, &InPlace), Ok(summary_of(&fixture)));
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
