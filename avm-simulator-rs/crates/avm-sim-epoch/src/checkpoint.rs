//! The checkpoint header (`types/src/abis/checkpoint_header.nr`, `ProposedHeaderLib.sol`): what L1
//! stores the hash of when it accepts a checkpoint's proposal, after checking its `blobs_hash`
//! against the proposal's blobs.

use alloc::vec::Vec;

use avm_sim_core::constants::generated::DOM_SEP__BLOCK_HEADERS_HASH;
use avm_sim_core::types::GasFees;
use avm_sim_crypto::{Fr, poseidon2};

use crate::EpochError;
use crate::blobs::sha256_to_field;
use crate::header::BlockHeader;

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
    /// The header of the checkpoint of blocks `blocks`, which must share their slot, timestamp,
    /// coinbase, fee recipient and gas fees.
    pub fn new(
        blocks: &[&BlockHeader],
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
        let hashes: Vec<Fr> = blocks.iter().map(|b| b.hash()).collect();
        Ok(CheckpointHeader {
            last_archive_root: first.last_archive.root,
            block_headers_hash: block_headers_hash(&hashes),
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
