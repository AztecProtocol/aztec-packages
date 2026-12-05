//! The epoch's state transition: the world-state trees and the archive, from the block before the
//! epoch to its last block, one block at a time.
//!
//! 1. **Start** ([`State::start`]). The previous block's header must be the last leaf of the
//!    archive whose root is `previous_archive_root`; its state reference is where the four trees
//!    start.
//! 2. **Each block** ([`State::block`]) appends its L1-to-L2 messages, which extend the inbox
//!    rolling hash from the one before the epoch, then runs its transactions, each after its
//!    anchor check (the anchor block's header hash, which the tx base computed, must be the
//!    archive's leaf at the anchor's number, an earlier block) and its validity checks in the
//!    block (`check_validity`).
//!    - A private-only transaction inserts its nullifiers (none may exist) and appends its note
//!      hashes, both padded to the per-transaction maximum, and pays its fee from its fee payer's
//!      balance, which must cover it.
//!    - A public transaction is simulated on the trees.
//!
//!    The block's end computes the four roots, builds the header (its blob sponge hash is zero),
//!    hashes it and appends the hash to the archive.
//! 3. **Each checkpoint's end** ([`State::end_checkpoint`]) finishes its blob data and its out
//!    hash.
//!
//! Each checkpoint's blob data is made as its transactions run ([`crate::blob_data`]): each
//! transaction's effects, from its kernel output and, for a public one, its simulation, then each
//! block's end fields, chained block by block ([`crate::blobs::DataChain`]). Each block's tx effects
//! tree is made from the same fields ([`crate::tx_effects`]), its out hash from the same effects'
//! L2-to-L1 message hashes ([`crate::out_hash`]), and its inbox rolling hash from the same L1-to-L2
//! messages the tree takes.
//!
//! The trees check every read against the roots they start from; their witness, and each public
//! transaction's simulation, come from an [`Env`].

use alloc::vec::Vec;

use avm_guest::db_answers::Replay;
use avm_guest::{GuestError, PublicSimulationInput};
use avm_simulator::TreesDb;
use avm_simulator::errors::DbError;
use avm_simulator::{BatchCache, SimulationError, simulate_fast_in_batch};
use aztec_core::constants::generated::MAX_PROCESSABLE_L2_GAS;
use aztec_core::constants::{
    ARCHIVE_HEIGHT, CONTRACT_CLASS_LOG_HEADER_LENGTH, CONTRACT_CLASS_LOG_SIZE_IN_FIELDS,
    MAX_NOTE_HASHES_PER_TX, MAX_NULLIFIERS_PER_TX,
};
use aztec_core::hashing::{HashMemo, contract_class_log_hash, contract_class_log_payload_digest};
use aztec_core::trees::{MERKLE, PartialTree, Permutations, Witness, WitnessReplay, WorldTrees};
use aztec_core::types::{
    AppendOnlyTreeSnapshot, GasFees, GlobalVariables, MerkleTreeId, PublicDataWrite, RevertCode,
    TxSimulationResult,
};
use aztec_crypto::Fr;
use aztec_crypto::advice::Advisor;

use crate::EpochError;
use crate::blob_data::{ClassLog, TxEffect, block_end_fields, l2_to_l1_message_hash};
use crate::blobs::{CheckpointData, DataChain};
use crate::header::BlockHeader;
use crate::input::{BlockFrame, Hints};
use crate::kernel::{Half, Kernel, TxKind};
use crate::{inbox, out_hash, tie, tx_effects};

/// Where the transition's witness and public simulations come from.
pub trait Env {
    type Witness<'w>: Witness
    where
        Self: 'w;

    /// The witness of the trees and the archive.
    fn witness(&mut self) -> Self::Witness<'_>;

    /// Simulates the public transaction at `index` among the epoch's, whose simulation input is
    /// `input`, on `trees`.
    fn simulate(
        &mut self,
        index: usize,
        input: &PublicSimulationInput<'_>,
        trees: &mut WorldTrees,
        batch: &mut BatchCache,
        advisor: &dyn Advisor,
    ) -> Result<TxSimulationResult, EpochError>;
}

/// A transaction as the transition takes it: its verified kernel output, its contract class log
/// hint, and, for a public one, its simulation input.
pub struct TxIn<'a> {
    pub kernel: Kernel<'a>,
    /// The fields of the transaction's contract class log, exactly the log's `length` fields, `length`
    /// being the log's in the kernel: a header and a payload that must hash to the kernel's hash of
    /// the log. They go into the blob.
    pub class_log: Option<&'a [Fr]>,
    pub simulation: Option<PublicSimulationInput<'a>>,
}

/// What the transition computed.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Transition {
    /// Each block's header, in order.
    pub headers: Vec<BlockHeader>,
    /// Each block header's hash, the archive's leaf.
    pub header_hashes: Vec<Fr>,
    pub new_archive_root: Fr,
    /// Public transactions whose app logic or teardown reverted.
    pub reverted_txs: usize,
    /// The permutations of each world-state tree, in the order of [`MerkleTreeId`], then the
    /// archive's.
    pub permutations: [Permutations; 5],
    /// The nodes the trees and the archive hold at the end.
    pub nodes: usize,
    /// The first-touch permutations of each transaction, its anchor check's included, in order.
    /// Root computations are per block.
    pub tx_first_touch: Vec<u64>,
    /// Each checkpoint's blob data.
    pub blobs: Vec<CheckpointData>,
    /// Each checkpoint's out hash, the root of its L2-to-L1 messages' tree ([`crate::out_hash`]).
    pub checkpoint_out_hashes: Vec<Fr>,
    /// Each checkpoint's inbox rolling hash, after its blocks' L1-to-L2 messages ([`crate::inbox`]).
    pub inbox_rolling_hashes: Vec<Fr>,
}

fn first_touch(trees: &WorldTrees, archive: &PartialTree<Fr>) -> u64 {
    trees.permutations().iter().map(|p| p.first_touch).sum::<u64>()
        + archive.permutations().first_touch
}

/// The transition so far: the trees and the archive, and what the open checkpoint has made.
#[derive(Clone)]
pub struct State {
    archive: PartialTree<Fr>,
    trees: WorldTrees,
    batch: BatchCache,
    transition: Transition,
    inbox_rolling_hash: Fr,
    chain: DataChain,
    block_out_hashes: Vec<Fr>,
    /// The transactions run so far.
    txs: usize,
}

impl State {
    /// The state at the start of the epoch: `previous` is the header of the block before it, which
    /// must be the last leaf of the archive of `hints`' root.
    pub fn start<E: Env>(
        previous: &BlockHeader,
        hints: &Hints,
        env: &mut E,
    ) -> Result<State, EpochError> {
        let previous_number = u64::from(previous.global_variables.block_number);
        let mut archive = PartialTree::<Fr>::new(
            MerkleTreeId::Archive,
            ARCHIVE_HEIGHT,
            MERKLE,
            AppendOnlyTreeSnapshot {
                root: hints.previous_archive_root,
                next_available_leaf_index: previous_number + 1,
            },
        );
        if archive.read(previous_number, &mut env.witness())? != previous.hash() {
            return Err(EpochError::Mismatch("the previous block's header"));
        }
        Ok(State {
            archive,
            trees: WorldTrees::new(&previous.state),
            batch: BatchCache::default(),
            transition: Transition::default(),
            inbox_rolling_hash: hints.previous_inbox_rolling_hash,
            chain: DataChain::new(),
            block_out_hashes: Vec::new(),
            txs: 0,
        })
    }

    /// What the state has computed so far: the transition's fields that are made as it goes.
    pub fn transition(&self) -> &Transition {
        &self.transition
    }

    /// The number of blocks run.
    pub fn blocks(&self) -> usize {
        self.transition.headers.len()
    }

    /// The transactions run.
    pub fn txs(&self) -> usize {
        self.txs
    }

    /// Whether a checkpoint is open: a block has run since the last checkpoint's end.
    pub fn checkpoint_is_open(&self) -> bool {
        !self.block_out_hashes.is_empty()
    }

    /// Runs `block`, whose transactions are `txs`, one for each of its kinds.
    pub fn block<E: Env>(
        &mut self,
        block: &BlockFrame,
        txs: &[TxIn<'_>],
        env: &mut E,
        advisor: &dyn Advisor,
    ) -> Result<(), EpochError> {
        let gv = &block.global_variables;
        if u64::from(gv.block_number) != self.archive.next_index() {
            return Err(EpochError::Mismatch("a block's number"));
        }
        for message in &block.l1_to_l2_messages {
            self.trees.l1_to_l2.append(*message, &mut env.witness())?;
            self.inbox_rolling_hash = inbox::link(self.inbox_rolling_hash, *message);
        }
        let last_archive = self.archive.snapshot()?;

        let (mut fees, mut mana) = (Fr::ZERO, 0u64);
        let mut fields = Vec::new();
        let mut tx_out_hashes = Vec::with_capacity(txs.len());
        let mut tx_leaves = Vec::with_capacity(txs.len());
        for tx in txs {
            let index = self.txs;
            self.txs += 1;
            let before = first_touch(&self.trees, &self.archive);
            let anchor = u64::from(tx.kernel.anchor_block_number()?);
            if anchor >= self.archive.next_index()
                || self.archive.read(anchor, &mut env.witness())?
                    != tx.kernel.anchor_block_header_hash()
            {
                return Err(EpochError::Mismatch("a transaction's anchor block"));
            }
            check_validity(&tx.kernel, gv)?;
            let (fee, l2_gas, (tx_out_hash, tx_leaf)) = match &tx.simulation {
                None => {
                    let (fee, l2_gas, write) = private_only(
                        &mut self.trees,
                        &mut self.batch.hashes,
                        &tx.kernel,
                        &gv.gas_fees,
                        &mut env.witness(),
                    )?;
                    let effect = private_effect(&tx.kernel, fee, write, tx.class_log, &mut fields)?;
                    (fee, l2_gas, effect)
                }
                Some(input) => {
                    let result =
                        env.simulate(index, input, &mut self.trees, &mut self.batch, advisor)?;
                    self.transition.reverted_txs +=
                        usize::from(result.revert_code != RevertCode::Ok);
                    let effect = public_effect(&tx.kernel, &result, gv, tx.class_log, &mut fields)?;
                    let gas = result.gas_used.billed_gas.l2_gas;
                    (result.public_tx_effect.transaction_fee, gas, effect)
                }
            };
            tx_out_hashes.push(tx_out_hash);
            tx_leaves.push(tx_leaf);
            fees += fee;
            mana += u64::from(l2_gas);
            let touched = first_touch(&self.trees, &self.archive) - before;
            self.transition.tx_first_touch.push(touched);
        }

        let header = BlockHeader {
            last_archive,
            state: self.trees.snapshots()?,
            sponge_blob_hash: Fr::ZERO,
            tx_effects_tree_root: tx_effects::root(&tx_leaves),
            global_variables: gv.clone(),
            total_fees: fees,
            total_mana_used: Fr::from_u64(mana),
        };
        fields.extend(block_end_fields(
            gv,
            header.last_archive.root,
            &header.state,
            txs.len(),
            mana,
        )?);
        self.chain.absorb(&fields);
        self.chain.end_block();
        let hash = header.hash();
        self.archive.append(hash, &mut env.witness())?;
        self.transition.headers.push(header);
        self.transition.header_hashes.push(hash);
        self.block_out_hashes.push(out_hash::block_out_hash(&tx_out_hashes));
        Ok(())
    }

    /// Ends the open checkpoint: its blob data, which [`Transition::blobs`] then ends with, its out
    /// hash and its inbox rolling hash.
    pub fn end_checkpoint(&mut self) -> Result<(), EpochError> {
        let chain = core::mem::take(&mut self.chain);
        self.transition.blobs.push(chain.end_checkpoint()?);
        let block_out_hashes = core::mem::take(&mut self.block_out_hashes);
        self.transition
            .checkpoint_out_hashes
            .push(out_hash::checkpoint_out_hash(&block_out_hashes));
        self.transition.inbox_rolling_hashes.push(self.inbox_rolling_hash);
        Ok(())
    }

    /// The blob data the open checkpoint would end with, leaving the checkpoint open.
    pub fn open_checkpoint_data(&self) -> Result<CheckpointData, EpochError> {
        self.chain.clone().end_checkpoint()
    }

    /// The transition, with the archive's root and what the trees held.
    pub fn finish(mut self) -> Result<Transition, EpochError> {
        self.transition.new_archive_root = self.archive.root()?;
        let [a, b, c, d] = self.trees.permutations();
        self.transition.permutations = [a, b, c, d, self.archive.permutations()];
        self.transition.nodes = self.trees.node_count() + self.archive.node_count();
        Ok(self.transition)
    }
}

/// The tx base's rules for a transaction in the block of global variables `gv`, which its kernel
/// cannot check (`private_tail_validator.nr`):
/// - it has not expired: its expiration timestamp is at least the block's, except in block 1, whose
///   transactions are anchored to the genesis block's zero timestamp;
/// - its L2 gas limit is at most `MAX_PROCESSABLE_L2_GAS`;
/// - every private log slot of its kernel, in both halves of a public one, is zero after its length
///   ([`Kernel::check_private_logs`]).
fn check_validity(kernel: &Kernel<'_>, gv: &GlobalVariables) -> Result<(), EpochError> {
    if gv.block_number != 1 && kernel.expiration_timestamp()? < gv.timestamp {
        return Err(EpochError::Mismatch("a transaction that expired before its block"));
    }
    if u128::from(kernel.gas_settings()?.gas_limits.l2_gas) > MAX_PROCESSABLE_L2_GAS {
        return Err(EpochError::Mismatch("a transaction's L2 gas limit above the processable"));
    }
    kernel.check_private_logs(Half::NonRevertible)?;
    if kernel.kind() == TxKind::Public {
        kernel.check_private_logs(Half::Revertible)?;
    }
    Ok(())
}

/// A private-only transaction's tree changes, as the private tx base makes them; returns its fee,
/// its L2 gas used, and its fee payer's balance write.
fn private_only<W: Witness>(
    trees: &mut WorldTrees,
    hashes: &mut HashMemo,
    kernel: &Kernel<'_>,
    gas_fees: &GasFees,
    w: &mut W,
) -> Result<(Fr, u32, PublicDataWrite), EpochError> {
    let mut count = 0;
    for nullifier in kernel.nullifiers(Half::NonRevertible).iter().take_while(|n| !n.is_zero()) {
        if !trees.nullifier.insert_nullifier(nullifier, w)? {
            return Err(EpochError::Mismatch("a private-only transaction's nullifier exists"));
        }
        count += 1;
    }
    trees.nullifier.tree.pad((MAX_NULLIFIERS_PER_TX - count) as u64)?;
    let mut count = 0;
    for note_hash in kernel.note_hashes(Half::NonRevertible).iter().take_while(|n| !n.is_zero()) {
        trees.note_hash.append(*note_hash, w)?;
        count += 1;
    }
    trees.note_hash.pad((MAX_NOTE_HASHES_PER_TX - count) as u64)?;

    let gas_used = kernel.gas_used()?;
    let fees = tie::effective_gas_fees(gas_fees, &kernel.gas_settings()?)?;
    let fee = Fr::from_u128(fees.fee_per_da_gas) * Fr::from_u64(u64::from(gas_used.da_gas))
        + Fr::from_u128(fees.fee_per_l2_gas) * Fr::from_u64(u64::from(gas_used.l2_gas));
    let fee_payer = kernel.fee_payer();
    if fee_payer.is_zero() {
        return Err(EpochError::Mismatch("a private-only transaction's fee payer"));
    }
    let slot = hashes.fee_payer_leaf_slot(&fee_payer);
    let balance = trees.public_data.read_slot(&slot, w)?;
    if fee.gt(&balance) {
        return Err(EpochError::Mismatch("a fee payer's balance below the fee"));
    }
    let write = PublicDataWrite { leaf_slot: slot, value: balance - fee };
    trees.public_data.write_slot(&write.leaf_slot, &write.value, w)?;
    Ok((fee, gas_used.l2_gas, write))
}

/// The contract class log of a transaction whose kernel holds `log`, with its fields from `hint`.
/// The hint must hold exactly the log's `length` fields: a header and a payload, whose hash
/// ([`contract_class_log_hash`] of the header and the payload's digest) is the kernel's.
fn class_log(
    log: Option<crate::kernel::ContractClassLogHash>,
    hint: Option<&[Fr]>,
) -> Result<Option<ClassLog<'_>>, EpochError> {
    match (log, hint) {
        (None, None) => Ok(None),
        (Some(log), Some(fields)) => {
            let length = log.length as usize;
            if !(CONTRACT_CLASS_LOG_HEADER_LENGTH..=CONTRACT_CLASS_LOG_SIZE_IN_FIELDS)
                .contains(&length)
            {
                return Err(EpochError::Mismatch("a contract class log of a length out of range"));
            }
            if fields.len() != length {
                return Err(EpochError::Input(
                    "a contract class log hint of another length than its log",
                ));
            }
            let (header, payload) = fields
                .split_first_chunk::<CONTRACT_CLASS_LOG_HEADER_LENGTH>()
                .ok_or(EpochError::Input("a contract class log hint without its header"))?;
            let digest = contract_class_log_payload_digest(payload);
            if contract_class_log_hash(header, &digest) != log.value {
                return Err(EpochError::Mismatch("a contract class log that is not the kernel's"));
            }
            Ok(Some(ClassLog { contract_address: log.contract_address, hash: log.value, fields }))
        }
        (None, Some(_)) => Err(EpochError::Input("a contract class log hint without a log")),
        (Some(_), None) => Err(EpochError::Input("a contract class log without its hint")),
    }
}

/// Appends a private-only transaction's blob fields, as the private tx base builds its effects, and
/// returns its out hash, of the message hashes the fields hold, and its tx effects tree leaf.
fn private_effect(
    kernel: &Kernel<'_>,
    fee: Fr,
    fee_write: PublicDataWrite,
    class_log_hint: Option<&[Fr]>,
    out: &mut Vec<Fr>,
) -> Result<(Fr, Fr), EpochError> {
    let dense = |values: &'_ [Fr]| values.iter().take_while(|v| !v.is_zero()).count();
    let note_hashes = kernel.note_hashes(Half::NonRevertible);
    let nullifiers = kernel.nullifiers(Half::NonRevertible);
    let messages: Vec<Fr> = kernel
        .l2_to_l1_msgs(Half::NonRevertible)
        .map(|m| l2_to_l1_message_hash(&m, kernel.version(), kernel.chain_id()))
        .collect();
    let private_logs = kernel.private_logs(Half::NonRevertible)?;
    let leaf = TxEffect {
        reverted: false,
        tx_hash: kernel.tx_hash(),
        transaction_fee: fee,
        note_hashes: &note_hashes[..dense(note_hashes)],
        nullifiers: &nullifiers[..dense(nullifiers)],
        l2_to_l1_msgs: &messages,
        public_data_writes: &[fee_write],
        private_logs: &private_logs,
        public_logs: &[],
        contract_class_log: class_log(
            kernel.contract_class_log(Half::NonRevertible)?,
            class_log_hint,
        )?,
    }
    .write(out)?;
    Ok((out_hash::tx_out_hash(&messages), leaf))
}

/// Appends a public transaction's blob fields, as the public tx base builds its effects: the
/// simulation's, with the kernel's private logs and contract class log, the revertible ones only
/// if the transaction did not revert. Returns its out hash, of the message hashes the fields hold,
/// and its tx effects tree leaf.
fn public_effect(
    kernel: &Kernel<'_>,
    result: &TxSimulationResult,
    gv: &GlobalVariables,
    class_log_hint: Option<&[Fr]>,
    out: &mut Vec<Fr>,
) -> Result<(Fr, Fr), EpochError> {
    let reverted = result.revert_code != RevertCode::Ok;
    let effect = &result.public_tx_effect;
    let messages: Vec<Fr> = effect
        .l2_to_l1_msgs
        .iter()
        .map(|m| l2_to_l1_message_hash(m, gv.version, gv.chain_id))
        .collect();
    let mut private_logs = kernel.private_logs(Half::NonRevertible)?;
    let mut log = kernel.contract_class_log(Half::NonRevertible)?;
    if !reverted {
        private_logs.extend(kernel.private_logs(Half::Revertible)?);
        if log.is_none() {
            log = kernel.contract_class_log(Half::Revertible)?;
        }
    }
    let leaf = TxEffect {
        reverted,
        tx_hash: kernel.tx_hash(),
        transaction_fee: effect.transaction_fee,
        note_hashes: &effect.note_hashes,
        nullifiers: &effect.nullifiers,
        l2_to_l1_msgs: &messages,
        public_data_writes: &effect.public_data_writes,
        private_logs: &private_logs,
        public_logs: &effect.public_logs,
        contract_class_log: class_log(log, class_log_hint)?,
    }
    .write(out)?;
    Ok((out_hash::tx_out_hash(&messages), leaf))
}

/// The guest's [`Env`]: it replays the input's witness, and each public transaction's contract DB
/// answers.
pub struct Replayed<'a> {
    witness: WitnessReplay<'a>,
}

impl<'a> Replayed<'a> {
    pub fn new(witness: &'a [u64]) -> Replayed<'a> {
        Replayed { witness: WitnessReplay::new(witness) }
    }

    /// Replays `witness` from now on, in place of what is left of the one before.
    pub fn begin(&mut self, witness: &'a [u64]) {
        self.witness = WitnessReplay::new(witness);
    }

    /// Whether the whole witness was replayed.
    pub fn is_finished(&self) -> bool {
        self.witness.is_finished()
    }
}

impl<'a> Env for Replayed<'a> {
    type Witness<'w>
        = &'w mut WitnessReplay<'a>
    where
        Self: 'w;

    fn witness(&mut self) -> &mut WitnessReplay<'a> {
        &mut self.witness
    }

    fn simulate(
        &mut self,
        _: usize,
        input: &PublicSimulationInput<'_>,
        trees: &mut WorldTrees,
        batch: &mut BatchCache,
        advisor: &dyn Advisor,
    ) -> Result<TxSimulationResult, EpochError> {
        let mut contract_db = Replay::new(&input.db_answers.contract_db);
        let result = simulate_fast_in_batch(
            &mut contract_db,
            &mut TreesDb::new(trees, &mut self.witness),
            &input.config,
            &input.tx,
            &input.global_variables,
            &input.protocol_contracts,
            advisor,
            batch,
        );
        let result = result.map_err(simulation_error)?;
        if !contract_db.complete() {
            return Err(EpochError::Simulation(GuestError::DbAnswers));
        }
        Ok(result)
    }
}

/// A simulation's failure; a tree's as the tree's.
pub fn simulation_error(e: SimulationError) -> EpochError {
    match e {
        SimulationError::Db(DbError::Tree(e)) => EpochError::Tree(e),
        e => EpochError::Simulation(GuestError::Simulation(e)),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use aztec_core::constants::{
        FEE_JUICE_ADDRESS, NOTE_HASH_TREE_HEIGHT, NULLIFIER_TREE_HEIGHT, PUBLIC_DATA_TREE_HEIGHT,
    };
    use aztec_core::hashing::{compute_leaf_slot, fee_juice_balance_slot};
    use aztec_core::trees::{
        EagerTree, L1_TO_L2, LeafPreimage, LoadedLeaves, NOTE_HASH, NULLIFIER, NullifierLeaf,
        PUBLIC_DATA, PublicDataLeaf, Recording, TreeError, WitnessSource,
    };
    use aztec_core::types::{IndexedLeaf, NullifierLeafValue, PublicDataLeafValue, TreeSnapshots};
    use aztec_crypto::advice::InPlace;

    use super::*;
    use crate::kernel::{PrivateFields, PublicFields};

    #[derive(Clone, Default)]
    pub(crate) struct Block {
        pub(crate) global_variables: GlobalVariables,
        l1_to_l2_messages: Vec<Fr>,
        txs: Vec<TxKind>,
        /// The fields of the contract class log of the transaction at the index.
        contract_class_logs: Vec<(u32, Vec<Fr>)>,
    }

    #[derive(Clone, Default)]
    pub(crate) struct Checkpoint {
        pub(crate) blocks: Vec<Block>,
    }

    pub(crate) struct Header {
        pub(crate) hints: Hints,
        pub(crate) previous_block: BlockHeader,
        pub(crate) checkpoints: Vec<Checkpoint>,
    }

    /// The transition of `header`'s blocks, whose transactions are `txs`, given each its class log
    /// hint from its block.
    fn run<'a>(
        header: &'a Header,
        txs: &mut [TxIn<'a>],
        env: &mut impl Env,
        advisor: &dyn Advisor,
    ) -> Result<Transition, EpochError> {
        let mut state = State::start(&header.previous_block, &header.hints, env)?;
        let mut next = 0;
        for checkpoint in &header.checkpoints {
            for block in &checkpoint.blocks {
                let end = next + block.txs.len();
                let range =
                    txs.get_mut(next..end).ok_or(EpochError::Input("fewer transactions"))?;
                for (i, tx) in range.iter_mut().enumerate() {
                    tx.class_log = block
                        .contract_class_logs
                        .iter()
                        .find(|(at, _)| *at as usize == i)
                        .map(|(_, fields)| fields.as_slice());
                }
                next = end;
                let frame = BlockFrame {
                    global_variables: block.global_variables.clone(),
                    l1_to_l2_messages: block.l1_to_l2_messages.clone(),
                    txs: block.txs.clone(),
                };
                state.block(&frame, range, env, advisor)?;
            }
            state.end_checkpoint()?;
        }
        if next != txs.len() {
            return Err(EpochError::Input("more transactions than blocks hold"));
        }
        state.finish()
    }

    /// Whole trees at the epoch's start: since a first touch is of an untouched subtree, their
    /// start state is a valid witness throughout.
    pub(crate) struct Start {
        note_hash: EagerTree<Fr>,
        nullifier: EagerTree<NullifierLeaf>,
        public_data: EagerTree<PublicDataLeaf>,
        l1_to_l2: EagerTree<Fr>,
        archive: EagerTree<Fr>,
    }

    impl Start {
        fn source(&mut self, tree: MerkleTreeId) -> &mut dyn WitnessSource {
            match tree {
                MerkleTreeId::NoteHashTree => &mut self.note_hash,
                MerkleTreeId::NullifierTree => &mut self.nullifier,
                MerkleTreeId::PublicDataTree => &mut self.public_data,
                MerkleTreeId::L1ToL2MessageTree => &mut self.l1_to_l2,
                MerkleTreeId::Archive => &mut self.archive,
            }
        }
    }

    impl WitnessSource for Start {
        fn low_leaf_index(
            &mut self,
            tree: MerkleTreeId,
            key: &Fr,
            loaded: &dyn LoadedLeaves,
        ) -> Result<u64, TreeError> {
            self.source(tree).low_leaf_index(tree, key, loaded)
        }

        fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
            self.source(tree).leaf(tree, index)
        }

        fn siblings(
            &mut self,
            tree: MerkleTreeId,
            index: u64,
            out: &mut [Fr],
        ) -> Result<(), TreeError> {
            self.source(tree).siblings(tree, index, out)
        }
    }

    pub(crate) struct Recorder {
        pub(crate) stream: Vec<u64>,
        pub(crate) start: Start,
    }

    impl Env for Recorder {
        type Witness<'w> = Recording<'w, &'w mut Start>;

        fn witness(&mut self) -> Recording<'_, &mut Start> {
            Recording { out: &mut self.stream, source: &mut self.start }
        }

        fn simulate(
            &mut self,
            _: usize,
            _: &PublicSimulationInput<'_>,
            _: &mut WorldTrees,
            _: &mut BatchCache,
            _: &dyn Advisor,
        ) -> Result<TxSimulationResult, EpochError> {
            unreachable!("no public transactions here")
        }
    }

    pub(crate) const PREVIOUS: u32 = 9;
    const FEE_PAYER: Fr = Fr::from_canonical_limbs_const([0xfee, 0, 0, 0]);

    fn nullifier(key: Fr) -> NullifierLeaf {
        IndexedLeaf { leaf: NullifierLeafValue { nullifier: key }, ..Default::default() }
    }

    fn public_data(slot: Fr, value: Fr) -> PublicDataLeaf {
        IndexedLeaf { leaf: PublicDataLeafValue { slot, value }, ..Default::default() }
    }

    fn balance_slot() -> Fr {
        compute_leaf_slot(&FEE_JUICE_ADDRESS, &fee_juice_balance_slot(&FEE_PAYER))
    }

    /// Trees with a few leaves, the fee payer holding `balance`, and an archive of the blocks up
    /// to the previous one; the header of an epoch of one block of one private-only transaction.
    pub(crate) fn world(balance: u64) -> (Start, Header) {
        let mut note_hash =
            EagerTree::new(MerkleTreeId::NoteHashTree, NOTE_HASH_TREE_HEIGHT, NOTE_HASH);
        (0..64).for_each(|i| {
            note_hash.append(Fr::from_u64(1000 + i));
        });
        let mut nullifiers =
            EagerTree::new(MerkleTreeId::NullifierTree, NULLIFIER_TREE_HEIGHT, NULLIFIER);
        let mut head = nullifier(Fr::ZERO);
        head.next_key = Fr::ONE;
        head.next_index = 1;
        nullifiers.append(head);
        nullifiers.append(nullifier(Fr::ONE));
        nullifiers.insert(nullifier(Fr::from_u64(500)));
        let mut public =
            EagerTree::new(MerkleTreeId::PublicDataTree, PUBLIC_DATA_TREE_HEIGHT, PUBLIC_DATA);
        let mut head = public_data(Fr::ZERO, Fr::ZERO);
        head.next_key = Fr::ONE;
        head.next_index = 1;
        public.append(head);
        public.append(public_data(Fr::ONE, Fr::ZERO));
        public.insert(public_data(balance_slot(), Fr::from_u64(balance)));
        let l1_to_l2 = EagerTree::new(MerkleTreeId::L1ToL2MessageTree, 36, L1_TO_L2);

        let mut previous = BlockHeader {
            state: TreeSnapshots {
                l1_to_l2_message_tree: l1_to_l2.snapshot(),
                note_hash_tree: note_hash.snapshot(),
                nullifier_tree: nullifiers.snapshot(),
                public_data_tree: public.snapshot(),
            },
            ..Default::default()
        };
        previous.global_variables.block_number = PREVIOUS;
        let mut archive = EagerTree::new(MerkleTreeId::Archive, ARCHIVE_HEIGHT, MERKLE);
        for n in 0..PREVIOUS {
            archive.append(Fr::from_u64(7000 + u64::from(n)));
        }
        previous.last_archive = archive.snapshot();
        archive.append(previous.hash());

        let mut gv = GlobalVariables { block_number: PREVIOUS + 1, ..Default::default() };
        gv.gas_fees = GasFees { fee_per_da_gas: 1, fee_per_l2_gas: 1 };
        let header = Header {
            hints: crate::input::Hints {
                previous_archive_root: archive.root(),
                ..Default::default()
            },
            previous_block: previous,
            checkpoints: alloc::vec![Checkpoint {
                blocks: alloc::vec![Block {
                    global_variables: gv,
                    txs: alloc::vec![TxKind::Private],
                    ..Default::default()
                }],
            }],
        };
        let start =
            Start { note_hash, nullifier: nullifiers, public_data: public, l1_to_l2, archive };
        (start, header)
    }

    /// A transaction anchored to block 3 with nullifier `key`, a note hash, and a fee of 30.
    fn tx(key: Fr) -> PrivateFields {
        let mut fields = PrivateFields::new();
        fields.anchor(3, Fr::from_u64(7003));
        fields.nullifier(0, key);
        fields.note_hash(0, Fr::from_u64(42));
        fields.fee(10, 20, FEE_PAYER);
        fields
    }

    fn transition(balance: u64, fields: &PrivateFields) -> Result<(Transition, Start), EpochError> {
        let (start, header) = world(balance);
        let mut txs = [TxIn {
            kernel: Kernel::new(TxKind::Private, &fields.0)?,
            class_log: None,
            simulation: None,
        }];
        let mut env = Recorder { stream: Vec::new(), start };
        let transition = run(&header, &mut txs, &mut env, &InPlace)?;
        Ok((transition, env.start))
    }

    /// The transition of blocks without transactions, `messages[c][b]` the L1-to-L2 messages of
    /// block `b` of checkpoint `c`, from the inbox rolling hash `start`.
    fn run_messages(start: Fr, messages: &[&[&[Fr]]]) -> (Transition, Start) {
        let (trees, mut header) = world(0);
        header.hints.previous_inbox_rolling_hash = start;
        let gv = header.checkpoints[0].blocks[0].global_variables.clone();
        let mut number = PREVIOUS;
        header.checkpoints = messages
            .iter()
            .map(|blocks| Checkpoint {
                blocks: blocks
                    .iter()
                    .map(|leaves| {
                        number += 1;
                        Block {
                            global_variables: GlobalVariables {
                                block_number: number,
                                ..gv.clone()
                            },
                            l1_to_l2_messages: leaves.to_vec(),
                            ..Default::default()
                        }
                    })
                    .collect(),
                ..Default::default()
            })
            .collect();
        let mut env = Recorder { stream: Vec::new(), start: trees };
        let transition = run(&header, &mut [], &mut env, &InPlace).expect("runs");
        (transition, env.start)
    }

    /// Each checkpoint's inbox rolling hash chains the messages of all its blocks, in order, onto
    /// the previous checkpoint's; a checkpoint without messages keeps its predecessor's. The tree
    /// holds the same messages in the same order.
    #[test]
    fn the_inbox_rolling_hash_chains_the_messages_the_tree_appends() {
        let m: Vec<Fr> = (1..=5).map(|i| Fr::from_u64(0x100 + i)).collect();
        let start = Fr::from_u64(0x2a);
        let (transition, mut trees) =
            run_messages(start, &[&[&[m[0], m[1]], &[], &[m[2]]], &[&[]], &[&[m[3]], &[m[4]]]]);
        let first = inbox::accumulate(start, &m[..3]);
        let third = inbox::accumulate(first, &m[3..]);
        assert_eq!(transition.inbox_rolling_hashes, [first, first, third]);
        m.iter().for_each(|leaf| {
            trees.l1_to_l2.append(*leaf);
        });
        let last = transition.headers.last().expect("blocks");
        assert_eq!(last.state.l1_to_l2_message_tree, trees.l1_to_l2.snapshot());

        let (swapped, _) =
            run_messages(start, &[&[&[m[1], m[0]], &[], &[m[2]]], &[&[]], &[&[m[3]], &[m[4]]]]);
        assert_ne!(swapped.inbox_rolling_hashes[0], first);
        let (moved, _) =
            run_messages(start, &[&[&[m[0], m[1]], &[], &[]], &[&[m[2]]], &[&[m[3]], &[m[4]]]]);
        assert_eq!(moved.inbox_rolling_hashes[2], third);
        assert_ne!(moved.inbox_rolling_hashes[..2], [first, first]);
    }

    #[test]
    fn a_private_only_transaction_changes_the_trees_as_the_protocol_does() {
        let (transition, mut start) = transition(100, &tx(Fr::from_u64(300))).expect("runs");
        start.nullifier.insert(nullifier(Fr::from_u64(300)));
        start.nullifier.pad(63);
        start.note_hash.append(Fr::from_u64(42));
        start.note_hash.pad(63);
        let (index, mut leaf) = start.public_data.find(&balance_slot()).expect("the balance");
        leaf.leaf.value = Fr::from_u64(70);
        start.public_data.set(index, leaf);
        let state = &transition.headers[0].state;
        assert_eq!(state.nullifier_tree, start.nullifier.snapshot());
        assert_eq!(state.note_hash_tree, start.note_hash.snapshot());
        assert_eq!(state.public_data_tree, start.public_data.snapshot());
        assert_eq!(transition.headers[0].total_fees, Fr::from_u64(30));
        assert_eq!(transition.headers[0].total_mana_used, Fr::from_u64(20));
    }

    /// A contract class log of a 5-field header and a 2-field payload, and its hash.
    fn class_log_fields() -> (Vec<Fr>, Fr) {
        let fields: Vec<Fr> = (0..7).map(|i| Fr::from_u64(900 + i)).collect();
        let (header, payload) =
            fields.split_first_chunk::<CONTRACT_CLASS_LOG_HEADER_LENGTH>().unwrap();
        let hash = contract_class_log_hash(header, &contract_class_log_payload_digest(payload));
        (fields, hash)
    }

    /// The epoch of one private-only transaction whose kernel holds the class log `(hash, length)`
    /// and whose hint is `hint`.
    fn run_with_class_log(
        hash: Fr,
        length: u32,
        hint: Option<Vec<Fr>>,
    ) -> Result<Transition, EpochError> {
        let mut fields = tx(Fr::from_u64(300));
        fields.class_log(hash, length, Fr::from_u64(0xadd));
        let (start, mut header) = world(100);
        header.checkpoints[0].blocks[0].contract_class_logs =
            hint.into_iter().map(|h| (0, h)).collect();
        let mut txs = [TxIn {
            kernel: Kernel::new(TxKind::Private, &fields.0)?,
            class_log: None,
            simulation: None,
        }];
        let mut env = Recorder { stream: Vec::new(), start };
        run(&header, &mut txs, &mut env, &InPlace)
    }

    #[test]
    fn a_class_log_must_be_the_kernels() {
        let (fields, hash) = class_log_fields();
        assert!(run_with_class_log(hash, 7, Some(fields.clone())).is_ok());
        let not_the_kernels =
            Some(EpochError::Mismatch("a contract class log that is not the kernel's"));
        for i in [0, 4, 5, 6] {
            let mut changed = fields.clone();
            changed[i] += Fr::ONE;
            assert_eq!(run_with_class_log(hash, 7, Some(changed)).err(), not_the_kernels, "{i}");
        }
        let other_length =
            Some(EpochError::Input("a contract class log hint of another length than its log"));
        assert_eq!(run_with_class_log(hash, 7, Some(fields[..6].to_vec())).err(), other_length);
        let mut longer = fields.clone();
        longer.push(Fr::ZERO);
        assert_eq!(run_with_class_log(hash, 7, Some(longer)).err(), other_length);
        assert_eq!(
            run_with_class_log(hash, 7, None).err(),
            Some(EpochError::Input("a contract class log without its hint"))
        );
        let out_of_range =
            Some(EpochError::Mismatch("a contract class log of a length out of range"));
        assert_eq!(run_with_class_log(hash, 4, Some(fields[..4].to_vec())).err(), out_of_range);
        let too_long = CONTRACT_CLASS_LOG_SIZE_IN_FIELDS as u32 + 1;
        assert_eq!(run_with_class_log(hash, too_long, Some(fields)).err(), out_of_range);
    }

    /// The transaction's blob fields: after the marker, hash and fee, its note hash, nullifier, fee
    /// payer's balance write, private logs and contract class log, from the hint.
    #[test]
    fn a_private_only_transactions_blob_fields_hold_its_logs() {
        let mut fields = tx(Fr::from_u64(300));
        let log = [Fr::from_u64(11), Fr::from_u64(12)];
        fields.private_log(0, &log);
        let (hint, hash) = class_log_fields();
        fields.class_log(hash, 7, Fr::from_u64(0xadd));
        let (start, mut header) = world(100);
        header.checkpoints[0].blocks[0].contract_class_logs = alloc::vec![(0, hint)];
        let mut txs = [TxIn {
            kernel: Kernel::new(TxKind::Private, &fields.0).expect("ok"),
            class_log: None,
            simulation: None,
        }];
        let mut env = Recorder { stream: Vec::new(), start };
        let transition = run(&header, &mut txs, &mut env, &InPlace).expect("runs");
        let blob = &transition.blobs[0].fields;
        let tx_fields = 3 + 1 + 1 + 2 + (1 + 2) + (1 + 7);
        assert_eq!(blob.len(), tx_fields + 7 + 1);
        assert_eq!(&blob[5..7], &[balance_slot(), Fr::from_u64(70)]);
        assert_eq!(&blob[7..10], &[Fr::from_u64(2), log[0], log[1]]);
        let class: Vec<Fr> = [0xadd, 900, 901, 902, 903, 904, 905, 906].map(Fr::from_u64).to_vec();
        assert_eq!(&blob[10..18], class.as_slice());
        // The marker's sizes: 18 fields, the class log's 7, two private log fields in one log.
        let marker = blob[0].to_canonical_limbs();
        assert_eq!(marker[0] & 0xffff_ffff, 18);
        assert_eq!((marker[0] >> 40) & 0xffff, 7);

        let mut header = header;
        header.checkpoints[0].blocks[0].contract_class_logs = alloc::vec![];
        let mut txs = [TxIn {
            kernel: Kernel::new(TxKind::Private, &fields.0).expect("ok"),
            class_log: None,
            simulation: None,
        }];
        let (start, _) = world(100);
        let mut env = Recorder { stream: Vec::new(), start };
        assert_eq!(
            run(&header, &mut txs, &mut env, &InPlace).err(),
            Some(EpochError::Input("a contract class log without its hint"))
        );
    }

    /// A reverted public transaction's blob fields drop the revertible half's private logs.
    #[test]
    fn a_reverted_public_transaction_drops_its_revertible_logs() {
        let mut fields = PublicFields::new();
        fields.private_log(Half::NonRevertible, 0, &[Fr::from_u64(1)]);
        fields.private_log(Half::Revertible, 0, &[Fr::from_u64(2), Fr::from_u64(3)]);
        let kernel = Kernel::new(TxKind::Public, &fields.0).expect("ok");
        let gv = GlobalVariables::default();
        let encode = |revert_code| {
            let result = TxSimulationResult { revert_code, ..Default::default() };
            let mut out = Vec::new();
            public_effect(&kernel, &result, &gv, None, &mut out).expect("encodes");
            out
        };
        let ok = encode(RevertCode::Ok);
        assert_eq!(&ok[3..], &[1, 1, 2, 2, 3].map(Fr::from_u64));
        let reverted = encode(RevertCode::AppLogicReverted);
        assert_eq!(&reverted[3..], &[1, 1].map(Fr::from_u64));
        assert_eq!((reverted[0].to_canonical_limbs()[0] >> 32) & 0xff, 1);
    }

    const LOG_AFTER_EMPTY: EpochError = EpochError::Mismatch("a private log after an empty slot");

    /// A private log after an empty slot is rejected, not left out of the blob, in the halves whose
    /// logs the blob holds, as the tx base counts them (`get_private_log_array_length`): a
    /// private-only transaction's, a public one's non-revertible half, and its revertible half
    /// unless it reverted.
    #[test]
    fn a_private_log_after_an_empty_slot_is_rejected_in_the_halves_the_blob_holds() {
        let mut fields = tx(Fr::from_u64(300));
        fields.private_log(0, &[Fr::ONE]);
        fields.private_log(2, &[Fr::ONE]);
        assert_eq!(transition(100, &fields).err(), Some(LOG_AFTER_EMPTY));

        let gv = GlobalVariables::default();
        for (half, reverted) in
            [(Half::NonRevertible, Err(LOG_AFTER_EMPTY)), (Half::Revertible, Ok(()))]
        {
            let mut fields = PublicFields::new();
            fields.private_log(half, 1, &[Fr::ONE]);
            let kernel = Kernel::new(TxKind::Public, &fields.0).expect("ok");
            let encode = |revert_code| {
                let result = TxSimulationResult { revert_code, ..Default::default() };
                public_effect(&kernel, &result, &gv, None, &mut Vec::new()).map(|_| ())
            };
            assert_eq!(encode(RevertCode::Ok), Err(LOG_AFTER_EMPTY));
            assert_eq!(encode(RevertCode::AppLogicReverted), reverted);
        }
    }

    const EXPIRED: EpochError = EpochError::Mismatch("a transaction that expired before its block");
    const TOO_MUCH_GAS: EpochError =
        EpochError::Mismatch("a transaction's L2 gas limit above the processable");
    const AFTER_LENGTH: EpochError =
        EpochError::Mismatch("a private log with a field after its length");
    const MAX_L2_GAS: u32 = MAX_PROCESSABLE_L2_GAS as u32;
    const LOG_FIELDS: usize = aztec_core::constants::generated::PRIVATE_LOG_SIZE_IN_FIELDS as usize;

    /// Block `number` at timestamp 1,000.
    fn block_at(number: u32) -> GlobalVariables {
        GlobalVariables { block_number: number, timestamp: 1000, ..Default::default() }
    }

    /// Valid transactions of each kind for [`block_at`]: expiring at its timestamp, with an L2 gas
    /// limit of `MAX_PROCESSABLE_L2_GAS`, a private log of 3 fields in each half, the
    /// revertible one in slot 1.
    fn valid() -> (PrivateFields, PublicFields) {
        let log = [1, 2, 3].map(Fr::from_u64);
        let mut private = PrivateFields::new();
        private.expiration(1000);
        private.l2_gas_limit(MAX_L2_GAS);
        private.private_log(0, &log);
        let mut public = PublicFields::new();
        public.expiration(1000);
        public.l2_gas_limit(MAX_L2_GAS);
        public.private_log(Half::NonRevertible, 0, &log);
        public.private_log(Half::Revertible, 1, &log);
        (private, public)
    }

    fn private_validity(fields: &PrivateFields, number: u32) -> Result<(), EpochError> {
        check_validity(&Kernel::new(TxKind::Private, &fields.0)?, &block_at(number))
    }

    fn public_validity(fields: &PublicFields, number: u32) -> Result<(), EpochError> {
        check_validity(&Kernel::new(TxKind::Public, &fields.0)?, &block_at(number))
    }

    #[test]
    fn a_transaction_that_expired_before_its_block_is_rejected_except_in_block_1() {
        let (mut private, mut public) = valid();
        assert_eq!(private_validity(&private, 10), Ok(()));
        assert_eq!(public_validity(&public, 10), Ok(()));
        private.expiration(999);
        public.expiration(999);
        assert_eq!(private_validity(&private, 10), Err(EXPIRED));
        assert_eq!(public_validity(&public, 10), Err(EXPIRED));
        assert_eq!(private_validity(&private, 1), Ok(()));
        assert_eq!(public_validity(&public, 1), Ok(()));
    }

    #[test]
    fn an_l2_gas_limit_above_the_processable_is_rejected() {
        let (mut private, mut public) = valid();
        private.l2_gas_limit(MAX_L2_GAS + 1);
        public.l2_gas_limit(MAX_L2_GAS + 1);
        assert_eq!(private_validity(&private, 10), Err(TOO_MUCH_GAS));
        assert_eq!(public_validity(&public, 10), Err(TOO_MUCH_GAS));
    }

    /// In the slot of a log and in an empty one, in a private-only transaction and in each half of
    /// a public one.
    #[test]
    fn a_private_log_field_after_its_length_is_rejected() {
        for (slot, i) in [(0, 3), (0, 15), (1, 0), (63, 15)] {
            let (mut private, _) = valid();
            private.private_log_field(slot, i, Fr::ONE);
            assert_eq!(private_validity(&private, 10), Err(AFTER_LENGTH), "{slot}, {i}");
        }
        for half in [Half::NonRevertible, Half::Revertible] {
            for (slot, i) in [(0, 3), (1, 3), (2, 0)] {
                let (_, mut public) = valid();
                public.private_log_field(half, slot, i, Fr::ONE);
                assert_eq!(public_validity(&public, 10), Err(AFTER_LENGTH), "{slot}, {i}");
            }
        }
    }

    #[test]
    fn a_private_log_longer_than_its_fields_is_rejected() {
        let (mut private, _) = valid();
        private.private_log_length(0, LOG_FIELDS as u64);
        private.private_log_field(0, LOG_FIELDS - 1, Fr::ONE);
        assert_eq!(private_validity(&private, 10), Ok(()));
        private.private_log_length(0, LOG_FIELDS as u64 + 1);
        assert_eq!(
            private_validity(&private, 10),
            Err(EpochError::Mismatch("a private log longer than a log's fields"))
        );
    }

    /// The transition applies the rules to every transaction of both kinds, before its effects.
    #[test]
    fn the_transition_rejects_a_transaction_that_breaks_a_rule() {
        let mut fields = tx(Fr::from_u64(300));
        fields.l2_gas_limit(MAX_L2_GAS + 1);
        assert_eq!(transition(100, &fields).err(), Some(TOO_MUCH_GAS));

        let (start, mut header) = world(100);
        header.checkpoints[0].blocks[0].txs = alloc::vec![TxKind::Public];
        let mut fields = PublicFields::new();
        fields.anchor(3, Fr::from_u64(7003));
        fields.private_log_field(Half::Revertible, 5, 0, Fr::ONE);
        let mut txs = [TxIn {
            kernel: Kernel::new(TxKind::Public, &fields.0).expect("ok"),
            class_log: None,
            simulation: None,
        }];
        let mut env = Recorder { stream: Vec::new(), start };
        assert_eq!(run(&header, &mut txs, &mut env, &InPlace).err(), Some(AFTER_LENGTH));
    }

    #[test]
    fn an_existing_nullifier_is_rejected() {
        let result = transition(100, &tx(Fr::from_u64(500)));
        assert_eq!(
            result.err(),
            Some(EpochError::Mismatch("a private-only transaction's nullifier exists"))
        );
    }

    #[test]
    fn a_balance_below_the_fee_is_rejected() {
        let result = transition(29, &tx(Fr::from_u64(300)));
        assert_eq!(result.err(), Some(EpochError::Mismatch("a fee payer's balance below the fee")));
    }

    #[test]
    fn an_anchor_outside_the_archive_or_with_another_header_is_rejected() {
        let anchor = EpochError::Mismatch("a transaction's anchor block");
        let mut fields = tx(Fr::from_u64(300));
        fields.anchor(PREVIOUS + 1, Fr::from_u64(1));
        assert_eq!(transition(100, &fields).err(), Some(anchor));
        fields.anchor(3, Fr::from_u64(7004));
        assert_eq!(transition(100, &fields).err(), Some(anchor));
    }
}
