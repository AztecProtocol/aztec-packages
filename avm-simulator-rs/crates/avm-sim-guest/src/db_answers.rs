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

use avm_sim_core::Fr;
use avm_sim_core::crypto::advice::InPlace;
use avm_sim_core::db::{ContractDb, LowLevelMerkleDb, SequentialInsertionResult};
use avm_sim_core::errors::{DbError, DbQuery};
use avm_sim_core::hinted_db::{HintedContractDb, HintedMerkleDb};
use avm_sim_core::types::{
    AztecAddress, ContractClass, ContractClassId, ContractDeploymentData, ContractInstance,
    ExecutionHints, GetLowIndexedLeafResponse, IndexedLeaf, MerkleTreeId, NullifierLeafValue,
    PublicDataLeafValue, SimulationConfig, TreeSnapshots,
};
use avm_sim_core::{BatchBytecodes, simulate_fast_in_batch};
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
    record_in_batch(hints, config, &mut BatchBytecodes::new())
}

/// [`record`] for a transaction of a batch, whose earlier transactions retrieved `bytecodes`: the
/// contract DB is not asked for their classes again, so the answers leave them out. The guest
/// replays them with the bytecodes of the same transactions, in the same order.
pub fn record_in_batch(
    hints: &ExecutionHints,
    config: &SimulationConfig,
    bytecodes: &mut BatchBytecodes,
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
        bytecodes,
    );
    Ok(DbAnswers {
        contract_db: Cow::Owned(contract_db.answers()?),
        merkle_db: Cow::Owned(merkle_db.answers()?),
    })
}

/// A DB that records each answer of `db`.
struct Recorder<D> {
    db: D,
    answers: RefCell<Vec<u64>>,
    error: Cell<Option<codec::Error>>,
}

impl<D> Recorder<D> {
    fn new(db: D) -> Recorder<D> {
        Recorder { db, answers: RefCell::new(Vec::new()), error: Cell::new(None) }
    }

    fn record<T: Serialize>(&self, answer: T) -> T {
        if let Err(e) = codec::encode_into(&mut self.answers.borrow_mut(), &answer) {
            self.error.set(Some(e));
        }
        answer
    }

    fn answers(self) -> Result<Vec<u64>, codec::Error> {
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
    ) -> Result<Option<ContractClass>, DbError> {
        self.record(self.db.get_contract_class(class_id))
    }
    fn get_bytecode_commitment(&self, class_id: &ContractClassId) -> Result<Option<Fr>, DbError> {
        self.record(self.db.get_bytecode_commitment(class_id))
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

impl<D: LowLevelMerkleDb> LowLevelMerkleDb for Recorder<D> {
    fn get_tree_roots(&self) -> TreeSnapshots {
        self.record(self.db.get_tree_roots())
    }
    fn get_sibling_path(&self, tree: MerkleTreeId, leaf_index: u64) -> Result<Vec<Fr>, DbError> {
        self.record(self.db.get_sibling_path(tree, leaf_index))
    }
    fn get_low_indexed_leaf(
        &self,
        tree: MerkleTreeId,
        value: &Fr,
    ) -> Result<GetLowIndexedLeafResponse, DbError> {
        self.record(self.db.get_low_indexed_leaf(tree, value))
    }
    fn get_leaf_value(&self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        self.record(self.db.get_leaf_value(tree, leaf_index))
    }
    fn get_leaf_preimage_public_data_tree(
        &self,
        leaf_index: u64,
    ) -> Result<IndexedLeaf<PublicDataLeafValue>, DbError> {
        self.record(self.db.get_leaf_preimage_public_data_tree(leaf_index))
    }
    fn get_leaf_preimage_nullifier_tree(
        &self,
        leaf_index: u64,
    ) -> Result<IndexedLeaf<NullifierLeafValue>, DbError> {
        self.record(self.db.get_leaf_preimage_nullifier_tree(leaf_index))
    }
    fn insert_indexed_leaves_public_data_tree(
        &mut self,
        leaf: &PublicDataLeafValue,
    ) -> Result<SequentialInsertionResult<PublicDataLeafValue>, DbError> {
        let answer = self.db.insert_indexed_leaves_public_data_tree(leaf);
        self.record(answer)
    }
    fn insert_indexed_leaves_nullifier_tree(
        &mut self,
        leaf: &NullifierLeafValue,
    ) -> Result<SequentialInsertionResult<NullifierLeafValue>, DbError> {
        let answer = self.db.insert_indexed_leaves_nullifier_tree(leaf);
        self.record(answer)
    }
    fn append_leaves(&mut self, tree: MerkleTreeId, leaves: &[Fr]) -> Result<(), DbError> {
        let answer = self.db.append_leaves(tree, leaves);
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
    fn get_checkpoint_id(&self) -> u32 {
        self.record(self.db.get_checkpoint_id())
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
    fn get_contract_class(&self, _: &ContractClassId) -> Result<Option<ContractClass>, DbError> {
        self.answer(DbQuery::ContractClass)
    }
    fn get_bytecode_commitment(&self, _: &ContractClassId) -> Result<Option<Fr>, DbError> {
        self.answer(DbQuery::BytecodeCommitment)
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

impl LowLevelMerkleDb for Replay<'_> {
    fn get_tree_roots(&self) -> TreeSnapshots {
        self.next().unwrap_or_default()
    }
    fn get_sibling_path(&self, _: MerkleTreeId, _: u64) -> Result<Vec<Fr>, DbError> {
        self.answer(DbQuery::SiblingPath)
    }
    fn get_low_indexed_leaf(
        &self,
        _: MerkleTreeId,
        _: &Fr,
    ) -> Result<GetLowIndexedLeafResponse, DbError> {
        self.answer(DbQuery::LowIndexedLeaf)
    }
    fn get_leaf_value(&self, _: MerkleTreeId, _: u64) -> Result<Fr, DbError> {
        self.answer(DbQuery::LeafValue)
    }
    fn get_leaf_preimage_public_data_tree(
        &self,
        _: u64,
    ) -> Result<IndexedLeaf<PublicDataLeafValue>, DbError> {
        self.answer(DbQuery::LeafPreimagePublicData)
    }
    fn get_leaf_preimage_nullifier_tree(
        &self,
        _: u64,
    ) -> Result<IndexedLeaf<NullifierLeafValue>, DbError> {
        self.answer(DbQuery::LeafPreimageNullifier)
    }
    fn insert_indexed_leaves_public_data_tree(
        &mut self,
        _: &PublicDataLeafValue,
    ) -> Result<SequentialInsertionResult<PublicDataLeafValue>, DbError> {
        self.answer(DbQuery::InsertPublicData)
    }
    fn insert_indexed_leaves_nullifier_tree(
        &mut self,
        _: &NullifierLeafValue,
    ) -> Result<SequentialInsertionResult<NullifierLeafValue>, DbError> {
        self.answer(DbQuery::InsertNullifier)
    }
    fn append_leaves(&mut self, _: MerkleTreeId, _: &[Fr]) -> Result<(), DbError> {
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
    fn get_checkpoint_id(&self) -> u32 {
        self.next().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers(values: &[Result<Option<Fr>, DbError>]) -> Vec<u64> {
        let mut out = Vec::new();
        for v in values {
            codec::encode_into(&mut out, v).unwrap();
        }
        out
    }

    #[test]
    fn replays_answers_in_order() {
        let recorded =
            answers(&[Ok(Some(Fr::from_u64(5))), Ok(None), Err(DbError::CheckpointMismatch)]);
        let replay = Replay::new(&recorded);
        let class_id = Fr::ZERO;
        assert_eq!(replay.get_bytecode_commitment(&class_id), Ok(Some(Fr::from_u64(5))));
        assert!(!replay.complete());
        assert_eq!(replay.get_bytecode_commitment(&class_id), Ok(None));
        assert_eq!(replay.get_bytecode_commitment(&class_id), Err(DbError::CheckpointMismatch));
        assert!(replay.complete());
        assert_eq!(
            replay.get_bytecode_commitment(&class_id),
            Err(DbError::MissingHint(DbQuery::BytecodeCommitment))
        );
        assert!(!replay.complete());
    }

    #[test]
    fn an_answer_to_another_query_fails_the_replay() {
        let recorded = answers(&[Ok(Some(Fr::from_u64(5)))]);
        let replay = Replay::new(&recorded);
        assert_eq!(
            replay.get_leaf_preimage_nullifier_tree(0),
            Err(DbError::MissingHint(DbQuery::LeafPreimageNullifier))
        );
        assert_eq!(replay.get_checkpoint_id(), 0);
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
