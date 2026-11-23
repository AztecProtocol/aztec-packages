//! The AVM simulator's generic guest as an SP1 program. It reads the number of transactions of a
//! batch, then each transaction's encoded `GuestInput` (`avm_guest::encode_input`, made for the
//! batch) as 64-bit words. It simulates the transactions in order, sharing the bytecodes they
//! retrieve, and commits a summary of the first result (`avm_guest::summarize_output`) as the
//! public values. A guest error panics, so the program exits with a non-zero code and no valid
//! proof of it exists; a transaction revert is not an error, the revert code reports it.
//!
//! Advised values (field inverses, see `avm_guest::advice`) are computed in SP1's unconstrained
//! mode and checked by the simulator.
//!
//! **Unconstrained**: the simulation trusts the DB answers of its input (see `avm-guest`).
#![no_main]
sp1_zkvm::entrypoint!(main);

#[path = "../unconstrained.rs"]
mod unconstrained;
#[path = "../words.rs"]
mod words;

use avm_guest::GuestError;
use unconstrained::Unconstrained;

fn check<T>(result: Result<T, GuestError>) -> T {
    result.unwrap_or_else(|e| panic!("aztec-rs guest error {}: {e:?}", e.code()))
}

/// The input's first frame: the number of transactions, a little-endian `u64`.
fn transactions(bytes: Vec<u8>) -> u64 {
    u64::from_le_bytes(bytes.try_into().expect("the number of transactions is not 8 bytes"))
}

pub fn main() {
    let transactions = transactions(sp1_zkvm::io::read_vec());
    let frames: Vec<Vec<u8>> = (0..transactions).map(|_| sp1_zkvm::io::read_vec()).collect();
    let inputs: Vec<&[u64]> = frames.iter().map(|frame| words::as_words(frame)).collect();
    let summary = check(avm_guest::summarize_batch(&inputs, &Unconstrained));
    sp1_zkvm::io::commit_slice(&summary);
}
