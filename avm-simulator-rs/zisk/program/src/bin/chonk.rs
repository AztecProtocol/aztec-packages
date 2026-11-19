//! The Chonk verifier as a ZisK program. It reads the number of proofs, then for each proof the
//! hiding kernel's VK and the proof, both as bb writes them (`avm_sim_chonk::batch`), verifies
//! them up to their TripleIPA claims, and commits the batch's digest
//! (`avm_sim_chonk::batch::digest`) as its public output. A rejected proof panics, so no valid
//! proof of the execution exists.
//!
//! Field inverses come from ZisK's free calls, as in the AVM program, and the pairing checks from
//! ziskos's BN254 pairing.
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[path = "../free_calls.rs"]
mod free_calls;
#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;

use avm_sim_chonk::group::{G2_ONE, G2_X, KzgPairingCheck};
use avm_sim_crypto::G1;
use free_calls::FreeCalls;
use ziskos::zisklib::{is_one, pairing_batch_bn254};

/// The pairing check with ziskos's BN254 pairing, which needs points in their groups with
/// canonical coordinates: the G1 points come from the verifier's own checked arithmetic and the G2
/// points are the reference string's. It skips pairs with a point at infinity, `(0, 0)` here as
/// there.
struct ZiskPairing;

fn g2(coordinates: &[[u64; 4]; 4]) -> [u64; 16] {
    let mut out = [0u64; 16];
    for (chunk, limbs) in out.chunks_exact_mut(4).zip(coordinates) {
        chunk.copy_from_slice(limbs);
    }
    out
}

fn g1(p: &G1) -> [u64; 8] {
    let mut out = [0u64; 8];
    out[..4].copy_from_slice(&p.x.to_canonical_limbs());
    out[4..].copy_from_slice(&p.y.to_canonical_limbs());
    out
}

impl KzgPairingCheck for ZiskPairing {
    fn check(&self, p0: &G1, p1: &G1) -> bool {
        is_one(&pairing_batch_bn254(&[g1(p0), g1(p1)], &[g2(&G2_ONE), g2(&G2_X)]))
    }
}

fn main() {
    let count = ziskos::io::read_slice();
    let count = u64::from_le_bytes(count.try_into().expect("the number of proofs is not 8 bytes"));
    let batch: Vec<(&[u8], &[u8])> =
        (0..count).map(|_| (ziskos::io::read_slice(), ziskos::io::read_slice())).collect();
    let digest = avm_sim_chonk::batch::verify_encoded(&batch, &ZiskPairing, &FreeCalls)
        .unwrap_or_else(|e| panic!("Chonk verification failed: {e:?}"));
    ziskos::io::commit_slice(&digest);
}
