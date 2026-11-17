//! SP1's 256-bit modular multiplication precompile (`UINT256_MUL`), for SP1 guests built with the
//! `sp1` feature. The program links `sp1-zkvm`, which provides the syscall.
#![allow(unsafe_code)]

unsafe extern "C" {
    /// Sets `*x = *x * y mod m`, where `y` points at `y` followed by `m`, both little-endian.
    fn syscall_uint256_mulmod(x: *mut [u64; 4], y: *const [u64; 4]);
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
