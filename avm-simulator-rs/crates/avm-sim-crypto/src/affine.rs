//! Affine addition and doubling on a short Weierstrass curve `y^2 = x^3 + b`, shared by BN254's G1
//! (over [`Fq`]) and Grumpkin (over [`Fr`]). The point at infinity is `(0, 0)`, which is on neither
//! curve. The formulas do not check that the points are on the curve: callers check points once,
//! where they enter.

use core::ops::{Add, Mul, Neg, Sub};

use crate::advice::Advisor;
use crate::{Fq, Fr};

/// The field operations the formulas need. The combined operations let a field with a modular
/// multiply-add precompile compute each in one or two calls on unreduced operands.
pub(crate) trait AffineField:
    Copy + PartialEq + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Neg<Output = Self>
{
    const ZERO: Self;
    fn is_zero(&self) -> bool;
    fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Self>;

    /// `a - b`.
    fn difference(a: Self, b: Self) -> Self {
        a - b
    }
    /// `(a - b) * c`.
    fn sub_mul(a: Self, b: Self, c: Self) -> Self {
        (a - b) * c
    }
    /// `s^2 - a - b`.
    fn square_sub_sub(s: Self, a: Self, b: Self) -> Self {
        s * s - a - b
    }
    /// `s * (a - b) - c`.
    fn mul_sub_sub(s: Self, a: Self, b: Self, c: Self) -> Self {
        s * (a - b) - c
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

    // With ZisK's multiply-add precompile, each combined operation is one call on operands below
    // 2^256 (`p < 2^254`, so a sum of three reduced values is). SP1's has no addend, so there the
    // field's own operations are as good.
    #[cfg(zkvm = "zisk")]
    fn difference(a: Fr, b: Fr) -> Fr {
        Fr::mul_add_unreduced(&a.to_canonical_limbs(), &ONE, &p_minus(&b))
    }
    #[cfg(zkvm = "zisk")]
    fn sub_mul(a: Fr, b: Fr, c: Fr) -> Fr {
        Fr::mul_add_unreduced(
            &plain_add(&a.to_canonical_limbs(), &p_minus(&b)),
            &c.to_canonical_limbs(),
            &[0; 4],
        )
    }
    #[cfg(zkvm = "zisk")]
    fn square_sub_sub(s: Fr, a: Fr, b: Fr) -> Fr {
        let s = s.to_canonical_limbs();
        Fr::mul_add_unreduced(&s, &s, &plain_add(&p_minus(&a), &p_minus(&b)))
    }
    #[cfg(zkvm = "zisk")]
    fn mul_sub_sub(s: Fr, a: Fr, b: Fr, c: Fr) -> Fr {
        Fr::mul_add_unreduced(
            &s.to_canonical_limbs(),
            &plain_add(&a.to_canonical_limbs(), &p_minus(&b)),
            &p_minus(&c),
        )
    }
}

#[cfg(zkvm = "zisk")]
const ONE: [u64; 4] = [1, 0, 0, 0];

/// `p - v` for a reduced `v`: in `(0, p]`.
#[cfg(zkvm = "zisk")]
fn p_minus(v: &Fr) -> [u64; 4] {
    let v = v.to_canonical_limbs();
    let mut out = [0u64; 4];
    let mut borrow = false;
    for ((o, m), x) in out.iter_mut().zip(Fr::MODULUS_LIMBS).zip(v) {
        let (d, b1) = m.overflowing_sub(x);
        let (d, b2) = d.overflowing_sub(u64::from(borrow));
        *o = d;
        borrow = b1 | b2;
    }
    out
}

/// `a + b` without reduction, for sums below `2^256`.
#[cfg(zkvm = "zisk")]
fn plain_add(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    let mut out = [0u64; 4];
    let mut carry = false;
    for ((o, x), y) in out.iter_mut().zip(a).zip(b) {
        let (s, c1) = x.overflowing_add(*y);
        let (s, c2) = s.overflowing_add(u64::from(carry));
        *o = s;
        carry = c1 | c2;
    }
    out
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
    let inverse = F::difference(q.0, p.0).inverse_advised(advisor).unwrap_or(F::ZERO);
    finish(p, q.0, F::sub_mul(q.1, p.1, inverse))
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
    let x = F::square_sub_sub(slope, p.0, qx);
    let y = F::mul_sub_sub(slope, p.0, x, p.1);
    (x, y)
}
