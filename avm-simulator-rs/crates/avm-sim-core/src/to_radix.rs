//! Decomposition of field elements into big-endian digits.

use avm_sim_crypto::Fr;

/// Number of digits of the field modulus in each radix up to 256 (0 for radixes 0 and 1).
const P_LIMBS_PER_RADIX: [u8; 257] = [
    0, 0, 254, 161, 127, 110, 99, 91, 85, 81, 77, 74, 71, 69, 67, 65, 64, 63, 61, 60, 59, 58, 57,
    57, 56, 55, 54, 54, 53, 53, 52, 52, 51, 51, 50, 50, 50, 49, 49, 48, 48, 48, 48, 47, 47, 47, 46,
    46, 46, 46, 45, 45, 45, 45, 45, 44, 44, 44, 44, 44, 43, 43, 43, 43, 43, 43, 42, 42, 42, 42, 42,
    42, 42, 41, 41, 41, 41, 41, 41, 41, 41, 41, 40, 40, 40, 40, 40, 40, 40, 40, 40, 39, 39, 39, 39,
    39, 39, 39, 39, 39, 39, 39, 39, 38, 38, 38, 38, 38, 38, 38, 38, 38, 38, 38, 38, 38, 37, 37, 37,
    37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 37, 36, 36, 36, 36, 36, 36, 36, 36, 36, 36, 36,
    36, 36, 36, 36, 36, 36, 36, 36, 36, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35, 35,
    35, 35, 35, 35, 35, 35, 35, 35, 35, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34,
    34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 34, 33, 33, 33, 33, 33, 33, 33, 33, 33,
    33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33, 33,
    33, 33, 33, 33, 33, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32, 32,
];

/// Number of base-`radix` digits of the field modulus; 32 for radixes above 256.
pub fn p_limbs_per_radix(radix: u32) -> u32 {
    usize::try_from(radix).ok().and_then(|r| P_LIMBS_PER_RADIX.get(r)).map_or(32, |n| u32::from(*n))
}

/// The little-endian base-`radix` digits of `value`: the digits and how many are significant.
/// `radix` must be in `[2, 256]`.
pub fn le_digits(value: &Fr, radix: u32) -> ([u8; 256], usize) {
    let mut limbs = value.to_canonical_limbs();
    let mut digits = [0u8; 256];
    let mut count = 0;
    let radix = u128::from(radix.clamp(2, 256));
    while limbs.iter().any(|l| *l != 0) && count < digits.len() {
        let mut remainder = 0u128;
        for limb in limbs.iter_mut().rev() {
            let current = (remainder << 64) | u128::from(*limb);
            *limb = (current / radix) as u64;
            remainder = current % radix;
        }
        if let Some(d) = digits.get_mut(count) {
            *d = remainder as u8;
        }
        count += 1;
    }
    (digits, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p_limbs_table_matches_the_modulus() {
        let p_minus_one = -Fr::ONE;
        for radix in 2..=256u32 {
            // p - 1 has as many digits as p unless p is a power of the radix, which it is not.
            assert_eq!(
                le_digits(&p_minus_one, radix).1 as u32,
                p_limbs_per_radix(radix),
                "radix {radix}"
            );
        }
        assert_eq!(p_limbs_per_radix(0), 0);
        assert_eq!(p_limbs_per_radix(1), 0);
        assert_eq!(p_limbs_per_radix(257), 32);
        assert_eq!(p_limbs_per_radix(u32::MAX), 32);
    }

    #[test]
    fn digits() {
        let (d, n) = le_digits(&Fr::from_u64(0x1234), 16);
        assert_eq!(&d[..n], &[4, 3, 2, 1]);
        let (_, n) = le_digits(&Fr::ZERO, 10);
        assert_eq!(n, 0);
        let (d, n) = le_digits(&Fr::from_u64(5), 2);
        assert_eq!(&d[..n], &[1, 0, 1]);
    }
}
