//! The SRS's MSM by the bucket method (Pippenger's).
//!
//! Each scalar is written in signed digits of [`WINDOW`] bits, `Σ_j d_j·2^(WINDOW·j)` with
//! `|d_j| <= 2^(WINDOW-1)`. Window by window from the top, each point is added to the bucket of its
//! digit's absolute value, or subtracted from it for a negative digit, and the buckets' weighted
//! sum `Σ_b b·B_b` is formed with two running sums. The windows' sums are combined by doublings.

use alloc::vec;
use alloc::vec::Vec;

use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fq, Point};

/// The bits of a digit.
const WINDOW: usize = 12;
/// The windows of a scalar below `2^254`, whose signed digits need 255 bits.
const WINDOWS: usize = 255usize.div_ceil(WINDOW);
/// One bucket for each absolute value of a non-zero digit.
const BUCKETS: usize = 1 << (WINDOW - 1);

/// The signed digits of `limbs`, an integer below `2^254`, least significant first.
fn signed_digits(limbs: [u64; 4]) -> [i16; WINDOWS] {
    let mut digits = [0i16; WINDOWS];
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
            *digit = (value as i64 - (1 << WINDOW)) as i16;
            carry = 1;
        } else {
            *digit = value as i16;
            carry = 0;
        }
    }
    digits
}

/// `Σ scalars[i]·points[i]`, for scalars below `2^254`.
pub fn msm(points: &[Point], scalars: &[Fq], advisor: &dyn Advisor) -> Point {
    let digits: Vec<[i16; WINDOWS]> =
        scalars.iter().map(|s| signed_digits(s.to_canonical_limbs())).collect();
    let mut acc = Point::INFINITY;
    let mut buckets = vec![Point::INFINITY; BUCKETS];
    for window in (0..WINDOWS).rev() {
        for _ in 0..WINDOW {
            acc = acc.double(advisor);
        }
        buckets.fill(Point::INFINITY);
        for (point, digits) in points.iter().zip(&digits) {
            let digit = digits[window];
            if digit > 0 {
                let bucket = &mut buckets[digit as usize - 1];
                *bucket = bucket.add(point, advisor);
            } else if digit < 0 {
                let bucket = &mut buckets[digit.unsigned_abs() as usize - 1];
                *bucket = bucket.add(&point.neg(), advisor);
            }
        }
        // Σ_b b·B_b, as the sum of the running sums of the buckets from the top.
        let mut running = Point::INFINITY;
        let mut sum = Point::INFINITY;
        for bucket in buckets.iter().rev() {
            running = running.add(bucket, advisor);
            sum = sum.add(&running, advisor);
        }
        acc = acc.add(&sum, advisor);
    }
    acc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_digits_recompose() {
        let mut values = vec![[0, 0, 0, 0], [1, 0, 0, 0], (-Fq::ONE).to_canonical_limbs()];
        let half = 1u64 << (WINDOW - 1);
        values.push([half, half << WINDOW, 0, 0]);
        values.push([half + 1, 0, 0, 1 << 60]);
        for limbs in values {
            let digits = signed_digits(limbs);
            assert!(digits.iter().all(|d| d.unsigned_abs() as u64 <= half));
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
