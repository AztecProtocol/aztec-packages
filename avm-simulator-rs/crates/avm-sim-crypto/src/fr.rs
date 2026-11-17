//! The BN254 scalar field.

use core::fmt;
use core::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

use ark_ff::{BigInt, BigInteger, Field, PrimeField, Zero};

use crate::advice::{Advice, Advisor};

/// An element of the BN254 scalar field (the AVM's native field, `FF` in C++).
///
/// `Fr` intentionally does not implement `Ord`: use [`Fr::lt`], [`Fr::gt`] or [`FrKey`] for numeric
/// comparisons and ordered collections.
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Fr(pub(crate) ark_bn254::Fr);

/// The canonical integer of an [`Fr`], as four 64-bit limbs, most significant first.
///
/// The derived order is the numeric order of the canonical integers. Use it as the key of ordered
/// maps and sets.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Debug)]
pub struct FrKey(pub [u64; 4]);

impl Fr {
    pub const ZERO: Fr = Fr::from_canonical_limbs_const([0, 0, 0, 0]);
    pub const ONE: Fr = Fr::from_canonical_limbs_const([1, 0, 0, 0]);

    /// The field modulus `p` as little-endian 64-bit limbs.
    pub const MODULUS_LIMBS: [u64; 4] = <ark_bn254::FrConfig as ark_ff::MontConfig<4>>::MODULUS.0;

    /// Builds a field element from little-endian 64-bit limbs of a value known to be below the
    /// modulus. Intended for constants.
    pub const fn from_canonical_limbs_const(limbs: [u64; 4]) -> Fr {
        Fr(ark_ff::Fp::new(BigInt::new(limbs)))
    }

    /// Builds a field element from little-endian 64-bit limbs; `None` if the value is not below the
    /// modulus.
    pub fn from_canonical_limbs(limbs: [u64; 4]) -> Option<Fr> {
        ark_bn254::Fr::from_bigint(BigInt::new(limbs)).map(Fr)
    }

    pub fn from_u64(v: u64) -> Fr {
        Fr(ark_bn254::Fr::from(v))
    }

    pub fn from_u128(v: u128) -> Fr {
        Fr(ark_bn254::Fr::from(v))
    }

    pub fn from_bool(v: bool) -> Fr {
        if v { Fr::ONE } else { Fr::ZERO }
    }

    /// Parses 32 big-endian bytes; `None` if the value is not below the modulus.
    pub fn from_be_bytes_canonical(bytes: &[u8; 32]) -> Option<Fr> {
        Fr::from_canonical_limbs(be_bytes_to_le_limbs(bytes))
    }

    /// Parses big-endian bytes, reducing modulo `p`.
    pub fn from_be_bytes_reduce(bytes: &[u8]) -> Fr {
        Fr(ark_bn254::Fr::from_be_bytes_mod_order(bytes))
    }

    pub fn to_be_bytes(&self) -> [u8; 32] {
        let mut out = [0u8; 32];
        let limbs = self.to_canonical_limbs();
        for (chunk, limb) in out.chunks_exact_mut(8).zip(limbs.iter().rev()) {
            chunk.copy_from_slice(&limb.to_be_bytes());
        }
        out
    }

    /// The canonical integer as little-endian 64-bit limbs.
    pub fn to_canonical_limbs(&self) -> [u64; 4] {
        self.0.into_bigint().0
    }

    pub fn key(&self) -> FrKey {
        let [l0, l1, l2, l3] = self.to_canonical_limbs();
        FrKey([l3, l2, l1, l0])
    }

    pub fn from_key(key: &FrKey) -> Fr {
        let [l3, l2, l1, l0] = key.0;
        // A key is only ever built from a canonical field element.
        Fr::from_canonical_limbs([l0, l1, l2, l3]).unwrap_or_default()
    }

    /// The low 128 bits of the canonical integer.
    pub fn low_u128(&self) -> u128 {
        let [l0, l1, _, _] = self.to_canonical_limbs();
        (u128::from(l1) << 64) | u128::from(l0)
    }

    /// The low 64 bits of the canonical integer.
    pub fn low_u64(&self) -> u64 {
        self.to_canonical_limbs()[0]
    }

    /// The low 32 bits of the canonical integer.
    pub fn low_u32(&self) -> u32 {
        self.low_u64() as u32
    }

    /// The low 16 bits of the canonical integer.
    pub fn low_u16(&self) -> u16 {
        self.low_u64() as u16
    }

    /// The low 8 bits of the canonical integer.
    pub fn low_u8(&self) -> u8 {
        self.low_u64() as u8
    }

    /// The lowest bit of the canonical integer.
    pub fn low_bit(&self) -> bool {
        self.low_u64() & 1 == 1
    }

    /// The canonical integer if it fits in 128 bits.
    pub fn to_u128(&self) -> Option<u128> {
        let [_, _, l2, l3] = self.to_canonical_limbs();
        (l2 == 0 && l3 == 0).then(|| self.low_u128())
    }

    /// The canonical integer if it fits in 64 bits.
    pub fn to_u64(&self) -> Option<u64> {
        let [l0, l1, l2, l3] = self.to_canonical_limbs();
        (l1 == 0 && l2 == 0 && l3 == 0).then_some(l0)
    }

    /// The canonical integer if it fits in 32 bits.
    pub fn to_u32(&self) -> Option<u32> {
        self.to_u64().and_then(|v| u32::try_from(v).ok())
    }

    /// Number of significant bits of the canonical integer.
    pub fn num_bits(&self) -> u32 {
        self.0.into_bigint().num_bits()
    }

    /// Bit `i` (little-endian) of the canonical integer.
    pub fn bit(&self, i: u32) -> bool {
        self.0.into_bigint().get_bit(i as usize)
    }

    pub fn is_zero(&self) -> bool {
        self.0.is_zero()
    }

    pub fn inverse(&self) -> Option<Fr> {
        self.0.inverse().map(Fr)
    }

    /// The inverse, computed through `advisor` and checked with one multiplication; `None` for
    /// zero.
    pub fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Fr> {
        if self.is_zero() {
            return None;
        }
        let x = *self;
        Some(crate::advice!(advisor, compute: x.inverse().unwrap_or(Fr::ZERO),
                            check: |inverse| *inverse * x == Fr::ONE))
    }

    pub fn square(&self) -> Fr {
        Fr(self.0.square())
    }

    /// Numeric comparison of canonical integers.
    pub fn lt(&self, other: &Fr) -> bool {
        self.key() < other.key()
    }

    /// Numeric comparison of canonical integers.
    pub fn gt(&self, other: &Fr) -> bool {
        self.key() > other.key()
    }
}

fn be_bytes_to_le_limbs(bytes: &[u8; 32]) -> [u64; 4] {
    let mut limbs = [0u64; 4];
    for (limb, chunk) in limbs.iter_mut().rev().zip(bytes.chunks_exact(8)) {
        let mut word = [0u8; 8];
        word.copy_from_slice(chunk);
        *limb = u64::from_be_bytes(word);
    }
    limbs
}

impl From<u64> for Fr {
    fn from(v: u64) -> Fr {
        Fr::from_u64(v)
    }
}

impl From<u32> for Fr {
    fn from(v: u32) -> Fr {
        Fr::from_u64(u64::from(v))
    }
}

impl From<u128> for Fr {
    fn from(v: u128) -> Fr {
        Fr::from_u128(v)
    }
}

impl From<bool> for Fr {
    fn from(v: bool) -> Fr {
        Fr::from_bool(v)
    }
}

/// The encoding is the internal (Montgomery) representation, as little-endian 64-bit limbs, so
/// that decoding converts nothing; it rejects representations that are not below the modulus.
impl Advice for Fr {
    const BYTES: usize = 32;

    fn encode(&self, out: &mut [u8]) {
        for (chunk, limb) in out.chunks_exact_mut(8).zip(self.0.0.0) {
            chunk.copy_from_slice(&limb.to_le_bytes());
        }
    }

    fn decode(bytes: &[u8]) -> Option<Fr> {
        if bytes.len() != Self::BYTES {
            return None;
        }
        let mut limbs = [0u64; 4];
        for (limb, chunk) in limbs.iter_mut().zip(bytes.chunks_exact(8)) {
            *limb = u64::from_le_bytes(chunk.try_into().ok()?);
        }
        let representation = BigInt::new(limbs);
        (representation < <ark_bn254::FrConfig as ark_ff::MontConfig<4>>::MODULUS)
            .then(|| Fr(ark_ff::Fp::new_unchecked(representation)))
    }
}

impl Add for Fr {
    type Output = Fr;
    fn add(self, rhs: Fr) -> Fr {
        Fr(self.0 + rhs.0)
    }
}

impl Sub for Fr {
    type Output = Fr;
    fn sub(self, rhs: Fr) -> Fr {
        Fr(self.0 - rhs.0)
    }
}

impl Mul for Fr {
    type Output = Fr;
    fn mul(self, rhs: Fr) -> Fr {
        Fr(self.0 * rhs.0)
    }
}

impl Neg for Fr {
    type Output = Fr;
    fn neg(self) -> Fr {
        Fr(-self.0)
    }
}

impl AddAssign for Fr {
    fn add_assign(&mut self, rhs: Fr) {
        self.0 += rhs.0;
    }
}

impl SubAssign for Fr {
    fn sub_assign(&mut self, rhs: Fr) {
        self.0 -= rhs.0;
    }
}

impl MulAssign for Fr {
    fn mul_assign(&mut self, rhs: Fr) {
        self.0 *= rhs.0;
    }
}

impl fmt::Debug for Fr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for Fr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("0x")?;
        for b in self.to_be_bytes() {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

impl serde::Serialize for Fr {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&self.to_be_bytes(), serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Fr {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Fr, D::Error> {
        let bytes = <[u8; 32] as serde::Deserialize>::deserialize(deserializer)?;
        Fr::from_be_bytes_canonical(&bytes)
            .ok_or_else(|| serde::de::Error::custom("field element is not canonical"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn modulus_be_bytes() -> [u8; 32] {
        let mut out = [0u8; 32];
        for (chunk, limb) in out.chunks_exact_mut(8).zip(Fr::MODULUS_LIMBS.iter().rev()) {
            chunk.copy_from_slice(&limb.to_be_bytes());
        }
        out
    }

    #[test]
    fn canonical_bytes_round_trip() {
        let x = Fr::from_u128(0x0123_4567_89ab_cdef_fedc_ba98_7654_3210);
        assert_eq!(Fr::from_be_bytes_canonical(&x.to_be_bytes()), Some(x));
        let minus_one = -Fr::ONE;
        assert_eq!(Fr::from_be_bytes_canonical(&minus_one.to_be_bytes()), Some(minus_one));
    }

    #[test]
    fn rejects_non_canonical_bytes() {
        let p = modulus_be_bytes();
        assert_eq!(Fr::from_be_bytes_canonical(&p), None);
        assert_eq!(Fr::from_be_bytes_canonical(&[0xff; 32]), None);
        assert_eq!(Fr::from_be_bytes_reduce(&p), Fr::ZERO);
    }

    #[test]
    fn truncations_take_low_bits() {
        let x = -Fr::ONE; // p - 1
        let limbs = x.to_canonical_limbs();
        assert_eq!(x.low_u64(), limbs[0]);
        assert_eq!(x.low_u8(), limbs[0] as u8);
        assert_eq!(x.low_u128(), (u128::from(limbs[1]) << 64) | u128::from(limbs[0]));
        assert_eq!(x.to_u128(), None);
        assert_eq!(Fr::from_u64(42).to_u32(), Some(42));
        assert_eq!(Fr::from_u64(u64::MAX).to_u32(), None);
    }

    #[test]
    fn numeric_order() {
        let a = Fr::from_u64(5);
        let b = Fr::from_u128(1u128 << 100);
        let c = -Fr::ONE;
        assert!(a.lt(&b) && b.lt(&c) && c.gt(&a));
        assert!(!a.lt(&a) && !a.gt(&a));
        assert_eq!(Fr::from_key(&c.key()), c);
    }

    #[test]
    fn inverse_of_zero_is_none() {
        assert_eq!(Fr::ZERO.inverse(), None);
        let x = Fr::from_u64(7);
        assert_eq!(x * x.inverse().unwrap_or_default(), Fr::ONE);
    }

    #[test]
    fn bits() {
        let x = Fr::from_u64(0b1011);
        assert_eq!(x.num_bits(), 4);
        assert!(x.bit(0) && x.bit(1) && !x.bit(2) && x.bit(3) && !x.bit(200));
        assert_eq!((-Fr::ONE).num_bits(), 254);
    }
}
