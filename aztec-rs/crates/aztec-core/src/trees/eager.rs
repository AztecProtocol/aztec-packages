//! A tree that holds all of itself and hashes on every write: the reference the partial trees are
//! tested against, and a [`WitnessSource`] for inputs made up on a host.

use alloc::collections::BTreeMap;

use aztec_crypto::Fr;

use super::{
    Flavour, KeyedLeaf, Leaf, LeafPreimage, LoadedLeaves, TAIL_NEXT_KEY, TreeError, WitnessSource,
};
use crate::types::{AppendOnlyTreeSnapshot, MerkleTreeId};

/// A whole tree, sparse in memory: untouched subtrees are the empty subtree.
#[derive(Clone, Debug)]
pub struct EagerTree<L> {
    id: MerkleTreeId,
    height: u32,
    flavour: Flavour,
    /// The hashes of the nodes of nonempty subtrees, by level (0 for leaves) and index.
    nodes: BTreeMap<(u32, u64), Fr>,
    leaves: BTreeMap<u64, L>,
    next_index: u64,
}

impl<L: Leaf> EagerTree<L> {
    /// An empty tree.
    pub fn new(id: MerkleTreeId, height: u32, flavour: Flavour) -> EagerTree<L> {
        EagerTree {
            id,
            height,
            flavour,
            nodes: BTreeMap::new(),
            leaves: BTreeMap::new(),
            next_index: 0,
        }
    }

    pub fn id(&self) -> MerkleTreeId {
        self.id
    }

    pub fn next_index(&self) -> u64 {
        self.next_index
    }

    fn zero(&self, level: u32) -> Fr {
        self.flavour.zeros.get(level as usize).copied().unwrap_or_default()
    }

    fn node(&self, level: u32, index: u64) -> Fr {
        self.nodes.get(&(level, index)).copied().unwrap_or_else(|| self.zero(level))
    }

    pub fn root(&self) -> Fr {
        self.node(self.height, 0)
    }

    pub fn snapshot(&self) -> AppendOnlyTreeSnapshot {
        AppendOnlyTreeSnapshot { root: self.root(), next_available_leaf_index: self.next_index }
    }

    pub fn get(&self, index: u64) -> L {
        self.leaves.get(&index).copied().unwrap_or_default()
    }

    /// Sets leaf `index` and rehashes its path.
    pub fn set(&mut self, index: u64, content: L) {
        self.leaves.insert(index, content);
        let mut hash = content.hash();
        let mut i = index;
        for level in 0..self.height {
            self.nodes.insert((level, i), hash);
            let sibling = self.node(level, i ^ 1);
            hash = if i & 1 == 0 {
                self.flavour.node(hash, sibling)
            } else {
                self.flavour.node(sibling, hash)
            };
            i >>= 1;
        }
        self.nodes.insert((self.height, 0), hash);
    }

    pub fn append(&mut self, content: L) -> u64 {
        let index = self.next_index;
        self.set(index, content);
        self.next_index += 1;
        index
    }

    pub fn pad(&mut self, count: u64) {
        self.next_index += count;
    }

    /// The siblings of leaf `index`, from the leaf's up.
    pub fn siblings_of(&self, index: u64, out: &mut [Fr]) {
        let mut i = index;
        for (level, sibling) in out.iter_mut().enumerate() {
            *sibling = self.node(level as u32, i ^ 1);
            i >>= 1;
        }
    }
}

impl<L: KeyedLeaf> EagerTree<L> {
    /// An indexed tree as a node starts it (bb `ReferenceWorldState::build_genesis`): `padding(i)`
    /// for the `initial_size - prefill.len()` leaves the prefill leaves free, then `prefill`, linked
    /// in that order as one chain, the last leaf to [`TAIL_NEXT_KEY`] at index 0. The keys must
    /// ascend; that is not checked.
    pub fn genesis(
        id: MerkleTreeId,
        height: u32,
        flavour: Flavour,
        initial_size: u64,
        padding: impl Fn(u64) -> L,
        prefill: &[L],
    ) -> EagerTree<L> {
        let mut tree = EagerTree::new(id, height, flavour);
        let padded = initial_size.saturating_sub(prefill.len() as u64);
        let leaves = (0..padded).map(padding).chain(prefill.iter().copied());
        let mut previous: Option<L> = None;
        for leaf in leaves {
            if let Some(mut p) = previous {
                p.set_next(leaf.key(), tree.next_index + 1);
                tree.append(p);
            }
            previous = Some(leaf);
        }
        if let Some(mut last) = previous {
            last.set_next(TAIL_NEXT_KEY, 0);
            tree.append(last);
        }
        tree
    }

    /// The index of the nonempty leaf with the largest key not above `key`.
    pub fn low_index(&self, key: &Fr) -> Option<u64> {
        low_leaf_index(self.leaves.iter().map(|(i, leaf)| (*i, (*leaf).into())), key)
    }

    /// Inserts `leaf` linked into key order; `false`, with nothing changed, if its key exists or
    /// it has no low leaf.
    pub fn insert(&mut self, leaf: L) -> bool {
        let Some(low_index) = self.low_index(&leaf.key()) else { return false };
        let mut low = self.get(low_index);
        if low.key() == leaf.key() {
            return false;
        }
        let mut new = leaf;
        new.set_next(low.next_key(), low.next_index());
        low.set_next(leaf.key(), self.next_index);
        self.set(low_index, low);
        self.append(new);
        true
    }

    /// The leaf whose key is `key`, with its index.
    pub fn find(&self, key: &Fr) -> Option<(u64, L)> {
        let index = self.low_index(key)?;
        let leaf = self.get(index);
        (leaf.key() == *key).then_some((index, leaf))
    }
}

/// The index of the nonempty indexed leaf among `leaves` with the largest key not above `key`.
pub fn low_leaf_index(leaves: impl Iterator<Item = (u64, LeafPreimage)>, key: &Fr) -> Option<u64> {
    let mut best: Option<(Fr, u64)> = None;
    for (index, leaf) in leaves {
        let Some(k) = leaf.key() else { continue };
        if k.gt(key) || leaf.is_empty() {
            continue;
        }
        if best.is_none_or(|(b, _)| k.gt(&b)) {
            best = Some((k, index));
        }
    }
    best.map(|(_, index)| index)
}

impl<L: Leaf> WitnessSource for EagerTree<L> {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        _: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        if tree != self.id {
            return Err(TreeError::WitnessMissing(tree));
        }
        low_leaf_index(self.leaves.iter().map(|(i, leaf)| (*i, (*leaf).into())), key)
            .ok_or(TreeError::WitnessMissing(tree))
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        if tree != self.id {
            return Err(TreeError::WitnessMissing(tree));
        }
        Ok(self.get(index).into())
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        if tree != self.id {
            return Err(TreeError::WitnessMissing(tree));
        }
        self.siblings_of(index, out);
        Ok(())
    }
}
