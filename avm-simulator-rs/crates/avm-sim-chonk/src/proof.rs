//! The layout of a Chonk proof (bb `ChonkProof`): five segments in one vector of field elements.
//!
//! From bb-ref `src/chonk/proof.rs`.

use alloc::vec::Vec;

use avm_sim_crypto::{Fr, G1};

use crate::VerifyError;
use crate::codec::Transcriptable;
use crate::flavor::Layout;
use crate::merge::MERGE_PROOF_SIZE;

/// bb `ECCVMFlavor::PROOF_LENGTH` and `TRIPLE_IPA_PROOF_LENGTH`.
pub const ECCVM_PROOF_LENGTH: usize = 556;
pub const TRIPLE_IPA_PROOF_LENGTH: usize = 70;
/// bb `TranslatorFlavor::COMMITTED_SUMCHECK_PROOF_LENGTH + MegaZKFlavor::NUM_ALL_ENTITIES`.
pub const JOINT_PROOF_LENGTH: usize = 478;
const FIXED_LENGTH: usize =
    MERGE_PROOF_SIZE + ECCVM_PROOF_LENGTH + TRIPLE_IPA_PROOF_LENGTH + JOINT_PROOF_LENGTH;

/// The number of fields in the MegaZK Oink proof beyond the public inputs
/// (bb `ProofLength::Oink<MegaZKFlavor>::LENGTH_WITHOUT_PUB_INPUTS`).
pub const fn mega_zk_oink_length_without_public_inputs() -> usize {
    (Layout::NUM_WITNESS + Layout::NUM_MASKING) * G1::NUM_FIELDS
}

/// bb `ChonkProof::PROOF_LENGTH_WITHOUT_PUB_INPUTS`.
pub const fn proof_length_without_pub_inputs() -> usize {
    mega_zk_oink_length_without_public_inputs() + FIXED_LENGTH
}

/// The five segments of a proof, borrowed from its field elements.
#[derive(Clone, Copy, Debug)]
pub struct ChonkProof<'a> {
    /// Hiding kernel Oink (public inputs and witness commitments).
    pub hiding_oink_proof: &'a [Fr],
    pub merge_proof: &'a [Fr],
    pub eccvm_proof: &'a [Fr],
    pub ipa_proof: &'a [Fr],
    /// Translator Oink, joint sumcheck and joint PCS.
    pub joint_proof: &'a [Fr],
}

impl<'a> ChonkProof<'a> {
    /// The Oink proof takes whatever is not accounted for by the fixed-size segments.
    pub fn from_fields(fields: &'a [Fr]) -> Result<ChonkProof<'a>, VerifyError> {
        if fields.len() < proof_length_without_pub_inputs() {
            return Err(VerifyError::Malformed("proof too short"));
        }
        let (hiding_oink_proof, rest) = fields.split_at(fields.len() - FIXED_LENGTH);
        let (merge_proof, rest) = rest.split_at(MERGE_PROOF_SIZE);
        let (eccvm_proof, rest) = rest.split_at(ECCVM_PROOF_LENGTH);
        let (ipa_proof, joint_proof) = rest.split_at(TRIPLE_IPA_PROOF_LENGTH);
        Ok(ChonkProof { hiding_oink_proof, merge_proof, eccvm_proof, ipa_proof, joint_proof })
    }
}

/// Field elements as bb writes them, 32 big-endian bytes each; each must be below the modulus.
pub fn fields_from_bytes(bytes: &[u8]) -> Result<Vec<Fr>, VerifyError> {
    let (chunks, rest) = bytes.as_chunks::<32>();
    if !rest.is_empty() {
        return Err(VerifyError::Malformed("length is not a multiple of 32 bytes"));
    }
    chunks
        .iter()
        .map(|c| {
            Fr::from_be_bytes_canonical(c)
                .ok_or(VerifyError::Malformed("field element not canonical"))
        })
        .collect()
}
