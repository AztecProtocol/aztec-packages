//! The epoch program's output and the digest it commits.
//!
//! The output is encoded as 32-byte big-endian words, then two 48-byte points, in this order:
//!
//! | Bytes | Field | How the program obtains it |
//! | --- | --- | --- |
//! | 5 × 32 | `chain_id`, `version`, `vk_tree_root`, `protocol_contracts_hash`, `prover_id` | input; checked (see [`FIELDS`]) |
//! | 2 × 32 | `previous_archive_root`, `new_archive_root` | input, bound to the start state; computed |
//! | 32 | the number of checkpoints, `n` | computed |
//! | n × 32 | `checkpoint_header_hashes` | computed |
//! | 2n × 32 | `fees`: coinbase and amount per checkpoint | computed |
//! | 32 | `out_hash` | computed: the last checkpoint header's |
//! | 2 × 32 | `previous_inbox_rolling_hash`, `end_inbox_rolling_hash` | input; computed: the last checkpoint header's |
//! | 2 × 48 | `D`, `E`: the blobs' opening, compressed G1 points | computed |
//!
//! The digest is the Keccak-256 of the encoding, which a Solidity contract can rebuild from the
//! same values with one `abi.encodePacked`.
//!
//! **The VKs are not in the output.** Every transaction's proof is verified against the VK of its
//! kind that the program's route has compiled in ([`crate::Route`]), so the program's identity pins
//! the circuits, and the output need not name them. Both routes give the same output.
//!
//! **The transactions reach the output twice**: through `new_archive_root`, the archive after the
//! epoch's blocks, each block's header built from the trees' roots after its transactions; and
//! through `D` and `E`, which L1's point-evaluation precompile, called on `(D, 0, 0, E)`, accepts
//! only if every checkpoint's blobs hold the transactions' effects as the program encodes them.
//! The blobs are those L1 saw through each checkpoint header hash, whose `blobs_hash` the program
//! computes from the commitments it opens.
//!
//! **The messages reach the output through the checkpoint header hashes.** Each header's out hash
//! is the root of the tree of the L2-to-L1 messages of the epoch's checkpoints up to it, from the
//! message hashes the blobs hold; its inbox rolling hash is the chain of the L1-to-L2 messages its
//! blocks append to the message tree, whose root each block header holds.
//!
//! **What L1 checks.** `EpochProofLib.submitEpochRootProof` rebuilds the encoding of the range of
//! checkpoints it is given from its storage, its configuration and the call's arguments, hashes it
//! with `EpochProofLib.computeEpochOutputDigest`, an internal pure function of the values, and
//! calls the epoch proof verifier with the digest as the proof's only public input.
//! `IRollup.getEpochOutputDigest` returns the digest it computes for the same arguments. Where L1
//! takes each field, and what it compares it with:
//!
//! | Field | L1's source | L1's comparison |
//! | --- | --- | --- |
//! | `chain_id` | `block.chainid` | none |
//! | `version`, `vk_tree_root`, `protocol_contracts_hash` | the rollup's configuration | none |
//! | `prover_id` | the call's arguments | none |
//! | `previous_archive_root` | the call's arguments | the archive stored for the checkpoint before the range |
//! | `new_archive_root` | the call's arguments | the archive stored for the range's last checkpoint |
//! | `n` | the range's bounds | the range is in one epoch and holds at most `MAX_CHECKPOINTS_PER_EPOCH` checkpoints |
//! | `checkpoint_header_hashes` | the header hashes stored when the checkpoints were proposed | the call's headers hash to them |
//! | `fees` | each of the call's headers: its coinbase and accumulated fees; for a prefix of the range already proven and accounted for, the call's fee data instead | none |
//! | `out_hash` | the call's arguments | the out hash stored for the range's last checkpoint |
//! | `previous_inbox_rolling_hash` | the call's arguments | the inbox rolling hash stored for the checkpoint before the range |
//! | `end_inbox_rolling_hash` | the call's arguments | none |
//! | `D`, `E` | the call's `blobInputs`, exactly 96 bytes | `BlobLib.validateBlobOpening`: the point-evaluation precompile accepts `(D, 0, 0, E)` |
//!
//! A field L1 compares with nothing is bound by the proof alone, since the digest of any other
//! value is not the program's. The fees of an already proven prefix and `end_inbox_rolling_hash`
//! are also bound through the checkpoint header hashes, whose headers the program builds.
//!
//! L1 also checks what the program cannot:
//! - the range starts at the first checkpoint of its L1 epoch: the program builds the out hash's
//!   tree from empty, so `out_hash` is the epoch's only from its first checkpoint on;
//! - `previous_inbox_rolling_hash` is the inbox rolling hash stored for the checkpoint before the
//!   range, as `previous_archive_root` is the archive stored for it. The program starts the chain
//!   from it.

use alloc::vec::Vec;

use avm_sim_crypto::bls12_381::G1;
use avm_sim_crypto::{Fr, keccak256};

use crate::input::Constants;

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
    (
        "previous_archive_root",
        "input: the archive whose last leaf is the previous block's header, whose state the trees \
         start from",
    ),
    (
        "new_archive_root",
        "computed: the archive after the epoch's blocks, each header built from the trees' roots",
    ),
    (
        "checkpoint_header_hashes",
        "computed: from the blocks' headers, the blobs' commitments (blobs_hash), the epoch out \
         hash and the inbox rolling hash",
    ),
    ("fees", "computed: each checkpoint's coinbase and the sum of its blocks' fees"),
    (
        "out_hash",
        "computed: the last checkpoint header's epoch out hash, the root of the tree of the \
         L2-to-L1 messages of the epoch's transactions, from an empty tree (L1 checks that the \
         range starts its epoch)",
    ),
    (
        "previous_inbox_rolling_hash",
        "input: where the inbox rolling hash starts (L1 checks it against the checkpoint before \
         the range)",
    ),
    (
        "end_inbox_rolling_hash",
        "computed: the last checkpoint header's inbox rolling hash, the chain of the L1-to-L2 \
         messages the epoch appends to the message tree",
    ),
    (
        "D, E",
        "computed: the opening of every checkpoint's blobs at its challenge, from the blob data \
         the program builds and the commitments and proofs it is given",
    ),
];

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Fee {
    pub coinbase: Fr,
    pub amount: Fr,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EpochOutput {
    pub constants: Constants,
    pub previous_archive_root: Fr,
    pub new_archive_root: Fr,
    pub checkpoint_header_hashes: Vec<Fr>,
    pub fees: Vec<Fee>,
    pub out_hash: Fr,
    pub previous_inbox_rolling_hash: Fr,
    pub end_inbox_rolling_hash: Fr,
    /// The points L1's point-evaluation precompile checks as `(D, 0, 0, E)`.
    pub blob_d: G1,
    pub blob_e: G1,
}

impl EpochOutput {
    /// The output's encoding (see the module documentation).
    pub fn encode(&self) -> Vec<u8> {
        let c = &self.constants;
        let n = self.checkpoint_header_hashes.len();
        let mut fields = Vec::with_capacity(11 + 3 * n);
        fields.extend([
            c.chain_id,
            c.version,
            c.vk_tree_root,
            c.protocol_contracts_hash,
            c.prover_id,
        ]);
        fields.extend([self.previous_archive_root, self.new_archive_root, Fr::from_u64(n as u64)]);
        fields.extend(&self.checkpoint_header_hashes);
        fields.extend(self.fees.iter().flat_map(|fee| [fee.coinbase, fee.amount]));
        fields.extend([
            self.out_hash,
            self.previous_inbox_rolling_hash,
            self.end_inbox_rolling_hash,
        ]);
        let mut bytes: Vec<u8> = fields.iter().flat_map(Fr::to_be_bytes).collect();
        bytes.extend_from_slice(&self.blob_d.compress());
        bytes.extend_from_slice(&self.blob_e.compress());
        bytes
    }

    /// The Keccak-256 of [`EpochOutput::encode`], which the programs commit.
    pub fn digest(&self) -> [u8; 32] {
        keccak256(&self.encode())
    }
}
