//! DBs that answer from [`ExecutionHints`]. They trust their hints: answers are not checked
//! against the tree roots.
//!
//! Every world-state query is keyed by the current snapshot of the tree it reads, so a hint only
//! answers the query that was asked when the hints were recorded, in the same tree state. State
//! changes replace the snapshot with the one the hint recorded after the change. Checkpoint
//! actions are keyed by how many checkpoint actions preceded them.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use avm_sim_crypto::{Fr, FrKey};

use crate::db::{ContractDb, LowLevelMerkleDb, SequentialInsertionResult};
use crate::errors::{DbError, DbQuery};
use crate::types::{
    AppendOnlyTreeSnapshot, AztecAddress, ContractClass, ContractClassId, ContractDeploymentData,
    ContractInstance, EncodedFields, ExecutionHints, GetLowIndexedLeafResponse, IndexedLeaf,
    MerkleTreeId, NullifierLeafValue, PublicDataLeafValue, TreeSnapshots,
};

type SnapshotKey = (FrKey, u64);

fn snapshot_key(s: &AppendOnlyTreeSnapshot) -> SnapshotKey {
    (s.root.key(), s.next_available_leaf_index)
}

/// Indexes hint `items` by `key`; later hints with the same key win.
fn index<T, K: Ord>(items: &[T], key: impl Fn(&T) -> K) -> BTreeMap<K, usize> {
    items.iter().enumerate().map(|(i, item)| (key(item), i)).collect()
}

/// A checkpoint stack whose ids come from hints, starting at checkpoint 0.
#[derive(Clone, Debug)]
struct CheckpointStack {
    ids: Vec<u32>,
    action_counter: u32,
}

impl CheckpointStack {
    fn new() -> CheckpointStack {
        CheckpointStack { ids: alloc::vec![0], action_counter: 0 }
    }

    fn top(&self) -> u32 {
        self.ids.last().copied().unwrap_or(0)
    }

    fn push(&mut self, old_id: u32, new_id: u32) -> Result<(), DbError> {
        if old_id != self.top() {
            return Err(DbError::CheckpointMismatch);
        }
        self.ids.push(new_id);
        self.action_counter =
            self.action_counter.checked_add(1).ok_or(DbError::CheckpointMismatch)?;
        Ok(())
    }

    fn pop(&mut self, old_id: u32, new_id: u32) -> Result<(), DbError> {
        if old_id != self.top() || self.ids.len() < 2 {
            return Err(DbError::CheckpointMismatch);
        }
        self.ids.pop();
        if new_id != self.top() {
            return Err(DbError::CheckpointMismatch);
        }
        self.action_counter =
            self.action_counter.checked_add(1).ok_or(DbError::CheckpointMismatch)?;
        Ok(())
    }
}

pub struct HintedContractDb<'a> {
    hints: &'a ExecutionHints,
    instances: BTreeMap<(u32, FrKey), usize>,
    classes: BTreeMap<(u32, FrKey), usize>,
    commitments: BTreeMap<(u32, FrKey), usize>,
    create_checkpoints: BTreeMap<u32, usize>,
    commit_checkpoints: BTreeMap<u32, usize>,
    revert_checkpoints: BTreeMap<u32, usize>,
    checkpoints: CheckpointStack,
}

impl<'a> HintedContractDb<'a> {
    pub fn new(hints: &'a ExecutionHints) -> HintedContractDb<'a> {
        HintedContractDb {
            hints,
            instances: index(&hints.contract_instances, |h| (h.hint_key, h.address.key())),
            classes: index(&hints.contract_classes, |h| (h.hint_key, h.class.id.key())),
            commitments: index(&hints.bytecode_commitments, |h| (h.hint_key, h.class_id.key())),
            create_checkpoints: index(&hints.contract_db_create_checkpoint_hints, |h| {
                h.action_counter
            }),
            commit_checkpoints: index(&hints.contract_db_commit_checkpoint_hints, |h| {
                h.action_counter
            }),
            revert_checkpoints: index(&hints.contract_db_revert_checkpoint_hints, |h| {
                h.action_counter
            }),
            checkpoints: CheckpointStack::new(),
        }
    }

    fn checkpoint_hint(
        &self,
        map: &BTreeMap<u32, usize>,
        hints: &[crate::types::CheckpointActionHint],
        query: DbQuery,
    ) -> Result<(u32, u32), DbError> {
        let hint = map
            .get(&self.checkpoints.action_counter)
            .and_then(|&i| hints.get(i))
            .ok_or(DbError::MissingHint(query))?;
        Ok((hint.old_checkpoint_id, hint.new_checkpoint_id))
    }
}

impl ContractDb for HintedContractDb<'_> {
    fn get_contract_instance(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, DbError> {
        let key = (self.checkpoints.action_counter, address.key());
        Ok(self
            .instances
            .get(&key)
            .and_then(|&i| self.hints.contract_instances.get(i))
            .map(|h| h.instance))
    }

    fn get_contract_class(
        &self,
        class_id: &ContractClassId,
    ) -> Result<Option<ContractClass>, DbError> {
        let key = (self.checkpoints.action_counter, class_id.key());
        Ok(self
            .classes
            .get(&key)
            .and_then(|&i| self.hints.contract_classes.get(i))
            .map(|h| h.class.clone()))
    }

    fn get_bytecode_commitment(&self, class_id: &ContractClassId) -> Result<Option<Fr>, DbError> {
        let key = (self.checkpoints.action_counter, class_id.key());
        Ok(self
            .commitments
            .get(&key)
            .and_then(|&i| self.hints.bytecode_commitments.get(i))
            .map(|h| h.commitment))
    }

    fn add_contracts(&mut self, _data: &ContractDeploymentData) -> Result<(), DbError> {
        Ok(())
    }

    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        let (old, new) = self.checkpoint_hint(
            &self.create_checkpoints,
            &self.hints.contract_db_create_checkpoint_hints,
            DbQuery::CreateCheckpoint,
        )?;
        self.checkpoints.push(old, new)
    }

    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        let (old, new) = self.checkpoint_hint(
            &self.commit_checkpoints,
            &self.hints.contract_db_commit_checkpoint_hints,
            DbQuery::CommitCheckpoint,
        )?;
        self.checkpoints.pop(old, new)
    }

    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        let (old, new) = self.checkpoint_hint(
            &self.revert_checkpoints,
            &self.hints.contract_db_revert_checkpoint_hints,
            DbQuery::RevertCheckpoint,
        )?;
        self.checkpoints.pop(old, new)
    }
}

type TreeKey = u8;

pub struct HintedMerkleDb<'a> {
    hints: &'a ExecutionHints,
    roots: TreeSnapshots,
    sibling_paths: BTreeMap<(SnapshotKey, TreeKey, u64), usize>,
    low_leaves: BTreeMap<(SnapshotKey, TreeKey, FrKey), usize>,
    public_data_preimages: BTreeMap<(SnapshotKey, u64), usize>,
    nullifier_preimages: BTreeMap<(SnapshotKey, u64), usize>,
    leaf_values: BTreeMap<(SnapshotKey, TreeKey, u64), usize>,
    public_data_inserts: BTreeMap<(SnapshotKey, TreeKey, (FrKey, FrKey)), usize>,
    nullifier_inserts: BTreeMap<(SnapshotKey, TreeKey, FrKey), usize>,
    appends: BTreeMap<(SnapshotKey, TreeKey, Vec<FrKey>), usize>,
    create_checkpoints: BTreeMap<u32, usize>,
    commit_checkpoints: BTreeMap<u32, usize>,
    revert_checkpoints: BTreeMap<u32, usize>,
    checkpoints: CheckpointStack,
}

impl<'a> HintedMerkleDb<'a> {
    pub fn new(hints: &'a ExecutionHints) -> HintedMerkleDb<'a> {
        HintedMerkleDb {
            hints,
            roots: hints.starting_tree_roots,
            sibling_paths: index(&hints.get_sibling_path_hints, |h| {
                (snapshot_key(&h.hint_key), h.tree_id as u8, h.index)
            }),
            low_leaves: index(&hints.get_previous_value_index_hints, |h| {
                (snapshot_key(&h.hint_key), h.tree_id as u8, h.value.key())
            }),
            public_data_preimages: index(&hints.get_leaf_preimage_hints_public_data_tree, |h| {
                (snapshot_key(&h.hint_key), h.index)
            }),
            nullifier_preimages: index(&hints.get_leaf_preimage_hints_nullifier_tree, |h| {
                (snapshot_key(&h.hint_key), h.index)
            }),
            leaf_values: index(&hints.get_leaf_value_hints, |h| {
                (snapshot_key(&h.hint_key), h.tree_id as u8, h.index)
            }),
            public_data_inserts: index(&hints.sequential_insert_hints_public_data_tree, |h| {
                (
                    snapshot_key(&h.hint_key),
                    h.tree_id as u8,
                    (h.leaf.slot.key(), h.leaf.value.key()),
                )
            }),
            nullifier_inserts: index(&hints.sequential_insert_hints_nullifier_tree, |h| {
                (snapshot_key(&h.hint_key), h.tree_id as u8, h.leaf.nullifier.key())
            }),
            appends: index(&hints.append_leaves_hints, |h| {
                (snapshot_key(&h.hint_key), h.tree_id as u8, h.leaves.iter().map(Fr::key).collect())
            }),
            create_checkpoints: index(&hints.create_checkpoint_hints, |h| h.action_counter),
            commit_checkpoints: index(&hints.commit_checkpoint_hints, |h| h.action_counter),
            revert_checkpoints: index(&hints.revert_checkpoint_hints, |h| h.action_counter),
            checkpoints: CheckpointStack::new(),
        }
    }

    fn snapshot(&self, tree: MerkleTreeId) -> Result<SnapshotKey, DbError> {
        self.roots.get(tree).map(snapshot_key).ok_or(DbError::InvalidTree(tree))
    }
}

impl LowLevelMerkleDb for HintedMerkleDb<'_> {
    fn get_tree_roots(&self) -> TreeSnapshots {
        self.roots
    }

    fn get_sibling_path(
        &self,
        tree: MerkleTreeId,
        leaf_index: u64,
    ) -> Result<EncodedFields, DbError> {
        let key = (self.snapshot(tree)?, tree as u8, leaf_index);
        self.sibling_paths
            .get(&key)
            .and_then(|&i| self.hints.get_sibling_path_hints.get(i))
            .map(|h| h.path.clone())
            .ok_or(DbError::MissingHint(DbQuery::SiblingPath))
    }

    fn get_low_indexed_leaf(
        &self,
        tree: MerkleTreeId,
        value: &Fr,
    ) -> Result<GetLowIndexedLeafResponse, DbError> {
        let key = (self.snapshot(tree)?, tree as u8, value.key());
        self.low_leaves
            .get(&key)
            .and_then(|&i| self.hints.get_previous_value_index_hints.get(i))
            .map(|h| GetLowIndexedLeafResponse {
                is_already_present: h.already_present,
                index: h.index,
            })
            .ok_or(DbError::MissingHint(DbQuery::LowIndexedLeaf))
    }

    fn get_leaf_value(&self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        let key = (self.snapshot(tree)?, tree as u8, leaf_index);
        self.leaf_values
            .get(&key)
            .and_then(|&i| self.hints.get_leaf_value_hints.get(i))
            .map(|h| h.value)
            .ok_or(DbError::MissingHint(DbQuery::LeafValue))
    }

    fn get_leaf_preimage_public_data_tree(
        &self,
        leaf_index: u64,
    ) -> Result<IndexedLeaf<PublicDataLeafValue>, DbError> {
        let key = (self.snapshot(MerkleTreeId::PublicDataTree)?, leaf_index);
        self.public_data_preimages
            .get(&key)
            .and_then(|&i| self.hints.get_leaf_preimage_hints_public_data_tree.get(i))
            .map(|h| h.leaf_preimage)
            .ok_or(DbError::MissingHint(DbQuery::LeafPreimagePublicData))
    }

    fn get_leaf_preimage_nullifier_tree(
        &self,
        leaf_index: u64,
    ) -> Result<IndexedLeaf<NullifierLeafValue>, DbError> {
        let key = (self.snapshot(MerkleTreeId::NullifierTree)?, leaf_index);
        self.nullifier_preimages
            .get(&key)
            .and_then(|&i| self.hints.get_leaf_preimage_hints_nullifier_tree.get(i))
            .map(|h| h.leaf_preimage)
            .ok_or(DbError::MissingHint(DbQuery::LeafPreimageNullifier))
    }

    fn insert_indexed_leaves_public_data_tree(
        &mut self,
        leaf: &PublicDataLeafValue,
    ) -> Result<SequentialInsertionResult<PublicDataLeafValue>, DbError> {
        let tree = MerkleTreeId::PublicDataTree;
        let key = (self.snapshot(tree)?, tree as u8, (leaf.slot.key(), leaf.value.key()));
        let hint = self
            .public_data_inserts
            .get(&key)
            .and_then(|&i| self.hints.sequential_insert_hints_public_data_tree.get(i))
            .ok_or(DbError::MissingHint(DbQuery::InsertPublicData))?;
        self.roots.public_data_tree = hint.state_after;
        Ok(SequentialInsertionResult {
            low_leaf_witness_data: hint.low_leaves_witness_data.clone(),
            insertion_witness_data: hint.insertion_witness_data.clone(),
        })
    }

    fn insert_indexed_leaves_nullifier_tree(
        &mut self,
        leaf: &NullifierLeafValue,
    ) -> Result<SequentialInsertionResult<NullifierLeafValue>, DbError> {
        let tree = MerkleTreeId::NullifierTree;
        let key = (self.snapshot(tree)?, tree as u8, leaf.nullifier.key());
        let hint = self
            .nullifier_inserts
            .get(&key)
            .and_then(|&i| self.hints.sequential_insert_hints_nullifier_tree.get(i))
            .ok_or(DbError::MissingHint(DbQuery::InsertNullifier))?;
        self.roots.nullifier_tree = hint.state_after;
        Ok(SequentialInsertionResult {
            low_leaf_witness_data: hint.low_leaves_witness_data.clone(),
            insertion_witness_data: hint.insertion_witness_data.clone(),
        })
    }

    fn append_leaves(&mut self, tree: MerkleTreeId, leaves: &[Fr]) -> Result<(), DbError> {
        if !matches!(tree, MerkleTreeId::NoteHashTree | MerkleTreeId::L1ToL2MessageTree) {
            return Err(DbError::InvalidTree(tree));
        }
        let key =
            (self.snapshot(tree)?, tree as u8, leaves.iter().map(Fr::key).collect::<Vec<_>>());
        let state_after = self
            .appends
            .get(&key)
            .and_then(|&i| self.hints.append_leaves_hints.get(i))
            .map(|h| h.state_after)
            .ok_or(DbError::MissingHint(DbQuery::AppendLeaves))?;
        let snapshot = self.roots.get_mut(tree).ok_or(DbError::InvalidTree(tree))?;
        *snapshot = state_after;
        Ok(())
    }

    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError> {
        let snapshot = self.roots.get_mut(tree).ok_or(DbError::InvalidTree(tree))?;
        snapshot.next_available_leaf_index = snapshot
            .next_available_leaf_index
            .checked_add(num_leaves)
            .ok_or(DbError::TreeFull(tree))?;
        Ok(())
    }

    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        let hint = self
            .create_checkpoints
            .get(&self.checkpoints.action_counter)
            .and_then(|&i| self.hints.create_checkpoint_hints.get(i))
            .ok_or(DbError::MissingHint(DbQuery::CreateCheckpoint))?;
        self.checkpoints.push(hint.old_checkpoint_id, hint.new_checkpoint_id)
    }

    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        let hint = self
            .commit_checkpoints
            .get(&self.checkpoints.action_counter)
            .and_then(|&i| self.hints.commit_checkpoint_hints.get(i))
            .ok_or(DbError::MissingHint(DbQuery::CommitCheckpoint))?;
        self.checkpoints.pop(hint.old_checkpoint_id, hint.new_checkpoint_id)
    }

    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        let hint = self
            .revert_checkpoints
            .get(&self.checkpoints.action_counter)
            .and_then(|&i| self.hints.revert_checkpoint_hints.get(i))
            .ok_or(DbError::MissingHint(DbQuery::RevertCheckpoint))?;
        if hint.state_before != self.roots {
            return Err(DbError::CheckpointMismatch);
        }
        self.checkpoints.pop(hint.old_checkpoint_id, hint.new_checkpoint_id)?;
        self.roots = hint.state_after;
        Ok(())
    }

    fn get_checkpoint_id(&self) -> u32 {
        self.checkpoints.top()
    }
}
