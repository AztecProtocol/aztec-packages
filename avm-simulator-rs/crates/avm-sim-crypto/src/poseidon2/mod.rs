//! Poseidon2 over the BN254 scalar field with state width 4, and the sponge hash built on it.

mod params;

use crate::Fr;
use element::{Element, element};

const T: usize = 4;
const RATE: usize = 3;
const ROUNDS_F: usize = 8;
const ROUNDS_P: usize = 56;

/// The permutation computes in whichever form multiplies fastest. In software that is arkworks'
/// Montgomery form, since multiplying two [`Fr`] takes two Montgomery multiplications; the
/// conversions at either end cost a few multiplications against the permutation's ~490.
#[cfg(not(mul_mod_precompile))]
mod element {
    use crate::Fr;

    pub(super) type Element = ark_bn254::Fr;

    pub(super) const fn element(limbs: [u64; 4]) -> Element {
        ark_ff::Fp::new(ark_ff::BigInt(limbs))
    }

    pub(super) fn from_fr(v: Fr) -> Element {
        v.to_ark()
    }

    pub(super) fn to_fr(v: Element) -> Fr {
        Fr::from_ark(v)
    }
}

/// With a zkVM's precompile, [`Fr`] itself multiplies fastest.
#[cfg(mul_mod_precompile)]
mod element {
    use crate::Fr;

    pub(super) type Element = Fr;

    pub(super) const fn element(limbs: [u64; 4]) -> Element {
        Fr::from_canonical_limbs_const(limbs)
    }

    #[cfg(not(zkvm = "zisk"))]
    pub(super) fn from_fr(v: Fr) -> Element {
        v
    }

    #[cfg(not(zkvm = "zisk"))]
    pub(super) fn to_fr(v: Element) -> Fr {
        v
    }
}

#[cfg(not(mul_mod_precompile))]
use ark_ff::{AdditiveGroup as _, Field as _};

const fn row(limbs: [[u64; 4]; T]) -> [Element; T] {
    [element(limbs[0]), element(limbs[1]), element(limbs[2]), element(limbs[3])]
}

const INTERNAL_DIAGONAL_MINUS_ONE: [Element; T] = row(params::INTERNAL_MATRIX_DIAGONAL_MINUS_ONE);

const ROUND_CONSTANTS: [[Element; T]; ROUNDS_F + ROUNDS_P] = {
    let mut out = [[element([0; 4]); T]; ROUNDS_F + ROUNDS_P];
    let mut i = 0;
    while i < ROUNDS_F + ROUNDS_P {
        out[i] = row(params::ROUND_CONSTANTS[i]);
        i += 1;
    }
    out
};

/// Multiplication by the external MDS matrix
/// `[[5, 7, 1, 3], [4, 6, 1, 1], [1, 3, 5, 7], [1, 1, 4, 6]]` (`zisk.rs` computes it with the
/// precompile's multiply-add on ZisK).
#[cfg(not(zkvm = "zisk"))]
fn external_linear_layer(s: &mut [Element; T]) {
    let t0 = s[0] + s[1];
    let t1 = s[2] + s[3];
    let t2 = s[1].double() + t1;
    let t3 = s[3].double() + t0;
    let t4 = t1.double().double() + t3;
    let t5 = t0.double().double() + t2;
    let t6 = t3 + t5;
    let t7 = t2 + t4;
    *s = [t6, t5, t7, t4];
}

/// Multiplication by the internal matrix, the all-ones matrix plus a diagonal (`zisk.rs` computes
/// it in the precompile's multiply-add on ZisK).
#[cfg(not(zkvm = "zisk"))]
fn internal_linear_layer(s: &mut [Element; T]) {
    let sum = s[0] + s[1] + s[2] + s[3];
    for (x, d) in s.iter_mut().zip(INTERNAL_DIAGONAL_MINUS_ONE.iter()) {
        *x = *x * *d + sum;
    }
}

/// `x = (x + c)^5`.
#[cfg(not(mul_mod_precompile))]
fn add_constant_sbox(x: &mut Element, c: Element) {
    *x += c;
    let x2 = x.square();
    *x *= x2.square();
}

/// `x = (x + c)^5`. SP1's precompile multiplies the sum unreduced: it is below `2p`.
#[cfg(zkvm = "sp1")]
fn add_constant_sbox(x: &mut Element, c: Element) {
    let y = x.unreduced().add(c);
    let y2 = y.mul(y);
    *x = (y2 * y2).unreduced().mul(y);
}

#[cfg(not(zkvm = "zisk"))]
fn full_round(s: &mut [Element; T], rc: &[Element; T]) {
    for (x, c) in s.iter_mut().zip(rc.iter()) {
        add_constant_sbox(x, *c);
    }
    external_linear_layer(s);
}

#[cfg(zkvm = "zisk")]
mod zisk;
#[cfg(zkvm = "zisk")]
use zisk::permute;

#[cfg(not(zkvm = "zisk"))]
fn permute(state: &mut [Fr; T]) {
    let mut s = state.map(element::from_fr);
    external_linear_layer(&mut s);
    let (first, rest) = ROUND_CONSTANTS.split_at(ROUNDS_F / 2);
    let (partial, last) = rest.split_at(ROUNDS_P);
    for rc in first {
        full_round(&mut s, rc);
    }
    for rc in partial {
        add_constant_sbox(&mut s[0], rc[0]);
        internal_linear_layer(&mut s);
    }
    for rc in last {
        full_round(&mut s, rc);
    }
    *state = s.map(element::to_fr);
}

/// The Poseidon2 permutation.
pub fn permutation(input: [Fr; 4]) -> [Fr; 4] {
    let mut s = input;
    permute(&mut s);
    s
}

/// The Poseidon2 sponge hash: rate 3, capacity 1, with the input length (shifted left by 64 bits)
/// as the capacity IV. A partial final block is zero-padded.
pub fn hash(input: &[Fr]) -> Fr {
    let mut sponge = Sponge::new(input.len());
    for x in input {
        sponge.absorb(*x);
    }
    sponge.squeeze()
}

/// The sponge of [`hash`], absorbing its input one element at a time, so that an input computed
/// element by element is hashed without first being collected.
pub struct Sponge {
    state: [Fr; T],
    /// The elements absorbed into the current block.
    pending: usize,
    /// Whether any block has been permuted.
    permuted: bool,
}

impl Sponge {
    /// A sponge for an input of `len` elements, the length that [`hash`] puts in its IV. Absorbing
    /// any other number of elements gives a hash of a different IV.
    pub fn new(len: usize) -> Sponge {
        let mut state = [Fr::ZERO; T];
        state[RATE] = Fr::from_u128((len as u128) << 64);
        Sponge { state, pending: 0, permuted: false }
    }

    pub fn absorb(&mut self, x: Fr) {
        if let Some(s) = self.state.get_mut(self.pending) {
            *s += x;
        }
        self.pending += 1;
        if self.pending == RATE {
            permute(&mut self.state);
            self.pending = 0;
            self.permuted = true;
        }
    }

    pub fn squeeze(mut self) -> Fr {
        if self.pending > 0 || !self.permuted {
            permute(&mut self.state);
        }
        self.state[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fr(hex: &str) -> Fr {
        let mut bytes = [0u8; 32];
        let digits = hex.trim_start_matches("0x").as_bytes();
        for (i, pair) in digits.chunks(2).enumerate() {
            let s = core::str::from_utf8(pair).unwrap_or("00");
            bytes[i] = u8::from_str_radix(s, 16).unwrap_or(0);
        }
        Fr::from_be_bytes_reduce(&bytes)
    }

    #[test]
    fn permutation_test_vector() {
        let input = [Fr::from_u64(0), Fr::from_u64(1), Fr::from_u64(2), Fr::from_u64(3)];
        let expected = [
            fr("0x01bd538c2ee014ed5141b29e9ae240bf8db3fe5b9a38629a9647cf8d76c01737"),
            fr("0x239b62e7db98aa3a2a8f6a0d2fa1709e7a35959aa6c7034814d9daa90cbac662"),
            fr("0x04cbb44c61d928ed06808456bf758cbf0c18d1e15a7b6dbc8245fa7515d5e3cb"),
            fr("0x2e11c5cff2a22c64d01304b778d78f6998eff1ab73163a35603f54794c30847a"),
        ];
        assert_eq!(permutation(input), expected);
    }

    const BIG: &str = "9a807b615c4d3e2fa0b1c2d3e4f56789fedcba9876543210abcdef0123456789";

    #[test]
    fn permutation_consistency() {
        let x = fr(BIG);
        let expected = [
            fr("0x2bf1eaf87f7d27e8dc4056e9af975985bccc89077a21891d6c7b6ccce0631f95"),
            fr("0x0c01fa1b8d0748becafbe452c0cb0231c38224ea824554c9362518eebdd5701f"),
            fr("0x018555a8eb50cf07f64b019ebaf3af3c925c93e631f3ecd455db07bbb52bbdd3"),
            fr("0x0cbea457c91c22c6c31fd89afd2541efc2edf31736b9f721e823b2165c90fd41"),
        ];
        assert_eq!(permutation([x, x, x, x]), expected);
    }

    #[test]
    fn hash_consistency() {
        let x = fr(BIG);
        assert_eq!(
            hash(&[x, x, x, x]),
            fr("0x2f43a0f83b51a6f5fc839dea0ecec74947637802a579fa9841930a25a0bcec11")
        );
    }

    /// Absorbing blocks into a state initialised with the length IV, with the last block
    /// zero-padded, equals the hash.
    #[test]
    fn hash_matches_explicit_sponge() {
        for len in 0..10u64 {
            let input: alloc::vec::Vec<Fr> = (1..=len).map(Fr::from_u64).collect();
            let mut state = [Fr::ZERO, Fr::ZERO, Fr::ZERO, Fr::from_u128(u128::from(len) << 64)];
            let mut blocks: alloc::vec::Vec<[Fr; 3]> = input
                .chunks(3)
                .map(|c| {
                    let mut b = [Fr::ZERO; 3];
                    b[..c.len()].copy_from_slice(c);
                    b
                })
                .collect();
            if blocks.is_empty() {
                blocks.push([Fr::ZERO; 3]);
            }
            for b in blocks {
                for i in 0..3 {
                    state[i] += b[i];
                }
                state = permutation(state);
            }
            assert_eq!(hash(&input), state[0], "length {len}");
        }
    }
}
