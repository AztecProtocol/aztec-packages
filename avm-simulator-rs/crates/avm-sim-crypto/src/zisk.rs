//! ZisK's 256-bit modular multiply-add precompile (`ARITH256_MOD`), for ZisK guests built with the
//! `zisk` feature. The program links `ziskos`, which provides the syscall.
#![allow(unsafe_code)]

/// The parameters of `syscall_arith256_mod`, laid out as ziskos's `SyscallArith256ModParams`.
#[repr(C)]
struct Arith256ModParams<'a> {
    a: &'a [u64; 4],
    b: &'a [u64; 4],
    c: &'a [u64; 4],
    module: &'a [u64; 4],
    d: &'a mut [u64; 4],
}

unsafe extern "C" {
    /// Sets `d = (a * b + c) mod module`, all little-endian; `d` is reduced.
    fn syscall_arith256_mod(params: &mut Arith256ModParams<'_>);
}

/// `a * b mod m`. ZisK constrains the result to be below `m`.
pub(crate) fn mul_mod(a: &[u64; 4], b: &[u64; 4], m: &[u64; 4]) -> [u64; 4] {
    let mut d = [0u64; 4];
    let mut params = Arith256ModParams { a, b, c: &[0; 4], module: m, d: &mut d };
    // SAFETY: every pointer of `params` is valid and aligned to 8 bytes for the 32 bytes the
    // syscall reads or, for `d`, writes.
    unsafe { syscall_arith256_mod(&mut params) };
    d
}
