//! ZisK's precompiles, for ZisK guests built with the `zisk` feature: the 256-bit and 384-bit
//! modular multiply-adds (`ARITH256_MOD`, `ARITH384_MOD`), SHA-256's compression (`SHA256F`),
//! BN254's and BLS12-381's G1 additions and doublings, and Keccak-f[1600] (`KECCAKF`). The program links `ziskos`, which provides the
//! syscalls.
#![allow(unsafe_code)]

use core::mem::MaybeUninit;
use core::ptr;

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

/// `p + q` on BLS12-381's G1, each point as `x` then `y` in little-endian limbs: finite points on
/// the curve, with canonical coordinates, neither equal nor opposite.
pub(crate) fn bls12_381_add(p: &[u64; 12], q: &[u64; 12]) -> [u64; 12] {
    let mut out = *p;
    // SAFETY: both pointers are valid and aligned to 8 bytes for the 96 bytes the syscall reads or,
    // for `out`, writes; the caller meets the syscall's conditions on the points.
    unsafe { syscall_bls12_381_curve_add(&mut out, q) };
    out
}

/// `2 * p` on BLS12-381's G1, for a finite point on the curve with canonical coordinates.
pub(crate) fn bls12_381_double(p: &[u64; 12]) -> [u64; 12] {
    let mut out = *p;
    // SAFETY: the pointer is valid and aligned to 8 bytes for the 96 bytes the syscall reads and
    // writes; the caller meets the syscall's conditions on the point.
    unsafe { syscall_bls12_381_curve_dbl(&mut out) };
    out
}

/// Keccak-f[1600] in place.
pub(crate) fn keccakf1600(state: &mut [u64; 25]) {
    // SAFETY: the pointer is valid and aligned to 8 bytes for the 200 bytes the syscall reads and
    // writes.
    unsafe { syscall_keccak_f(state) };
}

/// `p + q` on BN254's G1, each point as `x` then `y` in little-endian limbs: finite points on the
/// curve, with canonical coordinates, neither equal nor opposite.
pub(crate) fn bn254_add(p: &[u64; 8], q: &[u64; 8]) -> [u64; 8] {
    let mut out = *p;
    // SAFETY: both pointers are valid and aligned to 8 bytes for the 64 bytes the syscall reads or,
    // for `out`, writes; the caller meets the syscall's conditions on the points.
    unsafe { syscall_bn254_curve_add(&mut out, q) };
    out
}

/// `2 * p` on BN254's G1, for a finite point on the curve with canonical coordinates.
pub(crate) fn bn254_double(p: &[u64; 8]) -> [u64; 8] {
    let mut out = *p;
    // SAFETY: the pointer is valid and aligned to 8 bytes for the 64 bytes the syscall reads and
    // writes; the caller meets the syscall's conditions on the point.
    unsafe { syscall_bn254_curve_dbl(&mut out) };
    out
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
