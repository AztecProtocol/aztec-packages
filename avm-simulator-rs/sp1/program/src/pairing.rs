//! The KZG pairing check of the proof verifiers' programs, with `substrate-bn-succinct-rs`, which
//! runs on SP1's BN254 precompiles.

use avm_sim_chonk::group::{G2_ONE, G2_X, KzgPairingCheck};
use avm_sim_crypto::G1;
use substrate_bn::{AffineG2, Fq, Fq2, G2, Gt};

/// The pairing check with `substrate-bn-succinct-rs`, holding the reference string's G2 points.
pub struct Sp1Pairing {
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

impl Sp1Pairing {
    pub fn new() -> Sp1Pairing {
        Sp1Pairing { g2: [g2(&G2_ONE), g2(&G2_X)] }
    }
}

impl KzgPairingCheck for Sp1Pairing {
    fn check(&self, p0: &G1, p1: &G1) -> bool {
        substrate_bn::pairing_batch(&[(g1(p0), self.g2[0]), (g1(p1), self.g2[1])]) == Gt::one()
    }
}
