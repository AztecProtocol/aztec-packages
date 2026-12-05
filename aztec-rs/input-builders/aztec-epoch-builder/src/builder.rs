//! The epoch input builder: [`EpochBuilder`] drives the epoch program's own stepper
//! ([`aztec_epoch::Epoch`]) from blocks as the node has them, through a [`RecordingEnv`], and
//! writes the frames the program replays as the blocks arrive.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::route::{FoldSink, HostChonkEpoch, PreparedTx, prepare};
use avm_guest::{FORMAT_VERSION as SIMULATION_FORMAT_VERSION, PublicSimulationInput, codec};
use aztec_chonk::host::ArkworksPairing;
use aztec_core::types::{ProtocolContracts, SimulationConfig};
use aztec_crypto::Fr;
use aztec_crypto::advice::{BatchedSlopeRecorder, InPlace};
use aztec_epoch::blobs::CheckpointData;
use aztec_epoch::checkpoint::CheckpointHeader;
use aztec_epoch::header::{BLOCK_HEADER_LENGTH, BlockHeader};
use aztec_epoch::input::{
    BlockFrame, BlsPoint, CheckpointEnd, EpochFrame, FORMAT_VERSION, Frame, Step,
};
use aztec_epoch::kernel::{Half, Kernel, TxKind};
use aztec_epoch::output::EpochOutput;
use aztec_epoch::{Epoch, TxStep};
use aztec_kzg::Opening;
use sha2::{Digest, Sha256};

use crate::contracts::EpochContracts;
use crate::derive::public_tx;
use crate::env::RecordingEnv;
use crate::file::FileFrames;
use crate::inputs::{BlockInput, CheckpointInput, EpochStart, Record, TxInput};
use crate::seed::{ContractBase, StartState};

/// Why a request to the builder failed. A failed request leaves the builder unusable until its
/// state is restored: every later request is refused with the first failure.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum BuildError {
    /// The epoch could not start.
    Start(String),
    /// A block was rejected: by the stepper (the epoch program would reject it too), or while the
    /// builder derived its inputs.
    Block {
        number: u32,
        reason: String,
    },
    /// The block the builder computed is not the node's.
    BlockHeader {
        number: u32,
        differences: String,
    },
    /// A checkpoint could not end.
    Checkpoint {
        index: usize,
        reason: String,
    },
    /// The checkpoint the builder computed is not the node's.
    CheckpointHeader {
        index: usize,
        differences: String,
    },
    /// The epoch could not finish, or its input could not be written.
    Finish(String),
    /// An earlier request failed.
    Failed(Box<BuildError>),
    /// A rollback reached the epoch's start: the epoch's state depends on a block that is gone,
    /// and the epoch must restart.
    MustRestart(String),
    Rollback(String),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::Start(reason) => write!(f, "the epoch's start: {reason}"),
            BuildError::Block { number, reason } => write!(f, "block {number}: {reason}"),
            BuildError::BlockHeader { number, differences } => {
                write!(f, "block {number}: the computed header is not the node's: {differences}")
            }
            BuildError::Checkpoint { index, reason } => write!(f, "checkpoint {index}: {reason}"),
            BuildError::CheckpointHeader { index, differences } => {
                write!(
                    f,
                    "checkpoint {index}: the computed header is not the node's: {differences}"
                )
            }
            BuildError::Finish(reason) => write!(f, "finishing the epoch: {reason}"),
            BuildError::Failed(first) => write!(f, "the builder failed earlier: {first}"),
            BuildError::MustRestart(reason) => {
                write!(f, "the epoch must restart: {reason}")
            }
            BuildError::Rollback(reason) => write!(f, "rollback: {reason}"),
        }
    }
}

impl std::error::Error for BuildError {}

/// Makes a checkpoint's blob hints: its blobs' commitments and the combined KZG proof, from the
/// blob data the builder computed. The default makes them from that data, so that the checkpoint
/// header's `blobs_hash` is checked against the data's own commitments.
pub type BlobOpener = Box<dyn Fn(&CheckpointData) -> Result<Opening, String> + Send + Sync>;

/// How a builder works.
pub struct Options {
    /// The file the frames are appended to as blocks arrive: the input's frames from its start to
    /// the last block or checkpoint end, in the ZisK input file's layout.
    pub frames: PathBuf,
    /// Runs the epoch program's code on the finished input, read back from the file `finish`
    /// wrote, as the zkVM would, and fails `finish` if the program rejects it or its digest is not
    /// the builder's.
    pub preflight: bool,
    /// Where the blob hints come from; `None` makes them from the checkpoint's blob data.
    pub blob_opener: Option<BlobOpener>,
    /// How many checkpoint-start snapshots a rollback can restore from, the newest ones
    /// ([`DEFAULT_SNAPSHOTS`] by default; `usize::MAX` keeps them all). The epoch's start is always
    /// kept in addition.
    pub snapshots: usize,
}

/// The number of snapshots a builder keeps unless [`Options::snapshots`] says otherwise.
pub const DEFAULT_SNAPSHOTS: usize = 4;

impl Options {
    /// The default options, with the frames written to `frames`.
    pub fn new(frames: impl Into<PathBuf>) -> Options {
        Options {
            frames: frames.into(),
            preflight: false,
            blob_opener: None,
            snapshots: DEFAULT_SNAPSHOTS,
        }
    }
}

/// What a builder reads of the world outside the epoch.
pub struct Sources {
    pub start: Box<dyn StartState>,
    pub base: Box<dyn ContractBase>,
}

/// Where each part of a block's work went.
#[derive(Clone, Copy, Default, Debug)]
pub struct BlockTimings {
    /// The proofs not cached by [`EpochBuilder::add_tx`], reduced, with their advice.
    pub reduce: Duration,
    /// The kernels' views and the public transactions' simulation inputs.
    pub derive: Duration,
    /// The stepper's block, with the recorded simulations and witness.
    pub transition: Duration,
    /// The simulation frames' encoding and the comparison with the node's header.
    pub checks: Duration,
    /// Appending the frames to the file.
    pub append: Duration,
}

/// What [`EpochBuilder::add_block`] did.
#[derive(Clone, Copy, Default, Debug)]
pub struct BlockReport {
    pub number: u32,
    pub txs: usize,
    pub public_txs: usize,
    /// The block's proofs that were not cached.
    pub reduced: usize,
    /// The words of the block's witness segment.
    pub witness_words: usize,
    pub timings: BlockTimings,
}

/// What [`EpochBuilder::end_checkpoint`] did.
#[derive(Clone, Copy, Default, Debug)]
pub struct CheckpointReport {
    pub index: usize,
    pub blobs: usize,
    /// The commitments and the proof of the checkpoint's blobs.
    pub opening: Duration,
    /// The stepper's end of the checkpoint, and the comparison with the node's header.
    pub end: Duration,
    pub append: Duration,
    /// Taking the snapshot of the epoch the next checkpoint starts from.
    pub snapshot: Duration,
}

/// What [`EpochBuilder::rollback`] did.
#[derive(Clone, Copy, Default, Debug)]
pub struct RollbackReport {
    /// The blocks the builder holds now.
    pub kept_blocks: usize,
    /// The blocks of the snapshot the builder was restored from (0 for the epoch's start).
    pub restored_blocks: usize,
    /// Whether the epoch's start was the snapshot, because no retained snapshot was old enough.
    pub from_start: bool,
    /// The blocks and checkpoint ends run again after the snapshot.
    pub replayed_blocks: usize,
    pub replayed_checkpoints: usize,
    /// Truncating the frame file and cloning the snapshot back.
    pub restore: Duration,
    pub replay: Duration,
}

/// What [`EpochBuilder::finish`] did.
#[derive(Clone, Debug)]
pub struct FinishReport {
    /// The epoch's public output.
    pub output: EpochOutput,
    /// The Keccak-256 digest the program commits.
    pub digest: [u8; 32],
    pub input_bytes: u64,
    /// The slopes of the folded claim's SRS MSM the input carries.
    pub slopes: usize,
    /// Each phase of the finish, in order: the copy of the epoch, the route's fold, its proof and
    /// the check of its proof, the blobs' KZG check, the file, and the program's own run.
    pub timings: Vec<(&'static str, Duration)>,
}

/// The frames of an input, appended to a file as they are made.
struct FrameFile {
    path: PathBuf,
    file: File,
    len: u64,
}

/// A frame as the ZisK input file holds it: its length as 8 little-endian bytes, then its bytes,
/// padded with zeros to a multiple of 8.
pub fn frame_bytes(frame: &Frame) -> Vec<u8> {
    let bytes = match frame {
        Frame::Bytes(bytes) => std::borrow::Cow::Borrowed(bytes.as_slice()),
        Frame::Words(words) => std::borrow::Cow::Owned(codec::to_bytes(words)),
    };
    let mut out = Vec::with_capacity(bytes.len() + 16);
    out.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    out.extend_from_slice(&bytes);
    out.resize(out.len().next_multiple_of(8), 0);
    out
}

impl FrameFile {
    fn create(path: &Path) -> Result<FrameFile, String> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(FrameFile { path: path.to_owned(), file, len: 0 })
    }

    fn push(&mut self, frame: Frame) -> Result<(), String> {
        let bytes = frame_bytes(&frame);
        self.file.write_all(&bytes).map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.len += bytes.len() as u64;
        Ok(())
    }

    fn truncate(&mut self, len: u64) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("{}: {e}", self.path.display());
        self.file.set_len(len).map_err(fail)?;
        self.file.seek(SeekFrom::Start(len)).map_err(fail)?;
        self.len = len;
        Ok(())
    }
}

fn words_frame<T: serde::Serialize>(value: &T) -> Result<Frame, String> {
    codec::encode(value).map(Frame::Words).map_err(|e| format!("a frame does not encode: {e}"))
}

/// The cache key of a proof: its bytes' hash, and the VK of its kind.
type ProofKey = ([u8; 32], usize);

fn proof_key(tx: &TxInput) -> ProofKey {
    (Sha256::digest(&tx.proof).into(), tx.kind.vk_index())
}

/// A request the builder took, kept so that a rollback can run it again.
#[derive(Clone)]
enum Logged {
    Block(Arc<BlockInput>),
    /// The node's checkpoint and the blob hints it ended with, which a replay does not make again.
    EndCheckpoint(Arc<CheckpointInput>, Arc<CheckpointEnd>),
}

/// The builder's state at a checkpoint boundary, which a rollback restores. The sources and the
/// proofs' cache are not in it: they answer the same whatever the epoch did.
struct Snapshot<'r> {
    /// The number of logged requests it follows.
    log_len: usize,
    blocks: usize,
    frame_len: u64,
    epoch: Epoch<'r, HostChonkEpoch>,
    contracts: EpochContracts,
}

/// The builder of one epoch's input. It runs [`Epoch`] block by block, as the program does, with
/// the trees' witness and the public transactions' contract answers recorded, and appends each
/// block's frames to a file; [`EpochBuilder::finish`] makes the input of the epoch so far.
pub struct EpochBuilder<'r> {
    route: &'r HostChonkEpoch,
    epoch: Epoch<'r, HostChonkEpoch>,
    sources: Sources,
    contracts: EpochContracts,
    protocol_contracts: ProtocolContracts,
    prover_id: Fr,
    prepared: HashMap<ProofKey, Arc<PreparedTx>>,
    frames: FrameFile,
    preflight: bool,
    blob_opener: Option<BlobOpener>,
    failed: Option<BuildError>,
    first_block: u32,
    log: Vec<Logged>,
    origin: Snapshot<'r>,
    snapshots: VecDeque<Snapshot<'r>>,
    snapshot_limit: usize,
}

impl<'r> EpochBuilder<'r> {
    /// Starts the epoch `start` describes, whose previous block's header the start state's
    /// witness binds to its archive; its frames start at `options.frames`.
    pub fn start(
        route: &'r HostChonkEpoch,
        start: EpochStart,
        mut sources: Sources,
        options: Options,
    ) -> Result<EpochBuilder<'r>, BuildError> {
        let fail = |reason: String| BuildError::Start(reason);
        let frame = EpochFrame {
            format_version: FORMAT_VERSION,
            constants: start.constants.clone(),
            hints: start.hints.clone(),
            previous_block: start.previous_block.clone(),
        };
        let mut contracts = EpochContracts::default();
        let mut env = RecordingEnv::new(&mut *sources.start, &mut *sources.base, &mut contracts);
        let epoch = Epoch::start(route, &frame, &mut env).map_err(|e| {
            fail(format!("{e:?}: {}", env.error.borrow().clone().unwrap_or_default()))
        })?;
        let witness = std::mem::take(&mut env.stream);
        let mut frames = FrameFile::create(&options.frames).map_err(fail)?;
        frames.push(words_frame(&frame).map_err(fail)?).map_err(fail)?;
        frames.push(Frame::Words(witness)).map_err(fail)?;
        let origin = Snapshot {
            log_len: 0,
            blocks: 0,
            frame_len: frames.len,
            epoch: epoch.clone(),
            contracts: contracts.clone(),
        };
        Ok(EpochBuilder {
            route,
            epoch,
            sources,
            contracts,
            protocol_contracts: start.protocol_contracts.clone(),
            prover_id: start.constants.prover_id,
            prepared: HashMap::new(),
            frames,
            preflight: options.preflight,
            blob_opener: options.blob_opener,
            failed: None,
            first_block: start.first_block(),
            log: Vec::new(),
            origin,
            snapshots: VecDeque::new(),
            snapshot_limit: options.snapshots,
        })
    }

    fn check_usable(&self) -> Result<(), BuildError> {
        match &self.failed {
            Some(first) => Err(BuildError::Failed(Box::new(first.clone()))),
            None => Ok(()),
        }
    }

    fn fail<T>(&mut self, error: BuildError) -> Result<T, BuildError> {
        self.failed.get_or_insert_with(|| error.clone());
        Err(error)
    }

    /// Reduces `tx`'s Chonk proof, checks its pairing and makes its advice ahead of the block that
    /// holds it, and keeps them by the proof's hash for [`EpochBuilder::add_block`]. Does nothing
    /// for a proof already kept.
    pub fn add_tx(&mut self, tx: &TxInput) -> Result<(), BuildError> {
        self.check_usable()?;
        let key = proof_key(tx);
        if !self.prepared.contains_key(&key) {
            let prepared =
                prepare(&self.route.route, tx.kind, &tx.proof).map_err(|e| BuildError::Block {
                    number: 0,
                    reason: format!("proof {}: a Chonk proof: {e:?}", hex(&key.0)),
                })?;
            self.prepared.insert(key, Arc::new(prepared));
        }
        Ok(())
    }

    /// [`EpochBuilder::add_tx`] for several transactions, whose proofs are reduced in parallel,
    /// one thread for each core.
    pub fn add_txs(&mut self, txs: &[TxInput]) -> Result<(), BuildError> {
        self.check_usable()?;
        match self.prepare(txs) {
            Ok(_) => Ok(()),
            Err(reason) => self.fail(BuildError::Block { number: 0, reason }),
        }
    }

    /// The proofs of `txs` not kept yet, reduced and pairing-checked in parallel, one thread for
    /// each core. Returns how many were reduced, and the cache key of each transaction's proof. A
    /// rejected proof's error names its transaction's index in `txs` and its hash.
    fn prepare(&mut self, txs: &[TxInput]) -> Result<(usize, Vec<ProofKey>), String> {
        let keys = aztec_ipa_prover::parallel_map(txs.len(), |i| proof_key(&txs[i]));
        let mut missing: BTreeMap<ProofKey, (usize, &TxInput)> = BTreeMap::new();
        for (index, (tx, key)) in txs.iter().zip(&keys).enumerate() {
            if !self.prepared.contains_key(key) {
                missing.entry(*key).or_insert((index, tx));
            }
        }
        let jobs: Vec<(&ProofKey, &(usize, &TxInput))> = missing.iter().collect();
        let route = &self.route.route;
        let results = aztec_ipa_prover::parallel_map(jobs.len(), |i| {
            let tx = jobs[i].1.1;
            prepare(route, tx.kind, &tx.proof)
        });
        for ((key, (index, _)), result) in jobs.iter().zip(results) {
            let prepared = result.map_err(|e| {
                format!("transaction {index} (proof {}): a Chonk proof: {e:?}", hex(&key.0))
            })?;
            self.prepared.insert(**key, Arc::new(prepared));
        }
        Ok((jobs.len(), keys))
    }

    /// Runs the epoch's next block, as the program would: its transactions' proofs are reduced
    /// (the ones [`EpochBuilder::add_tx`] did are kept), each public transaction's simulation
    /// input is derived from its kernel output and calldata, and the stepper runs the block while
    /// the witness and the contract answers are recorded. The block's frames are appended once the
    /// block it computes is the node's.
    pub fn add_block(&mut self, block: BlockInput) -> Result<BlockReport, BuildError> {
        self.check_usable()?;
        match self.block_request(&block) {
            Ok(report) => {
                self.log.push(Logged::Block(Arc::new(block)));
                Ok(report)
            }
            Err(error) => self.fail(error),
        }
    }

    fn block_request(&mut self, block: &BlockInput) -> Result<BlockReport, BuildError> {
        let number = block.header.global_variables.block_number;
        self.run_block(block)
            .map_err(|error| error.unwrap_or_else(|reason| BuildError::Block { number, reason }))
    }

    fn run_block(&mut self, block: &BlockInput) -> Result<BlockReport, Fallible> {
        let number = block.header.global_variables.block_number;
        let mut timings = BlockTimings::default();

        let started = Instant::now();
        let (reduced, keys) = self.prepare(&block.txs)?;
        timings.reduce = started.elapsed();

        let started = Instant::now();
        let global_variables = block.header.global_variables.clone();
        // With aztec-epoch's `validated-class` the frame also carries class preimages, which this
        // builder does not have yet (PLAN R4): none, the update's default.
        #[allow(clippy::needless_update)]
        let frame = BlockFrame {
            global_variables: global_variables.clone(),
            l1_to_l2_messages: block.l1_to_l2_messages.clone(),
            txs: block.txs.iter().map(|tx| tx.kind).collect(),
            ..Default::default()
        };
        let mut steps = Vec::with_capacity(block.txs.len());
        let mut frame_simulations: Vec<PublicSimulationInput<'static>> = Vec::new();
        let mut route_frames = Vec::with_capacity(block.txs.len());
        for (tx, key) in block.txs.iter().zip(&keys) {
            let prepared = &self.prepared[key];
            let simulation = match tx.kind {
                TxKind::Private => None,
                TxKind::Public => {
                    let kernel = Kernel::new(tx.kind, &prepared.kernel)
                        .map_err(|e| format!("a kernel output: {e:?}"))?;
                    let simulated = public_tx(&kernel, &global_variables.gas_fees, tx)
                        .map_err(|e| format!("a public transaction's inputs: {e:?}"))?;
                    let input = PublicSimulationInput {
                        format_version: SIMULATION_FORMAT_VERSION,
                        config: SimulationConfig {
                            prover_id: self.prover_id,
                            skip_fee_enforcement: false,
                            collect_public_inputs: false,
                        },
                        global_variables: global_variables.clone(),
                        tx: simulated,
                        protocol_contracts: self.protocol_contracts.clone(),
                        db_answers: Default::default(),
                    };
                    let mut in_frame = input.clone();
                    in_frame.tx.non_revertible_contract_deployment_data = Default::default();
                    in_frame.tx.revertible_contract_deployment_data = Default::default();
                    frame_simulations.push(in_frame);
                    Some(input)
                }
            };
            let class_log = emitted_class_log(tx, &prepared.kernel)?;
            steps.push(TxStep {
                kernel: prepared.kernel.clone(),
                reduced: prepared.reduced.clone(),
                class_log: class_log.clone().filter(|log| !log.is_empty()),
                simulation,
            });
            route_frames.push((prepared.clone(), class_log.unwrap_or_default()));
        }
        timings.derive = started.elapsed();

        let started = Instant::now();
        let mut env = RecordingEnv::new(
            &mut *self.sources.start,
            &mut *self.sources.base,
            &mut self.contracts,
        );
        let result = self.epoch.block(&frame, steps, &mut env, &InPlace);
        timings.transition = started.elapsed();
        if let Err(e) = result {
            let cause = env.error.borrow().clone().map(|c| format!(": {c}")).unwrap_or_default();
            return Err(Fallible::Reason(format!("{e:?}{cause}")));
        }
        let witness = std::mem::take(&mut env.stream);
        let answers = std::mem::take(&mut env.answers);

        let started = Instant::now();
        let computed = self.epoch.transition().headers.last().ok_or("no block header")?;
        if *computed != block.header {
            return Err(Fallible::Error(BuildError::BlockHeader {
                number,
                differences: header_diff(computed, &block.header),
            }));
        }
        if answers.len() != frame_simulations.len() {
            return Err("the recorded answers and the public transactions differ"
                .to_string()
                .into());
        }
        let mut simulations = Vec::with_capacity(answers.len());
        let mut answers = answers.into_iter();
        for mut input in frame_simulations {
            input.db_answers.contract_db = answers.next().unwrap_or_default().into();
            let bytes = avm_guest::encode_input(&input)
                .map_err(|e| format!("a simulation input does not encode: {e:?}"))?;
            let words = codec::from_bytes(&bytes).map_err(|e| format!("{e:?}"))?;
            simulations.push(words);
        }
        timings.checks = started.elapsed();

        let started = Instant::now();
        let public_txs = simulations.len();
        let mut simulations = simulations.into_iter();
        self.frames.push(words_frame(&Step::Block(frame))?)?;
        for (tx, (prepared, class_log)) in block.txs.iter().zip(route_frames) {
            self.frames.push(Frame::Bytes(tx.proof.clone()))?;
            self.frames.push(Frame::Bytes(prepared.advice.clone()))?;
            self.frames.push(words_frame(&class_log)?)?;
            if tx.kind == TxKind::Public {
                self.frames.push(Frame::Words(simulations.next().unwrap_or_default()))?;
            }
        }
        let witness_words = witness.len();
        self.frames.push(Frame::Words(witness))?;
        timings.append = started.elapsed();
        Ok(BlockReport {
            number,
            txs: block.txs.len(),
            public_txs,
            reduced,
            witness_words,
            timings,
        })
    }

    /// Ends the open checkpoint: makes its blobs' commitments and proof from the blob data of its
    /// blocks, runs the stepper's end of the checkpoint, and compares the header it builds with
    /// the node's (the blobs' commitments hash to the node's `blobs_hash`, and the rest).
    pub fn end_checkpoint(
        &mut self,
        node: CheckpointInput,
    ) -> Result<CheckpointReport, BuildError> {
        self.check_usable()?;
        match self.end_checkpoint_request(&node, None) {
            Ok((mut report, end)) => {
                self.log.push(Logged::EndCheckpoint(Arc::new(node), Arc::new(end)));
                let started = Instant::now();
                self.take_snapshot(self.log.len());
                report.snapshot = started.elapsed();
                Ok(report)
            }
            Err(error) => self.fail(error),
        }
    }

    fn end_checkpoint_request(
        &mut self,
        node: &CheckpointInput,
        known: Option<&CheckpointEnd>,
    ) -> Result<(CheckpointReport, CheckpointEnd), BuildError> {
        let index = self.epoch.checkpoint_headers().len();
        self.run_end_checkpoint(&node.header, index, known).map_err(|error| {
            error.unwrap_or_else(|reason| BuildError::Checkpoint { index, reason })
        })
    }

    /// Keeps the state the next checkpoint starts from, after `log_len` requests, and drops the oldest snapshot beyond the
    /// limit.
    fn take_snapshot(&mut self, log_len: usize) {
        if self.snapshot_limit == 0 {
            return;
        }
        self.snapshots.push_back(Snapshot {
            log_len,
            blocks: self.blocks(),
            frame_len: self.frames.len,
            epoch: self.epoch.clone(),
            contracts: self.contracts.clone(),
        });
        while self.snapshots.len() > self.snapshot_limit {
            self.snapshots.pop_front();
        }
    }

    /// Drops the blocks after `to_block` (and the checkpoints that include them), as a reorg does,
    /// and puts the builder in the state it had when it had taken only what is left: the frame file
    /// is cut back, the newest retained snapshot at or before `to_block`'s checkpoint is restored
    /// (the epoch's start when none is that old), and the requests after it that are kept are run
    /// again from the inputs the builder holds. The frames they make are the ones it made the
    /// first time. A checkpoint that `to_block` is the last block of stays ended.
    ///
    /// A builder that failed is usable again afterwards. `to_block` must be the number of a block
    /// the builder holds; a number below the epoch's first block would drop the block its start
    /// state is of, so that is [`BuildError::MustRestart`], and nothing changes.
    pub fn rollback(&mut self, to_block: u32) -> Result<RollbackReport, BuildError> {
        let started = Instant::now();
        let held = |entry: &Logged, number: u32| matches!(entry, Logged::Block(b) if b.header.global_variables.block_number == number);
        if to_block < self.first_block {
            return Err(BuildError::MustRestart(format!(
                "block {to_block} is before the epoch's first block {}",
                self.first_block
            )));
        }
        let Some(position) = self.log.iter().rposition(|entry| held(entry, to_block)) else {
            return Err(BuildError::Rollback(format!(
                "block {to_block} is not one the builder holds"
            )));
        };
        let mut keep = position + 1;
        if matches!(self.log.get(keep), Some(Logged::EndCheckpoint(..))) {
            keep += 1;
        }
        if self.failed.is_none() && keep == self.log.len() {
            return Ok(RollbackReport { kept_blocks: self.blocks(), ..Default::default() });
        }

        self.log.truncate(keep);
        self.snapshots.retain(|s| s.log_len <= keep);
        let snapshot = self.snapshots.back().unwrap_or(&self.origin);
        let (from, restored_blocks, from_start) =
            (snapshot.log_len, snapshot.blocks, snapshot.log_len == 0);
        let fail = |reason: String| BuildError::Rollback(reason);
        self.frames.truncate(snapshot.frame_len).map_err(fail)?;
        self.epoch = snapshot.epoch.clone();
        self.contracts = snapshot.contracts.clone();
        self.failed = None;
        let restore = started.elapsed();

        let started = Instant::now();
        let (mut replayed_blocks, mut replayed_checkpoints) = (0, 0);
        for i in from..keep {
            let result = match self.log[i].clone() {
                Logged::Block(block) => {
                    replayed_blocks += 1;
                    self.block_request(&block).map(drop)
                }
                Logged::EndCheckpoint(node, end) => {
                    replayed_checkpoints += 1;
                    let result = self.end_checkpoint_request(&node, Some(&end)).map(drop);
                    if result.is_ok() {
                        self.take_snapshot(i + 1);
                    }
                    result
                }
            };
            if let Err(error) = result {
                return self.fail(error);
            }
        }
        Ok(RollbackReport {
            kept_blocks: self.blocks(),
            restored_blocks,
            from_start,
            replayed_blocks,
            replayed_checkpoints,
            restore,
            replay: started.elapsed(),
        })
    }

    /// The number of blocks the epoch had at each retained snapshot (not counting the epoch's
    /// start, which is always retained).
    pub fn snapshot_blocks(&self) -> Vec<usize> {
        self.snapshots.iter().map(|s| s.blocks).collect()
    }

    fn run_end_checkpoint(
        &mut self,
        node: &CheckpointHeader,
        index: usize,
        known: Option<&CheckpointEnd>,
    ) -> Result<(CheckpointReport, CheckpointEnd), Fallible> {
        let started = Instant::now();
        let end = match known {
            Some(end) => end.clone(),
            None => {
                let data =
                    self.epoch.open_checkpoint_data().map_err(|e| format!("blob data: {e:?}"))?;
                let opening = match &self.blob_opener {
                    Some(open) => open(&data)?,
                    None => aztec_kzg::open(&data.fields, &data)
                        .map_err(|e| format!("the blobs' KZG opening: {}", e.0))?,
                };
                CheckpointEnd {
                    blob_commitments: opening.commitments.iter().map(BlsPoint::from_g1).collect(),
                    blob_proof: BlsPoint::from_g1(&opening.proof),
                }
            }
        };
        let opening_time = started.elapsed();

        let started = Instant::now();
        self.epoch.end_checkpoint(&end, &InPlace).map_err(|e| format!("{e:?}"))?;
        let computed = self.epoch.checkpoint_headers().last().ok_or("no checkpoint header")?;
        if computed.blobs_hash != node.blobs_hash {
            return Err(Fallible::Error(BuildError::CheckpointHeader {
                index,
                differences: format!(
                    "the blobs' commitments hash to {:?}, the node's header holds {:?}",
                    computed.blobs_hash, node.blobs_hash
                ),
            }));
        }
        if computed != node {
            return Err(Fallible::Error(BuildError::CheckpointHeader {
                index,
                differences: checkpoint_header_diff(computed, node),
            }));
        }
        let end_time = started.elapsed();

        let started = Instant::now();
        let blobs = end.blob_commitments.len();
        self.frames.push(words_frame(&Step::CheckpointEnd(end.clone()))?)?;
        Ok((
            CheckpointReport {
                index,
                blobs,
                opening: opening_time,
                end: end_time,
                append: started.elapsed(),
                snapshot: Duration::ZERO,
            },
            end,
        ))
    }

    /// The epoch's input as of now, written to `out`: the frames so far, the epoch's end and the
    /// route's tail. The epoch's last block must have ended its checkpoint. The builder is not
    /// consumed: it finishes a copy of the epoch, and goes on from where it was.
    ///
    /// The route folds the transactions' TripleIPA openings, proves the fold and checks it, the
    /// stepper finishes, and the blobs' opening is checked as L1's precompile does.
    pub fn finish(&self, out: &Path) -> Result<FinishReport, BuildError> {
        self.check_usable()?;
        self.run_finish(out).map_err(BuildError::Finish)
    }

    fn run_finish(&self, out: &Path) -> Result<FinishReport, String> {
        let mut timings = Vec::new();
        let started = Instant::now();
        let epoch = self.epoch.clone();
        timings.push(("copy the epoch", started.elapsed()));

        let sink = FoldSink::default();
        let recorder = BatchedSlopeRecorder::new(InPlace);
        let started = Instant::now();
        let outcome = epoch
            .finish(&sink, &ArkworksPairing::new(), &recorder)
            .map_err(|e| format!("{e:?}"))?;
        let finishing = started.elapsed();
        let slopes: Vec<u64> = recorder.into_slopes().into_iter().flatten().collect();
        let fold = sink.take();
        let mut folding = Duration::ZERO;
        for (name, time) in &fold.timings {
            folding += *time;
            timings.push((name, *time));
        }
        timings.push(("the rest of the stepper's finish", finishing.saturating_sub(folding)));

        let started = Instant::now();
        let verified = aztec_kzg::verify(&outcome.output.blob_d, &outcome.output.blob_e)
            .map_err(|e| format!("the blobs' KZG check: {}", e.0))?;
        if !verified {
            return Err("the blobs' KZG opening does not verify: (D, E) fails the point \
                        evaluation check"
                .to_string());
        }
        timings.push(("the blobs' KZG check", started.elapsed()));

        let started = Instant::now();
        let slope_words = slopes.len() / 4;
        let tail = [Frame::Bytes(fold.proof), Frame::Words(slopes)];
        let end = words_frame(&Step::EpochEnd)?;
        fs::copy(&self.frames.path, out).map_err(|e| format!("{}: {e}", out.display()))?;
        let mut file = OpenOptions::new()
            .append(true)
            .open(out)
            .map_err(|e| format!("{}: {e}", out.display()))?;
        for frame in std::iter::once(&end).chain(&tail) {
            file.write_all(&frame_bytes(frame)).map_err(|e| format!("{}: {e}", out.display()))?;
        }
        let input_bytes = file.metadata().map_err(|e| e.to_string())?.len();
        timings.push(("write the input", started.elapsed()));

        if self.preflight {
            let started = Instant::now();
            let frames = FileFrames::read(out)?;
            let digest = aztec_epoch::run_frames(
                &mut frames.reader(),
                &self.route.route,
                &ArkworksPairing::new(),
                &InPlace,
            )
            .map_err(|e| format!("the program rejects the input: {e:?}"))?;
            if digest != outcome.digest {
                return Err(format!(
                    "the program's digest {} is not the builder's {}",
                    hex(&digest),
                    hex(&outcome.digest)
                ));
            }
            timings.push(("the program's own run", started.elapsed()));
        }
        Ok(FinishReport {
            digest: outcome.digest,
            output: outcome.output,
            input_bytes,
            slopes: slope_words,
            timings,
        })
    }

    /// The headers of the checkpoints ended so far.
    pub fn checkpoint_headers(&self) -> &[CheckpointHeader] {
        self.epoch.checkpoint_headers()
    }

    /// The number of blocks run so far.
    pub fn blocks(&self) -> usize {
        self.epoch.transition().headers.len()
    }

    /// Whether [`EpochBuilder::finish`] runs the epoch program's code over the file it wrote.
    pub fn set_preflight(&mut self, on: bool) {
        self.preflight = on;
    }

    /// The number of requests (blocks and checkpoint ends) the builder holds, which a rollback cuts
    /// and a log of the accepted requests follows.
    pub fn requests(&self) -> usize {
        self.log.len()
    }

    /// The bytes of the frame file so far.
    pub fn frame_bytes(&self) -> u64 {
        self.frames.len
    }

    /// The number of transactions in the blocks the builder holds.
    pub fn tx_count(&self) -> usize {
        self.log
            .iter()
            .map(|entry| match entry {
                Logged::Block(block) => block.txs.len(),
                Logged::EndCheckpoint(..) => 0,
            })
            .sum()
    }

    /// The number of proofs kept by hash.
    pub fn cached_proofs(&self) -> usize {
        self.prepared.len()
    }

    /// Applies one request of a log of them ([`Record`]) other than the start.
    pub fn apply(&mut self, record: Record) -> Result<Applied, BuildError> {
        match record {
            Record::Start(_) => Err(BuildError::Start("the epoch has started already".to_string())),
            Record::Block(block) => self.add_block(*block).map(Applied::Block),
            Record::EndCheckpoint(node) => self.end_checkpoint(*node).map(Applied::Checkpoint),
        }
    }
}

/// What [`EpochBuilder::apply`] did.
#[derive(Clone, Copy, Debug)]
pub enum Applied {
    Block(BlockReport),
    Checkpoint(CheckpointReport),
}

/// A failure inside a request: a reason the request names itself in, or a complete error.
enum Fallible {
    Reason(String),
    Error(BuildError),
}

impl Fallible {
    fn unwrap_or_else(self, name: impl FnOnce(String) -> BuildError) -> BuildError {
        match self {
            Fallible::Reason(reason) => name(reason),
            Fallible::Error(error) => error,
        }
    }
}

impl From<String> for Fallible {
    fn from(reason: String) -> Fallible {
        Fallible::Reason(reason)
    }
}

impl From<&str> for Fallible {
    fn from(reason: &str) -> Fallible {
        Fallible::Reason(reason.to_string())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The fields in which the computed block header differs from the node's, with both values.
fn header_diff(computed: &BlockHeader, node: &BlockHeader) -> String {
    const NAMES: [&str; 25] = [
        "last archive root",
        "last archive next index",
        "L1-to-L2 root",
        "L1-to-L2 next index",
        "note hash root",
        "note hash next index",
        "nullifier root",
        "nullifier next index",
        "public data root",
        "public data next index",
        "sponge blob hash",
        "tx effects tree root",
        "chain id",
        "version",
        "block number",
        "slot number",
        "timestamp",
        "coinbase",
        "fee recipient",
        "fee per DA gas",
        "fee per L2 gas",
        "total fees",
        "total mana used",
        // With aztec-epoch's `validated-class` (PLAN R4).
        "validated-class root",
        "validated-class next index",
    ];
    let (a, b) = (computed.fields(), node.fields());
    let _: [Fr; BLOCK_HEADER_LENGTH] = a;
    NAMES
        .iter()
        .zip(a.iter().zip(&b))
        .filter(|(_, (x, y))| x != y)
        .map(|(name, (x, y))| format!("{name} {x:?} (node: {y:?})"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The fields in which the computed checkpoint header differs from the node's, with both values.
pub fn checkpoint_header_diff(computed: &CheckpointHeader, node: &CheckpointHeader) -> String {
    let mut differences = Vec::new();
    let mut check = |name: &str, same: bool, computed: String, node: String| {
        if !same {
            differences.push(format!("{name}: computed {computed}, node {node}"));
        }
    };
    macro_rules! field {
        ($name:ident) => {
            check(
                stringify!($name),
                computed.$name == node.$name,
                format!("{:?}", computed.$name),
                format!("{:?}", node.$name),
            )
        };
    }
    field!(last_archive_root);
    field!(block_headers_hash);
    field!(blobs_hash);
    field!(inbox_rolling_hash);
    field!(epoch_out_hash);
    field!(slot_number);
    field!(timestamp);
    field!(coinbase);
    field!(fee_recipient);
    field!(gas_fees);
    field!(total_mana_used);
    field!(accumulated_fees);
    differences.join("; ")
}

/// The transaction's contract class log as the frames and the blob hold it: the fields its kernel's
/// log hash covers. A log the transaction carries in full (`CONTRACT_CLASS_LOG_SIZE_IN_FIELDS`
/// fields, zero-padded after its emitted length) is cut there.
fn emitted_class_log(tx: &TxInput, kernel: &[Fr]) -> Result<Option<Vec<Fr>>, String> {
    let Some(log) = tx.contract_class_log.as_ref().filter(|log| !log.is_empty()) else {
        return Ok(None);
    };
    let kernel = Kernel::new(tx.kind, kernel).map_err(|e| format!("a kernel output: {e:?}"))?;
    let halves: &[Half] = match tx.kind {
        TxKind::Private => &[Half::NonRevertible],
        TxKind::Public => &[Half::NonRevertible, Half::Revertible],
    };
    let emitted = halves
        .iter()
        .copied()
        .map(|half| kernel.contract_class_log(half).map_err(|e| format!("a kernel output: {e:?}")))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .next()
        .map(|hash| hash.length as usize)
        .ok_or("a contract class log for a transaction whose kernel emits none")?;
    if log.len() < emitted {
        return Err(format!(
            "a contract class log of {} fields, shorter than the {emitted} its kernel emits",
            log.len()
        ));
    }
    Ok(Some(log[..emitted].to_vec()))
}
