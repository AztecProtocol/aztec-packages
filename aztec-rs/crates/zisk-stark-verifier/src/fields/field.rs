use core::fmt::{Debug, Display};
use core::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

pub trait Field:
    Default
    + Copy
    + Clone
    + Neg<Output = Self>
    + Add<Self, Output = Self>
    + AddAssign<Self>
    + Sub<Self, Output = Self>
    + SubAssign<Self>
    + Mul<Self, Output = Self>
    + MulAssign<Self>
    + 'static
    + Eq
    + Debug
    + Display
{
    const ZERO: Self;

    const ONE: Self;

    const TWO: Self;

    const NEG_ONE: Self;

    #[must_use]
    #[inline]
    fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }

    #[must_use]
    #[inline(always)]
    fn double(&self) -> Self {
        *self + *self
    }

    #[must_use]
    #[inline(always)]
    fn square(&self) -> Self {
        *self * *self
    }

    fn exp_u64(&self, exp: u64) -> Self {
        let mut result = Self::ONE;
        let mut base = *self;
        for j in 0..(64 - exp.leading_zeros()) {
            if (exp >> j) & 1 == 1 {
                result *= base;
            }
            base = base.square();
        }
        result
    }

    #[must_use]
    #[inline(always)]
    fn exp_power_of_2(&self, power_log: usize) -> Self {
        let mut res = *self;
        for _ in 0..power_log {
            res = res.square();
        }
        res
    }

    #[must_use]
    fn try_inverse(&self) -> Option<Self>;

    #[must_use]
    fn inverse(&self) -> Self {
        self.try_inverse().expect("Tried to invert zero")
    }
}

pub trait PrimeField64: Field {
    const ORDER_U64: u64;

    #[must_use]
    fn as_canonical_u64(&self) -> u64;

    /// The element a word stands for, reduced or not.
    #[must_use]
    fn from_u64(int: u64) -> Self;
}
