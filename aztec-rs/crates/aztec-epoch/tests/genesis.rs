//! The canonical genesis, rebuilt from its seeds: the protocol nullifiers after the padding keys in
//! the nullifier tree, 128 padding leaves in the public data tree, empty note hash and L1-to-L2
//! trees; the genesis block header over them (Poseidon2 in both builds, every field zero but the
//! state, as bb's `compute_genesis_block_header_hash`), and the archive holding its hash at index 0.
//!
//! Without `pq1fr` this reproduces the protocol's `GENESIS_*` constants. With `pq1fr` it checks
//! the pq1-fr values of `aztec_state/pq1fr/genesis.py` (nullifier root, protocol contracts hash)
//! and pins the Poseidon2 header hash and archive root that barretenberg's wsdb-ref and aztec-wsdb
//! measure for the same seeds.

use aztec_core::Fr;
use aztec_core::constants::{
    ARCHIVE_HEIGHT, GENESIS_ARCHIVE_ROOT, GENESIS_BLOCK_HEADER_HASH, GENESIS_NULLIFIER_PADDING,
    GENESIS_NULLIFIER_TREE_ROOT, GENESIS_PROTOCOL_NULLIFIERS, L1_TO_L2_MSG_TREE_HEIGHT,
    NOTE_HASH_TREE_HEIGHT, NULLIFIER_TREE_HEIGHT, PUBLIC_DATA_TREE_HEIGHT,
};
use aztec_core::trees::{
    EagerTree, L1_TO_L2, MERKLE, NOTE_HASH, NULLIFIER, NullifierLeaf, PUBLIC_DATA, PublicDataLeaf,
};
use aztec_core::types::{
    AppendOnlyTreeSnapshot, IndexedLeaf, MerkleTreeId, NullifierLeafValue, PublicDataLeafValue,
    TreeSnapshots,
};
use aztec_epoch::header::BlockHeader;

const INITIAL_SIZE: u64 = 128;

fn nullifier(key: Fr) -> NullifierLeaf {
    IndexedLeaf { leaf: NullifierLeafValue { nullifier: key }, ..Default::default() }
}

fn snapshot(root: Fr, next: u64) -> AppendOnlyTreeSnapshot {
    AppendOnlyTreeSnapshot { root, next_available_leaf_index: next }
}

/// The genesis state reference and the header hash and archive root over it.
fn genesis() -> (TreeSnapshots, Fr, Fr) {
    let seeds: Vec<NullifierLeaf> =
        GENESIS_PROTOCOL_NULLIFIERS.iter().copied().map(nullifier).collect();
    let nullifiers = EagerTree::genesis(
        MerkleTreeId::NullifierTree,
        NULLIFIER_TREE_HEIGHT,
        NULLIFIER,
        INITIAL_SIZE,
        |i| nullifier(Fr::from_u64(i)),
        &seeds,
    );
    let public_data = EagerTree::genesis(
        MerkleTreeId::PublicDataTree,
        PUBLIC_DATA_TREE_HEIGHT,
        PUBLIC_DATA,
        INITIAL_SIZE,
        |i| -> PublicDataLeaf {
            IndexedLeaf {
                leaf: PublicDataLeafValue { slot: Fr::from_u64(i), value: Fr::ZERO },
                ..Default::default()
            }
        },
        &[],
    );
    let note_hashes =
        EagerTree::<Fr>::new(MerkleTreeId::NoteHashTree, NOTE_HASH_TREE_HEIGHT, NOTE_HASH);
    let messages =
        EagerTree::<Fr>::new(MerkleTreeId::L1ToL2MessageTree, L1_TO_L2_MSG_TREE_HEIGHT, L1_TO_L2);
    let state = TreeSnapshots {
        l1_to_l2_message_tree: snapshot(messages.root(), 0),
        note_hash_tree: snapshot(note_hashes.root(), 0),
        nullifier_tree: snapshot(nullifiers.root(), INITIAL_SIZE),
        public_data_tree: snapshot(public_data.root(), INITIAL_SIZE),
    };
    // The last archive is all zero at genesis (not the empty tree's root), as are the globals.
    let header = BlockHeader { state, ..Default::default() };
    let header_hash = header.hash();
    let mut archive = EagerTree::<Fr>::new(MerkleTreeId::Archive, ARCHIVE_HEIGHT, MERKLE);
    archive.append(header_hash);
    (state, header_hash, archive.root())
}

#[test]
fn the_canonical_genesis_matches_its_constants() {
    assert_eq!(GENESIS_NULLIFIER_PADDING, 122);
    let be = |f: &Fr| f.to_be_bytes();
    assert!(GENESIS_PROTOCOL_NULLIFIERS.windows(2).all(|w| be(&w[0]) < be(&w[1])));
    assert!(be(&GENESIS_PROTOCOL_NULLIFIERS[0]) > be(&Fr::from_u64(GENESIS_NULLIFIER_PADDING)));
    let (state, header_hash, archive_root) = genesis();
    println!("genesis nullifier root {:?}", state.nullifier_tree.root);
    println!("genesis block header hash {header_hash:?}");
    println!("genesis archive root {archive_root:?}");
    assert_eq!(state.nullifier_tree.root, GENESIS_NULLIFIER_TREE_ROOT);
    assert_eq!(header_hash, GENESIS_BLOCK_HEADER_HASH);
    assert_eq!(archive_root, GENESIS_ARCHIVE_ROOT);
}

/// pq1-fr's other genesis values, from `genesis.py` (leanVM-bake `aztec_state/pq1fr`).
#[cfg(feature = "pq1fr")]
#[test]
fn the_pq1fr_genesis_matches_genesis_py() {
    use aztec_core::constants::{
        MAX_PROTOCOL_CONTRACTS, PROTOCOL_CONTRACT_DERIVED_ADDRESSES, PROTOCOL_CONTRACTS_HASH,
    };
    use aztec_core::hashing::protocol_contracts_hash;
    let hex = |s: &str| {
        let mut bytes = [0u8; 32];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[2 + 2 * i..4 + 2 * i], 16).unwrap();
        }
        Fr::from_be_bytes_canonical(&bytes).unwrap()
    };
    let (state, _, _) = genesis();
    assert_eq!(
        state.public_data_tree.root,
        hex("0x1d70dff85621d0f70d5fdb6d506da2b973341a92a4c024191854d40661a78ebe")
    );
    assert_eq!(
        state.note_hash_tree.root,
        hex("0x1df2efeae2589f92ad8550e14561761d0fb2cf18e0a52bdc84285c10b0b7a79e")
    );
    assert_eq!(
        state.l1_to_l2_message_tree.root,
        hex("0x173de2b8c4b0b6adecd80934dc1df71745bf9b359f382502ae6a149ea536c391")
    );
    let mut addresses = [Fr::ZERO; MAX_PROTOCOL_CONTRACTS];
    addresses[..3].copy_from_slice(&PROTOCOL_CONTRACT_DERIVED_ADDRESSES);
    assert_eq!(protocol_contracts_hash(&addresses), PROTOCOL_CONTRACTS_HASH);
}
