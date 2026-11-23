use crate::fields::{Field, Goldilocks, PrimeField64};

/// ZisK's free call for `a^-1 mod p` (id 21) on 256-bit operands, with `a` canonical and `p` the
/// Goldilocks prime. Zero if there is none. The call is `ziskos::zisklib::fcall_uint256_inv_mod`: a
/// result of 1 word says whether the inverse exists, then 4 words of it, or 12 words of a witness
/// that it does not, which are read and dropped.
#[cfg(all(target_os = "zkvm", target_vendor = "zisk"))]
#[inline]
fn fcall_inverse_mod(a: u64) -> u64 {
    use core::arch::asm;
    let a = [a, 0, 0, 0];
    let modulus = [Goldilocks::ORDER_U64, 0, 0, 0];
    let get = || {
        let word: u64;
        unsafe { asm!("csrr {}, 0xFFE", out(reg) word) };
        word
    };
    unsafe {
        asm!("csrs {port}, {value}", port = const 0x8F2, value = in(reg) a.as_ptr());
        asm!("csrs {port}, {value}", port = const 0x8F2, value = in(reg) modulus.as_ptr());
        asm!("csrwi {port}, {imm}", port = const 0x8C0, imm = const 21);
    }
    if get() == 0 {
        for _ in 0..12 {
            get();
        }
        return 0;
    }
    let inverse = get();
    for _ in 0..3 {
        get();
    }
    inverse
}

/// An inverse of `n` obtained outside the arithmetic: ZisK's free call for `a^-1 mod m` in a
/// guest (the emulator computes it, the proof does not cover it), the field inversion elsewhere.
/// It is only a candidate: use [`checked_inverse`], which checks it.
#[inline]
fn inverse_advice(n: Goldilocks) -> Goldilocks {
    #[cfg(all(target_os = "zkvm", target_vendor = "zisk"))]
    {
        Goldilocks::new(fcall_inverse_mod(n.as_canonical_u64()))
    }
    #[cfg(not(all(target_os = "zkvm", target_vendor = "zisk")))]
    {
        n.inverse_euclid()
    }
}

/// `1 / n`, or `None` if `n` is zero. The inverse comes from [`inverse_advice`] and is accepted
/// only if `n * inverse` is one: a wrong advice, or none, is a rejection, never a wrong value.
#[inline]
pub fn checked_inverse(n: Goldilocks) -> Option<Goldilocks> {
    if n.is_zero() {
        return None;
    }
    let inverse = inverse_advice(n);
    (n * inverse == Goldilocks::ONE).then_some(inverse)
}
