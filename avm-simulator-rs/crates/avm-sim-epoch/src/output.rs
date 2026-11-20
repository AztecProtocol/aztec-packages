//! The epoch program's output and the digest it commits.
//!
//! The output is encoded as 32-byte big-endian words, in this order:
//!
//! | Words | Field | How the program obtains it |
//! | --- | --- | --- |
//! | 5 | `chain_id`, `version`, `vk_tree_root`, `protocol_contracts_hash`, `prover_id` | input; checked (see [`FIELDS`]) |
//! | 2 | `tx_base_vk_hashes`: private, public | computed from the VKs the proofs verify against |
//! | 2 | `previous_archive_root`, `new_archive_root` | input, bound to the start state; computed |
//! | 1 | the number of checkpoints, `n` | computed |
//! | n | `checkpoint_header_hashes` | hint |
//! | 2n | `fees`: coinbase and amount per checkpoint | hint |
//! | 1 | `out_hash` | hint |
//! | 2 | `previous_inbox_rolling_hash`, `end_inbox_rolling_hash` | hint |
//! | 5 | blob accumulator: `blob_commitments_hash`, `z`, `y`, `c` (two words) | hint |
//!
//! The digest is the Keccak-256 of the encoding, which a Solidity contract can rebuild from the
//! same values with one `abi.encodePacked`.
//!
//! **The transactions reach the output through `new_archive_root`**: the archive after the epoch's
//! blocks, each block's header built from the trees' roots after its transactions. The checkpoint
//! header hashes, fees, out hash, inbox hashes and blob are still hints.

use alloc::vec::Vec;

use avm_sim_crypto::{Fr, keccak256};

use crate::input::{BlobAccumulator, Constants};

/// How the program obtains each output field.
pub const FIELDS: &[(&str, &str)] = &[
    ("chain_id", "checked: every block's global variables and every kernel's tx context"),
    ("version", "checked: every block's global variables and every kernel's tx context"),
    ("vk_tree_root", "checked: every kernel's constants"),
    (
        "protocol_contracts_hash",
        "checked: every kernel's constants, and the hash of every public tx's protocol contracts",
    ),
    ("prover_id", "checked: every public tx's simulation (the AVM's prover id)"),
    ("tx_base_vk_hashes", "computed: the VKs every tx base proof is verified against"),
    (
        "previous_archive_root",
        "input: the archive whose last leaf is the previous block's header, whose state the trees \
         start from",
    ),
    (
        "new_archive_root",
        "computed: the archive after the epoch's blocks, each header built from the trees' roots",
    ),
    ("checkpoint_header_hashes", "hint"),
    ("fees", "hint"),
    ("out_hash", "hint"),
    ("previous_inbox_rolling_hash", "hint"),
    ("end_inbox_rolling_hash", "hint"),
    ("blob accumulator", "hint"),
];

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Fee {
    pub coinbase: Fr,
    pub amount: Fr,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EpochOutput {
    pub constants: Constants,
    /// The keccak VK hashes of the private and the public tx base.
    pub tx_base_vk_hashes: [Fr; 2],
    pub previous_archive_root: Fr,
    pub new_archive_root: Fr,
    pub checkpoint_header_hashes: Vec<Fr>,
    pub fees: Vec<Fee>,
    pub out_hash: Fr,
    pub previous_inbox_rolling_hash: Fr,
    pub end_inbox_rolling_hash: Fr,
    pub blob: BlobAccumulator,
}

impl EpochOutput {
    /// The output's encoding (see the module documentation).
    pub fn encode(&self) -> Vec<u8> {
        let c = &self.constants;
        let n = self.checkpoint_header_hashes.len();
        let mut y = [0u8; 32];
        for (chunk, limb) in y.chunks_exact_mut(8).zip(self.blob.y) {
            chunk.copy_from_slice(&limb.to_be_bytes());
        }
        let mut fields = Vec::with_capacity(22 + 3 * n);
        fields.extend([
            c.chain_id,
            c.version,
            c.vk_tree_root,
            c.protocol_contracts_hash,
            c.prover_id,
        ]);
        fields.extend(self.tx_base_vk_hashes);
        fields.extend([self.previous_archive_root, self.new_archive_root, Fr::from_u64(n as u64)]);
        fields.extend(&self.checkpoint_header_hashes);
        fields.extend(self.fees.iter().flat_map(|fee| [fee.coinbase, fee.amount]));
        fields.extend([
            self.out_hash,
            self.previous_inbox_rolling_hash,
            self.end_inbox_rolling_hash,
            self.blob.blob_commitments_hash,
            self.blob.z,
        ]);
        let mut words: Vec<[u8; 32]> = fields.iter().map(Fr::to_be_bytes).collect();
        words.push(y);
        words.extend(self.blob.c.iter().map(Fr::to_be_bytes));
        words.concat()
    }

    /// The Keccak-256 of [`EpochOutput::encode`], which the programs commit.
    pub fn digest(&self) -> [u8; 32] {
        keccak256(&self.encode())
    }
}
