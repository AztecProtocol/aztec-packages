//! Arithmetic on 256-bit integers held as four little-endian 64-bit limbs, for field elements
//! computed on as limbs: unreduced sums for a precompile to reduce, and modular sums and
//! differences where no precompile has an addend.

/// `a + b`, and whether it carried out of the top limb.
#[inline(always)]
pub(crate) fn add(a: &[u64; 4], b: &[u64; 4]) -> ([u64; 4], bool) {
    let mut sum = [0u64; 4];
    let mut carry = false;
    for ((s, x), y) in sum.iter_mut().zip(*a).zip(*b) {
        let (t, c1) = x.overflowing_add(y);
        let (t, c2) = t.overflowing_add(u64::from(carry));
        *s = t;
        carry = c1 | c2;
    }
    (sum, carry)
}

/// `a - b`, and whether it borrowed out of the top limb.
#[cfg(not(zkvm = "zisk"))]
#[inline(always)]
pub(crate) fn sub(a: &[u64; 4], b: &[u64; 4]) -> ([u64; 4], bool) {
    let mut difference = [0u64; 4];
    let mut borrow = false;
    for ((d, x), y) in difference.iter_mut().zip(a).zip(b) {
        let (t, b1) = x.overflowing_sub(*y);
        let (t, b2) = t.overflowing_sub(u64::from(borrow));
        *d = t;
        borrow = b1 | b2;
    }
    (difference, borrow)
}

/// `a + b mod m`, for `a` and `b` below `m` and `2m < 2^256`: the sum, less `m` unless that
/// borrows.
#[cfg(not(zkvm = "zisk"))]
#[inline(always)]
pub(crate) fn add_mod(a: &[u64; 4], b: &[u64; 4], m: &[u64; 4]) -> [u64; 4] {
    let (sum, _) = add(a, b);
    let (reduced, borrow) = sub(&sum, m);
    if borrow { sum } else { reduced }
}

/// `a - b mod m`, for `a` and `b` below `m`: the difference, plus `m` if it borrowed.
#[cfg(not(zkvm = "zisk"))]
#[inline(always)]
pub(crate) fn sub_mod(a: &[u64; 4], b: &[u64; 4], m: &[u64; 4]) -> [u64; 4] {
    let (difference, borrow) = sub(a, b);
    if borrow { add(&difference, m).0 } else { difference }
}

/// `*a += 1`, for `a` below `2^256 - 1`.
#[cfg(mul_mod_precompile)]
#[inline(always)]
pub(crate) fn increment(a: &mut [u64; 4]) {
    for limb in a {
        *limb = limb.wrapping_add(1);
        if *limb != 0 {
            return;
        }
    }
}
