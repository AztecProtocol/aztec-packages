//! The tx effects tree: the root a block header commits its transactions' effects to, one leaf
//! per transaction (`blob_data/tx_effect.nr` in the protocol circuits; `tx_effect.ts`,
//! `tx_effect_membership.ts` and `Body.computeTxEffectsTree` in TypeScript).
//!
//! | Value | Hash |
//! | --- | --- |
//! | category hash | zero for an empty category, else `sha256_to_field` of `DOM_SEP__TX_EFFECT_CATEGORY_HASH`'s 4 big-endian bytes and its fields' 32 each |
//! | categories hash | Poseidon2 of `DOM_SEP__TX_EFFECT_CATEGORIES_HASH`, the tx start marker, the fee and the seven category hashes |
//! | leaf | Poseidon2 of `DOM_SEP__TX_EFFECTS_TREE_LEAF`, the tx hash and the categories hash |
//! | node | Poseidon2 of `DOM_SEP__TX_EFFECTS_TREE` and its children |
//!
//! The tree over a block's leaves has the shape of [`unbalanced::root`], with no leaf skipped.
//!
//! The categories, in order, are the transaction's blob fields of its note hashes, nullifiers,
//! L2-to-L1 message hashes, public data writes, private logs and public logs, then its contract
//! class log's contract address and hash as the kernel outputs it. [`crate::blob_data::TxEffect`]
//! hashes the slices it writes.

use alloc::vec::Vec;
use avm_sim_core::constants::generated::{
    DOM_SEP__TX_EFFECT_CATEGORIES_HASH, DOM_SEP__TX_EFFECT_CATEGORY_HASH, DOM_SEP__TX_EFFECTS_TREE,
    DOM_SEP__TX_EFFECTS_TREE_LEAF,
};

use avm_sim_core::hashing::sha256_to_field;
use avm_sim_crypto::{Fr, poseidon2};

use crate::unbalanced;

/// The number of categories of a transaction's effects.
pub const CATEGORIES: usize = 7;

/// Poseidon2 of `separator`, then `fields`.
pub fn hash_with_separator(separator: u128, fields: &[Fr]) -> Fr {
    let mut sponge = poseidon2::Sponge::new(1 + fields.len());
    sponge.absorb(Fr::from_u128(separator));
    for f in fields {
        sponge.absorb(*f);
    }
    sponge.squeeze()
}

/// The hash of a category of a transaction's effects: zero if it is empty, else `sha256_to_field`
/// of `DOM_SEP__TX_EFFECT_CATEGORY_HASH`'s 4 big-endian bytes, then its fields' 32 each.
pub fn category_hash(fields: &[Fr]) -> Fr {
    if fields.is_empty() {
        return Fr::ZERO;
    }
    let mut bytes = Vec::with_capacity(4 + 32 * fields.len());
    bytes.extend_from_slice(&(DOM_SEP__TX_EFFECT_CATEGORY_HASH as u32).to_be_bytes());
    for f in fields {
        bytes.extend_from_slice(&f.to_be_bytes());
    }
    sha256_to_field(&bytes)
}

/// The hash of a transaction's effects, from its tx start marker, its fee and its category hashes.
pub fn categories_hash(
    tx_start_marker: Fr,
    transaction_fee: Fr,
    categories: &[Fr; CATEGORIES],
) -> Fr {
    let mut preimage = [Fr::ZERO; 2 + CATEGORIES];
    preimage[0] = tx_start_marker;
    preimage[1] = transaction_fee;
    preimage[2..].copy_from_slice(categories);
    hash_with_separator(DOM_SEP__TX_EFFECT_CATEGORIES_HASH, &preimage)
}

/// A transaction's leaf.
pub fn leaf(tx_hash: Fr, categories_hash: Fr) -> Fr {
    hash_with_separator(DOM_SEP__TX_EFFECTS_TREE_LEAF, &[tx_hash, categories_hash])
}

pub fn node(left: Fr, right: Fr) -> Fr {
    hash_with_separator(DOM_SEP__TX_EFFECTS_TREE, &[left, right])
}

/// The root of a block's tree, from its transactions' leaves in order: zero without
/// transactions, the leaf of a single one.
pub fn root(leaves: &[Fr]) -> Fr {
    unbalanced::root(leaves, &node)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(n: u64) -> Fr {
        Fr::from_u64(n)
    }

    #[test]
    fn a_block_without_transactions_has_root_zero_and_one_transaction_its_leaf() {
        assert_eq!(root(&[]), Fr::ZERO);
        let leaf = leaf(f(1), f(2));
        assert_eq!(root(&[leaf]), leaf);
        assert_eq!(root(&[f(1), f(2), f(3)]), node(node(f(1), f(2)), f(3)));
        assert_ne!(root(&[f(1), Fr::ZERO]), f(1), "a zero leaf is not skipped");
    }

    #[test]
    fn an_empty_category_hashes_to_zero() {
        assert_eq!(category_hash(&[]), Fr::ZERO);
        assert_ne!(category_hash(&[Fr::ZERO]), Fr::ZERO);
    }

    #[test]
    fn a_category_hash_is_the_sha256_of_the_separator_and_its_fields() {
        let mut bytes = alloc::vec![0u8; 4 + 64];
        bytes[..4].copy_from_slice(&1030022731u32.to_be_bytes());
        bytes[35] = 7;
        bytes[67] = 9;
        assert_eq!(category_hash(&[f(7), f(9)]), sha256_to_field(&bytes));
    }
}
