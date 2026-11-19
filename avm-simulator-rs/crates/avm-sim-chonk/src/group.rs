//! The group abstraction (`GroupLike`), the `Curve` bundle the generic verifiers are written
//! against, and the KZG pairing points.
//!
//! From bb-ref `src/base/group.rs`, without its in-circuit parts; the curves are `avm-sim-crypto`'s
//! G1 and Grumpkin, and the pairing check is the caller's ([`KzgPairingCheck`]).

use core::fmt::Debug;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::msm::msm;
use avm_sim_crypto::{Fq, Fr, G1, Point};

use crate::codec::{FromChallenge, Transcriptable};
use crate::field::{FieldLike, fq_hex, fr_hex};

pub trait GroupLike: Copy + Debug + PartialEq + Transcriptable {
    type Scalar: FieldLike;
    fn identity() -> Self;
    fn neg(&self) -> Self;
    /// One multi-scalar multiplication.
    fn batch_mul(points: &[Self], scalars: &[Self::Scalar], advisor: &dyn Advisor) -> Self;
}

impl GroupLike for G1 {
    type Scalar = Fr;
    fn identity() -> G1 {
        G1::INFINITY
    }
    fn neg(&self) -> G1 {
        G1::neg(self)
    }
    fn batch_mul(points: &[G1], scalars: &[Fr], advisor: &dyn Advisor) -> G1 {
        crate::stats::msm::<G1>(points.len());
        msm(points, scalars, advisor)
    }
}

impl GroupLike for Point {
    type Scalar = Fq;
    fn identity() -> Point {
        Point::INFINITY
    }
    fn neg(&self) -> Point {
        Point::neg(self)
    }
    fn batch_mul(points: &[Point], scalars: &[Fq], advisor: &dyn Advisor) -> Point {
        crate::stats::msm::<Point>(points.len());
        msm(points, scalars, advisor)
    }
}

/// Everything a generic verifier needs to know about the curve it runs over. The transcript is over
/// the BN254 scalar field for both curves.
pub trait Curve: 'static {
    type Fr: FieldLike + Transcriptable + FromChallenge;
    type G: GroupLike<Scalar = Self::Fr>;
    /// Size of the multiplicative subgroup used by SmallSubgroupIPA, and its fixed generator.
    const SUBGROUP_SIZE: usize;
    const SUBGROUP_GENERATOR: Self::Fr;
    const SUBGROUP_GENERATOR_INVERSE: Self::Fr;
    /// Length of the Libra univariates masking the sumcheck round univariates.
    const LIBRA_UNIVARIATES_LENGTH: usize;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bn254;
impl Curve for Bn254 {
    type Fr = Fr;
    type G = G1;
    const SUBGROUP_SIZE: usize = 256;
    // 5^((r-1)/2^8), of order 256 (ecc/curves/bn254/bn254.hpp).
    const SUBGROUP_GENERATOR: Fr =
        fr_hex("0x07b0c561a6148404f086204a9f36ffb0617942546750f230c893619174a57a76");
    const SUBGROUP_GENERATOR_INVERSE: Fr =
        fr_hex("0x204bd3277422fad364751ad938e2b5e6a54cf8c68712848a692c553d0329f5d6");
    const LIBRA_UNIVARIATES_LENGTH: usize = 9;
}

/// Grumpkin: the ECCVM's curve. Its scalar field is BN254's base field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grumpkin;
impl Curve for Grumpkin {
    type Fr = Fq;
    type G = Point;
    const SUBGROUP_SIZE: usize = 87;
    // Of order 3 * 29 = 87 (ecc/curves/grumpkin/grumpkin.hpp).
    const SUBGROUP_GENERATOR: Fq =
        fq_hex("0x147c647c09fb639514909e9f0513f31ec1a523bf8a0880bc7c24fbc962a9586b");
    const SUBGROUP_GENERATOR_INVERSE: Fq =
        fq_hex("0x0c68e27477b5e78cfab790bd3b59806fa871771f71ec7452cde5384f6e3a1988");
    const LIBRA_UNIVARIATES_LENGTH: usize = 4;
}

/// The two points `{P0, P1}` of a deferred pairing check `e(P0, [1]₂) · e(P1, [x]₂) == 1`
/// (bb `PairingPoints`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairingPoints {
    pub p0: G1,
    pub p1: G1,
}

impl PairingPoints {
    pub fn check(&self, pairing: &dyn KzgPairingCheck) -> bool {
        crate::stats::pairing();
        pairing.check(&self.p0, &self.p1)
    }
}

/// `e(p0, [1]₂) · e(p1, [x]₂) == 1`, for the reference string's fixed G2 points, which the
/// implementer holds.
pub trait KzgPairingCheck {
    fn check(&self, p0: &G1, p1: &G1) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;
    use avm_sim_crypto::advice::InPlace;

    fn subgroup_generator_has_order<C: Curve>() {
        let g = C::SUBGROUP_GENERATOR;
        assert_eq!(g * C::SUBGROUP_GENERATOR_INVERSE, C::Fr::one());
        assert_eq!(g.pow_u64(C::SUBGROUP_SIZE as u64), C::Fr::one());
        for p in [2u64, 3, 29] {
            if C::SUBGROUP_SIZE as u64 % p == 0 {
                assert_ne!(g.pow_u64(C::SUBGROUP_SIZE as u64 / p), C::Fr::one());
            }
        }
        assert_eq!(C::SUBGROUP_GENERATOR.invert(&InPlace), C::SUBGROUP_GENERATOR_INVERSE);
    }

    #[test]
    fn subgroup_generators() {
        subgroup_generator_has_order::<Bn254>();
        subgroup_generator_has_order::<Grumpkin>();
    }
}
