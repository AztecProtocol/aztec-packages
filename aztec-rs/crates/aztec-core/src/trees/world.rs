//! The four world-state trees the simulator changes, over [`PartialTree`]s.

use aztec_crypto::Fr;

use super::{
    IndexedTree, L1_TO_L2, NOTE_HASH, NULLIFIER, NullifierTree, PUBLIC_DATA, PartialTree,
    Permutations, PublicDataTree, TreeError,
};
use crate::constants::{
    L1_TO_L2_MSG_TREE_HEIGHT, NOTE_HASH_TREE_HEIGHT, NULLIFIER_TREE_HEIGHT, PUBLIC_DATA_TREE_HEIGHT,
};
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
                NOTE_HASH,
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
                L1_TO_L2,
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
}
