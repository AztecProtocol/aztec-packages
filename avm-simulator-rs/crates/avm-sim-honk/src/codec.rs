//! bb's `U256Codec`: every transcript element is one 32-byte big-endian word, a commitment two
//! (its coordinates), and the point at infinity `(0, 0)`. Decoding rejects a value not below its
//! field's modulus and a point not on the curve, where bb asserts.

use avm_sim_crypto::{Fq, Fr, G1};

use crate::VerifyError;

/// One field element of the encoding.
pub type Word = [u8; 32];

/// The words of `bytes`, as bb writes proofs, public inputs and VKs.
pub fn words(bytes: &[u8]) -> Result<&[Word], VerifyError> {
    let (words, rest) = bytes.as_chunks::<32>();
    if rest.is_empty() {
        Ok(words)
    } else {
        Err(VerifyError::Malformed("length is not a multiple of 32 bytes"))
    }
}

pub fn fr(word: &Word) -> Result<Fr, VerifyError> {
    Fr::from_be_bytes_canonical(word).ok_or(VerifyError::Malformed("scalar not canonical"))
}

pub fn fq(word: &Word) -> Result<Fq, VerifyError> {
    Fq::from_be_bytes_canonical(word).ok_or(VerifyError::Malformed("coordinate not canonical"))
}

pub fn u64_word(word: &Word) -> Result<u64, VerifyError> {
    let (high, low) = word.split_at(24);
    if high.iter().any(|b| *b != 0) {
        return Err(VerifyError::Malformed("integer exceeds 64 bits"));
    }
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(low);
    Ok(u64::from_be_bytes(bytes))
}

/// A BN254 G1 point from its two coordinate words; `(0, 0)` is the point at infinity.
pub fn g1(x: &Word, y: &Word) -> Result<G1, VerifyError> {
    let p = G1 { x: fq(x)?, y: fq(y)? };
    if p.is_infinity() || p.is_on_curve() {
        Ok(p)
    } else {
        Err(VerifyError::Malformed("point not on the curve"))
    }
}

pub fn g1_words(p: &G1) -> [Word; 2] {
    [p.x.to_be_bytes(), p.y.to_be_bytes()]
}

/// A Keccak-256 output as a scalar, reduced modulo `r` (bb `fr::from_bytes_reduced`).
pub fn fr_from_hash(hash: &[u8; 32]) -> Fr {
    let mut limbs = [0u64; 4];
    let (chunks, _) = hash.as_chunks::<8>();
    for (limb, chunk) in limbs.iter_mut().zip(chunks.iter().rev()) {
        *limb = u64::from_be_bytes(*chunk);
    }
    // r > 2^253, so at most five subtractions bring a 256-bit value below it.
    while !below(&limbs, &Fr::MODULUS_LIMBS) {
        limbs = subtract(&limbs, &Fr::MODULUS_LIMBS);
    }
    Fr::from_canonical_limbs(limbs).unwrap_or_default()
}

fn below(a: &[u64; 4], b: &[u64; 4]) -> bool {
    for i in (0..4).rev() {
        if a[i] != b[i] {
            return a[i] < b[i];
        }
    }
    false
}

fn subtract(a: &[u64; 4], b: &[u64; 4]) -> [u64; 4] {
    let mut out = [0u64; 4];
    let mut borrow = false;
    for i in 0..4 {
        let (d, b1) = a[i].overflowing_sub(b[i]);
        let (d, b2) = d.overflowing_sub(u64::from(borrow));
        out[i] = d;
        borrow = b1 || b2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_reduce_modulo_r() {
        assert_eq!(fr_from_hash(&[0; 32]), Fr::ZERO);
        let r_plus_5 = (Fr::ZERO - Fr::ONE).to_be_bytes();
        let mut word = r_plus_5;
        word[31] += 6;
        assert_eq!(fr_from_hash(&word), Fr::from_u64(5));
        assert_eq!(fr_from_hash(&[0xff; 32]), Fr::from_be_bytes_reduce(&[0xff; 32]));
    }

    #[test]
    fn points_decode() {
        let [x, y] = g1_words(&G1::GENERATOR);
        assert_eq!(g1(&x, &y), Ok(G1::GENERATOR));
        assert_eq!(g1(&[0; 32], &[0; 32]), Ok(G1::INFINITY));
        assert!(g1(&x, &x).is_err());
        assert!(fq(&[0xff; 32]).is_err());
        assert_eq!(u64_word(&Fr::from_u64(21).to_be_bytes()), Ok(21));
        assert!(u64_word(&[1; 32]).is_err());
    }
}
