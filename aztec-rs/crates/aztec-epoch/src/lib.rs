//! The epoch programs: the work above the transactions' proofs for a range of checkpoints, in one
//! zkVM run.
//!
//! From the frames of an [`input`] and a [`Route`], an [`Epoch`] takes the epoch's blocks one at a
//! time ([`Epoch::block`]), each checkpoint's end ([`Epoch::end_checkpoint`]) and the epoch's end
//! ([`Epoch::finish`]). The zkVM programs drive it from their input's frames ([`run_frames`]); a
//! host drives it from blocks, with an [`state::Env`] that records what the programs replay. It:
//!
//! 1. reduces every transaction's proofs through the route ([`Route::reduce`]), which gives each
//!    transaction's kernel output as the tx base circuit outputs it: the hiding kernel's public
//!    inputs, the tx hash and the anchor block header's hash, and checks what is left of them
//!    after the last block ([`Route::finish`]). The route, in `aztec-epoch-chonk` (the
//!    `chonk-epoch` program), takes every transaction with its Chonk proof, which the program
//!    verifies itself, without a tx base, with the proofs' TripleIPA openings checked through
//!    their fold, and computes the two hashes, the tx hash as the node does (SHA-256,
//!    [`kernel::compute_tx_hash`]); this crate is the code above it;
//! 2. reads each kernel output ([`kernel`]);
//! 3. checks each block's chain id and version, and each kernel's chain id, version, VK tree root
//!    and protocol contracts hash, against the epoch's constants;
//! 4. ties each public transaction's simulation input to its kernel output ([`tie`]): the tx hash,
//!    gas settings, effective gas fees, fee payer, gas used by private, call requests, calldata,
//!    note hashes, nullifiers and L2-to-L1 messages; and its global variables, prover id and
//!    protocol contracts to the block's and the epoch's;
//! 5. runs the state transition ([`state`]): from the previous block's header, bound to the
//!    archive the epoch starts from, it
//!    - appends each block's L1-to-L2 messages to their tree and chains them into the inbox
//!      rolling hash ([`inbox`]), from the one before the epoch;
//!    - checks every transaction's anchor block, and its validity in its block as the tx base
//!      does: its expiration timestamp, its L2 gas limit, and zeros after each private log's
//!      length;
//!    - applies every transaction's tree changes, simulating the public ones on the trees, with
//!      every contract instance and class the contract DB gives checked: each instance derives its
//!      address and has the class its updates give, each class's id derives from its published
//!      payload. Every read is checked against the trees' start roots;
//!    - builds and hashes each block's header, with its tx effects tree ([`tx_effects`]) and a
//!      zero blob sponge hash, and appends it to the archive;
//!    - builds each checkpoint's blob data from its transactions' effects, each contract class
//!      log's fields checked against the log's hash in its kernel, and its out hash from the
//!      L2-to-L1 message hashes the effects hold ([`out_hash`]);
//! 6. opens each checkpoint's blobs ([`blobs`]): from its blob data and the hinted commitments and
//!    KZG proof, it folds the checkpoint into the two points `D` and `E` that L1's point-evaluation
//!    precompile checks, and computes the checkpoint header's `blobs_hash` from the commitments;
//! 7. builds each checkpoint's header ([`checkpoint`]), whose epoch out hash is the root of the
//!    epoch's tree of the checkpoints' out hashes up to it, and the output, and returns its
//!    Keccak-256 digest ([`output`]). The block and checkpoint headers hold no hint.
//!
//! **Which proofs it accepts.** The route compiles in the two VKs, private-only then public, that
//! it verifies proofs against (the hiding kernels'), not part of the input. [`run_frames`] takes
//! the route as an argument, separate from the input, and the zkVM program passes one with the
//! compiled-in VKs. A proof of any other circuit, or of the other kind, does not verify against
//! them, so the output holds no VK hash: the program's identity, which a verifier of its proofs
//! holds, pins the circuits. The kernels below them are pinned by the VK tree root, which every
//! kernel's constants must hold. The tx hashes are the node's (SHA-256): an epoch's node puts its
//! own tx hashes in the blobs and the AVM inputs.
//!
//! **What it assumes**, and L1 checks (see [`output`]): the epoch starts at the first
//! checkpoint of an L1 epoch, since the out hash's tree starts empty, and its
//! `previous_inbox_rolling_hash` is the one L1 stored for the checkpoint before it.
#![no_std]

extern crate alloc;
#[cfg(feature = "host")]
extern crate std;

pub mod blob_data;
pub mod blobs;
pub mod checkpoint;
#[cfg(feature = "host")]
pub mod fixture;
pub mod header;
pub mod inbox;
pub mod input;
pub mod kernel;
pub mod out_hash;
pub mod output;
#[cfg(feature = "host")]
pub mod snapshot;
pub mod state;
pub mod tie;
pub mod tx_effects;
pub mod unbalanced;

use alloc::vec::Vec;

use avm_guest::{GuestError, PublicSimulationInput, codec};
pub use aztec_chonk::VerifyError;
use aztec_chonk::group::KzgPairingCheck;
use aztec_core::constants::generated::{
    DOM_SEP__PROTOCOL_CONTRACTS, MAX_BLOCKS_PER_CHECKPOINT, MAX_CHECKPOINTS_PER_EPOCH,
    MAX_L1_TO_L2_MSGS_PER_BLOCK,
};
use aztec_core::trees::TreeError;
use aztec_core::types::ProtocolContracts;
use aztec_crypto::advice::Advisor;
use aztec_crypto::bls12_381::G1;
use aztec_crypto::{Fr, poseidon2};

use blobs::{Accumulator, Challenges, blobs_hash};
use checkpoint::CheckpointHeader;
use input::{
    BlockFrame, BlsPoint, CheckpointEnd, Constants, EpochFrame, FORMAT_VERSION, Frames, Hints,
    MISSING, Step, TOO_MANY_BLOCKS, TOO_MANY_CHECKPOINTS, TOO_MANY_L1_TO_L2_MESSAGES,
};
use kernel::{Kernel, TxKind};
use out_hash::EpochTree;
use output::{EpochOutput, Fee};
use state::{Env, Replayed, State, Transition, TxIn};

/// Why an epoch was rejected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EpochError {
    /// The input is malformed.
    Input(&'static str),
    /// A VK is malformed, or a proof does not verify.
    Proof(VerifyError),
    /// A value differs from the one it must equal.
    Mismatch(&'static str),
    /// A value of one part of a transaction (the second string) differs from the kernel's.
    MismatchIn(&'static str, &'static str),
    /// A public transaction's simulation input does not decode, or its simulation fails.
    Simulation(GuestError),
    /// A tree rejected an operation or its witness.
    Tree(TreeError),
}

impl From<TreeError> for EpochError {
    fn from(e: TreeError) -> EpochError {
        EpochError::Tree(e)
    }
}

impl From<VerifyError> for EpochError {
    fn from(e: VerifyError) -> EpochError {
        EpochError::Proof(e)
    }
}

impl From<GuestError> for EpochError {
    fn from(e: GuestError) -> EpochError {
        EpochError::Simulation(e)
    }
}

/// What a run of the program produced.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Outcome {
    pub output: EpochOutput,
    /// [`EpochOutput::digest`], which the zkVM programs commit.
    pub digest: [u8; 32],
    pub private_txs: usize,
    pub public_txs: usize,
    /// Poseidon2 permutations of the calldata and protocol contracts hashes.
    pub poseidon2_permutations: usize,
    pub transition: Transition,
    /// Each checkpoint's header.
    pub checkpoint_headers: Vec<CheckpointHeader>,
    /// Each checkpoint's blob challenges, and its `alpha`.
    pub blob_challenges: Vec<(Challenges, aztec_crypto::bls12_381::Scalar)>,
}

/// How a program verifies its epoch's transactions: the frames of their proofs in the input
/// ([`input`]), what each transaction's proofs reduce to as the transactions come, and the check
/// of what is left once they are all in. Nothing is committed before [`Route::finish`], so a proof
/// may be checked after its kernel output is used.
pub trait Route: Sized {
    /// The number of frames of a transaction's proofs.
    const TX_FRAMES: usize;
    /// A transaction's proof frames.
    type Tx<'a>;
    /// The route's frames after the transactions'.
    type Tail<'a>;
    /// What a transaction's proofs reduce to, which [`Route::finish`] checks.
    type Reduced: Clone;

    /// Reads a transaction's proof frames.
    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<Self::Tx<'a>, EpochError>;

    /// Reads the route's frames after the transactions'.
    fn read_tail<'a>(frames: &mut impl Frames<'a>) -> Result<Self::Tail<'a>, EpochError>;

    /// Reduces a transaction's proofs, against the route's VK of its kind ([`TxKind::vk_index`]),
    /// and returns its kernel output as the tx base circuit outputs it: the hiding kernel's public
    /// inputs, then the tx hash and the anchor block header's hash. It depends on nothing but the
    /// transaction.
    fn reduce<A: Advisor>(
        &self,
        tx: &Self::Tx<'_>,
        kind: TxKind,
        advisor: &A,
    ) -> Result<(Vec<Fr>, Self::Reduced), EpochError>;

    /// Checks what every transaction's proofs reduced to, in order, with `tail`.
    fn finish<A: Advisor>(
        &self,
        reduced: Vec<Self::Reduced>,
        tail: &Self::Tail<'_>,
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<(), EpochError>;
}

/// A transaction as a block takes it: its kernel output and what its proofs reduced to
/// ([`Route::reduce`]), its contract class log hint, and, for a public one, its simulation input.
pub struct TxStep<'a, R: Route> {
    pub kernel: Vec<Fr>,
    pub reduced: R::Reduced,
    /// The fields of the transaction's contract class log, if it has one.
    pub class_log: Option<Vec<Fr>>,
    pub simulation: Option<PublicSimulationInput<'a>>,
}

/// An epoch, taken block by block.
pub struct Epoch<'r, R: Route> {
    route: &'r R,
    constants: Constants,
    hints: Hints,
    state: State,
    reduced: Vec<R::Reduced>,
    counts: Counts,
    protocol_contracts: Option<ProtocolContracts>,
    opening: Accumulator,
    out_hashes: EpochTree,
    checkpoint_headers: Vec<CheckpointHeader>,
    blob_challenges: Vec<(Challenges, aztec_crypto::bls12_381::Scalar)>,
    /// The index among the epoch's blocks of the open checkpoint's first.
    checkpoint_first_block: usize,
}

impl<R: Route> Clone for Epoch<'_, R> {
    fn clone(&self) -> Self {
        Epoch {
            route: self.route,
            constants: self.constants.clone(),
            hints: self.hints.clone(),
            state: self.state.clone(),
            reduced: self.reduced.clone(),
            counts: self.counts.clone(),
            protocol_contracts: self.protocol_contracts.clone(),
            opening: self.opening.clone(),
            out_hashes: self.out_hashes.clone(),
            checkpoint_headers: self.checkpoint_headers.clone(),
            blob_challenges: self.blob_challenges.clone(),
            checkpoint_first_block: self.checkpoint_first_block,
        }
    }
}

impl<'r, R: Route> Epoch<'r, R> {
    /// The epoch that starts as `frame` says, whose previous block header `env`'s witness binds to
    /// the archive.
    pub fn start<E: Env>(
        route: &'r R,
        frame: &EpochFrame,
        env: &mut E,
    ) -> Result<Epoch<'r, R>, EpochError> {
        if frame.format_version != FORMAT_VERSION {
            return Err(EpochError::Input("unsupported format version"));
        }
        Ok(Epoch {
            route,
            constants: frame.constants.clone(),
            hints: frame.hints.clone(),
            state: State::start(&frame.previous_block, &frame.hints, env)?,
            reduced: Vec::new(),
            counts: Counts::default(),
            protocol_contracts: None,
            opening: Accumulator::default(),
            out_hashes: EpochTree::default(),
            checkpoint_headers: Vec::new(),
            blob_challenges: Vec::new(),
            checkpoint_first_block: 0,
        })
    }

    /// What the epoch's transition has computed so far.
    pub fn transition(&self) -> &Transition {
        self.state.transition()
    }

    /// The headers of the checkpoints ended so far.
    pub fn checkpoint_headers(&self) -> &[CheckpointHeader] {
        &self.checkpoint_headers
    }

    /// The blob data the open checkpoint would end with ([`Epoch::end_checkpoint`] builds the same),
    /// leaving the checkpoint open: what its blobs' commitments and proof are made of.
    pub fn open_checkpoint_data(&self) -> Result<blobs::CheckpointData, EpochError> {
        self.state.open_checkpoint_data()
    }

    /// Runs the next block of the open checkpoint, or of a new one: checks its transactions
    /// against the epoch's constants and ties each public one to its kernel, then runs the
    /// block's transition.
    pub fn block<E: Env, A: Advisor>(
        &mut self,
        block: &BlockFrame,
        txs: Vec<TxStep<'_, R>>,
        env: &mut E,
        advisor: &A,
    ) -> Result<(), EpochError> {
        if txs.len() != block.txs.len() {
            return Err(EpochError::Input("the block's transactions and its frames' differ"));
        }
        if block.l1_to_l2_messages.len() > MAX_L1_TO_L2_MSGS_PER_BLOCK as usize {
            return Err(TOO_MANY_L1_TO_L2_MESSAGES);
        }
        let blocks_in_checkpoint = self.state.blocks() - self.checkpoint_first_block;
        if blocks_in_checkpoint == 0 {
            if self.checkpoint_headers.len() >= MAX_CHECKPOINTS_PER_EPOCH as usize {
                return Err(TOO_MANY_CHECKPOINTS);
            }
        } else if blocks_in_checkpoint >= MAX_BLOCKS_PER_CHECKPOINT as usize {
            return Err(TOO_MANY_BLOCKS);
        }
        let constants = &self.constants;
        let gv = &block.global_variables;
        if gv.chain_id != constants.chain_id || gv.version != constants.version {
            return Err(EpochError::Mismatch("a block's chain id or version"));
        }

        let mut kernels = Vec::with_capacity(txs.len());
        let mut class_logs = Vec::with_capacity(txs.len());
        let mut simulations = Vec::with_capacity(txs.len());
        for tx in txs {
            self.reduced.push(tx.reduced);
            kernels.push(tx.kernel);
            class_logs.push(tx.class_log);
            simulations.push(tx.simulation);
        }
        let mut transition_txs = Vec::with_capacity(kernels.len());
        for (((kind, output), class_log), simulation) in
            block.txs.iter().zip(&kernels).zip(&class_logs).zip(simulations)
        {
            let kernel = Kernel::new(*kind, output)?;
            if kernel.chain_id() != constants.chain_id || kernel.version() != constants.version {
                return Err(EpochError::Mismatch("a transaction's chain id or version"));
            }
            if kernel.vk_tree_root() != constants.vk_tree_root {
                return Err(EpochError::Mismatch("a transaction's VK tree root"));
            }
            if kernel.protocol_contracts_hash() != constants.protocol_contracts_hash {
                return Err(EpochError::Mismatch("a transaction's protocol contracts hash"));
            }
            let class_log = class_log.as_deref();
            let Some(sim) = simulation else {
                self.counts.private += 1;
                transition_txs.push(TxIn { kernel, class_log, simulation: None });
                continue;
            };
            self.counts.poseidon2 += tie::check(&kernel, &gv.gas_fees, &sim.tx)?;
            if sim.global_variables != block.global_variables {
                return Err(EpochError::Mismatch("a simulation's global variables"));
            }
            let config = &sim.config;
            if config.prover_id != constants.prover_id
                || config.skip_fee_enforcement
                || config.collect_public_inputs
            {
                return Err(EpochError::Mismatch("a simulation's configuration"));
            }
            if self.protocol_contracts.as_ref() != Some(&sim.protocol_contracts) {
                self.counts.poseidon2 += check_protocol_contracts(
                    &sim.protocol_contracts,
                    constants.protocol_contracts_hash,
                )?;
                self.protocol_contracts = Some(sim.protocol_contracts.clone());
            }
            self.counts.public += 1;
            transition_txs.push(TxIn { kernel, class_log, simulation: Some(sim) });
        }
        self.state.block(block, &transition_txs, env, advisor)
    }

    /// Ends the open checkpoint: opens its blobs with `end`'s hints, and builds its header.
    pub fn end_checkpoint<A: Advisor>(
        &mut self,
        end: &CheckpointEnd,
        advisor: &A,
    ) -> Result<(), EpochError> {
        self.state.end_checkpoint()?;
        let transition = self.state.transition();
        let k = transition.blobs.len() - 1;
        let data = &transition.blobs[k];
        let commitments = end
            .blob_commitments
            .iter()
            .map(BlsPoint::to_g1)
            .collect::<Option<Vec<G1>>>()
            .ok_or(EpochError::Input("a blob commitment is not a point of the curve"))?;
        let proof = end
            .blob_proof
            .to_g1()
            .ok_or(EpochError::Input("a blob proof is not a point of the curve"))?;
        let challenges = Challenges::new(data, &commitments, advisor)?;
        let alpha = self.opening.fold(&challenges, &commitments, &proof);
        let blocks = self.checkpoint_first_block..transition.headers.len();
        self.checkpoint_first_block = blocks.end;
        self.checkpoint_headers.push(CheckpointHeader::new(
            transition.headers.get(blocks.clone()).unwrap_or_default(),
            transition.header_hashes.get(blocks).unwrap_or_default(),
            blobs_hash(&commitments),
            transition.inbox_rolling_hashes[k],
            self.out_hashes
                .append(transition.checkpoint_out_hashes[k])
                .ok_or(TOO_MANY_CHECKPOINTS)?,
        )?);
        self.blob_challenges.push((challenges, alpha));
        Ok(())
    }

    /// Ends the epoch, which every checkpoint must have ended: checks what its transactions'
    /// proofs reduced to with `tail`, and returns what the epoch produced.
    pub fn finish<A: Advisor>(
        self,
        tail: &R::Tail<'_>,
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<Outcome, EpochError> {
        if self.state.blocks() != self.checkpoint_first_block {
            return Err(EpochError::Input("blocks without their checkpoint's end"));
        }
        self.route.finish(self.reduced, tail, pairing, advisor)?;
        let last = self
            .checkpoint_headers
            .last()
            .ok_or(EpochError::Input("an epoch without checkpoints"))?;
        let (blob_d, blob_e) = self.opening.finish(advisor);
        let transition = self.state.finish()?;
        let output = EpochOutput {
            constants: self.constants,
            previous_archive_root: self.hints.previous_archive_root,
            new_archive_root: transition.new_archive_root,
            checkpoint_header_hashes: self
                .checkpoint_headers
                .iter()
                .map(CheckpointHeader::hash)
                .collect(),
            fees: self
                .checkpoint_headers
                .iter()
                .map(|h| Fee { coinbase: h.coinbase, amount: h.accumulated_fees })
                .collect(),
            out_hash: last.epoch_out_hash,
            previous_inbox_rolling_hash: self.hints.previous_inbox_rolling_hash,
            end_inbox_rolling_hash: last.inbox_rolling_hash,
            blob_d,
            blob_e,
        };
        Ok(Outcome {
            digest: output.digest(),
            output,
            private_txs: self.counts.private,
            public_txs: self.counts.public,
            poseidon2_permutations: self.counts.poseidon2,
            transition,
            checkpoint_headers: self.checkpoint_headers,
            blob_challenges: self.blob_challenges,
        })
    }
}

#[derive(Clone, Default)]
struct Counts {
    private: usize,
    public: usize,
    poseidon2: usize,
}

/// Checks the AVM's protocol contracts against the epoch's hash (`ProtocolContracts::hash`) and
/// returns the number of permutations the hash took.
fn check_protocol_contracts(contracts: &ProtocolContracts, hash: Fr) -> Result<usize, EpochError> {
    let addresses = contracts.derived_addresses.as_slice();
    let mut sponge = poseidon2::Sponge::new(1 + addresses.len());
    sponge.absorb(Fr::from_u128(DOM_SEP__PROTOCOL_CONTRACTS));
    addresses.iter().for_each(|a| sponge.absorb(*a));
    if sponge.squeeze() != hash {
        return Err(EpochError::Mismatch("a simulation's protocol contracts"));
    }
    Ok(tie::permutations(1 + addresses.len()))
}

/// The frames of a block's transactions, each with its proofs reduced ([`Route::reduce`]).
fn read_txs<'a, R: Route, A: Advisor>(
    frames: &mut impl Frames<'a>,
    route: &R,
    block: &BlockFrame,
    advisor: &A,
) -> Result<Vec<TxStep<'a, R>>, EpochError> {
    let mut txs = Vec::with_capacity(block.txs.len());
    for kind in &block.txs {
        let proof = R::read_tx(frames)?;
        let class_log: Vec<Fr> = codec::decode(frames.words().ok_or(MISSING)?)
            .map_err(|_| EpochError::Input("a contract class log hint does not decode"))?;
        let simulation = match kind {
            TxKind::Private => None,
            TxKind::Public => Some(avm_guest::decode_input(frames.words().ok_or(MISSING)?)?),
        };
        let (kernel, reduced) = route.reduce(&proof, *kind, advisor)?;
        txs.push(TxStep {
            kernel,
            reduced,
            class_log: (!class_log.is_empty()).then_some(class_log),
            simulation,
        });
    }
    Ok(txs)
}

/// Runs the epoch program on the input of `frames`, verifying its proofs through `route`: in the
/// zkVM programs, one with the VKs they compile in. Each step of the input is run as it is read.
pub fn run_frames_outcome<'a, R: Route, A: Advisor>(
    frames: &mut impl Frames<'a>,
    route: &R,
    pairing: &dyn KzgPairingCheck,
    advisor: &A,
) -> Result<Outcome, EpochError> {
    let frame: EpochFrame = codec::decode(frames.words().ok_or(MISSING)?)
        .map_err(|_| EpochError::Input("the epoch frame does not decode"))?;
    let mut env = Replayed::new(frames.words().ok_or(MISSING)?);
    let mut epoch = Epoch::start(route, &frame, &mut env)?;
    finished(&env)?;
    loop {
        let step: Step = codec::decode(frames.words().ok_or(MISSING)?)
            .map_err(|_| EpochError::Input("a step does not decode"))?;
        match step {
            Step::Block(block) => {
                let txs = read_txs(frames, route, &block, advisor)?;
                env.begin(frames.words().ok_or(MISSING)?);
                epoch.block(&block, txs, &mut env, advisor)?;
                finished(&env)?;
            }
            Step::CheckpointEnd(end) => epoch.end_checkpoint(&end, advisor)?,
            Step::EpochEnd => break,
        }
    }
    let tail = R::read_tail(frames)?;
    epoch.finish(&tail, pairing, advisor)
}

/// [`run_frames_outcome`], returning the digest.
pub fn run_frames<'a, R: Route, A: Advisor>(
    frames: &mut impl Frames<'a>,
    route: &R,
    pairing: &dyn KzgPairingCheck,
    advisor: &A,
) -> Result<[u8; 32], EpochError> {
    Ok(run_frames_outcome(frames, route, pairing, advisor)?.digest)
}

fn finished(env: &Replayed<'_>) -> Result<(), EpochError> {
    if !env.is_finished() {
        return Err(EpochError::Input("the trees' witness has items left over"));
    }
    Ok(())
}

impl TxKind {
    /// The index of the kind's VK in a route's two: private-only, then public.
    pub fn vk_index(self) -> usize {
        self as usize
    }
}

#[cfg(test)]
mod tests {
    use aztec_core::types::GlobalVariables;
    use aztec_crypto::advice::InPlace;

    use super::*;
    use crate::input::BlockFrame;
    use crate::state::tests::{PREVIOUS, Recorder, world};

    /// A pairing check that is never asked.
    struct NoPairing;

    impl KzgPairingCheck for NoPairing {
        fn check(&self, _: &aztec_crypto::G1, _: &aztec_crypto::G1) -> bool {
            false
        }
    }

    /// A route without transactions.
    struct NoTxs;

    impl Route for NoTxs {
        const TX_FRAMES: usize = 0;
        type Tx<'a> = ();
        type Tail<'a> = ();
        type Reduced = ();

        fn read_tx<'a>(_: &mut impl Frames<'a>) -> Result<(), EpochError> {
            Ok(())
        }

        fn read_tail<'a>(_: &mut impl Frames<'a>) -> Result<(), EpochError> {
            Ok(())
        }

        fn reduce<A: Advisor>(
            &self,
            _: &(),
            _: TxKind,
            _: &A,
        ) -> Result<(Vec<Fr>, ()), EpochError> {
            Err(EpochError::Input("no transactions"))
        }

        fn finish<A: Advisor>(
            &self,
            _: Vec<()>,
            _: &(),
            _: &dyn KzgPairingCheck,
            _: &A,
        ) -> Result<(), EpochError> {
            Ok(())
        }
    }

    /// An epoch of blocks without transactions, from a small world: runs `blocks` blocks of
    /// checkpoints, each of the number of blocks it is given and ended, the first block of each
    /// with `messages` L1-to-L2 messages.
    fn run_blocks(checkpoints: &[usize], messages: usize) -> Result<usize, EpochError> {
        let (start, header) = world(0);
        let frame = EpochFrame {
            format_version: FORMAT_VERSION,
            constants: Constants::default(),
            hints: header.hints.clone(),
            previous_block: header.previous_block.clone(),
        };
        let mut env = Recorder { stream: Vec::new(), start };
        let route = NoTxs;
        let mut epoch = Epoch::start(&route, &frame, &mut env)?;
        let gv = header.checkpoints[0].blocks[0].global_variables.clone();
        let end = CheckpointEnd {
            blob_commitments: alloc::vec![BlsPoint::from_g1(&G1::GENERATOR)],
            blob_proof: BlsPoint::from_g1(&G1::GENERATOR),
        };
        let mut number = PREVIOUS;
        let mut ended = 0;
        for blocks in checkpoints {
            for i in 0..*blocks {
                number += 1;
                let block = BlockFrame {
                    global_variables: GlobalVariables { block_number: number, ..gv.clone() },
                    l1_to_l2_messages: if i == 0 {
                        alloc::vec![Fr::ONE; messages]
                    } else {
                        Vec::new()
                    },
                    txs: Vec::new(),
                };
                epoch.block(&block, Vec::new(), &mut env, &InPlace)?;
            }
            epoch.end_checkpoint(&end, &InPlace)?;
            ended += 1;
        }
        Ok(ended)
    }

    /// An epoch has at most `MAX_CHECKPOINTS_PER_EPOCH` (32) checkpoints, the leaves of its out
    /// hash tree: 32 run, and the first block of a 33rd is rejected.
    #[test]
    fn an_epoch_of_more_than_32_checkpoints_is_rejected() {
        assert_eq!(run_blocks(&[1; 32], 0), Ok(32));
        assert_eq!(run_blocks(&[1; 33], 0), Err(TOO_MANY_CHECKPOINTS));
    }

    /// A checkpoint has at most `MAX_BLOCKS_PER_CHECKPOINT` (72) blocks, as the checkpoint root
    /// allows.
    #[test]
    fn a_checkpoint_of_more_than_72_blocks_is_rejected() {
        assert_eq!(run_blocks(&[72], 0), Ok(1));
        assert_eq!(run_blocks(&[73], 0), Err(TOO_MANY_BLOCKS));
    }

    /// A block appends at most `MAX_L1_TO_L2_MSGS_PER_BLOCK` (256) L1-to-L2 messages, as the block
    /// root's message bundle holds.
    #[test]
    fn a_block_of_more_than_256_l1_to_l2_messages_is_rejected() {
        assert_eq!(run_blocks(&[1], 256), Ok(1));
        assert_eq!(run_blocks(&[1], 257), Err(TOO_MANY_L1_TO_L2_MESSAGES));
    }

    /// An epoch needs a checkpoint.
    #[test]
    fn an_epoch_without_checkpoints_is_rejected() {
        let (start, header) = world(0);
        let frame = EpochFrame {
            format_version: FORMAT_VERSION,
            constants: Constants::default(),
            hints: header.hints.clone(),
            previous_block: header.previous_block.clone(),
        };
        let mut env = Recorder { stream: Vec::new(), start };
        let route = NoTxs;
        let epoch = Epoch::start(&route, &frame, &mut env).expect("starts");
        assert_eq!(
            epoch.finish(&(), &NoPairing, &InPlace).err(),
            Some(EpochError::Input("an epoch without checkpoints"))
        );
    }
}
