//! Values computed outside the proof and checked inside it.
//!
//! A zkVM proves every instruction its guest executes, but some values are much cheaper to check
//! than to compute. A BN254 field inverse takes tens of thousands of RISC-V instructions to compute
//! and one multiplication to check. [`advise`] (or the [`advice!`](crate::advice!) macro) obtains
//! such a value from an [`Advisor`] and returns it only once a check accepts it. A value that fails
//! the check or does not decode stops the program: in a zkVM, no valid proof of that execution
//! exists. The check must therefore accept only the right value.
//!
//! Each value comes with a [`Request`] that says what it is, and with the computation that
//! produces it. The advisor decides how the value is obtained, and the program chooses the advisor:
//! - [`InPlace`] runs the computation in place, for native builds and tests;
//! - on SP1 the computation runs in SP1's unconstrained mode, whose execution is not proven, and
//!   the value returns through SP1's hint stream (see the SP1 program in `sp1/program`);
//! - ZisK cannot run arbitrary code outside the proof, but its emulator computes some values
//!   natively when the guest asks (free calls), among them modular inverses; its advisor serves
//!   the requests it recognizes that way (see the ZisK program in `zisk/program`).
//!
//! Some values are numerous enough that the host computes them all before the run instead, by
//! running the same code natively ([`SlopeRecorder`], or [`BatchedSlopeRecorder`], which makes the
//! same list faster), and the guest reads them from its input ([`SlopeTape`]): the slopes of the
//! IPA's bucket additions ([`Advisor::negated_slope`]).
//!
//! The crates of the simulator stay free of zkVM dependencies: the advisor is a trait object passed
//! down from the program.

use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use crate::{Fr, Point};

/// What an advised value is, for advisors that compute the values they recognize with routines of
/// their own instead of running the program's computation.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Request<'a> {
    /// The inverse of `value` modulo `modulus`, both as little-endian 64-bit limbs, where `value`
    /// is not zero modulo `modulus`. It is encoded as its four limbs, each as 8 little-endian
    /// bytes.
    InverseMod { value: &'a [u64; 4], modulus: &'a [u64; 4] },
}

/// Where advised values are computed.
pub trait Advisor {
    /// Fills `out` with the encoding of the value `request` describes. `compute` writes the honest
    /// encoding into its argument; the advisor may run it anywhere, compute the value some other
    /// way, or obtain the bytes from elsewhere. The caller checks whatever ends up in `out`.
    fn advise(&self, request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8]));

    /// The inverse of `value` modulo `modulus`, both as little-endian 64-bit limbs, unchecked: the
    /// caller must check it and reject a wrong value, as [`advise`] does. `compute` gives the
    /// honest inverse.
    ///
    /// By default it is [`Request::InverseMod`] through [`Advisor::advise`]. An advisor that
    /// computes inverses natively answers here directly, without `advise`'s buffers and encoding.
    fn inverse_mod(
        &self,
        value: &[u64; 4],
        modulus: &[u64; 4],
        compute: &mut dyn FnMut() -> [u64; 4],
    ) -> [u64; 4] {
        let mut bytes = [0u8; 32];
        self.advise(Request::InverseMod { value, modulus }, &mut bytes, &mut |out| {
            for (chunk, limb) in out.chunks_exact_mut(8).zip(compute()) {
                chunk.copy_from_slice(&limb.to_le_bytes());
            }
        });
        let mut limbs = [0u64; 4];
        for (limb, chunk) in limbs.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *limb = u64::from_le_bytes(*chunk);
        }
        limbs
    }

    /// Whether this advisor gives the slopes of Grumpkin's bucket additions
    /// ([`Advisor::negated_slope`]), so that the bucket method takes them instead of inverses
    /// (`crate::buckets::SlopeAdder`).
    fn gives_slopes(&self) -> bool {
        false
    }

    /// `(b.y - (±q.y)) / (q.x - b.x)`, the negated slope of the chord from `b` to `q`, or to `-q`
    /// if `negate`, for finite points of Grumpkin with different x-coordinates, as canonical
    /// limbs, unchecked: the caller must check it. By default from the advised inverse of
    /// `q.x - b.x`.
    fn negated_slope(&self, b: &Point, q: &Point, negate: bool) -> [u64; 4] {
        let qy = if negate { -q.y } else { q.y };
        let inverse = Fr::advised_inverse((q.x - b.x).limbs(), self);
        let inverse = Fr::from_canonical_limbs(inverse).unwrap_or(Fr::ZERO);
        ((b.y - qy) * inverse).to_canonical_limbs()
    }

    /// Where the host records the slopes it gives, if this advisor makes the list as
    /// [`BatchedSlopeRecorder`] does: the bucket method then records its additions' slopes in
    /// the log itself, in batches, instead of asking for each one through
    /// [`Advisor::negated_slope`] (`crate::buckets::RecordingAdder`). Not in the zkVMs.
    #[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
    fn slope_log(&self) -> Option<&SlopeLog> {
        None
    }
}

/// An advisor by reference, so that code generic over its advisor takes either one or a reference
/// to one, `&dyn Advisor` included.
impl<T: Advisor + ?Sized> Advisor for &T {
    fn advise(&self, request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        (**self).advise(request, out, compute);
    }

    #[inline(always)]
    fn inverse_mod(
        &self,
        value: &[u64; 4],
        modulus: &[u64; 4],
        compute: &mut dyn FnMut() -> [u64; 4],
    ) -> [u64; 4] {
        (**self).inverse_mod(value, modulus, compute)
    }

    fn gives_slopes(&self) -> bool {
        (**self).gives_slopes()
    }

    #[inline(always)]
    fn negated_slope(&self, b: &Point, q: &Point, negate: bool) -> [u64; 4] {
        (**self).negated_slope(b, q, negate)
    }

    #[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
    #[inline(always)]
    fn slope_log(&self) -> Option<&SlopeLog> {
        (**self).slope_log()
    }
}

/// Runs every computation in place.
#[derive(Clone, Copy, Debug, Default)]
pub struct InPlace;

impl Advisor for InPlace {
    fn advise(&self, _request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        compute(out);
    }
}

/// An advisor that answers as `inner` does and gives slopes, keeping each, in order: a native
/// run of the code a guest then runs with [`SlopeTape`], which then asks for the same slopes in
/// the same order.
pub struct SlopeRecorder<A> {
    inner: A,
    slopes: RefCell<Vec<[u64; 4]>>,
}

impl<A> SlopeRecorder<A> {
    pub fn new(inner: A) -> SlopeRecorder<A> {
        SlopeRecorder { inner, slopes: RefCell::new(Vec::new()) }
    }

    /// The slopes given, in order.
    pub fn into_slopes(self) -> Vec<[u64; 4]> {
        self.slopes.into_inner()
    }
}

impl<A: Advisor> Advisor for SlopeRecorder<A> {
    fn advise(&self, request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        self.inner.advise(request, out, compute);
    }

    fn inverse_mod(
        &self,
        value: &[u64; 4],
        modulus: &[u64; 4],
        compute: &mut dyn FnMut() -> [u64; 4],
    ) -> [u64; 4] {
        self.inner.inverse_mod(value, modulus, compute)
    }

    fn gives_slopes(&self) -> bool {
        true
    }

    fn negated_slope(&self, b: &Point, q: &Point, negate: bool) -> [u64; 4] {
        let slope = self.inner.negated_slope(b, q, negate);
        self.slopes.borrow_mut().push(slope);
        slope
    }
}

/// The slopes a [`BatchedSlopeRecorder`] has recorded, in the order the guest asks for them. A
/// slot can be reserved before its slope is known, so that additions made together, in another
/// order than the guest makes them, still record each slope at its place.
#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
#[derive(Debug, Default)]
pub struct SlopeLog {
    slopes: RefCell<Vec<[u64; 4]>>,
}

#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
impl SlopeLog {
    /// Appends `slope`.
    pub fn push(&self, slope: [u64; 4]) {
        self.slopes.borrow_mut().push(slope);
    }

    /// Appends a slot for a slope to set later ([`SlopeLog::set`]), and returns its place.
    pub fn reserve(&self) -> usize {
        let mut slopes = self.slopes.borrow_mut();
        slopes.push([0; 4]);
        slopes.len() - 1
    }

    /// Sets the slope of the slot `place`, which [`SlopeLog::reserve`] returned.
    pub fn set(&self, place: usize, slope: [u64; 4]) {
        self.slopes.borrow_mut()[place] = slope;
    }
}

/// An advisor that answers as `inner` does and gives slopes, like [`SlopeRecorder`], and records
/// the same list, but makes the bucket method record it ([`Advisor::slope_log`]): its additions
/// then share their inverses in batches instead of each taking one. Only the host has it.
#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
pub struct BatchedSlopeRecorder<A> {
    inner: A,
    log: SlopeLog,
}

#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
impl<A> BatchedSlopeRecorder<A> {
    pub fn new(inner: A) -> BatchedSlopeRecorder<A> {
        BatchedSlopeRecorder { inner, log: SlopeLog::default() }
    }

    /// The slopes recorded, in order.
    pub fn into_slopes(self) -> Vec<[u64; 4]> {
        self.log.slopes.into_inner()
    }
}

#[cfg(not(any(zkvm = "zisk", zkvm = "sp1")))]
impl<A: Advisor> Advisor for BatchedSlopeRecorder<A> {
    fn advise(&self, request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        self.inner.advise(request, out, compute);
    }

    fn inverse_mod(
        &self,
        value: &[u64; 4],
        modulus: &[u64; 4],
        compute: &mut dyn FnMut() -> [u64; 4],
    ) -> [u64; 4] {
        self.inner.inverse_mod(value, modulus, compute)
    }

    fn gives_slopes(&self) -> bool {
        true
    }

    /// The slope of an addition made on its own, recorded after the slopes before it.
    fn negated_slope(&self, b: &Point, q: &Point, negate: bool) -> [u64; 4] {
        let slope = self.inner.negated_slope(b, q, negate);
        self.log.push(slope);
        slope
    }

    fn slope_log(&self) -> Option<&SlopeLog> {
        Some(&self.log)
    }
}

/// An advisor that answers as `inner` does, but gives the slopes of a list made ahead
/// ([`SlopeRecorder`]), in order.
///
/// # Panics
///
/// If asked for more slopes than the list holds.
pub struct SlopeTape<'s, A> {
    inner: A,
    slopes: &'s [[u64; 4]],
    next: Cell<usize>,
}

impl<'s, A> SlopeTape<'s, A> {
    pub fn new(inner: A, slopes: &'s [[u64; 4]]) -> SlopeTape<'s, A> {
        SlopeTape { inner, slopes, next: Cell::new(0) }
    }

    /// Whether every slope of the list has been given.
    pub fn is_exhausted(&self) -> bool {
        self.next.get() == self.slopes.len()
    }
}

impl<A: Advisor> Advisor for SlopeTape<'_, A> {
    fn advise(&self, request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        self.inner.advise(request, out, compute);
    }

    #[inline(always)]
    fn inverse_mod(
        &self,
        value: &[u64; 4],
        modulus: &[u64; 4],
        compute: &mut dyn FnMut() -> [u64; 4],
    ) -> [u64; 4] {
        self.inner.inverse_mod(value, modulus, compute)
    }

    fn gives_slopes(&self) -> bool {
        true
    }

    #[inline(always)]
    fn negated_slope(&self, _b: &Point, _q: &Point, _negate: bool) -> [u64; 4] {
        let k = self.next.get();
        self.next.set(k + 1);
        match self.slopes.get(k) {
            Some(slope) => *slope,
            None => panic!("the input's slopes ran out"),
        }
    }
}

/// The largest encoding of an advised value.
pub const MAX_ADVICE_BYTES: usize = 64;

/// A value that can be advised: it has a fixed-size encoding, and decoding rejects bytes that do
/// not encode a valid value.
pub trait Advice: Sized {
    /// The size of the encoding, at most [`MAX_ADVICE_BYTES`].
    const BYTES: usize;
    /// Writes the encoding into `out`, which is [`Advice::BYTES`] long.
    fn encode(&self, out: &mut [u8]);
    /// `None` if `bytes` is not the encoding of a valid value.
    fn decode(bytes: &[u8]) -> Option<Self>;
}

/// Obtains the value `request` describes from `advisor`, which may run `compute` to produce it, and
/// returns it once `check` accepts it.
///
/// # Panics
///
/// If the advised bytes do not decode or the value fails `check`. That only happens when the
/// advisor returns something other than what `compute` produces, which in a zkVM means a dishonest
/// prover: stopping the program leaves no valid proof.
pub fn advise<T: Advice>(
    advisor: &dyn Advisor,
    request: Request<'_>,
    compute: impl FnOnce() -> T,
    check: impl FnOnce(&T) -> bool,
) -> T {
    let mut buffer = [0u8; MAX_ADVICE_BYTES];
    let Some(out) = buffer.get_mut(..T::BYTES) else {
        panic!("advice encodings are at most {MAX_ADVICE_BYTES} bytes")
    };
    let mut compute = Some(compute);
    advisor.advise(request, out, &mut |out| {
        if let Some(compute) = compute.take() {
            compute().encode(out);
        }
    });
    match T::decode(out) {
        Some(value) if check(&value) => value,
        _ => panic!("advice rejected"),
    }
}

/// Obtains a value from an [`Advisor`] and returns it once a check accepts it (see [`advise`]):
///
/// ```
/// # use aztec_crypto::{Fr, advice, advice::{InPlace, Request}};
/// let x = Fr::from_u64(3);
/// let limbs = x.to_canonical_limbs();
/// let inverse = advice!(&InPlace,
///                       request: Request::InverseMod { value: &limbs, modulus: &Fr::MODULUS_LIMBS },
///                       compute: x.inverse().unwrap_or(Fr::ZERO),
///                       check: |inverse| *inverse * x == Fr::ONE);
/// assert_eq!(inverse * x, Fr::ONE);
/// ```
#[macro_export]
macro_rules! advice {
    ($advisor:expr, request: $request:expr, compute: $compute:expr,
     check: |$value:ident| $check:expr $(,)?) => {
        $crate::advice::advise($advisor, $request, || $compute, |$value| $check)
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fr;

    /// Returns fixed bytes instead of running the computation, as a dishonest prover could.
    struct Fixed([u8; 32]);

    impl Advisor for Fixed {
        fn advise(
            &self,
            _request: Request<'_>,
            out: &mut [u8],
            _compute: &mut dyn FnMut(&mut [u8]),
        ) {
            out.copy_from_slice(&self.0);
        }
    }

    fn encoding(v: Fr) -> [u8; 32] {
        let mut bytes = [0u8; 32];
        v.encode(&mut bytes);
        bytes
    }

    /// The request for the inverse of `x`.
    fn inverse_of(x: &[u64; 4]) -> Request<'_> {
        Request::InverseMod { value: x, modulus: &Fr::MODULUS_LIMBS }
    }

    #[test]
    fn in_place_runs_the_computation() {
        let x = Fr::from_u64(5);
        let limbs = x.to_canonical_limbs();
        let inverse = advice!(&InPlace, request: inverse_of(&limbs),
                              compute: x.inverse().unwrap_or(Fr::ZERO),
                              check: |inverse| *inverse * x == Fr::ONE);
        assert_eq!(inverse * x, Fr::ONE);
    }

    #[test]
    fn a_correct_advised_value_is_accepted() {
        let x = Fr::from_u64(5);
        let right = x.inverse().unwrap_or(Fr::ZERO);
        let advisor = Fixed(encoding(right));
        let limbs = x.to_canonical_limbs();
        assert_eq!(advise(&advisor, inverse_of(&limbs), || Fr::ZERO, |v| *v * x == Fr::ONE), right);
    }

    #[test]
    #[should_panic(expected = "advice rejected")]
    fn a_wrong_value_is_rejected() {
        let x = Fr::from_u64(5);
        let advisor = Fixed(encoding(Fr::from_u64(2)));
        advise(&advisor, inverse_of(&x.to_canonical_limbs()), || Fr::ZERO, |v| *v * x == Fr::ONE);
    }

    #[test]
    #[should_panic(expected = "advice rejected")]
    fn a_non_canonical_encoding_is_rejected() {
        // The modulus itself is not a valid field element.
        let mut bytes = [0u8; 32];
        for (chunk, limb) in bytes.chunks_exact_mut(8).zip(Fr::MODULUS_LIMBS) {
            chunk.copy_from_slice(&limb.to_le_bytes());
        }
        advise(&Fixed(bytes), inverse_of(&[2, 0, 0, 0]), || Fr::ZERO, |_| true);
    }

    #[test]
    fn field_elements_round_trip() {
        for v in [Fr::ZERO, Fr::ONE, -Fr::ONE, Fr::from_u128(u128::MAX)] {
            assert_eq!(Fr::decode(&encoding(v)), Some(v));
        }
        assert_eq!(Fr::decode(&[0u8; 31]), None);
    }
}
