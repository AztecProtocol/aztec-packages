//! Sums of points in buckets, for the bucket method of multi-scalar multiplication: the Chonk
//! verifier's MSMs on BN254's G1 ([`crate::msm::msm_buckets`]) and the IPA's on Grumpkin.
//!
//! A bucket is empty until its first point, which it takes as it is; it is filled from then on, so
//! that an addition into it is of two finite points and never meets the point at infinity. Only
//! when the bucket's point and the added one have the same x-coordinate does [`Buckets::add`] look
//! at the points: equal, the bucket is doubled; opposite, the bucket is empty again. The weighted
//! sum `Σ_b (b + 1)·B_b` is the sum of the running sums from the top bucket down, and leaves the
//! buckets empty for the next window.
//!
//! How a point is added into a bucket is the curve's ([`BucketPoint::Adder`]):
//! - G1 has a curve precompile in both zkVMs, which takes points with different x-coordinates;
//! - Grumpkin has none. In ZisK an addition is the chord of two points as ZisK's multiply-adds
//!   with their parameters in memory, with the same x-coordinate left to the advice: the inverse
//!   of their difference then does not exist and the check of the advised one fails. Two
//!   additions into different buckets share one advised inverse ([`Buckets::add_two`]).
//!   With an advisor that gives slopes ([`Advisor::gives_slopes`]), an addition takes its chord's
//!   slope instead ([`SlopeAdder`]), checked with one multiplication: no inverse at all.
//!   Elsewhere an addition waits in a batch of additions into different buckets, whose inverses
//!   all come from one advised inverse, of the product of their x-differences (Montgomery's
//!   trick); the weighted sum takes the buckets by rows, and adds a whole row into the running
//!   sums of its columns in one batch.

use alloc::vec;
use alloc::vec::Vec;
use core::marker::PhantomData;

use crate::Fr;
use crate::Point;
use crate::advice::Advisor;
#[cfg(not(zkvm = "zisk"))]
use crate::limbs::{add_mod, sub_mod};
use crate::msm::MsmPoint;

/// The two points of an addition into a bucket have the same x-coordinate: they are equal or
/// opposite, which [`Buckets`] handles itself.
#[derive(Debug)]
pub struct SameX;

/// A point the bucket method sums into [`Buckets`].
pub trait BucketPoint: MsmPoint {
    /// What adds points of this curve into buckets whose added points live as long as `'a`.
    type Adder<'a>: BucketAdder<'a, Self>
    where
        Self: 'a;
}

/// How a curve's points are added into buckets: the state its additions need (parameter blocks,
/// a batch of additions waiting for their inverses) and the additions themselves.
pub trait BucketAdder<'a, P: MsmPoint + 'a> {
    /// The adder of `count` buckets.
    fn new(count: usize) -> Self;

    /// `*b += q`, or `*b -= q` if `negate`, now, for finite points of the curve; `Err` if they have
    /// the same x-coordinate, `b` then as it was.
    fn add<A: Advisor>(&mut self, b: &mut P, q: &P, negate: bool, advisor: &A)
    -> Result<(), SameX>;

    /// [`BucketAdder::add`] of `q` into `buckets[index]`, which takes `±q` as it is if empty. The
    /// addition may wait until [`BucketAdder::flush`]; an `Err` comes with the bucket up to date.
    #[inline(always)]
    fn add_into<A: Advisor>(
        &mut self,
        buckets: &mut [Option<P>],
        index: usize,
        q: &'a P,
        negate: bool,
        advisor: &A,
    ) -> Result<(), SameX> {
        let bucket = &mut buckets[index];
        match bucket {
            Some(b) => self.add(b, q, negate, advisor),
            None => {
                *bucket = Some(signed(q, negate));
                Ok(())
            }
        }
    }

    /// Both additions of [`Buckets::add_two`] at once, if this adder can and both buckets are
    /// filled and different; `false`, with the buckets as they were, otherwise.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn add_two_into<A: Advisor>(
        &mut self,
        buckets: &mut [Option<P>],
        index1: usize,
        q1: &'a P,
        negate1: bool,
        index2: usize,
        q2: &'a P,
        negate2: bool,
        advisor: &A,
    ) -> bool {
        let _ = (buckets, index1, q1, negate1, index2, q2, negate2, advisor);
        false
    }

    /// Makes the additions that wait.
    #[inline(always)]
    fn flush<A: Advisor>(&mut self, buckets: &mut [Option<P>], advisor: &A) {
        let _ = (buckets, advisor);
    }

    /// `Σ_b (b + 1)·buckets[b]`, empty buckets as the identity, with no addition waiting; the
    /// buckets are left empty. By default the sum of the running sums from the top bucket down.
    fn weighted_sum<A: Advisor>(&mut self, buckets: &mut [Option<P>], advisor: &A) -> P {
        let mut running = None;
        let mut sum = None;
        for bucket in buckets.iter_mut().rev() {
            if let Some(point) = bucket.take() {
                accumulate(self, &mut running, &point, advisor);
            }
            if let Some(running) = &running {
                accumulate(self, &mut sum, running, advisor);
            }
        }
        sum.unwrap_or(P::IDENTITY)
    }
}

/// `q`, or `-q` if `negate`.
#[inline(always)]
fn signed<P: MsmPoint>(q: &P, negate: bool) -> P {
    if negate { q.neg() } else { *q }
}

/// `*acc += q`, for a point of the curve `q` and a sum `acc` that is the identity when `None`:
/// the adder's addition unless the points have the same x-coordinate.
#[inline(always)]
fn accumulate<'a, P: MsmPoint + 'a, D: BucketAdder<'a, P> + ?Sized, A: Advisor>(
    adder: &mut D,
    acc: &mut Option<P>,
    q: &P,
    advisor: &A,
) {
    let Some(a) = acc else {
        *acc = Some(*q);
        return;
    };
    if adder.add(a, q, false, advisor).is_err() {
        let sum = a.add(q, advisor);
        *acc = (!sum.is_identity()).then_some(sum);
    }
}

/// The buckets of a row of the weighted sum ([`weighted_sum_by_rows`]), whose additions into the
/// running sums of the row's columns are independent of each other.
const ROW: usize = 256;

/// `Σ_b (b + 1)·buckets[b]`, empty buckets as the identity, by rows of [`ROW`] buckets; the buckets
/// are left empty. With `b = j·ROW + s`, it is `ROW·Σ_s W_s + Σ_s (s + 1)·T_s`, where the running
/// sums of column `s` from the top, `R_s(t) = Σ_{j >= t} buckets[j·ROW + s]`, give
/// `W_s = Σ_{t >= 1} R_s(t)` and `T_s = R_s(0)`. The rows' additions are independent of each
/// other, so an adder can make a row's together, and the sequential part is only the combination
/// of the columns. This is the one definition of the order of the additions, which the adders that
/// use it (`GrumpkinAdder`, [`SlopeAdder`] and the host's recorder of slopes) and a recording of the
/// slopes a guest takes must all follow:
///
/// 1. For each row `j` from the top down to 0, `add_row(running, row_j)`, that is
///    `running[s] += row_j[s]` for `s` in `0..ROW` ascending; then, if `j > 0`,
///    `add_row(sums, running)`, that is `sums[s] += running[s]`, `s` ascending.
/// 2. For each `s` from `ROW - 1` down to 0: `columns_sum += sums[s]`, then `running_sum +=
///    running[s]`, then `weighted += running_sum`, each through `adder`'s [`BucketAdder::add`]
///    when both points are finite.
/// 3. The result is `columns_sum` doubled `log2(ROW)` times, plus `weighted`.
///
/// `add_row(targets, addends)` adds `addends[s]` into `targets[s]` for each `s`, where a `None` is
/// the identity: nothing is added for a `None` addend, an empty target takes the addend as it is,
/// and two points with the same x-coordinate are added as [`Point::add`] does, the sum being empty
/// if it is the identity ([`add_row_sequentially`]).
fn weighted_sum_by_rows<'a, D: BucketAdder<'a, Point> + ?Sized, A: Advisor>(
    adder: &mut D,
    buckets: &mut [Option<Point>],
    advisor: &A,
    mut add_row: impl FnMut(&mut D, &mut [Option<Point>], &[Option<Point>]),
) -> Point {
    let columns = ROW.min(buckets.len());
    let mut running = vec![None; columns];
    let mut sums = vec![None; columns];
    for (j, row) in buckets.chunks(ROW).enumerate().rev() {
        add_row(adder, &mut running, row);
        if j > 0 {
            add_row(adder, &mut sums, &running);
        }
    }
    buckets.fill(None);
    let (mut columns_sum, mut running_sum, mut weighted) = (None, None, None);
    for (sum, running) in sums.iter().zip(&running).rev() {
        if let Some(sum) = sum {
            accumulate(adder, &mut columns_sum, sum, advisor);
        }
        if let Some(running) = running {
            accumulate(adder, &mut running_sum, running, advisor);
        }
        if let Some(running_sum) = &running_sum {
            accumulate(adder, &mut weighted, running_sum, advisor);
        }
    }
    let mut total = columns_sum.unwrap_or(Point::INFINITY);
    for _ in 0..ROW.trailing_zeros() {
        total = total.double(advisor);
    }
    total.add(&weighted.unwrap_or(Point::INFINITY), advisor)
}

/// `targets[s] += addends[s]` for each `s` below the length of `addends`, one after the other, each
/// through `adder`'s addition ([`accumulate`]).
fn add_row_sequentially<'a, D: BucketAdder<'a, Point> + ?Sized, A: Advisor>(
    adder: &mut D,
    targets: &mut [Option<Point>],
    addends: &[Option<Point>],
    advisor: &A,
) {
    for (target, q) in targets.iter_mut().zip(addends) {
        if let Some(q) = q {
            accumulate(adder, target, q, advisor);
        }
    }
}

/// Buckets of sums of points, each empty until its first point, whose additions `D` makes: by
/// default the curve's ([`BucketPoint::Adder`]). The points added live as long as `'a`.
pub struct Buckets<
    'a,
    P: BucketPoint + 'a,
    A: Advisor,
    D: BucketAdder<'a, P> = <P as BucketPoint>::Adder<'a>,
> {
    /// The buckets' sums, `None` while empty.
    sums: Vec<Option<P>>,
    advisor: A,
    adder: D,
    points: PhantomData<&'a P>,
}

impl<'a, P: BucketPoint + 'a, A: Advisor> Buckets<'a, P, A> {
    /// `count` empty buckets, with the curve's adder.
    pub fn new(count: usize, advisor: A) -> Self {
        Self::with_adder(count, advisor)
    }
}

impl<'a, P: BucketPoint + 'a, A: Advisor, D: BucketAdder<'a, P>> Buckets<'a, P, A, D> {
    /// `count` empty buckets, with the adder `D`.
    pub fn with_adder(count: usize, advisor: A) -> Self {
        Buckets { sums: vec![None; count], advisor, adder: D::new(count), points: PhantomData }
    }

    /// Adds `q`, a finite point of the curve, to bucket `index`, or subtracts it if `negate`.
    #[inline(always)]
    pub fn add(&mut self, index: usize, q: &'a P, negate: bool) {
        if self.adder.add_into(&mut self.sums, index, q, negate, &self.advisor).is_err() {
            self.same_x(index, q, negate);
        }
    }

    /// [`Buckets::add`] of `q1` into bucket `index1` and of `q2` into bucket `index2`, together
    /// where the curve's adder can (Grumpkin's in ZisK: one advised inverse for both).
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub fn add_two(
        &mut self,
        index1: usize,
        q1: &'a P,
        negate1: bool,
        index2: usize,
        q2: &'a P,
        negate2: bool,
    ) {
        let (buckets, advisor) = (&mut self.sums, &self.advisor);
        if !self.adder.add_two_into(buckets, index1, q1, negate1, index2, q2, negate2, advisor) {
            self.add(index1, q1, negate1);
            self.add(index2, q2, negate2);
        }
    }

    /// The addition of [`Buckets::add`] when the bucket's point and `±q` have the same
    /// x-coordinate: equal, the bucket doubles; opposite, it is empty again.
    #[cold]
    #[inline(never)]
    fn same_x(&mut self, index: usize, q: &P, negate: bool) {
        let q = signed(q, negate);
        let bucket = &mut self.sums[index];
        match bucket {
            Some(b) if *b == q => b.double_assign(&self.advisor),
            _ => *bucket = None,
        }
    }

    /// `Σ_b (b + 1)·S_b`, where `S_b` is what was added to bucket `b` since the buckets were
    /// empty; it empties them.
    pub fn weighted_sum(&mut self) -> P {
        self.adder.flush(&mut self.sums, &self.advisor);
        self.adder.weighted_sum(&mut self.sums, &self.advisor)
    }
}

impl BucketPoint for Point {
    #[cfg(zkvm = "zisk")]
    type Adder<'a> = GrumpkinAdder;
    #[cfg(not(zkvm = "zisk"))]
    type Adder<'a> = GrumpkinAdder<'a>;
}

/// Grumpkin's additions into buckets in ZisK: the chord as ZisK's multiply-adds with their
/// parameters in memory ([`crate::zisk::BucketAdd`]), its field inverse through the advisor.
#[cfg(zkvm = "zisk")]
pub struct GrumpkinAdder(crate::zisk::BucketAdd);

#[cfg(zkvm = "zisk")]
impl<'a> BucketAdder<'a, Point> for GrumpkinAdder {
    fn new(_count: usize) -> Self {
        GrumpkinAdder(crate::zisk::BucketAdd::new())
    }

    #[inline(always)]
    fn add<A: Advisor>(
        &mut self,
        b: &mut Point,
        q: &Point,
        negate: bool,
        advisor: &A,
    ) -> Result<(), SameX> {
        match self.0.add(b, q, negate, |dx| Fr::advised_inverse(dx, advisor)) {
            Ok(()) => Ok(()),
            Err(true) => Err(SameX),
            Err(false) => advice_rejected(),
        }
    }

    #[inline(always)]
    fn add_two_into<A: Advisor>(
        &mut self,
        buckets: &mut [Option<Point>],
        index1: usize,
        q1: &'a Point,
        negate1: bool,
        index2: usize,
        q2: &'a Point,
        negate2: bool,
        advisor: &A,
    ) -> bool {
        let Ok([Some(b1), Some(b2)]) = buckets.get_disjoint_mut([index1, index2]) else {
            return false;
        };
        self.0.add_two(b1, q1, negate1, b2, q2, negate2, |v| Fr::advised_inverse(v, advisor))
    }
}

/// A wrong advised value: no valid proof of this execution exists.
#[cold]
#[inline(never)]
fn advice_rejected() -> ! {
    panic!("advice rejected")
}

/// Grumpkin's additions into buckets with each addition's slope from the advisor
/// ([`Advisor::negated_slope`]), for an advisor that gives them ([`Advisor::gives_slopes`]): the
/// slope is checked with one multiplication, so an addition needs no inverse. In ZisK the chord is
/// ZisK's multiply-adds with their parameters in memory ([`crate::zisk::SlopeAdd`]).
pub struct SlopeAdder {
    #[cfg(zkvm = "zisk")]
    add: crate::zisk::SlopeAdd,
}

impl<'a> BucketAdder<'a, Point> for SlopeAdder {
    fn new(_count: usize) -> Self {
        SlopeAdder {
            #[cfg(zkvm = "zisk")]
            add: crate::zisk::SlopeAdd::new(),
        }
    }

    #[inline(always)]
    fn add<A: Advisor>(
        &mut self,
        b: &mut Point,
        q: &Point,
        negate: bool,
        advisor: &A,
    ) -> Result<(), SameX> {
        if b.x == q.x {
            return Err(SameX);
        }
        let slope = advisor.negated_slope(b, q, negate);
        #[cfg(zkvm = "zisk")]
        if !self.add.add(b, q, negate, &slope) {
            advice_rejected();
        }
        #[cfg(not(zkvm = "zisk"))]
        {
            let Some(slope) = Fr::from_canonical_limbs(slope) else { advice_rejected() };
            let qy = if negate { -q.y } else { q.y };
            if slope * (q.x - b.x) + qy != b.y {
                advice_rejected();
            }
            let x = slope * slope - b.x - q.x;
            *b = Point::new(x, slope * (x - q.x) - qy);
        }
        Ok(())
    }

    /// The weighted sum by rows ([`weighted_sum_by_rows`]), each addition of a row taking its
    /// slope: they come in the order that function defines.
    fn weighted_sum<A: Advisor>(&mut self, buckets: &mut [Option<Point>], advisor: &A) -> Point {
        weighted_sum_by_rows(self, buckets, advisor, |adder, targets, addends| {
            add_row_sequentially(adder, targets, addends, advisor)
        })
    }
}

/// Grumpkin's additions into buckets off ZisK: additions wait in a batch of additions into
/// different buckets, which is made with one advised inverse ([`Inverses`]) when it is full, when
/// an addition meets a bucket already in it, and before the weighted sum.
#[cfg(not(zkvm = "zisk"))]
pub struct GrumpkinAdder<'a> {
    /// The waiting additions of `±q` into bucket `index`, as `(q, index, negate)`.
    inverses: Inverses<(&'a Point, usize, bool)>,
    /// For each bucket, the number of the batch its waiting addition is in, if it has one.
    marks: Vec<u32>,
    number: u32,
}

/// The most additions a batch holds.
#[cfg(not(zkvm = "zisk"))]
const BATCH: usize = 1024;

#[cfg(not(zkvm = "zisk"))]
impl<'a> BucketAdder<'a, Point> for GrumpkinAdder<'a> {
    fn new(count: usize) -> Self {
        GrumpkinAdder {
            inverses: Inverses::new(BATCH, (&Point::INFINITY, 0, false)),
            marks: vec![0; count],
            number: 1,
        }
    }

    fn add<A: Advisor>(
        &mut self,
        b: &mut Point,
        q: &Point,
        negate: bool,
        advisor: &A,
    ) -> Result<(), SameX> {
        if b.x == q.x {
            return Err(SameX);
        }
        *b = b.add(&signed(q, negate), advisor);
        Ok(())
    }

    /// The addition waits in the batch, which is made first if it holds an addition into the same
    /// bucket.
    #[inline(always)]
    fn add_into<A: Advisor>(
        &mut self,
        buckets: &mut [Option<Point>],
        index: usize,
        q: &'a Point,
        negate: bool,
        advisor: &A,
    ) -> Result<(), SameX> {
        if self.marks[index] == self.number {
            self.flush(buckets, advisor);
        }
        // An empty bucket has no addition waiting in the batch.
        let bucket = &mut buckets[index];
        let Some(b) = bucket else {
            *bucket = Some(signed(q, negate));
            return Ok(());
        };
        if b.x == q.x {
            return Err(SameX);
        }
        self.inverses.push(sub_mod(q.x.limbs(), b.x.limbs(), P), (q, index, negate));
        self.marks[index] = self.number;
        if self.inverses.len() == BATCH {
            self.flush(buckets, advisor);
        }
        Ok(())
    }

    /// Makes the batch's additions, with one advised inverse ([`Inverses`]).
    fn flush<A: Advisor>(&mut self, buckets: &mut [Option<Point>], advisor: &A) {
        self.number = self.number.wrapping_add(1);
        let inverses = &mut self.inverses;
        let Some((len, mut inverse)) = inverses.start(advisor) else { return };
        for k in (0..len).rev() {
            let (q, index, negate) = inverses.step(k, &mut inverse);
            // A bucket with a waiting addition is filled.
            if let Some(b) = &mut buckets[index] {
                chord(b, q, negate, &inverses.dx_inverse, &mut inverses.slope);
            }
        }
    }

    /// The weighted sum by rows ([`weighted_sum_by_rows`]), each row added in one batch.
    fn weighted_sum<A: Advisor>(&mut self, buckets: &mut [Option<Point>], advisor: &A) -> Point {
        let mut pointwise = Pointwise { inverses: Inverses::new(ROW.min(buckets.len()), 0) };
        weighted_sum_by_rows(self, buckets, advisor, |_, targets, addends| {
            pointwise.add(targets, addends, advisor)
        })
    }
}

/// Grumpkin's additions into buckets for the host's recording of the slopes a guest takes
/// ([`SlopeAdder`]): the additions [`GrumpkinAdder`] makes, batched in the same way, each recording
/// its slope in the advisor's [`SlopeLog`] ([`Advisor::slope_log`]) at the place the guest asks for
/// it, which is the order in which the additions are requested, not the order in which a batch makes
/// them: a place is reserved when an addition waits. Additions that are made on their own, those of
/// the columns' combination, take their slopes one by one, as [`SlopeAdder`] does, and are
/// recorded after the slopes before them, which are all set by then. Not in the zkVMs.
#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
pub struct RecordingAdder<'a> {
    /// The waiting additions of `±q` into bucket `index`, as `(q, index, negate, place)`, `place`
    /// being where their slope goes in the log.
    inverses: Inverses<(&'a Point, usize, bool, usize)>,
    /// For each bucket, the number of the batch its waiting addition is in, if it has one.
    marks: Vec<u32>,
    number: u32,
}

/// Whether `advisor` records the slopes of the bucket method's additions itself, in batches
/// ([`Advisor::slope_log`]), for which [`RecordingAdder`] is the adder: never in the zkVMs.
#[inline(always)]
pub fn records_slopes_in_batches<A: Advisor + ?Sized>(advisor: &A) -> bool {
    #[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
    {
        advisor.slope_log().is_some()
    }
    #[cfg(any(zkvm = "zisk", zkvm = "sp1"))]
    {
        let _ = advisor;
        false
    }
}

/// What [`records_slopes_in_batches`] says needs an adder for: in the zkVMs, where it never does,
/// [`SlopeAdder`] stands in, so that the code that picks the adder needs no `cfg`.
#[cfg(any(zkvm = "zisk", zkvm = "sp1"))]
pub type RecordingAdder<'a> = SlopeAdder;

/// The slope log of an advisor that records slopes in batches.
#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
fn slope_log_of(advisor: &dyn Advisor) -> &crate::advice::SlopeLog {
    let Some(log) = advisor.slope_log() else {
        panic!("the recording of slopes in batches needs an advisor with a slope log")
    };
    log
}

#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
impl<'a> BucketAdder<'a, Point> for RecordingAdder<'a> {
    fn new(count: usize) -> Self {
        RecordingAdder {
            inverses: Inverses::new(BATCH, (&Point::INFINITY, 0, false, 0)),
            marks: vec![0; count],
            number: 1,
        }
    }

    fn add<A: Advisor>(
        &mut self,
        b: &mut Point,
        q: &Point,
        negate: bool,
        advisor: &A,
    ) -> Result<(), SameX> {
        BucketAdder::<Point>::add(&mut SlopeAdder {}, b, q, negate, advisor)
    }

    #[inline(always)]
    fn add_into<A: Advisor>(
        &mut self,
        buckets: &mut [Option<Point>],
        index: usize,
        q: &'a Point,
        negate: bool,
        advisor: &A,
    ) -> Result<(), SameX> {
        if self.marks[index] == self.number {
            self.flush(buckets, advisor);
        }
        let bucket = &mut buckets[index];
        let Some(b) = bucket else {
            *bucket = Some(signed(q, negate));
            return Ok(());
        };
        if b.x == q.x {
            return Err(SameX);
        }
        let place = slope_log_of(advisor).reserve();
        self.inverses.push(sub_mod(q.x.limbs(), b.x.limbs(), P), (q, index, negate, place));
        self.marks[index] = self.number;
        if self.inverses.len() == BATCH {
            self.flush(buckets, advisor);
        }
        Ok(())
    }

    fn flush<A: Advisor>(&mut self, buckets: &mut [Option<Point>], advisor: &A) {
        self.number = self.number.wrapping_add(1);
        let inverses = &mut self.inverses;
        let Some((len, mut inverse)) = inverses.start(advisor) else { return };
        let log = slope_log_of(advisor);
        for k in (0..len).rev() {
            let (q, index, negate, place) = inverses.step(k, &mut inverse);
            if let Some(b) = &mut buckets[index] {
                let slope =
                    chord_recording(b, q, negate, &inverses.dx_inverse, &mut inverses.slope);
                log.set(place, slope);
            }
        }
    }

    /// The weighted sum by rows ([`weighted_sum_by_rows`]), each row added in one batch.
    fn weighted_sum<A: Advisor>(&mut self, buckets: &mut [Option<Point>], advisor: &A) -> Point {
        let mut pointwise =
            RecordingPointwise { inverses: Inverses::new(ROW.min(buckets.len()), (0, 0)) };
        weighted_sum_by_rows(self, buckets, advisor, |_, targets, addends| {
            pointwise.add(targets, addends, advisor)
        })
    }
}

/// [`Pointwise`] that records the slopes of its additions, each at the place reserved when the
/// addition waits. Not in the zkVMs.
#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
struct RecordingPointwise {
    /// The waiting additions, as `(index, place)`.
    inverses: Inverses<(usize, usize)>,
}

#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
impl RecordingPointwise {
    fn add(
        &mut self,
        targets: &mut [Option<Point>],
        addends: &[Option<Point>],
        advisor: &dyn Advisor,
    ) {
        let log = slope_log_of(advisor);
        for (s, (target, q)) in targets.iter_mut().zip(addends).enumerate() {
            let Some(q) = q else { continue };
            match target {
                None => *target = Some(*q),
                Some(t) if t.x == q.x => {
                    let sum = t.add(q, advisor);
                    *target = (!sum.is_infinity()).then_some(sum);
                }
                Some(t) => {
                    let place = log.reserve();
                    self.inverses.push(sub_mod(q.x.limbs(), t.x.limbs(), P), (s, place));
                }
            }
        }
        let inverses = &mut self.inverses;
        let Some((len, mut inverse)) = inverses.start(advisor) else { return };
        for k in (0..len).rev() {
            let (s, place) = inverses.step(k, &mut inverse);
            if let (Some(t), Some(q)) = (&mut targets[s], &addends[s]) {
                let slope = chord_recording(t, q, false, &inverses.dx_inverse, &mut inverses.slope);
                log.set(place, slope);
            }
        }
    }
}

/// [`chord`], returning the negated slope of the addition, which [`Advisor::negated_slope`] gives.
#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
#[inline(always)]
fn chord_recording(
    b: &mut Point,
    q: &Point,
    negate: bool,
    dx_inverse: &Multiplier,
    slope: &mut Multiplier,
) -> [u64; 4] {
    chord(b, q, negate, dx_inverse, slope);
    // `chord` leaves the slope of the chord (`slope[0]`) as the negated slope for `-q`, and as the
    // opposite of it for `q`.
    if negate { slope[0] } else { sub_mod(&[0; 4], &slope[0], P) }
}

/// The inverses of non-zero x-differences from one advised inverse, of their product
/// (Montgomery's trick): from the last difference back, that inverse times the product of the
/// differences before one is the inverse of its own. Each difference comes with the addition it is
/// for, a `T`. Field elements are kept as their limbs, which the additions compute on directly
/// ([`sub_mod`], [`add_mod`], [`mul_assign`]).
#[cfg(not(zkvm = "zisk"))]
struct Inverses<T> {
    /// The slots of the differences, the first `len` in use.
    slots: Vec<Slot<T>>,
    len: usize,
    /// The inverse of the difference whose addition is being made.
    dx_inverse: Multiplier,
    /// The slope of the addition being made.
    slope: Multiplier,
}

/// A difference, the product of the differences up to it, and its addition.
#[cfg(not(zkvm = "zisk"))]
#[derive(Clone, Copy)]
struct Slot<T> {
    dx: Multiplier,
    product: Multiplier,
    addition: T,
}

/// A field element's limbs followed by Fr's modulus, as SP1's multiplication precompile reads the
/// operand it multiplies by: the modulus is written once, where the multiplier is kept, and a
/// multiplication ([`mul_assign`]) only passes two pointers.
#[cfg(not(zkvm = "zisk"))]
type Multiplier = [[u64; 4]; 2];

#[cfg(not(zkvm = "zisk"))]
const MULTIPLIER: Multiplier = [[0; 4], Fr::MODULUS_LIMBS];

/// The modulus of Grumpkin's coordinates, Fr's.
#[cfg(not(zkvm = "zisk"))]
const P: &[u64; 4] = &Fr::MODULUS_LIMBS;

#[cfg(not(zkvm = "zisk"))]
impl<T: Copy> Inverses<T> {
    /// Room for `capacity` differences; `placeholder` fills the slots not in use.
    fn new(capacity: usize, placeholder: T) -> Inverses<T> {
        let slot = Slot { dx: MULTIPLIER, product: MULTIPLIER, addition: placeholder };
        Inverses { slots: vec![slot; capacity], len: 0, dx_inverse: MULTIPLIER, slope: MULTIPLIER }
    }

    fn len(&self) -> usize {
        self.len
    }

    /// Adds a difference, which is not zero, for `addition`.
    #[inline(always)]
    fn push(&mut self, dx: [u64; 4], addition: T) {
        let (before, from) = self.slots.split_at_mut(self.len);
        let Some(slot) = from.first_mut() else { unreachable!("more differences than slots") };
        slot.dx[0] = dx;
        match before.last() {
            Some(last) => {
                slot.product[0] = last.product[0];
                mul_assign(&mut slot.product[0], &slot.dx);
            }
            None => slot.product[0] = dx,
        }
        slot.addition = addition;
        self.len += 1;
    }

    /// Empties the list, and returns how many differences it held and the advised inverse of their
    /// product, for [`Inverses::step`] to go through them from the last back; `None` if it was
    /// empty.
    #[inline(always)]
    fn start(&mut self, advisor: &dyn Advisor) -> Option<(usize, [u64; 4])> {
        let len = core::mem::take(&mut self.len);
        let last = self.slots[..len].last()?;
        // The differences are not zero, so their product has an inverse.
        let product = Fr::from_canonical_limbs(last.product[0]).unwrap_or(Fr::ZERO);
        let inverse = product.inverse_advised(advisor).unwrap_or(Fr::ZERO);
        Some((len, inverse.to_canonical_limbs()))
    }

    /// Given `inverse`, that of the product of the differences up to the `k`-th, sets
    /// `dx_inverse` to the inverse of the `k`-th and `inverse` to that of the product of those
    /// before it, and returns the `k`-th's addition.
    #[inline(always)]
    fn step(&mut self, k: usize, inverse: &mut [u64; 4]) -> T {
        self.dx_inverse[0] = *inverse;
        if let Some(before) = k.checked_sub(1) {
            mul_assign(&mut self.dx_inverse[0], &self.slots[before].product);
            mul_assign(inverse, &self.slots[k].dx);
        }
        self.slots[k].addition
    }
}

/// Additions of points into points of the same index, in one batch ([`Pointwise::add`]).
#[cfg(not(zkvm = "zisk"))]
struct Pointwise {
    /// The indices of the waiting additions.
    inverses: Inverses<usize>,
}

#[cfg(not(zkvm = "zisk"))]
impl Pointwise {
    /// `targets[s] += addends[s]` for each `s` below the length of `addends`, for points of the
    /// curve, `None` the point at infinity. The additions of finite points with different
    /// x-coordinates are made together, with one advised inverse; the others at once.
    fn add(
        &mut self,
        targets: &mut [Option<Point>],
        addends: &[Option<Point>],
        advisor: &dyn Advisor,
    ) {
        for (s, (target, q)) in targets.iter_mut().zip(addends).enumerate() {
            let Some(q) = q else { continue };
            match target {
                None => *target = Some(*q),
                Some(t) if t.x == q.x => {
                    let sum = t.add(q, advisor);
                    *target = (!sum.is_infinity()).then_some(sum);
                }
                Some(t) => self.inverses.push(sub_mod(q.x.limbs(), t.x.limbs(), P), s),
            }
        }
        let inverses = &mut self.inverses;
        let Some((len, mut inverse)) = inverses.start(advisor) else { return };
        for k in (0..len).rev() {
            let s = inverses.step(k, &mut inverse);
            // Both are finite where an addition waits.
            if let (Some(t), Some(q)) = (&mut targets[s], &addends[s]) {
                chord(t, q, false, &inverses.dx_inverse, &mut inverses.slope);
            }
        }
    }
}

/// `*b += q`, or `*b -= q` if `negate`, for points with different x-coordinates, given the inverse
/// of `q.x - b.x`: the chord through them. For `-q` the slope is computed negated, as
/// `(q.y + b.y) / dx`, which leaves `x` as it is and turns `slope·(b.x - x)` into `slope·(x - b.x)`.
#[cfg(not(zkvm = "zisk"))]
#[inline(always)]
fn chord(b: &mut Point, q: &Point, negate: bool, dx_inverse: &Multiplier, slope: &mut Multiplier) {
    let (bx, by) = (*b.x.limbs(), *b.y.limbs());
    let (qx, qy) = (q.x.limbs(), q.y.limbs());
    slope[0] = if negate { add_mod(qy, &by, P) } else { sub_mod(qy, &by, P) };
    mul_assign(&mut slope[0], dx_inverse);
    let mut square = slope[0];
    mul_assign(&mut square, slope);
    let x = sub_mod(&sub_mod(&square, &bx, P), qx, P);
    let mut run = if negate { sub_mod(&x, &bx, P) } else { sub_mod(&bx, &x, P) };
    mul_assign(&mut run, slope);
    *b.y.limbs_mut() = sub_mod(&run, &by, P);
    *b.x.limbs_mut() = x;
}

/// `*x = x·y mod p`, for canonical limbs: SP1's precompile in place there, Fr's multiplication
/// elsewhere.
#[cfg(not(zkvm = "zisk"))]
#[inline(always)]
fn mul_assign(x: &mut [u64; 4], y: &Multiplier) {
    #[cfg(zkvm = "sp1")]
    crate::sp1::mul_mod_in_place(x, y);
    #[cfg(not(zkvm = "sp1"))]
    {
        let canonical = |v: &[u64; 4]| Fr::from_canonical_limbs(*v).unwrap_or(Fr::ZERO);
        *x = (canonical(x) * canonical(&y[0])).to_canonical_limbs();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advice::InPlace;
    use crate::msm::msm;
    use crate::{Fq, G1};
    use core::fmt::Debug;

    /// `k` times the generator of Grumpkin.
    fn grumpkin(k: u64) -> Point {
        msm(&[Point::GENERATOR], &[Fq::from_u64(k)], &InPlace)
    }

    /// `k` times the generator of G1.
    fn g1(k: u64) -> G1 {
        crate::g1::tests::multiple(k)
    }

    /// `k` times the generator, negated for a negative `k`.
    fn signed_multiple<P: MsmPoint>(multiple: fn(u64) -> P, k: i64) -> P {
        let point = multiple(k.unsigned_abs());
        if k < 0 { point.neg() } else { point }
    }

    fn special_cases<P: BucketPoint + Debug>(multiple: fn(u64) -> P) {
        let g = multiple(1);
        let p = multiple(7);
        let q = multiple(11);
        let mut buckets = Buckets::new(3, InPlace);
        // Bucket 0: p + q - q + q.
        buckets.add(0, &p, false);
        buckets.add(0, &q, false);
        buckets.add(0, &q, true);
        buckets.add(0, &q, false);
        // Bucket 1: -g, then g, its opposite (the bucket is empty again), then g twice (the
        // second is equal to the bucket, which doubles), then p: a sum of 2g + p.
        buckets.add(1, &g, true);
        buckets.add(1, &g, false);
        buckets.add(1, &g, false);
        buckets.add(1, &g, false);
        buckets.add(1, &p, false);
        // Bucket 2: g twice (it doubles).
        buckets.add(2, &g, false);
        buckets.add(2, &g, false);
        // 1·(p + q) + 2·(2g + p) + 3·2g.
        assert_eq!(buckets.weighted_sum(), multiple(18 + 2 * 9 + 3 * 2));
    }

    #[test]
    fn weighted_sums_of_points_and_special_cases() {
        special_cases(grumpkin);
        special_cases(g1);
    }

    fn through_a_doubling_to_the_identity<P: BucketPoint + Debug>(multiple: fn(u64) -> P) {
        let (a, b, c) = (multiple(5), multiple(7), multiple(12));
        let d = multiple(24).neg();
        let mut buckets = Buckets::new(1, InPlace);
        // 5 + 7 = 12, then 12 + 12 = 24 (a doubling), then 24 - 24.
        buckets.add(0, &a, false);
        buckets.add(0, &b, false);
        buckets.add(0, &c, false);
        buckets.add(0, &d, false);
        assert_eq!(buckets.weighted_sum(), P::IDENTITY);
    }

    #[test]
    fn additions_through_a_doubling_to_the_identity() {
        through_a_doubling_to_the_identity(grumpkin);
        through_a_doubling_to_the_identity(g1);
    }

    fn repeated_buckets<P: BucketPoint + Debug>(multiple: fn(u64) -> P) {
        // Additions into four buckets, so that batches end on a bucket already in them.
        let points: Vec<P> = (1..=40).map(|k| multiple(k * k + 3)).collect();
        let g = multiple(1);
        let mut buckets = Buckets::new(4, InPlace);
        let mut expected = 0i64;
        for (k, p) in points.iter().enumerate() {
            let (index, negate) = ((k * 7) % 4, k % 3 == 0);
            buckets.add(index, p, negate);
            let weight = index as i64 + 1;
            let value = (k as i64 + 1) * (k as i64 + 1) + 3;
            expected += if negate { -weight * value } else { weight * value };
        }
        buckets.add(3, &g, false);
        buckets.add(2, &g, true);
        expected += 4 - 3;
        assert_eq!(buckets.weighted_sum(), signed_multiple(multiple, expected));
    }

    #[test]
    fn batches_with_repeated_buckets() {
        repeated_buckets(grumpkin);
        repeated_buckets(g1);
    }

    fn pairs<P: BucketPoint + Debug>(multiple: fn(u64) -> P) {
        // Pairs into empty, filled, equal and opposite buckets, and twice into the same bucket.
        let points: Vec<P> = (1..=6).map(multiple).collect();
        let mut buckets = Buckets::new(3, InPlace);
        buckets.add_two(0, &points[0], false, 1, &points[1], false); // both empty
        buckets.add_two(0, &points[2], false, 1, &points[1], false); // 1 + 3, 2 + 2
        buckets.add_two(0, &points[3], true, 2, &points[4], false); // 4 - 4, 5 into empty
        buckets.add_two(2, &points[5], false, 2, &points[0], true); // 5 + 6 - 1
        // 1·0 + 2·4 + 3·10.
        assert_eq!(buckets.weighted_sum(), multiple(2 * 4 + 3 * 10));
    }

    #[test]
    fn pairs_of_additions() {
        pairs(grumpkin);
        pairs(g1);
    }

    fn several_rows<P: BucketPoint + Debug>(multiple: fn(u64) -> P) {
        // Three rows of 256 buckets and a partial one, the top. Bucket b holds (b + 2)·G, except
        // bucket 2·256 + 1, which holds the opposite of bucket 3·256 + 1, so that their column's
        // running sum is the identity after it.
        let row = 256;
        let count = 3 * row + 5;
        let cancelling = 2 * row + 1;
        let values: Vec<i64> = (0..count as i64)
            .map(|b| if b == cancelling as i64 { -(3 * row as i64 + 3) } else { b + 2 })
            .collect();
        let points: Vec<P> = values.iter().map(|v| signed_multiple(multiple, *v)).collect();
        let mut buckets = Buckets::new(count, InPlace);
        for (b, p) in points.iter().enumerate() {
            buckets.add(b, p, false);
        }
        let expected: i64 = values.iter().enumerate().map(|(b, v)| (b as i64 + 1) * v).sum();
        assert!(expected > 0);
        assert_eq!(buckets.weighted_sum(), multiple(expected as u64));
    }

    #[test]
    fn weighted_sums_over_several_rows() {
        assert_eq!(ROW, 256);
        several_rows(grumpkin);
        several_rows(g1);
    }

    fn empty<P: BucketPoint + Debug>(multiple: fn(u64) -> P) {
        let p = multiple(3);
        let mut buckets: Buckets<'_, P, _> = Buckets::new(5, InPlace);
        assert_eq!(buckets.weighted_sum(), P::IDENTITY);
        // The weighted sum empties the buckets, which then start again.
        buckets.add(4, &p, false);
        assert_eq!(buckets.weighted_sum(), multiple(15));
        assert_eq!(buckets.weighted_sum(), P::IDENTITY);
    }

    #[test]
    fn empty_buckets_sum_to_the_identity() {
        empty(grumpkin);
        empty(g1);
    }

    #[test]
    fn limb_arithmetic_matches_the_field() {
        let values = [
            Fr::ZERO,
            Fr::ONE,
            -Fr::ONE,
            Fr::from_u64(u64::MAX),
            Fr::from_be_bytes_reduce(&[0xa5; 32]),
            Fr::from_be_bytes_reduce(&[0x5a; 64]),
        ];
        for a in values {
            for b in values {
                let (x, y) = (a.limbs(), b.limbs());
                assert_eq!(sub_mod(x, y, P), (a - b).to_canonical_limbs());
                assert_eq!(add_mod(x, y, P), (a + b).to_canonical_limbs());
                let mut product = *x;
                mul_assign(&mut product, &[*y, Fr::MODULUS_LIMBS]);
                assert_eq!(product, (a * b).to_canonical_limbs());
            }
        }
    }
}
