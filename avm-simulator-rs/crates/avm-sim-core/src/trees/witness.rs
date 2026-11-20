//! Where the trees' witnesses come from.
//!
//! The trees ask a [`Witness`] for two kinds of item, in the order their operations need them: the
//! index of a key's low leaf, and, at a first touch, the leaf's content and the siblings below the
//! stub. Every item is untrusted and checked on use.
//!
//! A host runs the trees with a [`Recording`], which asks a [`WitnessSource`] that knows the trees
//! and writes each answer to a stream of words; a guest runs the same operations with a
//! [`WitnessReplay`] of that stream.

use alloc::vec::Vec;

use avm_sim_crypto::Fr;

use super::{Leaf, LeafPreimage, TreeError};
use crate::types::MerkleTreeId;

/// The leaves a tree holds, which a host may search for a low leaf.
pub trait LoadedLeaves {
    /// The nonempty held leaf with the largest key not above `key`, with its index.
    fn loaded_low_leaf(&self, key: &Fr) -> Option<(u64, LeafPreimage)>;
}

/// What the trees ask for.
pub trait Witness {
    /// The index of the leaf of `tree` with the largest key not above `key`. `loaded` are the
    /// leaves the tree holds, for a host to search.
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError>;
    /// The content of leaf `index` of `tree`.
    fn leaf<L: Leaf>(&mut self, tree: MerkleTreeId, index: u64) -> Result<L, TreeError>;
    /// The lowest `out.len()` siblings of leaf `index` of `tree`, from the leaf's up.
    fn siblings(&mut self, tree: MerkleTreeId, index: u64, out: &mut [Fr])
    -> Result<(), TreeError>;
}

/// A reader of 64-bit words.
pub struct Words<'a>(&'a [u64]);

impl<'a> Words<'a> {
    pub fn new(words: &'a [u64]) -> Words<'a> {
        Words(words)
    }

    pub fn word(&mut self) -> Option<u64> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    /// A field element as its four canonical limbs, least significant first.
    pub fn fr(&mut self) -> Option<Fr> {
        let (limbs, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        Fr::from_canonical_limbs(*limbs)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The words not read yet.
    pub fn rest(&self) -> &'a [u64] {
        self.0
    }
}

/// Replays a stream that a [`Recording`] wrote.
pub struct WitnessReplay<'a> {
    words: Words<'a>,
}

impl<'a> WitnessReplay<'a> {
    pub fn new(words: &'a [u64]) -> WitnessReplay<'a> {
        WitnessReplay { words: Words::new(words) }
    }

    /// Whether every item was replayed.
    pub fn is_finished(&self) -> bool {
        self.words.is_empty()
    }
}

impl<W: Witness> Witness for &mut W {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        (**self).low_leaf_index(tree, key, loaded)
    }

    fn leaf<L: Leaf>(&mut self, tree: MerkleTreeId, index: u64) -> Result<L, TreeError> {
        (**self).leaf(tree, index)
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        (**self).siblings(tree, index, out)
    }
}

impl Witness for WitnessReplay<'_> {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        _: &Fr,
        _: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        self.words.word().ok_or(TreeError::WitnessMissing(tree))
    }

    fn leaf<L: Leaf>(&mut self, tree: MerkleTreeId, _: u64) -> Result<L, TreeError> {
        L::read(&mut self.words).ok_or(TreeError::WitnessMissing(tree))
    }

    fn siblings(&mut self, tree: MerkleTreeId, _: u64, out: &mut [Fr]) -> Result<(), TreeError> {
        for sibling in out {
            *sibling = self.words.fr().ok_or(TreeError::WitnessMissing(tree))?;
        }
        Ok(())
    }
}

/// What knows the trees, on a host: the answers a [`Recording`] records.
pub trait WitnessSource {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError>;
    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError>;
    fn siblings(&mut self, tree: MerkleTreeId, index: u64, out: &mut [Fr])
    -> Result<(), TreeError>;
}

impl<S: WitnessSource + ?Sized> WitnessSource for &mut S {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        (**self).low_leaf_index(tree, key, loaded)
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        (**self).leaf(tree, index)
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        (**self).siblings(tree, index, out)
    }
}

/// Answers from `source`, and writes each answer to `out` for a [`WitnessReplay`].
pub struct Recording<'a, S> {
    pub out: &'a mut Vec<u64>,
    pub source: S,
}

impl<S: WitnessSource> Witness for Recording<'_, S> {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        let index = self.source.low_leaf_index(tree, key, loaded)?;
        self.out.push(index);
        Ok(index)
    }

    fn leaf<L: Leaf>(&mut self, tree: MerkleTreeId, index: u64) -> Result<L, TreeError> {
        let preimage = self.source.leaf(tree, index)?;
        let leaf = L::from_preimage(&preimage).ok_or(TreeError::WitnessMissing(tree))?;
        leaf.write(self.out);
        Ok(leaf)
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        self.source.siblings(tree, index, out)?;
        for sibling in out.iter() {
            self.out.extend(sibling.to_canonical_limbs());
        }
        Ok(())
    }
}
