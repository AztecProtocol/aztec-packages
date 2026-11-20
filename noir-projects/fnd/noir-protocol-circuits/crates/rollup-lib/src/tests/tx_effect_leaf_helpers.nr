use types::{
    constants::{
        DOM_SEP__TX_EFFECT_CATEGORIES_HASH, DOM_SEP__TX_EFFECT_CATEGORY_HASH,
        DOM_SEP__TX_EFFECTS_TREE_LEAF,
    },
    hash::{poseidon2_hash_with_separator, sha256_to_field},
};

/// Hashes all fields of one non-empty effect category into a single category hash: the SHA-256 of the separator as
/// 4 big-endian bytes and every field as 32 big-endian bytes.
pub fn tx_effect_category_hash<let N: u32>(blob_fields: [Field; N]) -> Field {
    let separator_bytes: [u8; 4] = (DOM_SEP__TX_EFFECT_CATEGORY_HASH as Field).to_be_bytes();
    let mut bytes = [0 as u8; 4 + N * 32];
    for i in 0..4 {
        bytes[i] = separator_bytes[i];
    }
    for i in 0..N {
        let field_bytes: [u8; 32] = blob_fields[i].to_be_bytes();
        for j in 0..32 {
            bytes[4 + i * 32 + j] = field_bytes[j];
        }
    }
    sha256_to_field(bytes)
}

/// The expected tx effects tree leaf of a tx, computed independently of the code under test.
/// `tx_effect_category_hashes` commit to note hashes, nullifiers, L2-to-L1 messages, public-data writes, private
/// logs, public logs and contract-class logs, in that order.
pub fn expected_tx_effects_tree_leaf(
    tx_hash: Field,
    tx_start_marker: Field,
    transaction_fee: Field,
    tx_effect_category_hashes: [Field; 7],
) -> Field {
    let tx_effect_categories_hash = poseidon2_hash_with_separator(
        [tx_start_marker, transaction_fee].concat(tx_effect_category_hashes),
        DOM_SEP__TX_EFFECT_CATEGORIES_HASH,
    );
    poseidon2_hash_with_separator(
        [tx_hash, tx_effect_categories_hash],
        DOM_SEP__TX_EFFECTS_TREE_LEAF,
    )
}
