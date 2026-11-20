//! Level 3: the generic guest gives the same result as a direct simulation.

use std::path::PathBuf;

use avm_sim_core::BatchCache;
use avm_sim_guest::advice::InPlace;
use avm_sim_guest::{
    GuestError, GuestInput, codec, decode_input, encode_input, simulate, simulate_transaction,
    simulate_transaction_in_batch, summarize_batch, summarize_output,
};
use avm_sim_tests::{
    CORPUS_DIR_VAR, check_guest_equivalence, corpus_inputs, load_inputs, public_tx_fixtures,
};

#[test]
fn guest_matches_direct_simulation_on_the_fixture() {
    for tx in public_tx_fixtures() {
        if let Err(differences) = check_guest_equivalence(&tx) {
            panic!("{}: {differences:#?}", tx.display());
        }
    }
}

/// The encoded inputs of the transactions of `paths`, made for one batch in that order.
fn batch_words(paths: &[PathBuf]) -> Vec<Vec<u64>> {
    let mut batch = BatchCache::default();
    paths
        .iter()
        .map(|path| {
            let input = GuestInput::from_proving_inputs_in_batch(
                load_inputs(path),
                None,
                false,
                &mut batch,
            )
            .unwrap();
            codec::from_bytes(&encode_input(&input).unwrap()).unwrap()
        })
        .collect()
}

fn summarize(words: &[Vec<u64>]) -> Result<[u8; avm_sim_guest::SUMMARY_BYTES], GuestError> {
    let inputs: Vec<&[u64]> = words.iter().map(Vec::as_slice).collect();
    summarize_batch(&inputs, &InPlace)
}

fn summary_alone(path: &PathBuf) -> [u8; avm_sim_guest::SUMMARY_BYTES] {
    let words = batch_words(std::slice::from_ref(path));
    summarize_output(&simulate(&decode_input(&words[0]).unwrap()).unwrap())
}

#[test]
fn a_batch_summarizes_as_its_first_transaction() {
    let fixture = public_tx_fixtures().remove(0);
    let copies = batch_words(&[fixture.clone(), fixture.clone(), fixture.clone()]);
    assert_eq!(summarize(&copies), Ok(summary_alone(&fixture)));
    assert_eq!(summarize(&[]), Err(GuestError::InvalidInput));

    // With a corpus, a batch of two different transactions summarizes as the first one.
    let Some(dir) = std::env::var_os(CORPUS_DIR_VAR) else {
        return;
    };
    let other = corpus_inputs(&PathBuf::from(dir))[0].clone();
    assert_ne!(summary_alone(&other), summary_alone(&fixture));
    let pair = [other.clone(), fixture.clone()];
    assert_eq!(summarize(&batch_words(&pair)), Ok(summary_alone(&other)));
    let pair = [fixture.clone(), other];
    assert_eq!(summarize(&batch_words(&pair)), Ok(summary_alone(&fixture)));
}

/// In a batch of the whole corpus, the inputs leave out the classes that earlier transactions
/// retrieved, and every transaction gives the result it gives alone.
#[test]
fn a_batch_shares_bytecodes_without_changing_any_result() {
    let Some(dir) = std::env::var_os(CORPUS_DIR_VAR) else {
        eprintln!("{CORPUS_DIR_VAR} is not set: skipping the corpus batch test");
        return;
    };
    let mut recorded = BatchCache::default();
    let mut replayed = BatchCache::default();
    let (mut bytes_alone, mut bytes_in_batch) = (0, 0);
    for path in corpus_inputs(&PathBuf::from(dir)) {
        let inputs = load_inputs(&path);
        let alone = GuestInput::from_proving_inputs(inputs.clone(), None, false).unwrap();
        let in_batch =
            GuestInput::from_proving_inputs_in_batch(inputs, None, false, &mut recorded).unwrap();
        bytes_alone += encode_input(&alone).unwrap().len();
        bytes_in_batch += encode_input(&in_batch).unwrap().len();
        assert_eq!(
            simulate_transaction_in_batch(&in_batch, &InPlace, &mut replayed),
            simulate_transaction(&alone, &InPlace),
            "{}",
            path.display()
        );
    }
    assert!(bytes_in_batch < bytes_alone, "{bytes_in_batch} bytes in a batch, {bytes_alone} alone");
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
