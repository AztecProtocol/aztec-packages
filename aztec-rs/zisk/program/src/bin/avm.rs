//! The AVM simulator's generic guest as a ZisK program. It reads the number of transactions of a
//! batch, then each transaction's encoded `GuestInput` (`avm_guest::encode_input`, made for the
//! batch) as 64-bit words. It simulates the transactions in order, sharing the bytecodes they
//! retrieve, and commits a summary of the first result (`avm_guest::summarize_output`) as the
//! public outputs. ZisK has at most 64 public output words of 32 bits, so the whole encoded
//! `GuestOutput` does not fit.
//! A guest error panics, so the program exits with a non-zero code and no valid proof of it exists;
//! a transaction revert is not an error, the revert code reports it.
//!
//! Advised values (field inverses, see `avm_guest::advice`) come from ZisK's free calls: the
//! emulator computes them natively when the guest asks, and the simulator checks them.
//!
//! **Unconstrained**: the simulation trusts the DB answers of its input (see `avm-guest`).
//!
//! With the `no-dma` feature, the C memory functions run as ordinary instructions instead of ZisK's
//! DMA precompiles (see `mem.rs`).
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[path = "../free_calls.rs"]
mod free_calls;
#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;
#[path = "../words.rs"]
mod words;

use avm_guest::GuestError;
use free_calls::FreeCalls;

fn check<T>(result: Result<T, GuestError>) -> T {
    result.unwrap_or_else(|e| panic!("aztec-rs guest error {}: {e:?}", e.code()))
}

/// The input's first frame: the number of transactions, a little-endian `u64`.
fn transactions(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes.try_into().expect("the number of transactions is not 8 bytes"))
}

fn main() {
    let transactions = transactions(ziskos::io::read_slice());
    let inputs: Vec<&[u64]> =
        (0..transactions).map(|_| words::as_words(ziskos::io::read_slice())).collect();
    let summary = check(avm_guest::summarize_batch(&inputs, &FreeCalls));
    ziskos::io::commit_slice(&summary);
}
