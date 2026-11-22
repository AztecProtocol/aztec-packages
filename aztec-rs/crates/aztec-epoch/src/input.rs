//! The epoch program's input: a header, then each transaction's proof frames, those of the
//! program's [`Route`], and for a public one its simulation input, then the route's frames after
//! the transactions', then the trees' witness.
//!
//! The input is a sequence of frames, which the zkVM programs read one by one where their zkVM puts
//! them, without copies:
//!
//! 1. the [`Header`], in the guest's encoding (`avm_guest::codec`), as words;
//! 2. for each transaction, in the order of the header's blocks: its proof frames
//!    ([`Route::read_tx`]), then for a public transaction its encoded `GuestInput`
//!    (`avm_guest::encode_input`, made in order for the whole epoch with one
//!    `BatchBytecodes`), as words: its contract DB's answers, and no world-state DB answers, since
//!    the program simulates it on its own trees;
//! 3. the route's frames after the transactions' ([`Route::read_tail`]);
//! 4. the witness of the world-state trees and the archive for the whole epoch, as words, in the
//!    order the program asks for it (`aztec_core::trees::WitnessReplay`).
//!
//! The VKs the proofs verify against are not part of the input: each route compiles in its own,
//! which pins the circuits whose proofs it accepts.

use alloc::vec::Vec;

use avm_guest::codec;
use aztec_core::constants::generated::{
    MAX_BLOCKS_PER_CHECKPOINT, MAX_CHECKPOINTS_PER_EPOCH, MAX_L1_TO_L2_MSGS_PER_BLOCK,
};
use aztec_core::types::GlobalVariables;
use aztec_crypto::Fr;
use aztec_crypto::bls12_381::{Fp, G1};
use serde::{Deserialize, Serialize};

use crate::header::BlockHeader;
use crate::kernel::TxKind;
use crate::{EpochError, Route};

/// The rejection of an input that ends before a frame it needs.
pub const MISSING: EpochError = EpochError::Input("a frame is missing");

/// The rejection of an epoch of more than `MAX_CHECKPOINTS_PER_EPOCH` checkpoints, the leaves of
/// its out hash tree.
pub const TOO_MANY_CHECKPOINTS: EpochError =
    EpochError::Input("more checkpoints than an epoch holds");

/// The rejection of a checkpoint of more than `MAX_BLOCKS_PER_CHECKPOINT` blocks, the most the
/// checkpoint root rollup allows.
pub const TOO_MANY_BLOCKS: EpochError = EpochError::Input("more blocks than a checkpoint holds");

/// The rejection of a block of more than `MAX_L1_TO_L2_MSGS_PER_BLOCK` L1-to-L2 messages, the most
/// the block root rollup's message bundle holds.
pub const TOO_MANY_L1_TO_L2_MESSAGES: EpochError =
    EpochError::Input("more L1-to-L2 messages than a block holds");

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
    /// received them: the checkpoint header's inbox rolling hash is their chain. At most
    /// `MAX_L1_TO_L2_MSGS_PER_BLOCK`.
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
    /// At most `MAX_BLOCKS_PER_CHECKPOINT`.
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

/// A transaction's frames: its proof frames, of type `P` ([`Route::Tx`]), and its simulation
/// input.
#[derive(Clone, Copy, Debug)]
pub struct Tx<'a, P> {
    pub proof: P,
    /// The encoded `GuestInput` of a public transaction.
    pub simulation: Option<&'a [u64]>,
}

/// An epoch input for the route `R`, read from its frames.
pub struct EpochInput<'a, R: Route> {
    pub header: Header,
    pub txs: Vec<Tx<'a, R::Tx<'a>>>,
    /// The route's frames after the transactions'.
    pub tail: R::Tail<'a>,
    /// The trees' witness.
    pub witness: &'a [u64],
}

/// Where a program reads the frames of its input from.
pub trait Frames<'a> {
    fn bytes(&mut self) -> Option<&'a [u8]>;
    fn words(&mut self) -> Option<&'a [u64]>;
}

impl<'a, R: Route> EpochInput<'a, R> {
    /// Reads an input from its frames.
    pub fn read(frames: &mut impl Frames<'a>) -> Result<EpochInput<'a, R>, EpochError> {
        let header: Header = codec::decode(frames.words().ok_or(MISSING)?)
            .map_err(|_| EpochError::Input("the header does not decode"))?;
        if header.format_version != FORMAT_VERSION {
            return Err(EpochError::Input("unsupported format version"));
        }
        if header.checkpoints.len() > MAX_CHECKPOINTS_PER_EPOCH as usize {
            return Err(TOO_MANY_CHECKPOINTS);
        }
        if header.checkpoints.iter().any(|c| c.blocks.len() > MAX_BLOCKS_PER_CHECKPOINT as usize) {
            return Err(TOO_MANY_BLOCKS);
        }
        if header.blocks().any(|b| b.l1_to_l2_messages.len() > MAX_L1_TO_L2_MSGS_PER_BLOCK as usize)
        {
            return Err(TOO_MANY_L1_TO_L2_MESSAGES);
        }
        let mut txs = Vec::new();
        for (_, kind) in header.txs() {
            txs.push(Tx {
                proof: R::read_tx(frames)?,
                simulation: match kind {
                    TxKind::Private => None,
                    TxKind::Public => Some(frames.words().ok_or(MISSING)?),
                },
            });
        }
        let tail = R::read_tail(frames)?;
        let witness = frames.words().ok_or(MISSING)?;
        Ok(EpochInput { header, txs, tail, witness })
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

/// The frames of an input, in order: `txs` holds each transaction's proof frames and, for a public
/// one, its simulation input, and `tail` the route's frames after the transactions'.
pub fn frames(
    header: &Header,
    txs: impl IntoIterator<Item = (Vec<Frame>, Option<Vec<u64>>)>,
    tail: Vec<Frame>,
    witness: Vec<u64>,
) -> Result<Vec<Frame>, EpochError> {
    let header =
        codec::encode(header).map_err(|_| EpochError::Input("the header does not encode"))?;
    let mut frames = alloc::vec![Frame::Words(header)];
    for (proof, simulation) in txs {
        frames.extend(proof);
        frames.extend(simulation.map(Frame::Words));
    }
    frames.extend(tail);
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
