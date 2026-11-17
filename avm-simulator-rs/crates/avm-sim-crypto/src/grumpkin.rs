//! The Grumpkin curve `y^2 = x^3 - 17` over the BN254 scalar field.

use ark_ec::{AffineRepr, CurveGroup};

use crate::Fr;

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

    fn to_ark(self) -> ark_grumpkin::Affine {
        if self.is_infinity() {
            ark_grumpkin::Affine::identity()
        } else {
            ark_grumpkin::Affine::new_unchecked(self.x.0, self.y.0)
        }
    }

    fn from_ark(p: ark_grumpkin::Affine) -> Point {
        match p.xy() {
            Some((x, y)) => Point { x: Fr(x), y: Fr(y) },
            None => Point::INFINITY,
        }
    }

    /// The point at infinity is on the curve.
    pub fn is_on_curve(&self) -> bool {
        self.to_ark().is_on_curve()
    }

    /// `self + other`, or `None` if either point is not on the curve.
    pub fn checked_add(&self, other: &Point) -> Option<Point> {
        if !self.is_on_curve() || !other.is_on_curve() {
            return None;
        }
        Some(Point::from_ark((self.to_ark() + other.to_ark()).into_affine()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generator() -> Point {
        Point::from_ark(ark_grumpkin::Affine::generator())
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
        assert_eq!(g.checked_add(&neg_g), Some(Point::INFINITY));
    }

    #[test]
    fn adding_infinity_is_identity() {
        let g = generator();
        assert_eq!(g.checked_add(&Point::INFINITY), Some(g));
        assert_eq!(Point::INFINITY.checked_add(&g), Some(g));
        assert_eq!(Point::INFINITY.checked_add(&Point::INFINITY), Some(Point::INFINITY));
    }

    #[test]
    fn doubling_matches_arkworks() {
        let g = generator();
        let expected = Point::from_ark(
            (ark_grumpkin::Affine::generator() * ark_grumpkin::Fr::from(2u64)).into_affine(),
        );
        assert_eq!(g.checked_add(&g), Some(expected));
    }

    #[test]
    fn off_curve_points_are_rejected() {
        let off = Point::new(Fr::ONE, Fr::ONE);
        assert!(!off.is_on_curve());
        assert_eq!(off.checked_add(&generator()), None);
        assert_eq!(generator().checked_add(&off), None);
    }
}
