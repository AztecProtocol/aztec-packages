//! BLS12-381's G1, the curve `y^2 = x^3 + 4` over the base field.

use super::{Fp, Scalar};
use crate::advice::Advisor;
use crate::affine::AffineField;
use crate::msm::MsmPoint;
#[cfg(zkvm = "sp1")]
use crate::sp1 as precompile;
#[cfg(zkvm = "zisk")]
use crate::zisk as precompile;

const B: Fp = Fp::from_canonical_limbs_const([4, 0, 0, 0, 0, 0]);

/// The compressed encoding's flags, in its first byte: compressed, infinity, and `y` the larger of
/// `±y`.
const COMPRESSED: u8 = 0x80;
const INFINITY: u8 = 0x40;
const LARGEST: u8 = 0x20;

/// An affine point of the curve; the point at infinity is `(0, 0)`, which is not on the curve.
///
/// A point on the curve need not be in G1, the subgroup of order `r`: the curve's order is `r`
/// times an odd cofactor. Nothing here checks membership in the subgroup.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(C)]
pub struct G1 {
    pub x: Fp,
    pub y: Fp,
}

impl G1 {
    pub const INFINITY: G1 = G1 { x: Fp::ZERO, y: Fp::ZERO };
    /// G1's generator, as EIP-4844 and the zcash encoding define it.
    pub const GENERATOR: G1 = G1 {
        x: Fp::from_canonical_limbs_const([
            0xfb3af00adb22c6bb,
            0x6c55e83ff97a1aef,
            0xa14e3a3f171bac58,
            0xc3688c4f9774b905,
            0x2695638c4fa9ac0f,
            0x17f1d3a73197d794,
        ]),
        y: Fp::from_canonical_limbs_const([
            0x0caa232946c5e7e1,
            0xd03cc744a2888ae4,
            0x00db18cb2c04b3ed,
            0xfcf5e095d5d00af6,
            0xa09e30ed741d8ae4,
            0x08b3f481e3aaa0f1,
        ]),
    };

    pub fn is_infinity(&self) -> bool {
        self.x.is_zero() && self.y.is_zero()
    }

    /// The point at infinity counts as on the curve.
    pub fn is_on_curve(&self) -> bool {
        self.is_infinity() || self.y.square() == self.x.square() * self.x + B
    }

    /// The point with coordinates `x` and `y`, 48 big-endian bytes each; `(0, 0)` is the point at
    /// infinity. `None` if a coordinate is not canonical or the point is not on the curve.
    pub fn from_xy_bytes(x: &[u8; 48], y: &[u8; 48]) -> Option<G1> {
        let p = G1 { x: Fp::from_be_bytes_canonical(x)?, y: Fp::from_be_bytes_canonical(y)? };
        p.is_on_curve().then_some(p)
    }

    /// The 48-byte compressed encoding of EIP-4844 and zcash: `x` in big-endian with its three
    /// spare top bits set as flags.
    pub fn compress(&self) -> [u8; 48] {
        if self.is_infinity() {
            let mut out = [0u8; 48];
            out[0] = COMPRESSED | INFINITY;
            return out;
        }
        let mut out = self.x.to_be_bytes();
        out[0] |= COMPRESSED;
        if self.y.is_lexicographically_largest() {
            out[0] |= LARGEST;
        }
        out
    }

    /// `self + other`, for points on the curve, which this does not check. In a zkVM guest with
    /// the precompiles, the zkVM's curve addition, which takes neither equal nor opposite points
    /// nor the point at infinity: those cases are handled here first.
    pub fn add(&self, other: &G1, advisor: &dyn Advisor) -> G1 {
        let mut sum = *self;
        sum.add_assign(other, advisor);
        sum
    }

    /// `2 * self`, for a point on the curve, which this does not check. In a zkVM guest with the
    /// precompiles, the zkVM's curve doubling.
    pub fn double(&self, advisor: &dyn Advisor) -> G1 {
        let mut twice = *self;
        twice.double_assign(advisor);
        twice
    }

    /// `*self = *self + other`, as [`G1::add`]. With the precompiles the point is updated in place:
    /// a point is 96 bytes, which the compiler copies with `memcpy`.
    pub fn add_assign(&mut self, other: &G1, advisor: &dyn Advisor) {
        #[cfg(any(zkvm = "zisk", zkvm = "sp1"))]
        {
            if other.is_infinity() {
                return;
            }
            if self.is_infinity() {
                *self = *other;
            } else if self.x == other.x {
                if self.y == other.y {
                    self.double_assign(advisor);
                } else {
                    *self = G1::INFINITY;
                }
            } else {
                precompile::bls12_381_add(self, other);
            }
        }
        #[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
        {
            let (x, y) = crate::affine::add((self.x, self.y), (other.x, other.y), advisor);
            *self = G1 { x, y };
        }
    }

    /// `*self = 2 * *self`, as [`G1::double`], in place with the precompiles.
    pub fn double_assign(&mut self, advisor: &dyn Advisor) {
        #[cfg(any(zkvm = "zisk", zkvm = "sp1"))]
        {
            let _ = advisor;
            // The curve's order is odd, so no point has `y = 0`.
            if self.is_infinity() || self.y.is_zero() {
                *self = G1::INFINITY;
            } else {
                precompile::bls12_381_double(self);
            }
        }
        #[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
        {
            let (x, y) = crate::affine::double((self.x, self.y), advisor);
            *self = G1 { x, y };
        }
    }

    pub fn neg(&self) -> G1 {
        if self.is_infinity() { *self } else { G1 { x: self.x, y: -self.y } }
    }

    /// `s * self`.
    pub fn mul(&self, s: &Scalar, advisor: &dyn Advisor) -> G1 {
        crate::msm::msm(&[*self], &[*s], advisor)
    }
}

/// The affine formulas, for builds without the curve precompiles. The inverse is computed in
/// software: the advice requests describe 256-bit values.
impl AffineField for Fp {
    const ZERO: Fp = Fp::ZERO;
    fn is_zero(&self) -> bool {
        Fp::is_zero(self)
    }
    fn inverse_advised(&self, _: &dyn Advisor) -> Option<Fp> {
        self.inverse()
    }
}

impl MsmPoint for G1 {
    type Scalar = Scalar;
    const IDENTITY: G1 = G1::INFINITY;

    fn is_identity(&self) -> bool {
        self.is_infinity()
    }
    fn add(&self, other: &G1, advisor: &dyn Advisor) -> G1 {
        G1::add(self, other, advisor)
    }
    fn double(&self, advisor: &dyn Advisor) -> G1 {
        G1::double(self, advisor)
    }
    fn add_assign(&mut self, other: &G1, advisor: &dyn Advisor) {
        G1::add_assign(self, other, advisor);
    }
    fn double_assign(&mut self, advisor: &dyn Advisor) {
        G1::double_assign(self, advisor);
    }
    fn neg(&self) -> G1 {
        G1::neg(self)
    }
    fn scalar_limbs(s: &Scalar) -> [u64; 4] {
        s.to_canonical_limbs()
    }
    fn add_scalars(a: &Scalar, b: &Scalar) -> Scalar {
        *a + *b
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::advice::InPlace;
    use crate::msm::msm;
    use ark_bls12_381::{G1Affine, G1Projective};
    use ark_ec::{AffineRepr, CurveGroup, VariableBaseMSM};
    use ark_serialize::CanonicalSerialize;

    pub(crate) fn from_ark(p: G1Affine) -> G1 {
        match p.xy() {
            Some((x, y)) => G1 { x: Fp::from_ark(x), y: Fp::from_ark(y) },
            None => G1::INFINITY,
        }
    }

    pub(crate) fn to_ark(p: &G1) -> G1Affine {
        if p.is_infinity() {
            G1Affine::zero()
        } else {
            G1Affine::new_unchecked(p.x.to_ark(), p.y.to_ark())
        }
    }

    pub(crate) fn multiple(k: u64) -> G1 {
        from_ark((G1Affine::generator() * ark_bls12_381::Fr::from(k)).into_affine())
    }

    fn scalar(bytes: &[u8]) -> Scalar {
        Scalar::from_be_bytes_reduce(bytes)
    }

    #[test]
    fn generator_matches_arkworks() {
        assert_eq!(G1::GENERATOR, from_ark(G1Affine::generator()));
        assert!(G1::GENERATOR.is_on_curve());
        assert!(!G1 { x: Fp::ONE, y: Fp::ONE }.is_on_curve());
    }

    #[test]
    fn sums_match_arkworks() {
        let g = G1::GENERATOR;
        for (a, b) in [(1u64, 2u64), (3, 5), (7, 7), (1 << 40, 99)] {
            assert_eq!(multiple(a).add(&multiple(b), &InPlace), multiple(a + b), "{a}G + {b}G");
        }
        assert_eq!(g.double(&InPlace), multiple(2));
        assert_eq!(g.add(&g.neg(), &InPlace), G1::INFINITY);
        assert_eq!(g.add(&G1::INFINITY, &InPlace), g);
        assert_eq!(G1::INFINITY.add(&g, &InPlace), g);
        assert_eq!(G1::INFINITY.double(&InPlace), G1::INFINITY);
    }

    #[test]
    fn compression_matches_arkworks() {
        for p in [G1::GENERATOR, multiple(5), multiple(5).neg(), multiple(1 << 50), G1::INFINITY] {
            let mut expected = alloc::vec::Vec::new();
            to_ark(&p).serialize_compressed(&mut expected).unwrap_or_default();
            assert_eq!(p.compress().as_slice(), expected.as_slice());
        }
    }

    #[test]
    fn points_off_the_curve_or_not_canonical_are_rejected() {
        let g = G1::GENERATOR;
        let (x, y) = (g.x.to_be_bytes(), g.y.to_be_bytes());
        assert_eq!(G1::from_xy_bytes(&x, &y), Some(g));
        assert_eq!(G1::from_xy_bytes(&[0; 48], &[0; 48]), Some(G1::INFINITY));
        assert_eq!(G1::from_xy_bytes(&x, &x), None);
        let mut modulus = [0u8; 48];
        for (chunk, limb) in modulus.chunks_exact_mut(8).zip(Fp::MODULUS_LIMBS.iter().rev()) {
            chunk.copy_from_slice(&limb.to_be_bytes());
        }
        assert_eq!(G1::from_xy_bytes(&modulus, &y), None);
    }

    #[test]
    fn scalar_multiplication_and_msm_match_arkworks() {
        let points = [multiple(3), multiple(5), multiple(3), multiple(1 << 50), G1::INFINITY];
        let scalars = [
            scalar(&[0xa5; 32]),
            scalar(&[0x17; 16]),
            scalar(&[0x5a; 40]),
            -Scalar::ONE,
            Scalar::ONE,
        ];
        let bases: alloc::vec::Vec<_> = points.iter().map(to_ark).collect();
        let ark_scalars: alloc::vec::Vec<_> = scalars.iter().map(|s| s.to_ark()).collect();
        let expected = G1Projective::msm(&bases, &ark_scalars).unwrap_or_default().into_affine();
        assert_eq!(msm(&points, &scalars, &InPlace), from_ark(expected));

        let s = scalar(&[0x3c; 31]);
        assert_eq!(
            G1::GENERATOR.mul(&s, &InPlace),
            from_ark((G1Affine::generator() * s.to_ark()).into_affine())
        );
        assert_eq!(G1::GENERATOR.mul(&Scalar::ZERO, &InPlace), G1::INFINITY);
        assert_eq!(G1::INFINITY.mul(&s, &InPlace), G1::INFINITY);
        let p = multiple(9);
        assert_eq!(msm(&[p, p.neg()], &[s, s], &InPlace), G1::INFINITY);
    }
}
