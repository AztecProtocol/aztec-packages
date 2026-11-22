//! The simulator's [`MerkleDb`] over the checked world-state trees.

use aztec_core::trees::{PartialTree, Witness, WorldTrees};
use aztec_core::types::{MerkleTreeId, TreeSnapshots};
use aztec_crypto::Fr;

use crate::db::MerkleDb;
use crate::errors::DbError;

/// [`WorldTrees`] as the simulator's [`MerkleDb`].
pub struct TreesDb<'a, W> {
    pub trees: &'a mut WorldTrees,
    pub witness: &'a mut W,
}

impl<'a, W: Witness> TreesDb<'a, W> {
    /// The DB over `trees`, with `witness` for what they do not hold.
    pub fn new(trees: &'a mut WorldTrees, witness: &'a mut W) -> Self {
        TreesDb { trees, witness }
    }
}

fn append_only(
    trees: &mut WorldTrees,
    tree: MerkleTreeId,
) -> Result<&mut PartialTree<Fr>, DbError> {
    match tree {
        MerkleTreeId::NoteHashTree => Ok(&mut trees.note_hash),
        MerkleTreeId::L1ToL2MessageTree => Ok(&mut trees.l1_to_l2),
        _ => Err(DbError::InvalidTree(tree)),
    }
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
        let tree = append_only(self.trees, tree)?;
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
            _ => append_only(self.trees, tree)?.pad(num_leaves)?,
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
