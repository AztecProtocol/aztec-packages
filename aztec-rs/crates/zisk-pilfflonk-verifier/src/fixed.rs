//! The fixed G2 points' Miller loop: the digits of the loop and the lines of each point.

mod lines;

pub use lines::{LINES, N_LINES};

/// The signed digits of `6x + 2`, most significant first, `x` being the BN254 parameter: the
/// optimal ate pairing's loop.
pub const LOOP_LENGTH: [i8; 65] = [
    1, 1, 0, 1, 0, 0, -1, 0, 1, 1, 0, 0, 0, -1, 0, 0, 1, 1, 0, 0, -1, 0, 0, 0, 0, 0, 1, 0, 0, -1,
    0, 0, 1, 1, 1, 0, 0, 0, 0, -1, 0, 1, 0, 0, -1, 0, 1, 1, 0, 0, 1, 0, 0, -1, 1, 0, 0, -1, 0, 1,
    0, 1, 0, 0, 0,
];

/// The digits of the non-adjacent form of `6x + 2`, least significant first: the exponent of the
/// witness `c` in the final exponentiation's residue check.
pub const EXPONENT_NAF: [i8; 66] = naf(6 * 4965661367192848881 + 2);

const fn naf(mut n: u128) -> [i8; 66] {
    let mut digits = [0i8; 66];
    let mut i = 0;
    while n > 0 {
        if n & 1 == 1 {
            let digit = 2 - (n & 3) as i8;
            if digit == 1 {
                n -= 1;
            } else {
                n += 1;
            }
            digits[i] = digit;
        }
        n >>= 1;
        i += 1;
    }
    digits
}
