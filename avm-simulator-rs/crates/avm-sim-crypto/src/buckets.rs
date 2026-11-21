//! Sums of Grumpkin points in buckets, for the bucket method of multi-scalar multiplication.
//!
//! Every bucket starts at the same point `R` ([`OFFSET`]) instead of the point at infinity, so that
//! adding a point to a bucket never meets the point at infinity. In ZisK an addition is then the
//! chord of two points with the special cases left to the advice: when the bucket's point and the
//! added one have the same x-coordinate, the inverse of their difference does not exist and the
//! check of the advised one fails. Only then does [`Buckets::add`] look at the points: equal, the
//! bucket is doubled; opposite, it would be the point at infinity, so it is put back to `R` and its
//! weight counted, which [`Buckets::weighted_sum`] subtracts with the other offsets.
//!
//! Elsewhere an addition waits in a batch of additions into different buckets, whose inverses all
//! come from one advised inverse, of the product of their x-differences (Montgomery's trick). An
//! addition whose point has the bucket's x-coordinate is made at once, without the batch.

use alloc::vec;
use alloc::vec::Vec;

#[cfg(not(zkvm = "zisk"))]
use crate::Fr;
use crate::advice::Advisor;
use crate::msm::msm;
use crate::{Fq, Point};

/// The point every bucket starts at: Grumpkin's generator.
pub const OFFSET: Point = Point::GENERATOR;

/// Buckets of sums of points, each holding [`OFFSET`] besides its sum. The points added live as
/// long as `'a`.
pub struct Buckets<'a, A: Advisor> {
    sums: Vec<Point>,
    /// The sum of the weights (index + 1) of the buckets put back to [`OFFSET`] after their sum
    /// became `-OFFSET`.
    restarts: u64,
    advisor: A,
    #[cfg(zkvm = "zisk")]
    chord: crate::zisk::BucketAdd,
    #[cfg(zkvm = "zisk")]
    points: core::marker::PhantomData<&'a Point>,
    #[cfg(not(zkvm = "zisk"))]
    batch: Batch<'a>,
}

/// The most additions a batch holds.
#[cfg(not(zkvm = "zisk"))]
const BATCH: usize = 1024;

/// Additions waiting for their inverses, each into a different bucket.
#[cfg(not(zkvm = "zisk"))]
struct Batch<'a> {
    pending: Vec<Pending<'a>>,
    /// For each bucket, the number of the batch its waiting addition is in, if it has one.
    marks: Vec<u32>,
    number: u32,
}

/// The addition of `±q` into bucket `index`, waiting in a [`Batch`].
#[cfg(not(zkvm = "zisk"))]
struct Pending<'a> {
    index: usize,
    q: &'a Point,
    negate: bool,
    /// `q.x` less the bucket's x-coordinate, which is not zero.
    dx: Fr,
    /// The product of the batch's differences up to this one.
    prefix: Fr,
}

impl<'a, A: Advisor> Buckets<'a, A> {
    /// `count` buckets with empty sums.
    pub fn new(count: usize, advisor: A) -> Self {
        Buckets {
            sums: vec![OFFSET; count],
            restarts: 0,
            advisor,
            #[cfg(zkvm = "zisk")]
            chord: crate::zisk::BucketAdd::new(),
            #[cfg(zkvm = "zisk")]
            points: core::marker::PhantomData,
            #[cfg(not(zkvm = "zisk"))]
            batch: Batch { pending: Vec::with_capacity(BATCH), marks: vec![0; count], number: 1 },
        }
    }

    /// Adds `q`, a finite point of the curve, to bucket `index`, or subtracts it if `negate`. The
    /// field inverse comes through the advisor.
    #[cfg(zkvm = "zisk")]
    #[inline(always)]
    pub fn add(&mut self, index: usize, q: &'a Point, negate: bool) {
        let advisor = &self.advisor;
        let added = self.chord.add(&mut self.sums[index], q, negate, |dx| inverse_of(advisor, dx));
        if let Err(same_x) = added {
            self.same_x(index, q, negate, same_x);
        }
    }

    /// Adds `q`, a finite point of the curve, to bucket `index`, or subtracts it if `negate`. The
    /// addition waits in the batch, which is made first if it holds an addition into the same
    /// bucket.
    #[cfg(not(zkvm = "zisk"))]
    pub fn add(&mut self, index: usize, q: &'a Point, negate: bool) {
        if self.batch.marks[index] == self.batch.number {
            self.flush();
        }
        let b = &self.sums[index];
        if b.x == q.x {
            return self.same_x(index, q, negate, true);
        }
        let dx = q.x - b.x;
        let prefix = match self.batch.pending.last() {
            Some(last) => last.prefix * dx,
            None => dx,
        };
        self.batch.pending.push(Pending { index, q, negate, dx, prefix });
        self.batch.marks[index] = self.batch.number;
        if self.batch.pending.len() == BATCH {
            self.flush();
        }
    }

    /// Makes the batch's additions, with one advised inverse, of the product of their differences:
    /// from the last addition back, that inverse times the product of the differences before one
    /// is the inverse of its own.
    #[cfg(not(zkvm = "zisk"))]
    fn flush(&mut self) {
        let pending = core::mem::take(&mut self.batch.pending);
        if let Some(last) = pending.last() {
            // The differences are not zero, so their product has an inverse.
            let mut inverse = last.prefix.inverse_advised(&self.advisor).unwrap_or(Fr::ZERO);
            for (k, p) in pending.iter().enumerate().rev() {
                let dx_inverse = match k.checked_sub(1) {
                    Some(before) => inverse * pending[before].prefix,
                    None => inverse,
                };
                inverse *= p.dx;
                chord(&mut self.sums[p.index], p.q, p.negate, dx_inverse);
            }
        }
        self.batch.pending = pending;
        self.batch.pending.clear();
        self.batch.number = self.batch.number.wrapping_add(1);
    }

    /// [`Buckets::add`] of `q1` into bucket `index1` and of `q2` into bucket `index2`. In ZisK, two
    /// different buckets take one advised inverse for both additions.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub fn add_two(
        &mut self,
        index1: usize,
        q1: &'a Point,
        negate1: bool,
        index2: usize,
        q2: &'a Point,
        negate2: bool,
    ) {
        #[cfg(zkvm = "zisk")]
        {
            let advisor = &self.advisor;
            if let Ok([b1, b2]) = self.sums.get_disjoint_mut([index1, index2])
                && self.chord.add_two(b1, q1, negate1, b2, q2, negate2, |v| inverse_of(advisor, v))
            {
                return;
            }
        }
        self.add(index1, q1, negate1);
        self.add(index2, q2, negate2);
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
    pub fn weighted_sum(mut self) -> Point {
        #[cfg(not(zkvm = "zisk"))]
        self.flush();
        let sums = core::mem::take(&mut self.sums);
        let mut running = None;
        let mut sum = None;
        for bucket in sums.iter().rev() {
            self.accumulate(&mut running, bucket);
            if let Some(running) = &running {
                self.accumulate(&mut sum, running);
            }
        }
        // Bucket `b` holds `OFFSET` once, and again for each restart.
        let count = sums.len() as u64;
        let offsets = Fq::from_u64(count * (count + 1) / 2 + self.restarts);
        let advisor: &dyn Advisor = &self.advisor;
        let offset = msm(&[OFFSET], &[offsets], advisor).neg();
        sum.unwrap_or(Point::INFINITY).add(&offset, advisor)
    }

    /// `*acc += q`, for a point of the curve `q` and a sum `acc` that is the point at infinity when
    /// `None`. In ZisK it is the chord unless the points have the same x-coordinate.
    #[inline(always)]
    fn accumulate(&mut self, acc: &mut Option<Point>, q: &Point) {
        let Some(a) = acc else {
            *acc = Some(*q);
            return;
        };
        #[cfg(zkvm = "zisk")]
        {
            let advisor = &self.advisor;
            match self.chord.add(a, q, false, |dx| inverse_of(advisor, dx)) {
                Ok(()) => return,
                Err(false) => panic!("advice rejected"),
                Err(true) => {}
            }
        }
        let sum = a.add(q, &self.advisor);
        *acc = (!sum.is_infinity()).then_some(sum);
    }
}

/// `*b += q`, or `*b -= q` if `negate`, for points with different x-coordinates, given the inverse
/// of `q.x - b.x`: the chord through them.
#[cfg(not(zkvm = "zisk"))]
fn chord(b: &mut Point, q: &Point, negate: bool, dx_inverse: Fr) {
    let qy = if negate { -q.y } else { q.y };
    let slope = (qy - b.y) * dx_inverse;
    let x = slope.square() - b.x - q.x;
    b.y = slope * (b.x - x) - b.y;
    b.x = x;
}

/// The inverse of `dx` modulo Fr's modulus from `advisor`, unchecked.
#[cfg(zkvm = "zisk")]
#[inline(always)]
fn inverse_of<A: Advisor>(advisor: &A, dx: &[u64; 4]) -> [u64; 4] {
    use crate::Fr;
    advisor.inverse_mod(dx, &Fr::MODULUS_LIMBS, &mut || {
        let dx = Fr::from_canonical_limbs(*dx).unwrap_or(Fr::ZERO);
        dx.inverse().unwrap_or(Fr::ZERO).to_canonical_limbs()
    })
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
    fn batches_with_repeated_buckets() {
        // Additions into four buckets, so that batches end on a bucket already in them.
        let points: Vec<Point> = (1..=40).map(|k| multiple(k * k + 3)).collect();
        let mut buckets = Buckets::new(4, InPlace);
        let mut expected = 0i64;
        for (k, p) in points.iter().enumerate() {
            let (index, negate) = ((k * 7) % 4, k % 3 == 0);
            buckets.add(index, p, negate);
            let weight = index as i64 + 1;
            let value = (k as i64 + 1) * (k as i64 + 1) + 3;
            expected += if negate { -weight * value } else { weight * value };
        }
        buckets.add(3, &OFFSET, false);
        buckets.add(2, &OFFSET, true);
        expected += 4 - 3;
        let expected = if expected < 0 {
            multiple(expected.unsigned_abs()).neg()
        } else {
            multiple(expected as u64)
        };
        assert_eq!(buckets.weighted_sum(), expected);
    }

    #[test]
    fn empty_buckets_sum_to_infinity() {
        assert_eq!(Buckets::new(5, InPlace).weighted_sum(), Point::INFINITY);
    }
}
