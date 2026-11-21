//! The SRS's MSM by the bucket method over tables built ahead.
//!
//! Each scalar is written in signed digits of [`WINDOW`] bits, `Σ_j d_j·2^(WINDOW·j)` with
//! `|d_j| <= 2^(WINDOW-1)`. The compiled-in table holds each point's multiples
//! `2^(WINDOW·j)·P_i` for `j <` [`TABLE_WINDOWS`], so digit `j` of scalar `i` adds the table's
//! entry `(i, j)` to the bucket of the digit's absolute value, or subtracts it for a negative
//! digit: the digits of all the windows the table covers go into one set of buckets, without
//! doublings. The buckets' weighted sum `Σ_b b·B_b` is formed with two running sums. A table of
//! fewer windows than the digits takes several passes, combined by doublings.

use alloc::vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::buckets::{BucketAdder, Buckets};
use avm_sim_crypto::msm::{signed_digit_windows, signed_digits};
use avm_sim_crypto::{Fq, Point};

/// The bits of a digit.
pub(crate) const WINDOW: usize = 16;
/// The windows of a scalar's signed digits.
const WINDOWS: usize = signed_digit_windows(WINDOW as u32);
/// The multiples of each point in the table. A table of all 16 windows (32 MiB) would leave no
/// room for the rest of a ZisK guest's initialised data under the 2^22 words that ZisK's assembly
/// emulator accepts; 8 take two passes, one more weighted sum.
pub(crate) const TABLE_WINDOWS: usize = 8;
/// The passes over the table, each with its own buckets.
const PASSES: usize = WINDOWS.div_ceil(TABLE_WINDOWS);
/// One bucket for each absolute value of a non-zero digit.
const BUCKETS: usize = 1 << (WINDOW - 1);

/// `Σ scalars[i]·P_i`, for scalars below `2^254`, where `table[i]` holds `P_i`'s multiples, with
/// the bucket additions `D` makes.
pub fn msm<'t, D: BucketAdder<'t, Point>, A: Advisor + ?Sized>(
    table: &'t [[Point; TABLE_WINDOWS]],
    scalars: &[Fq],
    advisor: &A,
) -> Point {
    let dynamic: &dyn Advisor = &advisor;
    // Each scalar's signed digits, least significant first, those of a pass together, written in
    // place.
    let mut digits = vec![[[0i32; TABLE_WINDOWS]; PASSES]; scalars.len()];
    for (digits, scalar) in digits.iter_mut().zip(scalars) {
        signed_digits(&scalar.to_canonical_limbs(), WINDOW as u32, |j, digit| {
            digits[j / TABLE_WINDOWS][j % TABLE_WINDOWS] = digit
        });
    }
    let mut acc = Point::INFINITY;
    for pass in (0..PASSES).rev() {
        if !acc.is_infinity() {
            for _ in 0..WINDOW * TABLE_WINDOWS {
                acc = acc.double(dynamic);
            }
        }
        let mut buckets = Buckets::<'t, Point, &A, D>::with_adder(BUCKETS, advisor);
        for (entries, digits) in table.iter().zip(&digits) {
            let digits = &digits[pass];
            // A window's bucket, entry and sign, if its digit is not zero.
            let window = |k: usize| match (entries.get(k), digits.get(k)) {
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
