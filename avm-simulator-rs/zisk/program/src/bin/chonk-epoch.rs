//! The chonk-epoch program as a ZisK program (`avm_sim_epoch` on the route of
//! `avm_sim_epoch_chonk`). It reads the epoch's input frame by frame (`avm_sim_epoch::input`),
//! verifies the transactions' Chonk proofs, with SHA-256 transcripts, against the compiled-in hiding
//! kernels' VKs, without tx bases, and their TripleIPA openings through their fold, with the
//! claims' commitments, the folded claim's IPA proof and its SRS MSM's slopes from the input,
//! computes their tx hashes as the node does (SHA-256), ties
//! the public transactions to their kernels, runs the state transition on the world-state trees
//! and the archive, opens the checkpoints' blobs, and commits the output's Keccak-256 digest as its
//! public output. A rejected epoch panics, so no valid proof of the execution exists.
//!
//! Field inverses come from ZisK's free calls, the pairing check from ziskos's BN254 pairing, and
//! SHA-256 and Keccak-f from ZisK's precompiles, as in the Chonk verifier's program; the folded
//! claim's SRS MSM takes its slopes from the input, as in the honk-epoch program. The blobs'
//! BLS12-381 arithmetic runs on ZisK's BLS12-381 curve and 256- and 384-bit modular arithmetic
//! precompiles.
//!
//! **Partly unconstrained**: the simulations trust their contract DB answers (see `avm-sim-guest`);
//! their world-state reads are checked against the trees.
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[path = "../free_calls.rs"]
mod free_calls;
#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;
#[path = "../pairing.rs"]
mod pairing;
#[path = "../words.rs"]
mod words;

use avm_sim_epoch::input::Frames;
use free_calls::FreeCalls;
use pairing::ZiskPairing;

/// The input's frames, where ZisK maps them.
struct ZiskFrames;

impl Frames<'static> for ZiskFrames {
    fn bytes(&mut self) -> Option<&'static [u8]> {
        Some(ziskos::io::read_slice())
    }

    fn words(&mut self) -> Option<&'static [u64]> {
        Some(words::as_words(ziskos::io::read_slice()))
    }
}

fn main() {
    let route = avm_sim_epoch_chonk::ChonkEpoch::compiled_in()
        .unwrap_or_else(|e| panic!("epoch program failed: a hiding kernel's VK: {e:?}"));
    let digest = avm_sim_epoch::run_frames(&mut ZiskFrames, &route, &ZiskPairing, &FreeCalls)
        .unwrap_or_else(|e| panic!("epoch program failed: {e:?}"));
    ziskos::io::commit_slice(&digest);
}
