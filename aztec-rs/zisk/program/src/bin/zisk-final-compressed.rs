//! Verifies one ZisK proof of the blake3 proving key's compressed stage (`vadcop_final_compressed`:
//! STIR, a Merkle multiproof; `cargo-zisk prove|wrap --minimal`) as a ZisK program, and commits
//! the program VK it proves as its public output (four little-endian u64 words).
//!
//! The input is one frame: the proof in the flat layout `cargo-zisk prove` saves, without its
//! seed trailer (`[minimal][n_publics][publics][proof][vadcop_final_vk(4)][hash tag]`, in u64
//! words). Through `zisk-stark-verifier`, an optimized copy of ZisK's verifier, the program makes
//! the checks `zisk_verifier::verify_saved_words` makes before the STARK, for this stage (the
//! compressed stage has no leaf flag and no aggregates, and every output is a u32), and then
//! verifies the STARK under the compressed stage's key. Anything else panics, so no proof of the
//! execution exists.
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;
#[path = "../words.rs"]
mod words;

use zisk_stark_verifier::verify_compressed_words;

fn main() {
    let words = words::as_words(ziskos::io::read_slice());
    let program_vk = verify_compressed_words(words)
        .unwrap_or_else(|e| panic!("ZisK proof rejected: {e}"));
    for word in program_vk {
        ziskos::io::commit_slice(&word.to_le_bytes());
    }
}
