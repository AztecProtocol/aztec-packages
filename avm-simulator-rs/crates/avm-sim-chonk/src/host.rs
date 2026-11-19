//! The KZG pairing check on arkworks, for the host (tests and the CLI).

use ark_bn254::{Bn254, Fq, Fq2, G1Affine, G2Affine};
use ark_ec::AffineRepr;
use ark_ec::pairing::Pairing;
use ark_ff::{One, PrimeField};
use avm_sim_crypto::G1;

use crate::group::KzgPairingCheck;

/// bb's `[x]₂` of the reference string (`bn254_g2.dat`): `x.c0, x.c1, y.c0, y.c1`, each 32
/// big-endian bytes.
pub const BN254_G2_X: [[u8; 32]; 4] = [
    hex32("0118c4d5b837bcc2bc89b5b398b5974e9f5944073b32078b7e231fec938883b0"),
    hex32("260e01b251f6f1c7e7ff4e580791dee8ea51d87a358e038b4efe30fac09383c1"),
    hex32("22febda3c0c0632a56475b4214e5615e11e6dd3f96e6cea2854a87d4dacc5e55"),
    hex32("04fc6369f7110fe3d25156c1bb9a72859cf2a04641f99ba4ee413c80da6a5fe4"),
];

const fn hex32(s: &str) -> [u8; 32] {
    let limbs = crate::field::hex_limbs(s);
    let mut out = [0u8; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = (limbs[3 - i / 8] >> (8 * (7 - i % 8))) as u8;
        i += 1;
    }
    out
}

/// `e(p0, [1]₂) · e(p1, [x]₂) == 1` with arkworks' pairing.
pub struct ArkworksPairing {
    g2: [G2Affine; 2],
}

impl Default for ArkworksPairing {
    fn default() -> Self {
        Self::new()
    }
}

impl ArkworksPairing {
    pub fn new() -> ArkworksPairing {
        let fq = |b: &[u8; 32]| Fq::from_be_bytes_mod_order(b);
        let [x0, x1, y0, y1] = &BN254_G2_X;
        let x = G2Affine::new_unchecked(Fq2::new(fq(x0), fq(x1)), Fq2::new(fq(y0), fq(y1)));
        ArkworksPairing { g2: [G2Affine::generator(), x] }
    }
}

fn to_ark(p: &G1) -> G1Affine {
    if p.is_infinity() {
        G1Affine::zero()
    } else {
        let fq = |v: &avm_sim_crypto::Fq| Fq::from_be_bytes_mod_order(&v.to_be_bytes());
        G1Affine::new_unchecked(fq(&p.x), fq(&p.y))
    }
}

impl KzgPairingCheck for ArkworksPairing {
    fn check(&self, p0: &G1, p1: &G1) -> bool {
        Bn254::multi_pairing([to_ark(p0), to_ark(p1)], self.g2).0.is_one()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_point_is_in_g2() {
        let x = ArkworksPairing::new().g2[1];
        assert!(x.is_on_curve() && x.is_in_correct_subgroup_assuming_on_curve());
    }

    /// `e(G, [1]₂) · e(-G, [1]₂) = 1` cannot be built for `[x]₂` without `x`, but both points at
    /// infinity pass and a lone generator does not.
    #[test]
    fn trivial_pairs() {
        let pairing = ArkworksPairing::new();
        assert!(pairing.check(&G1::INFINITY, &G1::INFINITY));
        assert!(!pairing.check(&G1::GENERATOR, &G1::INFINITY));
    }
}
