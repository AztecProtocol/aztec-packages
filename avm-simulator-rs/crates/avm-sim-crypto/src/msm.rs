//! Multi-scalar multiplication on BN254's G1 and on Grumpkin, in affine coordinates.

use alloc::vec::Vec;

use crate::advice::Advisor;

/// An affine point that [`msm`] can multiply.
pub trait MsmPoint: Copy + PartialEq {
    /// The scalar field, whose canonical integers are below `2^256`.
    type Scalar: Copy;
    const IDENTITY: Self;
    fn is_identity(&self) -> bool;
    /// `self + other`, for any two points, equal, opposite or the identity included.
    fn add(&self, other: &Self, advisor: &dyn Advisor) -> Self;
    fn double(&self, advisor: &dyn Advisor) -> Self;
    /// The canonical integer of a scalar as little-endian 64-bit limbs.
    fn scalar_limbs(s: &Self::Scalar) -> [u64; 4];
    fn add_scalars(a: &Self::Scalar, b: &Self::Scalar) -> Self::Scalar;
}

const WINDOW_BITS: u32 = 4;
const WINDOWS: u32 = 256 / WINDOW_BITS;
const TABLE_SIZE: usize = (1 << WINDOW_BITS) - 1;

/// `Σ scalars[i] · points[i]` over the shorter of the two slices.
///
/// Terms with equal points are merged first, then the sum is computed with fixed windows of
/// [`WINDOW_BITS`] bits and doublings shared by all terms (Straus's method): each point gets a table
/// of its first [`TABLE_SIZE`] multiples, and each window adds one entry per term whose digit is not
/// zero. The field inverses of the affine formulas come through `advisor`.
pub fn msm<P: MsmPoint>(points: &[P], scalars: &[P::Scalar], advisor: &dyn Advisor) -> P {
    let mut terms: Vec<(P, [u64; 4])> = Vec::with_capacity(points.len());
    let mut merged: Vec<(P, P::Scalar)> = Vec::with_capacity(points.len());
    for (point, scalar) in points.iter().zip(scalars) {
        if point.is_identity() {
            continue;
        }
        match merged.iter_mut().find(|(p, _)| p == point) {
            Some((_, s)) => *s = P::add_scalars(s, scalar),
            None => merged.push((*point, *scalar)),
        }
    }
    for (point, scalar) in merged {
        let limbs = P::scalar_limbs(&scalar);
        if limbs != [0; 4] {
            terms.push((point, limbs));
        }
    }

    let mut tables: Vec<[P; TABLE_SIZE]> = Vec::with_capacity(terms.len());
    for (point, _) in &terms {
        let mut table = [*point; TABLE_SIZE];
        table[1] = point.double(advisor);
        for k in 2..TABLE_SIZE {
            table[k] = table[k - 1].add(point, advisor);
        }
        tables.push(table);
    }

    let mut acc = P::IDENTITY;
    for window in (0..WINDOWS).rev() {
        if !acc.is_identity() {
            for _ in 0..WINDOW_BITS {
                acc = acc.double(advisor);
            }
        }
        for ((_, limbs), table) in terms.iter().zip(&tables) {
            let digit = digit(limbs, window);
            if digit != 0 {
                acc = acc.add(&table[digit - 1], advisor);
            }
        }
    }
    acc
}

/// Bits `WINDOW_BITS * window ..` of the integer. Windows do not straddle limbs.
fn digit(limbs: &[u64; 4], window: u32) -> usize {
    let bit = window * WINDOW_BITS;
    let limb = limbs[(bit / 64) as usize];
    ((limb >> (bit % 64)) & ((1 << WINDOW_BITS) - 1)) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advice::InPlace;
    use crate::g1::tests::{from_ark, multiple};
    use crate::{Fq, Fr, G1, Point};
    use ark_ec::{AffineRepr, CurveGroup, VariableBaseMSM};

    fn fr(bytes: &[u8]) -> Fr {
        Fr::from_be_bytes_reduce(bytes)
    }

    fn ark_g1(p: &G1) -> ark_bn254::G1Affine {
        if p.is_infinity() {
            ark_bn254::G1Affine::zero()
        } else {
            ark_bn254::G1Affine::new_unchecked(p.x.to_ark(), p.y.to_ark())
        }
    }

    fn reference(points: &[G1], scalars: &[Fr]) -> G1 {
        let bases: Vec<_> = points.iter().map(ark_g1).collect();
        let scalars: Vec<_> = scalars.iter().map(|s| s.to_ark()).collect();
        from_ark(ark_bn254::G1Projective::msm(&bases, &scalars).unwrap_or_default().into_affine())
    }

    #[test]
    fn g1_msm_matches_arkworks() {
        let points = [multiple(3), multiple(5), multiple(3), multiple(1 << 50), G1::INFINITY];
        let scalars = [fr(&[0xa5; 32]), fr(&[0x17; 16]), fr(&[0x5a; 40]), -Fr::ONE, Fr::ONE];
        assert_eq!(msm(&points, &scalars, &InPlace), reference(&points, &scalars));
    }

    #[test]
    fn cancelling_terms_give_the_identity() {
        let p = multiple(11);
        let s = fr(&[0x33; 32]);
        assert_eq!(msm(&[p, p.neg()], &[s, s], &InPlace), G1::INFINITY);
        assert_eq!(msm(&[p, p], &[s, -s], &InPlace), G1::INFINITY);
        assert_eq!(msm::<G1>(&[], &[], &InPlace), G1::INFINITY);
        assert_eq!(msm(&[p], &[Fr::ZERO], &InPlace), G1::INFINITY);
        assert_eq!(msm(&[p], &[Fr::ONE], &InPlace), p);
    }

    #[test]
    fn grumpkin_msm_matches_arkworks() {
        let g = ark_grumpkin::Affine::generator();
        let ark_points: Vec<ark_grumpkin::Affine> = [3u64, 8, 3, 1 << 33]
            .iter()
            .map(|k| (g * ark_grumpkin::Fr::from(*k)).into_affine())
            .collect();
        let points: Vec<Point> = ark_points
            .iter()
            .map(|p| match p.xy() {
                Some((x, y)) => Point::new(Fr::from_ark(x), Fr::from_ark(y)),
                None => Point::INFINITY,
            })
            .collect();
        let scalars = [
            Fq::from_be_bytes_canonical(&[0x11; 32]).unwrap_or_default(),
            -Fq::ONE,
            Fq::from_u64(12345),
            Fq::from_be_bytes_canonical(&[0x0f; 32]).unwrap_or_default(),
        ];
        let ark_scalars: Vec<_> = scalars.iter().map(|s| s.to_ark()).collect();
        let expected = ark_grumpkin::Projective::msm(&ark_points, &ark_scalars)
            .unwrap_or_default()
            .into_affine();
        let (x, y) = expected.xy().unwrap_or_default();
        assert_eq!(msm(&points, &scalars, &InPlace), Point::new(Fr::from_ark(x), Fr::from_ark(y)));
    }
}
