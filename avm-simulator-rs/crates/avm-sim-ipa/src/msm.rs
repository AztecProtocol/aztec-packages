//! The SRS's MSM by the bucket method over tables built ahead.
//!
//! Each scalar is written in signed digits of [`WINDOW`] bits, `Σ_j d_j·2^(WINDOW·j)` with
//! `|d_j| <= 2^(WINDOW-1)`. The compiled-in table holds each point's multiples
//! `2^(WINDOW·j)·P_i` for `j <` [`TABLE_WINDOWS`], so digit `j` of scalar `i` adds the table's
//! entry `(i, j)` to the bucket of the digit's absolute value, or subtracts it for a negative
//! digit: the digits of all the windows the table covers go into one set of buckets, without
//! doublings. The buckets' weighted sum `Σ_b b·B_b` is formed with two running sums. A table of
//! fewer windows than the digits takes several passes, combined by doublings.

use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::buckets::Buckets;
use avm_sim_crypto::{Fq, Point};

/// The bits of a digit.
pub(crate) const WINDOW: usize = 16;
/// The windows of a scalar below `2^254`, whose signed digits need 255 bits.
const WINDOWS: usize = 255usize.div_ceil(WINDOW);
/// The multiples of each point in the table.
pub(crate) const TABLE_WINDOWS: usize = 16;
/// The passes over the table, each with its own buckets.
const PASSES: usize = WINDOWS.div_ceil(TABLE_WINDOWS);
/// One bucket for each absolute value of a non-zero digit.
const BUCKETS: usize = 1 << (WINDOW - 1);

/// The signed digits of `limbs`, an integer below `2^254`, least significant first.
fn signed_digits(limbs: [u64; 4]) -> [i32; WINDOWS] {
    let mut digits = [0i32; WINDOWS];
    let mut carry = 0u64;
    for (j, digit) in digits.iter_mut().enumerate() {
        let bit = j * WINDOW;
        let (limb, shift) = (bit / 64, bit % 64);
        let mut value = limbs.get(limb).map_or(0, |l| l >> shift);
        if shift + WINDOW > 64 {
            value |= limbs.get(limb + 1).map_or(0, |l| l << (64 - shift));
        }
        let value = (value & ((1 << WINDOW) - 1)) + carry;
        if value > 1 << (WINDOW - 1) {
            *digit = (value as i64 - (1 << WINDOW)) as i32;
            carry = 1;
        } else {
            *digit = value as i32;
            carry = 0;
        }
    }
    digits
}

/// `Σ scalars[i]·P_i`, for scalars below `2^254`, where `table[i]` holds `P_i`'s multiples.
pub fn msm<A: Advisor + ?Sized>(
    table: &[[Point; TABLE_WINDOWS]],
    scalars: &[Fq],
    advisor: &A,
) -> Point {
    let dynamic: &dyn Advisor = &advisor;
    let digits: Vec<[i32; WINDOWS]> =
        scalars.iter().map(|s| signed_digits(s.to_canonical_limbs())).collect();
    let mut acc = Point::INFINITY;
    for pass in (0..PASSES).rev() {
        if !acc.is_infinity() {
            for _ in 0..WINDOW * TABLE_WINDOWS {
                acc = acc.double(dynamic);
            }
        }
        let mut buckets = Buckets::new(BUCKETS, advisor);
        for (entries, digits) in table.iter().zip(&digits) {
            // A window's bucket, entry and sign, if its digit is not zero.
            let window = |k: usize| match (entries.get(k), digits.get(pass * TABLE_WINDOWS + k)) {
                (Some(entry), Some(&digit)) if digit != 0 => {
                    Some((digit.unsigned_abs() as usize - 1, entry, digit < 0))
                }
                _ => None,
            };
            // The windows of a point two by two, without a loop: constant offsets into the table and
            // the digits, and the two additions of a pair share an advised inverse.
            macro_rules! pairs {
                ($(($k1:literal $k2:literal))*) => {$(
                    match (window($k1), window($k2)) {
                        (Some((b1, q1, n1)), Some((b2, q2, n2))) => {
                            buckets.add_two(b1, q1, n1, b2, q2, n2)
                        }
                        (Some((b, q, n)), None) | (None, Some((b, q, n))) => buckets.add(b, q, n),
                        (None, None) => {}
                    }
                )*};
            }
            const { assert!(TABLE_WINDOWS <= 16) };
            pairs!((0 1) (2 3) (4 5) (6 7) (8 9) (10 11) (12 13) (14 15));
        }
        acc = acc.add(&buckets.weighted_sum(), dynamic);
    }
    acc
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn signed_digits_recompose() {
        let mut values = vec![[0, 0, 0, 0], [1, 0, 0, 0], (-Fq::ONE).to_canonical_limbs()];
        let half = 1u64 << (WINDOW - 1);
        values.push([half, half << WINDOW, 0, 0]);
        values.push([half + 1, 0, 0, 1 << 60]);
        for limbs in values {
            let digits = signed_digits(limbs);
            assert!(digits.iter().all(|d| u64::from(d.unsigned_abs()) <= half));
            let mut value = Fq::ZERO;
            for d in digits.iter().rev() {
                let mut shifted = value;
                for _ in 0..WINDOW {
                    shifted = shifted.double();
                }
                let magnitude = Fq::from_u64(u64::from(d.unsigned_abs()));
                value = shifted + if *d < 0 { -magnitude } else { magnitude };
            }
            assert_eq!(value.to_canonical_limbs(), limbs);
        }
    }
}
