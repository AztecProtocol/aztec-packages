//! Multi-scalar multiplication on BN254's G1 and on Grumpkin, in affine coordinates.

use alloc::vec;
use alloc::vec::Vec;

use crate::advice::Advisor;
use crate::buckets::{BucketPoint, Buckets};

/// An affine point that [`msm`] can multiply.
pub trait MsmPoint: Copy + PartialEq {
    /// The scalar field, whose canonical integers are below `2^255`.
    type Scalar: Copy;
    const IDENTITY: Self;
    fn is_identity(&self) -> bool;
    /// `self + other`, for any two points, equal, opposite or the identity included.
    fn add(&self, other: &Self, advisor: &dyn Advisor) -> Self;
    fn double(&self, advisor: &dyn Advisor) -> Self;
    /// `*self = *self + other`, for a point that can be updated where it is more cheaply than
    /// copied.
    fn add_assign(&mut self, other: &Self, advisor: &dyn Advisor) {
        *self = self.add(other, advisor);
    }
    /// `*self = 2 * *self`, as [`MsmPoint::add_assign`].
    fn double_assign(&mut self, advisor: &dyn Advisor) {
        *self = self.double(advisor);
    }
    fn neg(&self) -> Self;
    /// The canonical integer of a scalar as little-endian 64-bit limbs.
    fn scalar_limbs(s: &Self::Scalar) -> [u64; 4];
    fn add_scalars(a: &Self::Scalar, b: &Self::Scalar) -> Self::Scalar;
}

/// The width of the scalars' non-adjacent forms: digits are odd, below `2^(WNAF_WIDTH - 1)` in
/// absolute value, and at least `WNAF_WIDTH` positions apart.
const WNAF_WIDTH: u32 = 5;
/// The odd multiples `P, 3P, ..., (2^(WNAF_WIDTH - 1) - 1)P` of each point.
const TABLE_SIZE: usize = 1 << (WNAF_WIDTH - 2);

/// `Σ scalars[i] · points[i]` over the shorter of the two slices.
///
/// Terms with equal points are merged first. Then each scalar is written in width-5 non-adjacent
/// form, about one non-zero digit in six, and the sum is computed bit by bit from the top with
/// doublings shared by all terms (Straus's method): each point gets a table of its first odd
/// multiples, and each non-zero digit adds a table entry or its negation at its bit. The digits are
/// sorted by bit first, so the loop visits only the non-zero ones. The field inverses of the affine
/// formulas come through `advisor`.
pub fn msm<P: MsmPoint>(points: &[P], scalars: &[P::Scalar], advisor: &dyn Advisor) -> P {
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
    straus(merged, advisor)
}

/// [`msm`] without first merging the terms with equal points: the merge compares every pair of
/// terms, which costs more than it saves in an MSM of many distinct points. Terms with equal points
/// still give the right sum.
pub fn msm_unmerged<P: MsmPoint>(points: &[P], scalars: &[P::Scalar], advisor: &dyn Advisor) -> P {
    let terms = points
        .iter()
        .zip(scalars)
        .filter(|(point, _)| !point.is_identity())
        .map(|(point, scalar)| (*point, *scalar))
        .collect();
    straus(terms, advisor)
}

/// The cost of Straus's method per term, in the bucket method's curve additions: a scalar's
/// width-5 non-adjacent form has about `256 / 6` non-zero digits, and its point's table of odd
/// multiples takes eight operations. With the digit's recoding, its place in the order of the
/// digits and its table lookup, such an operation costs about two and a half bucket additions in
/// ZisK, where the addition itself is one precompile call (measured on the Honk verifier's MSMs
/// of 32 and 60 terms).
const STRAUS_COST_PER_TERM: usize = (256 / 6 + 8) * 5 / 2;

/// The widest window [`msm_buckets`] considers.
const MAX_BUCKET_WINDOW: u32 = 12;

/// The window of the bucket method for `n` terms, the one with the fewest curve operations, if it
/// costs less than Straus's method ([`STRAUS_COST_PER_TERM`]).
fn bucket_window(n: usize) -> Option<u32> {
    let operations = |c: u32| signed_digit_windows(c) * (n + (1 << c) + c as usize);
    let c = (1..=MAX_BUCKET_WINDOW).min_by_key(|c| operations(*c))?;
    (operations(c) < n * STRAUS_COST_PER_TERM).then_some(c)
}

/// [`msm_unmerged`] by the bucket method (Pippenger's) when that costs less than Straus's method,
/// as it does for more than about two hundred terms.
///
/// Each scalar is written in signed digits of `c` bits, of magnitude at most `2^(c - 1)`. Window
/// by window from the top, every term adds its point, or its negation, to the bucket of its
/// digit's magnitude; the sum of the buckets weighted by their magnitudes then joins the result,
/// which is doubled `c` times between windows. That is `⌈256 / c⌉ · (n + 2^c)` additions for `n`
/// terms, with neither tables of multiples nor an ordering of the digits, which are read in place.
pub fn msm_buckets<P: BucketPoint>(
    points: &[P],
    scalars: &[P::Scalar],
    advisor: &dyn Advisor,
) -> P {
    let terms: Vec<(P, P::Scalar)> = points
        .iter()
        .zip(scalars)
        .filter(|(point, _)| !point.is_identity())
        .map(|(point, scalar)| (*point, *scalar))
        .collect();
    match bucket_window(terms.len()) {
        Some(c) => buckets(&terms, c, advisor),
        None => straus(terms, advisor),
    }
}

/// The windows of `c` bits of a signed-digit form of an integer below `2^255` ([`signed_digits`]):
/// `⌈256 / c⌉`, so that the top window takes the last carry without one of its own.
pub const fn signed_digit_windows(c: u32) -> usize {
    256_usize.div_ceil(c as usize)
}

/// The bucket method (see [`msm_buckets`]) with windows of `c` bits, on terms without the
/// identity.
fn buckets<P: BucketPoint>(terms: &[(P, P::Scalar)], c: u32, advisor: &dyn Advisor) -> P {
    let n = terms.len();
    let windows = signed_digit_windows(c);
    // The digits window by window, those of a window in term order.
    let mut digits = vec![0i16; windows * n];
    for (i, (_, scalar)) in terms.iter().enumerate() {
        // A window of at most `MAX_BUCKET_WINDOW` bits has digits of at most 2^11.
        signed_digits(&P::scalar_limbs(scalar), c, |j, digit| digits[j * n + i] = digit as i16);
    }
    let negations: Vec<P> = terms.iter().map(|(point, _)| point.neg()).collect();
    let mut buckets = Buckets::new(1 << (c - 1), advisor);
    let mut acc = P::IDENTITY;
    for window in digits.chunks_exact(n).rev() {
        for _ in 0..c {
            acc.double_assign(advisor);
        }
        for ((digit, (point, _)), negation) in window.iter().zip(terms).zip(&negations) {
            match *digit {
                0 => {}
                d if d > 0 => buckets.add(d as usize - 1, point, false),
                d => buckets.add(d.unsigned_abs() as usize - 1, negation, false),
            }
        }
        acc.add_assign(&buckets.weighted_sum(), advisor);
    }
    acc
}

/// Calls `emit(window, digit)` for each of the [`signed_digit_windows`]`(c)` windows of `c` bits
/// (`1 <= c <= 16`) of the signed-digit form of an integer below `2^255`, from the least
/// significant: digits in `[-2^(c - 1), 2^(c - 1))`, but the top one in `[0, 2^(c - 1)]`, with
/// `Σ digit · 2^(c · window)` the integer. A digit's magnitude is then at most `2^(c - 1)`: the
/// bucket method needs `2^(c - 1)` buckets.
///
/// Always inlined, so that a constant `c` unrolls the windows.
#[inline(always)]
pub fn signed_digits(limbs: &[u64; 4], c: u32, mut emit: impl FnMut(usize, i32)) {
    let mask = (1u64 << c) - 1;
    let half = 1i64 << (c - 1);
    let windows = signed_digit_windows(c);
    let mut carry = 0i64;
    for window in 0..windows {
        let bit = window * c as usize;
        let (limb, shift) = (bit / 64, bit % 64);
        let mut bits = limbs[limb] >> shift;
        if shift + c as usize > 64 && limb + 1 < 4 {
            bits |= limbs[limb + 1] << (64 - shift);
        }
        let value = (bits & mask) as i64 + carry;
        let digit = if value >= half && window + 1 < windows { value - (1 << c) } else { value };
        carry = i64::from(digit != value);
        emit(window, digit as i32);
    }
}

/// Straus's method (see [`msm`]) on terms without the identity.
#[inline(always)]
fn straus<P: MsmPoint>(terms: Vec<(P, P::Scalar)>, advisor: &dyn Advisor) -> P {
    let mut tables: Vec<[P; TABLE_SIZE]> = Vec::with_capacity(terms.len());
    // Every non-zero digit, as (bit, term, digit).
    let mut digits: Vec<(u16, u16, i8)> = Vec::with_capacity(terms.len() * 48);
    for (point, scalar) in terms {
        let term = tables.len() as u16;
        let before = digits.len();
        wnaf(P::scalar_limbs(&scalar), |bit, digit| digits.push((bit, term, digit)));
        if digits.len() == before {
            continue;
        }
        let twice = point.double(advisor);
        let mut table = [point; TABLE_SIZE];
        for k in 1..TABLE_SIZE {
            table[k] = table[k - 1].add(&twice, advisor);
        }
        tables.push(table);
    }
    let Some(top) = digits.iter().map(|(bit, _, _)| usize::from(*bit)).max() else {
        return P::IDENTITY;
    };

    // The digits grouped by bit (a counting sort): those of bit `b` are `schedule[starts[b]..starts[b + 1]]`.
    let mut starts = vec![0usize; top + 2];
    for (bit, _, _) in &digits {
        starts[usize::from(*bit) + 1] += 1;
    }
    for i in 1..starts.len() {
        starts[i] += starts[i - 1];
    }
    let mut next = starts.clone();
    let mut schedule = vec![(0u16, 0i8); digits.len()];
    for (bit, term, digit) in &digits {
        let slot = &mut next[usize::from(*bit)];
        schedule[*slot] = (*term, *digit);
        *slot += 1;
    }

    let mut acc = P::IDENTITY;
    for bit in (0..=top).rev() {
        if !acc.is_identity() {
            acc.double_assign(advisor);
        }
        for (term, digit) in &schedule[starts[bit]..starts[bit + 1]] {
            let entry = &tables[usize::from(*term)][(usize::from(digit.unsigned_abs()) - 1) / 2];
            if *digit > 0 {
                acc.add_assign(entry, advisor);
            } else {
                acc.add_assign(&entry.neg(), advisor);
            }
        }
    }
    acc
}

/// Calls `emit(bit, digit)` for each non-zero digit of the width-[`WNAF_WIDTH`] non-adjacent form
/// of an integer below `2^255`, from the least significant: `Σ digit · 2^bit` is the integer. Runs
/// of zeros are skipped whole.
fn wnaf(limbs: [u64; 4], mut emit: impl FnMut(u16, i8)) {
    const MODULUS: u64 = 1 << WNAF_WIDTH;
    let mut k = limbs;
    let mut bit = 0u32;
    loop {
        let [k0, k1, k2, k3] = k;
        if (k0 | k1 | k2 | k3) == 0 {
            return;
        }
        if k0 == 0 {
            k = [k1, k2, k3, 0];
            bit += 64;
            continue;
        }
        let zeros = k0.trailing_zeros();
        shift_right(&mut k, zeros);
        bit += zeros;
        // k is odd: its digit is k mod 2^WNAF_WIDTH, taken in (-2^(WNAF_WIDTH-1), 2^(WNAF_WIDTH-1)).
        let low = k[0] % MODULUS;
        let digit = if low >= MODULUS / 2 { low as i64 - MODULUS as i64 } else { low as i64 };
        if digit > 0 {
            // k mod 2^WNAF_WIDTH is the digit, so the subtraction does not borrow.
            k[0] -= digit as u64;
        } else {
            // k stays below 2^256 as it starts below 2^255.
            let mut carry = digit.unsigned_abs();
            for limb in &mut k {
                let (v, overflow) = limb.overflowing_add(carry);
                *limb = v;
                carry = u64::from(overflow);
            }
        }
        emit(bit as u16, digit as i8);
        // k is now a multiple of 2^WNAF_WIDTH: the next WNAF_WIDTH - 1 digits are zero.
        shift_right(&mut k, WNAF_WIDTH);
        bit += WNAF_WIDTH;
    }
}

/// `k >> n` for `n < 64`.
fn shift_right(k: &mut [u64; 4], n: u32) {
    if n == 0 {
        return;
    }
    let [k0, k1, k2, k3] = *k;
    *k = [k0 >> n | k1 << (64 - n), k1 >> n | k2 << (64 - n), k2 >> n | k3 << (64 - n), k3 >> n];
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
    fn unmerged_msm_matches_merged() {
        let points = [multiple(3), multiple(5), multiple(3), multiple(3).neg(), G1::INFINITY];
        let scalars = [fr(&[0xa5; 32]), fr(&[0x17; 16]), fr(&[0x5a; 40]), -Fr::ONE, Fr::ONE];
        assert_eq!(msm_unmerged(&points, &scalars, &InPlace), msm(&points, &scalars, &InPlace));
        let p = multiple(11);
        assert_eq!(msm_unmerged(&[p, p], &[Fr::ONE, -Fr::ONE], &InPlace), G1::INFINITY);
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
    fn bucket_msm_matches_arkworks() {
        // Enough terms for the bucket method, with equal and opposite points, the point at
        // infinity, and zero, one and the largest scalars.
        let mut points: Vec<G1> = (0..250).map(|k| multiple(3 * k + 1)).collect();
        let mut scalars: Vec<Fr> = (0..250u8).map(|k| fr(&[k.wrapping_mul(37) | 1; 32])).collect();
        points.extend([multiple(4), multiple(4), multiple(4).neg(), G1::INFINITY, multiple(9)]);
        scalars.extend([fr(&[0x77; 32]), fr(&[0x77; 32]), fr(&[0x77; 32]), Fr::ONE, Fr::ZERO]);
        points.extend([multiple(10), multiple(13), multiple(16)]);
        scalars.extend([-Fr::ONE, Fr::ONE, Fr::from_u64(1 << 40)]);
        assert!(bucket_window(points.len()).is_some());
        assert_eq!(msm_buckets(&points, &scalars, &InPlace), reference(&points, &scalars));
        // Terms that cancel.
        let p = multiple(11);
        let s = fr(&[0x33; 32]);
        let cancelling = [vec![p; 150], vec![p.neg(); 150]].concat();
        assert!(bucket_window(cancelling.len()).is_some());
        assert_eq!(msm_buckets(&cancelling, &[s; 300], &InPlace), G1::INFINITY);
        // Few terms: Straus's method.
        assert_eq!(bucket_window(2), None);
        assert_eq!(
            msm_buckets(&points[..2], &scalars[..2], &InPlace),
            msm(&points[..2], &scalars[..2], &InPlace)
        );
        assert_eq!(msm_buckets::<G1>(&[], &[], &InPlace), G1::INFINITY);
    }

    /// `Σ scalars[i]·points[i]` on Grumpkin, by arkworks.
    fn grumpkin_reference(points: &[Point], scalars: &[Fq]) -> Point {
        let bases: Vec<_> = points
            .iter()
            .map(|p| match p.is_infinity() {
                true => ark_grumpkin::Affine::zero(),
                false => ark_grumpkin::Affine::new_unchecked(p.x.to_ark(), p.y.to_ark()),
            })
            .collect();
        let scalars: Vec<_> = scalars.iter().map(|s| s.to_ark()).collect();
        let sum = ark_grumpkin::Projective::msm(&bases, &scalars).unwrap_or_default().into_affine();
        match sum.xy() {
            Some((x, y)) => Point { x: Fr::from_ark(x), y: Fr::from_ark(y) },
            None => Point::INFINITY,
        }
    }

    #[test]
    fn bucket_msm_matches_arkworks_on_grumpkin() {
        let multiple = |k: u64| msm(&[Point::GENERATOR], &[Fq::from_u64(k)], &InPlace);
        let fq = |bytes: &[u8; 32]| {
            let mut bytes = *bytes;
            bytes[0] &= 0x1f;
            Fq::from_be_bytes_canonical(&bytes).unwrap_or_default()
        };
        // Enough terms for the bucket method, with equal and opposite points, the point at
        // infinity, and zero, one and the largest scalars.
        let mut points: Vec<Point> = (0..250).map(|k| multiple(3 * k + 1)).collect();
        let mut scalars: Vec<Fq> = (0..250u8).map(|k| fq(&[k.wrapping_mul(37) | 1; 32])).collect();
        points.extend([multiple(4), multiple(4), multiple(4).neg(), Point::INFINITY, multiple(9)]);
        scalars.extend([fq(&[0x77; 32]), fq(&[0x77; 32]), fq(&[0x77; 32]), Fq::ONE, Fq::ZERO]);
        points.extend([multiple(10), multiple(13)]);
        scalars.extend([-Fq::ONE, Fq::from_u64(1 << 40)]);
        assert!(bucket_window(points.len()).is_some());
        assert_eq!(msm_buckets(&points, &scalars, &InPlace), grumpkin_reference(&points, &scalars));
        // Terms that cancel.
        let p = multiple(11);
        let cancelling = [vec![p; 150], vec![p.neg(); 150]].concat();
        let s = fq(&[0x33; 32]);
        assert_eq!(msm_buckets(&cancelling, &[s; 300], &InPlace), Point::INFINITY);
    }

    #[test]
    fn signed_digits_recompose() {
        // A digit of half a 16-bit window, alone and with a carry into it.
        let half = 1u64 << 15;
        for limbs in [
            [1, 0, 0, 0],
            [u64::MAX, u64::MAX, u64::MAX, u64::MAX >> 1],
            [0x5555_5555_5555_5555, 0xaaaa_aaaa_aaaa_aaaa, 0, 1 << 62],
            [0, 0, 0, 0],
            (-Fq::ONE).to_canonical_limbs(),
            [half, half << 16, 0, 0],
            [half + 1, 0, 0, 1 << 60],
        ] {
            // The windows the bucket method considers, and the IPA's 16 bits.
            for c in (1..=MAX_BUCKET_WINDOW).chain([16]) {
                let mut digits = Vec::new();
                signed_digits(&limbs, c, |window, digit| digits.push((window, digit)));
                // Σ digit · 2^(c · window), modulo r.
                let mut sum = Fr::ZERO;
                for (window, digit) in digits.iter().rev() {
                    let d = Fr::from_u64(u64::from(digit.unsigned_abs()));
                    let d = if *digit < 0 { -d } else { d };
                    let mut power = Fr::ONE;
                    for _ in 0..c as usize * window {
                        power = power.double();
                    }
                    sum += d * power;
                }
                let mut be = [0u8; 32];
                for (chunk, limb) in be.chunks_exact_mut(8).zip(limbs.iter().rev()) {
                    chunk.copy_from_slice(&limb.to_be_bytes());
                }
                assert_eq!(sum, Fr::from_be_bytes_reduce(&be), "c = {c}");
                let half = 1i32 << (c - 1);
                assert_eq!(digits.len(), signed_digit_windows(c));
                assert!(digits.iter().all(|(_, d)| -half <= *d && *d <= half), "c = {c}");
            }
        }
    }

    #[test]
    fn non_adjacent_forms_recompose() {
        for limbs in [
            [1, 0, 0, 0],
            [31, 0, 0, 0],
            [u64::MAX, u64::MAX, u64::MAX, u64::MAX >> 2],
            [0, 0, 1, 0],
            [0, 0, 0, 1 << 40],
        ] {
            let mut digits = Vec::new();
            wnaf(limbs, |bit, digit| digits.push((bit, digit)));
            let mut value = Fr::ZERO;
            for (bit, digit) in digits.iter().rev() {
                let d = if *digit >= 0 {
                    Fr::from_u64(*digit as u64)
                } else {
                    -Fr::from_u64(digit.unsigned_abs().into())
                };
                let mut power = Fr::ONE;
                for _ in 0..*bit {
                    power = power.double();
                }
                value += d * power;
            }
            let mut be = [0u8; 32];
            for (chunk, limb) in be.chunks_exact_mut(8).zip(limbs.iter().rev()) {
                chunk.copy_from_slice(&limb.to_be_bytes());
            }
            assert_eq!(value, Fr::from_be_bytes_reduce(&be));
            assert!(digits.iter().all(|(_, d)| d % 2 != 0 && d.abs() < 16));
            assert!(digits.windows(2).all(|w| w[1].0 >= w[0].0 + WNAF_WIDTH as u16));
        }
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
