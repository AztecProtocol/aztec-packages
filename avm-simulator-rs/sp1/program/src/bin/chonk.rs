//! The Chonk verifier as an SP1 program. It reads the number of proofs (8 little-endian bytes),
//! then for each proof the hiding kernel's VK and the proof, both as bb writes them
//! (`avm_sim_chonk::batch`), verifies them up to their TripleIPA claims, and commits the batch's
//! digest (`avm_sim_chonk::batch::digest`) as its public values. A rejected proof panics, so no
//! valid proof of the execution exists.
//!
//! Field inverses are computed in SP1's unconstrained mode, as in the AVM program, and the pairing
//! checks use `substrate-bn-succinct-rs`, which runs on SP1's BN254 precompiles.
#![no_main]
sp1_zkvm::entrypoint!(main);

#[path = "../unconstrained.rs"]
mod unconstrained;

use avm_sim_chonk::group::{G2_ONE, G2_X, KzgPairingCheck};
use avm_sim_crypto::G1;
use substrate_bn::{AffineG2, Fq, Fq2, G2, Gt};
use unconstrained::Unconstrained;

/// The pairing check with `substrate-bn-succinct-rs`, holding the reference string's G2 points.
struct Sp1Pairing {
    g2: [G2; 2],
}

/// A canonical integer as the library's base field element.
fn fq(limbs: &[u64; 4]) -> Fq {
    let mut bytes = [0u8; 32];
    for (chunk, limb) in bytes.chunks_exact_mut(8).zip(limbs.iter().rev()) {
        chunk.copy_from_slice(&limb.to_be_bytes());
    }
    Fq::from_slice(&bytes).expect("a canonical coordinate")
}

fn g2(c: &[[u64; 4]; 4]) -> G2 {
    G2::from(AffineG2::new_unchecked(
        Fq2::new(fq(&c[0]), fq(&c[1])),
        Fq2::new(fq(&c[2]), fq(&c[3])),
    ))
}

fn g1(p: &G1) -> substrate_bn::G1 {
    if p.is_infinity() {
        return substrate_bn::G1::zero();
    }
    let coordinate = |v: &avm_sim_crypto::Fq| fq(&v.to_canonical_limbs());
    substrate_bn::G1::new(coordinate(&p.x), coordinate(&p.y), Fq::one())
}

impl KzgPairingCheck for Sp1Pairing {
    fn check(&self, p0: &G1, p1: &G1) -> bool {
        substrate_bn::pairing_batch(&[(g1(p0), self.g2[0]), (g1(p1), self.g2[1])]) == Gt::one()
    }
}

pub fn main() {
    let count = sp1_zkvm::io::read_vec();
    let count = u64::from_le_bytes(count.try_into().expect("the number of proofs is not 8 bytes"));
    let frames: Vec<(Vec<u8>, Vec<u8>)> =
        (0..count).map(|_| (sp1_zkvm::io::read_vec(), sp1_zkvm::io::read_vec())).collect();
    let batch: Vec<(&[u8], &[u8])> =
        frames.iter().map(|(vk, proof)| (vk.as_slice(), proof.as_slice())).collect();
    let pairing = Sp1Pairing { g2: [g2(&G2_ONE), g2(&G2_X)] };
    println!("cycle-tracker-report-start: verify");
    let digest = avm_sim_chonk::batch::verify_encoded(&batch, &pairing, &Unconstrained)
        .unwrap_or_else(|e| panic!("Chonk verification failed: {e:?}"));
    println!("cycle-tracker-report-end: verify");
    sp1_zkvm::io::commit_slice(&digest);
}
