//! The guest program: simulates a transaction from an encoded [`GuestInput`] and returns an encoded
//! [`GuestOutput`], both in the encoding of [`codec`].
//!
//! The guest does not read the hints: its DBs replay the answers that DBs answering from the hints
//! gave when the host simulated the transaction (see [`db_answers`]).
//!
//! **Unconstrained.** The simulation trusts those answers: it performs no Merkle, indexed-tree,
//! hashing or derivation checks. A proof of this program's execution only shows that the outputs
//! follow from whatever the answers claim. It must not be used as a sound zkVM guest until those
//! checks are added.
#![no_std]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)
)]

extern crate alloc;

pub mod codec;
pub mod db_answers;

use alloc::borrow::Cow;
use alloc::vec::Vec;

use advice::{Advisor, InPlace};
use avm_sim_core::types::{
    AvmProvingInputs, GasUsed, GlobalVariables, ProtocolContracts, PublicInputs, RevertCode,
    SimulationConfig, Tx, TxSimulationResult,
};
use avm_sim_core::{BatchBytecodes, Fr, SimulationError, simulate_fast_in_batch};
use db_answers::{DbAnswers, Replay};
use serde::{Deserialize, Serialize};

/// Advised values, for programs that bring their own [`advice::Advisor`] to
/// [`simulate_with_advisor`].
pub use avm_sim_core::crypto::advice;

/// The version of the [`GuestInput`] encoding this guest accepts.
pub const FORMAT_VERSION: u32 = 4;

/// The guest's input, encoded by [`encode_input`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GuestInput<'a> {
    pub format_version: u32,
    /// `collect_public_inputs` is ignored: the guest collects them, but in a batch
    /// ([`summarize_batch`]) for the first transaction only.
    pub config: SimulationConfig,
    pub global_variables: GlobalVariables,
    /// The transaction, without its contract deployment data: only the contract DB reads it.
    pub tx: Tx,
    pub protocol_contracts: ProtocolContracts,
    /// Encoded after the other fields as two lists of words (see [`decode_input`]).
    #[serde(skip)]
    pub db_answers: DbAnswers<'a>,
}

impl GuestInput<'_> {
    /// The input with its DB answers copied out of the words it was decoded from.
    pub fn into_owned(self) -> GuestInput<'static> {
        let DbAnswers { contract_db, merkle_db } = self.db_answers;
        GuestInput {
            db_answers: DbAnswers {
                contract_db: Cow::Owned(contract_db.into_owned()),
                merkle_db: Cow::Owned(merkle_db.into_owned()),
            },
            ..self
        }
    }
}

impl GuestInput<'static> {
    /// The input that simulates the transaction recorded in `inputs` (the input file of
    /// `bb-avm avm_simulate --avm-inputs`, decoded), with the recorded prover id unless `prover_id`
    /// replaces it. It simulates the transaction natively to record the answers of its DBs.
    pub fn from_proving_inputs(
        inputs: AvmProvingInputs,
        prover_id: Option<Fr>,
        skip_fee_enforcement: bool,
    ) -> Result<GuestInput<'static>, GuestError> {
        Self::from_proving_inputs_in_batch(
            inputs,
            prover_id,
            skip_fee_enforcement,
            &mut BatchBytecodes::new(),
        )
    }

    /// [`GuestInput::from_proving_inputs`] for a transaction of a batch, whose earlier
    /// transactions' inputs were made with the same `bytecodes`: its DB answers leave out the
    /// classes they retrieved (see [`db_answers::record_in_batch`]), so the guest must simulate it
    /// after them, with [`summarize_batch`] or [`simulate_transaction_in_batch`].
    pub fn from_proving_inputs_in_batch(
        inputs: AvmProvingInputs,
        prover_id: Option<Fr>,
        skip_fee_enforcement: bool,
        bytecodes: &mut BatchBytecodes,
    ) -> Result<GuestInput<'static>, GuestError> {
        let config = SimulationConfig {
            prover_id: prover_id.unwrap_or(inputs.public_inputs.prover_id),
            skip_fee_enforcement,
            collect_public_inputs: true,
        };
        let hints = inputs.hints;
        let db_answers = db_answers::record_in_batch(&hints, &config, bytecodes)
            .map_err(|_| GuestError::Encoding)?;
        let mut tx = hints.tx;
        tx.non_revertible_contract_deployment_data = Default::default();
        tx.revertible_contract_deployment_data = Default::default();
        Ok(GuestInput {
            format_version: FORMAT_VERSION,
            config,
            global_variables: hints.global_variables,
            tx,
            protocol_contracts: hints.protocol_contracts,
            db_answers,
        })
    }
}

/// The guest's result.
///
/// The public inputs follow from the DB answers, which the guest does not check (see the crate
/// documentation).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GuestOutput {
    pub revert_code: RevertCode,
    pub gas_used: GasUsed,
    pub public_inputs: PublicInputs,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuestError {
    /// The input is not an encoded `GuestInput`.
    InvalidInput,
    UnsupportedFormatVersion(u32),
    Simulation(SimulationError),
    /// A value could not be encoded.
    Encoding,
    /// The DB answers are not those of the simulation: one does not decode as the answer to its
    /// query, they run out, or some are left.
    DbAnswers,
}

impl GuestError {
    /// A numeric code for the error, for platforms that report a status word.
    pub fn code(&self) -> u32 {
        match self {
            GuestError::InvalidInput => 1,
            GuestError::UnsupportedFormatVersion(_) => 2,
            GuestError::Simulation(_) => 3,
            GuestError::Encoding => 4,
            GuestError::DbAnswers => 5,
        }
    }
}

/// Encodes `input`: its fields but the DB answers, then the contract DB's answers and the
/// world-state DB's answers, each as its length and its words.
pub fn encode_input(input: &GuestInput<'_>) -> Result<Vec<u8>, GuestError> {
    let mut words = codec::encode(input).map_err(|_| GuestError::Encoding)?;
    codec::encode_words(&mut words, &input.db_answers.contract_db);
    codec::encode_words(&mut words, &input.db_answers.merkle_db);
    Ok(codec::to_bytes(&words))
}

pub fn decode_output(bytes: &[u8]) -> Result<GuestOutput, GuestError> {
    let words = codec::from_bytes(bytes).map_err(|_| GuestError::InvalidInput)?;
    codec::decode(&words).map_err(|_| GuestError::InvalidInput)
}

/// The first stage of [`run`]: decodes a [`GuestInput`] from the words of an [`encode_input`]d
/// input and checks its format version. The DB answers are borrowed from `words`, not decoded:
/// each is decoded when its query asks for it.
pub fn decode_input(words: &[u64]) -> Result<GuestInput<'_>, GuestError> {
    let (mut input, rest): (GuestInput<'_>, _) =
        codec::decode_prefix(words).map_err(|_| GuestError::InvalidInput)?;
    if input.format_version != FORMAT_VERSION {
        return Err(GuestError::UnsupportedFormatVersion(input.format_version));
    }
    let (contract_db, rest) = codec::decode_words(rest).map_err(|_| GuestError::InvalidInput)?;
    let (merkle_db, rest) = codec::decode_words(rest).map_err(|_| GuestError::InvalidInput)?;
    if !rest.is_empty() {
        return Err(GuestError::InvalidInput);
    }
    input.db_answers =
        DbAnswers { contract_db: Cow::Borrowed(contract_db), merkle_db: Cow::Borrowed(merkle_db) };
    Ok(input)
}

/// The second stage of [`run`]: simulates the transaction of `input`, computing everything in
/// place.
pub fn simulate(input: &GuestInput<'_>) -> Result<GuestOutput, GuestError> {
    simulate_with_advisor(input, &InPlace)
}

/// [`simulate`], with the values that are cheaper to check than to compute coming through
/// `advisor` (see [`avm_sim_core::crypto::advice`]).
pub fn simulate_with_advisor(
    input: &GuestInput<'_>,
    advisor: &dyn Advisor,
) -> Result<GuestOutput, GuestError> {
    let result = simulate_transaction(input, advisor)?;
    Ok(output_of(result))
}

fn output_of(result: TxSimulationResult) -> GuestOutput {
    GuestOutput {
        revert_code: result.revert_code,
        gas_used: result.gas_used,
        public_inputs: result.public_inputs.unwrap_or_default(),
    }
}

/// The whole result of simulating the transaction of `input` against DBs that replay its answers,
/// of which [`simulate_with_advisor`] keeps the output.
pub fn simulate_transaction(
    input: &GuestInput<'_>,
    advisor: &dyn Advisor,
) -> Result<TxSimulationResult, GuestError> {
    simulate_transaction_in_batch(input, advisor, &mut BatchBytecodes::new())
}

/// [`simulate_transaction`] for the input of a transaction of a batch
/// ([`GuestInput::from_proving_inputs_in_batch`]), after the batch's earlier transactions, which
/// retrieved `bytecodes`.
pub fn simulate_transaction_in_batch(
    input: &GuestInput<'_>,
    advisor: &dyn Advisor,
    bytecodes: &mut BatchBytecodes,
) -> Result<TxSimulationResult, GuestError> {
    replay_in_batch(input, advisor, bytecodes, true)
}

/// [`simulate_transaction_in_batch`], which builds the public inputs only if
/// `collect_public_inputs`.
pub fn replay_in_batch(
    input: &GuestInput<'_>,
    advisor: &dyn Advisor,
    bytecodes: &mut BatchBytecodes,
    collect_public_inputs: bool,
) -> Result<TxSimulationResult, GuestError> {
    let config = SimulationConfig { collect_public_inputs, ..input.config };
    let mut contract_db = Replay::new(&input.db_answers.contract_db);
    let mut merkle_db = Replay::new(&input.db_answers.merkle_db);
    let result = simulate_fast_in_batch(
        &mut contract_db,
        &mut merkle_db,
        &config,
        &input.tx,
        &input.global_variables,
        &input.protocol_contracts,
        advisor,
        bytecodes,
    );
    if !(contract_db.complete() && merkle_db.complete()) {
        return Err(GuestError::DbAnswers);
    }
    result.map_err(GuestError::Simulation)
}

/// The last stage of [`run`]: encodes the output.
pub fn encode_output(output: &GuestOutput) -> Result<Vec<u8>, GuestError> {
    codec::encode(output).map(|words| codec::to_bytes(&words)).map_err(|_| GuestError::Encoding)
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

/// Decodes the words of each [`encode_input`]d input of a batch
/// ([`GuestInput::from_proving_inputs_in_batch`]) and simulates its transaction, in order, sharing
/// the retrieved bytecodes, and returns the summary ([`summarize_output`]) of the first
/// transaction's output. A batch such as a checkpoint has one output, not one per transaction, so
/// the other outputs are not summarized, and the other transactions do not build their public
/// inputs.
///
/// # Errors
///
/// [`GuestError::InvalidInput`] if there are no inputs, or the error of a decoding or a
/// simulation.
pub fn summarize_batch(
    inputs: &[&[u64]],
    advisor: &dyn Advisor,
) -> Result<[u8; SUMMARY_BYTES], GuestError> {
    let mut bytecodes = BatchBytecodes::new();
    let mut summary = None;
    for words in inputs {
        // The public inputs of a transaction in a batch are to be redesigned; until then, only the
        // first transaction, which the summary reports, builds them.
        let first = summary.is_none();
        let result = replay_in_batch(&decode_input(words)?, advisor, &mut bytecodes, first)?;
        if first {
            summary = Some(summarize_output(&output_of(result)));
        } else {
            // Nothing reads this result, so without `black_box` the compiler could drop its work.
            core::hint::black_box(result);
        }
    }
    summary.ok_or(GuestError::InvalidInput)
}

/// Runs the guest program on an encoded [`GuestInput`]: [`decode_input`], [`simulate`], then
/// [`encode_output`].
pub fn run(input: &[u8]) -> Result<Vec<u8>, GuestError> {
    let words = codec::from_bytes(input).map_err(|_| GuestError::InvalidInput)?;
    encode_output(&simulate(&decode_input(&words)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_input(format_version: u32) -> GuestInput<'static> {
        GuestInput {
            format_version,
            config: SimulationConfig::default(),
            global_variables: GlobalVariables::default(),
            tx: Tx::default(),
            protocol_contracts: ProtocolContracts::default(),
            db_answers: DbAnswers::default(),
        }
    }

    #[test]
    fn rejects_garbage_and_unknown_versions() {
        assert_eq!(run(&[0xff, 0xff]), Err(GuestError::InvalidInput));
        let bytes = encode_input(&empty_input(99)).unwrap_or_default();
        assert_eq!(run(&bytes), Err(GuestError::UnsupportedFormatVersion(99)));
    }

    #[test]
    fn the_prover_id_defaults_to_the_recorded_one() {
        let mut inputs = AvmProvingInputs::default();
        inputs.public_inputs.prover_id = Fr::from_u64(7);
        let input = GuestInput::from_proving_inputs(inputs.clone(), None, false).unwrap();
        assert_eq!(input.format_version, FORMAT_VERSION);
        assert_eq!(input.config.prover_id, Fr::from_u64(7));
        assert!(!input.config.skip_fee_enforcement);
        let input = GuestInput::from_proving_inputs(inputs, Some(Fr::from_u64(9)), true).unwrap();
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
        let bytes = encode_input(&empty_input(FORMAT_VERSION)).unwrap_or_default();
        assert_eq!(
            run(&bytes),
            Err(GuestError::Simulation(SimulationError::NoNonRevertibleNullifier))
        );
    }

    #[test]
    fn answers_left_over_are_rejected() {
        let mut input = empty_input(FORMAT_VERSION);
        input.db_answers.merkle_db = Cow::Owned(alloc::vec![0]);
        let bytes = encode_input(&input).unwrap_or_default();
        assert_eq!(run(&bytes), Err(GuestError::DbAnswers));
    }
}
