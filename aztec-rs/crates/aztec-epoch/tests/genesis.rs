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
    // With `validated-class` the header has 25 fields, so its hash and the archive's root are not
    // the 23-field constants: `the_25_field_genesis_is_pinned` checks them.
    #[cfg(not(feature = "validated-class"))]
    {
        assert_eq!(header_hash, GENESIS_BLOCK_HEADER_HASH);
        assert_eq!(archive_root, GENESIS_ARCHIVE_ROOT);
    }
    #[cfg(feature = "validated-class")]
    let _ = (header_hash, archive_root, GENESIS_BLOCK_HEADER_HASH, GENESIS_ARCHIVE_ROOT);
}

/// PLAN R4: the 25-field genesis header, its validated-class tree seeded from a list of class ids
/// (here none, then the three protocol contracts' pq1-fr class ids of `genesis.py`, PROVISIONAL as
/// their program ids are); its hash and the archive's root over it, pinned. Every other field is
/// the 23-field genesis header's.
#[cfg(feature = "validated-class")]
#[test]
fn the_25_field_genesis_is_pinned() {
    use aztec_epoch::validated_class;
    let hex = |s: &str| {
        let mut bytes = [0u8; 32];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[2 + 2 * i..4 + 2 * i], 16).unwrap();
        }
        Fr::from_be_bytes_canonical(&bytes).unwrap()
    };
    let protocol_classes = [
        hex("0x1675353a34953da0f92e6a6babf01bd142a9966451893d094753b9d9ecaac59d"),
        hex("0x1fea6a8046099f3bdc19787f93d7535c1e62f47943abea92121ad977345cc80f"),
        hex("0x1c7bfe9b76e5774ca784a48c95182e185543bc15909285be4598db406d6be4b6"),
    ];
    let (state, _, _) = genesis();
    let empty = [
        "0x23318502eba23c34fc5ee9ccb76a0d9afd519edb089d6a0b65a1a7722bb5c94f",
        "0x2a89c58927e766f20df6864bd702dc63ea14c44d0391da1f3e939ccfbe1e3306",
    ];
    let seeded = [
        "0x03413c51ed2188246b970235f41c8e17dbf2a43bf6fa6f95023db26d68d9d107",
        "0x18a1957a85c4c8e0357365b2cbc88c87cb32b667e863f9acd7731b2e3dcfbc53",
    ];
    for (classes, expected) in [(&[][..], empty), (&protocol_classes[..], seeded)] {
        let validated_class = validated_class::genesis(classes).unwrap();
        assert_eq!(validated_class.next_available_leaf_index, classes.len() as u64);
        if classes.is_empty() {
            // pq1-fr's `trees.VALIDATED_CLASS.empty_root` (vectors.json).
            assert_eq!(
                validated_class.root,
                hex("0x093a15cdf6de32bf6ed5c65d9ff9617324058b3371f189b4046e7dce7e8ed4a1")
            );
        }
        let header = BlockHeader { state, validated_class, ..Default::default() };
        let header_hash = header.hash();
        let mut archive = EagerTree::<Fr>::new(MerkleTreeId::Archive, ARCHIVE_HEIGHT, MERKLE);
        archive.append(header_hash);
        println!(
            "{} classes: validated-class root {:?}, header hash {header_hash:?}, archive root {:?}",
            classes.len(),
            validated_class.root,
            archive.root()
        );
        assert_eq!(header_hash, hex(expected[0]));
        assert_eq!(archive.root(), hex(expected[1]));
    }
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
