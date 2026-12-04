//! The partial tree: see the [module documentation](super).

use alloc::vec::Vec;

use aztec_crypto::{Fr, poseidon2};

use super::{
    KeyedLeaf, Leaf, LeafPreimage, LoadedLeaves, Permutations, TreeError, Witness, low_leaf_index,
};
use crate::types::{AppendOnlyTreeSnapshot, MerkleTreeId};

/// The height of the tallest tree.
pub const MAX_HEIGHT: usize = 42;

/// The capacity IV of a Poseidon2 hash of three elements: its length shifted left by 64 bits.
pub(super) const IV3: Fr = Fr::from_canonical_limbs_const([0, 3, 0, 0]);

const NONE: u32 = u32::MAX;
const ROOT: u32 = 0;

/// How a tree hashes its nodes: the domain separator of its node hash, and the hash of an all-empty
/// subtree at each level (`zeros[0]` is the empty leaf's, zero). With the `pq1fr` feature, a tree
/// whose `pq1fr` domain is set hashes its nodes with pq1-fr in that domain instead.
#[derive(Clone, Copy, Debug)]
pub struct Flavour {
    pub separator: Fr,
    pub zeros: &'static [Fr],
    #[cfg(feature = "pq1fr")]
    pub pq1fr: Option<crate::pq1fr::Domain>,
}

impl Flavour {
    /// A tree hashing its nodes with Poseidon2 and `separator`.
    pub const fn poseidon2(separator: Fr, zeros: &'static [Fr]) -> Flavour {
        Flavour {
            separator,
            zeros,
            #[cfg(feature = "pq1fr")]
            pq1fr: None,
        }
    }

    /// The hash of a node of this flavour from its children's.
    pub fn node(&self, left: Fr, right: Fr) -> Fr {
        #[cfg(feature = "pq1fr")]
        if let Some(domain) = self.pq1fr {
            return crate::pq1fr::hash2(domain, &left, &right);
        }
        node_hash(self.separator, left, right)
    }
}

/// The hash of a node from its children's: Poseidon2 of the separator and the two children.
pub fn node_hash(separator: Fr, left: Fr, right: Fr) -> Fr {
    let [hash, ..] = poseidon2::permutation([separator, left, right, IV3]);
    hash
}

#[derive(Clone, Copy, Debug)]
struct Node {
    /// A stub's hash, or the node's hash at the last root computation.
    hash: Fr,
    /// An inner node's children; a leaf's entry, then `NONE`; a stub's are both `NONE`.
    children: [u32; 2],
    /// The node or a descendant was written since the last root computation.
    pending: bool,
}

impl Node {
    fn stub(hash: Fr) -> Node {
        Node { hash, children: [NONE, NONE], pending: false }
    }
}

#[derive(Clone, Copy, Debug)]
struct JournalEntry<L> {
    index: u64,
    entry: u32,
    content: L,
    /// [`PartialTree::roots_computed`] at the write.
    roots_computed: u32,
}

#[derive(Clone, Copy, Debug)]
struct LeafEntry<L> {
    index: u64,
    content: L,
    /// The content at the last root computation, which the leaf node's hash is the hash of.
    hashed: L,
}

/// A Merkle tree of `L` leaves of which only the touched part is held (see the
/// [module documentation](super)).
#[derive(Clone, Debug)]
pub struct PartialTree<L> {
    id: MerkleTreeId,
    height: u32,
    flavour: Flavour,
    nodes: Vec<Node>,
    leaves: Vec<LeafEntry<L>>,
    next_index: u64,
    /// Leaf contents before writes made under an open checkpoint, to restore on a revert.
    journal: Vec<JournalEntry<L>>,
    /// The number of root computations so far.
    roots_computed: u32,
    /// Each open checkpoint's journal length and next index.
    checkpoints: Vec<(usize, u64)>,
    permutations: Permutations,
}

impl<L: Leaf> PartialTree<L> {
    /// The tree of snapshot `start`, nothing of it known but its root.
    pub fn new(
        id: MerkleTreeId,
        height: u32,
        flavour: Flavour,
        start: AppendOnlyTreeSnapshot,
    ) -> PartialTree<L> {
        PartialTree {
            id,
            height,
            flavour,
            nodes: alloc::vec![Node::stub(start.root)],
            leaves: Vec::new(),
            next_index: start.next_available_leaf_index,
            journal: Vec::new(),
            roots_computed: 0,
            checkpoints: Vec::new(),
            permutations: Permutations::default(),
        }
    }

    pub fn id(&self) -> MerkleTreeId {
        self.id
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The index the next appended leaf takes.
    pub fn next_index(&self) -> u64 {
        self.next_index
    }

    pub fn permutations(&self) -> Permutations {
        self.permutations
    }

    /// The nodes held, stubs included.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// The leaves held.
    pub fn leaf_count(&self) -> usize {
        self.leaves.len()
    }

    fn capacity_exceeded(&self, index: u64) -> bool {
        self.height < 64 && index >> self.height != 0
    }

    /// The content of leaf `index`.
    pub fn read<W: Witness>(&mut self, index: u64, w: &mut W) -> Result<L, TreeError> {
        let entry = self.touch(index, false, w)?;
        Ok(self.entry(entry)?.content)
    }

    /// Sets the content of leaf `index`.
    pub fn write<W: Witness>(
        &mut self,
        index: u64,
        content: L,
        w: &mut W,
    ) -> Result<(), TreeError> {
        let entry = self.touch(index, true, w)?;
        let id = self.id;
        let leaf = self.leaves.get_mut(entry as usize).ok_or(TreeError::Corrupt(id))?;
        if !self.checkpoints.is_empty() {
            self.journal.push(JournalEntry {
                index,
                entry,
                content: leaf.content,
                roots_computed: self.roots_computed,
            });
        }
        leaf.content = content;
        Ok(())
    }

    /// Writes `content` at the next index, and returns the index.
    pub fn append<W: Witness>(&mut self, content: L, w: &mut W) -> Result<u64, TreeError> {
        let index = self.next_index;
        if self.capacity_exceeded(index) {
            return Err(TreeError::TreeFull(self.id));
        }
        self.write(index, content, w)?;
        self.next_index = index + 1;
        Ok(index)
    }

    /// Advances the next index past `count` empty leaves.
    pub fn pad(&mut self, count: u64) -> Result<(), TreeError> {
        let next = self.next_index.checked_add(count).ok_or(TreeError::TreeFull(self.id))?;
        if next != 0 && self.capacity_exceeded(next - 1) {
            return Err(TreeError::TreeFull(self.id));
        }
        self.next_index = next;
        Ok(())
    }

    /// The tree's root, computed over the leaves written since the last computation.
    pub fn root(&mut self) -> Result<Fr, TreeError> {
        self.roots_computed = self.roots_computed.wrapping_add(1);
        self.rehash(ROOT, self.height)
    }

    pub fn snapshot(&mut self) -> Result<AppendOnlyTreeSnapshot, TreeError> {
        Ok(AppendOnlyTreeSnapshot {
            root: self.root()?,
            next_available_leaf_index: self.next_index,
        })
    }

    pub fn create_checkpoint(&mut self) {
        self.checkpoints.push((self.journal.len(), self.next_index));
    }

    pub fn commit_checkpoint(&mut self) -> Result<(), TreeError> {
        self.checkpoints.pop().ok_or(TreeError::NoCheckpoint(self.id))?;
        if self.checkpoints.is_empty() {
            self.journal.clear();
        }
        Ok(())
    }

    /// Restores the leaves and the next index of when the checkpoint was created. Pending flags
    /// stay set, and the root computation finds the restored leaves unchanged; a leaf whose root
    /// was computed since its write is marked pending again.
    pub fn revert_checkpoint(&mut self) -> Result<(), TreeError> {
        let (length, next_index) =
            self.checkpoints.pop().ok_or(TreeError::NoCheckpoint(self.id))?;
        while self.journal.len() > length {
            let Some(undo) = self.journal.pop() else { break };
            let id = self.id;
            self.leaves.get_mut(undo.entry as usize).ok_or(TreeError::Corrupt(id))?.content =
                undo.content;
            if undo.roots_computed != self.roots_computed {
                self.mark_pending(undo.index)?;
            }
        }
        self.next_index = next_index;
        Ok(())
    }

    /// Marks loaded leaf `index` and its ancestors pending.
    fn mark_pending(&mut self, index: u64) -> Result<(), TreeError> {
        let tree = self.id;
        let mut id = ROOT;
        let mut level = self.height;
        loop {
            let node = self.node_mut(id)?;
            let [first, second] = node.children;
            if first == NONE {
                return Err(TreeError::Corrupt(tree));
            }
            node.pending = true;
            if level == 0 {
                return Ok(());
            }
            level -= 1;
            id = if (index >> level) & 1 == 0 { first } else { second };
        }
    }

    fn node(&self, id: u32) -> Result<&Node, TreeError> {
        self.nodes.get(id as usize).ok_or(TreeError::Corrupt(self.id))
    }

    fn node_mut(&mut self, id: u32) -> Result<&mut Node, TreeError> {
        let tree = self.id;
        self.nodes.get_mut(id as usize).ok_or(TreeError::Corrupt(tree))
    }

    fn entry(&self, entry: u32) -> Result<&LeafEntry<L>, TreeError> {
        self.leaves.get(entry as usize).ok_or(TreeError::Corrupt(self.id))
    }

    fn push(&mut self, node: Node) -> u32 {
        self.nodes.push(node);
        (self.nodes.len() - 1) as u32
    }

    /// Walks to leaf `index`, expanding the stub where the walk ends, and returns the leaf's entry.
    /// With `mark`, the leaf and its ancestors become pending.
    fn touch<W: Witness>(&mut self, index: u64, mark: bool, w: &mut W) -> Result<u32, TreeError> {
        if self.capacity_exceeded(index) {
            return Err(TreeError::IndexOutOfRange(self.id));
        }
        let mut id = ROOT;
        let mut level = self.height;
        loop {
            let node = self.node_mut(id)?;
            let [first, second] = node.children;
            if first == NONE {
                return self.expand(id, level, index, mark, w);
            }
            node.pending |= mark;
            if level == 0 {
                return Ok(first);
            }
            level -= 1;
            id = if (index >> level) & 1 == 0 { first } else { second };
        }
    }

    /// Replaces the stub `id`, at `level` above the leaves, by the path down to leaf `index`.
    fn expand<W: Witness>(
        &mut self,
        id: u32,
        level: u32,
        index: u64,
        mark: bool,
        w: &mut W,
    ) -> Result<u32, TreeError> {
        let tree = self.id;
        let levels = level as usize;
        let stub = self.node(id)?.hash;
        let mut sibling_buffer = [Fr::ZERO; MAX_HEIGHT];
        let mut path_buffer = [Fr::ZERO; MAX_HEIGHT + 1];
        let siblings = sibling_buffer.get_mut(..levels).ok_or(TreeError::Corrupt(tree))?;
        let path = path_buffer.get_mut(..=levels).ok_or(TreeError::Corrupt(tree))?;
        let zeros = self.flavour.zeros.get(..=levels).ok_or(TreeError::Corrupt(tree))?;

        let content = if zeros.last() == Some(&stub) {
            for (s, z) in siblings.iter_mut().zip(zeros) {
                *s = *z;
            }
            path.copy_from_slice(zeros);
            L::default()
        } else {
            // Leaves from the next index on are empty, as every leaf of the tree was when it began.
            let content =
                if index >= self.next_index { L::default() } else { w.leaf(tree, index)? };
            w.siblings(tree, index, siblings)?;
            let mut hash = content.hash();
            for (l, (sibling, node)) in siblings.iter().zip(path.iter_mut()).enumerate() {
                *node = hash;
                hash = if (index >> l) & 1 == 0 {
                    self.flavour.node(hash, *sibling)
                } else {
                    self.flavour.node(*sibling, hash)
                };
            }
            self.permutations.first_touch += content.hash_permutations() + levels as u64;
            if hash != stub {
                return Err(TreeError::WitnessMismatch(tree));
            }
            if let Some(top) = path.last_mut() {
                *top = hash;
            }
            content
        };

        let mut current = id;
        for l in (0..levels).rev() {
            let (Some(&hash), Some(&sibling_hash)) = (path.get(l), siblings.get(l)) else {
                return Err(TreeError::Corrupt(tree));
            };
            let child = self.push(Node { hash, children: [NONE, NONE], pending: mark });
            let sibling = self.push(Node::stub(sibling_hash));
            let node = self.node_mut(current)?;
            node.children = if (index >> l) & 1 == 0 { [child, sibling] } else { [sibling, child] };
            node.pending |= mark;
            current = child;
        }
        let entry = self.leaves.len() as u32;
        self.leaves.push(LeafEntry { index, content, hashed: content });
        let node = self.node_mut(current)?;
        node.children = [entry, NONE];
        node.pending |= mark;
        Ok(entry)
    }

    /// The hash of node `id` at `level`, recomputed if it is pending.
    fn rehash(&mut self, id: u32, level: u32) -> Result<Fr, TreeError> {
        let node = *self.node(id)?;
        if !node.pending {
            return Ok(node.hash);
        }
        let [first, second] = node.children;
        let hash = if level == 0 {
            let tree = self.id;
            let leaf = self.leaves.get_mut(first as usize).ok_or(TreeError::Corrupt(tree))?;
            if leaf.content == leaf.hashed {
                node.hash
            } else {
                leaf.hashed = leaf.content;
                self.permutations.rehash += leaf.content.hash_permutations();
                leaf.content.hash()
            }
        } else {
            let (old_first, old_second) = (self.node(first)?.hash, self.node(second)?.hash);
            let new_first = self.rehash(first, level - 1)?;
            let new_second = self.rehash(second, level - 1)?;
            if new_first == old_first && new_second == old_second {
                node.hash
            } else {
                self.permutations.rehash += 1;
                self.flavour.node(new_first, new_second)
            }
        };
        let node = self.node_mut(id)?;
        node.hash = hash;
        node.pending = false;
        Ok(hash)
    }
}

impl<L: KeyedLeaf> LoadedLeaves for PartialTree<L> {
    fn loaded_low_leaf(&self, key: &Fr) -> Option<(u64, LeafPreimage)> {
        let index = low_leaf_index(self.leaves.iter().map(|e| (e.index, e.content.into())), key)?;
        let entry = self.leaves.iter().find(|e| e.index == index)?;
        Some((index, entry.content.into()))
    }
}
