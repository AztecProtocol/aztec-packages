//! The verifier against ZisK's own (`zisk_verifier`) on a ZisK proof of each blake3 stage: both
//! accept the proof and return its program key, and both reject the same tampered variants.

use zisk_stark_verifier::{Stage, verify_saved_words};

const FINAL: &[u8] = include_bytes!("../../../testdata/zisk-recursion/vadcop_final.proof");
const COMPRESSED: &[u8] =
    include_bytes!("../../../testdata/zisk-recursion/vadcop_final_compressed.proof");

/// The flat proof words without the seed trailer.
fn flat_words(bytes: &[u8]) -> Vec<u64> {
    let mut words: Vec<u64> =
        bytes.chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
    if words.last() == Some(&u64::from_le_bytes(*b"ZISKSEED")) {
        words.truncate(words.len() - 5);
    }
    words
}

fn reference(words: &[u64], stage: Stage) -> Option<[u64; 4]> {
    let vk = match stage {
        Stage::Final => zisk_verifier::VADCOP_FINAL_VK_BLAKE3,
        Stage::Compressed => zisk_verifier::VADCOP_FINAL_COMPRESSED_VK_BLAKE3,
    };
    zisk_verifier::verify_saved_words(words, &vk, None).ok().map(|v| v.program_vk)
}

/// Both verifiers return the same answer on `words`.
fn agree(words: &[u64], stage: Stage) -> Option<[u64; 4]> {
    let ours = verify_saved_words(words, stage).ok();
    assert_eq!(ours, reference(words, stage), "verifiers disagree");
    ours
}

fn tamper(words: &[u64], at: usize, xor: u64) -> Vec<u64> {
    let mut t = words.to_vec();
    t[at] ^= xor;
    t
}

fn check_stage(bytes: &[u8], stage: Stage, n_publics: usize) {
    let words = flat_words(bytes);
    let vk = agree(&words, stage).expect("the proof verifies");
    assert_eq!(
        vk,
        [8996958355639144401, 13599972763968789587, 16634679497966513966, 3268567568352971061]
    );

    let proof_start = 2 + n_publics;
    let proof_end = words.len() - 5;
    for at in [proof_start, proof_start + 1000, (proof_start + proof_end) / 2, proof_end - 1] {
        assert_eq!(agree(&tamper(&words, at, 1), stage), None, "proof word {at}");
    }
    let public = 2 + n_publics - 1;
    assert_eq!(agree(&tamper(&words, public, 1), stage), None, "last public");
    let first_vk_word = 2 + usize::from(stage == Stage::Final);
    assert_eq!(agree(&tamper(&words, first_vk_word, 1), stage), None, "program key");

    let other = match stage {
        Stage::Final => Stage::Compressed,
        Stage::Compressed => Stage::Final,
    };
    assert_eq!(agree(&words, other), None, "the proof is of the other stage");
}

#[test]
fn the_final_stage_proof_verifies_and_tampered_ones_do_not() {
    check_stage(FINAL, Stage::Final, 69);
}

#[test]
fn the_compressed_stage_proof_verifies_and_tampered_ones_do_not() {
    check_stage(COMPRESSED, Stage::Compressed, 68);
}
