//! The out hash: the root of the tree of the L2-to-L1 messages that a checkpoint header commits to
//! and that L1's Outbox lets be consumed (`out_hash.ts`; in the rollup circuits, the tx base's
//! `compute_kernel_out_hash` and the merges' `accumulate_out_hash`).
//!
//! Every node is [`node`] of its children. The tree has four levels:
//!
//! | Level | Leaves | Tree |
//! | --- | --- | --- |
//! | transaction | its message hashes ([`crate::blob_data::l2_to_l1_message_hash`]) | [`unbalanced_root`] |
//! | block | its transactions' out hashes | [`wonky_root`] |
//! | checkpoint | its blocks' out hashes | [`wonky_root`] |
//! | epoch | its checkpoints' out hashes, checkpoint `i` at leaf `i`, the rest zero | balanced, of height `OUT_HASH_TREE_HEIGHT` ([`EpochTree`]) |
//!
//! A checkpoint header's `epoch_out_hash` is the epoch tree's root after its checkpoint's leaf, so
//! it commits to the messages of the epoch's checkpoints up to it.

use avm_sim_core::constants::OUT_HASH_TREE_HEIGHT;
use avm_sim_core::hashing::sha256_to_field;
use avm_sim_crypto::Fr;

/// A node of the tree: `sha256_to_field` of its children's 32 big-endian bytes each.
pub fn node(left: Fr, right: Fr) -> Fr {
    let mut bytes = [0u8; 64];
    bytes[..32].copy_from_slice(&left.to_be_bytes());
    bytes[32..].copy_from_slice(&right.to_be_bytes());
    sha256_to_field(&bytes)
}

/// The number of leaves of an unbalanced tree's left subtree: the largest power of two below `n`,
/// for `n >= 2`.
fn split(n: usize) -> usize {
    1 << (usize::BITS - 1 - (n - 1).leading_zeros())
}

/// The root of the unbalanced tree of `leaves` (`computeUnbalancedShaRoot`): zero without leaves,
/// the leaf if it is alone, else the node of the roots of the largest prefix of a power-of-two
/// length and of the rest.
pub fn unbalanced_root(leaves: &[Fr]) -> Fr {
    match leaves {
        [] => Fr::ZERO,
        [leaf] => *leaf,
        _ => {
            let (left, right) = leaves.split_at(split(leaves.len()));
            node(unbalanced_root(left), unbalanced_root(right))
        }
    }
}

/// The root of the wonky tree of `leaves` (`computeWonkyShaRoot`): [`unbalanced_root`]'s tree, but
/// a node with a zero child is its other child. A zero leaf keeps its place, so it shapes the tree.
pub fn wonky_root(leaves: &[Fr]) -> Fr {
    match leaves {
        [] => Fr::ZERO,
        [leaf] => *leaf,
        _ => {
            let (left, right) = leaves.split_at(split(leaves.len()));
            match (wonky_root(left), wonky_root(right)) {
                (left, right) if left.is_zero() => right,
                (left, right) if right.is_zero() => left,
                (left, right) => node(left, right),
            }
        }
    }
}

/// A transaction's out hash, from its message hashes in order.
pub fn tx_out_hash(message_hashes: &[Fr]) -> Fr {
    unbalanced_root(message_hashes)
}

/// A block's out hash, from its transactions' out hashes in order.
pub fn block_out_hash(tx_out_hashes: &[Fr]) -> Fr {
    wonky_root(tx_out_hashes)
}

/// A checkpoint's out hash, from its blocks' out hashes in order.
pub fn checkpoint_out_hash(block_out_hashes: &[Fr]) -> Fr {
    wonky_root(block_out_hashes)
}

const HEIGHT: usize = OUT_HASH_TREE_HEIGHT as usize;

/// The roots of the trees of zero leaves of heights 0 to `HEIGHT - 1`, each [`node`] of two of the
/// previous.
const ZEROS: [Fr; HEIGHT] = [
    Fr::ZERO,
    Fr::from_canonical_limbs_const([
        0xe8ea9831a92759fb,
        0x9b43003d2320d9f0,
        0x302798ef6ed30997,
        0x00f5a5fd42d16a20,
    ]),
    Fr::from_canonical_limbs_const([
        0x16772c4d294879c3,
        0xc3a87a1820030e2e,
        0x2b64b8f76841114a,
        0x0007638bb56b6dda,
    ]),
    Fr::from_canonical_limbs_const([
        0xdc6659594faa4316,
        0xbc344a9a4af335fa,
        0x863646bf36441755,
        0x00efcbdb79553ae6,
    ]),
    Fr::from_canonical_limbs_const([
        0x8793dcb0be53752c,
        0x8d5b064fa8a60e01,
        0xa25f7acbebe69e63,
        0x00089a9d421a82c4,
    ]),
];

/// The epoch's tree of checkpoint out hashes, appended to one checkpoint at a time
/// (`accumulateCheckpointOutHashes`).
#[derive(Clone, Default, Debug)]
pub struct EpochTree {
    /// At each height, the root of the last complete subtree of that height that is a left child.
    frontier: [Fr; HEIGHT],
    leaves: usize,
}

impl EpochTree {
    /// Appends `leaf` and returns the tree's root, in `HEIGHT` hashes; `None` if the tree is full.
    pub fn append(&mut self, leaf: Fr) -> Option<Fr> {
        let index = self.leaves;
        if index >= 1 << HEIGHT {
            return None;
        }
        let mut root = leaf;
        for (height, (frontier, zero)) in self.frontier.iter_mut().zip(ZEROS).enumerate() {
            if (index >> height) & 1 == 1 {
                root = node(*frontier, root);
            } else {
                if (index + 1) % (1 << height) == 0 {
                    *frontier = root;
                }
                root = node(root, zero);
            }
        }
        self.leaves += 1;
        Some(root)
    }

    /// The number of leaves appended.
    pub fn len(&self) -> usize {
        self.leaves
    }

    pub fn is_empty(&self) -> bool {
        self.leaves == 0
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use avm_sim_core::constants::EMPTY_EPOCH_OUT_HASH;

    use super::*;

    fn f(n: u64) -> Fr {
        Fr::from_u64(n)
    }

    #[test]
    fn the_zero_subtrees_are_the_constants_and_the_empty_tree_is_the_protocols() {
        let mut zero = Fr::ZERO;
        for constant in ZEROS {
            assert_eq!(zero, constant);
            zero = node(zero, zero);
        }
        assert_eq!(zero, EMPTY_EPOCH_OUT_HASH);
    }

    #[test]
    fn a_wonky_tree_skips_zero_entries_in_their_places() {
        let (a, b, c, d) = (f(1), f(2), f(3), f(4));
        assert_eq!(wonky_root(&[a, Fr::ZERO, Fr::ZERO, d]), node(a, d));
        assert_eq!(wonky_root(&[Fr::ZERO, b, c]), node(b, c));
        assert_eq!(wonky_root(&[a, Fr::ZERO, c]), node(a, c));
        assert_eq!(wonky_root(&[Fr::ZERO; 5]), Fr::ZERO);
        assert_eq!(unbalanced_root(&[a, Fr::ZERO, c]), node(node(a, Fr::ZERO), c));
    }

    #[test]
    fn one_message_is_its_transactions_out_hash_and_one_transaction_its_blocks() {
        let message = f(7);
        assert_eq!(tx_out_hash(&[message]), message);
        let tx = tx_out_hash(&[f(1), f(2), f(3)]);
        assert_eq!(block_out_hash(&[Fr::ZERO, tx, Fr::ZERO, Fr::ZERO]), tx);
        assert_eq!(checkpoint_out_hash(&[Fr::ZERO, block_out_hash(&[tx])]), tx);
    }

    /// The trees have no domain separation between levels, and a block's tree skips the zero out
    /// hashes of transactions without messages. So a message moved to a transaction that sent none
    /// can leave the root as it was: a transaction's tree of `[a, b, c]` is `H(H(a, b), c)`, and so
    /// is a block's tree of `[H(a, b), c]`.
    #[test]
    fn the_out_hash_does_not_commit_to_which_transaction_sent_a_message() {
        let (a, b, c, d) = (f(1), f(2), f(3), f(4));
        let three_then_none = [tx_out_hash(&[a, b, c]), tx_out_hash(&[])];
        let two_then_one = [tx_out_hash(&[a, b]), tx_out_hash(&[c])];
        assert_eq!(block_out_hash(&three_then_none), block_out_hash(&two_then_one));
        let z = Fr::ZERO;
        assert_eq!(block_out_hash(&[a, z, z, z, z, d]), block_out_hash(&[z, a, z, z, z, d]));
        assert_ne!(block_out_hash(&[tx_out_hash(&[b, c]), a]), block_out_hash(&three_then_none));
    }

    #[test]
    fn the_epoch_tree_is_the_balanced_tree_of_its_leaves_padded_with_zeros() {
        let balanced = |leaves: &[Fr]| {
            let mut level: Vec<Fr> = leaves.to_vec();
            level.resize(1 << HEIGHT, Fr::ZERO);
            while level.len() > 1 {
                level = level.chunks(2).map(|pair| node(pair[0], pair[1])).collect();
            }
            level[0]
        };
        let leaves: Vec<Fr> =
            (0..32).map(|i| if i % 3 == 1 { Fr::ZERO } else { f(100 + i) }).collect();
        let mut tree = EpochTree::default();
        for k in 0..leaves.len() {
            assert_eq!(tree.append(leaves[k]), Some(balanced(&leaves[..=k])), "{k}");
        }
        assert_eq!(tree.len(), 32);
        assert_eq!(tree.append(f(1)), None);
    }
}
