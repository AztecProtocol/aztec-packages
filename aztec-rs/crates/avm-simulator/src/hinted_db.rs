//! DBs that answer from [`ExecutionHints`]. They trust their hints: answers are not checked
//! against the tree roots. [`HintedTrees`] checks them, by running the checked trees beside.
//!
//! Every world-state query is keyed by the current snapshot of the tree it reads, so a hint only
//! answers the query that was asked when the hints were recorded, in the same tree state. State
//! changes replace the snapshot with the one the hint recorded after the change. Checkpoint
//! actions are keyed by how many checkpoint actions preceded them.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use aztec_crypto::{Fr, FrKey};

use crate::contracts::canonical_bytecode_payload;
use crate::db::{ContractDb, MerkleDb};
use crate::errors::{DbError, DbQuery};
use aztec_core::constants::CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS;
use aztec_core::hashing::{compute_leaf_slot, contract_update_slot};
use aztec_core::trees::{
    LeafPreimage, LoadedLeaves, NullifierLeaf, PublicDataLeaf, Recording, TreeError, WitnessSource,
    WorldTrees,
};
use aztec_core::types::{
    AppendOnlyTreeSnapshot, AztecAddress, ContractClassId, ContractDeploymentData,
    ContractInstance, ExecutionHints, GetLowIndexedLeafResponse, MerkleTreeId,
    PublishedContractClass, TreeSnapshots,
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
        hints: &[aztec_core::types::CheckpointActionHint],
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

    /// The hinted class, with the payload a correct wallet published for its bytecode
    /// ([`canonical_bytecode_payload`]). The hints hold the bytecode that the node decoded from the
    /// class's log, which gives back that payload when the log was correct.
    fn get_contract_class(
        &self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, DbError> {
        let key = (self.checkpoints.action_counter, class_id.key());
        Ok(self.classes.get(&key).and_then(|&i| self.hints.contract_classes.get(i)).map(|h| {
            PublishedContractClass {
                artifact_hash: h.class.artifact_hash,
                private_functions_root: h.class.private_functions_root,
                payload: canonical_bytecode_payload(&h.class.packed_bytecode),
            }
        }))
    }

    /// The values that the hints' public data leaves hold at the preimage's slots, the last one for
    /// a slot hinted more than once, zero for a slot never hinted. The C++ simulator reads the
    /// preimage from the public data tree, so the hints hold its leaves.
    fn get_contract_update_preimage(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<[Fr; 3]>, DbError> {
        let slot = contract_update_slot(address);
        let mut preimage = [Fr::ZERO; 3];
        for (i, value) in preimage.iter_mut().enumerate() {
            let leaf_slot = compute_leaf_slot(
                &CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS,
                &(slot + Fr::from_u64(i as u64)),
            );
            if let Some(hint) = self
                .hints
                .get_leaf_preimage_hints_public_data_tree
                .iter()
                .rev()
                .find(|h| h.leaf_preimage.leaf.slot == leaf_slot)
            {
                *value = hint.leaf_preimage.leaf.value;
            }
        }
        Ok(Some(preimage))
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

/// Where the hints hold a sibling path.
#[derive(Clone, Copy, Debug)]
enum PathRef {
    SiblingPath(usize),
    PublicDataLowLeaf(usize),
    PublicDataInsertion(usize),
    NullifierLowLeaf(usize),
    NullifierInsertion(usize),
}

/// Where the hints hold an indexed leaf's preimage.
#[derive(Clone, Copy, Debug)]
enum PreimageRef {
    Hint(usize),
    InsertedLowLeaf(usize),
}

/// The world-state DB that answers from the hints. It also serves the hints, at its current state,
/// as a [`WitnessSource`] of the checked trees (see [`HintedTrees`]).
pub struct HintedMerkleDb<'a> {
    hints: &'a ExecutionHints,
    roots: TreeSnapshots,
    paths: BTreeMap<(SnapshotKey, TreeKey, u64), PathRef>,
    low_leaves: BTreeMap<(SnapshotKey, TreeKey, FrKey), usize>,
    public_data_preimages: BTreeMap<(SnapshotKey, u64), PreimageRef>,
    nullifier_preimages: BTreeMap<(SnapshotKey, u64), PreimageRef>,
    leaf_values: BTreeMap<(SnapshotKey, TreeKey, u64), usize>,
    public_data_inserts: BTreeMap<(SnapshotKey, (FrKey, FrKey)), usize>,
    public_data_inserts_by_slot: BTreeMap<(SnapshotKey, FrKey), usize>,
    nullifier_inserts: BTreeMap<(SnapshotKey, FrKey), usize>,
    appends: BTreeMap<(SnapshotKey, TreeKey, Vec<FrKey>), usize>,
    create_checkpoints: BTreeMap<u32, usize>,
    commit_checkpoints: BTreeMap<u32, usize>,
    revert_checkpoints: BTreeMap<u32, usize>,
    checkpoints: CheckpointStack,
}

impl<'a> HintedMerkleDb<'a> {
    pub fn new(hints: &'a ExecutionHints) -> HintedMerkleDb<'a> {
        let public_data = MerkleTreeId::PublicDataTree as u8;
        let nullifier = MerkleTreeId::NullifierTree as u8;
        let mut paths: BTreeMap<_, _> = hints
            .get_sibling_path_hints
            .iter()
            .enumerate()
            .map(|(i, h)| {
                ((snapshot_key(&h.hint_key), h.tree_id as u8, h.index), PathRef::SiblingPath(i))
            })
            .collect();
        let mut public_data_preimages: BTreeMap<_, _> =
            index(&hints.get_leaf_preimage_hints_public_data_tree, |h| {
                (snapshot_key(&h.hint_key), h.index)
            })
            .into_iter()
            .map(|(k, i)| (k, PreimageRef::Hint(i)))
            .collect();
        let mut nullifier_preimages: BTreeMap<_, _> =
            index(&hints.get_leaf_preimage_hints_nullifier_tree, |h| {
                (snapshot_key(&h.hint_key), h.index)
            })
            .into_iter()
            .map(|(k, i)| (k, PreimageRef::Hint(i)))
            .collect();
        for (i, h) in hints.sequential_insert_hints_public_data_tree.iter().enumerate() {
            let key = snapshot_key(&h.hint_key);
            let low = h.low_leaves_witness_data.index;
            paths.entry((key, public_data, low)).or_insert(PathRef::PublicDataLowLeaf(i));
            public_data_preimages.entry((key, low)).or_insert(PreimageRef::InsertedLowLeaf(i));
            if !h.insertion_witness_data.path.is_empty() {
                let new = h.insertion_witness_data.index;
                paths.entry((key, public_data, new)).or_insert(PathRef::PublicDataInsertion(i));
            }
        }
        for (i, h) in hints.sequential_insert_hints_nullifier_tree.iter().enumerate() {
            let key = snapshot_key(&h.hint_key);
            let low = h.low_leaves_witness_data.index;
            paths.entry((key, nullifier, low)).or_insert(PathRef::NullifierLowLeaf(i));
            nullifier_preimages.entry((key, low)).or_insert(PreimageRef::InsertedLowLeaf(i));
            if !h.insertion_witness_data.path.is_empty() {
                let new = h.insertion_witness_data.index;
                paths.entry((key, nullifier, new)).or_insert(PathRef::NullifierInsertion(i));
            }
        }
        HintedMerkleDb {
            hints,
            roots: hints.starting_tree_roots,
            paths,
            low_leaves: index(&hints.get_previous_value_index_hints, |h| {
                (snapshot_key(&h.hint_key), h.tree_id as u8, h.value.key())
            }),
            public_data_preimages,
            nullifier_preimages,
            leaf_values: index(&hints.get_leaf_value_hints, |h| {
                (snapshot_key(&h.hint_key), h.tree_id as u8, h.index)
            }),
            public_data_inserts: index(&hints.sequential_insert_hints_public_data_tree, |h| {
                (snapshot_key(&h.hint_key), (h.leaf.slot.key(), h.leaf.value.key()))
            }),
            public_data_inserts_by_slot: index(
                &hints.sequential_insert_hints_public_data_tree,
                |h| (snapshot_key(&h.hint_key), h.leaf.slot.key()),
            ),
            nullifier_inserts: index(&hints.sequential_insert_hints_nullifier_tree, |h| {
                (snapshot_key(&h.hint_key), h.leaf.nullifier.key())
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

    /// The leaf with the largest key not above `value`, and whether its key equals `value`.
    fn low_leaf(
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

    fn public_data_preimage(&self, leaf_index: u64) -> Result<PublicDataLeaf, DbError> {
        let key = (self.snapshot(MerkleTreeId::PublicDataTree)?, leaf_index);
        let preimage = match self.public_data_preimages.get(&key) {
            Some(PreimageRef::Hint(i)) => {
                self.hints.get_leaf_preimage_hints_public_data_tree.get(*i).map(|h| h.leaf_preimage)
            }
            Some(PreimageRef::InsertedLowLeaf(i)) => self
                .hints
                .sequential_insert_hints_public_data_tree
                .get(*i)
                .map(|h| h.low_leaves_witness_data.leaf),
            None => None,
        };
        preimage.ok_or(DbError::MissingHint(DbQuery::LeafPreimagePublicData))
    }

    fn nullifier_preimage(&self, leaf_index: u64) -> Result<NullifierLeaf, DbError> {
        let key = (self.snapshot(MerkleTreeId::NullifierTree)?, leaf_index);
        let preimage = match self.nullifier_preimages.get(&key) {
            Some(PreimageRef::Hint(i)) => {
                self.hints.get_leaf_preimage_hints_nullifier_tree.get(*i).map(|h| h.leaf_preimage)
            }
            Some(PreimageRef::InsertedLowLeaf(i)) => self
                .hints
                .sequential_insert_hints_nullifier_tree
                .get(*i)
                .map(|h| h.low_leaves_witness_data.leaf),
            None => None,
        };
        preimage.ok_or(DbError::MissingHint(DbQuery::LeafPreimageNullifier))
    }

    fn path(&self, tree: MerkleTreeId, leaf_index: u64) -> Result<&'a [Fr], DbError> {
        let hints = self.hints;
        let key = (self.snapshot(tree)?, tree as u8, leaf_index);
        let path = match self.paths.get(&key) {
            Some(PathRef::SiblingPath(i)) => hints.get_sibling_path_hints.get(*i).map(|h| &h.path),
            Some(PathRef::PublicDataLowLeaf(i)) => hints
                .sequential_insert_hints_public_data_tree
                .get(*i)
                .map(|h| &h.low_leaves_witness_data.path),
            Some(PathRef::PublicDataInsertion(i)) => hints
                .sequential_insert_hints_public_data_tree
                .get(*i)
                .map(|h| &h.insertion_witness_data.path),
            Some(PathRef::NullifierLowLeaf(i)) => hints
                .sequential_insert_hints_nullifier_tree
                .get(*i)
                .map(|h| &h.low_leaves_witness_data.path),
            Some(PathRef::NullifierInsertion(i)) => hints
                .sequential_insert_hints_nullifier_tree
                .get(*i)
                .map(|h| &h.insertion_witness_data.path),
            None => None,
        };
        path.map(Vec::as_slice).ok_or(DbError::MissingHint(DbQuery::SiblingPath))
    }

    fn insert_public_data(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError> {
        let key = (self.snapshot(MerkleTreeId::PublicDataTree)?, (leaf_slot.key(), value.key()));
        let hint = self
            .public_data_inserts
            .get(&key)
            .and_then(|&i| self.hints.sequential_insert_hints_public_data_tree.get(i))
            .ok_or(DbError::MissingHint(DbQuery::InsertPublicData))?;
        self.roots.public_data_tree = hint.state_after;
        Ok(())
    }
}

impl MerkleDb for HintedMerkleDb<'_> {
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError> {
        Ok(self.roots)
    }

    fn public_data_read(&mut self, leaf_slot: &Fr) -> Result<Fr, DbError> {
        let low_leaf = self.low_leaf(MerkleTreeId::PublicDataTree, leaf_slot)?;
        if !low_leaf.is_already_present {
            return Ok(Fr::ZERO);
        }
        Ok(self.public_data_preimage(low_leaf.index)?.leaf.value)
    }

    fn public_data_write(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError> {
        self.insert_public_data(leaf_slot, value)
    }

    fn nullifier_exists(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        Ok(self.low_leaf(MerkleTreeId::NullifierTree, siloed_nullifier)?.is_already_present)
    }

    fn nullifier_insert(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        if self.nullifier_exists(siloed_nullifier)? {
            return Ok(false);
        }
        let key = (self.snapshot(MerkleTreeId::NullifierTree)?, siloed_nullifier.key());
        let hint = self
            .nullifier_inserts
            .get(&key)
            .and_then(|&i| self.hints.sequential_insert_hints_nullifier_tree.get(i))
            .ok_or(DbError::MissingHint(DbQuery::InsertNullifier))?;
        self.roots.nullifier_tree = hint.state_after;
        Ok(true)
    }

    fn leaf_value(&mut self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        let key = (self.snapshot(tree)?, tree as u8, leaf_index);
        self.leaf_values
            .get(&key)
            .and_then(|&i| self.hints.get_leaf_value_hints.get(i))
            .map(|h| h.value)
            .ok_or(DbError::MissingHint(DbQuery::LeafValue))
    }

    fn note_hash_append(&mut self, unique_note_hash: &Fr) -> Result<(), DbError> {
        let tree = MerkleTreeId::NoteHashTree;
        let key = (self.snapshot(tree)?, tree as u8, alloc::vec![unique_note_hash.key()]);
        let state_after = self
            .appends
            .get(&key)
            .and_then(|&i| self.hints.append_leaves_hints.get(i))
            .map(|h| h.state_after)
            .ok_or(DbError::MissingHint(DbQuery::AppendLeaves))?;
        self.roots.note_hash_tree = state_after;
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

    fn checkpoint_id(&self) -> u32 {
        self.checkpoints.top()
    }
}

fn missing(tree: MerkleTreeId) -> impl Fn(DbError) -> TreeError {
    move |_| TreeError::WitnessMissing(tree)
}

/// The hints at the DB's current state: what the C++ simulator asked for when it made the same
/// operation in the same state.
impl WitnessSource for HintedMerkleDb<'_> {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        _: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        if let Ok(low) = self.low_leaf(tree, key) {
            return Ok(low.index);
        }
        // A public data write asks for no low leaf: its insertion hint holds it.
        let snapshot = self.snapshot(tree).map_err(missing(tree))?;
        self.public_data_inserts_by_slot
            .get(&(snapshot, key.key()))
            .filter(|_| tree == MerkleTreeId::PublicDataTree)
            .and_then(|&i| self.hints.sequential_insert_hints_public_data_tree.get(i))
            .map(|h| h.low_leaves_witness_data.index)
            .ok_or(TreeError::WitnessMissing(tree))
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        let preimage = match tree {
            MerkleTreeId::NullifierTree => self.nullifier_preimage(index).map(LeafPreimage::from),
            MerkleTreeId::PublicDataTree => {
                self.public_data_preimage(index).map(LeafPreimage::from)
            }
            _ => self.leaf_value(tree, index).map(LeafPreimage::from),
        };
        preimage.map_err(missing(tree))
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        let path = self.path(tree, index).map_err(missing(tree))?;
        let lowest = path.get(..out.len()).ok_or(TreeError::WitnessMissing(tree))?;
        out.copy_from_slice(lowest);
        Ok(())
    }
}

/// The checked trees driven beside a [`HintedMerkleDb`] that makes the same operations: the trees
/// take their first-touch witnesses and low leaves from the hints at the hinted DB's current state,
/// and record them for a [`aztec_core::trees::WitnessReplay`]. Each answer is the trees', and must equal
/// the hinted DB's.
pub struct HintedTrees<'a, 'h> {
    trees: &'a mut WorldTrees,
    stream: &'a mut Vec<u64>,
    hinted: HintedMerkleDb<'h>,
    fallback: Option<&'a mut dyn WitnessSource>,
    fallbacks: u32,
    check_roots: bool,
}

impl<'a, 'h> HintedTrees<'a, 'h> {
    pub fn new(
        trees: &'a mut WorldTrees,
        stream: &'a mut Vec<u64>,
        hints: &'h ExecutionHints,
    ) -> HintedTrees<'a, 'h> {
        HintedTrees {
            trees,
            stream,
            hinted: HintedMerkleDb::new(hints),
            fallback: None,
            fallbacks: 0,
            check_roots: false,
        }
    }

    /// Asks `fallback` for the witnesses the hints lack.
    pub fn with_fallback(mut self, fallback: &'a mut dyn WitnessSource) -> HintedTrees<'a, 'h> {
        self.fallback = Some(fallback);
        self
    }

    /// The witness items the fallback gave.
    pub fn fallbacks(&self) -> u32 {
        self.fallbacks
    }

    /// Also computes the trees' roots after every operation that changes them, and requires the
    /// snapshots the hints recorded: a wrong tree rule then fails at the operation that broke it.
    pub fn checking_roots(mut self) -> HintedTrees<'a, 'h> {
        self.check_roots = true;
        self
    }

    pub fn trees(&self) -> &WorldTrees {
        self.trees
    }

    fn agree<T: PartialEq>(trees: T, hinted: T, query: DbQuery) -> Result<T, DbError> {
        if trees == hinted { Ok(trees) } else { Err(DbError::Diverged(query)) }
    }

    fn changed(&mut self) -> Result<(), DbError> {
        if self.check_roots {
            self.tree_roots()?;
        }
        Ok(())
    }
}

/// The hinted DB as a witness source, then a fallback for what it lacks.
struct WithFallback<'s, 'h, 'f> {
    hinted: &'s mut HintedMerkleDb<'h>,
    fallback: Option<&'s mut (dyn WitnessSource + 'f)>,
    used: &'s mut u32,
}

impl WithFallback<'_, '_, '_> {
    fn or_fallback<T>(
        &mut self,
        hinted: Result<T, TreeError>,
        fallback: impl FnOnce(&mut dyn WitnessSource) -> Result<T, TreeError>,
    ) -> Result<T, TreeError> {
        match (hinted, &mut self.fallback) {
            (Err(_), Some(source)) => {
                *self.used += 1;
                fallback(&mut **source)
            }
            (result, _) => result,
        }
    }
}

impl WitnessSource for WithFallback<'_, '_, '_> {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        let hinted = self.hinted.low_leaf_index(tree, key, loaded);
        self.or_fallback(hinted, |s| s.low_leaf_index(tree, key, loaded))
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        let hinted = self.hinted.leaf(tree, index);
        self.or_fallback(hinted, |s| s.leaf(tree, index))
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        let hinted = self.hinted.siblings(tree, index, out);
        self.or_fallback(hinted, |s| s.siblings(tree, index, out))
    }
}

/// Runs `op` on the trees, with the hinted DB, then the fallback, as the recorded witness source.
macro_rules! on_trees {
    ($self:ident, $op:ident ( $($arg:expr),* )) => {{
        let source = WithFallback {
            hinted: &mut $self.hinted,
            fallback: $self.fallback.as_deref_mut(),
            used: &mut $self.fallbacks,
        };
        let mut witness = Recording { out: &mut *$self.stream, source };
        crate::trees_db::TreesDb::new(&mut *$self.trees, &mut witness).$op($($arg),*)
    }};
}

impl MerkleDb for HintedTrees<'_, '_> {
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError> {
        let trees = self.trees.snapshots()?;
        let hinted = self.hinted.tree_roots()?;
        Self::agree(trees, hinted, DbQuery::TreeRoots)
    }

    fn public_data_read(&mut self, leaf_slot: &Fr) -> Result<Fr, DbError> {
        let trees = on_trees!(self, public_data_read(leaf_slot))?;
        Self::agree(trees, self.hinted.public_data_read(leaf_slot)?, DbQuery::PublicDataRead)
    }

    fn public_data_write(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError> {
        on_trees!(self, public_data_write(leaf_slot, value))?;
        self.hinted.public_data_write(leaf_slot, value)?;
        self.changed()
    }

    fn nullifier_exists(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        let trees = on_trees!(self, nullifier_exists(siloed_nullifier))?;
        Self::agree(
            trees,
            self.hinted.nullifier_exists(siloed_nullifier)?,
            DbQuery::NullifierExists,
        )
    }

    fn nullifier_insert(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        let trees = on_trees!(self, nullifier_insert(siloed_nullifier))?;
        let hinted = self.hinted.nullifier_insert(siloed_nullifier)?;
        self.changed()?;
        Self::agree(trees, hinted, DbQuery::InsertNullifier)
    }

    fn leaf_value(&mut self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        let trees = on_trees!(self, leaf_value(tree, leaf_index))?;
        Self::agree(trees, self.hinted.leaf_value(tree, leaf_index)?, DbQuery::LeafValue)
    }

    /// The C++ simulator asks for the new leaf's path after the append, so the hinted DB goes first.
    fn note_hash_append(&mut self, unique_note_hash: &Fr) -> Result<(), DbError> {
        self.hinted.note_hash_append(unique_note_hash)?;
        on_trees!(self, note_hash_append(unique_note_hash))?;
        self.changed()
    }

    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError> {
        on_trees!(self, pad_tree(tree, num_leaves))?;
        self.hinted.pad_tree(tree, num_leaves)
    }

    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        self.trees.create_checkpoint();
        self.hinted.create_checkpoint()
    }

    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        self.trees.commit_checkpoint()?;
        self.hinted.commit_checkpoint()
    }

    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        self.trees.revert_checkpoint()?;
        self.hinted.revert_checkpoint()?;
        self.changed()
    }

    fn checkpoint_id(&self) -> u32 {
        self.trees.checkpoint_depth()
    }
}
