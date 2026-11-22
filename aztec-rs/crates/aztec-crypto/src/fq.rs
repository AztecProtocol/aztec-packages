//! The BN254 base field, which is also Grumpkin's scalar field.

use core::fmt;
use core::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

use ark_ff::{BigInt, Field, MontConfig, PrimeField};

use crate::advice::{Advice, Advisor};

/// An element of the BN254 base field.
///
/// It is represented as [`Fr`](crate::Fr) is: the canonical integer as four little-endian 64-bit
/// limbs. Multiplication is the zkVM's 256-bit modular multiplication precompile with this field's
/// modulus in SP1 guests built with the `sp1` feature and ZisK guests built with the `zisk`
/// feature, and arkworks' Montgomery multiplication everywhere else.
///
/// It is laid out as its four limbs (`repr(transparent)`), as the zkVMs' precompiles read and
/// write them.
#[derive(Clone, Copy, Eq, Default)]
#[repr(transparent)]
pub struct Fq([u64; 4]);

impl PartialEq for Fq {
    fn eq(&self, other: &Fq) -> bool {
        let [a0, a1, a2, a3] = self.0;
        let [b0, b1, b2, b3] = other.0;
        ((a0 ^ b0) | (a1 ^ b1) | (a2 ^ b2) | (a3 ^ b3)) == 0
    }
}

type ArkFq = ark_bn254::Fq;

impl Fq {
    pub const ZERO: Fq = Fq([0, 0, 0, 0]);
    pub const ONE: Fq = Fq([1, 0, 0, 0]);

    /// The field modulus `q` as little-endian 64-bit limbs.
    pub const MODULUS_LIMBS: [u64; 4] = <ark_bn254::FqConfig as MontConfig<4>>::MODULUS.0;

    /// Builds a field element from little-endian 64-bit limbs of a value below the modulus.
    /// Intended for constants: a value not below the modulus fails the build.
    pub const fn from_canonical_limbs_const(limbs: [u64; 4]) -> Fq {
        assert!(below_modulus(&limbs), "not below the modulus");
        Fq(limbs)
    }

    /// Builds a field element from little-endian 64-bit limbs; `None` if the value is not below the
    /// modulus.
    pub fn from_canonical_limbs(limbs: [u64; 4]) -> Option<Fq> {
        below_modulus(&limbs).then_some(Fq(limbs))
    }

    /// Builds a field element from the limbs of a value a zkVM's precompile constrains to be
    /// below the modulus.
    #[cfg(zkvm = "sp1")]
    pub(crate) const fn from_reduced_limbs(limbs: [u64; 4]) -> Fq {
        Fq(limbs)
    }

    pub fn from_u64(v: u64) -> Fq {
        Fq([v, 0, 0, 0])
    }

    /// Parses 32 big-endian bytes; `None` if the value is not below the modulus.
    pub fn from_be_bytes_canonical(bytes: &[u8; 32]) -> Option<Fq> {
        let mut limbs = [0u64; 4];
        let (words, _) = bytes.as_chunks::<8>();
        for (limb, word) in limbs.iter_mut().rev().zip(words) {
            *limb = u64::from_be_bytes(*word);
        }
        Fq::from_canonical_limbs(limbs)
    }

    pub fn to_be_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (chunk, limb) in out.chunks_exact_mut(8).zip(self.0.iter().rev()) {
            chunk.copy_from_slice(&limb.to_be_bytes());
        }
        out
    }

    /// The canonical integer as little-endian 64-bit limbs.
    pub fn to_canonical_limbs(&self) -> [u64; 4] {
        self.0
    }

    pub fn is_zero(&self) -> bool {
        let [l0, l1, l2, l3] = self.0;
        (l0 | l1 | l2 | l3) == 0
    }

    pub fn inverse(&self) -> Option<Fq> {
        self.to_ark().inverse().map(Fq::from_ark)
    }

    /// The inverse, computed through `advisor` ([`Advisor::inverse_mod`]) and checked with one
    /// multiplication; `None` for zero.
    ///
    /// # Panics
    ///
    /// If the advised inverse is not canonical or not the inverse, as [`advise`](crate::advice::advise)
    /// does.
    pub fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Fq> {
        if self.is_zero() {
            return None;
        }
        let x = *self;
        let limbs = advisor
            .inverse_mod(&x.0, &Fq::MODULUS_LIMBS, &mut || x.inverse().unwrap_or(Fq::ZERO).0);
        match Fq::from_canonical_limbs(limbs) {
            Some(inverse) if inverse * x == Fq::ONE => Some(inverse),
            _ => panic!("advice rejected"),
        }
    }

    pub fn square(&self) -> Fq {
        *self * *self
    }

    pub fn double(&self) -> Fq {
        *self + *self
    }

    pub(crate) fn to_ark(self) -> ArkFq {
        ArkFq::from_bigint(BigInt(self.0)).unwrap_or_default()
    }

    pub(crate) fn from_ark(v: ArkFq) -> Fq {
        Fq(v.into_bigint().0)
    }

    /// The arkworks element whose internal Montgomery representation is this integer; see
    /// `Fr::as_montgomery`.
    fn as_montgomery(self) -> ArkFq {
        ArkFq::new_unchecked(BigInt(self.0))
    }

    fn from_montgomery(v: ArkFq) -> Fq {
        Fq(v.0.0)
    }
}

const fn below_modulus(limbs: &[u64; 4]) -> bool {
    let mut i = 4;
    while i > 0 {
        i -= 1;
        if limbs[i] != Fq::MODULUS_LIMBS[i] {
            return limbs[i] < Fq::MODULUS_LIMBS[i];
        }
    }
    false
}

#[cfg(zkvm = "sp1")]
fn mul_mod(a: Fq, b: Fq) -> Fq {
    Fq(crate::sp1::mul_mod(&a.0, &b.0, &Fq::MODULUS_LIMBS))
}

#[cfg(zkvm = "zisk")]
fn mul_mod(a: Fq, b: Fq) -> Fq {
    Fq(crate::zisk::mul_mod(&a.0, &b.0, &Fq::MODULUS_LIMBS))
}

/// `a * b mod q` in software, as `Fr`'s: two Montgomery multiplications.
#[cfg(not(mul_mod_precompile))]
fn mul_mod(a: Fq, b: Fq) -> Fq {
    const R2: ArkFq = ArkFq::new_unchecked(<ark_bn254::FqConfig as MontConfig<4>>::R2);
    Fq::from_montgomery(a.as_montgomery() * b.as_montgomery() * R2)
}

impl From<u64> for Fq {
    fn from(v: u64) -> Fq {
        Fq::from_u64(v)
    }
}

/// The encoding is the canonical integer as little-endian 64-bit limbs; decoding rejects integers
/// that are not below the modulus.
impl Advice for Fq {
    const BYTES: usize = 32;

    fn encode(&self, out: &mut [u8]) {
        for (chunk, limb) in out.chunks_exact_mut(8).zip(self.0) {
            chunk.copy_from_slice(&limb.to_le_bytes());
        }
    }

    fn decode(bytes: &[u8]) -> Option<Fq> {
        if bytes.len() != Self::BYTES {
            return None;
        }
        let mut limbs = [0u64; 4];
        for (limb, chunk) in limbs.iter_mut().zip(bytes.chunks_exact(8)) {
            *limb = u64::from_le_bytes(chunk.try_into().ok()?);
        }
        Fq::from_canonical_limbs(limbs)
    }
}

impl Add for Fq {
    type Output = Fq;
    fn add(self, rhs: Fq) -> Fq {
        Fq::from_montgomery(self.as_montgomery() + rhs.as_montgomery())
    }
}

impl Sub for Fq {
    type Output = Fq;
    fn sub(self, rhs: Fq) -> Fq {
        Fq::from_montgomery(self.as_montgomery() - rhs.as_montgomery())
    }
}

impl Mul for Fq {
    type Output = Fq;
    fn mul(self, rhs: Fq) -> Fq {
        mul_mod(self, rhs)
    }
}

impl Neg for Fq {
    type Output = Fq;
    fn neg(self) -> Fq {
        Fq::from_montgomery(-self.as_montgomery())
    }
}

impl AddAssign for Fq {
    fn add_assign(&mut self, rhs: Fq) {
        *self = *self + rhs;
    }
}

impl SubAssign for Fq {
    fn sub_assign(&mut self, rhs: Fq) {
        *self = *self - rhs;
    }
}

impl MulAssign for Fq {
    fn mul_assign(&mut self, rhs: Fq) {
        *self = *self * rhs;
    }
}

impl fmt::Debug for Fq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for Fq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("0x")?;
        for b in self.to_be_bytes() {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advice::InPlace;

    fn reduce(bytes: &[u8]) -> Fq {
        Fq::from_ark(ArkFq::from_be_bytes_mod_order(bytes))
    }

    #[test]
    fn arithmetic_matches_arkworks() {
        let values = [
            Fq::ZERO,
            Fq::ONE,
            -Fq::ONE,
            Fq::from_u64(u64::MAX),
            reduce(&[0xa5; 32]),
            reduce(&[0x5a; 64]),
        ];
        for a in values {
            for b in values {
                assert_eq!(a + b, Fq::from_ark(a.to_ark() + b.to_ark()));
                assert_eq!(a - b, Fq::from_ark(a.to_ark() - b.to_ark()));
                assert_eq!(a * b, Fq::from_ark(a.to_ark() * b.to_ark()));
            }
            assert_eq!(-a, Fq::from_ark(-a.to_ark()));
        }
    }

    #[test]
    fn modulus_is_not_canonical() {
        assert_eq!(Fq::from_canonical_limbs(Fq::MODULUS_LIMBS), None);
        let minus_one = -Fq::ONE;
        assert_eq!(Fq::from_be_bytes_canonical(&minus_one.to_be_bytes()), Some(minus_one));
        assert_eq!(Fq::from_be_bytes_canonical(&[0xff; 32]), None);
    }

    #[test]
    fn advised_inverse() {
        let x = reduce(&[0x37; 32]);
        assert_eq!(x * x.inverse_advised(&InPlace).unwrap_or_default(), Fq::ONE);
        assert_eq!(Fq::ZERO.inverse_advised(&InPlace), None);
    }
}
