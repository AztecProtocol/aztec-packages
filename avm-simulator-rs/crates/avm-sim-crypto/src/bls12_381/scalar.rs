//! BLS12-381's scalar field, the field of EIP-4844's blob polynomials.

use core::fmt;
use core::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

use ark_ff::{BigInt, Field, MontConfig, PrimeField};

use crate::advice::{Advice, Advisor, Request};

/// An element of BLS12-381's scalar field, whose modulus `r` is below `2^255`.
///
/// It is represented as [`Fr`](crate::Fr) is: the canonical integer as four little-endian 64-bit
/// limbs. Multiplication is the zkVM's 256-bit modular multiplication precompile with this field's
/// modulus in SP1 and ZisK guests built with their feature, and arkworks' Montgomery multiplication
/// everywhere else.
#[derive(Clone, Copy, Eq, Default)]
pub struct Scalar([u64; 4]);

impl PartialEq for Scalar {
    fn eq(&self, other: &Scalar) -> bool {
        let [a0, a1, a2, a3] = self.0;
        let [b0, b1, b2, b3] = other.0;
        ((a0 ^ b0) | (a1 ^ b1) | (a2 ^ b2) | (a3 ^ b3)) == 0
    }
}

type ArkScalar = ark_bls12_381::Fr;

impl Scalar {
    pub const ZERO: Scalar = Scalar([0, 0, 0, 0]);
    pub const ONE: Scalar = Scalar([1, 0, 0, 0]);

    /// The field modulus `r` as little-endian 64-bit limbs.
    pub const MODULUS_LIMBS: [u64; 4] = <ark_bls12_381::FrConfig as MontConfig<4>>::MODULUS.0;

    /// Builds a field element from little-endian 64-bit limbs of a value below the modulus.
    /// Intended for constants: a value not below the modulus fails the build.
    pub const fn from_canonical_limbs_const(limbs: [u64; 4]) -> Scalar {
        assert!(below_modulus(&limbs), "not below the modulus");
        Scalar(limbs)
    }

    /// Builds a field element from little-endian 64-bit limbs; `None` if the value is not below the
    /// modulus.
    pub fn from_canonical_limbs(limbs: [u64; 4]) -> Option<Scalar> {
        below_modulus(&limbs).then_some(Scalar(limbs))
    }

    pub fn from_u64(v: u64) -> Scalar {
        Scalar([v, 0, 0, 0])
    }

    /// The same integer as a BN254 scalar, which is below BN254's modulus and so below this one.
    pub fn from_bn254(v: &crate::Fr) -> Scalar {
        Scalar(v.to_canonical_limbs())
    }

    /// Parses 32 big-endian bytes; `None` if the value is not below the modulus.
    pub fn from_be_bytes_canonical(bytes: &[u8; 32]) -> Option<Scalar> {
        let mut limbs = [0u64; 4];
        let (words, _) = bytes.as_chunks::<8>();
        for (limb, word) in limbs.iter_mut().rev().zip(words) {
            *limb = u64::from_be_bytes(*word);
        }
        Scalar::from_canonical_limbs(limbs)
    }

    /// Parses 31 big-endian bytes, a value below `2^248` and so below the modulus.
    pub fn from_be_bytes_31(bytes: &[u8; 31]) -> Scalar {
        let mut padded = [0u8; 32];
        padded[1..].copy_from_slice(bytes);
        let mut limbs = [0u64; 4];
        let (words, _) = padded.as_chunks::<8>();
        for (limb, word) in limbs.iter_mut().rev().zip(words) {
            *limb = u64::from_be_bytes(*word);
        }
        Scalar(limbs)
    }

    /// Parses big-endian bytes, reducing modulo `r`.
    pub fn from_be_bytes_reduce(bytes: &[u8]) -> Scalar {
        Scalar::from_ark(ArkScalar::from_be_bytes_mod_order(bytes))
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

    pub fn square(&self) -> Scalar {
        *self * *self
    }

    /// `self * b + c`. With ZisK's multiply-add precompile, one call.
    pub fn mul_add(self, b: Scalar, c: Scalar) -> Scalar {
        #[cfg(zkvm = "zisk")]
        {
            Scalar(crate::zisk::mul_add_mod(&self.0, &b.0, &c.0, &Scalar::MODULUS_LIMBS))
        }
        #[cfg(not(zkvm = "zisk"))]
        {
            self * b + c
        }
    }

    pub fn inverse(&self) -> Option<Scalar> {
        self.to_ark().inverse().map(Scalar::from_ark)
    }

    /// The inverse, computed through `advisor` and checked with one multiplication; `None` for
    /// zero.
    pub fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Scalar> {
        if self.is_zero() {
            return None;
        }
        let x = *self;
        Some(crate::advice!(advisor,
                            request: Request::InverseMod { value: &x.0, modulus: &Scalar::MODULUS_LIMBS },
                            compute: x.inverse().unwrap_or(Scalar::ZERO),
                            check: |inverse| *inverse * x == Scalar::ONE))
    }

    pub(crate) fn to_ark(self) -> ArkScalar {
        ArkScalar::from_bigint(BigInt(self.0)).unwrap_or_default()
    }

    pub(crate) fn from_ark(v: ArkScalar) -> Scalar {
        Scalar(v.into_bigint().0)
    }

    /// The arkworks element whose internal Montgomery representation is this integer; see
    /// `Fr::as_montgomery`.
    fn as_montgomery(self) -> ArkScalar {
        ArkScalar::new_unchecked(BigInt(self.0))
    }

    fn from_montgomery(v: ArkScalar) -> Scalar {
        Scalar(v.0.0)
    }
}

const fn below_modulus(limbs: &[u64; 4]) -> bool {
    let mut i = 4;
    while i > 0 {
        i -= 1;
        if limbs[i] != Scalar::MODULUS_LIMBS[i] {
            return limbs[i] < Scalar::MODULUS_LIMBS[i];
        }
    }
    false
}

#[cfg(zkvm = "sp1")]
fn mul_mod(a: Scalar, b: Scalar) -> Scalar {
    Scalar(crate::sp1::mul_mod(&a.0, &b.0, &Scalar::MODULUS_LIMBS))
}

#[cfg(zkvm = "zisk")]
fn mul_mod(a: Scalar, b: Scalar) -> Scalar {
    Scalar(crate::zisk::mul_mod(&a.0, &b.0, &Scalar::MODULUS_LIMBS))
}

/// `a * b mod r` in software, as `Fr`'s: two Montgomery multiplications.
#[cfg(not(mul_mod_precompile))]
fn mul_mod(a: Scalar, b: Scalar) -> Scalar {
    const R2: ArkScalar = ArkScalar::new_unchecked(<ark_bls12_381::FrConfig as MontConfig<4>>::R2);
    Scalar::from_montgomery(a.as_montgomery() * b.as_montgomery() * R2)
}

/// The encoding is the canonical integer as little-endian 64-bit limbs; decoding rejects integers
/// that are not below the modulus.
impl Advice for Scalar {
    const BYTES: usize = 32;

    fn encode(&self, out: &mut [u8]) {
        for (chunk, limb) in out.chunks_exact_mut(8).zip(self.0) {
            chunk.copy_from_slice(&limb.to_le_bytes());
        }
    }

    fn decode(bytes: &[u8]) -> Option<Scalar> {
        if bytes.len() != Self::BYTES {
            return None;
        }
        let mut limbs = [0u64; 4];
        for (limb, chunk) in limbs.iter_mut().zip(bytes.chunks_exact(8)) {
            *limb = u64::from_le_bytes(chunk.try_into().ok()?);
        }
        Scalar::from_canonical_limbs(limbs)
    }
}

impl Add for Scalar {
    type Output = Scalar;
    fn add(self, rhs: Scalar) -> Scalar {
        Scalar::from_montgomery(self.as_montgomery() + rhs.as_montgomery())
    }
}

impl Sub for Scalar {
    type Output = Scalar;
    fn sub(self, rhs: Scalar) -> Scalar {
        Scalar::from_montgomery(self.as_montgomery() - rhs.as_montgomery())
    }
}

impl Mul for Scalar {
    type Output = Scalar;
    fn mul(self, rhs: Scalar) -> Scalar {
        mul_mod(self, rhs)
    }
}

impl Neg for Scalar {
    type Output = Scalar;
    fn neg(self) -> Scalar {
        Scalar::from_montgomery(-self.as_montgomery())
    }
}

impl AddAssign for Scalar {
    fn add_assign(&mut self, rhs: Scalar) {
        *self = *self + rhs;
    }
}

impl SubAssign for Scalar {
    fn sub_assign(&mut self, rhs: Scalar) {
        *self = *self - rhs;
    }
}

impl MulAssign for Scalar {
    fn mul_assign(&mut self, rhs: Scalar) {
        *self = *self * rhs;
    }
}

impl fmt::Debug for Scalar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for Scalar {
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

    fn values() -> [Scalar; 7] {
        [
            Scalar::ZERO,
            Scalar::ONE,
            -Scalar::ONE,
            Scalar::from_u64(u64::MAX),
            Scalar::from_be_bytes_reduce(&[0xa5; 32]),
            Scalar::from_be_bytes_reduce(&[0x5a; 64]),
            Scalar::from_bn254(&-crate::Fr::ONE),
        ]
    }

    #[test]
    fn arithmetic_matches_arkworks() {
        for a in values() {
            for b in values() {
                assert_eq!(a + b, Scalar::from_ark(a.to_ark() + b.to_ark()));
                assert_eq!(a - b, Scalar::from_ark(a.to_ark() - b.to_ark()));
                assert_eq!(a * b, Scalar::from_ark(a.to_ark() * b.to_ark()));
                assert_eq!(a.mul_add(b, a), Scalar::from_ark(a.to_ark() * b.to_ark() + a.to_ark()));
            }
            assert_eq!(-a, Scalar::from_ark(-a.to_ark()));
        }
    }

    #[test]
    fn bytes_round_trip_and_reject_the_modulus() {
        for v in values() {
            assert_eq!(Scalar::from_be_bytes_canonical(&v.to_be_bytes()), Some(v));
        }
        assert_eq!(Scalar::from_canonical_limbs(Scalar::MODULUS_LIMBS), None);
        assert_eq!(Scalar::from_be_bytes_canonical(&[0xff; 32]), None);
        let bytes: [u8; 31] = core::array::from_fn(|i| i as u8 + 1);
        assert_eq!(Scalar::from_be_bytes_31(&bytes), Scalar::from_be_bytes_reduce(&bytes));
    }

    #[test]
    fn the_modulus_is_eip_4844s() {
        let bls_modulus = "73eda753299d7d483339d80809a1d80553bda402fffe5bfeffffffff00000001";
        let mut be = [0u8; 32];
        for (chunk, limb) in be.chunks_exact_mut(8).zip(Scalar::MODULUS_LIMBS.iter().rev()) {
            chunk.copy_from_slice(&limb.to_be_bytes());
        }
        let hex: alloc::string::String = be.iter().map(|b| alloc::format!("{b:02x}")).collect();
        assert_eq!(hex, bls_modulus);
    }

    #[test]
    fn advised_inverse() {
        let x = Scalar::from_be_bytes_reduce(&[0x37; 32]);
        assert_eq!(x * x.inverse_advised(&InPlace).unwrap_or_default(), Scalar::ONE);
        assert_eq!(Scalar::ZERO.inverse_advised(&InPlace), None);
    }
}
