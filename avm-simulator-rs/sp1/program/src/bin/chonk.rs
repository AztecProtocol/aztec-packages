//! The Chonk verifier as an SP1 program. It reads the number of proofs (8 little-endian bytes),
//! then for each proof the hiding kernel's VK and the proof, both as bb writes them
//! (`avm_sim_chonk::batch`), verifies them up to their TripleIPA claims with the SHA-256 transcript
//! (`avm_sim_chonk::PROGRAM_ORACLE`: proofs bb made with `BB_CHONK_TRANSCRIPT=sha256`), and commits
//! the batch's digest (`avm_sim_chonk::batch::digest`) as its public values. A rejected proof panics, so no
//! valid proof of the execution exists.
//!
//! Field inverses are computed in SP1's unconstrained mode, as in the AVM program, and the pairing
//! checks use `substrate-bn-succinct-rs`, which runs on SP1's BN254 precompiles.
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
    let frames: Vec<(Vec<u8>, Vec<u8>)> =
        (0..count).map(|_| (sp1_zkvm::io::read_vec(), sp1_zkvm::io::read_vec())).collect();
    let batch: Vec<(&[u8], &[u8])> =
        frames.iter().map(|(vk, proof)| (vk.as_slice(), proof.as_slice())).collect();
    let pairing = Sp1Pairing::new();
    println!("cycle-tracker-report-start: verify");
    let oracle = avm_sim_chonk::PROGRAM_ORACLE;
    let digest = avm_sim_chonk::batch::verify_encoded(&batch, oracle, &pairing, &Unconstrained)
        .unwrap_or_else(|e| panic!("Chonk verification failed: {e:?}"));
    println!("cycle-tracker-report-end: verify");
    sp1_zkvm::io::commit_slice(&digest);
}
