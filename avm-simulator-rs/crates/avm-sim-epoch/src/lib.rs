//! The epoch program: the work above the tx bases for a range of checkpoints, in one zkVM run.
//!
//! From an [`input::EpochInput`] it:
//!
//! 1. verifies every transaction's tx base proof (`noir/crates/tx_base_{private,public}`, Keccak
//!    UltraHonk rollup proofs) against the tx base VK of its kind, with one pairing check for all
//!    ([`avm_sim_honk::batch::verify_with_vks`]). The IPA claims are dropped, unchecked;
//! 2. reads each kernel output from its verified public inputs ([`kernel`]);
//! 3. checks each block's chain id and version, and each kernel's chain id, version, VK tree root
//!    and protocol contracts hash, against the epoch's constants;
//! 4. ties each public transaction's simulation input to its kernel output ([`tie`]): the tx hash,
//!    gas settings, effective gas fees, fee payer, gas used by private, call requests, calldata,
//!    note hashes, nullifiers and L2-to-L1 messages; and its global variables, prover id and
//!    protocol contracts to the block's and the epoch's;
//! 5. runs the state transition ([`state`]): from the previous block's header, bound to the
//!    archive the epoch starts from, it checks every transaction's anchor block, applies every
//!    transaction's tree changes (simulating the public ones on the trees), checking every read
//!    against the trees' start roots, and builds and hashes each block's header and appends it to
//!    the archive;
//! 6. builds the output and returns its Keccak-256 digest ([`output`]).
//!
//! **What it does not do yet.** It checks no answer of the contract DB, nor the L1-to-L2 messages
//! against the inbox, nor the transactions' validity against their blocks (expiration, gas
//! limits); it computes no blob, tx effects, out hash, inbox or checkpoint value: those output and
//! header fields are hints, passed through. The IPA claims of the tx base proofs are not checked.
#![no_std]

extern crate alloc;
#[cfg(feature = "host")]
extern crate std;

#[cfg(feature = "host")]
pub mod fixture;
pub mod blob_data;
pub mod blobs;
pub mod header;
pub mod input;
pub mod kernel;
pub mod output;
#[cfg(feature = "host")]
pub mod snapshot;
pub mod state;
pub mod tie;

use alloc::vec::Vec;

use avm_sim_chonk::group::KzgPairingCheck;
use avm_sim_core::constants::generated::DOM_SEP__PROTOCOL_CONTRACTS;
use avm_sim_core::trees::TreeError;
use avm_sim_core::types::ProtocolContracts;
use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fr, poseidon2};
use avm_sim_guest::GuestError;
use avm_sim_honk::{HonkVk, VerifyError};

use input::{EpochInput, Header};
use kernel::{Kernel, TxKind};
use output::{EpochOutput, Fee};
use state::{Replayed, Transition, TxIn};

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
}

/// Runs the epoch program on `input`.
pub fn run(
    input: &EpochInput<'_>,
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<Outcome, EpochError> {
    let header = &input.header;
    let constants = &header.constants;
    let kinds: Vec<_> = header.txs().collect();
    if kinds.len() != input.txs.len() {
        return Err(EpochError::Input("the header's transactions and the input's differ"));
    }

    let vks = [HonkVk::from_bytes(input.vks[0])?, HonkVk::from_bytes(input.vks[1])?];
    let proofs: Vec<_> = kinds
        .iter()
        .zip(&input.txs)
        .map(|((_, kind), tx)| (kind.vk_index(), tx.public_inputs, tx.proof))
        .collect();
    let reduced = avm_sim_honk::batch::verify_with_vks(&vks, &proofs, pairing, advisor)?;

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

    let output = build_output(header, [vks[0].hash, vks[1].hash], transition.new_archive_root);
    Ok(Outcome {
        digest: output.digest(),
        output,
        private_txs: counts.private,
        public_txs: counts.public,
        poseidon2_permutations: counts.poseidon2,
        transition,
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

fn build_output(header: &Header, tx_base_vk_hashes: [Fr; 2], new_archive_root: Fr) -> EpochOutput {
    let hints = &header.hints;
    EpochOutput {
        constants: header.constants.clone(),
        tx_base_vk_hashes,
        previous_archive_root: hints.previous_archive_root,
        new_archive_root,
        checkpoint_header_hashes: header.checkpoints.iter().map(|c| c.header_hash).collect(),
        fees: header
            .checkpoints
            .iter()
            .map(|c| Fee { coinbase: c.coinbase, amount: c.fees })
            .collect(),
        out_hash: hints.out_hash,
        previous_inbox_rolling_hash: hints.previous_inbox_rolling_hash,
        end_inbox_rolling_hash: hints.end_inbox_rolling_hash,
        blob: hints.blob.clone(),
    }
}

/// [`run`] on an input read from `frames`, returning the digest.
pub fn run_frames<'a>(
    frames: &mut impl input::Frames<'a>,
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<[u8; 32], EpochError> {
    Ok(run(&EpochInput::read(frames)?, pairing, advisor)?.digest)
}

impl TxKind {
    /// The index of the kind's tx base VK in the input.
    pub fn vk_index(self) -> usize {
        self as usize
    }
}
