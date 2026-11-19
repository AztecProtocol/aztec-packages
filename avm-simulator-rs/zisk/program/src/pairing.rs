//! The KZG pairing check of the proof verifiers' programs, on ziskos's BN254 pairing.

use avm_sim_chonk::group::{G2_ONE, G2_X, KzgPairingCheck};
use avm_sim_crypto::G1;
use ziskos::zisklib::{is_one, pairing_batch_bn254};

/// The pairing check with ziskos's BN254 pairing, which needs points in their groups with
/// canonical coordinates: the G1 points come from the verifier's own checked arithmetic and the G2
/// points are the reference string's. It skips pairs with a point at infinity, `(0, 0)` here as
/// there.
pub struct ZiskPairing;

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
