//! The transaction's view of the world state: tree operations in terms of contract addresses and
//! slots, the side effects they produce, and checkpoints over both.
//!
//! Side effects are append-only within a checkpoint, so a checkpoint records their lengths and a
//! revert truncates them. Storage writes are squashed by slot, so overwrites are journaled to be
//! undone. Nothing is copied when a checkpoint is created.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use avm_sim_crypto::{Fr, FrKey};

use crate::constants::{
    CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS, MAX_NOTE_HASHES_PER_TX, MAX_NULLIFIERS_PER_TX,
};
use crate::db::LowLevelMerkleDb;
use crate::errors::DbError;
use crate::hashing::{compute_leaf_slot, make_unique_note_hash, silo_note_hash, silo_nullifier};
use crate::types::{
    AztecAddress, MerkleTreeId, NullifierLeafValue, PublicDataLeafValue, PublicDataWrite,
    PublicLog, PublicLogs, ScopedL2ToL1Message, TreeSnapshots,
};

/// The side effects of the transaction so far.
#[derive(Clone, Debug, Default)]
pub struct SideEffects {
    pub note_hashes: Vec<Fr>,
    pub nullifiers: Vec<Fr>,
    pub l2_to_l1_messages: Vec<ScopedL2ToL1Message>,
    pub public_logs: Vec<PublicLog>,
    /// Length of the public logs in their flat form, headers included.
    pub public_log_fields: u32,
    /// Written leaf slots, in order of first write.
    storage_slots: Vec<Fr>,
    storage_values: BTreeMap<FrKey, Fr>,
}

impl SideEffects {
    /// Public data writes, one per leaf slot with its last value, in order of first write.
    pub fn public_data_writes(&self) -> Vec<PublicDataWrite> {
        self.storage_slots
            .iter()
            .map(|slot| PublicDataWrite {
                leaf_slot: *slot,
                value: self.storage_values.get(&slot.key()).copied().unwrap_or_default(),
            })
            .collect()
    }

    pub fn num_public_data_writes(&self) -> usize {
        self.storage_slots.len()
    }

    /// The public logs in the flat form of the public inputs; `None` if they overflow it.
    pub fn flat_public_logs(&self) -> Option<PublicLogs> {
        PublicLogs::from_logs(&self.public_logs)
    }
}

enum StorageUndo {
    /// The slot was first written: remove it.
    Inserted,
    /// The slot held `value` before.
    Overwritten { slot: FrKey, value: Fr },
}

#[derive(Clone, Copy, Debug)]
struct Checkpoint {
    note_hashes: usize,
    nullifiers: usize,
    l2_to_l1_messages: usize,
    public_logs: usize,
    public_log_fields: u32,
    storage_undo: usize,
    written_slots: usize,
}

pub struct WorldState<M> {
    db: M,
    /// Makes note hashes unique within the transaction.
    first_nullifier: Fr,
    side_effects: SideEffects,
    storage_undo: Vec<StorageUndo>,
    /// Leaf slots written by contracts (not by the protocol) in this transaction.
    written_slots: BTreeSet<FrKey>,
    written_slots_log: Vec<FrKey>,
    checkpoints: Vec<Checkpoint>,
}

impl<M: LowLevelMerkleDb> WorldState<M> {
    pub fn new(db: M, first_nullifier: Fr) -> WorldState<M> {
        WorldState {
            db,
            first_nullifier,
            side_effects: SideEffects::default(),
            storage_undo: Vec::new(),
            written_slots: BTreeSet::new(),
            written_slots_log: Vec::new(),
            checkpoints: Vec::new(),
        }
    }

    pub fn db(&self) -> &M {
        &self.db
    }

    pub fn tree_roots(&self) -> TreeSnapshots {
        self.db.get_tree_roots()
    }

    pub fn side_effects(&self) -> &SideEffects {
        &self.side_effects
    }

    pub fn note_hash_count(&self) -> usize {
        self.side_effects.note_hashes.len()
    }

    pub fn nullifier_count(&self) -> usize {
        self.side_effects.nullifiers.len()
    }

    pub fn written_slots_count(&self) -> usize {
        self.written_slots.len()
    }

    pub fn checkpoint_id(&self) -> u32 {
        self.db.get_checkpoint_id()
    }

    // Public data.

    pub fn storage_read(&self, contract_address: &AztecAddress, slot: &Fr) -> Result<Fr, DbError> {
        let leaf_slot = compute_leaf_slot(contract_address, slot);
        let low_leaf = self.db.get_low_indexed_leaf(MerkleTreeId::PublicDataTree, &leaf_slot)?;
        if !low_leaf.is_already_present {
            return Ok(Fr::ZERO);
        }
        Ok(self.db.get_leaf_preimage_public_data_tree(low_leaf.index)?.leaf.value)
    }

    /// Writes a storage slot. Protocol writes (the fee payment) do not count as written slots.
    pub fn storage_write(
        &mut self,
        contract_address: &AztecAddress,
        slot: &Fr,
        value: &Fr,
        is_protocol_write: bool,
    ) -> Result<(), DbError> {
        self.leaf_slot_write(&compute_leaf_slot(contract_address, slot), value, is_protocol_write)
    }

    /// [`WorldState::storage_write`] to a public data leaf slot (see [`compute_leaf_slot`]).
    pub fn leaf_slot_write(
        &mut self,
        leaf_slot: &Fr,
        value: &Fr,
        is_protocol_write: bool,
    ) -> Result<(), DbError> {
        let leaf_slot = *leaf_slot;
        self.db.insert_indexed_leaves_public_data_tree(&PublicDataLeafValue {
            slot: leaf_slot,
            value: *value,
        })?;
        let key = leaf_slot.key();
        if !is_protocol_write && self.written_slots.insert(key) {
            self.written_slots_log.push(key);
        }
        match self.side_effects.storage_values.insert(key, *value) {
            Some(old) => self.storage_undo.push(StorageUndo::Overwritten { slot: key, value: old }),
            None => {
                self.side_effects.storage_slots.push(leaf_slot);
                self.storage_undo.push(StorageUndo::Inserted);
            }
        }
        Ok(())
    }

    pub fn was_storage_written(&self, contract_address: &AztecAddress, slot: &Fr) -> bool {
        self.was_leaf_slot_written(&compute_leaf_slot(contract_address, slot))
    }

    /// [`WorldState::was_storage_written`] for a public data leaf slot.
    pub fn was_leaf_slot_written(&self, leaf_slot: &Fr) -> bool {
        self.written_slots.contains(&leaf_slot.key())
    }

    // Nullifiers.

    pub fn nullifier_exists(
        &self,
        contract_address: &AztecAddress,
        nullifier: &Fr,
    ) -> Result<bool, DbError> {
        self.siloed_nullifier_exists(&silo_nullifier(contract_address, nullifier))
    }

    pub fn siloed_nullifier_exists(&self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        Ok(self
            .db
            .get_low_indexed_leaf(MerkleTreeId::NullifierTree, siloed_nullifier)?
            .is_already_present)
    }

    /// Siloes and inserts a nullifier. `false` if it already exists, in which case nothing changes.
    pub fn nullifier_write(
        &mut self,
        contract_address: &AztecAddress,
        nullifier: &Fr,
    ) -> Result<bool, DbError> {
        self.siloed_nullifier_write(&silo_nullifier(contract_address, nullifier))
    }

    /// Inserts a siloed nullifier. `false` if it already exists, in which case nothing changes.
    pub fn siloed_nullifier_write(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        if self.siloed_nullifier_exists(siloed_nullifier)? {
            return Ok(false);
        }
        self.db.insert_indexed_leaves_nullifier_tree(&NullifierLeafValue {
            nullifier: *siloed_nullifier,
        })?;
        self.side_effects.nullifiers.push(*siloed_nullifier);
        Ok(true)
    }

    /// Whether the contract instance at `address` was deployed: its address nullifier, siloed by the
    /// instance registry, exists.
    pub fn contract_deployment_nullifier_exists(
        &self,
        address: &AztecAddress,
    ) -> Result<bool, DbError> {
        self.nullifier_exists(&CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS, address)
    }

    // Note hashes and messages.

    pub fn note_hash_exists(
        &self,
        leaf_index: u64,
        unique_note_hash: &Fr,
    ) -> Result<bool, DbError> {
        Ok(self.db.get_leaf_value(MerkleTreeId::NoteHashTree, leaf_index)? == *unique_note_hash)
    }

    pub fn l1_to_l2_msg_exists(&self, leaf_index: u64, msg_hash: &Fr) -> Result<bool, DbError> {
        Ok(self.db.get_leaf_value(MerkleTreeId::L1ToL2MessageTree, leaf_index)? == *msg_hash)
    }

    /// Siloes, makes unique and appends a note hash emitted by a contract.
    pub fn note_hash_write(
        &mut self,
        contract_address: &AztecAddress,
        note_hash: &Fr,
    ) -> Result<(), DbError> {
        self.siloed_note_hash_write(&silo_note_hash(contract_address, note_hash))
    }

    /// Makes unique and appends a siloed note hash.
    pub fn siloed_note_hash_write(&mut self, siloed_note_hash: &Fr) -> Result<(), DbError> {
        let counter = self.note_hash_count() as u64;
        self.unique_note_hash_write(&make_unique_note_hash(
            siloed_note_hash,
            &self.first_nullifier,
            counter,
        ))
    }

    pub fn unique_note_hash_write(&mut self, unique_note_hash: &Fr) -> Result<(), DbError> {
        self.db
            .append_leaves(MerkleTreeId::NoteHashTree, core::slice::from_ref(unique_note_hash))?;
        self.side_effects.note_hashes.push(*unique_note_hash);
        Ok(())
    }

    pub fn add_l2_to_l1_message(&mut self, message: ScopedL2ToL1Message) {
        self.side_effects.l2_to_l1_messages.push(message);
    }

    /// Records a public log. The caller checks that it fits the flat payload.
    pub fn add_public_log(&mut self, log: PublicLog) {
        let fields = log.fields.len() as u32;
        self.side_effects.public_log_fields = self
            .side_effects
            .public_log_fields
            .saturating_add(PublicLogs::HEADER_LENGTH)
            .saturating_add(fields);
        self.side_effects.public_logs.push(log);
    }

    /// Pads the note hash and nullifier trees to the per-transaction maximum.
    pub fn pad_trees(&mut self) -> Result<(), DbError> {
        let note_hashes = MAX_NOTE_HASHES_PER_TX.saturating_sub(self.note_hash_count()) as u64;
        let nullifiers = MAX_NULLIFIERS_PER_TX.saturating_sub(self.nullifier_count()) as u64;
        self.db.pad_tree(MerkleTreeId::NoteHashTree, note_hashes)?;
        self.db.pad_tree(MerkleTreeId::NullifierTree, nullifiers)
    }

    // Checkpoints.

    pub fn create_checkpoint(&mut self) -> Result<(), DbError> {
        self.db.create_checkpoint()?;
        let s = &self.side_effects;
        self.checkpoints.push(Checkpoint {
            note_hashes: s.note_hashes.len(),
            nullifiers: s.nullifiers.len(),
            l2_to_l1_messages: s.l2_to_l1_messages.len(),
            public_logs: s.public_logs.len(),
            public_log_fields: s.public_log_fields,
            storage_undo: self.storage_undo.len(),
            written_slots: self.written_slots_log.len(),
        });
        Ok(())
    }

    pub fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        self.db.commit_checkpoint()?;
        self.checkpoints.pop().ok_or(DbError::CheckpointMismatch)?;
        Ok(())
    }

    pub fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        self.db.revert_checkpoint()?;
        let c = self.checkpoints.pop().ok_or(DbError::CheckpointMismatch)?;
        let s = &mut self.side_effects;
        s.note_hashes.truncate(c.note_hashes);
        s.nullifiers.truncate(c.nullifiers);
        s.l2_to_l1_messages.truncate(c.l2_to_l1_messages);
        s.public_logs.truncate(c.public_logs);
        s.public_log_fields = c.public_log_fields;
        while self.storage_undo.len() > c.storage_undo {
            match self.storage_undo.pop() {
                Some(StorageUndo::Inserted) => {
                    if let Some(slot) = s.storage_slots.pop() {
                        s.storage_values.remove(&slot.key());
                    }
                }
                Some(StorageUndo::Overwritten { slot, value }) => {
                    s.storage_values.insert(slot, value);
                }
                None => break,
            }
        }
        while self.written_slots_log.len() > c.written_slots {
            if let Some(slot) = self.written_slots_log.pop() {
                self.written_slots.remove(&slot);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::SequentialInsertionResult;
    use crate::types::{
        EncodedFields, GetLowIndexedLeafResponse, IndexedLeaf, LeafUpdateWitnessData,
    };

    /// Answers from plain sets and records nothing about tree shapes; enough to exercise the
    /// bookkeeping above it.
    #[derive(Default)]
    struct FakeDb {
        nullifiers: BTreeSet<FrKey>,
        checkpoint: u32,
    }

    fn witness<L: Default>() -> SequentialInsertionResult<L> {
        SequentialInsertionResult {
            low_leaf_witness_data: LeafUpdateWitnessData::default(),
            insertion_witness_data: LeafUpdateWitnessData::default(),
        }
    }

    impl LowLevelMerkleDb for FakeDb {
        fn get_tree_roots(&self) -> TreeSnapshots {
            TreeSnapshots::default()
        }
        fn get_sibling_path(&self, _: MerkleTreeId, _: u64) -> Result<EncodedFields, DbError> {
            Ok(EncodedFields::default())
        }
        fn get_low_indexed_leaf(
            &self,
            _: MerkleTreeId,
            value: &Fr,
        ) -> Result<GetLowIndexedLeafResponse, DbError> {
            Ok(GetLowIndexedLeafResponse {
                is_already_present: self.nullifiers.contains(&value.key()),
                index: 0,
            })
        }
        fn get_leaf_value(&self, _: MerkleTreeId, _: u64) -> Result<Fr, DbError> {
            Ok(Fr::ZERO)
        }
        fn get_leaf_preimage_public_data_tree(
            &self,
            _: u64,
        ) -> Result<IndexedLeaf<PublicDataLeafValue>, DbError> {
            Ok(IndexedLeaf::default())
        }
        fn get_leaf_preimage_nullifier_tree(
            &self,
            _: u64,
        ) -> Result<IndexedLeaf<NullifierLeafValue>, DbError> {
            Ok(IndexedLeaf::default())
        }
        fn insert_indexed_leaves_public_data_tree(
            &mut self,
            _: &PublicDataLeafValue,
        ) -> Result<SequentialInsertionResult<PublicDataLeafValue>, DbError> {
            Ok(witness())
        }
        fn insert_indexed_leaves_nullifier_tree(
            &mut self,
            leaf: &NullifierLeafValue,
        ) -> Result<SequentialInsertionResult<NullifierLeafValue>, DbError> {
            self.nullifiers.insert(leaf.nullifier.key());
            Ok(witness())
        }
        fn append_leaves(&mut self, _: MerkleTreeId, _: &[Fr]) -> Result<(), DbError> {
            Ok(())
        }
        fn pad_tree(&mut self, _: MerkleTreeId, _: u64) -> Result<(), DbError> {
            Ok(())
        }
        fn create_checkpoint(&mut self) -> Result<(), DbError> {
            self.checkpoint += 1;
            Ok(())
        }
        fn commit_checkpoint(&mut self) -> Result<(), DbError> {
            Ok(())
        }
        fn revert_checkpoint(&mut self) -> Result<(), DbError> {
            Ok(())
        }
        fn get_checkpoint_id(&self) -> u32 {
            self.checkpoint
        }
    }

    fn fr(v: u64) -> Fr {
        Fr::from_u64(v)
    }

    fn writes(world: &WorldState<FakeDb>) -> Vec<(Fr, Fr)> {
        world.side_effects().public_data_writes().iter().map(|w| (w.leaf_slot, w.value)).collect()
    }

    #[test]
    fn revert_restores_overwritten_and_removes_new_slots() -> Result<(), DbError> {
        let mut world = WorldState::new(FakeDb::default(), fr(1));
        let contract = fr(7);
        world.storage_write(&contract, &fr(1), &fr(10), false)?;
        let before = writes(&world);

        world.create_checkpoint()?;
        world.storage_write(&contract, &fr(1), &fr(11), false)?;
        world.storage_write(&contract, &fr(2), &fr(20), false)?;
        world.storage_write(&contract, &fr(1), &fr(12), false)?;
        assert_eq!(writes(&world).len(), 2);
        assert!(world.was_storage_written(&contract, &fr(2)));
        world.revert_checkpoint()?;

        assert_eq!(writes(&world), before);
        assert!(world.was_storage_written(&contract, &fr(1)));
        assert!(!world.was_storage_written(&contract, &fr(2)));
        assert_eq!(world.written_slots_count(), 1);
        Ok(())
    }

    #[test]
    fn committed_inner_changes_revert_with_the_outer_checkpoint() -> Result<(), DbError> {
        let mut world = WorldState::new(FakeDb::default(), fr(1));
        let contract = fr(7);
        world.siloed_nullifier_write(&fr(100))?;
        world.create_checkpoint()?;
        world.create_checkpoint()?;
        world.storage_write(&contract, &fr(3), &fr(30), false)?;
        world.note_hash_write(&contract, &fr(5))?;
        world.add_l2_to_l1_message(ScopedL2ToL1Message::default());
        world.add_public_log(PublicLog {
            fields: alloc::vec![fr(1), fr(2)],
            contract_address: contract,
        });
        world.commit_checkpoint()?;
        assert_eq!(world.side_effects().public_log_fields, 4);
        world.revert_checkpoint()?;

        let s = world.side_effects();
        assert!(
            s.note_hashes.is_empty() && s.l2_to_l1_messages.is_empty() && s.public_logs.is_empty()
        );
        assert_eq!(s.public_log_fields, 0);
        assert_eq!(s.nullifiers, alloc::vec![fr(100)]);
        assert!(writes(&world).is_empty());
        assert_eq!(world.written_slots_count(), 0);
        Ok(())
    }

    #[test]
    fn protocol_writes_are_not_written_slots() -> Result<(), DbError> {
        let mut world = WorldState::new(FakeDb::default(), fr(1));
        world.storage_write(&fr(3), &fr(9), &fr(1), true)?;
        assert!(!world.was_storage_written(&fr(3), &fr(9)));
        assert_eq!(writes(&world).len(), 1);
        Ok(())
    }

    #[test]
    fn duplicate_nullifiers_are_rejected_without_changes() -> Result<(), DbError> {
        let mut world = WorldState::new(FakeDb::default(), fr(1));
        assert!(world.nullifier_write(&fr(7), &fr(5))?);
        assert!(!world.nullifier_write(&fr(7), &fr(5))?);
        assert_eq!(world.nullifier_count(), 1);
        assert!(world.nullifier_exists(&fr(7), &fr(5))?);
        assert!(!world.siloed_nullifier_exists(&fr(5))?);
        Ok(())
    }

    #[test]
    fn note_hashes_are_made_unique_by_position() -> Result<(), DbError> {
        let mut world = WorldState::new(FakeDb::default(), fr(1));
        world.siloed_note_hash_write(&fr(5))?;
        world.siloed_note_hash_write(&fr(5))?;
        let s = world.side_effects();
        assert_eq!(s.note_hashes.first(), Some(&make_unique_note_hash(&fr(5), &fr(1), 0)));
        assert_eq!(s.note_hashes.get(1), Some(&make_unique_note_hash(&fr(5), &fr(1), 1)));
        Ok(())
    }
}
