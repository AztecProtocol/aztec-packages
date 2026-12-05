//! World-state trees checked lazily against the roots they start from.
//!
//! A [`PartialTree`] holds the part of a tree that has been looked into: an arena of nodes, each a
//! *stub* (the hash of a subtree not looked into), an inner node with two children, or a leaf with
//! its content. It starts as one stub, its root. A position is reached by walking down from the
//! root along the bits of the leaf index, so the tree's shape, not a map, finds what is known.
//!
//! - **First touch.** The walk to a leaf ends at a stub. The leaf's content and the siblings below
//!   the stub come from a [`Witness`]; they are hashed up to the stub's level and compared with the
//!   stub's hash, and the stub is replaced by the expanded path, whose siblings become new stubs.
//!   A stub of an all-empty subtree expands without a witness.
//! - **Later touches** walk to the leaf and hash nothing.
//! - **Writes** change the leaf's content and mark it and its ancestors pending, and are journaled
//!   for reverts. They hash nothing.
//! - **The root** is computed by one pass over the pending nodes, children first.
//!
//! Nothing is invalidated: only the tree's owner writes, and a stub's subtree has never been
//! touched, so its hash is still the one it had when the tree started. Each leaf has exactly one
//! node, so a stale copy of a written leaf cannot be loaded.
//!
//! [`IndexedTree`] adds the indexed trees' operations (nullifiers, public data); the low leaf of a
//! key comes from the witness as an index, and its key ordering is checked on the authenticated
//! leaf.

mod eager;
mod indexed;
mod leaf;
mod partial;
#[cfg(test)]
mod tests;
mod witness;
mod world;
mod zero;
#[cfg(feature = "pq1fr")]
mod zero_pq1fr;

pub use eager::{EagerTree, low_leaf_index};
pub use indexed::{IndexedTree, LowLeaf, NullifierTree, PublicDataTree, TAIL_NEXT_KEY};
pub use leaf::{KeyedLeaf, Leaf, LeafPreimage, NullifierLeaf, PublicDataLeaf};
pub use partial::{Flavour, MAX_HEIGHT, PartialTree, node_hash};
pub use witness::{LoadedLeaves, Recording, Witness, WitnessReplay, WitnessSource, Words};
pub use world::WorldTrees;
#[cfg(feature = "pq1fr")]
pub use zero::VALIDATED_CLASS;
pub use zero::{L1_TO_L2, MERKLE, NOTE_HASH, NULLIFIER, PUBLIC_DATA};

use serde::{Deserialize, Serialize};

use crate::types::MerkleTreeId;

/// Why a tree operation failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TreeError {
    /// A first-touch witness does not hash to the stub it expands.
    WitnessMismatch(MerkleTreeId),
    /// The witness ran out, or an item of it is malformed.
    WitnessMissing(MerkleTreeId),
    /// A low leaf is empty, or its range does not cover the key.
    InvalidLowLeaf(MerkleTreeId),
    /// A leaf index beyond the tree.
    IndexOutOfRange(MerkleTreeId),
    /// An append or a padding beyond the tree's capacity.
    TreeFull(MerkleTreeId),
    /// A checkpoint is committed or reverted with none open.
    NoCheckpoint(MerkleTreeId),
    /// A node the tree's own structure refers to is missing: a bug, not a bad witness.
    Corrupt(MerkleTreeId),
}

/// Poseidon2 permutations a tree computed.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Permutations {
    /// Checking first-touch witnesses: leaf hashes and paths up to the stubs.
    pub first_touch: u64,
    /// Root computations: the hashes of changed leaves and of their ancestors.
    pub rehash: u64,
}

impl core::ops::AddAssign for Permutations {
    fn add_assign(&mut self, other: Permutations) {
        self.first_touch += other.first_touch;
        self.rehash += other.rehash;
    }
}

impl Permutations {
    pub fn total(&self) -> u64 {
        self.first_touch + self.rehash
    }
}
