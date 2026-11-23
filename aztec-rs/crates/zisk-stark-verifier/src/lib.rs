#![no_std]

extern crate alloc;

#[macro_use]
mod log;

pub mod blake3;
mod deep;
#[cfg(test)]
mod deep_tests;
pub mod fields;
mod keys;
mod layout;
mod multiproof;
mod proof;
mod replay;
mod stir;
mod verifier;

pub use keys::*;
pub use layout::*;
pub use multiproof::*;
pub use proof::*;
pub use stir::*;
pub use verifier::*;

/// The length a stage's proofs have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofSize {
    /// Every proof of the stage has this many bytes.
    Exact(usize),
    /// A Merkle multiproof: at most this many bytes.
    AtMost(usize),
}

impl ProofSize {
    /// Whether a proof of `bytes` bytes has an admissible length.
    pub fn admits(self, bytes: usize) -> bool {
        match self {
            ProofSize::Exact(n) => bytes == n,
            ProofSize::AtMost(n) => bytes > 0 && bytes <= n,
        }
    }
}

/// Words in a program key.
pub const PROGRAM_VK_LEN: usize = 4;

/// The leading public of a `vadcop_final` proof of a leaf (1) or an aggregate (0).
const IS_VADCOP_FINAL_PROOF: u64 = 1;

/// The Goldilocks prime.
const GOLDILOCKS_ORDER: u64 = 0xFFFF_FFFF_0000_0001;

/// Hash tag of blake3 in the saved layout.
const BLAKE3_TAG: u64 = 2;

/// The claimed `vadcop_final` key and the hash tag after the body of a saved proof.
const TAIL_WORDS: usize = 5;

/// The blake3 proving key's stage a saved proof is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// `vadcop_final`: 69 publics (a leading leaf flag), FRI.
    Final,
    /// `vadcop_final_compressed`: 68 publics, STIR and a Merkle multiproof.
    Compressed,
}

/// Verifies a proof in the saved flat layout without its seed trailer
/// (`[minimal][n_publics][publics][proof][vadcop_final_vk(4)][hash tag]`, u64 words) as
/// `zisk_verifier::verify_saved_words` does for `stage` under the release's blake3 key, and returns
/// the program key it proves. The key written after the body is untrusted and ignored, as there.
pub fn verify_saved_words(
    words: &[u64],
    stage: Stage,
) -> Result<[u64; PROGRAM_VK_LEN], &'static str> {
    match stage {
        Stage::Final => verify_final_words(words),
        Stage::Compressed => verify_compressed_words(words),
    }
}

/// [`verify_saved_words`] for [`Stage::Final`] alone: a guest that calls it links only that stage's
/// verifier.
pub fn verify_final_words(words: &[u64]) -> Result<[u64; PROGRAM_VK_LEN], &'static str> {
    verify_stage::<false>(words)
}

/// [`verify_saved_words`] for [`Stage::Compressed`] alone: a guest that calls it links only that
/// stage's verifier.
pub fn verify_compressed_words(words: &[u64]) -> Result<[u64; PROGRAM_VK_LEN], &'static str> {
    verify_stage::<true>(words)
}

fn verify_stage<const COMPRESSED: bool>(
    words: &[u64],
) -> Result<[u64; PROGRAM_VK_LEN], &'static str> {
    let (minimal, n_publics, vk) = if COMPRESSED {
        (1, 68, &VADCOP_FINAL_COMPRESSED_VK_BLAKE3)
    } else {
        (0, 69, &VADCOP_FINAL_VK_BLAKE3)
    };
    if words.len() < 2 + n_publics + TAIL_WORDS {
        return Err("truncated");
    }
    let (body, tail) = words.split_at(words.len() - TAIL_WORDS);
    if tail[TAIL_WORDS - 1] != BLAKE3_TAG {
        return Err("not a blake3 proof");
    }
    if body[0] != minimal {
        return Err("wrong stage");
    }
    if body[1] != n_publics as u64 {
        return Err("wrong number of publics");
    }
    let (publics, proof) = body[2..].split_at(n_publics);
    if publics.iter().any(|&w| w >= GOLDILOCKS_ORDER) {
        return Err("a public is not a canonical Goldilocks element");
    }
    let program = if COMPRESSED { publics } else { &publics[1..] };
    let (program_vk, outputs) = program.split_at(PROGRAM_VK_LEN);
    if COMPRESSED {
        if outputs.iter().any(|&w| w > u32::MAX as u64) {
            return Err("an output does not fit in u32");
        }
    } else {
        match publics[0] {
            IS_VADCOP_FINAL_PROOF => {
                if outputs.iter().any(|&w| w > u32::MAX as u64) {
                    return Err("a leaf output does not fit in u32");
                }
            }
            0 => {
                if program_vk != VADCOP_FINAL_VK_BLAKE3 {
                    return Err("an aggregate of another recurser");
                }
            }
            _ => return Err("leaf flag is not 0 or 1"),
        }
    }
    let (size, verify) = if COMPRESSED {
        (
            blake3::vadcop_final_compressed::proof_size(),
            blake3::vadcop_final_compressed::verify_u64 as fn(&[u64], &[u64]) -> bool,
        )
    } else {
        (
            blake3::vadcop_final::proof_size(),
            blake3::vadcop_final::verify_u64 as fn(&[u64], &[u64]) -> bool,
        )
    };
    if !size.admits(proof.len() * 8) {
        return Err("wrong proof length");
    }
    if !verify(&body[1..], vk) {
        return Err("STARK verification failed");
    }
    Ok(program_vk.try_into().unwrap())
}
