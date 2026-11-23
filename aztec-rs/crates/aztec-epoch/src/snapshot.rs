//! The world state the epoch starts from, as a witness source for a host: what the fixture dumped
//! from the node's world state at the block before the epoch (`start` in `fixture.json`).
//!
//! Every value is the start state's, and serves at any later point of the epoch: the trees ask for
//! a first-touch witness only of a subtree they have not touched, which is still as it was at the
//! start. A low leaf is the one the trees hold if it covers the key, since a leaf inserted during
//! the epoch is held; otherwise the start state's.

use std::collections::BTreeMap;
use std::format;
use std::string::String;

use aztec_core::trees::{
    Flavour, Leaf, LeafPreimage, LoadedLeaves, NullifierLeaf, PublicDataLeaf, TreeError,
    WitnessSource, node_hash,
};
use aztec_core::types::{IndexedLeaf, MerkleTreeId, NullifierLeafValue, PublicDataLeafValue};
use aztec_crypto::{Fr, FrKey};

/// One tree's start state, as far as the dump goes.
#[derive(Clone, Debug)]
pub struct StartTree {
    flavour: Flavour,
    next_index: u64,
    /// Node hashes by level (0 for leaves) and index.
    nodes: BTreeMap<(u32, u64), Fr>,
    leaves: BTreeMap<u64, LeafPreimage>,
    /// The index of each dumped key's low leaf.
    low_leaves: BTreeMap<FrKey, u64>,
}

impl StartTree {
    pub fn new(flavour: Flavour, next_index: u64) -> StartTree {
        StartTree {
            flavour,
            next_index,
            nodes: BTreeMap::new(),
            leaves: BTreeMap::new(),
            low_leaves: BTreeMap::new(),
        }
    }

    /// Adds leaf `index` and its sibling path: the siblings, and the path's own nodes. A path goes
    /// up only as far as the nodes it computes are new: at the first level where this node and its
    /// sibling are both held, with these values, an earlier path made the rest of the chain. It is
    /// an error if a node or sibling is held with another value: the paths disagree.
    pub fn add_path(&mut self, index: u64, leaf: LeafPreimage, path: &[Fr]) -> Result<(), String> {
        let mut hash = leaf_hash(&leaf);
        self.leaves.insert(index, leaf);
        for (level, sibling) in path.iter().enumerate() {
            let level = level as u32;
            let i = index >> level;
            let held = (self.nodes.get(&(level, i)), self.nodes.get(&(level, i ^ 1)));
            if held.0.is_some_and(|h| *h != hash) || held.1.is_some_and(|s| s != sibling) {
                return Err(format!(
                    "the start state's paths disagree about the node at level {level}, index {}",
                    if held.0.is_some_and(|h| *h != hash) { i } else { i ^ 1 }
                ));
            }
            if held.0.is_some() && held.1.is_some() {
                return Ok(());
            }
            self.nodes.insert((level, i), hash);
            self.nodes.insert((level, i ^ 1), *sibling);
            hash = if i & 1 == 0 {
                node_hash(self.flavour.separator, hash, *sibling)
            } else {
                node_hash(self.flavour.separator, *sibling, hash)
            };
        }
        Ok(())
    }

    /// [`StartTree::add_path`] going up every level, whatever it holds: the nodes that the paths
    /// give, to compare with.
    #[cfg(test)]
    pub(crate) fn add_path_in_full(&mut self, index: u64, leaf: LeafPreimage, path: &[Fr]) {
        let mut hash = leaf_hash(&leaf);
        self.leaves.insert(index, leaf);
        for (level, sibling) in path.iter().enumerate() {
            let i = index >> level;
            self.nodes.insert((level as u32, i), hash);
            self.nodes.insert((level as u32, i ^ 1), *sibling);
            hash = if i & 1 == 0 {
                node_hash(self.flavour.separator, hash, *sibling)
            } else {
                node_hash(self.flavour.separator, *sibling, hash)
            };
        }
    }

    /// Whether `other` holds the same nodes, leaves and low leaves.
    #[cfg(test)]
    pub(crate) fn same_contents(&self, other: &StartTree) -> bool {
        self.next_index == other.next_index
            && self.nodes == other.nodes
            && self.leaves == other.leaves
            && self.low_leaves == other.low_leaves
    }

    pub fn add_low_leaf(&mut self, key: Fr, index: u64) {
        self.low_leaves.insert(key.key(), index);
    }

    fn node(&self, level: u32, index: u64) -> Option<Fr> {
        if let Some(hash) = self.nodes.get(&(level, index)) {
            return Some(*hash);
        }
        let first = index.checked_shl(level)?;
        (first >= self.next_index).then(|| self.flavour.zeros.get(level as usize).copied())?
    }
}

fn leaf_hash(leaf: &LeafPreimage) -> Fr {
    match leaf {
        LeafPreimage::Value(v) => *v,
        LeafPreimage::Nullifier(l) => l.hash(),
        LeafPreimage::PublicData(l) => l.hash(),
    }
}

/// The next key and whether a leaf covers `key`: its key is `key`, or below it with no next key
/// or one above it.
pub fn covers(leaf: &LeafPreimage, key: &Fr) -> bool {
    let (Some(k), next) = (leaf.key(), next_key(leaf)) else { return false };
    k == *key || (key.gt(&k) && (next.is_zero() || next.gt(key)))
}

fn next_key(leaf: &LeafPreimage) -> Fr {
    match leaf {
        LeafPreimage::Value(_) => Fr::ZERO,
        LeafPreimage::Nullifier(l) => l.next_key,
        LeafPreimage::PublicData(l) => l.next_key,
    }
}

/// The start state of the trees the dump covers.
#[derive(Clone, Debug, Default)]
pub struct SnapshotSource {
    trees: BTreeMap<u8, StartTree>,
}

impl SnapshotSource {
    pub fn insert(&mut self, tree: MerkleTreeId, start: StartTree) {
        self.trees.insert(tree as u8, start);
    }

    fn tree(&self, tree: MerkleTreeId) -> Result<&StartTree, TreeError> {
        self.trees.get(&(tree as u8)).ok_or(TreeError::WitnessMissing(tree))
    }
}

impl WitnessSource for SnapshotSource {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        if let Some((index, leaf)) = loaded.loaded_low_leaf(key)
            && covers(&leaf, key)
        {
            return Ok(index);
        }
        self.tree(tree)?.low_leaves.get(&key.key()).copied().ok_or(TreeError::WitnessMissing(tree))
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        self.tree(tree)?.leaves.get(&index).copied().ok_or(TreeError::WitnessMissing(tree))
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        let start = self.tree(tree)?;
        for (level, sibling) in out.iter_mut().enumerate() {
            let level = level as u32;
            *sibling =
                start.node(level, (index >> level) ^ 1).ok_or(TreeError::WitnessMissing(tree))?;
        }
        Ok(())
    }
}

/// A leaf of `tree` from the fields the fixture dumps: the value of an append-only tree's leaf, or
/// an indexed leaf's preimage (key, value for public data, next key, next index); no fields for an
/// empty leaf.
pub fn leaf_from_fields(tree: MerkleTreeId, f: &[Fr]) -> Result<LeafPreimage, String> {
    let index =
        |v: &Fr| v.to_u64().ok_or_else(|| format!("a leaf's next index is out of range: {v:?}"));
    Ok(match (tree, f) {
        (MerkleTreeId::NullifierTree, []) => LeafPreimage::Nullifier(NullifierLeaf::default()),
        (MerkleTreeId::NullifierTree, [nullifier, next_key, next_index]) => {
            LeafPreimage::Nullifier(IndexedLeaf {
                leaf: NullifierLeafValue { nullifier: *nullifier },
                next_key: *next_key,
                next_index: index(next_index)?,
            })
        }
        (MerkleTreeId::PublicDataTree, []) => LeafPreimage::PublicData(PublicDataLeaf::default()),
        (MerkleTreeId::PublicDataTree, [slot, value, next_key, next_index]) => {
            LeafPreimage::PublicData(IndexedLeaf {
                leaf: PublicDataLeafValue { slot: *slot, value: *value },
                next_key: *next_key,
                next_index: index(next_index)?,
            })
        }
        (MerkleTreeId::NullifierTree | MerkleTreeId::PublicDataTree, _) => {
            return Err(format!("{tree:?}: a leaf of {} fields", f.len()));
        }
        (_, []) => LeafPreimage::Value(Fr::ZERO),
        (_, [value]) => LeafPreimage::Value(*value),
        (_, _) => return Err(format!("{tree:?}: a leaf of {} fields", f.len())),
    })
}
