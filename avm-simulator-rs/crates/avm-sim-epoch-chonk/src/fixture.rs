//! Loads an epoch fixture directory as the input of the chonk-epoch program: what the routes share
//! ([`avm_sim_epoch::fixture`]), each transaction's `chonk_proof`, and the IPA proof of the fold of
//! their TripleIPA openings with the slopes of its SRS MSM, which the host makes.

use std::format;
use std::path::Path;
use std::string::String;
use std::vec::Vec;

use avm_sim_crypto::advice::InPlace;
use avm_sim_epoch::fixture::Loaded;
use avm_sim_epoch::input::Frame;

use crate::ChonkEpoch;

/// The frames of the input of the fixture in `dir`, whose computed blocks must be the node's, for
/// the program's route ([`ChonkEpoch::compiled_in`]).
pub fn load(dir: &Path) -> Result<Vec<Frame>, String> {
    let route = ChonkEpoch::compiled_in().map_err(|e| format!("a hiding kernel's VK: {e:?}"))?;
    frames(&avm_sim_epoch::fixture::load(dir)?, &route)
}

/// The frames of the input of `loaded`, whose Chonk proofs `route` verifies.
pub fn frames(loaded: &Loaded, route: &ChonkEpoch) -> Result<Vec<Frame>, String> {
    let files = loaded.tx_files(&["chonk_proof"])?;
    let proofs: Vec<&[u8]> = files.iter().map(|f| f[0].as_slice()).collect();
    let (ipa_proof, ipa_slopes) = ipa_proof(loaded, &proofs, route)?;
    let txs = files.into_iter().map(|f| f.into_iter().map(Frame::Bytes).collect()).collect();
    loaded.frames(txs, std::vec![Frame::Bytes(ipa_proof), Frame::Words(ipa_slopes)])
}

/// The IPA proof of the fold of the Chonk proofs' TripleIPA openings ([`avm_sim_ipa::prover`]),
/// encoded as the input carries it, and the slopes of the folded claim's SRS MSM, as words; both
/// empty without transactions.
fn ipa_proof(
    loaded: &Loaded,
    proofs: &[&[u8]],
    route: &ChonkEpoch,
) -> Result<(Vec<u8>, Vec<u64>), String> {
    if proofs.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let openings = loaded
        .header
        .txs()
        .zip(proofs)
        .map(|((_, kind), proof)| {
            let proof = avm_sim_chonk::proof::fields_from_bytes(proof)?;
            let vk = &route.vks[kind.vk_index()];
            Ok(avm_sim_chonk::reduce(vk, &proof, route.oracle, &InPlace)?.triple_ipa)
        })
        .collect::<Result<Vec<_>, avm_sim_chonk::VerifyError>>()
        .map_err(|e| format!("a Chonk proof: {e:?}"))?;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let proof = avm_sim_ipa::prover::prove_folded_triple_ipa(&openings, route.oracle, threads)
        .map_err(|e| format!("the Chonk proofs' TripleIPA openings do not fold: {e:?}"))?;
    let slopes = avm_sim_ipa::prover::folded_triple_ipa_slopes(&openings, route.oracle, &proof)
        .map_err(|e| format!("the fold of the Chonk proofs' TripleIPA openings: {e:?}"))?;
    Ok((avm_sim_ipa::encode_proof(&proof), slopes.into_iter().flatten().collect()))
}
