//! The epoch program's input: a sequence of frames in the order of the epoch, so that a block's
//! frames can be written, and read, when the block is known.
//!
//! The frames, which the zkVM programs read one by one where their zkVM puts them, without copies:
//!
//! 1. the [`EpochFrame`], in the guest's encoding (`avm_guest::codec`), as words: the epoch's
//!    constants and hints, and the header of the block before it;
//! 2. the witness segment of the start: what the trees' archive asks for to check that header;
//! 3. then, in order, one of the three [`Step`]s, each a words frame that names it:
//!    - [`Step::Block`], with the block's [`BlockFrame`], followed by, for each of its
//!      transactions: its proof frames ([`Route::read_tx`]), its contract class log hint (words:
//!      the log's fields, none without a log), and, for a public one, its encoded `PublicSimulationInput`
//!      (`avm_guest::encode_input`, made in order for the whole epoch with one `BatchBytecodes`),
//!      as words: its contract DB's answers, and no world-state DB answers, since the program
//!      simulates it on its own trees; then the block's witness segment of the world-state trees
//!      and the archive, as words, in the order the program asks for it
//!      (`aztec_core::trees::WitnessReplay`);
//!    - [`Step::CheckpointEnd`], after a checkpoint's last block, with the hints of its blobs'
//!      opening;
//!    - [`Step::EpochEnd`], after the last checkpoint, followed by the route's frames after the
//!      transactions' ([`Route::read_tail`]).
//!
//! A frame follows from the ones before it, so that the program counts limits as it goes and
//! needs no lookahead, and a prefix of an input that ends at a step's end is the input of the
//! epoch so far, but for its epoch end.
//!
//! The VKs the proofs verify against are not part of the input: each route compiles in its own,
//! which pins the circuits whose proofs it accepts.

use alloc::vec::Vec;

use avm_guest::codec;
use aztec_core::types::GlobalVariables;
use aztec_crypto::Fr;
use aztec_crypto::bls12_381::{Fp, G1};
use serde::{Deserialize, Serialize};

use crate::EpochError;
use crate::header::BlockHeader;
use crate::kernel::TxKind;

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

/// The version of the input's encoding, the frames', that this program accepts.
#[cfg(not(feature = "validated-class"))]
pub const FORMAT_VERSION: u32 = 13;
/// The version of the input's encoding with the `validated-class` feature: 25-field headers and
/// the block frame's class preimages.
#[cfg(feature = "validated-class")]
pub const FORMAT_VERSION: u32 = 14;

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

/// The first frame: where the epoch starts.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct EpochFrame {
    pub format_version: u32,
    pub constants: Constants,
    pub hints: Hints,
    /// The header of the block before the epoch, whose state the epoch starts from.
    pub previous_block: BlockHeader,
}

/// A block of the epoch, without its transactions' frames.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct BlockFrame {
    pub global_variables: GlobalVariables,
    /// The L1-to-L2 messages the block appends before its transactions, in the order the Inbox
    /// received them: the checkpoint header's inbox rolling hash is their chain. At most
    /// `MAX_L1_TO_L2_MSGS_PER_BLOCK`.
    pub l1_to_l2_messages: Vec<Fr>,
    /// The kinds of the block's transactions, in order.
    pub txs: Vec<TxKind>,
    /// The private functions of classes the block publishes (PLAN R4): each class with one is
    /// validated, and appended to the validated-class tree if every unit passes.
    #[cfg(feature = "validated-class")]
    pub class_preimages: Vec<crate::validated_class::ClassPreimage>,
}

/// The hints of a checkpoint's blobs, which end it.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct CheckpointEnd {
    /// The KZG commitments to the checkpoint's blobs, bound to L1 through the header's
    /// `blobs_hash`.
    pub blob_commitments: Vec<BlsPoint>,
    /// The combined KZG proof of the checkpoint's blobs at its challenge.
    pub blob_proof: BlsPoint,
}

/// What the frame that starts a step names.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Step {
    /// A block of the open checkpoint, with its transactions' frames after it.
    Block(BlockFrame),
    /// The end of the open checkpoint.
    CheckpointEnd(CheckpointEnd),
    /// The end of the epoch, with the route's tail after it.
    EpochEnd,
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

/// Where a program reads the frames of its input from.
pub trait Frames<'a> {
    fn bytes(&mut self) -> Option<&'a [u8]>;
    fn words(&mut self) -> Option<&'a [u64]>;
}

/// A transaction's frames in an input held in memory.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct TxFrames {
    /// The route's proof frames ([`crate::Route::TX_FRAMES`] of them).
    pub route: Vec<Frame>,
    /// The fields of the transaction's contract class log, none without a log.
    pub class_log: Vec<Fr>,
    /// The encoded `PublicSimulationInput` of a public transaction.
    pub simulation: Option<Vec<u64>>,
}

/// A block's frames in an input held in memory.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BlockFrames {
    pub block: BlockFrame,
    pub txs: Vec<TxFrames>,
    /// The witness segment of the block.
    pub witness: Vec<u64>,
}

/// A checkpoint's frames in an input held in memory.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct CheckpointFrames {
    pub blocks: Vec<BlockFrames>,
    pub end: CheckpointEnd,
}

/// An epoch input held in memory, in the structure of its frames: for the host, which makes
/// inputs and changes them for tests.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Input {
    pub epoch: EpochFrame,
    /// The witness segment of the start.
    pub start_witness: Vec<u64>,
    pub checkpoints: Vec<CheckpointFrames>,
    /// The route's frames after the transactions'.
    pub tail: Vec<Frame>,
}

fn words_frame<T: Serialize>(value: &T) -> Result<Frame, EpochError> {
    codec::encode(value).map(Frame::Words).map_err(|_| EpochError::Input("a frame does not encode"))
}

impl Input {
    /// The epoch's blocks, in order.
    pub fn blocks(&self) -> impl Iterator<Item = &BlockFrames> {
        self.checkpoints.iter().flat_map(|c| c.blocks.iter())
    }

    /// The epoch's transactions, in order, each with its block.
    pub fn txs(&self) -> impl Iterator<Item = (&BlockFrame, &TxFrames)> {
        self.blocks().flat_map(|b| b.txs.iter().map(move |tx| (&b.block, tx)))
    }

    /// The input's frames, in order.
    pub fn to_frames(&self) -> Result<Vec<Frame>, EpochError> {
        let mut frames =
            alloc::vec![words_frame(&self.epoch)?, Frame::Words(self.start_witness.clone())];
        for checkpoint in &self.checkpoints {
            for block in &checkpoint.blocks {
                frames.push(words_frame(&Step::Block(block.block.clone()))?);
                for tx in &block.txs {
                    frames.extend(tx.route.iter().cloned());
                    frames.push(words_frame(&tx.class_log)?);
                    frames.extend(tx.simulation.iter().cloned().map(Frame::Words));
                }
                frames.push(Frame::Words(block.witness.clone()));
            }
            frames.push(words_frame(&Step::CheckpointEnd(checkpoint.end.clone()))?);
        }
        frames.push(words_frame(&Step::EpochEnd)?);
        frames.extend(self.tail.iter().cloned());
        Ok(frames)
    }

    /// The input of `frames`, whose transactions' proofs each take `tx_frames` frames
    /// ([`crate::Route::TX_FRAMES`]); the frames after the epoch end are the tail.
    pub fn from_frames(frames: &[Frame], tx_frames: usize) -> Result<Input, EpochError> {
        let mut frames = frames.iter();
        let words = |frames: &mut core::slice::Iter<'_, Frame>| match frames.next() {
            Some(Frame::Words(words)) => Ok(words.clone()),
            _ => Err(MISSING),
        };
        let bad = |_| EpochError::Input("a frame does not decode");
        let epoch: EpochFrame = codec::decode(&words(&mut frames)?).map_err(bad)?;
        let start_witness = words(&mut frames)?;
        let mut checkpoints = Vec::new();
        let mut open = CheckpointFrames::default();
        loop {
            match codec::decode(&words(&mut frames)?).map_err(bad)? {
                Step::Block(block) => {
                    let mut txs = Vec::new();
                    for kind in &block.txs {
                        let route: Vec<Frame> = (0..tx_frames)
                            .map(|_| frames.next().cloned().ok_or(MISSING))
                            .collect::<Result<_, _>>()?;
                        let class_log = codec::decode(&words(&mut frames)?).map_err(bad)?;
                        let simulation = match kind {
                            TxKind::Private => None,
                            TxKind::Public => Some(words(&mut frames)?),
                        };
                        txs.push(TxFrames { route, class_log, simulation });
                    }
                    let witness = words(&mut frames)?;
                    open.blocks.push(BlockFrames { block, txs, witness });
                }
                Step::CheckpointEnd(end) => {
                    open.end = end;
                    checkpoints.push(core::mem::take(&mut open));
                }
                Step::EpochEnd => break,
            }
        }
        if !open.blocks.is_empty() {
            return Err(EpochError::Input("blocks without their checkpoint's end"));
        }
        Ok(Input { epoch, start_witness, checkpoints, tail: frames.cloned().collect() })
    }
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
