//! The hiding kernel's verification key: commitments to its precomputed polynomials plus three
//! metadata fields (bb `NativeVerificationKey_`).
//!
//! From bb-ref `src/base/vk.rs`, for BN254 and the Poseidon2 transcript only.

use alloc::vec::Vec;

use avm_sim_crypto::{Fr, G1};

use crate::VerifyError;
use crate::codec::Transcriptable;

#[derive(Clone, Debug, PartialEq)]
pub struct Vk {
    pub log_circuit_size: Fr,
    pub num_public_inputs: Fr,
    pub pub_inputs_offset: Fr,
    pub comms: Vec<G1>,
}

impl Vk {
    pub fn num_fields(num_comms: usize) -> usize {
        3 + num_comms * G1::NUM_FIELDS
    }

    /// `[log_circuit_size, num_public_inputs, pub_inputs_offset, comm_0, ..., comm_{n-1}]`.
    pub fn to_fields(&self) -> Vec<Fr> {
        let mut out = Vec::with_capacity(Self::num_fields(self.comms.len()));
        out.extend([self.log_circuit_size, self.num_public_inputs, self.pub_inputs_offset]);
        for c in &self.comms {
            c.to_fields(&mut out);
        }
        out
    }

    pub fn from_fields(fields: &[Fr], num_comms: usize) -> Result<Vk, VerifyError> {
        if fields.len() != Self::num_fields(num_comms) {
            return Err(VerifyError::Malformed("VK has the wrong number of fields"));
        }
        // bb reads the three metadata fields as 64-bit integers.
        if fields[..3].iter().any(|f| f.to_u64().is_none()) {
            return Err(VerifyError::Malformed("VK metadata exceeds 64 bits"));
        }
        let comms = fields[3..]
            .chunks_exact(G1::NUM_FIELDS)
            .map(G1::from_fields)
            .collect::<Result<_, _>>()?;
        Ok(Vk {
            log_circuit_size: fields[0],
            num_public_inputs: fields[1],
            pub_inputs_offset: fields[2],
            comms,
        })
    }

    /// The VK hash; the first thing bound into every proof's transcript.
    pub fn hash(&self) -> Fr {
        let fields = self.to_fields();
        crate::stats::hash(fields.len());
        avm_sim_crypto::poseidon2::hash(&fields)
    }
}
