//! Poseidon2 over the BN254 scalar field with state width 4, and the sponge hash built on it.

mod params;

use ark_ff::{AdditiveGroup, Field};

use crate::Fr;

type F = ark_bn254::Fr;

const T: usize = 4;
const RATE: usize = 3;
const ROUNDS_F: usize = 8;
const ROUNDS_P: usize = 56;

const fn to_field(limbs: [u64; 4]) -> F {
    Fr::from_canonical_limbs_const(limbs).0
}

const fn to_field_row(row: [[u64; 4]; 4]) -> [F; 4] {
    [to_field(row[0]), to_field(row[1]), to_field(row[2]), to_field(row[3])]
}

const INTERNAL_DIAGONAL_MINUS_ONE: [F; T] =
    to_field_row(params::INTERNAL_MATRIX_DIAGONAL_MINUS_ONE);

const ROUND_CONSTANTS: [[F; T]; ROUNDS_F + ROUNDS_P] = {
    let mut out = [[F::new(ark_ff::BigInt::new([0; 4])); T]; ROUNDS_F + ROUNDS_P];
    let mut i = 0;
    while i < ROUNDS_F + ROUNDS_P {
        out[i] = to_field_row(params::ROUND_CONSTANTS[i]);
        i += 1;
    }
    out
};

/// Multiplication by the external MDS matrix
/// `[[5, 7, 1, 3], [4, 6, 1, 1], [1, 3, 5, 7], [1, 1, 4, 6]]`.
fn external_linear_layer(s: &mut [F; T]) {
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

fn internal_linear_layer(s: &mut [F; T]) {
    let sum = s[0] + s[1] + s[2] + s[3];
    for (x, d) in s.iter_mut().zip(INTERNAL_DIAGONAL_MINUS_ONE.iter()) {
        *x = *x * d + sum;
    }
}

fn sbox(x: &mut F) {
    let x2 = x.square();
    *x *= x2.square();
}

fn full_round(s: &mut [F; T], rc: &[F; T]) {
    for (x, c) in s.iter_mut().zip(rc.iter()) {
        *x += c;
        sbox(x);
    }
    external_linear_layer(s);
}

fn permute(s: &mut [F; T]) {
    external_linear_layer(s);
    let (first, rest) = ROUND_CONSTANTS.split_at(ROUNDS_F / 2);
    let (partial, last) = rest.split_at(ROUNDS_P);
    for rc in first {
        full_round(s, rc);
    }
    for rc in partial {
        s[0] += rc[0];
        sbox(&mut s[0]);
        internal_linear_layer(s);
    }
    for rc in last {
        full_round(s, rc);
    }
}

/// The Poseidon2 permutation.
pub fn permutation(input: [Fr; 4]) -> [Fr; 4] {
    let mut s = input.map(|x| x.0);
    permute(&mut s);
    s.map(Fr)
}

/// The Poseidon2 sponge hash: rate 3, capacity 1, with the input length (shifted left by 64 bits)
/// as the capacity IV. A partial final block is zero-padded.
pub fn hash(input: &[Fr]) -> Fr {
    let mut state = [F::from(0u64); T];
    state[RATE] = F::from((input.len() as u128) << 64);
    let mut chunks = input.chunks(RATE).peekable();
    if chunks.peek().is_none() {
        permute(&mut state);
    }
    for chunk in chunks {
        for (s, x) in state.iter_mut().zip(chunk.iter()) {
            *s += x.0;
        }
        permute(&mut state);
    }
    Fr(state[0])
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
