//! Affine addition and doubling on a short Weierstrass curve `y^2 = x^3 + b`, shared by BN254's G1
//! (over [`Fq`]) and Grumpkin (over [`Fr`]). The point at infinity is `(0, 0)`, which is on neither
//! curve. The formulas do not check that the points are on the curve: callers check points once,
//! where they enter.

use core::ops::{Add, Mul, Neg, Sub};

use crate::advice::Advisor;
use crate::{Fq, Fr};

/// The field operations the formulas need.
pub(crate) trait AffineField:
    Copy + PartialEq + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Neg<Output = Self>
{
    const ZERO: Self;
    fn is_zero(&self) -> bool;
    fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Self>;
}

impl AffineField for Fr {
    const ZERO: Fr = Fr::ZERO;
    fn is_zero(&self) -> bool {
        Fr::is_zero(self)
    }
    fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Fr> {
        Fr::inverse_advised(self, advisor)
    }
}

impl AffineField for Fq {
    const ZERO: Fq = Fq::ZERO;
    fn is_zero(&self) -> bool {
        Fq::is_zero(self)
    }
    fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Fq> {
        Fq::inverse_advised(self, advisor)
    }
}

fn is_infinity<F: AffineField>(p: (F, F)) -> bool {
    p.0.is_zero() && p.1.is_zero()
}

/// `p + q`, for any two points of the curve, equal, opposite or at infinity included. The slope's
/// denominator is inverted through `advisor`.
pub(crate) fn add<F: AffineField>(p: (F, F), q: (F, F), advisor: &dyn Advisor) -> (F, F) {
    if is_infinity(p) {
        return q;
    }
    if is_infinity(q) {
        return p;
    }
    if p.0 == q.0 {
        return if p.1 == q.1 { double(p, advisor) } else { (F::ZERO, F::ZERO) };
    }
    // The denominator is not zero, so the inverse exists.
    let inverse = (q.0 - p.0).inverse_advised(advisor).unwrap_or(F::ZERO);
    finish(p, q.0, (q.1 - p.1) * inverse)
}

/// `2p`. A point with `y = 0` would have order two, which neither curve has; it doubles to infinity
/// all the same.
pub(crate) fn double<F: AffineField>(p: (F, F), advisor: &dyn Advisor) -> (F, F) {
    if p.1.is_zero() {
        return (F::ZERO, F::ZERO);
    }
    let x_squared = p.0 * p.0;
    let inverse = (p.1 + p.1).inverse_advised(advisor).unwrap_or(F::ZERO);
    finish(p, p.0, (x_squared + x_squared + x_squared) * inverse)
}

/// The sum of `p` and a point with x-coordinate `qx`, from the slope of the line through them.
fn finish<F: AffineField>(p: (F, F), qx: F, slope: F) -> (F, F) {
    let x = slope * slope - p.0 - qx;
    let y = slope * (p.0 - x) - p.1;
    (x, y)
}
