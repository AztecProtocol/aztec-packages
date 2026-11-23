//! The guest's DBs replay answers recorded outside it.
//!
//! The hints are untrusted, and so is any answer derived from them: whatever the guest relies on
//! must be checked against roots or commitments it trusts, whoever looked the answer up. So the
//! guest does not decode, index or search the hints. The host simulates the transaction natively
//! against DBs that answer from the hints and records every answer, in the order the simulation
//! asks ([`record`]). In the guest, each DB query takes the next recorded answer ([`Replay`]).
//!
//! The simulation is deterministic, so the guest asks the same queries in the same order. Answers
//! that do not fit the queries, from another transaction or a dishonest host, make the replay fail
//! when one does not decode as the answer to its query, when they run out, or when some are left.

use alloc::borrow::Cow;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use avm_simulator::db::{ContractDb, MerkleDb};
use avm_simulator::errors::{DbError, DbQuery};
use avm_simulator::hinted_db::{HintedContractDb, HintedMerkleDb};
use avm_simulator::{BatchCache, simulate_fast_in_batch};
use aztec_core::Fr;
use aztec_core::crypto::advice::InPlace;
use aztec_core::types::{
    AztecAddress, ContractClassId, ContractDeploymentData, ContractInstance, ExecutionHints,
    MerkleTreeId, PublishedContractClass, SimulationConfig, TreeSnapshots,
};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::codec;

/// The answers of the contract DB and of the world-state DB, each encoded one after the other in
/// the order of the queries. The guest borrows them from its input.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct DbAnswers<'a> {
    pub contract_db: Cow<'a, [u64]>,
    pub merkle_db: Cow<'a, [u64]>,
}

/// Simulates the transaction of `hints` natively with `config`, against DBs that answer from the
/// hints, and returns their answers. The simulation's own result does not matter: the guest
/// reaches it again by replaying the answers.
pub fn record(
    hints: &ExecutionHints,
    config: &SimulationConfig,
) -> Result<DbAnswers<'static>, codec::Error> {
    record_in_batch(hints, config, &mut BatchCache::default())
}

/// [`record`] for a transaction of a batch, whose earlier transactions filled `batch`: the
/// contract DB is not asked for their classes again, so the answers leave them out. The guest
/// replays them with the bytecodes of the same transactions, in the same order.
pub fn record_in_batch(
    hints: &ExecutionHints,
    config: &SimulationConfig,
    batch: &mut BatchCache,
) -> Result<DbAnswers<'static>, codec::Error> {
    let mut contract_db = Recorder::new(HintedContractDb::new(hints));
    let mut merkle_db = Recorder::new(HintedMerkleDb::new(hints));
    let _ = simulate_fast_in_batch(
        &mut contract_db,
        &mut merkle_db,
        config,
        &hints.tx,
        &hints.global_variables,
        &hints.protocol_contracts,
        &InPlace,
        batch,
    );
    Ok(DbAnswers {
        contract_db: Cow::Owned(contract_db.answers()?),
        merkle_db: Cow::Owned(merkle_db.answers()?),
    })
}

/// A DB that records each answer of `db`, for a [`Replay`] to give back.
pub struct Recorder<D> {
    db: D,
    answers: RefCell<Vec<u64>>,
    error: Cell<Option<codec::Error>>,
}

impl<D> Recorder<D> {
    /// A recorder of `db`'s answers.
    pub fn new(db: D) -> Recorder<D> {
        Recorder { db, answers: RefCell::new(Vec::new()), error: Cell::new(None) }
    }

    fn record<T: Serialize>(&self, answer: T) -> T {
        if let Err(e) = codec::encode_into(&mut self.answers.borrow_mut(), &answer) {
            self.error.set(Some(e));
        }
        answer
    }

    /// The answers given so far, encoded in the order of the queries; the error of the first
    /// answer that did not encode.
    pub fn answers(self) -> Result<Vec<u64>, codec::Error> {
        match self.error.get() {
            Some(e) => Err(e),
            None => Ok(self.answers.into_inner()),
        }
    }
}

impl<D: ContractDb> ContractDb for Recorder<D> {
    fn get_contract_instance(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, DbError> {
        self.record(self.db.get_contract_instance(address))
    }
    fn get_contract_class(
        &self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, DbError> {
        self.record(self.db.get_contract_class(class_id))
    }
    fn get_contract_update_preimage(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<[Fr; 3]>, DbError> {
        self.record(self.db.get_contract_update_preimage(address))
    }
    fn add_contracts(&mut self, data: &ContractDeploymentData) -> Result<(), DbError> {
        let answer = self.db.add_contracts(data);
        self.record(answer)
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        let answer = self.db.create_checkpoint();
        self.record(answer)
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        let answer = self.db.commit_checkpoint();
        self.record(answer)
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        let answer = self.db.revert_checkpoint();
        self.record(answer)
    }
}

impl<D: MerkleDb> MerkleDb for Recorder<D> {
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError> {
        let answer = self.db.tree_roots();
        self.record(answer)
    }
    fn public_data_read(&mut self, leaf_slot: &Fr) -> Result<Fr, DbError> {
        let answer = self.db.public_data_read(leaf_slot);
        self.record(answer)
    }
    fn public_data_write(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError> {
        let answer = self.db.public_data_write(leaf_slot, value);
        self.record(answer)
    }
    fn nullifier_exists(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        let answer = self.db.nullifier_exists(siloed_nullifier);
        self.record(answer)
    }
    fn nullifier_insert(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        let answer = self.db.nullifier_insert(siloed_nullifier);
        self.record(answer)
    }
    fn leaf_value(&mut self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        let answer = self.db.leaf_value(tree, leaf_index);
        self.record(answer)
    }
    fn note_hash_append(&mut self, unique_note_hash: &Fr) -> Result<(), DbError> {
        let answer = self.db.note_hash_append(unique_note_hash);
        self.record(answer)
    }
    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError> {
        let answer = self.db.pad_tree(tree, num_leaves);
        self.record(answer)
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        let answer = self.db.create_checkpoint();
        self.record(answer)
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        let answer = self.db.commit_checkpoint();
        self.record(answer)
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        let answer = self.db.revert_checkpoint();
        self.record(answer)
    }
    fn checkpoint_id(&self) -> u32 {
        self.record(self.db.checkpoint_id())
    }
}

/// A DB that answers each query with the next of a [`record`]ed list of answers.
///
/// A query whose answer is missing or does not decode fails with [`DbError::MissingHint`], or, if it
/// cannot fail, gets a default answer; either way the replay is no longer [`Replay::complete`].
pub struct Replay<'a> {
    answers: Cell<&'a [u64]>,
    failed: Cell<bool>,
}

impl<'a> Replay<'a> {
    pub fn new(answers: &'a [u64]) -> Replay<'a> {
        Replay { answers: Cell::new(answers), failed: Cell::new(false) }
    }

    /// Whether every answer was replayed, each as the answer to its query.
    pub fn complete(&self) -> bool {
        !self.failed.get() && self.answers.get().is_empty()
    }

    fn next<T: DeserializeOwned>(&self) -> Option<T> {
        if self.failed.get() {
            return None;
        }
        match codec::decode_prefix(self.answers.get()) {
            Ok((answer, rest)) => {
                self.answers.set(rest);
                Some(answer)
            }
            Err(_) => {
                self.failed.set(true);
                None
            }
        }
    }

    fn answer<T: DeserializeOwned>(&self, query: DbQuery) -> Result<T, DbError> {
        self.next().unwrap_or(Err(DbError::MissingHint(query)))
    }
}

impl ContractDb for Replay<'_> {
    fn get_contract_instance(&self, _: &AztecAddress) -> Result<Option<ContractInstance>, DbError> {
        self.answer(DbQuery::ContractInstance)
    }
    fn get_contract_class(
        &self,
        _: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, DbError> {
        self.answer(DbQuery::ContractClass)
    }
    fn get_contract_update_preimage(&self, _: &AztecAddress) -> Result<Option<[Fr; 3]>, DbError> {
        self.answer(DbQuery::ContractUpdatePreimage)
    }
    fn add_contracts(&mut self, _: &ContractDeploymentData) -> Result<(), DbError> {
        self.answer(DbQuery::AddContracts)
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        self.answer(DbQuery::CreateCheckpoint)
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        self.answer(DbQuery::CommitCheckpoint)
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        self.answer(DbQuery::RevertCheckpoint)
    }
}

impl MerkleDb for Replay<'_> {
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError> {
        self.answer(DbQuery::TreeRoots)
    }
    fn public_data_read(&mut self, _: &Fr) -> Result<Fr, DbError> {
        self.answer(DbQuery::PublicDataRead)
    }
    fn public_data_write(&mut self, _: &Fr, _: &Fr) -> Result<(), DbError> {
        self.answer(DbQuery::InsertPublicData)
    }
    fn nullifier_exists(&mut self, _: &Fr) -> Result<bool, DbError> {
        self.answer(DbQuery::NullifierExists)
    }
    fn nullifier_insert(&mut self, _: &Fr) -> Result<bool, DbError> {
        self.answer(DbQuery::InsertNullifier)
    }
    fn leaf_value(&mut self, _: MerkleTreeId, _: u64) -> Result<Fr, DbError> {
        self.answer(DbQuery::LeafValue)
    }
    fn note_hash_append(&mut self, _: &Fr) -> Result<(), DbError> {
        self.answer(DbQuery::AppendLeaves)
    }
    fn pad_tree(&mut self, _: MerkleTreeId, _: u64) -> Result<(), DbError> {
        self.answer(DbQuery::PadTree)
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        self.answer(DbQuery::CreateCheckpoint)
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        self.answer(DbQuery::CommitCheckpoint)
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        self.answer(DbQuery::RevertCheckpoint)
    }
    fn checkpoint_id(&self) -> u32 {
        self.next().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers(values: &[Result<Option<[Fr; 3]>, DbError>]) -> Vec<u64> {
        let mut out = Vec::new();
        for v in values {
            codec::encode_into(&mut out, v).unwrap();
        }
        out
    }

    #[test]
    fn replays_answers_in_order() {
        let preimage = [Fr::from_u64(5), Fr::from_u64(6), Fr::from_u64(7)];
        let recorded = answers(&[Ok(Some(preimage)), Ok(None), Err(DbError::CheckpointMismatch)]);
        let replay = Replay::new(&recorded);
        let address = Fr::ZERO;
        assert_eq!(replay.get_contract_update_preimage(&address), Ok(Some(preimage)));
        assert!(!replay.complete());
        assert_eq!(replay.get_contract_update_preimage(&address), Ok(None));
        assert_eq!(replay.get_contract_update_preimage(&address), Err(DbError::CheckpointMismatch));
        assert!(replay.complete());
        assert_eq!(
            replay.get_contract_update_preimage(&address),
            Err(DbError::MissingHint(DbQuery::ContractUpdatePreimage))
        );
        assert!(!replay.complete());
    }

    #[test]
    fn an_answer_to_another_query_fails_the_replay() {
        let recorded = answers(&[Ok(Some([Fr::from_u64(5); 3]))]);
        let mut replay = Replay::new(&recorded);
        assert_eq!(replay.tree_roots(), Err(DbError::MissingHint(DbQuery::TreeRoots)));
        assert_eq!(replay.checkpoint_id(), 0);
        assert!(!replay.complete());
    }

    #[test]
    fn a_recorder_records_what_its_db_answers() {
        let hints = ExecutionHints::default();
        let recorder = Recorder::new(HintedContractDb::new(&hints));
        let class_id = Fr::from_u64(3);
        let answer = recorder.get_contract_class(&class_id);
        let recorded = recorder.answers().unwrap();
        let replay = Replay::new(&recorded);
        assert_eq!(replay.get_contract_class(&class_id), answer);
        assert!(replay.complete());
    }
}
