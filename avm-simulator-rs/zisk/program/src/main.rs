//! The AVM simulator's generic guest as a ZisK program. It reads a header, the number of
//! transactions and a repetition count, then each transaction's encoded `GuestInput`
//! (`avm_sim_guest::encode_input`) as 64-bit words. It simulates the transactions in order, as a
//! batch of them would, that many times over, and commits a summary of the first result
//! (`avm_sim_guest::summarize_output`) as the public outputs. ZisK has at most 64 public output
//! words of 32 bits, so the whole encoded `GuestOutput` does not fit.
//! A guest error panics, so the program exits with a non-zero code and no valid proof of it exists;
//! a transaction revert is not an error, the revert code reports it.
//!
//! Advised values (field inverses, see `avm_sim_guest::advice`) come from ZisK's free calls: the
//! emulator computes them natively when the guest asks, and the simulator checks them.
//!
//! **Unconstrained**: the simulation trusts the DB answers of its input (see `avm-sim-guest`).
//!
//! With the `no-dma` feature, the C memory functions run as ordinary instructions instead of ZisK's
//! DMA precompiles (see `mem.rs`).
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[cfg(feature = "no-dma")]
mod mem;

use avm_sim_guest::GuestError;
use avm_sim_guest::advice::{Advisor, Request};
use ziskos::zisklib::{ModInvResult, fcall_uint256_inv_mod};

/// Obtains advised values from ZisK's free calls, which the emulator computes outside the proof.
/// ZisK runs no other code outside the proof, so a request without a free call is computed in place.
struct FreeCalls;

impl Advisor for FreeCalls {
    fn advise(&self, request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        match request {
            Request::InverseMod { value, modulus } => {
                // Without an inverse, `out` stays zero and the check rejects it.
                if let ModInvResult::Inverse(inverse) = fcall_uint256_inv_mod(value, modulus) {
                    for (chunk, limb) in out.chunks_exact_mut(8).zip(inverse) {
                        chunk.copy_from_slice(&limb.to_le_bytes());
                    }
                }
            }
            _ => compute(out),
        }
    }
}

fn check<T>(result: Result<T, GuestError>) -> T {
    result.unwrap_or_else(|e| panic!("avm-sim guest error {}: {e:?}", e.code()))
}

/// `bytes` as the 64-bit words it holds, where they are. ZisK maps each input at an address
/// aligned for words, so the words of an encoded input need no copy.
fn as_words(bytes: &[u8]) -> &[u64] {
    assert!(
        bytes.len().is_multiple_of(8) && bytes.as_ptr().cast::<u64>().is_aligned(),
        "the input is not whole words aligned for them"
    );
    // SAFETY: the pointer is aligned for `u64` and valid for reading `bytes.len()` bytes, which is
    // `bytes.len() / 8` words; any eight bytes are a valid `u64`, and the slice borrows `bytes`.
    unsafe { core::slice::from_raw_parts(bytes.as_ptr().cast(), bytes.len() / 8) }
}

/// The input's first frame: the number of transactions, then the repetition count.
fn header(bytes: &[u8]) -> (u64, u64) {
    let [transactions, times] = as_words(bytes).try_into().expect("the header is not two words");
    (transactions, times)
}

fn main() {
    let (transactions, times) = header(ziskos::io::read_slice());
    let inputs: Vec<&[u64]> =
        (0..transactions).map(|_| as_words(ziskos::io::read_slice())).collect();
    let summary = check(avm_sim_guest::summarize_batch(&inputs, times, &FreeCalls));
    ziskos::io::commit_slice(&summary);
}
