//! EIP-4844 blobs as polynomials: a blob's 4096 field elements are the polynomial's values at the
//! 4096th roots of unity of BLS12-381's scalar field, taken in bit-reversed order.

use alloc::vec;
use alloc::vec::Vec;

use ark_ff::MontConfig;

use super::Scalar;
use crate::Fr;
use crate::advice::Advisor;

/// The number of field elements of a blob.
pub const FIELDS_PER_BLOB: usize = 4096;
const LOG_FIELDS_PER_BLOB: u32 = 12;

/// The 4096th roots of unity in bit-reversed order (EIP-4844's `ROOTS_OF_UNITY`): `ROOTS[i]` is
/// `w^reverse(i)`, where `w = 7^((r - 1) / 4096)` and `reverse` reverses the 12 bits of `i`.
pub static ROOTS: [Scalar; FIELDS_PER_BLOB] = roots();

/// `1 / 4096`: as `4096 · (r - 1) / 4096 = -1`, it is `r - (r - 1) / 4096`.
const D_INV: Scalar = {
    let r = Scalar::MODULUS_LIMBS;
    let q = shift_right(sub(r, [1, 0, 0, 0]), LOG_FIELDS_PER_BLOB);
    Scalar::from_canonical_limbs_const(sub(r, q))
};

/// A point `z` with what evaluating blobs at it needs.
///
/// A blob's polynomial at `z`, off the roots of unity, is the barycentric formula
///
/// ```text
/// p(z) = (z^4096 - 1) / 4096 · Σ_i f_i · w_i / (z - w_i)
/// ```
///
/// where `f_i` is the blob's field `i` and `w_i = ROOTS[i]`. The weights `w_i / (z - w_i)` depend on
/// `z` only, so they are computed once and shared by every blob evaluated at `z`, and only for the
/// slots some blob uses: fields past them are zero.
pub struct BlobPoint {
    factor: Scalar,
    weights: Vec<Scalar>,
}

impl BlobPoint {
    /// `z`, with the weights of the first `slots` slots (at most 4096); `None` if `z` is a 4096th
    /// root of unity, where the formula divides by zero.
    ///
    /// The weights come from one inversion, of `z^4096 - 1`, by the descent of
    /// `noir-protocol-circuits/crates/blob/src/blob.nr` (`__compute_fracs`): with `z_k = z^(2^k)`,
    /// `(z_{k-1} - v)(z_{k-1} + v) = z_k - v^2` turns the inverse of each level's `z_k - w_k^t`
    /// into two of the level below for two multiplications, and the last level folds in the
    /// numerators. Only the entries above the used slots are computed: about 2.5 multiplications a
    /// slot.
    pub fn new(z: Scalar, slots: usize, advisor: &dyn Advisor) -> Option<BlobPoint> {
        let slots = slots.min(FIELDS_PER_BLOB);
        let mut z_pow = [z; LOG_FIELDS_PER_BLOB as usize + 1];
        for k in 1..z_pow.len() {
            z_pow[k] = z_pow[k - 1].square();
        }
        let top = z_pow[LOG_FIELDS_PER_BLOB as usize] - Scalar::ONE;
        let factor = top * D_INV;
        if slots == 0 {
            return (!top.is_zero()).then(|| BlobPoint { factor, weights: Vec::new() });
        }

        // needed[s]: the entries of the level with 2^s entries above the first `slots` weights.
        let mut needed = [0usize; LOG_FIELDS_PER_BLOB as usize];
        needed[LOG_FIELDS_PER_BLOB as usize - 1] = slots.div_ceil(2);
        for s in (0..LOG_FIELDS_PER_BLOB as usize - 1).rev() {
            needed[s] = needed[s + 1].div_ceil(2);
        }

        let mut inverses = vec![Scalar::ZERO; FIELDS_PER_BLOB / 2];
        inverses[0] = top.inverse_advised(advisor)?;
        for s in 0..LOG_FIELDS_PER_BLOB as usize - 1 {
            let z_k = z_pow[LOG_FIELDS_PER_BLOB as usize - 1 - s];
            for u in (0..needed[s]).rev() {
                let inverse = inverses[u];
                let root = ROOTS[2 * u];
                inverses[2 * u] = (z_k + root) * inverse;
                inverses[2 * u + 1] = (z_k - root) * inverse;
            }
        }

        let mut weights = vec![Scalar::ZERO; slots];
        for u in 0..needed[LOG_FIELDS_PER_BLOB as usize - 1] {
            let inverse = inverses[u];
            let z_root = z * ROOTS[2 * u];
            let root_squared = ROOTS[u];
            weights[2 * u] = (z_root + root_squared) * inverse;
            if let Some(w) = weights.get_mut(2 * u + 1) {
                *w = (root_squared - z_root) * inverse;
            }
        }
        Some(BlobPoint { factor, weights })
    }

    /// The number of slots the weights cover.
    pub fn slots(&self) -> usize {
        self.weights.len()
    }

    /// The polynomial of the blob whose first fields are `fields` and whose other fields are zero,
    /// at the point. There must be no more fields than [`BlobPoint::slots`].
    pub fn evaluate(&self, fields: &[Fr]) -> Scalar {
        assert!(fields.len() <= self.weights.len(), "more fields than the point has weights for");
        let sum = fields
            .iter()
            .zip(&self.weights)
            .fold(Scalar::ZERO, |sum, (f, w)| Scalar::from_bn254(f).mul_add(*w, sum));
        self.factor * sum
    }
}

/// The table of [`ROOTS`], computed at compile time.
const fn roots() -> [Scalar; FIELDS_PER_BLOB] {
    let r = Scalar::MODULUS_LIMBS;
    let one = to_montgomery([1, 0, 0, 0]);
    let mut w = one;
    let mut base = to_montgomery([7, 0, 0, 0]);
    let mut e = shift_right(sub(r, [1, 0, 0, 0]), LOG_FIELDS_PER_BLOB);
    while !is_zero(e) {
        if e[0] & 1 == 1 {
            w = montgomery_mul(w, base);
        }
        base = montgomery_mul(base, base);
        e = shift_right(e, 1);
    }
    let mut out = [Scalar::ZERO; FIELDS_PER_BLOB];
    let mut power = one;
    let mut i = 0;
    while i < FIELDS_PER_BLOB {
        let j = (i as u32).reverse_bits() >> (32 - LOG_FIELDS_PER_BLOB);
        out[j as usize] = Scalar::from_canonical_limbs_const(montgomery_mul(power, [1, 0, 0, 0]));
        power = montgomery_mul(power, w);
        i += 1;
    }
    out
}

const fn to_montgomery(a: [u64; 4]) -> [u64; 4] {
    montgomery_mul(a, <ark_bls12_381::FrConfig as MontConfig<4>>::R2.0)
}

/// `a · b / 2^256 mod r`, for `a, b < r` (CIOS).
const fn montgomery_mul(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    let m = Scalar::MODULUS_LIMBS;
    let inv = <ark_bls12_381::FrConfig as MontConfig<4>>::INV;
    let mut t = [0u64; 6];
    let mut i = 0;
    while i < 4 {
        let mut carry = 0u128;
        let mut j = 0;
        while j < 4 {
            let v = t[j] as u128 + a[j] as u128 * b[i] as u128 + carry;
            t[j] = v as u64;
            carry = v >> 64;
            j += 1;
        }
        let v = t[4] as u128 + carry;
        t[4] = v as u64;
        t[5] = (v >> 64) as u64;

        let k = t[0].wrapping_mul(inv);
        let v = t[0] as u128 + k as u128 * m[0] as u128;
        let mut carry = v >> 64;
        let mut j = 1;
        while j < 4 {
            let v = t[j] as u128 + k as u128 * m[j] as u128 + carry;
            t[j - 1] = v as u64;
            carry = v >> 64;
            j += 1;
        }
        let v = t[4] as u128 + carry;
        t[3] = v as u64;
        t[4] = t[5] + (v >> 64) as u64;
        i += 1;
    }
    let out = [t[0], t[1], t[2], t[3]];
    if t[4] != 0 || !less(out, m) { sub(out, m) } else { out }
}

const fn less(a: [u64; 4], b: [u64; 4]) -> bool {
    let mut i = 4;
    while i > 0 {
        i -= 1;
        if a[i] != b[i] {
            return a[i] < b[i];
        }
    }
    false
}

/// `a - b mod 2^256`.
const fn sub(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    let mut out = [0u64; 4];
    let mut borrow = 0u64;
    let mut i = 0;
    while i < 4 {
        let (d, b1) = a[i].overflowing_sub(b[i]);
        let (d, b2) = d.overflowing_sub(borrow);
        out[i] = d;
        borrow = (b1 | b2) as u64;
        i += 1;
    }
    out
}

/// `a >> n` for `n < 64`.
const fn shift_right(a: [u64; 4], n: u32) -> [u64; 4] {
    let mut out = [0u64; 4];
    let mut i = 0;
    while i < 4 {
        let high = if i < 3 && n > 0 { a[i + 1] << (64 - n) } else { 0 };
        out[i] = (a[i] >> n) | high;
        i += 1;
    }
    out
}

const fn is_zero(a: [u64; 4]) -> bool {
    (a[0] | a[1] | a[2] | a[3]) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advice::InPlace;

    fn scalar(bytes: &[u8]) -> Scalar {
        Scalar::from_be_bytes_reduce(bytes)
    }

    /// Three roots of `config.nr::ROOTS` (as their 120-bit limbs, low first).
    #[test]
    fn the_roots_are_the_noir_tables() {
        let from_limbs = |l0: u128, l1: u128, l2: u128| {
            let mut be = [0u8; 48];
            be[33..].copy_from_slice(&l0.to_be_bytes()[1..]);
            be[18..33].copy_from_slice(&l1.to_be_bytes()[1..]);
            be[3..18].copy_from_slice(&l2.to_be_bytes()[1..]);
            Scalar::from_be_bytes_reduce(&be)
        };
        assert_eq!(ROOTS[0], Scalar::ONE);
        assert_eq!(
            ROOTS[1],
            from_limbs(
                0xbda402fffe5bfeffffffff00000000,
                0xa753299d7d483339d80809a1d80553,
                0x0073ed
            )
        );
        assert_eq!(
            ROOTS[2],
            from_limbs(0x030002760300000001000000000000, 0x0000000000008d51ccce760304d0ec, 0)
        );
        assert_eq!(D_INV * Scalar::from_u64(4096), Scalar::ONE);
    }

    #[test]
    fn the_roots_are_the_4096th_roots_of_unity_in_bit_reversed_order() {
        let w = ROOTS[FIELDS_PER_BLOB / 2];
        let mut power = Scalar::ONE;
        for i in 0..FIELDS_PER_BLOB {
            let j = (i as u32).reverse_bits() >> 20;
            assert_eq!(ROOTS[j as usize], power, "w^{i}");
            power *= w;
        }
        assert_eq!(power, Scalar::ONE);
        assert_eq!(ROOTS[1], -Scalar::ONE);
    }

    /// The weights against `w_i / (z - w_i)` computed directly, for every count of slots that
    /// changes which entries of the descent are needed.
    #[test]
    fn the_weights_are_the_barycentric_ones() {
        let z = scalar(&[0x42; 32]);
        let direct: Vec<Scalar> =
            ROOTS.iter().map(|w| *w * (z - *w).inverse().unwrap_or_default()).collect();
        for slots in [0, 1, 2, 3, 5, 100, 2047, 2048, 2049, 4095, 4096, 5000] {
            let point = BlobPoint::new(z, slots, &InPlace).expect("not a root of unity");
            assert_eq!(point.weights, direct[..slots.min(4096)], "{slots} slots");
        }
    }

    /// Evaluation against the polynomial interpolated from the fields, evaluated by its
    /// coefficients.
    #[test]
    fn evaluation_matches_the_interpolated_polynomial() {
        let z = scalar(&[0x19; 32]);
        let fields: Vec<Fr> = (0..7u64).map(|i| Fr::from_u64(i * i + 3)).collect();
        let point = BlobPoint::new(z, fields.len(), &InPlace).expect("not a root of unity");
        // p(z) = Σ_i f_i L_i(z), with L_i(z) = (z^d - 1) / d · w_i / (z - w_i).
        let mut expected = Scalar::ZERO;
        for (i, f) in fields.iter().enumerate() {
            let mut lagrange = Scalar::ONE;
            for (j, w) in ROOTS.iter().enumerate() {
                if j != i {
                    lagrange = lagrange * (z - *w) * (ROOTS[i] - *w).inverse().unwrap_or_default();
                }
            }
            expected += Scalar::from_bn254(f) * lagrange;
        }
        assert_eq!(point.evaluate(&fields), expected);
        assert_eq!(point.evaluate(&[]), Scalar::ZERO);
    }

    #[test]
    fn a_root_of_unity_is_rejected() {
        assert!(BlobPoint::new(ROOTS[5], 10, &InPlace).is_none());
        assert!(BlobPoint::new(ROOTS[5], 0, &InPlace).is_none());
    }
}
