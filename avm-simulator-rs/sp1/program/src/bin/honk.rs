//! The Keccak UltraHonk rollup verifier as an SP1 program. It reads the number of proofs (8
//! little-endian bytes), then for each proof its VK, its public inputs and the proof, as bb writes
//! them (`avm_sim_honk::batch`), verifies them up to their IPA claims, and commits the batch's
//! digest (`avm_sim_honk::batch::digest`) as its public values. A rejected proof panics, so no
//! valid proof of the execution exists.
//!
//! Field inverses are computed in SP1's unconstrained mode, as in the AVM program, the pairing
//! check uses `substrate-bn-succinct-rs`, which runs on SP1's BN254 precompiles, and Keccak-f runs
//! on SP1's precompile.
#![no_main]
sp1_zkvm::entrypoint!(main);

#[path = "../pairing.rs"]
mod pairing;
#[path = "../unconstrained.rs"]
mod unconstrained;

use pairing::Sp1Pairing;
use unconstrained::Unconstrained;

pub fn main() {
    let count = sp1_zkvm::io::read_vec();
    let count = u64::from_le_bytes(count.try_into().expect("the number of proofs is not 8 bytes"));
    let frames: Vec<[Vec<u8>; 3]> = (0..count)
        .map(|_| [sp1_zkvm::io::read_vec(), sp1_zkvm::io::read_vec(), sp1_zkvm::io::read_vec()])
        .collect();
    let batch: Vec<(&[u8], &[u8], &[u8])> = frames
        .iter()
        .map(|[vk, pi, proof]| (vk.as_slice(), pi.as_slice(), proof.as_slice()))
        .collect();
    let pairing = Sp1Pairing::new();
    println!("cycle-tracker-report-start: verify");
    let digest = avm_sim_honk::batch::verify_encoded(&batch, &pairing, &Unconstrained)
        .unwrap_or_else(|e| panic!("Honk verification failed: {e:?}"));
    println!("cycle-tracker-report-end: verify");
    sp1_zkvm::io::commit_slice(&digest);
}
