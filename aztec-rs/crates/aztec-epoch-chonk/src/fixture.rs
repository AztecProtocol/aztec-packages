//! Loads an epoch fixture directory as the input of the chonk-epoch program: what the routes share
//! ([`aztec_epoch::fixture`]), each transaction's `chonk_proof`, and what the host makes for the
//! check of their TripleIPA openings: their advice, the IPA proof of their fold and the slopes of
//! its SRS MSM.

use std::format;
use std::path::Path;
use std::string::String;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use std::vec::Vec;

use aztec_crypto::advice::InPlace;
use aztec_epoch::fixture::{Loaded, Timings};
use aztec_epoch::input::Frame;
use aztec_ipa::triple_ipa::{AdvisedOpening, encode_advice};

use crate::ChonkEpoch;

/// The frames of the input of the fixture in `dir`, whose computed blocks must be the node's, for
/// the program's route ([`ChonkEpoch::compiled_in`]).
pub fn load(dir: &Path) -> Result<Vec<Frame>, String> {
    load_timed(dir, &mut Timings::default())
}

/// [`load`], recording the phases of making the input in `timings`.
pub fn load_timed(dir: &Path, timings: &mut Timings) -> Result<Vec<Frame>, String> {
    let route = ChonkEpoch::compiled_in().map_err(|e| format!("a hiding kernel's VK: {e:?}"))?;
    frames_timed(&aztec_epoch::fixture::load_timed(dir, timings)?, &route, timings)
}

/// The frames of the input of `loaded`, whose Chonk proofs `route` verifies.
pub fn frames(loaded: &Loaded, route: &ChonkEpoch) -> Result<Vec<Frame>, String> {
    frames_timed(loaded, route, &mut Timings::default())
}

/// [`frames`], recording the phases of making them in `timings`.
pub fn frames_timed(
    loaded: &Loaded,
    route: &ChonkEpoch,
    timings: &mut Timings,
) -> Result<Vec<Frame>, String> {
    let files = loaded.tx_files(&["chonk_proof"])?;
    let proofs: Vec<&[u8]> = files.iter().map(|f| f[0].as_slice()).collect();
    let openings = advised_openings(loaded, &proofs, route, timings)?;
    let (ipa_proof, ipa_slopes) = ipa_proof(&openings, route, timings)?;
    let assembling = Instant::now();
    let advice: Vec<_> = openings.iter().map(|o| o.advice).collect();
    let txs = files.into_iter().map(|f| f.into_iter().map(Frame::Bytes).collect()).collect();
    let tail = std::vec![
        Frame::Bytes(encode_advice(&advice)),
        Frame::Bytes(ipa_proof),
        Frame::Words(ipa_slopes),
    ];
    let frames = loaded.frames(txs, tail);
    timings.record("assembling the frames", assembling.elapsed());
    frames
}

/// Each Chonk proof's TripleIPA opening as the route checks it: reduced with its claim's
/// commitments left as their terms, with its binding challenge and its advice
/// ([`aztec_ipa::prover::advice`]). The proofs are taken by one thread for each core, and the
/// openings come back in the proofs' order.
fn advised_openings(
    loaded: &Loaded,
    proofs: &[&[u8]],
    route: &ChonkEpoch,
    timings: &mut Timings,
) -> Result<Vec<AdvisedOpening>, String> {
    let kinds: Vec<_> = loaded.header.txs().map(|(_, kind)| kind).collect();
    let openings = timings.time("openings: reduce each Chonk proof, make its advice", || {
        parallel_map(proofs.len(), |i| {
            let proof = aztec_chonk::proof::fields_from_bytes(proofs[i])?;
            let vk = &route.vks[kinds[i].vk_index()];
            let reduced = aztec_chonk::reduce_deferred(vk, &proof, route.oracle, &InPlace)?;
            let advice = aztec_ipa::prover::advice(&reduced.triple_ipa, route.oracle)?;
            let binding = reduced.pairing_terms.binding;
            Ok(AdvisedOpening { opening: reduced.triple_ipa, binding, advice })
        })
        .into_iter()
        .collect::<Result<Vec<_>, aztec_chonk::VerifyError>>()
    });
    openings.map_err(|e| format!("a Chonk proof: {e:?}"))
}

/// `f(0), ..., f(len - 1)`, in that order, computed by one thread for each core, each taking the
/// next index not taken yet. Each thread runs `f` in a rayon pool of its own with one thread:
/// `f` calls arkworks' MSMs, which split into rayon tasks, and on a pool shared by all the
/// threads small MSMs would spend more on handing out tasks, and on their waiting tasks taking
/// other indices' work, than on the multiplications.
fn parallel_map<T: Send>(len: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(len.max(1));
    let next = AtomicUsize::new(0);
    let mut results: Vec<(usize, T)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let pool = rayon::ThreadPoolBuilder::new()
                        .num_threads(1)
                        .build()
                        .unwrap_or_else(|e| panic!("a thread pool: {e}"));
                    let mut done = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= len {
                            return done;
                        }
                        done.push((i, pool.install(|| f(i))));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|_| panic!("a worker thread panicked")))
            .collect()
    });
    results.sort_unstable_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, value)| value).collect()
}

/// The IPA proof of the fold of the advised TripleIPA openings ([`aztec_ipa::prover`]), encoded
/// as the input carries it, and the slopes of the folded claim's SRS MSM, as words; both empty
/// without transactions.
fn ipa_proof(
    openings: &[AdvisedOpening],
    route: &ChonkEpoch,
    timings: &mut Timings,
) -> Result<(Vec<u8>, Vec<u64>), String> {
    if openings.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let folded = timings
        .time("fold the openings", || aztec_ipa::prover::fold_advised(openings, route.oracle))
        .map_err(|e| format!("the Chonk proofs' TripleIPA openings do not fold: {e:?}"))?;
    let polynomial = timings.time("folded polynomial", || folded.polynomial());
    let proof = timings.time("folded IPA proof", || {
        aztec_ipa::prover::prove(&folded.claim, &polynomial, threads)
    });
    let slopes = timings
        .time("slopes of the SRS MSM", || {
            aztec_ipa::prover::folded_claim_slopes(&folded.claim, &proof)
        })
        .map_err(|e| format!("the fold of the Chonk proofs' TripleIPA openings: {e:?}"))?;
    Ok((aztec_ipa::encode_proof(&proof), slopes.into_iter().flatten().collect()))
}
