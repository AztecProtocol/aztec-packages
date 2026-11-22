//! Loads an epoch fixture directory as the input of the honk-epoch programs: what the routes share
//! ([`avm_sim_epoch::fixture`]), each transaction's tx base `public_inputs` and `proof`, and the
//! IPA proof of the fold of their IPA claims with the slopes of its SRS MSM, which the host makes.

use std::format;
use std::path::Path;
use std::string::String;
use std::vec::Vec;

use avm_sim_epoch::fixture::Loaded;
use avm_sim_epoch::input::Frame;

/// The frames of the input of the fixture in `dir`, whose computed blocks must be the node's.
pub fn load(dir: &Path) -> Result<Vec<Frame>, String> {
    frames(&avm_sim_epoch::fixture::load(dir)?)
}

/// The frames of the input of `loaded`.
pub fn frames(loaded: &Loaded) -> Result<Vec<Frame>, String> {
    let files = loaded.tx_files(&["public_inputs", "proof"])?;
    let proofs: Vec<&[u8]> = files.iter().map(|f| f[1].as_slice()).collect();
    let (ipa_proof, ipa_slopes) = ipa_proof(&proofs)?;
    let txs = files.into_iter().map(|f| f.into_iter().map(Frame::Bytes).collect()).collect();
    loaded.frames(txs, std::vec![Frame::Bytes(ipa_proof), Frame::Words(ipa_slopes)])
}

/// The IPA proof of the fold of the tx base proofs' IPA claims ([`avm_sim_ipa::prover`]), encoded
/// as the input carries it, and the slopes of the folded claim's SRS MSM, as words; both empty
/// without transactions.
fn ipa_proof(proofs: &[&[u8]]) -> Result<(Vec<u8>, Vec<u64>), String> {
    if proofs.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let decoded = proofs
        .iter()
        .map(|proof| avm_sim_ipa::encode_tx_base_proof(proof).and_then(|e| avm_sim_ipa::decode(&e)))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("a tx base proof's IPA claim: {e:?}"))?;
    let claims: Vec<_> = decoded.iter().map(|(claim, proof)| (*claim, proof.as_slice())).collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let proof = avm_sim_ipa::prover::prove_folded(&claims, threads)
        .map_err(|e| format!("the tx base proofs' IPA claims do not fold: {e:?}"))?;
    let slopes = avm_sim_ipa::prover::folded_slopes(&claims, &proof)
        .map_err(|e| format!("the fold of the tx base proofs' IPA claims: {e:?}"))?;
    Ok((avm_sim_ipa::encode_proof(&proof), slopes.into_iter().flatten().collect()))
}
