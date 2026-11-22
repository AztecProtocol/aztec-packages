//! Verifies one ZisK proof of the blake3 proving key's `vadcop_final` stage (the final STARK, FRI)
//! as a ZisK program, and commits the program VK it proves as its public output (four
//! little-endian u64 words).
//!
//! The input is one frame: the proof in the flat layout `cargo-zisk prove` saves, without its
//! seed trailer (`[minimal][n_publics][publics][proof][vadcop_final_vk(4)][hash tag]`, in u64
//! words). The program makes the checks `zisk_verifier::verify_saved_words` makes before the
//! STARK, for this stage, and then verifies the STARK under the release's key. Anything else
//! panics, so no proof of the execution exists.
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;
#[path = "../words.rs"]
mod words;

use zisk_verifier::blake3::vadcop_final;
use zisk_verifier::{
    IS_VADCOP_FINAL_PROOF, PROGRAM_VK_LEN, VADCOP_FINAL_VK_BLAKE3, expected_n_publics, hash_tag,
    program_publics, publics_are_canonical,
};

/// The claimed vadcop_final key and the hash tag after the body.
const TAIL_WORDS: usize = 5;

fn main() {
    let words = words::as_words(ziskos::io::read_slice());
    let n_publics = expected_n_publics(false);
    assert!(words.len() >= 2 + n_publics + TAIL_WORDS, "ZisK proof rejected: truncated");
    let (body, tail) = words.split_at(words.len() - TAIL_WORDS);
    assert_eq!(Some(tail[TAIL_WORDS - 1]), hash_tag("blake3"), "ZisK proof rejected: not blake3");
    assert_eq!(body[0], 0, "ZisK proof rejected: a compressed proof");
    assert_eq!(body[1], n_publics as u64, "ZisK proof rejected: wrong number of publics");
    let (publics, proof) = body[2..].split_at(n_publics);
    assert!(publics_are_canonical(publics), "ZisK proof rejected: non-canonical public");

    let (program_vk, outputs) = program_publics(publics).split_at(PROGRAM_VK_LEN);
    match publics[0] {
        IS_VADCOP_FINAL_PROOF => assert!(
            outputs.iter().all(|&w| w <= u32::MAX as u64),
            "ZisK proof rejected: a leaf output does not fit in u32"
        ),
        0 => assert_eq!(
            program_vk, VADCOP_FINAL_VK_BLAKE3,
            "ZisK proof rejected: an aggregate of another recurser"
        ),
        flag => panic!("ZisK proof rejected: leaf flag {flag}"),
    }
    assert!(
        vadcop_final::proof_size().admits(proof.len() * 8),
        "ZisK proof rejected: wrong proof length"
    );

    assert!(
        vadcop_final::verify_u64(&body[1..], &VADCOP_FINAL_VK_BLAKE3),
        "ZisK proof rejected: STARK verification failed"
    );
    for word in program_vk {
        ziskos::io::commit_slice(&word.to_le_bytes());
    }
}
