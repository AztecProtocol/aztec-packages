//! BLS12-381's base field.

use core::fmt;
use core::ops::{Add, Mul, Neg, Sub};

use ark_ff::{BigInt, Field, MontConfig, PrimeField};

/// An element of BLS12-381's base field, whose modulus `p` has 381 bits.
///
/// It holds its canonical integer as six little-endian 64-bit limbs. Multiplication is the zkVM's
/// precompile in SP1 and ZisK guests built with their feature (SP1's BLS12-381 field multiplication,
/// ZisK's 384-bit modular multiply-add), and arkworks' Montgomery multiplication everywhere else.
#[derive(Clone, Copy, Eq, Default)]
pub struct Fp([u64; 6]);

impl PartialEq for Fp {
    fn eq(&self, other: &Fp) -> bool {
        self.0.iter().zip(&other.0).fold(0, |acc, (a, b)| acc | (a ^ b)) == 0
    }
}

type ArkFp = ark_bls12_381::Fq;

impl Fp {
    pub const ZERO: Fp = Fp([0; 6]);
    pub const ONE: Fp = Fp([1, 0, 0, 0, 0, 0]);

    /// The field modulus `p` as little-endian 64-bit limbs.
    pub const MODULUS_LIMBS: [u64; 6] = <ark_bls12_381::FqConfig as MontConfig<6>>::MODULUS.0;

    /// Builds a field element from little-endian 64-bit limbs of a value below the modulus.
    /// Intended for constants: a value not below the modulus fails the build.
    pub const fn from_canonical_limbs_const(limbs: [u64; 6]) -> Fp {
        assert!(below_modulus(&limbs), "not below the modulus");
        Fp(limbs)
    }

    /// Builds a field element from little-endian 64-bit limbs; `None` if the value is not below the
    /// modulus.
    pub fn from_canonical_limbs(limbs: [u64; 6]) -> Option<Fp> {
        below_modulus(&limbs).then_some(Fp(limbs))
    }

    /// Builds a field element from the limbs of a value a zkVM's precompile constrains to be
    /// below the modulus.
    #[cfg(mul_mod_precompile)]
    pub(crate) const fn from_reduced_limbs(limbs: [u64; 6]) -> Fp {
        Fp(limbs)
    }

    pub fn from_u64(v: u64) -> Fp {
        Fp([v, 0, 0, 0, 0, 0])
    }

    /// Parses 48 big-endian bytes; `None` if the value is not below the modulus.
    pub fn from_be_bytes_canonical(bytes: &[u8; 48]) -> Option<Fp> {
        let mut limbs = [0u64; 6];
        let (words, _) = bytes.as_chunks::<8>();
        for (limb, word) in limbs.iter_mut().rev().zip(words) {
            *limb = u64::from_be_bytes(*word);
        }
        Fp::from_canonical_limbs(limbs)
    }

    pub fn to_be_bytes(&self) -> [u8; 48] {
        let mut out = [0u8; 48];
        for (chunk, limb) in out.chunks_exact_mut(8).zip(self.0.iter().rev()) {
            chunk.copy_from_slice(&limb.to_be_bytes());
        }
        out
    }

    /// The canonical integer as little-endian 64-bit limbs.
    pub fn to_canonical_limbs(&self) -> [u64; 6] {
        self.0
    }

    pub fn is_zero(&self) -> bool {
        self.0.iter().fold(0, |acc, l| acc | l) == 0
    }

    pub fn square(&self) -> Fp {
        *self * *self
    }

    /// Whether the canonical integer is above that of `-self`, that is above `(p - 1) / 2`: the
    /// sign of a compressed point's `y` (the "lexicographically largest" flag).
    pub fn is_lexicographically_largest(&self) -> bool {
        const HALF: [u64; 6] = half_modulus();
        for (a, h) in self.0.iter().zip(&HALF).rev() {
            if a != h {
                return a > h;
            }
        }
        false
    }

    pub fn inverse(&self) -> Option<Fp> {
        self.to_ark().inverse().map(Fp::from_ark)
    }

    pub(crate) fn to_ark(self) -> ArkFp {
        ArkFp::from_bigint(BigInt(self.0)).unwrap_or_default()
    }

    pub(crate) fn from_ark(v: ArkFp) -> Fp {
        Fp(v.into_bigint().0)
    }

    /// The arkworks element whose internal Montgomery representation is this integer; see
    /// `Fr::as_montgomery`.
    fn as_montgomery(self) -> ArkFp {
        ArkFp::new_unchecked(BigInt(self.0))
    }

    fn from_montgomery(v: ArkFp) -> Fp {
        Fp(v.0.0)
    }
}

const fn below_modulus(limbs: &[u64; 6]) -> bool {
    let mut i = 6;
    while i > 0 {
        i -= 1;
        if limbs[i] != Fp::MODULUS_LIMBS[i] {
            return limbs[i] < Fp::MODULUS_LIMBS[i];
        }
    }
    false
}

/// `(p - 1) / 2`: `p` is odd, so this is `p >> 1`.
const fn half_modulus() -> [u64; 6] {
    let p = Fp::MODULUS_LIMBS;
    let mut out = [0u64; 6];
    let mut i = 0;
    while i < 6 {
        let high = if i < 5 { p[i + 1] << 63 } else { 0 };
        out[i] = (p[i] >> 1) | high;
        i += 1;
    }
    out
}

#[cfg(zkvm = "sp1")]
fn mul_mod(a: Fp, b: Fp) -> Fp {
    Fp(crate::sp1::bls12_381_fp_mul(&a.0, &b.0))
}

#[cfg(zkvm = "zisk")]
fn mul_mod(a: Fp, b: Fp) -> Fp {
    Fp(crate::zisk::mul_mod_384(&a.0, &b.0, &Fp::MODULUS_LIMBS))
}

/// `a * b mod p` in software, as `Fr`'s: two Montgomery multiplications.
#[cfg(not(mul_mod_precompile))]
fn mul_mod(a: Fp, b: Fp) -> Fp {
    const R2: ArkFp = ArkFp::new_unchecked(<ark_bls12_381::FqConfig as MontConfig<6>>::R2);
    Fp::from_montgomery(a.as_montgomery() * b.as_montgomery() * R2)
}

impl Add for Fp {
    type Output = Fp;
    fn add(self, rhs: Fp) -> Fp {
        Fp::from_montgomery(self.as_montgomery() + rhs.as_montgomery())
    }
}

impl Sub for Fp {
    type Output = Fp;
    fn sub(self, rhs: Fp) -> Fp {
        Fp::from_montgomery(self.as_montgomery() - rhs.as_montgomery())
    }
}

impl Mul for Fp {
    type Output = Fp;
    fn mul(self, rhs: Fp) -> Fp {
        mul_mod(self, rhs)
    }
}

impl Neg for Fp {
    type Output = Fp;
    fn neg(self) -> Fp {
        Fp::from_montgomery(-self.as_montgomery())
    }
}

impl fmt::Debug for Fp {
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

    fn reduce(bytes: &[u8]) -> Fp {
        Fp::from_ark(ArkFp::from_be_bytes_mod_order(bytes))
    }

    #[test]
    fn arithmetic_matches_arkworks() {
        let values = [
            Fp::ZERO,
            Fp::ONE,
            -Fp::ONE,
            Fp::from_u64(u64::MAX),
            reduce(&[0xa5; 48]),
            reduce(&[0x5a; 96]),
        ];
        for a in values {
            for b in values {
                assert_eq!(a + b, Fp::from_ark(a.to_ark() + b.to_ark()));
                assert_eq!(a - b, Fp::from_ark(a.to_ark() - b.to_ark()));
                assert_eq!(a * b, Fp::from_ark(a.to_ark() * b.to_ark()));
            }
            assert_eq!(-a, Fp::from_ark(-a.to_ark()));
            assert_eq!(Fp::from_be_bytes_canonical(&a.to_be_bytes()), Some(a));
        }
        assert_eq!(Fp::from_canonical_limbs(Fp::MODULUS_LIMBS), None);
    }

    #[test]
    fn exactly_one_of_a_value_and_its_negation_is_largest() {
        for v in [Fp::ONE, reduce(&[0xa5; 48]), reduce(&[0x11; 48])] {
            assert_ne!(v.is_lexicographically_largest(), (-v).is_lexicographically_largest());
        }
        assert!(!Fp::ZERO.is_lexicographically_largest());
        assert!((-Fp::ONE).is_lexicographically_largest());
    }
}
