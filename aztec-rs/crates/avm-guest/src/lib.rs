//! One public transaction's simulation input inside an epoch ([`PublicSimulationInput`]), and the
//! encoding ([`codec`]) the epoch's frames use for it and for the rest of the epoch's words.
//!
//! The epoch's simulation does not read the AVM hints: its contract DB replays the answers that a
//! DB answering from the hints gave when the host simulated the transaction (see [`db_answers`]).
//!
//! **Unconstrained.** The contract DB's answers are trusted here; the epoch program checks every
//! instance and class they give.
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

use avm_simulator::{BatchCache, SimulationError};
use aztec_core::Fr;
use aztec_core::types::{
    AvmProvingInputs, GlobalVariables, ProtocolContracts, SimulationConfig, Tx,
};
use db_answers::DbAnswers;
use serde::{Deserialize, Serialize};

/// The version of the [`PublicSimulationInput`] encoding.
pub const FORMAT_VERSION: u32 = 6;

/// The input that simulates one public transaction in an epoch, encoded by [`encode_input`].
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PublicSimulationInput<'a> {
    pub format_version: u32,
    /// The configuration the DB answers were recorded with, and are replayed with: with
    /// `collect_public_inputs`, the answers hold the trees' roots.
    pub config: SimulationConfig,
    pub global_variables: GlobalVariables,
    /// The transaction, without its contract deployment data: only the contract DB reads it.
    pub tx: Tx,
    pub protocol_contracts: ProtocolContracts,
    /// Encoded after the other fields as two lists of words (see [`decode_input`]).
    #[serde(skip)]
    pub db_answers: DbAnswers<'a>,
}

impl PublicSimulationInput<'_> {
    /// The input with its DB answers copied out of the words it was decoded from.
    pub fn into_owned(self) -> PublicSimulationInput<'static> {
        let DbAnswers { contract_db, merkle_db } = self.db_answers;
        PublicSimulationInput {
            db_answers: DbAnswers {
                contract_db: Cow::Owned(contract_db.into_owned()),
                merkle_db: Cow::Owned(merkle_db.into_owned()),
            },
            ..self
        }
    }
}

impl PublicSimulationInput<'static> {
    /// The input that simulates the transaction recorded in `inputs` (the input file of
    /// `bb avm_simulate --avm-inputs`, decoded), with the recorded prover id unless `prover_id`
    /// replaces it. It simulates the transaction natively to record the answers of its DBs.
    pub fn from_proving_inputs(
        inputs: AvmProvingInputs,
        prover_id: Option<Fr>,
        skip_fee_enforcement: bool,
    ) -> Result<PublicSimulationInput<'static>, GuestError> {
        Self::from_proving_inputs_in_batch(
            inputs,
            prover_id,
            skip_fee_enforcement,
            &mut BatchCache::default(),
        )
    }

    /// [`PublicSimulationInput::from_proving_inputs`] for a transaction of a batch, whose earlier
    /// transactions' inputs were made with the same `batch`: its DB answers leave out the
    /// classes they retrieved (see [`db_answers::record_in_batch`]), so it must be simulated after
    /// them, with the same batch.
    pub fn from_proving_inputs_in_batch(
        inputs: AvmProvingInputs,
        prover_id: Option<Fr>,
        skip_fee_enforcement: bool,
        batch: &mut BatchCache,
    ) -> Result<PublicSimulationInput<'static>, GuestError> {
        let config = SimulationConfig {
            prover_id: prover_id.unwrap_or(inputs.public_inputs.prover_id),
            skip_fee_enforcement,
            collect_public_inputs: true,
        };
        let hints = inputs.hints;
        let db_answers = db_answers::record_in_batch(&hints, &config, batch)
            .map_err(|_| GuestError::Encoding)?;
        let mut tx = hints.tx;
        tx.non_revertible_contract_deployment_data = Default::default();
        tx.revertible_contract_deployment_data = Default::default();
        Ok(PublicSimulationInput {
            format_version: FORMAT_VERSION,
            config,
            global_variables: hints.global_variables,
            tx,
            protocol_contracts: hints.protocol_contracts,
            db_answers,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuestError {
    /// The input is not an encoded `PublicSimulationInput`.
    InvalidInput,
    UnsupportedFormatVersion(u32),
    Simulation(SimulationError),
    /// A value could not be encoded.
    Encoding,
    /// The DB answers are not those of the simulation: one does not decode as the answer to its
    /// query, they run out, or some are left.
    DbAnswers,
}

/// Encodes `input`: its fields but the DB answers, then the contract DB's answers and the
/// world-state DB's answers, each as its length and its words.
pub fn encode_input(input: &PublicSimulationInput<'_>) -> Result<Vec<u8>, GuestError> {
    let mut words = codec::encode(input).map_err(|_| GuestError::Encoding)?;
    codec::encode_words(&mut words, &input.db_answers.contract_db);
    codec::encode_words(&mut words, &input.db_answers.merkle_db);
    Ok(codec::to_bytes(&words))
}

/// Decodes a [`PublicSimulationInput`] from the words of an [`encode_input`]d input and checks its
/// format version. The DB answers are borrowed from `words`, not decoded:
/// each is decoded when its query asks for it.
pub fn decode_input(words: &[u64]) -> Result<PublicSimulationInput<'_>, GuestError> {
    let (mut input, rest): (PublicSimulationInput<'_>, _) =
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

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_input(format_version: u32) -> PublicSimulationInput<'static> {
        PublicSimulationInput {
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
        assert_eq!(decode_input(&[0xff, 0xff]).err(), Some(GuestError::InvalidInput));
        let words = encode_input(&empty_input(99))
            .and_then(|bytes| codec::from_bytes(&bytes).map_err(|_| GuestError::Encoding))
            .unwrap_or_default();
        assert_eq!(decode_input(&words).err(), Some(GuestError::UnsupportedFormatVersion(99)));
    }

    #[test]
    fn the_encoding_round_trips() {
        let input = empty_input(FORMAT_VERSION);
        let words = encode_input(&input)
            .and_then(|bytes| codec::from_bytes(&bytes).map_err(|_| GuestError::Encoding))
            .unwrap_or_default();
        assert_eq!(decode_input(&words).map(PublicSimulationInput::into_owned), Ok(input));
    }

    #[test]
    fn the_prover_id_defaults_to_the_recorded_one() {
        let mut inputs = AvmProvingInputs::default();
        inputs.public_inputs.prover_id = Fr::from_u64(7);
        let input =
            PublicSimulationInput::from_proving_inputs(inputs.clone(), None, false).unwrap();
        assert_eq!(input.format_version, FORMAT_VERSION);
        assert_eq!(input.config.prover_id, Fr::from_u64(7));
        assert!(!input.config.skip_fee_enforcement);
        let input = PublicSimulationInput::from_proving_inputs(inputs, Some(Fr::from_u64(9)), true)
            .unwrap();
        assert_eq!(input.config.prover_id, Fr::from_u64(9));
        assert!(input.config.skip_fee_enforcement);
    }
}
