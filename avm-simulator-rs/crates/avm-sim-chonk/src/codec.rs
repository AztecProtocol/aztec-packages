//! Field-element encodings of transcript objects (bb `FrCodec`) and the conversion of challenge
//! hashes into challenges.
//!
//! From bb-ref `src/base/codec.rs`, for bb's `FrCodec` transcripts only (either [`crate::Oracle`]).
//! Decoding returns an error,
//! where bb asserts, for a field element not below its modulus or a point not on its curve.

use alloc::vec::Vec;

use avm_sim_crypto::{Fq, Fr, G1, Point};

use crate::VerifyError;

/// Limb width of bb's in-circuit bigfield; a base-field value travels as two limbs split at
/// `2 * NUM_LIMB_BITS`.
pub const NUM_LIMB_BITS: u32 = 68;
const LOWER_BITS: u32 = 2 * NUM_LIMB_BITS;
const TOTAL_BITS: u32 = 254;

pub trait Transcriptable: Sized {
    const NUM_FIELDS: usize;
    fn to_fields(&self, out: &mut Vec<Fr>);
    /// `f` has exactly [`Self::NUM_FIELDS`] elements.
    fn from_fields(f: &[Fr]) -> Result<Self, VerifyError>;
}

pub trait FromChallenge: Sized {
    /// From a full-width hash output.
    fn full(c: Fr) -> Self;
    /// From a 127-bit half of a hash output.
    fn short(c: Fr) -> Self;
}

impl Transcriptable for Fr {
    const NUM_FIELDS: usize = 1;
    fn to_fields(&self, out: &mut Vec<Fr>) {
        out.push(*self);
    }
    fn from_fields(f: &[Fr]) -> Result<Fr, VerifyError> {
        Ok(f[0])
    }
}

/// `v mod 2^bits` and `v >> bits` of a 256-bit integer, `0 < bits < 192`.
fn split(v: [u64; 4], bits: u32) -> ([u64; 4], [u64; 4]) {
    let mut low = v;
    let mut high = [0u64; 4];
    let (limb, shift) = ((bits / 64) as usize, bits % 64);
    for (i, h) in high.iter_mut().enumerate() {
        let lo = v.get(i + limb).copied().unwrap_or(0);
        let hi = v.get(i + limb + 1).copied().unwrap_or(0);
        *h = if shift == 0 { lo } else { (lo >> shift) | (hi << (64 - shift)) };
    }
    for (i, l) in low.iter_mut().enumerate() {
        if i > limb {
            *l = 0;
        } else if i == limb {
            *l &= (1u64 << shift) - 1;
        }
    }
    (low, high)
}

fn num_bits(v: &[u64; 4]) -> u32 {
    v.iter().rposition(|l| *l != 0).map_or(0, |i| 64 * i as u32 + 64 - v[i].leading_zeros())
}

/// A base-field element is sent as `[v mod 2^136, v >> 136]`.
impl Transcriptable for Fq {
    const NUM_FIELDS: usize = 2;
    fn to_fields(&self, out: &mut Vec<Fr>) {
        let (low, high) = split(self.to_canonical_limbs(), LOWER_BITS);
        // Both halves are below 2^136, so below the scalar field's modulus.
        out.push(Fr::from_canonical_limbs(low).unwrap_or_default());
        out.push(Fr::from_canonical_limbs(high).unwrap_or_default());
    }
    fn from_fields(f: &[Fr]) -> Result<Fq, VerifyError> {
        let (low, high) = (f[0].to_canonical_limbs(), f[1].to_canonical_limbs());
        if num_bits(&low) > LOWER_BITS || num_bits(&high) > TOTAL_BITS - LOWER_BITS {
            return Err(VerifyError::Malformed("base field limb out of range"));
        }
        // low < 2^136 and high < 2^118, so the sum fits in 254 bits.
        let shift = LOWER_BITS % 64;
        let v = [
            low[0],
            low[1],
            low[2] | (high[0] << shift),
            (high[0] >> (64 - shift)) | (high[1] << shift),
        ];
        Fq::from_canonical_limbs(v)
            .ok_or(VerifyError::Malformed("base field element not canonical"))
    }
}

/// BN254 G1: `[x_lo, x_hi, y_lo, y_hi]`; the point at infinity is all zeros.
impl Transcriptable for G1 {
    const NUM_FIELDS: usize = 4;
    fn to_fields(&self, out: &mut Vec<Fr>) {
        self.x.to_fields(out);
        self.y.to_fields(out);
    }
    fn from_fields(f: &[Fr]) -> Result<G1, VerifyError> {
        if f.iter().all(Fr::is_zero) {
            return Ok(G1::INFINITY);
        }
        let p = G1 { x: Fq::from_fields(&f[0..2])?, y: Fq::from_fields(&f[2..4])? };
        if !p.is_on_curve() || p.is_infinity() {
            return Err(VerifyError::Malformed("point not on the curve"));
        }
        Ok(p)
    }
}

/// Grumpkin: the coordinates are scalar-field elements, so `[x, y]`; infinity is `(0, 0)`.
impl Transcriptable for Point {
    const NUM_FIELDS: usize = 2;
    fn to_fields(&self, out: &mut Vec<Fr>) {
        out.push(self.x);
        out.push(self.y);
    }
    fn from_fields(f: &[Fr]) -> Result<Point, VerifyError> {
        let p = Point::new(f[0], f[1]);
        if !p.is_on_curve() {
            return Err(VerifyError::Malformed("point not on the curve"));
        }
        Ok(p)
    }
}

impl FromChallenge for Fr {
    fn full(c: Fr) -> Fr {
        c
    }
    fn short(c: Fr) -> Fr {
        c
    }
}

/// A scalar-field challenge is the same integer in the base field, as `r < q`.
impl FromChallenge for Fq {
    fn full(c: Fr) -> Fq {
        Fq::from_canonical_limbs(c.to_canonical_limbs()).unwrap_or_default()
    }
    fn short(c: Fr) -> Fq {
        Fq::full(c)
    }
}

/// A hash output split into its low 127 bits and the rest, for two short challenges.
pub fn split_challenge(c: &Fr) -> [Fr; 2] {
    let (low, high) = split(c.to_canonical_limbs(), 127);
    [
        Fr::from_canonical_limbs(low).unwrap_or_default(),
        Fr::from_canonical_limbs(high).unwrap_or_default(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_field_round_trips_through_limbs() {
        for v in [
            Fq::ZERO,
            Fq::ONE,
            -Fq::ONE,
            Fq::from_be_bytes_canonical(&[0x2b; 32]).unwrap_or_default(),
        ] {
            let mut f = Vec::new();
            v.to_fields(&mut f);
            assert_eq!(f.len(), 2);
            assert!(num_bits(&f[0].to_canonical_limbs()) <= LOWER_BITS);
            assert_eq!(Fq::from_fields(&f), Ok(v));
        }
        let too_wide = Fr::from_canonical_limbs([0, 0, 1 << 8, 0]).unwrap_or_default();
        assert!(Fq::from_fields(&[too_wide, Fr::ZERO]).is_err());
    }

    #[test]
    fn points_round_trip_and_off_curve_points_are_rejected() {
        let mut f = Vec::new();
        G1::GENERATOR.to_fields(&mut f);
        assert_eq!(G1::from_fields(&f), Ok(G1::GENERATOR));
        assert_eq!(G1::from_fields(&[Fr::ZERO; 4]), Ok(G1::INFINITY));
        f[2] += Fr::ONE;
        assert!(G1::from_fields(&f).is_err());
        assert!(Point::from_fields(&[Fr::ONE, Fr::ONE]).is_err());
    }

    #[test]
    fn challenges_split_at_bit_127() {
        let c = Fr::from_canonical_limbs([u64::MAX, u64::MAX, 5, 0]).unwrap_or_default();
        let [low, high] = split_challenge(&c);
        assert_eq!(low.to_canonical_limbs(), [u64::MAX, u64::MAX >> 1, 0, 0]);
        assert_eq!(high.to_canonical_limbs(), [11, 0, 0, 0]);
    }
}
