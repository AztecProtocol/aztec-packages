//! The KZG pairing check on arkworks, and the transcript bb's environment selects, for the host
//! (tests and the CLI).

use ark_bn254::{Bn254, Fq, Fq2, G1Affine, G2Affine};
use ark_ec::AffineRepr;
use ark_ec::pairing::Pairing;
use ark_ff::{BigInt, One, PrimeField};
use avm_sim_crypto::G1;

use crate::group::{G2_ONE, G2_X, KzgPairingCheck};
use crate::transcript::Oracle;

/// The oracle bb proves and verifies Chonk proofs with, from the same environment variable:
/// Keccak or SHA-256 when `BB_CHONK_TRANSCRIPT` is `keccak` or `sha256`, Poseidon2 otherwise.
pub fn oracle_from_env() -> Oracle {
    match std::env::var("BB_CHONK_TRANSCRIPT").as_deref() {
        Ok("keccak") => Oracle::Keccak,
        Ok("sha256") => Oracle::Sha256,
        _ => Oracle::Poseidon2,
    }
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
        ArkworksPairing { g2: [g2(&G2_ONE), g2(&G2_X)] }
    }
}

fn g2(coordinates: &[[u64; 4]; 4]) -> G2Affine {
    let fq = |limbs: &[u64; 4]| Fq::from_bigint(BigInt(*limbs)).unwrap_or_default();
    let [x0, x1, y0, y1] = coordinates;
    G2Affine::new_unchecked(Fq2::new(fq(x0), fq(x1)), Fq2::new(fq(y0), fq(y1)))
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
    fn reference_points_are_in_g2() {
        let [one, x] = ArkworksPairing::new().g2;
        assert_eq!(one, G2Affine::generator());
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
