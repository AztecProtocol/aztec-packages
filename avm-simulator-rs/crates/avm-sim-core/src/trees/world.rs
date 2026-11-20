//! The four world-state trees the simulator changes, over [`PartialTree`]s, and the simulator's
//! [`MerkleDb`] over them.

use avm_sim_crypto::Fr;

use super::{
    IndexedTree, MERKLE, NULLIFIER, NullifierTree, PUBLIC_DATA, PartialTree, Permutations,
    PublicDataTree, TreeError, Witness,
};
use crate::constants::{
    L1_TO_L2_MSG_TREE_HEIGHT, NOTE_HASH_TREE_HEIGHT, NULLIFIER_TREE_HEIGHT, PUBLIC_DATA_TREE_HEIGHT,
};
use crate::db::MerkleDb;
use crate::errors::DbError;
use crate::types::{MerkleTreeId, TreeSnapshots};

/// The note hash, nullifier, public data and L1-to-L2 message trees.
#[derive(Clone, Debug)]
pub struct WorldTrees {
    pub note_hash: PartialTree<Fr>,
    pub nullifier: NullifierTree,
    pub public_data: PublicDataTree,
    pub l1_to_l2: PartialTree<Fr>,
    /// The open checkpoints, which each tree also holds.
    checkpoints: u32,
}

impl WorldTrees {
    /// The trees of the snapshots `start`, nothing of them known but their roots.
    pub fn new(start: &TreeSnapshots) -> WorldTrees {
        WorldTrees {
            note_hash: PartialTree::new(
                MerkleTreeId::NoteHashTree,
                NOTE_HASH_TREE_HEIGHT,
                MERKLE,
                start.note_hash_tree,
            ),
            nullifier: IndexedTree::new(PartialTree::new(
                MerkleTreeId::NullifierTree,
                NULLIFIER_TREE_HEIGHT,
                NULLIFIER,
                start.nullifier_tree,
            )),
            public_data: IndexedTree::new(PartialTree::new(
                MerkleTreeId::PublicDataTree,
                PUBLIC_DATA_TREE_HEIGHT,
                PUBLIC_DATA,
                start.public_data_tree,
            )),
            l1_to_l2: PartialTree::new(
                MerkleTreeId::L1ToL2MessageTree,
                L1_TO_L2_MSG_TREE_HEIGHT,
                MERKLE,
                start.l1_to_l2_message_tree,
            ),
            checkpoints: 0,
        }
    }

    /// The trees' snapshots, their roots computed.
    pub fn snapshots(&mut self) -> Result<TreeSnapshots, TreeError> {
        Ok(TreeSnapshots {
            l1_to_l2_message_tree: self.l1_to_l2.snapshot()?,
            note_hash_tree: self.note_hash.snapshot()?,
            nullifier_tree: self.nullifier.tree.snapshot()?,
            public_data_tree: self.public_data.tree.snapshot()?,
        })
    }

    /// The permutations of each tree, in the order of [`MerkleTreeId`]'s first four.
    pub fn permutations(&self) -> [Permutations; 4] {
        [
            self.nullifier.tree.permutations(),
            self.note_hash.permutations(),
            self.public_data.tree.permutations(),
            self.l1_to_l2.permutations(),
        ]
    }

    /// The nodes the trees hold.
    pub fn node_count(&self) -> usize {
        self.note_hash.node_count()
            + self.nullifier.tree.node_count()
            + self.public_data.tree.node_count()
            + self.l1_to_l2.node_count()
    }

    /// The simulator's DB over the trees, with `witness` for what they do not hold.
    pub fn db<'a, W: Witness>(&'a mut self, witness: &'a mut W) -> TreesDb<'a, W> {
        TreesDb { trees: self, witness }
    }

    pub fn create_checkpoint(&mut self) {
        self.note_hash.create_checkpoint();
        self.nullifier.tree.create_checkpoint();
        self.public_data.tree.create_checkpoint();
        self.l1_to_l2.create_checkpoint();
        self.checkpoints += 1;
    }

    pub fn commit_checkpoint(&mut self) -> Result<(), TreeError> {
        self.note_hash.commit_checkpoint()?;
        self.nullifier.tree.commit_checkpoint()?;
        self.public_data.tree.commit_checkpoint()?;
        self.l1_to_l2.commit_checkpoint()?;
        self.checkpoints -= 1;
        Ok(())
    }

    pub fn revert_checkpoint(&mut self) -> Result<(), TreeError> {
        self.note_hash.revert_checkpoint()?;
        self.nullifier.tree.revert_checkpoint()?;
        self.public_data.tree.revert_checkpoint()?;
        self.l1_to_l2.revert_checkpoint()?;
        self.checkpoints -= 1;
        Ok(())
    }

    /// The number of open checkpoints.
    pub fn checkpoint_depth(&self) -> u32 {
        self.checkpoints
    }

    fn append_only(&mut self, tree: MerkleTreeId) -> Result<&mut PartialTree<Fr>, DbError> {
        match tree {
            MerkleTreeId::NoteHashTree => Ok(&mut self.note_hash),
            MerkleTreeId::L1ToL2MessageTree => Ok(&mut self.l1_to_l2),
            _ => Err(DbError::InvalidTree(tree)),
        }
    }
}

/// [`WorldTrees`] as the simulator's [`MerkleDb`].
pub struct TreesDb<'a, W> {
    pub trees: &'a mut WorldTrees,
    pub witness: &'a mut W,
}

impl<W: Witness> MerkleDb for TreesDb<'_, W> {
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError> {
        Ok(self.trees.snapshots()?)
    }

    fn public_data_read(&mut self, leaf_slot: &Fr) -> Result<Fr, DbError> {
        Ok(self.trees.public_data.read_slot(leaf_slot, self.witness)?)
    }

    fn public_data_write(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError> {
        Ok(self.trees.public_data.write_slot(leaf_slot, value, self.witness)?)
    }

    fn nullifier_exists(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        Ok(self.trees.nullifier.exists(siloed_nullifier, self.witness)?)
    }

    fn nullifier_insert(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        Ok(self.trees.nullifier.insert_nullifier(siloed_nullifier, self.witness)?)
    }

    fn leaf_value(&mut self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        let tree = self.trees.append_only(tree)?;
        if leaf_index >= tree.next_index() {
            return Ok(Fr::ZERO);
        }
        Ok(tree.read(leaf_index, self.witness)?)
    }

    fn note_hash_append(&mut self, unique_note_hash: &Fr) -> Result<(), DbError> {
        self.trees.note_hash.append(*unique_note_hash, self.witness)?;
        Ok(())
    }

    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError> {
        match tree {
            MerkleTreeId::NullifierTree => self.trees.nullifier.tree.pad(num_leaves)?,
            _ => self.trees.append_only(tree)?.pad(num_leaves)?,
        }
        Ok(())
    }

    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        self.trees.create_checkpoint();
        Ok(())
    }

    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        Ok(self.trees.commit_checkpoint()?)
    }

    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        Ok(self.trees.revert_checkpoint()?)
    }

    fn checkpoint_id(&self) -> u32 {
        self.trees.checkpoint_depth()
    }
}
