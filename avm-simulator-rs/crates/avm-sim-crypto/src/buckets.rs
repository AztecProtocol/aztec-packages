//! Sums of Grumpkin points in buckets, for the bucket method of multi-scalar multiplication.
//!
//! Every bucket starts at the same point `R` ([`OFFSET`]) instead of the point at infinity, so that
//! adding a point to a bucket never meets the point at infinity. In ZisK an addition is then the
//! chord of two points with the special cases left to the advice: when the bucket's point and the
//! added one have the same x-coordinate, the inverse of their difference does not exist and the
//! check of the advised one fails. Only then does [`Buckets::add`] look at the points: equal, the
//! bucket is doubled; opposite, it would be the point at infinity, so it is put back to `R` and its
//! weight counted, which [`Buckets::weighted_sum`] subtracts with the other offsets.

use alloc::vec;
use alloc::vec::Vec;

use crate::advice::Advisor;
use crate::msm::msm;
use crate::{Fq, Point};

/// The point every bucket starts at: Grumpkin's generator.
pub const OFFSET: Point = Point::GENERATOR;

/// Buckets of sums of points, each holding [`OFFSET`] besides its sum.
pub struct Buckets<A: Advisor> {
    sums: Vec<Point>,
    /// The sum of the weights (index + 1) of the buckets put back to [`OFFSET`] after their sum
    /// became `-OFFSET`.
    restarts: u64,
    advisor: A,
}

impl<A: Advisor> Buckets<A> {
    /// `count` buckets with empty sums.
    pub fn new(count: usize, advisor: A) -> Self {
        Buckets { sums: vec![OFFSET; count], restarts: 0, advisor }
    }

    /// Adds `q`, a finite point of the curve, to bucket `index`, or subtracts it if `negate`. The
    /// field inverse comes through the advisor.
    #[cfg(zkvm = "zisk")]
    #[inline(always)]
    pub fn add(&mut self, index: usize, q: &Point, negate: bool) {
        use crate::Fr;
        use crate::affine::{MINUS_ONE, MINUS_TWO, ZERO, mul_add};
        const ONE: [u64; 4] = [1, 0, 0, 0];

        let b = &mut self.sums[index];
        let dx = mul_add(b.x.limbs(), &MINUS_ONE, q.x.limbs());
        let inverse = self.advisor.inverse_mod(dx.limbs(), &Fr::MODULUS_LIMBS, &mut || {
            dx.inverse().unwrap_or(Fr::ZERO).to_canonical_limbs()
        });
        if !mul_add(&inverse, dx.limbs(), &MINUS_ONE).is_zero() {
            return self.same_x(index, q, negate, dx.is_zero());
        }
        // The added point's y is `±q.y`: `b.y - (±q.y)` and the negated slope.
        let sign = if negate { &ONE } else { &MINUS_ONE };
        let y_difference = mul_add(q.y.limbs(), sign, b.y.limbs());
        let minus_slope = mul_add(y_difference.limbs(), &inverse, &ZERO);
        // `-b.x - q.x`, as `dx - 2·q.x`.
        let sum = mul_add(q.x.limbs(), &MINUS_TWO, dx.limbs());
        let x = mul_add(minus_slope.limbs(), minus_slope.limbs(), sum.limbs());
        let run = mul_add(q.x.limbs(), &MINUS_ONE, x.limbs());
        // `y = slope·(q.x - x) - (±q.y)`.
        let minus_qy = if negate { q.y } else { mul_add(q.y.limbs(), &MINUS_ONE, &ZERO) };
        let y = mul_add(minus_slope.limbs(), run.limbs(), minus_qy.limbs());
        *b = Point { x, y };
    }

    /// Adds `q`, a finite point of the curve, to bucket `index`, or subtracts it if `negate`. The
    /// field inverse comes through the advisor.
    #[cfg(not(zkvm = "zisk"))]
    pub fn add(&mut self, index: usize, q: &Point, negate: bool) {
        let b = self.sums[index];
        if b.x == q.x {
            return self.same_x(index, q, negate, true);
        }
        let q = if negate { q.neg() } else { *q };
        self.sums[index] = b.add(&q, &self.advisor);
    }

    /// The addition of [`Buckets::add`] when the advised inverse was rejected, which is right only
    /// when the bucket's point and the added one have the same x-coordinate (`same_x`).
    #[cold]
    #[inline(never)]
    fn same_x(&mut self, index: usize, q: &Point, negate: bool, same_x: bool) {
        if !same_x {
            panic!("advice rejected");
        }
        let q = if negate { q.neg() } else { *q };
        let b = &mut self.sums[index];
        if b.y == q.y {
            *b = b.double(&self.advisor);
        } else {
            self.restart(index);
        }
    }

    /// Puts bucket `index`, whose sum became `-OFFSET`, back to [`OFFSET`].
    fn restart(&mut self, index: usize) {
        self.sums[index] = OFFSET;
        self.restarts += index as u64 + 1;
    }

    /// `Σ_b (b + 1)·S_b`, where `S_b` is what was added to bucket `b`: the sum of the running sums
    /// of the buckets from the top, less the offsets.
    pub fn weighted_sum(self) -> Point {
        let advisor: &dyn Advisor = &self.advisor;
        let mut running = Point::INFINITY;
        let mut sum = Point::INFINITY;
        for bucket in self.sums.iter().rev() {
            running = running.add(bucket, advisor);
            sum = sum.add(&running, advisor);
        }
        // Bucket `b` holds `OFFSET` once, and again for each restart.
        let count = self.sums.len() as u64;
        let offsets = Fq::from_u64(count * (count + 1) / 2 + self.restarts);
        sum.add(&msm(&[OFFSET], &[offsets], advisor).neg(), advisor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advice::InPlace;

    fn multiple(k: u64) -> Point {
        msm(&[Point::GENERATOR], &[Fq::from_u64(k)], &InPlace)
    }

    #[test]
    fn weighted_sums_of_points_and_special_cases() {
        let p = multiple(7);
        let q = multiple(11);
        let mut buckets = Buckets::new(3, InPlace);
        // Bucket 0: p + q - q + q.
        buckets.add(0, &p, false);
        buckets.add(0, &q, false);
        buckets.add(0, &q, true);
        buckets.add(0, &q, false);
        // Bucket 1: -OFFSET, which cancels the bucket's offset (it restarts), then OFFSET, equal to
        // the restarted bucket (it doubles), then p: a sum of p.
        buckets.add(1, &OFFSET, true);
        buckets.add(1, &OFFSET, false);
        buckets.add(1, &p, false);
        // Bucket 2: OFFSET, equal to the bucket (it doubles).
        buckets.add(2, &OFFSET, false);
        // 1·(p + q) + 2·p + 3·OFFSET, in multiples of the generator, which OFFSET is.
        assert_eq!(buckets.weighted_sum(), multiple(18 + 2 * 7 + 3));
    }

    #[test]
    fn empty_buckets_sum_to_infinity() {
        assert_eq!(Buckets::new(5, InPlace).weighted_sum(), Point::INFINITY);
    }
}
