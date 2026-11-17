//! The Grumpkin curve `y^2 = x^3 - 17` over the BN254 scalar field.

use crate::Fr;
use crate::advice::Advisor;

/// The curve's constant term, `-17`.
const B: Fr = Fr::from_canonical_limbs_const([
    Fr::MODULUS_LIMBS[0] - 17,
    Fr::MODULUS_LIMBS[1],
    Fr::MODULUS_LIMBS[2],
    Fr::MODULUS_LIMBS[3],
]);

/// An affine Grumpkin point in the AVM's representation: the point at infinity is `(0, 0)`.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, serde::Serialize, serde::Deserialize)]
pub struct Point {
    pub x: Fr,
    pub y: Fr,
}

impl Point {
    pub const INFINITY: Point = Point { x: Fr::ZERO, y: Fr::ZERO };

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
    fn off_curve_points_are_rejected() {
        let off = Point::new(Fr::ONE, Fr::ONE);
        assert!(!off.is_on_curve());
        assert_eq!(off.checked_add(&generator(), &InPlace), None);
        assert_eq!(generator().checked_add(&off, &InPlace), None);
    }
}
