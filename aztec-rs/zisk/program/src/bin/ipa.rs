//! The IPA check as a ZisK program (`aztec_ipa`). It reads the number of claims, then each claim
//! with its IPA proof (`aztec_ipa::decode`), then the IPA proof of the claims' fold, which may be
//! empty, then the slopes of the folded claim's SRS MSM, which may be empty too: given, its bucket
//! additions take them (`aztec_crypto::advice::SlopeTape`) instead of inverses. It verifies the claims, through their fold with `aztec_ipa::verify_folded` if that
//! proof is given, else one with `aztec_ipa::verify` and several as one combination with
//! `aztec_ipa::verify_combined`, and commits the claims' digest (`aztec_ipa::digest`) as its
//! public output. A claim that does not verify panics, so no valid
//! proof of the execution exists.
//!
//! The SRS points are compiled in. Field inverses come from ZisK's free calls, as in the other
//! programs.
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[path = "../free_calls.rs"]
mod free_calls;
#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;
#[path = "../words.rs"]
mod words;

use aztec_crypto::advice::SlopeTape;
use free_calls::FreeCalls;

fn main() {
    let count = ziskos::io::read_slice();
    let count = u64::from_le_bytes(count.try_into().expect("the number of claims is not 8 bytes"));
    let claims: Vec<&[u8]> = (0..count).map(|_| ziskos::io::read_slice()).collect();
    let folded_proof = ziskos::io::read_slice();
    let (slopes, _) = words::as_words(ziskos::io::read_slice()).as_chunks::<4>();
    let digest = if folded_proof.is_empty() {
        aztec_ipa::verify_encoded(&claims, &FreeCalls)
    } else if slopes.is_empty() {
        aztec_ipa::verify_encoded_folded(&claims, folded_proof, &FreeCalls)
    } else {
        let advisor = SlopeTape::new(&FreeCalls, slopes);
        aztec_ipa::verify_encoded_folded(&claims, folded_proof, &advisor)
    }
    .unwrap_or_else(|e| panic!("IPA verification failed: {e:?}"));
    ziskos::io::commit_slice(&digest);
}
