//! The epoch program: the work above the tx bases for a range of checkpoints, in one zkVM run.
//!
//! From an [`input::EpochInput`] and the two tx base VKs it:
//!
//! 1. verifies every transaction's tx base proof (`noir/crates/tx_base_{private,public}`, Keccak
//!    UltraHonk rollup proofs) against the tx base VK of its kind, with one pairing check for all
//!    ([`avm_sim_honk::batch::verify_with_vks`]), and their IPA claims through their fold
//!    ([`avm_sim_ipa::verify_folded`]), whose IPA proof and the slopes of whose SRS MSM the input
//!    carries;
//! 2. reads each kernel output from its verified public inputs ([`kernel`]);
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
//! **Which tx bases it accepts.** The two tx base VKs are compiled in ([`TX_BASE_VKS`]), not part
//! of the input. [`run`] takes them as an argument, separate from the input, and the zkVM programs
//! pass the compiled-in ones, parsed and hashed at run time ([`tx_base_vks`]). A proof of any other
//! circuit, or of the tx base of the other kind, does not verify against them, so the output holds
//! no VK hash: the program's identity, which a verifier of its proofs holds, pins the tx bases.
//! The kernels the tx bases verify are pinned by the VK tree root, which every kernel's constants
//! must hold.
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

use avm_sim_chonk::group::KzgPairingCheck;
use avm_sim_core::constants::generated::DOM_SEP__PROTOCOL_CONTRACTS;
use avm_sim_core::trees::TreeError;
use avm_sim_core::types::ProtocolContracts;
use avm_sim_crypto::advice::{Advisor, SlopeTape};
use avm_sim_crypto::bls12_381::G1;
use avm_sim_crypto::{Fr, poseidon2};
use avm_sim_guest::GuestError;
use avm_sim_honk::{HonkVk, Reduced, VerifyError};
use avm_sim_ipa::Claim;

use blobs::{Accumulator, Challenges, blobs_hash};
use checkpoint::CheckpointHeader;
use input::{BlsPoint, EpochInput};
use kernel::{Kernel, TxKind};
use out_hash::EpochTree;
use output::{EpochOutput, Fee};
use state::{Replayed, Transition, TxIn};

/// The tx base VKs, private then public, as bb writes them: every transaction's tx base proof is
/// verified against the one of its kind. `scripts/gen_tx_base_vks.sh` copies them from the epoch
/// fixture's.
pub const TX_BASE_VKS: [&[u8]; 2] =
    [include_bytes!("../vks/private"), include_bytes!("../vks/public")];

/// Why an epoch was rejected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EpochError {
    /// The input is malformed.
    Input(&'static str),
    /// A tx base VK is malformed, or a proof does not verify.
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

/// [`TX_BASE_VKS`], parsed and hashed.
pub fn tx_base_vks() -> Result<[HonkVk; 2], EpochError> {
    Ok([HonkVk::from_bytes(TX_BASE_VKS[0])?, HonkVk::from_bytes(TX_BASE_VKS[1])?])
}

/// Runs the epoch program on `input`, with `vks` the private and the public tx base VKs: the
/// compiled-in ones ([`tx_base_vks`]) in the zkVM programs.
pub fn run<A: Advisor>(
    input: &EpochInput<'_>,
    vks: &[HonkVk; 2],
    pairing: &dyn KzgPairingCheck,
    advisor: &A,
) -> Result<Outcome, EpochError> {
    let header = &input.header;
    let constants = &header.constants;
    let kinds: Vec<_> = header.txs().collect();
    if kinds.len() != input.txs.len() {
        return Err(EpochError::Input("the header's transactions and the input's differ"));
    }

    let proofs: Vec<_> = kinds
        .iter()
        .zip(&input.txs)
        .map(|((_, kind), tx)| (kind.vk_index(), tx.public_inputs, tx.proof))
        .collect();
    let reduced = avm_sim_honk::batch::verify_with_vks(vks, &proofs, pairing, advisor)?;
    check_ipa_claims(&reduced, input.ipa_proof, input.ipa_slopes, advisor)?;

    for block in header.blocks() {
        let gv = &block.global_variables;
        if gv.chain_id != constants.chain_id || gv.version != constants.version {
            return Err(EpochError::Mismatch("a block's chain id or version"));
        }
    }

    let mut counts = Counts::default();
    let mut protocol_contracts: Option<ProtocolContracts> = None;
    let mut transition_txs = Vec::with_capacity(kinds.len());
    for (((block, kind), tx), reduced) in kinds.iter().zip(&input.txs).zip(&reduced) {
        let kernel = Kernel::new(*kind, &reduced.public_inputs)?;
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

/// Checks the tx base proofs' IPA claims through their fold ([`avm_sim_ipa::verify_folded`]), with
/// `proof` the folded claim's IPA proof ([`avm_sim_ipa::decode_proof`]) and `slopes` its SRS MSM's
/// ([`SlopeTape`]), if any; without proofs, `proof` must be empty.
fn check_ipa_claims<A: Advisor>(
    reduced: &[Reduced],
    proof: &[u8],
    slopes: &[[u64; 4]],
    advisor: &A,
) -> Result<(), EpochError> {
    if reduced.is_empty() {
        return match proof {
            [] => Ok(()),
            _ => Err(EpochError::Input("an IPA proof without IPA claims")),
        };
    }
    let proofs = reduced
        .iter()
        .map(|r| r.ipa_proof.iter().map(avm_sim_honk::codec::fr).collect::<Result<Vec<_>, _>>())
        .collect::<Result<Vec<_>, _>>()?;
    let claims: Vec<(Claim, &[Fr])> = reduced
        .iter()
        .zip(&proofs)
        .map(|(r, proof)| {
            let c = &r.rollup_io.ipa_claim;
            let claim = Claim {
                challenge: c.challenge,
                evaluation: c.evaluation,
                commitment: c.commitment,
            };
            (claim, proof.as_slice())
        })
        .collect();
    let proof = avm_sim_ipa::decode_proof(proof)?;
    if slopes.is_empty() {
        avm_sim_ipa::verify_folded(&claims, &proof, advisor)?;
    } else {
        avm_sim_ipa::verify_folded(&claims, &proof, &SlopeTape::new(advisor, slopes))?;
    }
    Ok(())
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
pub fn run_frames<'a, A: Advisor>(
    frames: &mut impl input::Frames<'a>,
    vks: &[HonkVk; 2],
    pairing: &dyn KzgPairingCheck,
    advisor: &A,
) -> Result<[u8; 32], EpochError> {
    Ok(run(&EpochInput::read(frames)?, vks, pairing, advisor)?.digest)
}

impl TxKind {
    /// The index of the kind's tx base VK in [`TX_BASE_VKS`] and in [`run`]'s VKs.
    pub fn vk_index(self) -> usize {
        self as usize
    }
}
