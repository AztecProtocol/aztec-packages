//! The IPA check as an SP1 program (`aztec_ipa`). It reads the number of claims (8
//! little-endian bytes), then each claim with its IPA proof (`aztec_ipa::decode`), then the IPA
//! proof of the claims' fold, which may be empty, then the slopes of the folded claim's SRS MSM,
//! which may be empty too: given, its bucket additions take them (`aztec_crypto::advice::SlopeTape`)
//! instead of inverses. It verifies the claims, through their fold with
//! `aztec_ipa::verify_encoded_folded` if that proof is given, else one with `aztec_ipa::verify` and
//! several as one combination with `aztec_ipa::verify_combined`, and commits the claims' digest
//! (`aztec_ipa::digest`) as its public values. A claim that does not verify panics, so no valid
//! proof of the execution exists.
//!
//! The SRS points are compiled in. Field inverses come from SP1's `FD_FP_INV` hook (see
//! [`HookedInverses`]); other advised values are computed in SP1's unconstrained mode, as in the
//! other programs.
#![no_main]
sp1_zkvm::entrypoint!(main);

#[path = "../unconstrained.rs"]
mod unconstrained;
#[path = "../words.rs"]
mod words;

use aztec_crypto::advice::{Advisor, Request, SlopeTape};
use unconstrained::Unconstrained;

/// Field inverses from SP1's `FD_FP_INV` hook, which the executor computes natively when the
/// program writes the value and the modulus to that file descriptor, and returns through the hint
/// stream; the caller checks them. The MSM asks for hundreds of thousands of inverses, and an
/// unconstrained block for each would cost the executor far more than the program's own cycles:
/// a copy-on-write map of the guest's memory on every entry, and a software inverse run
/// instruction by instruction. Other requests go to [`Unconstrained`].
struct HookedInverses;

impl Advisor for HookedInverses {
    fn advise(&self, request: Request<'_>, out: &mut [u8], compute: &mut dyn FnMut(&mut [u8])) {
        Unconstrained.advise(request, out, compute);
    }

    /// The hook rejects a zero value by stopping the executor; callers ask only for the inverses
    /// of values that are not zero.
    fn inverse_mod(
        &self,
        value: &[u64; 4],
        modulus: &[u64; 4],
        _compute: &mut dyn FnMut() -> [u64; 4],
    ) -> [u64; 4] {
        // The hook reads the length of the integers, then the value and the modulus, all big-endian.
        let mut request = [0u8; 4 + 64];
        let (length, integers) = request.split_at_mut(4);
        length.copy_from_slice(&32u32.to_be_bytes());
        let limbs = value.iter().rev().chain(modulus.iter().rev());
        for (chunk, limb) in integers.chunks_exact_mut(8).zip(limbs) {
            chunk.copy_from_slice(&limb.to_be_bytes());
        }
        sp1_zkvm::io::write(sp1_zkvm::io::FD_FP_INV, &request);
        let inverse = sp1_zkvm::io::read_vec();
        let (words, rest) = inverse.as_chunks::<8>();
        assert!(words.len() == 4 && rest.is_empty(), "advice of the wrong size");
        core::array::from_fn(|i| u64::from_be_bytes(words[3 - i]))
    }
}

pub fn main() {
    let count = sp1_zkvm::io::read_vec();
    let count = u64::from_le_bytes(count.try_into().expect("the number of claims is not 8 bytes"));
    let claims: Vec<Vec<u8>> = (0..count).map(|_| sp1_zkvm::io::read_vec()).collect();
    let claims: Vec<&[u8]> = claims.iter().map(Vec::as_slice).collect();
    let folded_proof = sp1_zkvm::io::read_vec();
    let slopes = sp1_zkvm::io::read_vec();
    let (slopes, _) = words::as_words(&slopes).as_chunks::<4>();
    let digest = if folded_proof.is_empty() {
        aztec_ipa::verify_encoded(&claims, &HookedInverses)
    } else if slopes.is_empty() {
        aztec_ipa::verify_encoded_folded(&claims, &folded_proof, &HookedInverses)
    } else {
        let advisor = SlopeTape::new(&HookedInverses, slopes);
        aztec_ipa::verify_encoded_folded(&claims, &folded_proof, &advisor)
    }
    .unwrap_or_else(|e| panic!("IPA verification failed: {e:?}"));
    sp1_zkvm::io::commit_slice(&digest);
}
