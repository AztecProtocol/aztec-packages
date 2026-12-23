use crate::{
    abis::{
        append_only_tree_snapshot::AppendOnlyTreeSnapshot, global_variables::GlobalVariables,
        state_reference::StateReference,
    },
    constants::{BLOCK_HEADER_LENGTH, DOM_SEP__BLOCK_HEADER_HASH},
    hash::poseidon2_hash_with_separator,
    traits::{Deserialize, Empty, Hash, Packable, Serialize},
};
use std::meta::derive;

// docs:start:block-header
#[derive(Deserialize, Eq, Packable, Serialize)]
pub struct BlockHeader {
    pub last_archive: AppendOnlyTreeSnapshot,
    pub state: StateReference,

    // The hash of the sponge blob for this block, which commits to the tx effects added in this block.
    // Note: it may also include tx effects from previous blocks within the same checkpoint.
    // When proving tx effects from this block only, we must refer to the `sponge_blob_hash` in the previous block
    // header to show that the effect was added after the previous block.
    // The previous block header can be validated using a membership proof of the last leaf in `last_archive`.
    pub sponge_blob_hash: Field,

    // The root of a merkle tree with one leaf per tx in this block, where each leaf binds a tx hash to the full
    // contents of that tx's effects (see `compute_tx_effects_tree_leaf`). Unlike `sponge_blob_hash`, this commits
    // to the effects of this block only, and it allows proving "tx X was included in this block and produced effects
    // E" with a single membership proof rather than a replay of the whole checkpoint's effects.
    // The tree shape is unbalanced, but deterministic: it is a function of the number of txs in the block alone.
    // An empty block has a root of 0.
    pub tx_effects_tree_root: Field,

    pub global_variables: GlobalVariables,
    pub total_fees: Field,
    pub total_mana_used: Field,
}
// docs:end:block-header

impl BlockHeader {
    pub fn chain_id(self) -> Field {
        self.global_variables.chain_id
    }

    pub fn version(self) -> Field {
        self.global_variables.version
    }

    pub fn block_number(self) -> u32 {
        self.global_variables.block_number
    }

    pub fn timestamp(self) -> u64 {
        self.global_variables.timestamp
    }
}

impl Empty for BlockHeader {
    fn empty() -> Self {
        Self {
            last_archive: AppendOnlyTreeSnapshot::empty(),
            state: StateReference::empty(),
            sponge_blob_hash: 0,
            tx_effects_tree_root: 0,
            global_variables: GlobalVariables::empty(),
            total_fees: 0,
            total_mana_used: 0,
        }
    }
}

impl Hash for BlockHeader {
    fn hash(self) -> Field {
        poseidon2_hash_with_separator(self.serialize(), DOM_SEP__BLOCK_HEADER_HASH)
    }
}

#[test]
fn serialization_of_empty() {
    let header = BlockHeader::empty();
    // We use the BLOCK_HEADER_LENGTH constant to ensure that there is a match
    // between the derived trait implementation and the constant.
    let serialized: [Field; BLOCK_HEADER_LENGTH] = header.serialize();
    let deserialized = BlockHeader::deserialize(serialized);
    assert(header.eq(deserialized));
}

// A fixed vector taken from one canonical genesis, checking that Noir hashes a populated header as the world state
// does. It does not track the current genesis, which lives in protocol/genesis/genesis.json.
#[test]
fn hash_of_genesis_block_header() {
    let mut header = BlockHeader::empty();
    // The remaining tree roots are those of an empty world state; only the nullifier tree is seeded at genesis.
    header.state.l1_to_l2_message_tree.root =
        0x0fef6d80d31109ddb56d6b3f607cbc9c0af0bff3ea0d43e8f278983c64c11f7a;
    header.state.partial.note_hash_tree.root =
        0x2590f2aab19dd791700b4a43d3f52bb88ef2409a3731da8e848663559202e4c6;
    header.state.partial.nullifier_tree.root =
        0x238a0a0523fa750b77e243f8d6f485f03e90f1319fe76f5876f4af3d88b3fa89;
    header.state.partial.nullifier_tree.next_available_leaf_index = 128;
    header.state.partial.public_data_tree.root =
        0x1bef38b621017d3c7416663d0cd81369424560710526a3fbaaec13e356b9d084;
    header.state.partial.public_data_tree.next_available_leaf_index = 128;

    let hash = header.hash();
    assert_eq(hash, 0x0a72ed6f85f785d34e0a09a57c971b1623bb579531f3b85325e1d60f8209b3b8);
}

#[test]
fn hash_of_empty_block_header_match_typescript() {
    let header = BlockHeader::empty();
    let hash = header.hash();

    // Value from block_header.test.ts "computes empty hash" test
    let test_data_empty_hash = 0x270629a7878b72709d3600bf6f84458849d70beb86506bbdfa05ba9fe0e130c9;
    assert_eq(hash, test_data_empty_hash);
}
