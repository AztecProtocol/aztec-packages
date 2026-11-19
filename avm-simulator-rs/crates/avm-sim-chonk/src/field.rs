//! The field abstraction the verifier is written against, implemented by the BN254 scalar field
//! [`Fr`] and base field [`Fq`] of `avm-sim-crypto`.
//!
//! From bb-ref `src/base/field.rs` (`FieldLike`), without its in-circuit parts and its arkworks
//! bound. Inverses come through an [`Advisor`].

use core::fmt::Debug;
use core::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fq, Fr};

pub trait FieldLike:
    Copy
    + Debug
    + PartialEq
    + Default
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Neg<Output = Self>
    + for<'a> Add<&'a Self, Output = Self>
    + for<'a> Sub<&'a Self, Output = Self>
    + for<'a> Mul<&'a Self, Output = Self>
    + AddAssign
    + SubAssign
    + MulAssign
    + for<'a> AddAssign<&'a Self>
    + for<'a> SubAssign<&'a Self>
    + for<'a> MulAssign<&'a Self>
{
    fn zero() -> Self;
    fn one() -> Self;
    fn from_u64(v: u64) -> Self;
    fn is_zero(&self) -> bool;
    /// The canonical integer as little-endian 64-bit limbs.
    fn to_limbs(&self) -> [u64; 4];
    /// The inverse through `advisor`; zero for zero, as bb's field inversion gives.
    fn invert(&self, advisor: &dyn Advisor) -> Self;

    fn sqr(&self) -> Self {
        *self * *self
    }
    /// `x^5` as `(x²)²·x`.
    fn pow5(&self) -> Self {
        self.sqr().sqr() * self
    }
    /// bb `x + x` with both operands the same object.
    fn dbl(&self) -> Self {
        *self + *self
    }
    /// bb `x * x` with both operands the same object.
    fn mul_self(&self) -> Self {
        *self * *self
    }
    fn pow_u64(&self, mut e: u64) -> Self {
        let mut base = *self;
        let mut acc = Self::one();
        while e > 0 {
            if e & 1 == 1 {
                acc *= &base;
            }
            base = base.sqr();
            e >>= 1;
        }
        acc
    }
    /// bb `operator/`.
    fn div(&self, other: &Self, advisor: &dyn Advisor) -> Self {
        *self * other.invert(advisor)
    }
    /// bb `madd`: `self * to_mul + Σ to_add`.
    fn madd(&self, to_mul: &Self, to_add: &[Self]) -> Self {
        let mut acc = *self * to_mul;
        for a in to_add {
            acc += a;
        }
        acc
    }
    /// bb bigfield `mult_madd`: `Σ left_i * right_i + Σ to_add`.
    fn mult_madd(left: &[Self], right: &[Self], to_add: &[Self]) -> Self {
        let mut acc = Self::zero();
        for (l, r) in left.iter().zip(right) {
            acc += *l * r;
        }
        for a in to_add {
            acc += a;
        }
        acc
    }
}

macro_rules! field_like {
    ($F:ty) => {
        impl FieldLike for $F {
            fn zero() -> Self {
                <$F>::ZERO
            }
            fn one() -> Self {
                <$F>::ONE
            }
            fn from_u64(v: u64) -> Self {
                <$F>::from_u64(v)
            }
            fn is_zero(&self) -> bool {
                <$F>::is_zero(self)
            }
            fn to_limbs(&self) -> [u64; 4] {
                self.to_canonical_limbs()
            }
            fn invert(&self, advisor: &dyn Advisor) -> Self {
                crate::stats::inversion::<$F>();
                self.inverse_advised(advisor).unwrap_or(<$F>::ZERO)
            }
        }
    };
}
field_like!(Fr);
field_like!(Fq);

/// Invert every element of `v` with one advised inversion and three multiplications per element
/// (Montgomery's trick); zeros stay zero.
pub fn batch_invert<F: FieldLike>(v: &mut [F], advisor: &dyn Advisor) {
    let mut prefix = alloc::vec::Vec::with_capacity(v.len());
    let mut acc = F::one();
    for x in v.iter() {
        prefix.push(acc);
        if !x.is_zero() {
            acc *= x;
        }
    }
    let mut inverse = acc.invert(advisor);
    for (x, before) in v.iter_mut().zip(prefix).rev() {
        if !x.is_zero() {
            let x_inverse = inverse * before;
            inverse *= &*x;
            *x = x_inverse;
        }
    }
}

/// A field constant from its hexadecimal integer (`0x` and at most 64 digits), as little-endian
/// 64-bit limbs.
pub const fn hex_limbs(s: &str) -> [u64; 4] {
    let b = s.as_bytes();
    let start = if b.len() >= 2 && b[0] == b'0' && b[1] == b'x' { 2 } else { 0 };
    assert!(b.len() - start <= 64, "more than 64 hex digits");
    let mut limbs = [0u64; 4];
    let mut digit = 0;
    let mut i = b.len();
    while i > start {
        i -= 1;
        let d = match b[i] {
            c @ b'0'..=b'9' => c - b'0',
            c @ b'a'..=b'f' => c - b'a' + 10,
            c @ b'A'..=b'F' => c - b'A' + 10,
            _ => panic!("not a hex digit"),
        };
        limbs[digit / 16] |= (d as u64) << (4 * (digit % 16));
        digit += 1;
    }
    limbs
}

pub const fn fr_hex(s: &str) -> Fr {
    Fr::from_canonical_limbs_const(hex_limbs(s))
}

pub const fn fq_hex(s: &str) -> Fq {
    Fq::from_canonical_limbs_const(hex_limbs(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use avm_sim_crypto::advice::InPlace;

    #[test]
    fn hex_constants_parse() {
        assert_eq!(fr_hex("0x2a"), Fr::from_u64(42));
        assert_eq!(fq_hex("0x0100000000000000000"), Fq::from_canonical_limbs_const([0, 16, 0, 0]));
    }

    #[test]
    fn batch_inversion_matches_single_inversions() {
        let mut v = [Fr::from_u64(3), Fr::ZERO, Fr::from_u64(1 << 40), -Fr::ONE];
        let expected = v.map(|x| x.invert(&InPlace));
        batch_invert(&mut v, &InPlace);
        assert_eq!(v, expected);
    }
}
