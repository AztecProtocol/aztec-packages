//! The verifier's multi-scalar multiplication: Straus's method with fixed windows of four bits.
//!
//! Each term gets a table of the multiples `1..=15` of its point, up to its scalar's largest digit,
//! and the sum is accumulated from the top window down with the doublings shared. There is no
//! recoding of the scalars, and an addition is the curve precompile's alone (`G1Adder`) unless the
//! two points have the same x-coordinate, which the general addition then handles.

use aztec_crypto::advice::Advisor;
use aztec_crypto::buckets::BucketAdder;
use aztec_crypto::{Fr, G1, G1Adder};

const WINDOW_BITS: usize = 4;
const WINDOWS: usize = 256 / WINDOW_BITS;
const TABLE_SIZE: usize = (1 << WINDOW_BITS) - 1;

/// The digit of `limbs` in window `window`, counted from the least significant.
fn digit(limbs: &[u64; 4], window: usize) -> usize {
    const PER_LIMB: usize = 64 / WINDOW_BITS;
    ((limbs[window / PER_LIMB] >> (WINDOW_BITS * (window % PER_LIMB))) & TABLE_SIZE as u64) as usize
}

/// The number of windows `limbs` spans: none for zero.
fn windows_spanned(limbs: &[u64; 4]) -> usize {
    for i in (0..4).rev() {
        if limbs[i] != 0 {
            let bits = 64 * i + 64 - limbs[i].leading_zeros() as usize;
            return bits.div_ceil(WINDOW_BITS);
        }
    }
    0
}

/// `Σ scalars[i] · points[i]`, for any points, the point at infinity and zero scalars included.
pub fn msm<const N: usize>(points: &[G1; N], scalars: &[Fr; N], advisor: &dyn Advisor) -> G1 {
    let limbs: [[u64; 4]; N] = scalars.map(|s| s.to_canonical_limbs());

    // tables[i][k - 1] = k·points[i], for k up to the largest digit scalars[i] can have.
    let mut tables = [[G1::INFINITY; TABLE_SIZE]; N];
    let mut windows = 0;
    for i in 0..N {
        let spanned = windows_spanned(&limbs[i]);
        if points[i].is_infinity() || spanned == 0 {
            continue;
        }
        windows = windows.max(spanned);
        let largest = if spanned == 1 { limbs[i][0] as usize } else { TABLE_SIZE };
        tables[i][0] = points[i];
        if largest >= 2 {
            tables[i][1] = points[i].double(advisor);
        }
        for k in 2..largest {
            tables[i][k] = tables[i][k - 1].add(&points[i], advisor);
        }
    }

    let mut adder = G1Adder::new(0);
    let mut acc = G1::INFINITY;
    for window in (0..windows.min(WINDOWS)).rev() {
        if !acc.is_infinity() {
            for _ in 0..WINDOW_BITS {
                acc.double_assign(advisor);
            }
        }
        for i in 0..N {
            let d = digit(&limbs[i], window);
            if d == 0 {
                continue;
            }
            let entry = &tables[i][d - 1];
            if acc.is_infinity() {
                acc = *entry;
            } else if adder.add(&mut acc, entry, false, &advisor).is_err() {
                acc.add_assign(entry, advisor);
            }
        }
    }
    acc
}

#[cfg(test)]
mod tests {
    use aztec_crypto::advice::InPlace;
    use aztec_crypto::msm::msm_unmerged;

    use super::*;

    fn multiple(k: u64) -> G1 {
        msm_unmerged(&[G1::GENERATOR], &[Fr::from_u64(k)], &InPlace)
    }

    fn scalar(seed: u8) -> Fr {
        Fr::from_be_bytes_reduce(&[seed; 40])
    }

    #[test]
    fn matches_the_general_msm() {
        let points = [
            multiple(3),
            multiple(5),
            multiple(3),
            multiple(7).neg(),
            G1::INFINITY,
            multiple(11),
            multiple(13),
            multiple(17),
        ];
        let scalars = [
            scalar(0xa5),
            Fr::ONE,
            scalar(0x5a),
            -Fr::ONE,
            scalar(0x77),
            Fr::ZERO,
            Fr::from_u64(9),
            Fr::from_u64(1 << 40),
        ];
        assert_eq!(msm(&points, &scalars, &InPlace), msm_unmerged(&points, &scalars, &InPlace));
    }

    #[test]
    fn cancelling_terms_give_the_identity() {
        let p = multiple(11);
        let s = scalar(0x33);
        assert_eq!(msm(&[p, p], &[s, -s], &InPlace), G1::INFINITY);
        assert_eq!(msm(&[p, p.neg()], &[s, s], &InPlace), G1::INFINITY);
        assert_eq!(msm(&[p], &[Fr::ZERO], &InPlace), G1::INFINITY);
        assert_eq!(msm(&[p], &[Fr::ONE], &InPlace), p);
        assert_eq!(msm(&[p, p], &[Fr::ONE, Fr::ONE], &InPlace), p.double(&InPlace));
    }
}
