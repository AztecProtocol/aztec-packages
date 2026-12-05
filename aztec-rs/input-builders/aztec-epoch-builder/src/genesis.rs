//! A start state held whole in memory ([`MemoryStart`]): every tree of the world state as an
//! [`EagerTree`], answering the builder's witness queries directly. It is for epochs made up on a
//! host (tests, synthetic epochs around real transactions), where there is no world state database
//! and no recorded seed.
//!
//! [`MemoryStart::genesis`] is the canonical genesis (block 0), in the build's hash family (pq1-fr
//! with `pq1fr`): the nullifier tree holds `GENESIS_NULLIFIER_PADDING` padding keys and the protocol
//! contracts' registration nullifiers, the public data tree 128 padding leaves, the note hash and
//! L1-to-L2 trees are empty, and the archive holds the genesis block header's hash; its roots are
//! the `GENESIS_*` constants. [`MemoryStart::append_block`] adds a block's header over the trees as
//! they are (for example a setup block whose state transactions anchor to).
//!
//! [`MemoryStart::new`] is a minimal world, not the canonical genesis: the indexed trees hold their
//! two head leaves (keys 0 and 1, the last linked to the build's tail key) and nothing else, the
//! append-only trees and the archive are empty.
//!
//! [`MemoryStart::epoch_start`] then appends blocks to the archive (any leaves the caller wants at
//! given indices, placeholders for the others) and the previous block's header, and returns the
//! [`EpochStart`] of the epoch after it.

use aztec_core::constants::{
    ARCHIVE_HEIGHT, GENESIS_PROTOCOL_NULLIFIERS, L1_TO_L2_MSG_TREE_HEIGHT, NOTE_HASH_TREE_HEIGHT,
    NULLIFIER_TREE_HEIGHT, PUBLIC_DATA_TREE_HEIGHT,
};
use aztec_core::trees::{
    EagerTree, L1_TO_L2, LeafPreimage, LoadedLeaves, MERKLE, NOTE_HASH, NULLIFIER, NullifierLeaf,
    PUBLIC_DATA, PublicDataLeaf, TreeError, WitnessSource,
};
use aztec_core::types::{
    IndexedLeaf, MerkleTreeId, NullifierLeafValue, PublicDataLeafValue, TreeSnapshots,
};
use aztec_crypto::Fr;
use aztec_epoch::header::BlockHeader;
use aztec_epoch::input::{Constants, Hints};

use crate::inputs::EpochStart;
use crate::low_leaf::covers;
use crate::seed::StartState;

/// The world state's trees, whole, in memory.
#[derive(Clone, Debug)]
pub struct MemoryStart {
    pub note_hash: EagerTree<Fr>,
    pub nullifier: EagerTree<NullifierLeaf>,
    pub public_data: EagerTree<PublicDataLeaf>,
    pub l1_to_l2: EagerTree<Fr>,
    pub archive: EagerTree<Fr>,
}

fn nullifier(key: Fr) -> NullifierLeaf {
    IndexedLeaf { leaf: NullifierLeafValue { nullifier: key }, ..Default::default() }
}

fn public_data(slot: Fr, value: Fr) -> PublicDataLeaf {
    IndexedLeaf { leaf: PublicDataLeafValue { slot, value }, ..Default::default() }
}

impl Default for MemoryStart {
    fn default() -> MemoryStart {
        MemoryStart::new()
    }
}

/// The indexed trees' prefill at genesis: 128 leaves each (bb `ReferenceWorldState::build_genesis`).
pub const GENESIS_PREFILL: u64 = 128;

impl MemoryStart {
    /// The minimal world: the indexed trees' heads, everything else empty.
    pub fn new() -> MemoryStart {
        let nullifiers = EagerTree::genesis(
            MerkleTreeId::NullifierTree,
            NULLIFIER_TREE_HEIGHT,
            NULLIFIER,
            2,
            |i| nullifier(Fr::from_u64(i)),
            &[],
        );
        let public = EagerTree::genesis(
            MerkleTreeId::PublicDataTree,
            PUBLIC_DATA_TREE_HEIGHT,
            PUBLIC_DATA,
            2,
            |i| public_data(Fr::from_u64(i), Fr::ZERO),
            &[],
        );
        MemoryStart::with_indexed(nullifiers, public)
    }

    /// The canonical genesis, block 0: its trees, and the archive holding the genesis block header's
    /// hash at index 0 (`GENESIS_ARCHIVE_ROOT`). The genesis header is all zero but its state, its
    /// last archive included (bb `compute_genesis_block_header_hash`).
    pub fn genesis() -> MemoryStart {
        let seeds: Vec<NullifierLeaf> =
            GENESIS_PROTOCOL_NULLIFIERS.iter().copied().map(nullifier).collect();
        let nullifiers = EagerTree::genesis(
            MerkleTreeId::NullifierTree,
            NULLIFIER_TREE_HEIGHT,
            NULLIFIER,
            GENESIS_PREFILL,
            |i| nullifier(Fr::from_u64(i)),
            &seeds,
        );
        let public = EagerTree::genesis(
            MerkleTreeId::PublicDataTree,
            PUBLIC_DATA_TREE_HEIGHT,
            PUBLIC_DATA,
            GENESIS_PREFILL,
            |i| public_data(Fr::from_u64(i), Fr::ZERO),
            &[],
        );
        let mut start = MemoryStart::with_indexed(nullifiers, public);
        let header = BlockHeader { state: start.snapshots(), ..Default::default() };
        start.archive.append(header.hash());
        start
    }

    /// Appends `header`, with its state and last archive set to the trees and the archive as they
    /// are now, to the archive as the next block; returns it. Its block number must be the
    /// archive's next index.
    pub fn append_block(&mut self, mut header: BlockHeader) -> Result<BlockHeader, String> {
        let n = header.global_variables.block_number;
        if u64::from(n) != self.archive.next_index() {
            return Err(format!(
                "block {n}, but the archive's next block is {}",
                self.archive.next_index()
            ));
        }
        header.state = self.snapshots();
        header.last_archive = self.archive.snapshot();
        self.archive.append(header.hash());
        Ok(header)
    }

    fn with_indexed(
        nullifier: EagerTree<NullifierLeaf>,
        public_data: EagerTree<PublicDataLeaf>,
    ) -> MemoryStart {
        MemoryStart {
            note_hash: EagerTree::new(MerkleTreeId::NoteHashTree, NOTE_HASH_TREE_HEIGHT, NOTE_HASH),
            nullifier,
            public_data,
            l1_to_l2: EagerTree::new(
                MerkleTreeId::L1ToL2MessageTree,
                L1_TO_L2_MSG_TREE_HEIGHT,
                L1_TO_L2,
            ),
            archive: EagerTree::new(MerkleTreeId::Archive, ARCHIVE_HEIGHT, MERKLE),
        }
    }

    /// Inserts a nullifier; false if it is there already.
    pub fn insert_nullifier(&mut self, key: Fr) -> bool {
        self.nullifier.insert(nullifier(key))
    }

    /// Writes the public data leaf of `slot` (a leaf slot), inserting it if it is new.
    pub fn write_public_data(&mut self, slot: Fr, value: Fr) {
        match self.public_data.find(&slot) {
            Some((index, mut leaf)) => {
                leaf.leaf.value = value;
                self.public_data.set(index, leaf);
            }
            None => {
                self.public_data.insert(public_data(slot, value));
            }
        }
    }

    /// The trees' snapshots, as a block header holds them.
    pub fn snapshots(&self) -> TreeSnapshots {
        TreeSnapshots {
            l1_to_l2_message_tree: self.l1_to_l2.snapshot(),
            note_hash_tree: self.note_hash.snapshot(),
            nullifier_tree: self.nullifier.snapshot(),
            public_data_tree: self.public_data.snapshot(),
        }
    }

    /// Fills the archive up to block `previous - 1` (the leaf of block `n` is `leaves`' entry for
    /// `n` if it has one, a placeholder otherwise), appends the header of block `previous` over
    /// the trees as they are now with `previous_header`'s global variables, and returns the start
    /// of the epoch whose first block is `previous + 1`. The archive must be shorter than
    /// `previous`, and `leaves`' blocks below it.
    pub fn epoch_start(
        &mut self,
        constants: Constants,
        mut previous_header: BlockHeader,
        leaves: &[(u32, Fr)],
    ) -> Result<EpochStart, String> {
        let previous = previous_header.global_variables.block_number;
        if self.archive.next_index() > u64::from(previous) {
            return Err(format!("the archive already holds block {previous}"));
        }
        for &(n, _) in leaves {
            if n >= previous || u64::from(n) < self.archive.next_index() {
                return Err(format!("an archive leaf for block {n}, not below {previous}"));
            }
        }
        while self.archive.next_index() < u64::from(previous) {
            let n = self.archive.next_index() as u32;
            let leaf = leaves
                .iter()
                .find(|(at, _)| *at == n)
                .map_or_else(|| Fr::from_u64(0x5ee0_0000 + u64::from(n)), |(_, leaf)| *leaf);
            self.archive.append(leaf);
        }
        previous_header.state = self.snapshots();
        previous_header.last_archive = self.archive.snapshot();
        self.archive.append(previous_header.hash());
        Ok(EpochStart {
            constants,
            protocol_contracts: Default::default(),
            previous_block: previous_header,
            hints: Hints {
                previous_archive_root: self.archive.root(),
                previous_inbox_rolling_hash: Fr::ZERO,
            },
        })
    }

    fn source(&mut self, tree: MerkleTreeId) -> &mut dyn WitnessSource {
        match tree {
            MerkleTreeId::NoteHashTree => &mut self.note_hash,
            MerkleTreeId::NullifierTree => &mut self.nullifier,
            MerkleTreeId::PublicDataTree => &mut self.public_data,
            MerkleTreeId::L1ToL2MessageTree => &mut self.l1_to_l2,
            MerkleTreeId::Archive => &mut self.archive,
        }
    }
}

impl WitnessSource for MemoryStart {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        // The epoch's own insertions are not in these start trees: a leaf the epoch inserted
        // before this query may be the low leaf, and a start leaf's next key may be stale.
        if let Some((index, leaf)) = loaded.loaded_low_leaf(key)
            && covers(&leaf, key)
        {
            return Ok(index);
        }
        self.source(tree).low_leaf_index(tree, key, loaded)
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        self.source(tree).leaf(tree, index)
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        self.source(tree).siblings(tree, index, out)
    }
}

impl StartState for MemoryStart {}

#[cfg(test)]
mod tests {
    use super::*;

    struct Loaded(Option<(u64, LeafPreimage)>);

    impl LoadedLeaves for Loaded {
        fn loaded_low_leaf(&self, _: &Fr) -> Option<(u64, LeafPreimage)> {
            self.0
        }
    }

    /// The canonical genesis has the `GENESIS_*` roots of the build's hash family.
    #[test]
    fn the_genesis_is_canonical() {
        use aztec_core::constants::{GENESIS_ARCHIVE_ROOT, GENESIS_NULLIFIER_TREE_ROOT};
        let start = MemoryStart::genesis();
        assert_eq!(start.nullifier.root(), GENESIS_NULLIFIER_TREE_ROOT);
        assert_eq!(start.nullifier.next_index(), GENESIS_PREFILL);
        assert_eq!(start.public_data.next_index(), GENESIS_PREFILL);
        assert_eq!(start.archive.root(), GENESIS_ARCHIVE_ROOT);
        assert_eq!(start.archive.next_index(), 1);
    }

    /// A nullifier the epoch inserted (leaf 2, key 5) is the low leaf of a larger key, not the
    /// start tree's leaf 1, whose next key the insertion changed.
    #[test]
    fn the_epochs_own_leaves_answer_first() {
        let mut start = MemoryStart::new();
        let key = Fr::from_u64(7);
        let none = Loaded(None);
        assert_eq!(start.low_leaf_index(MerkleTreeId::NullifierTree, &key, &none), Ok(1));
        let inserted = Loaded(Some((2, LeafPreimage::Nullifier(nullifier(Fr::from_u64(5))))));
        assert_eq!(start.low_leaf_index(MerkleTreeId::NullifierTree, &key, &inserted), Ok(2));
        // A loaded leaf that does not cover the key (a larger one) is not taken.
        let above = Loaded(Some((2, LeafPreimage::Nullifier(nullifier(Fr::from_u64(9))))));
        assert_eq!(start.low_leaf_index(MerkleTreeId::NullifierTree, &key, &above), Ok(1));
    }
}
