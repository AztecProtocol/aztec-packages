//! The block header (`types/src/abis/block_header.nr`): what every client-side proof anchors to,
//! and what the archive holds the hashes of, one leaf per block at index = block number.
//!
//! With the `validated-class` feature (PLAN R4) the header has 25 fields: Aztec's 23 in their
//! order, then the validated-class tree's snapshot (root, next index) as fields 23 and 24
//! (leanVM-bake `aztec_state/SPEC.md` §4). VM rev 4's CLASS table opens a called class's id against
//! field 23 of its anchor header. The hash is still Poseidon2 with `DOM_SEP__BLOCK_HEADER_HASH`,
//! over the 25 fields, so the archive's leaves change with the header.

use aztec_core::constants::DOM_SEP__BLOCK_HEADER_HASH;
use aztec_core::types::{AppendOnlyTreeSnapshot, GasFees, GlobalVariables, TreeSnapshots};
use aztec_crypto::{Fr, poseidon2};
use serde::{Deserialize, Serialize};

/// The number of fields of a serialized header (`BLOCK_HEADER_LENGTH`).
#[cfg(not(feature = "validated-class"))]
pub const BLOCK_HEADER_LENGTH: usize = 23;
/// The number of fields of a serialized header: Aztec's 23 and the validated-class snapshot.
#[cfg(feature = "validated-class")]
pub const BLOCK_HEADER_LENGTH: usize = 25;

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct BlockHeader {
    /// The archive before the block.
    pub last_archive: AppendOnlyTreeSnapshot,
    /// The trees after the block: its state reference.
    pub state: TreeSnapshots,
    /// Unused: zero in every block the epoch program builds.
    pub sponge_blob_hash: Fr,
    /// The root of the tree of the block's transactions' effects ([`crate::tx_effects`]).
    pub tx_effects_tree_root: Fr,
    pub global_variables: GlobalVariables,
    pub total_fees: Fr,
    pub total_mana_used: Fr,
    /// The validated-class tree after the block (fields 23 and 24).
    #[cfg(feature = "validated-class")]
    pub validated_class: AppendOnlyTreeSnapshot,
}

fn snapshot(s: &AppendOnlyTreeSnapshot) -> [Fr; 2] {
    [s.root, Fr::from_u64(s.next_available_leaf_index)]
}

fn snapshot_from(root: Fr, next: Fr) -> Option<AppendOnlyTreeSnapshot> {
    Some(AppendOnlyTreeSnapshot { root, next_available_leaf_index: next.to_u64()? })
}

impl BlockHeader {
    /// The header's serialization.
    pub fn fields(&self) -> [Fr; BLOCK_HEADER_LENGTH] {
        let gv = &self.global_variables;
        let s = &self.state;
        let [a0, a1] = snapshot(&self.last_archive);
        let [m0, m1] = snapshot(&s.l1_to_l2_message_tree);
        let [n0, n1] = snapshot(&s.note_hash_tree);
        let [u0, u1] = snapshot(&s.nullifier_tree);
        let [p0, p1] = snapshot(&s.public_data_tree);
        #[cfg(feature = "validated-class")]
        let [v0, v1] = snapshot(&self.validated_class);
        [
            a0,
            a1,
            m0,
            m1,
            n0,
            n1,
            u0,
            u1,
            p0,
            p1,
            self.sponge_blob_hash,
            self.tx_effects_tree_root,
            gv.chain_id,
            gv.version,
            Fr::from_u64(u64::from(gv.block_number)),
            gv.slot_number,
            Fr::from_u64(gv.timestamp),
            gv.coinbase,
            gv.fee_recipient,
            Fr::from_u128(gv.gas_fees.fee_per_da_gas),
            Fr::from_u128(gv.gas_fees.fee_per_l2_gas),
            self.total_fees,
            self.total_mana_used,
            #[cfg(feature = "validated-class")]
            v0,
            #[cfg(feature = "validated-class")]
            v1,
        ]
    }

    /// The header of serialization `f`; `None` if an integer field is out of range.
    pub fn from_fields(f: &[Fr; BLOCK_HEADER_LENGTH]) -> Option<BlockHeader> {
        let [
            a0,
            a1,
            m0,
            m1,
            n0,
            n1,
            u0,
            u1,
            p0,
            p1,
            sponge,
            effects,
            chain_id,
            version,
            number,
            slot,
            timestamp,
            coinbase,
            fee_recipient,
            da,
            l2,
            fees,
            mana,
        ] = *f.first_chunk::<23>()?;
        Some(BlockHeader {
            last_archive: snapshot_from(a0, a1)?,
            state: TreeSnapshots {
                l1_to_l2_message_tree: snapshot_from(m0, m1)?,
                note_hash_tree: snapshot_from(n0, n1)?,
                nullifier_tree: snapshot_from(u0, u1)?,
                public_data_tree: snapshot_from(p0, p1)?,
            },
            sponge_blob_hash: sponge,
            tx_effects_tree_root: effects,
            global_variables: GlobalVariables {
                chain_id,
                version,
                block_number: number.to_u32()?,
                slot_number: slot,
                timestamp: timestamp.to_u64()?,
                coinbase,
                fee_recipient,
                gas_fees: GasFees { fee_per_da_gas: da.to_u128()?, fee_per_l2_gas: l2.to_u128()? },
            },
            total_fees: fees,
            total_mana_used: mana,
            #[cfg(feature = "validated-class")]
            validated_class: snapshot_from(*f.get(23)?, *f.get(24)?)?,
        })
    }

    /// The header's hash: Poseidon2 of its domain separator and its fields.
    pub fn hash(&self) -> Fr {
        let mut sponge = poseidon2::Sponge::new(1 + BLOCK_HEADER_LENGTH);
        sponge.absorb(DOM_SEP__BLOCK_HEADER_HASH);
        self.fields().into_iter().for_each(|f| sponge.absorb(f));
        sponge.squeeze()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `hash_of_empty_block_header_match_typescript` in `block_header.nr`.
    #[cfg(not(feature = "validated-class"))]
    #[test]
    fn the_empty_header_hashes_as_the_protocol_does() {
        let expected = [
            0x27, 0x06, 0x29, 0xa7, 0x87, 0x8b, 0x72, 0x70, 0x9d, 0x36, 0x00, 0xbf, 0x6f, 0x84,
            0x45, 0x88, 0x49, 0xd7, 0x0b, 0xeb, 0x86, 0x50, 0x6b, 0xbd, 0xfa, 0x05, 0xba, 0x9f,
            0xe0, 0xe1, 0x30, 0xc9,
        ];
        assert_eq!(BlockHeader::default().hash().to_be_bytes(), expected);
    }

    #[test]
    fn fields_round_trip() {
        let mut header = BlockHeader::default();
        header.state.nullifier_tree.next_available_leaf_index = 128;
        header.global_variables.block_number = 7;
        header.total_mana_used = Fr::from_u64(9);
        assert_eq!(BlockHeader::from_fields(&header.fields()), Some(header));
    }

    /// Fields 23 and 24 are the validated-class snapshot, after Aztec's 23 in their order, and
    /// the hash is the Poseidon2 sponge of the separator and the 25 fields.
    #[cfg(feature = "validated-class")]
    #[test]
    fn the_validated_class_snapshot_is_fields_23_and_24() {
        let header = BlockHeader {
            total_mana_used: Fr::from_u64(9),
            validated_class: AppendOnlyTreeSnapshot {
                root: Fr::from_u64(0xc1a55),
                next_available_leaf_index: 3,
            },
            ..Default::default()
        };
        let fields = header.fields();
        assert_eq!(fields.len(), 25);
        assert_eq!(fields[22], Fr::from_u64(9));
        assert_eq!(fields[23..], [Fr::from_u64(0xc1a55), Fr::from_u64(3)]);
        assert_eq!(BlockHeader::from_fields(&fields), Some(header.clone()));

        let mut sponge = poseidon2::Sponge::new(26);
        sponge.absorb(DOM_SEP__BLOCK_HEADER_HASH);
        fields.iter().for_each(|f| sponge.absorb(*f));
        assert_eq!(header.hash(), sponge.squeeze());
        // A header that differs only in the snapshot hashes differently.
        let mut other = header.clone();
        other.validated_class.next_available_leaf_index = 4;
        assert_ne!(other.hash(), header.hash());
        // Its first 23 fields are the 23-field header's, so a 23-field reader of them is unchanged.
        assert_eq!(fields[..23], other.fields()[..23]);
    }

    /// The 25-field empty header's hash, pinned: it is no longer the protocol's
    /// (`hash_of_empty_block_header_match_typescript`), which hashes 23 fields.
    #[cfg(feature = "validated-class")]
    #[test]
    fn the_empty_25_field_header_hash_is_pinned() {
        let protocol_23 = [
            0x27, 0x06, 0x29, 0xa7, 0x87, 0x8b, 0x72, 0x70, 0x9d, 0x36, 0x00, 0xbf, 0x6f, 0x84,
            0x45, 0x88, 0x49, 0xd7, 0x0b, 0xeb, 0x86, 0x50, 0x6b, 0xbd, 0xfa, 0x05, 0xba, 0x9f,
            0xe0, 0xe1, 0x30, 0xc9,
        ];
        let hash = BlockHeader::default().hash().to_be_bytes();
        assert_ne!(hash, protocol_23);
        let hex: alloc::string::String = hash.iter().map(|b| alloc::format!("{b:02x}")).collect();
        assert_eq!(hex, "2c9843638c0b105c49dd7e55641fba85f12fc04caa7824396a5f2f23a4f3f8a3");
    }
}
