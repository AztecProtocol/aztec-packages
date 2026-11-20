//! The checkpoint header (`types/src/abis/checkpoint_header.nr`, `ProposedHeaderLib.sol`): what L1
//! stores the hash of when it accepts a checkpoint's proposal, after checking its `blobs_hash`
//! against the proposal's blobs.

use alloc::vec::Vec;

use avm_sim_core::constants::generated::DOM_SEP__BLOCK_HEADERS_HASH;
use avm_sim_core::types::GasFees;
use avm_sim_crypto::{Fr, poseidon2};

use crate::EpochError;
use crate::header::BlockHeader;
use avm_sim_core::hashing::sha256_to_field;

/// The number of bytes of a checkpoint header's encoding (`CHECKPOINT_HEADER_SIZE_IN_BYTES`).
pub const CHECKPOINT_HEADER_BYTES: usize = 6 * 32 + 8 + 20 + 32 + 2 * 16 + 2 * 32;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CheckpointHeader {
    /// The archive's root before the checkpoint's first block.
    pub last_archive_root: Fr,
    /// The root of the unbalanced tree of the checkpoint's block header hashes.
    pub block_headers_hash: Fr,
    pub blobs_hash: Fr,
    pub inbox_rolling_hash: Fr,
    pub epoch_out_hash: Fr,
    pub slot_number: Fr,
    pub timestamp: u64,
    /// An Ethereum address.
    pub coinbase: Fr,
    pub fee_recipient: Fr,
    pub gas_fees: GasFees,
    pub total_mana_used: Fr,
    pub accumulated_fees: Fr,
}

impl CheckpointHeader {
    /// The header of the checkpoint of blocks `blocks`, whose hashes are `block_hashes`, and which
    /// must share their slot, timestamp, coinbase, fee recipient and gas fees.
    pub fn new(
        blocks: &[BlockHeader],
        block_hashes: &[Fr],
        blobs_hash: Fr,
        inbox_rolling_hash: Fr,
        epoch_out_hash: Fr,
    ) -> Result<CheckpointHeader, EpochError> {
        let first = blocks.first().ok_or(EpochError::Input("a checkpoint without blocks"))?;
        let gv = &first.global_variables;
        if blocks.iter().any(|b| {
            let g = &b.global_variables;
            g.slot_number != gv.slot_number
                || g.timestamp != gv.timestamp
                || g.coinbase != gv.coinbase
                || g.fee_recipient != gv.fee_recipient
                || g.gas_fees != gv.gas_fees
        }) {
            return Err(EpochError::Mismatch("a checkpoint's blocks' slot, timestamp or fees"));
        }
        if gv.coinbase.num_bits() > 160 {
            return Err(EpochError::Mismatch("a checkpoint's coinbase is not an Ethereum address"));
        }
        Ok(CheckpointHeader {
            last_archive_root: first.last_archive.root,
            block_headers_hash: block_headers_hash(block_hashes),
            blobs_hash,
            inbox_rolling_hash,
            epoch_out_hash,
            slot_number: gv.slot_number,
            timestamp: gv.timestamp,
            coinbase: gv.coinbase,
            fee_recipient: gv.fee_recipient,
            gas_fees: gv.gas_fees,
            total_mana_used: blocks.iter().fold(Fr::ZERO, |sum, b| sum + b.total_mana_used),
            accumulated_fees: blocks.iter().fold(Fr::ZERO, |sum, b| sum + b.total_fees),
        })
    }

    /// The encoding L1 hashes: each value big-endian, the timestamp in 8 bytes, the coinbase in 20
    /// and the gas fees in 16 each, the rest in 32.
    pub fn to_be_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(CHECKPOINT_HEADER_BYTES);
        for f in [
            self.last_archive_root,
            self.block_headers_hash,
            self.blobs_hash,
            self.inbox_rolling_hash,
            self.epoch_out_hash,
            self.slot_number,
        ] {
            out.extend_from_slice(&f.to_be_bytes());
        }
        out.extend_from_slice(&self.timestamp.to_be_bytes());
        out.extend_from_slice(&self.coinbase.to_be_bytes()[12..]);
        out.extend_from_slice(&self.fee_recipient.to_be_bytes());
        out.extend_from_slice(&self.gas_fees.fee_per_da_gas.to_be_bytes());
        out.extend_from_slice(&self.gas_fees.fee_per_l2_gas.to_be_bytes());
        out.extend_from_slice(&self.total_mana_used.to_be_bytes());
        out.extend_from_slice(&self.accumulated_fees.to_be_bytes());
        out
    }

    /// The hash L1 stores: `sha256_to_field` of the encoding.
    pub fn hash(&self) -> Fr {
        sha256_to_field(&self.to_be_bytes())
    }
}

/// The root of the unbalanced tree of a checkpoint's block header hashes, each node the Poseidon2
/// hash of its children with `DOM_SEP__BLOCK_HEADERS_HASH`: the shape of the block merges, whose
/// balanced subtrees of decreasing size are taken from the left (`computeUnbalancedMerkleTreeRoot`).
pub fn block_headers_hash(leaves: &[Fr]) -> Fr {
    let hash = |left: Fr, right: Fr| {
        let mut sponge = poseidon2::Sponge::new(3);
        sponge.absorb(Fr::from_u128(DOM_SEP__BLOCK_HEADERS_HASH));
        sponge.absorb(left);
        sponge.absorb(right);
        sponge.squeeze()
    };
    let balanced = |leaves: &[Fr]| {
        let mut level = leaves.to_vec();
        while level.len() > 1 {
            level = level.chunks(2).map(|pair| hash(pair[0], pair[1])).collect();
        }
        level[0]
    };
    if leaves.len() <= 1 {
        return leaves.first().copied().unwrap_or(Fr::ZERO);
    }
    let mut remaining = leaves.len();
    let mut size = 1;
    let mut root: Option<Fr> = None;
    while remaining > 1 {
        if remaining & size != 0 {
            let subtree = balanced(&leaves[remaining - size..remaining]);
            root = Some(match root {
                Some(r) => hash(subtree, r),
                None => subtree,
            });
            remaining -= size;
        }
        size *= 2;
    }
    root.unwrap_or(Fr::ZERO)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `computeBlockHeadersHash`'s tree (`computeUnbalancedMerkleTreeRootAsync` with the block
    /// headers separator) over the leaves `1..=n`, from a TypeScript run.
    #[test]
    fn the_block_headers_hash_is_the_unbalanced_trees_root() {
        let cases = [
            (1, "0000000000000000000000000000000000000000000000000000000000000001"),
            (2, "16cd539a532144807a6a52857407f45c733764cbcb3114dcd44fbf4a9dd65533"),
            (3, "0bc34e464ac1a1e01385387f18c33c32ac5818eca148dd6378268d206e6c7e14"),
            (5, "231208fba5903a54d29112dc4927a1b2f13a94d24a06c5a6a945975f2a5aa378"),
            (7, "2e01cea8cd34cdf5bf64f51b18dcbb2d27cd31ad0021d724641ec51410ca2b63"),
        ];
        for (n, expected) in cases {
            let leaves: Vec<Fr> = (1..=n).map(Fr::from_u64).collect();
            let root = block_headers_hash(&leaves).to_be_bytes();
            let hex: alloc::string::String =
                root.iter().map(|b| alloc::format!("{b:02x}")).collect();
            assert_eq!(hex, expected, "{n} blocks");
        }
    }

    /// `empty_checkpoint_header_hash_matches_ts` in `checkpoint_header.nr`.
    #[test]
    fn the_empty_header_hashes_as_the_protocol_does() {
        let header = CheckpointHeader {
            last_archive_root: Fr::ZERO,
            block_headers_hash: Fr::ZERO,
            blobs_hash: Fr::ZERO,
            inbox_rolling_hash: Fr::ZERO,
            epoch_out_hash: Fr::ZERO,
            slot_number: Fr::ZERO,
            timestamp: 0,
            coinbase: Fr::ZERO,
            fee_recipient: Fr::ZERO,
            gas_fees: GasFees::default(),
            total_mana_used: Fr::ZERO,
            accumulated_fees: Fr::ZERO,
        };
        assert_eq!(header.to_be_bytes().len(), CHECKPOINT_HEADER_BYTES);
        let expected = "002e384af86a480f952aa16443fd29646a9063865e62d7c403fc7ed697bb7712";
        let hex: alloc::string::String =
            header.hash().to_be_bytes().iter().map(|b| alloc::format!("{b:02x}")).collect();
        assert_eq!(hex, expected);
    }
}
