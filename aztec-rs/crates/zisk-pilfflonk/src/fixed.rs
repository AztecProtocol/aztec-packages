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
