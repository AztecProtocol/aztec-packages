//! The honk-epoch program as an SP1 program (`avm_sim_epoch` on the route of `avm_sim_epoch_honk`).
//! It reads the epoch's input frame by frame (`avm_sim_epoch::input`), verifies the tx base proofs
//! against the compiled-in tx base VKs and their IPA claims through their fold, whose IPA proof the
//! input carries, ties the public transactions to their kernels, runs the state transition on the
//! world-state trees and the archive, opens the checkpoints' blobs, and commits the output's
//! Keccak-256 digest as its public values. A rejected epoch panics, so no valid proof of the
//! execution exists.
//!
//! Field inverses are computed in SP1's unconstrained mode, the pairing check uses
//! `substrate-bn-succinct-rs`, and Keccak-f runs on SP1's precompile, as in the Honk verifier's
//! program. The blobs' BLS12-381 arithmetic runs on SP1's BLS12-381 field and curve precompiles and
//! its 256-bit modular multiplication.
//!
//! The `cycle-tracker-report-*` lines attribute the cycles of parsing and hashing the tx base VKs
//! in SP1's execution report.
//!
//! **Partly unconstrained**: the simulations trust their contract DB answers (see `avm-sim-guest`);
//! their world-state reads are checked against the trees.
#![no_main]
sp1_zkvm::entrypoint!(main);

#[path = "../pairing.rs"]
mod pairing;
#[path = "../unconstrained.rs"]
mod unconstrained;
#[path = "../words.rs"]
mod words;

use avm_sim_epoch::input::Frames;
use pairing::Sp1Pairing;
use unconstrained::Unconstrained;

/// The input's frames, each read into memory SP1 aligns for words and kept for the whole run.
struct Sp1Frames;

impl Frames<'static> for Sp1Frames {
    fn bytes(&mut self) -> Option<&'static [u8]> {
        Some(sp1_zkvm::io::read_vec().leak())
    }

    fn words(&mut self) -> Option<&'static [u64]> {
        Some(words::as_words(sp1_zkvm::io::read_vec().leak()))
    }
}

pub fn main() {
    let pairing = Sp1Pairing::new();
    println!("cycle-tracker-report-start: tx base vks");
    let route = avm_sim_epoch_honk::HonkEpoch::compiled_in()
        .unwrap_or_else(|e| panic!("epoch program failed: a tx base VK: {e:?}"));
    println!("cycle-tracker-report-end: tx base vks");
    let digest = avm_sim_epoch::run_frames(&mut Sp1Frames, &route, &pairing, &Unconstrained)
        .unwrap_or_else(|e| panic!("epoch program failed: {e:?}"));
    sp1_zkvm::io::commit_slice(&digest);
}
