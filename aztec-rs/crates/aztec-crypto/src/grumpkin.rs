//! The Grumpkin curve `y^2 = x^3 - 17` over the BN254 scalar field.

use crate::advice::Advisor;
use crate::msm::MsmPoint;
use crate::{Fq, Fr, affine};

/// The curve's constant term, `-17`.
const B: Fr = Fr::from_canonical_limbs_const([
    Fr::MODULUS_LIMBS[0] - 17,
    Fr::MODULUS_LIMBS[1],
    Fr::MODULUS_LIMBS[2],
    Fr::MODULUS_LIMBS[3],
]);

/// An affine Grumpkin point in the AVM's representation: the point at infinity is `(0, 0)`.
///
/// It is laid out as `x` then `y` (`repr(C)`), each as [`Fr`]'s four little-endian limbs.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
#[repr(C)]
pub struct Point {
    pub x: Fr,
    pub y: Fr,
}

impl Point {
    pub const INFINITY: Point = Point { x: Fr::ZERO, y: Fr::ZERO };
    /// The generator, `(1, sqrt(-16))`.
    pub const GENERATOR: Point = Point {
        x: Fr::ONE,
        y: Fr::from_canonical_limbs_const([
            0x833f_c48d_823f_272c,
            0x2d27_0d45_f118_1294,
            0xcf13_5e75_06a4_5d63,
            0x0000_0000_0000_0002,
        ]),
    };

    pub fn new(x: Fr, y: Fr) -> Point {
        Point { x, y }
    }

    pub fn is_infinity(&self) -> bool {
        self.x.is_zero() && self.y.is_zero()
    }

    /// The point at infinity is on the curve.
    pub fn is_on_curve(&self) -> bool {
        self.is_infinity() || self.y.square() == self.x.square() * self.x + B
    }

    /// `self + other`, or `None` if either point is not on the curve. The affine formulas need one
    /// field inverse, which comes through `advisor`.
    pub fn checked_add(&self, other: &Point, advisor: &dyn Advisor) -> Option<Point> {
        if !self.is_on_curve() || !other.is_on_curve() {
            return None;
        }
        if self.is_infinity() {
            return Some(*other);
        }
        if other.is_infinity() {
            return Some(*self);
        }
        let slope = if self.x != other.x {
            (other.y - self.y) * (other.x - self.x).inverse_advised(advisor)?
        } else if self.y == other.y && !self.y.is_zero() {
            // Doubling: the slope of the tangent, 3x^2 / 2y.
            let x_squared = self.x.square();
            (x_squared + x_squared + x_squared) * (self.y + self.y).inverse_advised(advisor)?
        } else {
            // `other` is `-self`.
            return Some(Point::INFINITY);
        };
        let x = slope.square() - self.x - other.x;
        let y = slope * (self.x - x) - self.y;
        Some(Point { x, y })
    }

    /// `self + other`, for points on the curve, which this does not check.
    pub fn add(&self, other: &Point, advisor: &dyn Advisor) -> Point {
        let (x, y) = affine::add((self.x, self.y), (other.x, other.y), advisor);
        Point { x, y }
    }

    /// `2 * self`, for a point on the curve, which this does not check.
    pub fn double(&self, advisor: &dyn Advisor) -> Point {
        let (x, y) = affine::double((self.x, self.y), advisor);
        Point { x, y }
    }

    pub fn neg(&self) -> Point {
        if self.is_infinity() { *self } else { Point { x: self.x, y: -self.y } }
    }
}

/// Grumpkin's scalar field is the BN254 base field.
impl MsmPoint for Point {
    type Scalar = Fq;
    const IDENTITY: Point = Point::INFINITY;

    fn is_identity(&self) -> bool {
        self.is_infinity()
    }
    fn add(&self, other: &Point, advisor: &dyn Advisor) -> Point {
        Point::add(self, other, advisor)
    }
    fn double(&self, advisor: &dyn Advisor) -> Point {
        Point::double(self, advisor)
    }
    fn neg(&self) -> Point {
        Point::neg(self)
    }
    fn scalar_limbs(s: &Fq) -> [u64; 4] {
        s.to_canonical_limbs()
    }
    fn add_scalars(a: &Fq, b: &Fq) -> Fq {
        *a + *b
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advice::InPlace;
    use ark_ec::{AffineRepr, CurveGroup};

    fn from_ark(p: ark_grumpkin::Affine) -> Point {
        match p.xy() {
            Some((x, y)) => Point { x: Fr::from_ark(x), y: Fr::from_ark(y) },
            None => Point::INFINITY,
        }
    }

    fn multiple(k: u64) -> Point {
        from_ark((ark_grumpkin::Affine::generator() * ark_grumpkin::Fr::from(k)).into_affine())
    }

    fn generator() -> Point {
        from_ark(ark_grumpkin::Affine::generator())
    }

    #[test]
    fn generator_is_on_curve_and_has_x_one() {
        let g = generator();
        assert_eq!(Point::GENERATOR, g);
        assert!(g.is_on_curve());
        assert_eq!(g.x, Fr::ONE);
        assert!(!g.is_infinity());
    }

    #[test]
    fn infinity_is_zero_zero_and_on_curve() {
        assert!(Point::INFINITY.is_infinity());
        assert!(Point::INFINITY.is_on_curve());
    }

    #[test]
    fn addition_resulting_in_infinity_is_normalised() {
        let g = generator();
        let neg_g = Point::new(g.x, -g.y);
        assert_eq!(g.checked_add(&neg_g, &InPlace), Some(Point::INFINITY));
    }

    #[test]
    fn adding_infinity_is_identity() {
        let g = generator();
        assert_eq!(g.checked_add(&Point::INFINITY, &InPlace), Some(g));
        assert_eq!(Point::INFINITY.checked_add(&g, &InPlace), Some(g));
        assert_eq!(Point::INFINITY.checked_add(&Point::INFINITY, &InPlace), Some(Point::INFINITY));
    }

    #[test]
    fn doubling_matches_arkworks() {
        let g = generator();
        let expected = from_ark(
            (ark_grumpkin::Affine::generator() * ark_grumpkin::Fr::from(2u64)).into_affine(),
        );
        assert_eq!(g.checked_add(&g, &InPlace), Some(expected));
    }

    #[test]
    fn sums_match_arkworks() {
        for (a, b) in
            [(1, 2), (3, 5), (7, 7), (12, 30), (1 << 20, 99), (u64::MAX, 1), (5, u64::MAX)]
        {
            let (p, q) = (multiple(a), multiple(b));
            let expected = from_ark(
                (ark_grumpkin::Affine::generator()
                    * (ark_grumpkin::Fr::from(a) + ark_grumpkin::Fr::from(b)))
                .into_affine(),
            );
            assert_eq!(p.checked_add(&q, &InPlace), Some(expected), "{a}G + {b}G");
            assert!(expected.is_on_curve());
        }
    }

    #[test]
    fn unchecked_operations_match_checked_addition() {
        let (p, q) = (multiple(5), multiple(9));
        assert_eq!(Some(p.add(&q, &InPlace)), p.checked_add(&q, &InPlace));
        assert_eq!(Some(p.double(&InPlace)), p.checked_add(&p, &InPlace));
        assert_eq!(p.add(&p.neg(), &InPlace), Point::INFINITY);
        assert_eq!(Point::INFINITY.neg(), Point::INFINITY);
    }

    #[test]
    fn off_curve_points_are_rejected() {
        let off = Point::new(Fr::ONE, Fr::ONE);
        assert!(!off.is_on_curve());
        assert_eq!(off.checked_add(&generator(), &InPlace), None);
        assert_eq!(generator().checked_add(&off, &InPlace), None);
    }
}
