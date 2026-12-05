//! ZisK's precompiles, for ZisK guests built with the `zisk` feature: the 256-bit and 384-bit
//! modular multiply-adds (`ARITH256_MOD`, `ARITH384_MOD`), SHA-256's compression (`SHA256F`),
//! BN254's and BLS12-381's G1 additions and doublings, Keccak-f[1600] (`KECCAKF`) and BLAKE3's
//! seven rounds (`BLAKE3F`). The program links `ziskos`, which provides the
//! syscalls.
#![allow(unsafe_code)]

use core::mem::MaybeUninit;
use core::ptr;

use alloc::boxed::Box;

use crate::bls12_381::G1;
use crate::{Fr, Point};

/// The parameters of `syscall_arith384_mod`, laid out as ziskos's `SyscallArith384ModParams`.
#[repr(C)]
struct Params384 {
    a: *const [u64; 6],
    b: *const [u64; 6],
    c: *const [u64; 6],
    module: *const [u64; 6],
    d: *mut [u64; 6],
}

/// The parameters of `syscall_arith256_mod`, laid out as ziskos's `SyscallArith256ModParams`.
#[repr(C)]
struct Params {
    a: *const [u64; 4],
    b: *const [u64; 4],
    c: *const [u64; 4],
    module: *const [u64; 4],
    d: *mut [u64; 4],
}

impl Params {
    /// The parameters of a call modulo Fr's `p`, for a block kept in memory whose null pointers
    /// are set before each call.
    fn fr(a: *const [u64; 4], b: *const [u64; 4], c: *const [u64; 4], d: *mut [u64; 4]) -> Params {
        Params { a, b, c, module: &FR_MODULUS, d }
    }

    /// The parameters of a call modulo Fr's `p` whose pointers are all set later.
    fn fr_unset() -> Params {
        Params::fr(ptr::null(), ptr::null(), ptr::null(), ptr::null_mut())
    }
}

unsafe extern "C" {
    /// Sets `*d = (*a * *b + *c) mod *module`, all little-endian. `a`, `b` and `c` may be any
    /// 256-bit values; `d` is reduced.
    fn syscall_arith256_mod(params: *mut Params);
    /// Compresses the 64 bytes at `input`, in message order, into the SHA-256 state at `state`,
    /// and adds the state it started from. The state is eight 32-bit words, two to each 64-bit
    /// word, the first in the low half.
    fn syscall_sha256_f(state: *mut [u64; 4], input: *const [u64; 8]);
    /// Sets `*p1 = *p1 + *p2` on BN254's G1, for points with canonical coordinates that are
    /// finite, on the curve, and neither equal nor opposite; the result is canonical.
    fn syscall_bn254_curve_add(p1: *mut [u64; 8], p2: *const [u64; 8]);
    /// Sets `*p = 2 * *p` on BN254's G1, for a finite point on the curve with canonical coordinates.
    fn syscall_bn254_curve_dbl(p: *mut [u64; 8]);
    /// Applies Keccak-f[1600] to the 25 lanes at `state`, lane `(x, y)` at index `x + 5 * y`.
    fn syscall_keccak_f(state: *mut [u64; 25]);
    /// Runs BLAKE3's seven rounds on the 16-word state at `state` (`v`, two 32-bit words to each
    /// 64-bit word, the first in the low half) with the 16-word message block at `input`.
    fn syscall_blake3f(state: *mut [u64; 8], input: *const [u64; 8]);
    /// Sets `*d = (*a * *b + *c) mod *module`, all little-endian 384-bit values; `d` is reduced.
    fn syscall_arith384_mod(params: *mut Params384);
    /// Sets `*p1 = *p1 + *p2` on BLS12-381's G1, each point as `x` then `y` in six little-endian
    /// limbs each, for finite points on the curve with canonical coordinates that are neither equal
    /// nor opposite; the result is canonical.
    fn syscall_bls12_381_curve_add(p1: *mut [u64; 12], p2: *const [u64; 12]);
    /// Sets `*p = 2 * *p` on BLS12-381's G1, for a finite point on the curve with canonical
    /// coordinates.
    fn syscall_bls12_381_curve_dbl(p: *mut [u64; 12]);
}

/// `a * b mod m` for 384-bit values. ZisK constrains the result to be below `m`.
pub(crate) fn mul_mod_384(a: &[u64; 6], b: &[u64; 6], m: &[u64; 6]) -> [u64; 6] {
    let mut d = MaybeUninit::<[u64; 6]>::uninit();
    let mut params = Params384 { a, b, c: &[0; 6], module: m, d: d.as_mut_ptr() };
    // SAFETY: every pointer of `params` is valid and aligned to 8 bytes for the 48 bytes the
    // syscall reads or, for `d`, writes.
    unsafe { syscall_arith384_mod(&mut params) };
    // SAFETY: the syscall wrote all of `d`.
    unsafe { d.assume_init() }
}

/// `*p = *p + *q` on BLS12-381's G1, in place: finite points on the curve, neither equal nor
/// opposite.
pub(crate) fn bls12_381_add(p: &mut G1, q: &G1) {
    // SAFETY: `G1` is `repr(C)` of two `Fp`, each `repr(transparent)` over `[u64; 6]`, so a point
    // is laid out as the syscall's `x` then `y`, six little-endian limbs each, aligned to 8 bytes;
    // the syscall writes canonical coordinates, as `Fp` requires; the caller meets its conditions
    // on the points.
    unsafe { syscall_bls12_381_curve_add(ptr::from_mut(p).cast(), ptr::from_ref(q).cast()) };
}

/// `*p = 2 * *p` on BLS12-381's G1, in place, for a finite point on the curve.
pub(crate) fn bls12_381_double(p: &mut G1) {
    // SAFETY: as in `bls12_381_add`.
    unsafe { syscall_bls12_381_curve_dbl(ptr::from_mut(p).cast()) };
}

/// BLAKE3's seven rounds on `v` with message block `m`, in place.
pub(crate) fn blake3_f(v: &mut [u32; 16], m: &[u32; 16]) {
    let mut state = [0u64; 8];
    let mut input = [0u64; 8];
    for i in 0..8 {
        state[i] = u64::from(v[2 * i]) | (u64::from(v[2 * i + 1]) << 32);
        input[i] = u64::from(m[2 * i]) | (u64::from(m[2 * i + 1]) << 32);
    }
    // SAFETY: both pointers are valid and aligned to 8 bytes for the 64 bytes the syscall reads,
    // and `state` for the 64 bytes it writes.
    unsafe { syscall_blake3f(&mut state, &input) };
    for i in 0..8 {
        v[2 * i] = state[i] as u32;
        v[2 * i + 1] = (state[i] >> 32) as u32;
    }
}

/// Keccak-f[1600] in place.
pub(crate) fn keccakf1600(state: &mut [u64; 25]) {
    // SAFETY: the pointer is valid and aligned to 8 bytes for the 200 bytes the syscall reads and
    // writes.
    unsafe { syscall_keccak_f(state) };
}

/// `*p = *p + *q` on BN254's G1, in place: finite points on the curve, neither equal nor opposite.
pub(crate) fn bn254_add(p: &mut crate::G1, q: &crate::G1) {
    // SAFETY: `G1` is `repr(C)` of two `Fq`, each `repr(transparent)` over `[u64; 4]`, so a point
    // is laid out as the syscall's `x` then `y`, four little-endian limbs each, aligned to 8 bytes;
    // the syscall writes canonical coordinates, as `Fq` requires; the caller meets its conditions
    // on the points.
    unsafe { syscall_bn254_curve_add(ptr::from_mut(p).cast(), ptr::from_ref(q).cast()) };
}

/// `*p = 2 * *p` on BN254's G1, in place, for a finite point on the curve.
pub(crate) fn bn254_double(p: &mut crate::G1) {
    // SAFETY: as in `bn254_add`.
    unsafe { syscall_bn254_curve_dbl(ptr::from_mut(p).cast()) };
}

/// ZisK's precompile modulo one value, with its parameters kept in memory between calls: a call
/// writes the pointers to its operands, which the precompile reads where they are, and to its
/// result, which the precompile writes in place.
pub(crate) struct Arith256Mod {
    params: Params,
}

impl Arith256Mod {
    pub(crate) fn new(module: &'static [u64; 4]) -> Arith256Mod {
        Arith256Mod {
            params: Params {
                a: ptr::null(),
                b: ptr::null(),
                c: ptr::null(),
                module,
                d: ptr::null_mut(),
            },
        }
    }

    /// `d = (a * b + c) mod module`, for any 256-bit `a`, `b` and `c`. ZisK constrains the result
    /// to be below the modulus. `d` is borrowed exclusively, so it is none of the inputs.
    #[inline(always)]
    pub(crate) fn mul_add(&mut self, a: &[u64; 4], b: &[u64; 4], c: &[u64; 4], d: &mut [u64; 4]) {
        self.params.a = a;
        self.params.b = b;
        self.params.c = c;
        self.params.d = d;
        // SAFETY: every pointer of the parameters is valid and aligned to 8 bytes for the 32 bytes
        // the syscall reads or, for `d`, writes, and the modulus is not zero.
        unsafe { syscall_arith256_mod(&mut self.params) };
    }
}

/// The constants of [`BucketAdd`]'s calls, where the precompile reads them.
static FR_MODULUS: [u64; 4] = Fr::MODULUS_LIMBS;
static ZERO: [u64; 4] = [0; 4];
static ONE: [u64; 4] = [1, 0, 0, 0];
/// `p - 1` and `p - 2` modulo Fr's `p`: a product by them negates, or negates and doubles.
static MINUS_ONE: [u64; 4] =
    [Fr::MODULUS_LIMBS[0] - 1, Fr::MODULUS_LIMBS[1], Fr::MODULUS_LIMBS[2], Fr::MODULUS_LIMBS[3]];
static MINUS_TWO: [u64; 4] =
    [Fr::MODULUS_LIMBS[0] - 2, Fr::MODULUS_LIMBS[1], Fr::MODULUS_LIMBS[2], Fr::MODULUS_LIMBS[3]];

/// The temporaries of [`BucketAdd`] and the parameters of each of its calls.
#[repr(C)]
struct BucketScratch {
    dx: [u64; 4],
    inverse: [u64; 4],
    check: [u64; 4],
    y_difference: [u64; 4],
    minus_slope: [u64; 4],
    sum: [u64; 4],
    run: [u64; 4],
    minus_qy: [u64; 4],
    dx2: [u64; 4],
    product: [u64; 4],
    product_inverse: [u64; 4],
    dx_call: Params,
    check_call: Params,
    y_difference_call: Params,
    slope_call: Params,
    sum_call: Params,
    x_call: Params,
    run_call: Params,
    minus_qy_call: Params,
    y_call: Params,
    dx2_call: Params,
    product_call: Params,
    product_check_call: Params,
    inverse1_call: Params,
    inverse2_call: Params,
    sum2_call: Params,
}

/// The addition of a point into a Grumpkin bucket (`crate::buckets`) as ZisK's multiply-adds
/// modulo Fr's `p`. Each call has its own parameters, kept in memory with the temporaries, so that
/// a call writes only the pointers to the points it reads or writes: the constants' and the
/// temporaries' are written once, here.
pub(crate) struct BucketAdd(Box<BucketScratch>);

impl BucketAdd {
    pub(crate) fn new() -> BucketAdd {
        let (null, null_mut) = (ptr::null(), ptr::null_mut());
        let mut scratch = Box::new(BucketScratch {
            dx: [0; 4],
            inverse: [0; 4],
            check: [0; 4],
            y_difference: [0; 4],
            minus_slope: [0; 4],
            sum: [0; 4],
            run: [0; 4],
            minus_qy: [0; 4],
            dx2: [0; 4],
            product: [0; 4],
            product_inverse: [0; 4],
            dx_call: Params::fr_unset(),
            check_call: Params::fr_unset(),
            y_difference_call: Params::fr_unset(),
            slope_call: Params::fr_unset(),
            sum_call: Params::fr_unset(),
            x_call: Params::fr_unset(),
            run_call: Params::fr_unset(),
            minus_qy_call: Params::fr_unset(),
            y_call: Params::fr_unset(),
            dx2_call: Params::fr_unset(),
            product_call: Params::fr_unset(),
            product_check_call: Params::fr_unset(),
            inverse1_call: Params::fr_unset(),
            inverse2_call: Params::fr_unset(),
            sum2_call: Params::fr_unset(),
        });
        let s = &raw mut *scratch;
        // SAFETY: `s` points to the boxed scratch, which does not move while the box lives; only
        // the addresses of its fields are taken.
        unsafe {
            (*s).dx_call = Params::fr(null, &MINUS_ONE, null, &raw mut (*s).dx);
            (*s).check_call = Params::fr(
                &raw const (*s).inverse,
                &raw const (*s).dx,
                &MINUS_ONE,
                &raw mut (*s).check,
            );
            (*s).y_difference_call = Params::fr(null, null, null, &raw mut (*s).y_difference);
            (*s).slope_call = Params::fr(
                &raw const (*s).y_difference,
                &raw const (*s).inverse,
                &ZERO,
                &raw mut (*s).minus_slope,
            );
            (*s).sum_call = Params::fr(null, &MINUS_TWO, &raw const (*s).dx, &raw mut (*s).sum);
            (*s).x_call = Params::fr(
                &raw const (*s).minus_slope,
                &raw const (*s).minus_slope,
                &raw const (*s).sum,
                null_mut,
            );
            (*s).run_call = Params::fr(null, &MINUS_ONE, null, &raw mut (*s).run);
            (*s).minus_qy_call = Params::fr(null, &MINUS_ONE, &ZERO, &raw mut (*s).minus_qy);
            (*s).y_call =
                Params::fr(&raw const (*s).minus_slope, &raw const (*s).run, null, null_mut);
            // Two additions with one inverse: of `dx·dx2`, checked, then each difference's.
            (*s).dx2_call = Params::fr(null, &MINUS_ONE, null, &raw mut (*s).dx2);
            (*s).product_call =
                Params::fr(&raw const (*s).dx, &raw const (*s).dx2, &ZERO, &raw mut (*s).product);
            (*s).product_check_call = Params::fr(
                &raw const (*s).product_inverse,
                &raw const (*s).product,
                &MINUS_ONE,
                &raw mut (*s).check,
            );
            (*s).inverse1_call = Params::fr(
                &raw const (*s).product_inverse,
                &raw const (*s).dx2,
                &ZERO,
                &raw mut (*s).inverse,
            );
            (*s).inverse2_call = Params::fr(
                &raw const (*s).product_inverse,
                &raw const (*s).dx,
                &ZERO,
                &raw mut (*s).inverse,
            );
            (*s).sum2_call = Params::fr(null, &MINUS_TWO, &raw const (*s).dx2, &raw mut (*s).sum);
        }
        BucketAdd(scratch)
    }

    /// `*b += q`, or `*b -= q` if `negate`, for points on the curve with different x-coordinates:
    /// the chord, with the inverse of `q.x - b.x` from `inverse`, checked with one call. If the
    /// check fails, `b` is left as it is and the error tells whether `q.x - b.x` is zero, the one
    /// case where the inverse does not exist.
    #[inline(always)]
    pub(crate) fn add(
        &mut self,
        b: &mut Point,
        q: &Point,
        negate: bool,
        inverse: impl FnOnce(&[u64; 4]) -> [u64; 4],
    ) -> Result<(), bool> {
        let s = &raw mut *self.0;
        // SAFETY: as in `finish`; the calls here read the scratch and the x-coordinates of `b` and
        // `q`, and write the scratch.
        unsafe {
            (*s).dx_call.a = b.x.limbs();
            (*s).dx_call.c = q.x.limbs();
            syscall_arith256_mod(&raw mut (*s).dx_call);
            (*s).inverse = inverse(&(*s).dx);
            syscall_arith256_mod(&raw mut (*s).check_call);
            let [c0, c1, c2, c3] = (*s).check;
            if (c0 | c1 | c2 | c3) != 0 {
                let [d0, d1, d2, d3] = (*s).dx;
                return Err((d0 | d1 | d2 | d3) == 0);
            }
            Self::finish(s, b, q, negate, &raw mut (*s).sum_call);
        }
        Ok(())
    }

    /// `*b1 += ±q1` and `*b2 += ±q2`, as [`BucketAdd::add`] does each, for two different buckets,
    /// with one inverse for both: that of the product of the two x-differences, from `inverse` and
    /// checked with one call, times each difference gives the inverse of the other. If the check
    /// fails, which it does when either difference is zero, the buckets are left as they are and
    /// it returns `false`.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub(crate) fn add_two(
        &mut self,
        b1: &mut Point,
        q1: &Point,
        negate1: bool,
        b2: &mut Point,
        q2: &Point,
        negate2: bool,
        inverse: impl FnOnce(&[u64; 4]) -> [u64; 4],
    ) -> bool {
        let s = &raw mut *self.0;
        // SAFETY: as in `finish`; the calls before it read the scratch and the x-coordinates of
        // the buckets and the points, and write the scratch.
        unsafe {
            (*s).dx_call.a = b1.x.limbs();
            (*s).dx_call.c = q1.x.limbs();
            syscall_arith256_mod(&raw mut (*s).dx_call);
            (*s).dx2_call.a = b2.x.limbs();
            (*s).dx2_call.c = q2.x.limbs();
            syscall_arith256_mod(&raw mut (*s).dx2_call);
            syscall_arith256_mod(&raw mut (*s).product_call);
            (*s).product_inverse = inverse(&(*s).product);
            syscall_arith256_mod(&raw mut (*s).product_check_call);
            let [c0, c1, c2, c3] = (*s).check;
            if (c0 | c1 | c2 | c3) != 0 {
                return false;
            }
            syscall_arith256_mod(&raw mut (*s).inverse1_call);
            Self::finish(s, b1, q1, negate1, &raw mut (*s).sum_call);
            syscall_arith256_mod(&raw mut (*s).inverse2_call);
            Self::finish(s, b2, q2, negate2, &raw mut (*s).sum2_call);
        }
        true
    }

    /// The chord from `b` to `±q` once the scratch's `inverse` holds that of their x-difference,
    /// which `sum_call` reads as its addend: `b` becomes the sum, in place.
    ///
    /// # Safety
    ///
    /// `s` points to this adder's scratch. Every pointer the calls' parameters hold is then valid
    /// and aligned to 8 bytes for the 32 bytes the syscall reads or, for the result, writes: the
    /// scratch's fields, the static constants, and the coordinates of `b` and `q`, which the caller
    /// borrows. No call's result is one of its operands. `b`'s coordinates are written only by the
    /// last calls, after the calls that read the old ones, and they are canonical, as `Fr`
    /// requires.
    #[inline(always)]
    unsafe fn finish(
        s: *mut BucketScratch,
        b: &mut Point,
        q: &Point,
        negate: bool,
        sum_call: *mut Params,
    ) {
        let bx = ptr::from_mut(b.x.limbs_mut());
        let by = ptr::from_mut(b.y.limbs_mut());
        let (qx, qy) = (ptr::from_ref(q.x.limbs()), ptr::from_ref(q.y.limbs()));
        // SAFETY: see the function's.
        unsafe {
            // `b.y - (±q.y)`, whose product with the inverse is the negated slope.
            (*s).y_difference_call.a = qy;
            (*s).y_difference_call.b = if negate { &ONE } else { &MINUS_ONE };
            (*s).y_difference_call.c = by;
            syscall_arith256_mod(&raw mut (*s).y_difference_call);
            syscall_arith256_mod(&raw mut (*s).slope_call);
            // `-b.x - q.x`, as `dx - 2·q.x`; then `x = slope² - b.x - q.x`, in place.
            (*sum_call).a = qx;
            syscall_arith256_mod(sum_call);
            (*s).x_call.d = bx;
            syscall_arith256_mod(&raw mut (*s).x_call);
            // `y = slope·(q.x - x) - (±q.y) = -slope·(x - q.x) - (±q.y)`, in place.
            (*s).run_call.a = qx;
            (*s).run_call.c = bx;
            syscall_arith256_mod(&raw mut (*s).run_call);
            if negate {
                (*s).y_call.c = qy;
            } else {
                (*s).minus_qy_call.a = qy;
                syscall_arith256_mod(&raw mut (*s).minus_qy_call);
                (*s).y_call.c = &raw const (*s).minus_qy;
            }
            (*s).y_call.d = by;
            syscall_arith256_mod(&raw mut (*s).y_call);
        }
    }
}

/// The temporaries of [`SlopeAdd`] and the parameters of each of its calls.
#[repr(C)]
struct SlopeScratch {
    slope: [u64; 4],
    dx: [u64; 4],
    minus_qy: [u64; 4],
    check: [u64; 4],
    sum: [u64; 4],
    run: [u64; 4],
    /// `b.x·(-1) + q.x → dx`.
    dx_call: Params,
    /// `q.y·(-1) → minus_qy`.
    minus_qy_call: Params,
    /// `slope·dx + (±q.y) → check`, which must be `b.y`.
    check_call: Params,
    /// `q.x·(-2) + dx → sum`, that is `-b.x - q.x`.
    sum_call: Params,
    /// `slope·slope + sum → b.x`.
    x_call: Params,
    /// `q.x·(-1) + b.x → run`, with the new `b.x`.
    run_call: Params,
    /// `slope·run - (±q.y) → b.y`.
    y_call: Params,
}

/// The addition of a point into a Grumpkin bucket given the negated slope of their chord
/// (`crate::buckets::SlopeAdder`), as ZisK's multiply-adds modulo Fr's `p`, each call with its own
/// parameters, kept in memory with the temporaries: a call writes only the pointers to the points
/// it reads or writes.
pub(crate) struct SlopeAdd(Box<SlopeScratch>);

impl SlopeAdd {
    pub(crate) fn new() -> SlopeAdd {
        let (null, null_mut) = (ptr::null(), ptr::null_mut());
        let mut scratch = Box::new(SlopeScratch {
            slope: [0; 4],
            dx: [0; 4],
            minus_qy: [0; 4],
            check: [0; 4],
            sum: [0; 4],
            run: [0; 4],
            dx_call: Params::fr_unset(),
            minus_qy_call: Params::fr_unset(),
            check_call: Params::fr_unset(),
            sum_call: Params::fr_unset(),
            x_call: Params::fr_unset(),
            run_call: Params::fr_unset(),
            y_call: Params::fr_unset(),
        });
        let s = &raw mut *scratch;
        // SAFETY: `s` points to the boxed scratch, which does not move while the box lives; only
        // the addresses of its fields are taken.
        unsafe {
            let (slope, dx, sum, run) = (
                &raw const (*s).slope,
                &raw const (*s).dx,
                &raw const (*s).sum,
                &raw const (*s).run,
            );
            (*s).dx_call = Params::fr(null, &MINUS_ONE, null, &raw mut (*s).dx);
            (*s).minus_qy_call = Params::fr(null, &MINUS_ONE, &ZERO, &raw mut (*s).minus_qy);
            (*s).check_call = Params::fr(slope, dx, null, &raw mut (*s).check);
            (*s).sum_call = Params::fr(null, &MINUS_TWO, dx, &raw mut (*s).sum);
            (*s).x_call = Params::fr(slope, slope, sum, null_mut);
            (*s).run_call = Params::fr(null, &MINUS_ONE, null, &raw mut (*s).run);
            (*s).y_call = Params::fr(slope, run, null, null_mut);
        }
        SlopeAdd(scratch)
    }

    /// `*b += q`, or `*b -= q` if `negate`, for points on the curve with different x-coordinates,
    /// given `slope`, the negated slope of their chord `(b.y - (±q.y)) / (q.x - b.x)`, checked as
    /// `slope·(q.x - b.x) + (±q.y) == b.y`: then `x = slope² - b.x - q.x` and
    /// `y = slope·(x - q.x) - (±q.y)`. If the check fails, `b` is left as it is and it returns
    /// `false`.
    #[inline(always)]
    pub(crate) fn add(&mut self, b: &mut Point, q: &Point, negate: bool, slope: &[u64; 4]) -> bool {
        let s = &raw mut *self.0;
        let bx = ptr::from_mut(b.x.limbs_mut());
        let by = ptr::from_mut(b.y.limbs_mut());
        let (qx, qy) = (ptr::from_ref(q.x.limbs()), ptr::from_ref(q.y.limbs()));
        // SAFETY: the parameters point to the scratch's fields, the static constants and the
        // coordinates of `b` and `q`, which the caller borrows: valid and aligned to 8 bytes for the
        // 32 bytes the syscall reads or writes. No call's result is one of its operands. `b`'s
        // coordinates are written only after the calls that read the old ones, and are canonical,
        // as `Fr` requires.
        unsafe {
            (*s).slope = *slope;
            (*s).dx_call.a = bx;
            (*s).dx_call.c = qx;
            syscall_arith256_mod(&raw mut (*s).dx_call);
            (*s).minus_qy_call.a = qy;
            syscall_arith256_mod(&raw mut (*s).minus_qy_call);
            let minus_qy = &raw const (*s).minus_qy;
            let (signed_qy, negated_qy) = if negate { (minus_qy, qy) } else { (qy, minus_qy) };
            (*s).check_call.c = signed_qy;
            syscall_arith256_mod(&raw mut (*s).check_call);
            if (*s).check != *by {
                return false;
            }
            (*s).sum_call.a = qx;
            syscall_arith256_mod(&raw mut (*s).sum_call);
            (*s).x_call.d = bx;
            syscall_arith256_mod(&raw mut (*s).x_call);
            (*s).run_call.a = qx;
            (*s).run_call.c = bx;
            syscall_arith256_mod(&raw mut (*s).run_call);
            (*s).y_call.c = negated_qy;
            (*s).y_call.d = by;
            syscall_arith256_mod(&raw mut (*s).y_call);
        }
        true
    }
}

/// The values of [`RisingProduct`] and the parameters of each of its calls.
#[repr(C)]
struct RisingScratch {
    /// The product, in one slot or the other: each call reads it from one and writes it to the
    /// other, so that no call's result is one of its operands.
    products: [[u64; 4]; 2],
    /// The next shift `k + i`, not reduced.
    shift: [u64; 4],
    /// `k + i + y`, for a factor with an addend.
    term: [u64; 4],
    /// `products[j]·shift → products[1 - j]`.
    shift_calls: [Params; 2],
    /// `y·1 + shift → term`, with `y` set by each call.
    term_call: Params,
    /// `products[j]·term → products[1 - j]`.
    term_calls: [Params; 2],
}

/// `crate::rising::RisingProduct` as ZisK's multiply-adds modulo Fr's `p`, with their parameters
/// kept in memory: a factor `k + i` is one call whose parameters are all written once, here.
pub(crate) struct RisingProduct {
    scratch: Box<RisingScratch>,
    /// The slot of `products` that holds the product.
    current: usize,
}

impl RisingProduct {
    /// The empty product, with the shift `k`, below `2^256 - 2^64`.
    pub(crate) fn new(k: [u64; 4]) -> RisingProduct {
        let null = ptr::null();
        let mut scratch = Box::new(RisingScratch {
            products: [ONE, [0; 4]],
            shift: k,
            term: [0; 4],
            shift_calls: [Params::fr_unset(), Params::fr_unset()],
            term_call: Params::fr_unset(),
            term_calls: [Params::fr_unset(), Params::fr_unset()],
        });
        let s = &raw mut *scratch;
        // SAFETY: `s` points to the boxed scratch, which does not move while the box lives; only
        // the addresses of its fields are taken.
        unsafe {
            let p0 = &raw mut (*s).products[0];
            let p1 = &raw mut (*s).products[1];
            let (shift, term) = (&raw const (*s).shift, &raw const (*s).term);
            (*s).shift_calls = [Params::fr(p0, shift, &ZERO, p1), Params::fr(p1, shift, &ZERO, p0)];
            (*s).term_call = Params::fr(null, &ONE, shift, &raw mut (*s).term);
            (*s).term_calls = [Params::fr(p0, term, &ZERO, p1), Params::fr(p1, term, &ZERO, p0)];
        }
        RisingProduct { scratch, current: 0 }
    }

    /// Multiplies the product by the shift, then increments the shift.
    #[inline(always)]
    pub(crate) fn mul_next(&mut self) {
        let s = &raw mut *self.scratch;
        // SAFETY: the parameters point to the scratch's fields and the static constants, valid and
        // aligned to 8 bytes for the 32 bytes the syscall reads or writes; the result's slot is
        // not an operand.
        unsafe { syscall_arith256_mod(&raw mut (*s).shift_calls[self.current]) };
        self.current ^= 1;
        crate::limbs::increment(&mut self.scratch.shift);
    }

    /// Multiplies the product by the shift plus `y`, then increments the shift.
    #[inline(always)]
    pub(crate) fn mul_next_plus(&mut self, y: &[u64; 4]) {
        let s = &raw mut *self.scratch;
        // SAFETY: as in `mul_next`; `y` is borrowed for the call that reads it.
        unsafe {
            (*s).term_call.a = y;
            syscall_arith256_mod(&raw mut (*s).term_call);
            syscall_arith256_mod(&raw mut (*s).term_calls[self.current]);
        }
        self.current ^= 1;
        crate::limbs::increment(&mut self.scratch.shift);
    }

    /// The product, reduced: the empty product's one, or a call's result.
    pub(crate) fn value(&self) -> &[u64; 4] {
        &self.scratch.products[self.current]
    }
}

/// `a * b mod m`. ZisK constrains the result to be below `m`.
pub(crate) fn mul_mod(a: &[u64; 4], b: &[u64; 4], m: &[u64; 4]) -> [u64; 4] {
    let mut d = MaybeUninit::<[u64; 4]>::uninit();
    let mut params = Params { a, b, c: &[0; 4], module: m, d: d.as_mut_ptr() };
    // SAFETY: every pointer of `params` is valid and aligned to 8 bytes for the 32 bytes the
    // syscall reads or, for `d`, writes.
    unsafe { syscall_arith256_mod(&mut params) };
    // SAFETY: the syscall wrote all of `d`.
    unsafe { d.assume_init() }
}

/// `(a * b + c) mod m`, for any 256-bit `a`, `b` and `c`. ZisK constrains the result to be below
/// `m`.
pub(crate) fn mul_add_mod(a: &[u64; 4], b: &[u64; 4], c: &[u64; 4], m: &[u64; 4]) -> [u64; 4] {
    let mut d = MaybeUninit::<[u64; 4]>::uninit();
    let mut params = Params { a, b, c, module: m, d: d.as_mut_ptr() };
    // SAFETY: every pointer of `params` is valid and aligned to 8 bytes for the 32 bytes the
    // syscall reads or, for `d`, writes.
    unsafe { syscall_arith256_mod(&mut params) };
    // SAFETY: the syscall wrote all of `d`.
    unsafe { d.assume_init() }
}

/// A SHA-256 state in the layout of ZisK's precompile.
#[derive(Clone)]
pub(crate) struct Sha256State([u64; 4]);

impl Sha256State {
    pub(crate) fn new(iv: &[u32; 8]) -> Sha256State {
        let mut state = [0u64; 4];
        let (pairs, _) = iv.as_chunks::<2>();
        for (s, [low, high]) in state.iter_mut().zip(pairs) {
            *s = u64::from(*low) | (u64::from(*high) << 32);
        }
        Sha256State(state)
    }

    /// Compresses one block of the message into the state.
    pub(crate) fn compress(&mut self, block: &[u8; 64]) {
        let mut input = [0u64; 8];
        let (words, _) = block.as_chunks::<8>();
        for (to, from) in input.iter_mut().zip(words) {
            *to = u64::from_le_bytes(*from);
        }
        // SAFETY: `state` is valid for reading and writing 32 bytes and `input` for reading 64, and
        // both are aligned to 8 bytes, which is all the syscall accesses.
        unsafe { syscall_sha256_f(&mut self.0, &input) };
    }

    pub(crate) fn words(&self) -> [u32; 8] {
        let mut words = [0u32; 8];
        let (pairs, _) = words.as_chunks_mut::<2>();
        for ([low, high], s) in pairs.iter_mut().zip(self.0) {
            *low = s as u32;
            *high = (s >> 32) as u32;
        }
        words
    }
}
