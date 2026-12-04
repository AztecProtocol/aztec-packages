//! Indexed trees: leaves linked in ascending key order, so that a key's absence is shown by the
//! leaf before it, its low leaf. The rules are the AVM's (`indexed_tree_check.cpp`,
//! `public_data_tree_check.cpp`).

use aztec_crypto::Fr;

use super::{KeyedLeaf, NullifierLeaf, PartialTree, PublicDataLeaf, TreeError, Witness};
use crate::types::{IndexedLeaf, NullifierLeafValue, PublicDataLeafValue};

/// The next key of an indexed tree's last leaf: zero, or with the `pq1fr` feature the largest field
/// element `r - 1` (pq1-fr's sentinel), which no key reaches. Inserts copy the low leaf's next key,
/// so only the genesis sets it.
#[cfg(not(feature = "pq1fr"))]
pub const TAIL_NEXT_KEY: Fr = Fr::ZERO;
/// The next key of an indexed tree's last leaf: zero, or with the `pq1fr` feature the largest field
/// element `r - 1` (pq1-fr's sentinel), which no key reaches. Inserts copy the low leaf's next key,
/// so only the genesis sets it.
#[cfg(feature = "pq1fr")]
pub const TAIL_NEXT_KEY: Fr = crate::pq1fr::INDEXED_TAIL_NEXT;

/// A key's low leaf: the leaf with the largest key not above it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LowLeaf<L> {
    pub index: u64,
    pub leaf: L,
    /// Whether the leaf's key is the key itself.
    pub exists: bool,
}

/// An indexed tree over a [`PartialTree`].
#[derive(Clone, Debug)]
pub struct IndexedTree<L> {
    pub tree: PartialTree<L>,
}

impl<L: KeyedLeaf> IndexedTree<L> {
    pub fn new(tree: PartialTree<L>) -> IndexedTree<L> {
        IndexedTree { tree }
    }

    /// The low leaf of `key`, at the index the witness gives, checked: a leaf of the tree whose key
    /// is `key`, or below it with the next key above it or none.
    pub fn low_leaf<W: Witness>(&mut self, key: &Fr, w: &mut W) -> Result<LowLeaf<L>, TreeError> {
        let id = self.tree.id();
        let index = w.low_leaf_index(id, key, &self.tree)?;
        if index >= self.tree.next_index() {
            return Err(TreeError::InvalidLowLeaf(id));
        }
        let leaf = self.tree.read(index, w)?;
        if leaf.is_empty() {
            return Err(TreeError::InvalidLowLeaf(id));
        }
        if leaf.key() == *key {
            return Ok(LowLeaf { index, leaf, exists: true });
        }
        let next = leaf.next_key();
        // pq1-fr's last leaf points to `r - 1`, above every key, so no next key is special.
        let last = cfg!(not(feature = "pq1fr")) && next.is_zero();
        if key.gt(&leaf.key()) && (last || next.gt(key)) {
            Ok(LowLeaf { index, leaf, exists: false })
        } else {
            Err(TreeError::InvalidLowLeaf(id))
        }
    }

    /// Inserts `leaf`, whose key `low` shows absent, at the next index, linked after `low`.
    fn insert<W: Witness>(
        &mut self,
        low: &LowLeaf<L>,
        leaf: L,
        w: &mut W,
    ) -> Result<(), TreeError> {
        let index = self.tree.next_index();
        let mut new = leaf;
        new.set_next(low.leaf.next_key(), low.leaf.next_index());
        let mut updated = low.leaf;
        updated.set_next(leaf.key(), index);
        self.tree.write(low.index, updated, w)?;
        self.tree.append(new, w)?;
        Ok(())
    }
}

/// The nullifier tree.
pub type NullifierTree = IndexedTree<NullifierLeaf>;

impl IndexedTree<NullifierLeaf> {
    pub fn exists<W: Witness>(&mut self, nullifier: &Fr, w: &mut W) -> Result<bool, TreeError> {
        Ok(self.low_leaf(nullifier, w)?.exists)
    }

    /// Inserts `nullifier`; `false`, with nothing changed, if it exists.
    pub fn insert_nullifier<W: Witness>(
        &mut self,
        nullifier: &Fr,
        w: &mut W,
    ) -> Result<bool, TreeError> {
        let low = self.low_leaf(nullifier, w)?;
        if low.exists {
            return Ok(false);
        }
        let leaf = IndexedLeaf {
            leaf: NullifierLeafValue { nullifier: *nullifier },
            ..Default::default()
        };
        self.insert(&low, leaf, w)?;
        Ok(true)
    }
}

/// The public data tree.
pub type PublicDataTree = IndexedTree<PublicDataLeaf>;

impl IndexedTree<PublicDataLeaf> {
    /// The value at `slot`; zero if it was never written.
    pub fn read_slot<W: Witness>(&mut self, slot: &Fr, w: &mut W) -> Result<Fr, TreeError> {
        let low = self.low_leaf(slot, w)?;
        Ok(if low.exists { low.leaf.leaf.value } else { Fr::ZERO })
    }

    /// Writes `value` at `slot`: in place if the slot exists, as a new leaf otherwise.
    pub fn write_slot<W: Witness>(
        &mut self,
        slot: &Fr,
        value: &Fr,
        w: &mut W,
    ) -> Result<(), TreeError> {
        let low = self.low_leaf(slot, w)?;
        if low.exists {
            let mut leaf = low.leaf;
            leaf.leaf.value = *value;
            return self.tree.write(low.index, leaf, w);
        }
        let leaf = IndexedLeaf {
            leaf: PublicDataLeafValue { slot: *slot, value: *value },
            ..Default::default()
        };
        self.insert(&low, leaf, w)
    }
}
