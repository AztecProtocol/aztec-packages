//! The Keccak UltraHonk rollup verifier as a ZisK program. It reads the number of proofs, then for
//! each proof its VK, its public inputs and the proof, as bb writes them (`avm_sim_honk::batch`),
//! verifies them up to their IPA claims, and commits the batch's digest
//! (`avm_sim_honk::batch::digest`) as its public output. A rejected proof panics, so no valid
//! proof of the execution exists.
//!
//! Field inverses come from ZisK's free calls, as in the AVM program, the pairing check from
//! ziskos's BN254 pairing, and Keccak-f from ZisK's precompile.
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

use free_calls::FreeCalls;
use pairing::ZiskPairing;

fn main() {
    let count = ziskos::io::read_slice();
    let count = u64::from_le_bytes(count.try_into().expect("the number of proofs is not 8 bytes"));
    let batch: Vec<(&[u8], &[u8], &[u8])> = (0..count)
        .map(|_| (ziskos::io::read_slice(), ziskos::io::read_slice(), ziskos::io::read_slice()))
        .collect();
    let digest = avm_sim_honk::batch::verify_encoded(&batch, &ZiskPairing, &FreeCalls)
        .unwrap_or_else(|e| panic!("Honk verification failed: {e:?}"));
    ziskos::io::commit_slice(&digest);
}
