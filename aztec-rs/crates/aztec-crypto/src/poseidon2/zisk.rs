//! The permutation on ZisK. The state stays in memory, and each multiplication of the S-boxes and
//! of the internal layer is one call of ZisK's precompile, which reads its operands where they are
//! and writes its result in place: copying the operands to and from registers around each call
//! would cost several times the call. Sums that only feed a multiplication are not reduced, and the
//! internal layer adds its sum in the precompile's multiply-add.

use super::{INTERNAL_DIAGONAL_MINUS_ONE, ROUND_CONSTANTS, ROUNDS_F, ROUNDS_P, T};
use crate::Fr;
use crate::zisk::Arith256Mod;

static MODULUS: [u64; 4] = Fr::MODULUS_LIMBS;
const ZERO: [u64; 4] = [0; 4];
const ONE: [u64; 4] = [1, 0, 0, 0];
const FOUR: [u64; 4] = [4, 0, 0, 0];

/// Multiplication by the external MDS matrix `[[5, 7, 1, 3], [4, 6, 1, 1], [1, 3, 5, 7], [1, 1, 4,
/// 6]]`, in the steps of the generic layer in `mod.rs`. The first sums are not reduced (the
/// largest is below `4p`), and the four outputs come out of the precompile's multiply-add reduced.
fn external_linear_layer(arith: &mut Arith256Mod, s: &mut [Fr; T]) {
    let t0 = s[0].unreduced().add(s[1]);
    let t1 = s[2].unreduced().add(s[3]);
    let t2 = t1.add(s[1]).add(s[1]);
    let t3 = t0.add(s[3]).add(s[3]);
    let [t6, t5, t7, t4] = s;
    arith.mul_add(t1.limbs(), &FOUR, t3.limbs(), t4.limbs_mut());
    arith.mul_add(t0.limbs(), &FOUR, t2.limbs(), t5.limbs_mut());
    arith.mul_add(t5.limbs(), &ONE, t3.limbs(), t6.limbs_mut());
    arith.mul_add(t4.limbs(), &ONE, t2.limbs(), t7.limbs_mut());
}

// The partial rounds alternate between two buffers, so an even number leaves the state where it
// started.
const _: () = assert!(ROUNDS_P % 2 == 0);

/// `x = (x + c)^5`, with `powers` holding `(x + c)^2` and `(x + c)^4`. The sum is below `2p`, and
/// the precompile multiplies it unreduced.
#[inline(always)]
fn add_constant_sbox(arith: &mut Arith256Mod, powers: &mut [[u64; 4]; 2], x: &mut Fr, c: &Fr) {
    let y = x.unreduced().add(*c);
    let [y2, y4] = powers;
    arith.mul_add(y.limbs(), y.limbs(), &ZERO, y2);
    arith.mul_add(y2, y2, &ZERO, y4);
    arith.mul_add(y4, y.limbs(), &ZERO, x.limbs_mut());
}

fn full_round(arith: &mut Arith256Mod, powers: &mut [[u64; 4]; 2], s: &mut [Fr; T], rc: &[Fr; T]) {
    for (x, c) in s.iter_mut().zip(rc) {
        add_constant_sbox(arith, powers, x, c);
    }
    external_linear_layer(arith, s);
}

pub(super) fn permute(state: &mut [Fr; T]) {
    let mut arith = Arith256Mod::new(&MODULUS);
    let mut powers = [[0u64; 4]; 2];
    let mut other = [Fr::ZERO; T];
    let mut s = state;
    let mut next = &mut other;
    external_linear_layer(&mut arith, s);
    let (first, rest) = ROUND_CONSTANTS.split_at(ROUNDS_F / 2);
    let (partial, last) = rest.split_at(ROUNDS_P);
    for rc in first {
        full_round(&mut arith, &mut powers, s, rc);
    }
    for rc in partial {
        add_constant_sbox(&mut arith, &mut powers, &mut s[0], &rc[0]);
        // The internal layer: each element times its diagonal entry, plus the sum of the elements,
        // written to the other buffer so that no result overwrites an input of its call.
        let sum = s[0].unreduced().add(s[1]).add(s[2]).add(s[3]);
        for ((x, d), out) in s.iter().zip(&INTERNAL_DIAGONAL_MINUS_ONE).zip(next.iter_mut()) {
            arith.mul_add(x.limbs(), d.limbs(), sum.limbs(), out.limbs_mut());
        }
        core::mem::swap(&mut s, &mut next);
    }
    for rc in last {
        full_round(&mut arith, &mut powers, s, rc);
    }
}
