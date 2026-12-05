//! Protocol constants with the types the simulator uses them at.
//!
//! The values come from `generated.rs`, which `scripts/gen_constants.sh` regenerates from the
//! protocol's Noir constants.

#[rustfmt::skip]
#[allow(dead_code)]
pub mod generated;
mod genesis;

pub use genesis::*;

use aztec_crypto::Fr;

use generated as g;

const fn to_u32(v: u128) -> u32 {
    assert!(v <= u32::MAX as u128);
    v as u32
}

const fn to_u64(v: u128) -> u64 {
    assert!(v <= u64::MAX as u128);
    v as u64
}

const fn to_usize(v: u128) -> usize {
    assert!(v <= u32::MAX as u128);
    v as usize
}

const fn to_fr(v: u128) -> Fr {
    Fr::from_canonical_limbs_const([v as u64, (v >> 64) as u64, 0, 0])
}

// The helpers below only run in constant evaluation, where a failed check is a build error.

#[allow(clippy::panic)]
const fn hex_digit(c: u8) -> u64 {
    match c {
        b'0'..=b'9' => (c - b'0') as u64,
        b'a'..=b'f' => (c - b'a' + 10) as u64,
        b'A'..=b'F' => (c - b'A' + 10) as u64,
        _ => panic!("invalid hex digit"),
    }
}

/// Parses a `0x`-prefixed hex string of at most 64 digits below the field modulus.
#[allow(clippy::indexing_slicing)]
const fn fr_from_hex(s: &str) -> Fr {
    let bytes = s.as_bytes();
    assert!(bytes.len() > 2 && bytes[0] == b'0' && bytes[1] == b'x' && bytes.len() <= 66);
    let mut limbs = [0u64; 4];
    let mut i = 2;
    while i < bytes.len() {
        let digit_from_right = bytes.len() - 1 - i;
        let limb = digit_from_right / 16;
        let shift = (digit_from_right % 16) * 4;
        limbs[limb] |= hex_digit(bytes[i]) << shift;
        i += 1;
    }
    Fr::from_canonical_limbs_const(limbs)
}

// Memory and tags.
pub const AVM_HIGHEST_MEM_ADDRESS: u32 = to_u32(g::AVM_HIGHEST_MEM_ADDRESS);
pub const MEM_TAG_FF: u8 = to_u32(g::MEM_TAG_FF) as u8;
pub const MEM_TAG_U1: u8 = to_u32(g::MEM_TAG_U1) as u8;
pub const MEM_TAG_U8: u8 = to_u32(g::MEM_TAG_U8) as u8;
pub const MEM_TAG_U16: u8 = to_u32(g::MEM_TAG_U16) as u8;
pub const MEM_TAG_U32: u8 = to_u32(g::MEM_TAG_U32) as u8;
pub const MEM_TAG_U64: u8 = to_u32(g::MEM_TAG_U64) as u8;
pub const MEM_TAG_U128: u8 = to_u32(g::MEM_TAG_U128) as u8;

// Transaction limits.
pub const MAX_NOTE_HASHES_PER_TX: usize = to_usize(g::MAX_NOTE_HASHES_PER_TX);
pub const MAX_NULLIFIERS_PER_TX: usize = to_usize(g::MAX_NULLIFIERS_PER_TX);
pub const MAX_L2_TO_L1_MSGS_PER_TX: usize = to_usize(g::MAX_L2_TO_L1_MSGS_PER_TX);
pub const MAX_ENQUEUED_CALLS_PER_TX: usize = to_usize(g::MAX_ENQUEUED_CALLS_PER_TX);
pub const MAX_TOTAL_PUBLIC_DATA_UPDATE_REQUESTS_PER_TX: usize =
    to_usize(g::MAX_TOTAL_PUBLIC_DATA_UPDATE_REQUESTS_PER_TX);
pub const MAX_PUBLIC_DATA_UPDATE_REQUESTS_PER_TX: usize =
    to_usize(g::MAX_PUBLIC_DATA_UPDATE_REQUESTS_PER_TX);
pub const MAX_PROTOCOL_CONTRACTS: usize = to_usize(g::MAX_PROTOCOL_CONTRACTS);
pub const MAX_PUBLIC_CALLS_TO_UNIQUE_CONTRACT_CLASS_IDS: usize =
    to_usize(g::MAX_PUBLIC_CALLS_TO_UNIQUE_CONTRACT_CLASS_IDS);
pub const FLAT_PUBLIC_LOGS_PAYLOAD_LENGTH: usize = to_usize(g::FLAT_PUBLIC_LOGS_PAYLOAD_LENGTH);
pub const PUBLIC_LOG_HEADER_LENGTH: u32 = to_u32(g::PUBLIC_LOG_HEADER_LENGTH);
pub const CONTRACT_CLASS_LOG_SIZE_IN_FIELDS: usize = to_usize(g::CONTRACT_CLASS_LOG_SIZE_IN_FIELDS);
pub const CONTRACT_CLASS_LOG_HEADER_LENGTH: usize = to_usize(g::CONTRACT_CLASS_LOG_HEADER_LENGTH);

// Trees.
pub const NOTE_HASH_TREE_LEAF_COUNT: u64 = to_u64(g::NOTE_HASH_TREE_LEAF_COUNT);
pub const L1_TO_L2_MSG_TREE_LEAF_COUNT: u64 = to_u64(g::L1_TO_L2_MSG_TREE_LEAF_COUNT);
pub const NOTE_HASH_TREE_HEIGHT: u32 = to_u32(g::NOTE_HASH_TREE_HEIGHT);
pub const NULLIFIER_TREE_HEIGHT: u32 = to_u32(g::NULLIFIER_TREE_HEIGHT);
pub const PUBLIC_DATA_TREE_HEIGHT: u32 = to_u32(g::PUBLIC_DATA_TREE_HEIGHT);
pub const L1_TO_L2_MSG_TREE_HEIGHT: u32 = to_u32(g::L1_TO_L2_MSG_TREE_HEIGHT);
pub const ARCHIVE_HEIGHT: u32 = to_u32(g::ARCHIVE_HEIGHT);
pub const OUT_HASH_TREE_HEIGHT: u32 = to_u32(g::OUT_HASH_TREE_HEIGHT);
/// The validated-class tree's height (pq1 `aztec_state/SPEC.md` §4, PLAN R4): 2^20 classes. Not an
/// Aztec constant: the tree is the PQ addition that VM rev 4's CLASS table opens.
pub const VALIDATED_CLASS_TREE_HEIGHT: u32 = 20;
/// The root of the out hash tree of an epoch without L2-to-L1 messages.
pub const EMPTY_EPOCH_OUT_HASH: Fr = fr_from_hex(g::EMPTY_EPOCH_OUT_HASH);

// Protocol contracts and storage.
pub const FEE_JUICE_ADDRESS: Fr = to_fr(g::FEE_JUICE_ADDRESS);
pub const FEE_JUICE_BALANCES_SLOT: Fr = to_fr(g::FEE_JUICE_BALANCES_SLOT);
pub const CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS: Fr =
    to_fr(g::CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS);
pub const UPDATED_CLASS_IDS_SLOT: Fr = to_fr(g::UPDATED_CLASS_IDS_SLOT);
pub const UPDATES_DELAYED_PUBLIC_MUTABLE_VALUES_LEN: u64 =
    to_u64(g::UPDATES_DELAYED_PUBLIC_MUTABLE_VALUES_LEN);
pub const UPDATES_DELAYED_PUBLIC_MUTABLE_METADATA_BIT_SIZE: u32 =
    to_u32(g::UPDATES_DELAYED_PUBLIC_MUTABLE_METADATA_BIT_SIZE);
pub const TIMESTAMP_OF_CHANGE_BIT_SIZE: u32 = to_u32(g::TIMESTAMP_OF_CHANGE_BIT_SIZE);
pub const MAX_ETH_ADDRESS_VALUE: Fr = fr_from_hex(g::MAX_ETH_ADDRESS_VALUE);

// Domain separators.
pub const DOM_SEP__PUBLIC_LEAF_SLOT: Fr = to_fr(g::DOM_SEP__PUBLIC_LEAF_SLOT);
pub const DOM_SEP__SILOED_NOTE_HASH: Fr = to_fr(g::DOM_SEP__SILOED_NOTE_HASH);
pub const DOM_SEP__UNIQUE_NOTE_HASH: Fr = to_fr(g::DOM_SEP__UNIQUE_NOTE_HASH);
pub const DOM_SEP__NOTE_HASH_NONCE: Fr = to_fr(g::DOM_SEP__NOTE_HASH_NONCE);
pub const DOM_SEP__SILOED_NULLIFIER: Fr = to_fr(g::DOM_SEP__SILOED_NULLIFIER);
pub const DOM_SEP__PUBLIC_STORAGE_MAP_SLOT: Fr = to_fr(g::DOM_SEP__PUBLIC_STORAGE_MAP_SLOT);
pub const DOM_SEP__CONTRACT_CLASS_ID: Fr = to_fr(g::DOM_SEP__CONTRACT_CLASS_ID);
pub const DOM_SEP__SALTED_INITIALIZATION_HASH: Fr = to_fr(g::DOM_SEP__SALTED_INITIALIZATION_HASH);
pub const DOM_SEP__PARTIAL_ADDRESS: Fr = to_fr(g::DOM_SEP__PARTIAL_ADDRESS);
pub const DOM_SEP__SINGLE_PUBLIC_KEY_HASH: Fr = to_fr(g::DOM_SEP__SINGLE_PUBLIC_KEY_HASH);
pub const DOM_SEP__PUBLIC_KEYS_HASH: Fr = to_fr(g::DOM_SEP__PUBLIC_KEYS_HASH);
pub const DOM_SEP__CONTRACT_ADDRESS_V3: Fr = to_fr(g::DOM_SEP__CONTRACT_ADDRESS_V3);
pub const DOM_SEP__MERKLE_HASH: Fr = to_fr(g::DOM_SEP__MERKLE_HASH);
pub const DOM_SEP__NULLIFIER_MERKLE: Fr = to_fr(g::DOM_SEP__NULLIFIER_MERKLE);
pub const DOM_SEP__PUBLIC_DATA_MERKLE: Fr = to_fr(g::DOM_SEP__PUBLIC_DATA_MERKLE);
pub const DOM_SEP__BLOCK_HEADER_HASH: Fr = to_fr(g::DOM_SEP__BLOCK_HEADER_HASH);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_constants_parse() {
        let mut expected = [0u8; 32];
        expected[12..].fill(0xff);
        assert_eq!(MAX_ETH_ADDRESS_VALUE.to_be_bytes(), expected);
        assert_eq!(fr_from_hex(g::MAX_FIELD_VALUE), -Fr::ONE);
    }
}
