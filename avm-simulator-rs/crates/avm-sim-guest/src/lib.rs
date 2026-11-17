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

use advice::{Advisor, InPlace};
use avm_sim_core::types::{
    AvmProvingInputs, ExecutionHints, GasUsed, PublicInputs, RevertCode, SimulationConfig,
};
use avm_sim_core::{Fr, SimulationError, simulate_fast_with_hinted_dbs_and_advisor};
use serde::{Deserialize, Serialize};

/// Advised values, for programs that bring their own [`advice::Advisor`] to
/// [`simulate_with_advisor`].
pub use avm_sim_core::crypto::advice;

/// The version of the [`GuestInput`] encoding this guest accepts.
pub const FORMAT_VERSION: u32 = 1;

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GuestInput {
    pub format_version: u32,
    /// `collect_public_inputs` is ignored: the guest always collects them.
    pub config: SimulationConfig,
    pub hints: ExecutionHints,
}

impl GuestInput {
    /// The input that simulates the transaction recorded in `inputs` (the input file of
    /// `bb-avm avm_simulate --avm-inputs`, decoded), with the recorded prover id unless `prover_id`
    /// replaces it.
    pub fn from_proving_inputs(
        inputs: AvmProvingInputs,
        prover_id: Option<Fr>,
        skip_fee_enforcement: bool,
    ) -> GuestInput {
        GuestInput {
            format_version: FORMAT_VERSION,
            config: SimulationConfig {
                prover_id: prover_id.unwrap_or(inputs.public_inputs.prover_id),
                skip_fee_enforcement,
                collect_public_inputs: true,
            },
            hints: inputs.hints,
        }
    }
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

/// The first stage of [`run`]: decodes a postcard [`GuestInput`] and checks its format version.
pub fn decode_input(bytes: &[u8]) -> Result<GuestInput, GuestError> {
    let input: GuestInput = postcard::from_bytes(bytes).map_err(|_| GuestError::InvalidInput)?;
    if input.format_version != FORMAT_VERSION {
        return Err(GuestError::UnsupportedFormatVersion(input.format_version));
    }
    Ok(input)
}

/// The second stage of [`run`]: simulates the transaction of `input`, computing everything in
/// place.
pub fn simulate(input: &GuestInput) -> Result<GuestOutput, GuestError> {
    simulate_with_advisor(input, &InPlace)
}

/// [`simulate`], with the values that are cheaper to check than to compute coming through
/// `advisor` (see [`avm_sim_core::crypto::advice`]).
pub fn simulate_with_advisor(
    input: &GuestInput,
    advisor: &dyn Advisor,
) -> Result<GuestOutput, GuestError> {
    let config = SimulationConfig { collect_public_inputs: true, ..input.config };
    let result = simulate_fast_with_hinted_dbs_and_advisor(&input.hints, &config, advisor)
        .map_err(GuestError::Simulation)?;
    Ok(GuestOutput {
        revert_code: result.revert_code,
        gas_used: result.gas_used,
        public_inputs: result.public_inputs.unwrap_or_default(),
    })
}

/// The last stage of [`run`]: encodes the output with postcard.
pub fn encode_output(output: &GuestOutput) -> Result<Vec<u8>, GuestError> {
    postcard::to_allocvec(output).map_err(|_| GuestError::Encoding)
}

/// The size of a [`summarize_output`] result.
pub const SUMMARY_BYTES: usize = 88;

/// The base of the summary's fingerprint polynomial; any constant above the inputs' small values.
const FINGERPRINT_BASE: Fr = Fr::from_canonical_limbs_const([0x9e37_79b9_7f4a_7c15, 0, 0, 0]);

/// A short summary of `output`, to compare two runs of the guest without encoding the whole output.
///
/// It holds, little-endian: the revert code (`u32`); the total, teardown, public and billed gas (L2
/// then DA, `u32` each); the four side-effect array lengths and the public log length (`u32` each);
/// then a fingerprint of the end tree snapshots, the side effects, the public log payload, the
/// transaction fee and the reverted flag (32 bytes, big-endian). The fingerprint evaluates those
/// values as a polynomial at a fixed point: it catches accidental differences, not chosen ones.
pub fn summarize_output(output: &GuestOutput) -> [u8; SUMMARY_BYTES] {
    let pi = &output.public_inputs;
    let data = &pi.accumulated_data;
    let lengths = &pi.accumulated_data_array_lengths;
    let gas = &output.gas_used;
    let words = [
        output.revert_code as u32,
        gas.total_gas.l2_gas,
        gas.total_gas.da_gas,
        gas.teardown_gas.l2_gas,
        gas.teardown_gas.da_gas,
        gas.public_gas.l2_gas,
        gas.public_gas.da_gas,
        gas.billed_gas.l2_gas,
        gas.billed_gas.da_gas,
        lengths.note_hashes,
        lengths.nullifiers,
        lengths.l2_to_l1_msgs,
        lengths.public_data_writes,
        data.public_logs.length,
    ];

    let mut fingerprint = Fr::ZERO;
    let mut absorb = |v: Fr| fingerprint = fingerprint * FINGERPRINT_BASE + v;
    let snapshots = &pi.end_tree_snapshots;
    for tree in [
        &snapshots.l1_to_l2_message_tree,
        &snapshots.note_hash_tree,
        &snapshots.nullifier_tree,
        &snapshots.public_data_tree,
    ] {
        absorb(tree.root);
        absorb(Fr::from_u64(tree.next_available_leaf_index));
    }
    data.note_hashes.iter().chain(data.nullifiers.iter()).for_each(|v| absorb(*v));
    for msg in data.l2_to_l1_msgs.iter() {
        absorb(msg.message.recipient);
        absorb(msg.message.content);
        absorb(msg.contract_address);
    }
    for write in data.public_data_writes.iter() {
        absorb(write.leaf_slot);
        absorb(write.value);
    }
    let log_fields = usize::try_from(data.public_logs.length).unwrap_or(usize::MAX);
    data.public_logs.payload.iter().take(log_fields).for_each(|v| absorb(*v));
    absorb(pi.transaction_fee);
    absorb(Fr::from_bool(pi.reverted));

    let mut summary = [0u8; SUMMARY_BYTES];
    let (head, tail) = summary.split_at_mut(4 * words.len());
    for (chunk, word) in head.chunks_exact_mut(4).zip(words) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    tail.copy_from_slice(&fingerprint.to_be_bytes());
    summary
}

/// Runs the guest program on a postcard-encoded [`GuestInput`]: [`decode_input`], [`simulate`],
/// then [`encode_output`].
pub fn run(input: &[u8]) -> Result<Vec<u8>, GuestError> {
    encode_output(&simulate(&decode_input(input)?)?)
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
    fn the_prover_id_defaults_to_the_recorded_one() {
        let mut inputs = AvmProvingInputs::default();
        inputs.public_inputs.prover_id = Fr::from_u64(7);
        let input = GuestInput::from_proving_inputs(inputs.clone(), None, false);
        assert_eq!(input.format_version, FORMAT_VERSION);
        assert_eq!(input.config.prover_id, Fr::from_u64(7));
        assert!(!input.config.skip_fee_enforcement);
        let input = GuestInput::from_proving_inputs(inputs, Some(Fr::from_u64(9)), true);
        assert_eq!(input.config.prover_id, Fr::from_u64(9));
        assert!(input.config.skip_fee_enforcement);
    }

    #[test]
    fn the_summary_reflects_counts_and_values() {
        let output = GuestOutput {
            revert_code: RevertCode::AppLogicReverted,
            gas_used: GasUsed::default(),
            public_inputs: PublicInputs::default(),
        };
        let summary = summarize_output(&output);
        assert_eq!(summary.get(..4), Some(&1u32.to_le_bytes()[..]));

        let mut changed = output.clone();
        if let Some(n) = changed.public_inputs.accumulated_data.note_hashes.get_mut(3) {
            *n = Fr::from_u64(5);
        }
        assert_ne!(summarize_output(&changed), summary);
        let mut changed = output.clone();
        changed.gas_used.billed_gas.da_gas = 7;
        assert_ne!(summarize_output(&changed), summary);
        assert_eq!(summarize_output(&output.clone()), summary);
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
