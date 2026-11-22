//! The epoch programs: the work above the transactions' proofs for a range of checkpoints, in one
//! zkVM run.
//!
//! From an [`input::EpochInput`] and a [`Route`] it:
//!
//! 1. verifies every transaction's proofs through the route ([`Route::verify`]), which gives each
//!    transaction's kernel output as the tx base circuit outputs it: the hiding kernel's public
//!    inputs, the tx hash and the anchor block header's hash. Each route is a program of its own,
//!    and this crate is the code they share:
//!    - `avm-sim-epoch-honk`, the `honk-epoch` programs: every transaction comes with its tx base
//!      proof (`noir/crates/tx_base_{private,public}`, a Keccak UltraHonk rollup proof, made
//!      outside the program), whose public inputs are its kernel output; the IPA claims of the tx
//!      base proofs are checked through their fold;
//!    - `avm-sim-epoch-chonk`, the `chonk-epoch` program: every transaction comes with its Chonk
//!      proof, which the program verifies itself, without a tx base, with the proofs' TripleIPA
//!      openings checked through their fold, and it computes the two hashes, the tx hash as the
//!      node does (SHA-256, [`kernel::compute_tx_hash`]);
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
//! **Which proofs it accepts.** Each route compiles in the two VKs, private-only then public, that
//! it verifies proofs against (the tx bases' or the hiding kernels'), not part of the input.
//! [`run`] takes the route as an argument, separate from the input, and the zkVM programs pass one
//! with the compiled-in VKs. A proof of any other circuit, or of the other kind, does not verify
//! against them, so the output holds no VK hash: the program's identity, which a verifier of its
//! proofs holds, pins the circuits. The kernels below them are pinned by the VK tree root, which
//! every kernel's constants must hold. The routes' tx hashes differ: the tx bases' are Poseidon2,
//! chonk-epoch's the node's (SHA-256). An epoch's node puts its own tx hashes in the blobs and the
//! AVM inputs, so it is one route's or the other's.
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
#[cfg(feature = "host")]
pub mod l1_fixture;
pub mod out_hash;
pub mod output;
#[cfg(feature = "host")]
pub mod snapshot;
pub mod state;
pub mod tie;
pub mod tx_effects;
pub mod unbalanced;

use alloc::vec::Vec;

pub use avm_sim_chonk::VerifyError;
use avm_sim_chonk::group::KzgPairingCheck;
use avm_sim_core::constants::generated::DOM_SEP__PROTOCOL_CONTRACTS;
use avm_sim_core::trees::TreeError;
use avm_sim_core::types::ProtocolContracts;
use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::bls12_381::G1;
use avm_sim_crypto::{Fr, poseidon2};
use avm_sim_guest::GuestError;

use blobs::{Accumulator, Challenges, blobs_hash};
use checkpoint::CheckpointHeader;
use input::{BlsPoint, EpochInput, Frames};
use kernel::{Kernel, TxKind};
use out_hash::EpochTree;
use output::{EpochOutput, Fee};
use state::{Replayed, Transition, TxIn};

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
    pub blob_challenges: Vec<(Challenges, avm_sim_crypto::bls12_381::Scalar)>,
}

/// How a program verifies its epoch's transactions: the frames of their proofs in the input
/// ([`input`]), and the kernel outputs that verifying them gives.
pub trait Route: Sized {
    /// A transaction's proof frames.
    type Tx<'a>;
    /// The route's frames after the transactions'.
    type Tail<'a>;

    /// Reads a transaction's proof frames.
    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<Self::Tx<'a>, EpochError>;

    /// Reads the route's frames after the transactions'.
    fn read_tail<'a>(frames: &mut impl Frames<'a>) -> Result<Self::Tail<'a>, EpochError>;

    /// Verifies every transaction's proofs, each against the route's VK of its kind
    /// ([`TxKind::vk_index`]), and returns each one's kernel output, in order, as the tx base
    /// circuit outputs it: the hiding kernel's public inputs, then the tx hash and the anchor
    /// block header's hash.
    fn verify<A: Advisor>(
        &self,
        input: &EpochInput<'_, Self>,
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<Vec<Vec<Fr>>, EpochError>;
}

/// Runs the epoch program on `input`, verifying its proofs through `route`: in the zkVM programs,
/// one with the VKs they compile in.
pub fn run<R: Route, A: Advisor>(
    input: &EpochInput<'_, R>,
    route: &R,
    pairing: &dyn KzgPairingCheck,
    advisor: &A,
) -> Result<Outcome, EpochError> {
    let header = &input.header;
    let constants = &header.constants;
    let kinds: Vec<_> = header.txs().collect();
    if kinds.len() != input.txs.len() {
        return Err(EpochError::Input("the header's transactions and the input's differ"));
    }

    let outputs = route.verify(input, pairing, advisor)?;
    if outputs.len() != kinds.len() {
        return Err(EpochError::Input("a kernel output per transaction"));
    }

    for block in header.blocks() {
        let gv = &block.global_variables;
        if gv.chain_id != constants.chain_id || gv.version != constants.version {
            return Err(EpochError::Mismatch("a block's chain id or version"));
        }
    }

    let mut counts = Counts::default();
    let mut protocol_contracts: Option<ProtocolContracts> = None;
    let mut transition_txs = Vec::with_capacity(kinds.len());
    for (((block, kind), tx), output) in kinds.iter().zip(&input.txs).zip(&outputs) {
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
        let Some(words) = tx.simulation else {
            counts.private += 1;
            transition_txs.push(TxIn { kernel, simulation: None });
            continue;
        };
        let sim = avm_sim_guest::decode_input(words)?;
        counts.poseidon2 += tie::check(&kernel, &block.global_variables.gas_fees, &sim.tx)?;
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
        if protocol_contracts.as_ref() != Some(&sim.protocol_contracts) {
            counts.poseidon2 += check_protocol_contracts(
                &sim.protocol_contracts,
                constants.protocol_contracts_hash,
            )?;
            protocol_contracts = Some(sim.protocol_contracts.clone());
        }
        counts.public += 1;
        transition_txs.push(TxIn { kernel, simulation: Some(sim) });
    }

    let mut env = Replayed::new(input.witness);
    let transition = state::run(header, &transition_txs, &mut env, advisor)?;
    if !env.is_finished() {
        return Err(EpochError::Input("the trees' witness has items left over"));
    }

    let mut opening = Accumulator::default();
    let mut out_hashes = EpochTree::default();
    let mut checkpoint_headers = Vec::with_capacity(header.checkpoints.len());
    let mut blob_challenges = Vec::with_capacity(header.checkpoints.len());
    let mut first_block = 0;
    let checkpoints = header
        .checkpoints
        .iter()
        .zip(&transition.blobs)
        .zip(&transition.checkpoint_out_hashes)
        .zip(&transition.inbox_rolling_hashes);
    for (((checkpoint, data), out_hash), inbox_rolling_hash) in checkpoints {
        let commitments = checkpoint
            .blob_commitments
            .iter()
            .map(BlsPoint::to_g1)
            .collect::<Option<Vec<G1>>>()
            .ok_or(EpochError::Input("a blob commitment is not a point of the curve"))?;
        let proof = checkpoint
            .blob_proof
            .to_g1()
            .ok_or(EpochError::Input("a blob proof is not a point of the curve"))?;
        let challenges = Challenges::new(data, &commitments, advisor)?;
        let alpha = opening.fold(&challenges, &commitments, &proof);
        let blocks = first_block..first_block + checkpoint.blocks.len();
        first_block = blocks.end;
        checkpoint_headers.push(CheckpointHeader::new(
            transition.headers.get(blocks.clone()).unwrap_or_default(),
            transition.header_hashes.get(blocks).unwrap_or_default(),
            blobs_hash(&commitments),
            *inbox_rolling_hash,
            out_hashes.append(*out_hash).ok_or(input::TOO_MANY_CHECKPOINTS)?,
        )?);
        blob_challenges.push((challenges, alpha));
    }
    let last =
        checkpoint_headers.last().ok_or(EpochError::Input("an epoch without checkpoints"))?;
    let (blob_d, blob_e) = opening.finish(advisor);

    let output = EpochOutput {
        constants: header.constants.clone(),
        previous_archive_root: header.hints.previous_archive_root,
        new_archive_root: transition.new_archive_root,
        checkpoint_header_hashes: checkpoint_headers.iter().map(CheckpointHeader::hash).collect(),
        fees: checkpoint_headers
            .iter()
            .map(|h| Fee { coinbase: h.coinbase, amount: h.accumulated_fees })
            .collect(),
        out_hash: last.epoch_out_hash,
        previous_inbox_rolling_hash: header.hints.previous_inbox_rolling_hash,
        end_inbox_rolling_hash: last.inbox_rolling_hash,
        blob_d,
        blob_e,
    };
    Ok(Outcome {
        digest: output.digest(),
        output,
        private_txs: counts.private,
        public_txs: counts.public,
        poseidon2_permutations: counts.poseidon2,
        transition,
        checkpoint_headers,
        blob_challenges,
    })
}

#[derive(Default)]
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

/// [`run`] on an input read from `frames`, returning the digest.
pub fn run_frames<'a, R: Route, A: Advisor>(
    frames: &mut impl Frames<'a>,
    route: &R,
    pairing: &dyn KzgPairingCheck,
    advisor: &A,
) -> Result<[u8; 32], EpochError> {
    Ok(run(&EpochInput::<R>::read(frames)?, route, pairing, advisor)?.digest)
}

impl TxKind {
    /// The index of the kind's VK in a route's two: private-only, then public.
    pub fn vk_index(self) -> usize {
        self as usize
    }
}
