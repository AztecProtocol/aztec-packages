use avm_sim_tests::{check_parity, public_tx_fixtures};

#[test]
fn the_fixtures_public_txs_match_their_public_inputs_and_the_cpp_results() {
    let txs = public_tx_fixtures();
    assert!(!txs.is_empty());
    for tx in &txs {
        if let Err(differences) = check_parity(tx) {
            panic!("{}: {differences:#?}", tx.display());
        }
    }
}
