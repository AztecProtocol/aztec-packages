//! BN254's G1, the curve `y^2 = x^3 + 3` over the BN254 base field.

use crate::advice::Advisor;
use crate::msm::MsmPoint;
use crate::{Fq, Fr, affine};

const B: Fq = Fq::from_canonical_limbs_const([3, 0, 0, 0]);

/// An affine G1 point; the point at infinity is `(0, 0)`.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct G1 {
    pub x: Fq,
    pub y: Fq,
}

impl G1 {
    pub const INFINITY: G1 = G1 { x: Fq::ZERO, y: Fq::ZERO };
    pub const GENERATOR: G1 = G1 { x: Fq::ONE, y: Fq::from_canonical_limbs_const([2, 0, 0, 0]) };

    pub fn is_infinity(&self) -> bool {
        self.x.is_zero() && self.y.is_zero()
    }

    /// The point at infinity is on the curve. G1 has prime order, so a point on the curve is in the
    /// group.
    pub fn is_on_curve(&self) -> bool {
        self.is_infinity() || self.y.square() == self.x.square() * self.x + B
    }

    /// `self + other`, for points on the curve, which this does not check.
    pub fn add(&self, other: &G1, advisor: &dyn Advisor) -> G1 {
        let (x, y) = affine::add((self.x, self.y), (other.x, other.y), advisor);
        G1 { x, y }
    }

    /// `2 * self`, for a point on the curve, which this does not check.
    pub fn double(&self, advisor: &dyn Advisor) -> G1 {
        let (x, y) = affine::double((self.x, self.y), advisor);
        G1 { x, y }
    }

    pub fn neg(&self) -> G1 {
        if self.is_infinity() { *self } else { G1 { x: self.x, y: -self.y } }
    }
}

impl MsmPoint for G1 {
    type Scalar = Fr;
    const IDENTITY: G1 = G1::INFINITY;

    fn is_identity(&self) -> bool {
        self.is_infinity()
    }
    fn add(&self, other: &G1, advisor: &dyn Advisor) -> G1 {
        G1::add(self, other, advisor)
    }
    fn double(&self, advisor: &dyn Advisor) -> G1 {
        G1::double(self, advisor)
    }
    fn scalar_limbs(s: &Fr) -> [u64; 4] {
        s.to_canonical_limbs()
    }
    fn add_scalars(a: &Fr, b: &Fr) -> Fr {
        *a + *b
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::advice::InPlace;
    use ark_ec::{AffineRepr, CurveGroup};

    pub(crate) fn from_ark(p: ark_bn254::G1Affine) -> G1 {
        match p.xy() {
            Some((x, y)) => G1 { x: Fq::from_ark(x), y: Fq::from_ark(y) },
            None => G1::INFINITY,
        }
    }

    pub(crate) fn multiple(k: u64) -> G1 {
        from_ark((ark_bn254::G1Affine::generator() * ark_bn254::Fr::from(k)).into_affine())
    }

    #[test]
    fn generator_matches_arkworks() {
        assert_eq!(G1::GENERATOR, from_ark(ark_bn254::G1Affine::generator()));
        assert!(G1::GENERATOR.is_on_curve());
        assert!(!G1 { x: Fq::ONE, y: Fq::ONE }.is_on_curve());
    }

    #[test]
    fn sums_match_arkworks() {
        let g = G1::GENERATOR;
        for (a, b) in [(1u64, 2u64), (3, 5), (7, 7), (1 << 40, 99)] {
            let sum = multiple(a).add(&multiple(b), &InPlace);
            assert_eq!(sum, multiple(a + b), "{a}G + {b}G");
        }
        assert_eq!(g.double(&InPlace), multiple(2));
        assert_eq!(g.add(&g.neg(), &InPlace), G1::INFINITY);
        assert_eq!(g.add(&G1::INFINITY, &InPlace), g);
        assert_eq!(G1::INFINITY.add(&g, &InPlace), g);
    }
}
