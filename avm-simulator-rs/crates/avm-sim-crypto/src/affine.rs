//! Affine addition and doubling on a short Weierstrass curve `y^2 = x^3 + b`, shared by BN254's G1
//! (over [`Fq`]) and Grumpkin (over [`Fr`]). The point at infinity is `(0, 0)`, which is on neither
//! curve. The formulas do not check that the points are on the curve: callers check points once,
//! where they enter.

use core::ops::{Add, Mul, Neg, Sub};

use crate::advice::Advisor;
use crate::{Fq, Fr};

/// The field operations the formulas need, and the formulas for the two points that are not
/// special cases, which a field with a modular multiply-add precompile computes its own way.
pub(crate) trait AffineField:
    Copy + PartialEq + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Neg<Output = Self>
{
    const ZERO: Self;
    fn is_zero(&self) -> bool;
    fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Self>;

    /// `p + q`, for finite points with `p.0 != q.0`: the line through them.
    fn chord(p: (Self, Self), q: (Self, Self), advisor: &dyn Advisor) -> (Self, Self) {
        // The denominator is not zero, so the inverse exists.
        let inverse = (q.0 - p.0).inverse_advised(advisor).unwrap_or(Self::ZERO);
        finish(p, q.0, (q.1 - p.1) * inverse)
    }

    /// `2p`, for a finite point with `p.1 != 0`: the tangent at it.
    fn tangent(p: (Self, Self), advisor: &dyn Advisor) -> (Self, Self) {
        let x_squared = p.0 * p.0;
        let inverse = (p.1 + p.1).inverse_advised(advisor).unwrap_or(Self::ZERO);
        finish(p, p.0, (x_squared + x_squared + x_squared) * inverse)
    }
}

impl AffineField for Fr {
    const ZERO: Fr = Fr::ZERO;
    fn is_zero(&self) -> bool {
        Fr::is_zero(self)
    }
    fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Fr> {
        Fr::inverse_advised(self, advisor)
    }

    // With ZisK's precompile, `a·b + c mod p` for any 256-bit `a`, `b` and `c`, every step is one
    // call: a difference is a multiply-add by `p - 1`, so no addition or subtraction runs as
    // instructions. SP1's precompile has no addend, so there the field's own operations are used.
    #[cfg(zkvm = "zisk")]
    fn chord(p: (Fr, Fr), q: (Fr, Fr), advisor: &dyn Advisor) -> (Fr, Fr) {
        let dx = mul_add(p.0.limbs(), &MINUS_ONE, q.0.limbs());
        let inverse = checked_inverse(&dx, advisor);
        let dy = mul_add(p.1.limbs(), &MINUS_ONE, q.1.limbs());
        let slope = mul_add(dy.limbs(), &inverse, &ZERO);
        // `-p.0 - q.0`, as `dx - 2·q.0`.
        let sum = mul_add(q.0.limbs(), &MINUS_TWO, dx.limbs());
        zisk_finish(p, slope, &sum)
    }

    #[cfg(zkvm = "zisk")]
    fn tangent(p: (Fr, Fr), advisor: &dyn Advisor) -> (Fr, Fr) {
        let x_squared = mul_add(p.0.limbs(), p.0.limbs(), &ZERO);
        let numerator = mul_add(x_squared.limbs(), &THREE, &ZERO);
        let denominator = mul_add(p.1.limbs(), &TWO, &ZERO);
        let inverse = checked_inverse(&denominator, advisor);
        let slope = mul_add(numerator.limbs(), &inverse, &ZERO);
        let sum = mul_add(p.0.limbs(), &MINUS_TWO, &ZERO);
        zisk_finish(p, slope, &sum)
    }
}

#[cfg(zkvm = "zisk")]
pub(crate) const ZERO: [u64; 4] = [0; 4];
#[cfg(zkvm = "zisk")]
const TWO: [u64; 4] = [2, 0, 0, 0];
#[cfg(zkvm = "zisk")]
const THREE: [u64; 4] = [3, 0, 0, 0];
/// `p - 1`, which a multiply-add's product negates by.
#[cfg(zkvm = "zisk")]
pub(crate) const MINUS_ONE: [u64; 4] =
    [Fr::MODULUS_LIMBS[0] - 1, Fr::MODULUS_LIMBS[1], Fr::MODULUS_LIMBS[2], Fr::MODULUS_LIMBS[3]];
/// `p - 2`.
#[cfg(zkvm = "zisk")]
pub(crate) const MINUS_TWO: [u64; 4] =
    [Fr::MODULUS_LIMBS[0] - 2, Fr::MODULUS_LIMBS[1], Fr::MODULUS_LIMBS[2], Fr::MODULUS_LIMBS[3]];

/// `a·b + c mod p`, in one call.
#[cfg(zkvm = "zisk")]
pub(crate) fn mul_add(a: &[u64; 4], b: &[u64; 4], c: &[u64; 4]) -> Fr {
    Fr::mul_add_unreduced(a, b, c)
}

/// The inverse of `v`, which is not zero, from the advisor, as limbs that may exceed the modulus;
/// checked with one call, `inverse·v - 1 == 0`.
#[cfg(zkvm = "zisk")]
fn checked_inverse(v: &Fr, advisor: &dyn Advisor) -> [u64; 4] {
    let inverse = advisor.inverse_mod(v.limbs(), &Fr::MODULUS_LIMBS, &mut || {
        v.inverse().unwrap_or(Fr::ZERO).to_canonical_limbs()
    });
    if !mul_add(&inverse, v.limbs(), &MINUS_ONE).is_zero() {
        panic!("advice rejected");
    }
    inverse
}

/// The sum of `p` and the point whose x-coordinate makes `sum = -p.0 - x`, from the slope of the
/// line through them.
#[cfg(zkvm = "zisk")]
fn zisk_finish(p: (Fr, Fr), slope: Fr, sum: &Fr) -> (Fr, Fr) {
    let x = mul_add(slope.limbs(), slope.limbs(), sum.limbs());
    let run = mul_add(x.limbs(), &MINUS_ONE, p.0.limbs());
    let minus_y = mul_add(p.1.limbs(), &MINUS_ONE, &ZERO);
    let y = mul_add(slope.limbs(), run.limbs(), minus_y.limbs());
    (x, y)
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
    F::chord(p, q, advisor)
}

/// `2p`. A point with `y = 0` would have order two, which neither curve has; it doubles to infinity
/// all the same.
pub(crate) fn double<F: AffineField>(p: (F, F), advisor: &dyn Advisor) -> (F, F) {
    if p.1.is_zero() {
        return (F::ZERO, F::ZERO);
    }
    F::tangent(p, advisor)
}

/// The sum of `p` and a point with x-coordinate `qx`, from the slope of the line through them.
fn finish<F: AffineField>(p: (F, F), qx: F, slope: F) -> (F, F) {
    let x = slope * slope - p.0 - qx;
    let y = slope * (p.0 - x) - p.1;
    (x, y)
}
