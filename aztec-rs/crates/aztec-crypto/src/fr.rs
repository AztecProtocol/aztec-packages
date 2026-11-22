//! The BN254 scalar field.

use core::fmt;
use core::ops::{Add, AddAssign, Mul, MulAssign, Neg, Sub, SubAssign};

use ark_ff::{BigInt, BigInteger, Field, MontConfig, PrimeField};

use crate::advice::{Advice, Advisor};

/// An element of the BN254 scalar field (the AVM's native field, `FF` in C++).
///
/// It holds its integer, which is below the modulus, as four little-endian 64-bit limbs, so that
/// converting to and from bytes or integers costs nothing. Multiplication is [`mul_mod`]: the
/// zkVM's 256-bit modular multiplication precompile in SP1 guests built with the `sp1` feature and
/// ZisK guests built with the `zisk` feature, and arkworks' Montgomery multiplication everywhere
/// else.
///
/// `Fr` intentionally does not implement `Ord`: use [`Fr::lt`], [`Fr::gt`] or [`FrKey`] for numeric
/// comparisons and ordered collections.
///
/// It is laid out as its four limbs (`repr(transparent)`), so that data compiled into a program
/// can be read in place as field elements.
#[derive(Clone, Copy, Eq, Default)]
#[repr(transparent)]
pub struct Fr([u64; 4]);

/// Compares the limbs directly: the derived comparison of the array calls `memcmp`, which costs
/// several times more in a zkVM.
impl PartialEq for Fr {
    fn eq(&self, other: &Fr) -> bool {
        let [a0, a1, a2, a3] = self.0;
        let [b0, b1, b2, b3] = other.0;
        ((a0 ^ b0) | (a1 ^ b1) | (a2 ^ b2) | (a3 ^ b3)) == 0
    }
}

impl core::hash::Hash for Fr {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

/// The canonical integer of an [`Fr`], as four 64-bit limbs, most significant first.
///
/// The derived order is the numeric order of the canonical integers. Use it as the key of ordered
/// maps and sets.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Debug)]
pub struct FrKey(pub [u64; 4]);

type ArkFr = ark_bn254::Fr;

impl Fr {
    pub const ZERO: Fr = Fr([0, 0, 0, 0]);
    pub const ONE: Fr = Fr([1, 0, 0, 0]);

    /// The field modulus `p` as little-endian 64-bit limbs.
    pub const MODULUS_LIMBS: [u64; 4] = <ark_bn254::FrConfig as MontConfig<4>>::MODULUS.0;

    /// Builds a field element from little-endian 64-bit limbs of a value below the modulus.
    /// Intended for constants: a value not below the modulus fails the build.
    pub const fn from_canonical_limbs_const(limbs: [u64; 4]) -> Fr {
        assert!(below_modulus(&limbs), "not below the modulus");
        Fr(limbs)
    }

    /// Builds a field element from little-endian 64-bit limbs; `None` if the value is not below the
    /// modulus.
    pub fn from_canonical_limbs(limbs: [u64; 4]) -> Option<Fr> {
        below_modulus(&limbs).then_some(Fr(limbs))
    }

    pub fn from_u64(v: u64) -> Fr {
        Fr([v, 0, 0, 0])
    }

    pub fn from_u128(v: u128) -> Fr {
        Fr([v as u64, (v >> 64) as u64, 0, 0])
    }

    pub fn from_bool(v: bool) -> Fr {
        if v { Fr::ONE } else { Fr::ZERO }
    }

    /// Parses 32 big-endian bytes; `None` if the value is not below the modulus.
    pub fn from_be_bytes_canonical(bytes: &[u8; 32]) -> Option<Fr> {
        Fr::from_canonical_limbs(be_bytes_to_le_limbs(bytes))
    }

    /// Parses 31 big-endian bytes, a value below `2^248` and so below the modulus.
    pub fn from_be_bytes_31(bytes: &[u8; 31]) -> Fr {
        let (high, low) = bytes.split_at(7);
        let mut limbs = [0u64; 4];
        let (words, _) = low.as_chunks::<8>();
        for (limb, word) in limbs.iter_mut().rev().skip(1).zip(words) {
            *limb = u64::from_be_bytes(*word);
        }
        limbs[3] = high.iter().fold(0, |top, b| top << 8 | u64::from(*b));
        Fr(limbs)
    }

    /// A 32-byte hash output as a scalar: its big-endian value reduced modulo `p` (bb
    /// `fr::from_bytes_reduced`).
    pub fn from_hash(hash: &[u8; 32]) -> Fr {
        let mut limbs = [0u64; 4];
        let (chunks, _) = hash.as_chunks::<8>();
        for (limb, chunk) in limbs.iter_mut().zip(chunks.iter().rev()) {
            *limb = u64::from_be_bytes(*chunk);
        }
        // p > 2^253, so at most five subtractions bring a 256-bit value below it.
        loop {
            let mut reduced = [0u64; 4];
            let mut borrow = false;
            for ((d, x), y) in reduced.iter_mut().zip(limbs).zip(Fr::MODULUS_LIMBS) {
                let (t, b1) = x.overflowing_sub(y);
                let (t, b2) = t.overflowing_sub(u64::from(borrow));
                *d = t;
                borrow = b1 | b2;
            }
            if borrow {
                return Fr(limbs);
            }
            limbs = reduced;
        }
    }

    /// Parses big-endian bytes, reducing modulo `p`.
    pub fn from_be_bytes_reduce(bytes: &[u8]) -> Fr {
        Fr::from_ark(ArkFr::from_be_bytes_mod_order(bytes))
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

    pub fn key(&self) -> FrKey {
        let [l0, l1, l2, l3] = self.0;
        FrKey([l3, l2, l1, l0])
    }

    pub fn from_key(key: &FrKey) -> Fr {
        let [l3, l2, l1, l0] = key.0;
        // A key is only ever built from a canonical field element.
        Fr::from_canonical_limbs([l0, l1, l2, l3]).unwrap_or_default()
    }

    /// The low 128 bits of the canonical integer.
    pub fn low_u128(&self) -> u128 {
        let [l0, l1, _, _] = self.0;
        (u128::from(l1) << 64) | u128::from(l0)
    }

    /// The low 64 bits of the canonical integer.
    pub fn low_u64(&self) -> u64 {
        self.0[0]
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
        let [_, _, l2, l3] = self.0;
        (l2 == 0 && l3 == 0).then(|| self.low_u128())
    }

    /// The canonical integer if it fits in 64 bits.
    pub fn to_u64(&self) -> Option<u64> {
        let [l0, l1, l2, l3] = self.0;
        (l1 == 0 && l2 == 0 && l3 == 0).then_some(l0)
    }

    /// The canonical integer if it fits in 32 bits.
    pub fn to_u32(&self) -> Option<u32> {
        self.to_u64().and_then(|v| u32::try_from(v).ok())
    }

    /// Number of significant bits of the canonical integer.
    pub fn num_bits(&self) -> u32 {
        BigInt(self.0).num_bits()
    }

    /// Bit `i` (little-endian) of the canonical integer.
    pub fn bit(&self, i: u32) -> bool {
        BigInt(self.0).get_bit(i as usize)
    }

    pub fn is_zero(&self) -> bool {
        let [l0, l1, l2, l3] = self.0;
        (l0 | l1 | l2 | l3) == 0
    }

    pub fn inverse(&self) -> Option<Fr> {
        self.to_ark().inverse().map(Fr::from_ark)
    }

    /// The inverse, computed through `advisor` ([`Advisor::inverse_mod`]) and checked with one
    /// multiplication; `None` for zero.
    ///
    /// # Panics
    ///
    /// If the advised inverse is not canonical or not the inverse, as [`advise`](crate::advice::advise)
    /// does.
    pub fn inverse_advised(&self, advisor: &dyn Advisor) -> Option<Fr> {
        if self.is_zero() {
            return None;
        }
        let x = *self;
        match Fr::from_canonical_limbs(Fr::advised_inverse(&x.0, advisor)) {
            Some(inverse) if inverse * x == Fr::ONE => Some(inverse),
            _ => panic!("advice rejected"),
        }
    }

    /// The inverse of `value`, the limbs of a field element other than zero, from `advisor`
    /// ([`Advisor::inverse_mod`]), unchecked: the caller checks it and rejects a wrong one. Every
    /// advised inverse of this field is asked for here; generic over the advisor, so that a free
    /// call can be inlined.
    #[inline(always)]
    pub(crate) fn advised_inverse<A: Advisor + ?Sized>(value: &[u64; 4], advisor: &A) -> [u64; 4] {
        advisor.inverse_mod(value, &Fr::MODULUS_LIMBS, &mut || {
            let value = Fr::from_canonical_limbs(*value).unwrap_or(Fr::ZERO);
            value.inverse().unwrap_or(Fr::ZERO).0
        })
    }

    pub fn square(&self) -> Fr {
        *self * *self
    }

    /// `self * b + c`: in ZisK guests built with the `zisk` feature, one multiply-add of the
    /// precompile instead of a multiplication and a modular addition.
    pub fn mul_add(self, b: Fr, c: Fr) -> Fr {
        #[cfg(zkvm = "zisk")]
        {
            Fr::mul_add_unreduced(&self.0, &b.0, &c.0)
        }
        #[cfg(not(zkvm = "zisk"))]
        {
            self * b + c
        }
    }

    pub fn double(&self) -> Fr {
        *self + *self
    }

    /// Numeric comparison of canonical integers.
    pub fn lt(&self, other: &Fr) -> bool {
        self.key() < other.key()
    }

    /// Numeric comparison of canonical integers.
    pub fn gt(&self, other: &Fr) -> bool {
        self.key() > other.key()
    }

    /// The arkworks element with this value.
    pub(crate) fn to_ark(self) -> ArkFr {
        ArkFr::from_bigint(BigInt(self.0)).unwrap_or_default()
    }

    pub(crate) fn from_ark(v: ArkFr) -> Fr {
        Fr(v.into_bigint().0)
    }

    /// The arkworks element whose internal Montgomery representation is this integer, that is
    /// `self / R`. Addition and subtraction give the same integers in either form, so they run on
    /// these unchanged.
    fn as_montgomery(self) -> ArkFr {
        ArkFr::new_unchecked(BigInt(self.0))
    }

    fn from_montgomery(v: ArkFr) -> Fr {
        Fr(v.0.0)
    }
}

const fn below_modulus(limbs: &[u64; 4]) -> bool {
    let mut i = 4;
    while i > 0 {
        i -= 1;
        if limbs[i] != Fr::MODULUS_LIMBS[i] {
            return limbs[i] < Fr::MODULUS_LIMBS[i];
        }
    }
    false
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

/// `a * b mod p` with SP1's precompile, for any 256-bit `a` and `b`.
#[cfg(zkvm = "sp1")]
fn mul_mod_limbs(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    crate::sp1::mul_mod(a, b, &Fr::MODULUS_LIMBS)
}

/// `a * b mod p` with ZisK's precompile, for any 256-bit `a` and `b`.
#[cfg(zkvm = "zisk")]
fn mul_mod_limbs(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    crate::zisk::mul_mod(a, b, &Fr::MODULUS_LIMBS)
}

/// `a * b mod p` with the zkVM's precompile.
#[cfg(mul_mod_precompile)]
fn mul_mod(a: Fr, b: Fr) -> Fr {
    Fr(mul_mod_limbs(&a.0, &b.0))
}

/// A sum of field elements that is not reduced modulo `p`, for a multiplication to reduce: the
/// zkVMs' precompiles multiply any values below `2^256` and reduce the result. Whoever adds to one
/// keeps it below `2^256`; since `p < 2^254`, a sum of four elements always is.
#[cfg(mul_mod_precompile)]
#[derive(Clone, Copy)]
pub(crate) struct Unreduced([u64; 4]);

#[cfg(mul_mod_precompile)]
impl Unreduced {
    /// `self + x`, not reduced. The sum must be below `2^256`.
    pub(crate) fn add(self, x: Fr) -> Unreduced {
        Unreduced(crate::limbs::add(&self.0, &x.0).0)
    }

    /// `self + 1`, not reduced. The sum must be below `2^256`.
    #[cfg(zkvm = "sp1")]
    pub(crate) fn increment(&mut self) {
        crate::limbs::increment(&mut self.0);
    }

    /// `self * rhs mod p`.
    #[cfg(zkvm = "sp1")]
    pub(crate) fn mul(self, rhs: Unreduced) -> Fr {
        Fr(mul_mod_limbs(&self.0, &rhs.0))
    }

    /// The limbs, where they are, for a precompile to read.
    #[cfg(zkvm = "zisk")]
    pub(crate) fn limbs(&self) -> &[u64; 4] {
        &self.0
    }
}

#[cfg(mul_mod_precompile)]
impl Fr {
    pub(crate) fn unreduced(self) -> Unreduced {
        Unreduced(self.0)
    }

    /// `a * b + c mod p`, for any 256-bit `a`, `b` and `c`, in one multiply-add.
    #[cfg(zkvm = "zisk")]
    pub(crate) fn mul_add_unreduced(a: &[u64; 4], b: &[u64; 4], c: &[u64; 4]) -> Fr {
        Fr(crate::zisk::mul_add_mod(a, b, c, &Fr::MODULUS_LIMBS))
    }
}

/// The limbs of field elements where they are, for a precompile or a computation on limbs to read
/// or, for a result below the modulus, write.
impl Fr {
    /// Builds a field element from the limbs of a value ZisK's precompile constrains to be below
    /// the modulus.
    #[cfg(zkvm = "zisk")]
    pub(crate) const fn from_reduced_limbs(limbs: [u64; 4]) -> Fr {
        Fr(limbs)
    }

    pub(crate) fn limbs(&self) -> &[u64; 4] {
        &self.0
    }

    /// The limbs to write a value below the modulus into.
    pub(crate) fn limbs_mut(&mut self) -> &mut [u64; 4] {
        &mut self.0
    }
}

/// `a * b mod p` in software. A Montgomery multiplication of `a` and `b` gives `a * b / R`;
/// multiplying that by `R^2` the same way gives `a * b`.
#[cfg(not(mul_mod_precompile))]
fn mul_mod(a: Fr, b: Fr) -> Fr {
    const R2: ArkFr = ArkFr::new_unchecked(<ark_bn254::FrConfig as MontConfig<4>>::R2);
    Fr::from_montgomery(a.as_montgomery() * b.as_montgomery() * R2)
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

/// The encoding is the canonical integer as little-endian 64-bit limbs; decoding rejects integers
/// that are not below the modulus.
impl Advice for Fr {
    const BYTES: usize = 32;

    fn encode(&self, out: &mut [u8]) {
        for (chunk, limb) in out.chunks_exact_mut(8).zip(self.0) {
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
        Fr::from_canonical_limbs(limbs)
    }
}

impl Add for Fr {
    type Output = Fr;
    fn add(self, rhs: Fr) -> Fr {
        Fr::from_montgomery(self.as_montgomery() + rhs.as_montgomery())
    }
}

impl Sub for Fr {
    type Output = Fr;
    fn sub(self, rhs: Fr) -> Fr {
        Fr::from_montgomery(self.as_montgomery() - rhs.as_montgomery())
    }
}

impl Mul for Fr {
    type Output = Fr;
    fn mul(self, rhs: Fr) -> Fr {
        mul_mod(self, rhs)
    }
}

impl Neg for Fr {
    type Output = Fr;
    fn neg(self) -> Fr {
        Fr::from_montgomery(-self.as_montgomery())
    }
}

impl AddAssign for Fr {
    fn add_assign(&mut self, rhs: Fr) {
        *self = *self + rhs;
    }
}

impl SubAssign for Fr {
    fn sub_assign(&mut self, rhs: Fr) {
        *self = *self - rhs;
    }
}

impl MulAssign for Fr {
    fn mul_assign(&mut self, rhs: Fr) {
        *self = *self * rhs;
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

/// A field element serializes as its canonical integer: four 64-bit limbs, least significant first.
impl serde::Serialize for Fr {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(&self.0, serializer)
    }
}

impl<'de> serde::Deserialize<'de> for Fr {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Fr, D::Error> {
        let limbs = <[u64; 4] as serde::Deserialize>::deserialize(deserializer)?;
        Fr::from_canonical_limbs(limbs)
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
    fn thirty_one_bytes_parse_as_their_big_endian_value() {
        let mut bytes = [0u8; 31];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = i as u8 + 1;
        }
        let mut padded = [0u8; 32];
        padded[1..].copy_from_slice(&bytes);
        assert_eq!(Some(Fr::from_be_bytes_31(&bytes)), Fr::from_be_bytes_canonical(&padded));
        assert_eq!(Fr::from_be_bytes_31(&[0xff; 31]), Fr::from_be_bytes_reduce(&[0xff; 31]));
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
    fn arithmetic_matches_arkworks() {
        let values = [
            Fr::ZERO,
            Fr::ONE,
            -Fr::ONE,
            Fr::from_u64(u64::MAX),
            Fr::from_u128(u128::MAX),
            Fr::from_be_bytes_reduce(&[0xa5; 32]),
            Fr::from_be_bytes_reduce(&[0x5a; 64]),
        ];
        for a in values {
            for b in values {
                assert_eq!(a + b, Fr::from_ark(a.to_ark() + b.to_ark()));
                assert_eq!(a - b, Fr::from_ark(a.to_ark() - b.to_ark()));
                assert_eq!(a * b, Fr::from_ark(a.to_ark() * b.to_ark()));
            }
            assert_eq!(-a, Fr::from_ark(-a.to_ark()));
            assert_eq!(a.square(), Fr::from_ark(a.to_ark().square()));
        }
    }

    #[test]
    fn bits() {
        let x = Fr::from_u64(0b1011);
        assert_eq!(x.num_bits(), 4);
        assert!(x.bit(0) && x.bit(1) && !x.bit(2) && x.bit(3) && !x.bit(200));
        assert_eq!((-Fr::ONE).num_bits(), 254);
    }
}
