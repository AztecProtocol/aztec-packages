//! ZisK's 256-bit modular multiply-add precompile (`ARITH256_MOD`), for ZisK guests built with the
//! `zisk` feature. The program links `ziskos`, which provides the syscall.
#![allow(unsafe_code)]

use core::mem::MaybeUninit;
use core::ptr;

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
