//! BN254's G1, the curve `y^2 = x^3 + 3` over the BN254 base field.

use crate::advice::Advisor;
#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
use crate::affine;
use crate::buckets::{BucketAdder, BucketPoint, SameX};
use crate::msm::MsmPoint;
#[cfg(zkvm = "sp1")]
use crate::sp1 as precompile;
#[cfg(zkvm = "zisk")]
use crate::zisk as precompile;
use crate::{Fq, Fr};

const B: Fq = Fq::from_canonical_limbs_const([3, 0, 0, 0]);

/// An affine G1 point; the point at infinity is `(0, 0)`.
///
/// It is laid out as `x` then `y`, each as its four little-endian limbs (`repr(C)` of two
/// `repr(transparent)` fields): the layout of the zkVMs' curve precompiles, which ZisK's update in
/// place.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(C)]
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

    /// `self + other`, for points on the curve, which this does not check. In a zkVM guest with
    /// the precompiles, the zkVM's curve addition, which takes neither equal nor opposite points
    /// nor the point at infinity: those cases are handled here first.
    pub fn add(&self, other: &G1, advisor: &dyn Advisor) -> G1 {
        #[cfg(zkvm = "zisk")]
        {
            let mut sum = *self;
            sum.add_assign(other, advisor);
            sum
        }
        #[cfg(zkvm = "sp1")]
        {
            if self.is_infinity() {
                return *other;
            }
            if other.is_infinity() {
                return *self;
            }
            if self.x == other.x {
                return if self.y == other.y { self.double(advisor) } else { G1::INFINITY };
            }
            G1::from_words(&precompile::bn254_add(&self.words(), &other.words()))
        }
        #[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
        {
            let (x, y) = affine::add((self.x, self.y), (other.x, other.y), advisor);
            G1 { x, y }
        }
    }

    /// `2 * self`, for a point on the curve, which this does not check. In a zkVM guest with the
    /// precompiles, the zkVM's curve doubling.
    pub fn double(&self, advisor: &dyn Advisor) -> G1 {
        #[cfg(zkvm = "zisk")]
        {
            let mut twice = *self;
            twice.double_assign(advisor);
            twice
        }
        #[cfg(zkvm = "sp1")]
        {
            let _ = advisor;
            // A point with `y = 0` would have order two, which G1 has not.
            if self.is_infinity() || self.y.is_zero() {
                return G1::INFINITY;
            }
            G1::from_words(&precompile::bn254_double(&self.words()))
        }
        #[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
        {
            let (x, y) = affine::double((self.x, self.y), advisor);
            G1 { x, y }
        }
    }

    /// `*self = *self + other`, as [`G1::add`]. In ZisK the point is updated in place, by the
    /// precompile itself.
    pub fn add_assign(&mut self, other: &G1, advisor: &dyn Advisor) {
        #[cfg(zkvm = "zisk")]
        {
            if other.is_infinity() {
                return;
            }
            if self.is_infinity() {
                *self = *other;
            } else if self.x == other.x {
                if self.y == other.y {
                    self.double_assign(advisor);
                } else {
                    *self = G1::INFINITY;
                }
            } else {
                precompile::bn254_add(self, other);
            }
        }
        #[cfg(not(zkvm = "zisk"))]
        {
            *self = self.add(other, advisor);
        }
    }

    /// `*self = 2 * *self`, as [`G1::double`], in place in ZisK.
    pub fn double_assign(&mut self, advisor: &dyn Advisor) {
        #[cfg(zkvm = "zisk")]
        {
            let _ = advisor;
            // A point with `y = 0` would have order two, which G1 has not.
            if self.is_infinity() || self.y.is_zero() {
                *self = G1::INFINITY;
            } else {
                precompile::bn254_double(self);
            }
        }
        #[cfg(not(zkvm = "zisk"))]
        {
            *self = self.double(advisor);
        }
    }

    /// The coordinates in the precompiles' layout: `x` then `y`, little-endian limbs.
    #[cfg(zkvm = "sp1")]
    fn words(&self) -> [u64; 8] {
        let mut words = [0u64; 8];
        words[..4].copy_from_slice(&self.x.to_canonical_limbs());
        words[4..].copy_from_slice(&self.y.to_canonical_limbs());
        words
    }

    /// A point from a precompile's result, whose coordinates the zkVM constrains to be canonical.
    #[cfg(zkvm = "sp1")]
    fn from_words(words: &[u64; 8]) -> G1 {
        let [x0, x1, x2, x3, y0, y1, y2, y3] = *words;
        G1 {
            x: Fq::from_reduced_limbs([x0, x1, x2, x3]),
            y: Fq::from_reduced_limbs([y0, y1, y2, y3]),
        }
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
    fn add_assign(&mut self, other: &G1, advisor: &dyn Advisor) {
        G1::add_assign(self, other, advisor);
    }
    fn double_assign(&mut self, advisor: &dyn Advisor) {
        G1::double_assign(self, advisor);
    }
    fn neg(&self) -> G1 {
        G1::neg(self)
    }
    fn scalar_limbs(s: &Fr) -> [u64; 4] {
        s.to_canonical_limbs()
    }
    fn add_scalars(a: &Fr, b: &Fr) -> Fr {
        *a + *b
    }
}

impl BucketPoint for G1 {
    type Adder<'a> = G1Adder;
}

/// G1's additions into buckets: the zkVM's curve addition, which takes two finite points with
/// different x-coordinates (in ZisK in place, by the precompile itself), or the affine chord.
pub struct G1Adder;

impl<'a> BucketAdder<'a, G1> for G1Adder {
    fn new(_count: usize) -> Self {
        G1Adder
    }

    #[inline(always)]
    fn add<A: Advisor>(
        &mut self,
        b: &mut G1,
        q: &G1,
        negate: bool,
        advisor: &A,
    ) -> Result<(), SameX> {
        if b.x == q.x {
            return Err(SameX);
        }
        #[cfg(zkvm = "zisk")]
        {
            let _ = advisor;
            if negate {
                precompile::bn254_add(b, &q.neg());
            } else {
                precompile::bn254_add(b, q);
            }
        }
        #[cfg(not(zkvm = "zisk"))]
        {
            *b = if negate { b.add(&q.neg(), advisor) } else { b.add(q, advisor) };
        }
        Ok(())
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
