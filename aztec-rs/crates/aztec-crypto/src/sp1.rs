//! SP1's precompiles, for SP1 guests built with the `sp1` feature: the 256-bit modular
//! multiplication (`UINT256_MUL`), SHA-256's message schedule (`SHA_EXTEND`) and compression
//! (`SHA_COMPRESS`), BN254's and BLS12-381's G1 additions and doublings, BLS12-381's base field
//! multiplication, and Keccak-f[1600] (`KECCAK_PERMUTE`). The
//! program links `sp1-zkvm`, which provides the syscalls.
#![allow(unsafe_code)]

use crate::bls12_381::G1;

unsafe extern "C" {
    /// Sets `*x = *x * y mod m`, where `y` points at `y` followed by `m`, both little-endian.
    fn syscall_uint256_mulmod(x: *mut [u64; 4], y: *const [u64; 4]);
    /// Extends the first 16 words of `w` to SHA-256's 64-word message schedule. Each word is a
    /// 32-bit value in the low half of its 64 bits.
    fn syscall_sha256_extend(w: *mut [u64; 64]);
    /// Compresses the message schedule `w` into the SHA-256 state, eight words laid out as `w`'s,
    /// and adds the state it started from.
    fn syscall_sha256_compress(w: *mut [u64; 64], state: *mut [u64; 8]);
    /// Sets `*p = *p + *q` on BN254's G1, each point as `x` then `y` in little-endian limbs, for
    /// finite points on the curve that are neither equal nor opposite.
    fn syscall_bn254_add(p: *mut [u64; 8], q: *const [u64; 8]);
    /// Sets `*p = 2 * *p` on BN254's G1, for a finite point on the curve.
    fn syscall_bn254_double(p: *mut [u64; 8]);
    /// Applies Keccak-f[1600] to the 25 lanes at `state`, lane `(x, y)` at index `x + 5 * y`.
    fn syscall_keccak_permute(state: *mut [u64; 25]);
    /// Sets `*x = *x * *y` in BLS12-381's base field, both six little-endian limbs.
    fn syscall_bls12381_fp_mulmod(x: *mut u64, y: *const u64);
    /// Sets `*p = *p + *q` on BLS12-381's G1, each point as `x` then `y` in six little-endian limbs
    /// each, for finite points on the curve that are neither equal nor opposite.
    fn syscall_bls12381_add(p: *mut [u64; 12], q: *const [u64; 12]);
    /// Sets `*p = 2 * *p` on BLS12-381's G1, for a finite point on the curve.
    fn syscall_bls12381_double(p: *mut [u64; 12]);
}

/// `a * b` in BLS12-381's base field, for canonical `a` and `b`. SP1 constrains the result to be
/// canonical.
pub(crate) fn bls12_381_fp_mul(a: &[u64; 6], b: &[u64; 6]) -> [u64; 6] {
    let mut x = *a;
    // SAFETY: `x` is valid for reading and writing 48 bytes and `b` for reading 48, and both are
    // aligned to 8 bytes, which is all the syscall accesses.
    unsafe { syscall_bls12381_fp_mulmod(x.as_mut_ptr(), b.as_ptr()) };
    x
}

/// `*p = *p + *q` on BLS12-381's G1, in place: finite points on the curve, neither equal nor
/// opposite.
pub(crate) fn bls12_381_add(p: &mut G1, q: &G1) {
    // SAFETY: `G1` is `repr(C)` of two `Fp`, each `repr(transparent)` over `[u64; 6]`, so a point
    // is laid out as the syscall's `x` then `y`, six little-endian limbs each, aligned to 8 bytes;
    // the syscall writes canonical coordinates, as `Fp` requires; the caller meets its conditions
    // on the points.
    unsafe { syscall_bls12381_add(core::ptr::from_mut(p).cast(), core::ptr::from_ref(q).cast()) };
}

/// `*p = 2 * *p` on BLS12-381's G1, in place, for a finite point on the curve.
pub(crate) fn bls12_381_double(p: &mut G1) {
    // SAFETY: as in `bls12_381_add`.
    unsafe { syscall_bls12381_double(core::ptr::from_mut(p).cast()) };
}

/// Keccak-f[1600] in place.
pub(crate) fn keccakf1600(state: &mut [u64; 25]) {
    // SAFETY: the pointer is valid and aligned to 8 bytes for the 200 bytes the syscall reads and
    // writes.
    unsafe { syscall_keccak_permute(state) };
}

/// `p + q` on BN254's G1, each point as `x` then `y` in little-endian limbs: finite points on the
/// curve, with canonical coordinates, neither equal nor opposite.
pub(crate) fn bn254_add(p: &[u64; 8], q: &[u64; 8]) -> [u64; 8] {
    let mut out = *p;
    // SAFETY: both pointers are valid and aligned to 8 bytes for the 64 bytes the syscall reads or,
    // for `out`, writes; the caller meets the syscall's conditions on the points.
    unsafe { syscall_bn254_add(&mut out, q) };
    out
}

/// `2 * p` on BN254's G1, for a finite point on the curve with canonical coordinates.
pub(crate) fn bn254_double(p: &[u64; 8]) -> [u64; 8] {
    let mut out = *p;
    // SAFETY: the pointer is valid and aligned to 8 bytes for the 64 bytes the syscall reads and
    // writes; the caller meets the syscall's conditions on the point.
    unsafe { syscall_bn254_double(&mut out) };
    out
}

/// `*x = *x * y mod m` in place, where `y_and_modulus` holds `y` then `m`, as the precompile reads
/// them. SP1 constrains the result to be below `m`.
pub(crate) fn mul_mod_in_place(x: &mut [u64; 4], y_and_modulus: &[[u64; 4]; 2]) {
    // SAFETY: `x` is valid for reading and writing 32 bytes and `y_and_modulus` for reading 64, and
    // both are aligned to 8 bytes, which is all the syscall accesses.
    unsafe { syscall_uint256_mulmod(x, y_and_modulus.as_ptr()) };
}

/// `a * b mod m`. SP1 constrains the result to be below `m`.
pub(crate) fn mul_mod(a: &[u64; 4], b: &[u64; 4], m: &[u64; 4]) -> [u64; 4] {
    let mut x = *a;
    let [b0, b1, b2, b3] = *b;
    let [m0, m1, m2, m3] = *m;
    let y_and_modulus = [b0, b1, b2, b3, m0, m1, m2, m3];
    // SAFETY: `x` is valid for reading and writing 32 bytes and `y_and_modulus` for reading 64, and
    // both are aligned to 8 bytes, which is all the syscall accesses.
    unsafe { syscall_uint256_mulmod(&mut x, y_and_modulus.as_ptr().cast()) };
    x
}

/// A SHA-256 state in the layout of SP1's precompiles, with the message schedule they compress it
/// with. Each block overwrites the whole schedule, so it is kept between blocks.
#[derive(Clone)]
pub(crate) struct Sha256State {
    state: [u64; 8],
    schedule: [u64; 64],
}

impl Sha256State {
    pub(crate) fn new(iv: &[u32; 8]) -> Sha256State {
        Sha256State { state: iv.map(u64::from), schedule: [0; 64] }
    }

    /// Compresses one block of the message into the state.
    pub(crate) fn compress(&mut self, block: &[u8; 64]) {
        let (words, _) = block.as_chunks::<4>();
        for (w, word) in self.schedule.iter_mut().zip(words) {
            *w = u64::from(u32::from_be_bytes(*word));
        }
        // SAFETY: `schedule` is valid for reading and writing 512 bytes and `state` for 64, and both
        // are aligned to 8 bytes, which is all the syscalls access.
        unsafe {
            syscall_sha256_extend(&mut self.schedule);
            syscall_sha256_compress(&mut self.schedule, &mut self.state);
        }
    }

    pub(crate) fn words(&self) -> [u32; 8] {
        // The precompile writes 32-bit values, so the casts drop only zeros.
        self.state.map(|word| word as u32)
    }
}
