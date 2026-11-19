//! The verification key of UltraKeccakFlavor (bb `NativeVerificationKey_` with `U256Codec`): three
//! metadata words and the commitments to the 28 precomputed polynomials, in layout order. Its hash
//! is Keccak-256 of those words, reduced modulo `r`.

use avm_sim_crypto::{Fr, G1, keccak256};

use crate::VerifyError;
use crate::codec::{fr_from_hash, g1, u64_word, words};
use crate::flavor::NUM_PRECOMPUTED;

/// The number of words of a VK.
pub const VK_WORDS: usize = 3 + 2 * NUM_PRECOMPUTED;

/// The largest circuit size this verifier accepts: bb's `CONST_PROOF_SIZE_LOG_N`, the size its
/// Poseidon2 rollup proofs are padded to.
pub const MAX_LOG_CIRCUIT_SIZE: u64 = 25;

#[derive(Clone, Debug, PartialEq)]
pub struct Vk {
    pub log_circuit_size: u64,
    pub num_public_inputs: u64,
    pub pub_inputs_offset: u64,
    pub comms: [G1; NUM_PRECOMPUTED],
}

/// A VK and its hash, which binds every proof's transcript. Hashing a VK once serves every proof
/// verified against it.
#[derive(Clone, Debug, PartialEq)]
pub struct HonkVk {
    pub vk: Vk,
    pub hash: Fr,
}

impl HonkVk {
    /// From bb's `vk` file: the VK's words, 32 big-endian bytes each.
    pub fn from_bytes(bytes: &[u8]) -> Result<HonkVk, VerifyError> {
        let w = words(bytes)?;
        if w.len() != VK_WORDS {
            return Err(VerifyError::Malformed("VK has the wrong number of words"));
        }
        let log_circuit_size = u64_word(&w[0])?;
        if !(1..=MAX_LOG_CIRCUIT_SIZE).contains(&log_circuit_size) {
            return Err(VerifyError::Malformed("VK circuit size out of range"));
        }
        let mut comms = [G1::INFINITY; NUM_PRECOMPUTED];
        let (pairs, _) = w[3..].as_chunks::<2>();
        for (c, [x, y]) in comms.iter_mut().zip(pairs) {
            *c = g1(x, y)?;
        }
        let vk = Vk {
            log_circuit_size,
            num_public_inputs: u64_word(&w[1])?,
            pub_inputs_offset: u64_word(&w[2])?,
            comms,
        };
        // Every word decoded canonically, so the bytes are the VK's serialization.
        crate::stats::keccak(bytes.len());
        Ok(HonkVk { vk, hash: fr_from_hash(&keccak256(bytes)) })
    }
}
