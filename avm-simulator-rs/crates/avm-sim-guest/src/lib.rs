//! The guest program: simulates a transaction from a postcard-encoded [`GuestInput`] and returns a
//! postcard-encoded [`GuestOutput`].
//!
//! **Unconstrained.** The simulation trusts its hints: it performs no Merkle, indexed-tree,
//! hashing or derivation checks. A proof of this program's execution only shows that the outputs
//! follow from whatever the hints claim. It must not be used as a sound zkVM guest until those
//! checks are added.
#![no_std]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)
)]

extern crate alloc;

use alloc::vec::Vec;

use avm_sim_core::types::{ExecutionHints, GasUsed, PublicInputs, RevertCode, SimulationConfig};
use avm_sim_core::{SimulationError, simulate_fast_with_hinted_dbs};
use serde::{Deserialize, Serialize};

/// The version of the [`GuestInput`] encoding this guest accepts.
pub const FORMAT_VERSION: u32 = 1;

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GuestInput {
    pub format_version: u32,
    /// `collect_public_inputs` is ignored: the guest always collects them.
    pub config: SimulationConfig,
    pub hints: ExecutionHints,
}

/// The guest's result.
///
/// The public inputs follow from the hints, which the guest does not check (see the crate
/// documentation).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GuestOutput {
    pub revert_code: RevertCode,
    pub gas_used: GasUsed,
    pub public_inputs: PublicInputs,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuestError {
    /// The input is not a postcard `GuestInput`.
    InvalidInput,
    UnsupportedFormatVersion(u32),
    Simulation(SimulationError),
    /// The output could not be encoded.
    Encoding,
}

impl GuestError {
    /// A numeric code for the error, for platforms that report a status word.
    pub fn code(&self) -> u32 {
        match self {
            GuestError::InvalidInput => 1,
            GuestError::UnsupportedFormatVersion(_) => 2,
            GuestError::Simulation(_) => 3,
            GuestError::Encoding => 4,
        }
    }
}

pub fn encode_input(input: &GuestInput) -> Result<Vec<u8>, GuestError> {
    postcard::to_allocvec(input).map_err(|_| GuestError::Encoding)
}

pub fn decode_output(bytes: &[u8]) -> Result<GuestOutput, GuestError> {
    postcard::from_bytes(bytes).map_err(|_| GuestError::InvalidInput)
}

/// Runs the guest program on a postcard-encoded [`GuestInput`].
pub fn run(input: &[u8]) -> Result<Vec<u8>, GuestError> {
    let input: GuestInput = postcard::from_bytes(input).map_err(|_| GuestError::InvalidInput)?;
    if input.format_version != FORMAT_VERSION {
        return Err(GuestError::UnsupportedFormatVersion(input.format_version));
    }
    let config = SimulationConfig { collect_public_inputs: true, ..input.config };
    let result =
        simulate_fast_with_hinted_dbs(&input.hints, &config).map_err(GuestError::Simulation)?;
    let output = GuestOutput {
        revert_code: result.revert_code,
        gas_used: result.gas_used,
        public_inputs: result.public_inputs.unwrap_or_default(),
    };
    postcard::to_allocvec(&output).map_err(|_| GuestError::Encoding)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_garbage_and_unknown_versions() {
        assert_eq!(run(&[0xff, 0xff]), Err(GuestError::InvalidInput));
        let input = GuestInput {
            format_version: 99,
            config: SimulationConfig::default(),
            hints: ExecutionHints::default(),
        };
        let bytes = encode_input(&input).unwrap_or_default();
        assert_eq!(run(&bytes), Err(GuestError::UnsupportedFormatVersion(99)));
    }

    #[test]
    fn a_transaction_without_nullifiers_cannot_be_simulated() {
        let input = GuestInput {
            format_version: FORMAT_VERSION,
            config: SimulationConfig::default(),
            hints: ExecutionHints::default(),
        };
        let bytes = encode_input(&input).unwrap_or_default();
        assert_eq!(
            run(&bytes),
            Err(GuestError::Simulation(SimulationError::NoNonRevertibleNullifier))
        );
    }
}
