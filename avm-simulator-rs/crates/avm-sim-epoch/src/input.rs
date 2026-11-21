//! The epoch program's input: a header, then each transaction's tx base public inputs and proof
//! and, for a public one, its simulation input, then the IPA proof of the fold of the tx base
//! proofs' IPA claims and the slopes of its SRS MSM, then the trees' witness.
//!
//! The input is a sequence of frames, which the zkVM programs read one by one where their zkVM puts
//! them, without copies:
//!
//! 1. the [`Header`], in the guest's encoding (`avm_sim_guest::codec`), as words;
//! 2. for each transaction, in the order of the header's blocks: its tx base public inputs and
//!    proof, as bb writes them (bytes), then for a public transaction its encoded `GuestInput`
//!    (`avm_sim_guest::encode_input`, made in order for the whole epoch with one
//!    `BatchBytecodes`), as words: its contract DB's answers, and no world-state DB answers, since
//!    the program simulates it on its own trees;
//! 3. the IPA proof of the fold of the tx base proofs' IPA claims (`avm_sim_ipa::fold`), which the
//!    host makes (`avm_sim_ipa::prover`), as bb writes fields (bytes); empty for an epoch without
//!    transactions;
//! 4. the slopes of the bucket additions of the folded claim's SRS MSM, which the host records
//!    (`avm_sim_ipa::prover::folded_slopes`), four limbs each (words); empty, the additions take
//!    inverses instead;
//! 5. the witness of the world-state trees and the archive for the whole epoch, as words, in the
//!    order the program asks for it (`avm_sim_core::trees::WitnessReplay`).
//!
//! The tx base VKs are not part of the input: the program verifies every tx base proof against the
//! VK of its kind that it has compiled in ([`crate::TX_BASE_VKS`]), which pins the tx base circuits.

use alloc::vec::Vec;

use avm_sim_core::constants::generated::MAX_CHECKPOINTS_PER_EPOCH;
use avm_sim_core::types::GlobalVariables;
use avm_sim_crypto::Fr;
use avm_sim_crypto::bls12_381::{Fp, G1};
use avm_sim_guest::codec;
use serde::{Deserialize, Serialize};

use crate::EpochError;
use crate::header::BlockHeader;
use crate::kernel::TxKind;

/// The rejection of an epoch of more than `MAX_CHECKPOINTS_PER_EPOCH` checkpoints, the leaves of
/// its out hash tree.
pub const TOO_MANY_CHECKPOINTS: EpochError =
    EpochError::Input("more checkpoints than an epoch holds");

/// The version of the input's encoding, the [`Header`]'s and the frames', that this program
/// accepts.
pub const FORMAT_VERSION: u32 = 12;

/// The epoch's constants. Every transaction is checked against them.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Constants {
    pub chain_id: Fr,
    pub version: Fr,
    pub vk_tree_root: Fr,
    pub protocol_contracts_hash: Fr,
    pub prover_id: Fr,
}

/// A point of BLS12-381's G1 curve, as its affine coordinates' little-endian limbs; `(0, 0)` is the
/// point at infinity.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct BlsPoint {
    pub x: [u64; 6],
    pub y: [u64; 6],
}

impl BlsPoint {
    pub fn from_g1(p: &G1) -> BlsPoint {
        BlsPoint { x: p.x.to_canonical_limbs(), y: p.y.to_canonical_limbs() }
    }

    /// The point; `None` if a coordinate is not canonical or the point is not on the curve.
    pub fn to_g1(&self) -> Option<G1> {
        let p = G1 { x: Fp::from_canonical_limbs(self.x)?, y: Fp::from_canonical_limbs(self.y)? };
        p.is_on_curve().then_some(p)
    }
}

/// Where the epoch starts: output fields the program does not compute, and L1 checks against what
/// it stored for the checkpoint before the epoch.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Hints {
    /// The archive the epoch starts from. The previous block's header must be its last leaf.
    pub previous_archive_root: Fr,
    /// The inbox's rolling hash at the end of the checkpoint before the epoch, which the epoch's
    /// L1-to-L2 messages extend.
    pub previous_inbox_rolling_hash: Fr,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Block {
    pub global_variables: GlobalVariables,
    /// The L1-to-L2 messages the block appends before its transactions, in the order the Inbox
    /// received them: the checkpoint header's inbox rolling hash is their chain.
    pub l1_to_l2_messages: Vec<Fr>,
    /// The kinds of the block's transactions, in order.
    pub txs: Vec<TxKind>,
    /// Hint: the fields of each contract class log of the block's transactions, with the
    /// transaction's index in the block: exactly the log's `length` fields, `length` being the
    /// log's in the kernel, a header and a payload that must hash to the kernel's hash of the log.
    /// They go into the blob.
    pub contract_class_logs: Vec<(u32, Vec<Fr>)>,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Hint: the KZG commitments to the checkpoint's blobs, bound to L1 through the header's
    /// `blobs_hash`.
    pub blob_commitments: Vec<BlsPoint>,
    /// Hint: the combined KZG proof of the checkpoint's blobs at its challenge.
    pub blob_proof: BlsPoint,
    pub blocks: Vec<Block>,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Header {
    pub format_version: u32,
    pub constants: Constants,
    pub hints: Hints,
    /// The header of the block before the epoch, whose state the epoch starts from.
    pub previous_block: BlockHeader,
    pub checkpoints: Vec<Checkpoint>,
}

impl Header {
    /// The epoch's blocks, in order.
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.checkpoints.iter().flat_map(|c| c.blocks.iter())
    }

    /// The epoch's transactions, in order, each with its block.
    pub fn txs(&self) -> impl Iterator<Item = (&Block, TxKind)> {
        self.blocks().flat_map(|b| b.txs.iter().map(move |kind| (b, *kind)))
    }
}

/// A transaction's frames.
#[derive(Clone, Copy, Debug)]
pub struct Tx<'a> {
    pub public_inputs: &'a [u8],
    pub proof: &'a [u8],
    /// The encoded `GuestInput` of a public transaction.
    pub simulation: Option<&'a [u64]>,
}

/// An epoch input, read from its frames.
pub struct EpochInput<'a> {
    pub header: Header,
    pub txs: Vec<Tx<'a>>,
    /// The IPA proof of the fold of the tx base proofs' IPA claims.
    pub ipa_proof: &'a [u8],
    /// The slopes of the bucket additions of the folded claim's SRS MSM.
    pub ipa_slopes: &'a [[u64; 4]],
    /// The trees' witness.
    pub witness: &'a [u64],
}

/// Where a program reads the frames of its input from.
pub trait Frames<'a> {
    fn bytes(&mut self) -> Option<&'a [u8]>;
    fn words(&mut self) -> Option<&'a [u64]>;
}

impl<'a> EpochInput<'a> {
    /// Reads an input from its frames.
    pub fn read(frames: &mut impl Frames<'a>) -> Result<EpochInput<'a>, EpochError> {
        const MISSING: EpochError = EpochError::Input("a frame is missing");
        let header: Header = codec::decode(frames.words().ok_or(MISSING)?)
            .map_err(|_| EpochError::Input("the header does not decode"))?;
        if header.format_version != FORMAT_VERSION {
            return Err(EpochError::Input("unsupported format version"));
        }
        if header.checkpoints.len() > MAX_CHECKPOINTS_PER_EPOCH as usize {
            return Err(TOO_MANY_CHECKPOINTS);
        }
        let mut txs = Vec::new();
        for (_, kind) in header.txs() {
            txs.push(Tx {
                public_inputs: frames.bytes().ok_or(MISSING)?,
                proof: frames.bytes().ok_or(MISSING)?,
                simulation: match kind {
                    TxKind::Private => None,
                    TxKind::Public => Some(frames.words().ok_or(MISSING)?),
                },
            });
        }
        let ipa_proof = frames.bytes().ok_or(MISSING)?;
        let (ipa_slopes, rest) = frames.words().ok_or(MISSING)?.as_chunks::<4>();
        if !rest.is_empty() {
            return Err(EpochError::Input("the slopes are not whole"));
        }
        let witness = frames.words().ok_or(MISSING)?;
        Ok(EpochInput { header, txs, ipa_proof, ipa_slopes, witness })
    }
}

/// A frame of an input held in memory, for the host.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Frame {
    Bytes(Vec<u8>),
    Words(Vec<u64>),
}

impl Frame {
    /// The frame's bytes; words as their eight little-endian bytes each.
    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            Frame::Bytes(bytes) => bytes.clone(),
            Frame::Words(words) => codec::to_bytes(words),
        }
    }
}

/// The frames of an input, in order.
pub fn frames(
    header: &Header,
    txs: impl IntoIterator<Item = (Vec<u8>, Vec<u8>, Option<Vec<u64>>)>,
    ipa_proof: Vec<u8>,
    ipa_slopes: Vec<u64>,
    witness: Vec<u64>,
) -> Result<Vec<Frame>, EpochError> {
    let header =
        codec::encode(header).map_err(|_| EpochError::Input("the header does not encode"))?;
    let mut frames = alloc::vec![Frame::Words(header)];
    for (public_inputs, proof, simulation) in txs {
        frames.push(Frame::Bytes(public_inputs));
        frames.push(Frame::Bytes(proof));
        frames.extend(simulation.map(Frame::Words));
    }
    frames.push(Frame::Bytes(ipa_proof));
    frames.push(Frame::Words(ipa_slopes));
    frames.push(Frame::Words(witness));
    Ok(frames)
}

/// Reads frames held in memory.
pub struct FrameReader<'a> {
    frames: core::slice::Iter<'a, Frame>,
}

impl<'a> FrameReader<'a> {
    pub fn new(frames: &'a [Frame]) -> FrameReader<'a> {
        FrameReader { frames: frames.iter() }
    }
}

impl<'a> Frames<'a> for FrameReader<'a> {
    fn bytes(&mut self) -> Option<&'a [u8]> {
        match self.frames.next()? {
            Frame::Bytes(bytes) => Some(bytes),
            Frame::Words(_) => None,
        }
    }

    fn words(&mut self) -> Option<&'a [u64]> {
        match self.frames.next()? {
            Frame::Words(words) => Some(words),
            Frame::Bytes(_) => None,
        }
    }
}
