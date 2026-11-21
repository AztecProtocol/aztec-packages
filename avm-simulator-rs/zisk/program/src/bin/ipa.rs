//! The IPA check as a ZisK program (`avm_sim_ipa`). It reads the number of claims, then each claim
//! with its IPA proof (`avm_sim_ipa::decode`), verifies them, one with `avm_sim_ipa::verify` and
//! several as one batch with `avm_sim_ipa::verify_batch`, and commits the claims' digest
//! (`avm_sim_ipa::digest`) as its public output. A claim that does not verify panics, so no valid
//! proof of the execution exists.
//!
//! The SRS points are compiled in. Field inverses come from ZisK's free calls, as in the other
//! programs.
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[path = "../free_calls.rs"]
mod free_calls;
#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;

use free_calls::FreeCalls;

fn main() {
    let count = ziskos::io::read_slice();
    let count = u64::from_le_bytes(count.try_into().expect("the number of claims is not 8 bytes"));
    let claims: Vec<&[u8]> = (0..count).map(|_| ziskos::io::read_slice()).collect();
    let digest = avm_sim_ipa::verify_encoded(&claims, &FreeCalls)
        .unwrap_or_else(|e| panic!("IPA verification failed: {e:?}"));
    ziskos::io::commit_slice(&digest);
}
