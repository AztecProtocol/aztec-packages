//! The epoch's state transition: the world-state trees and the archive, from the block before the
//! epoch to its last block.
//!
//! 1. **Start.** The previous block's header must be the last leaf of the archive whose root is
//!    `previous_archive_root`; its state reference is where the four trees start.
//! 2. **Each block** appends its L1-to-L2 messages, then runs its transactions, each after its
//!    anchor check: the anchor block's header hash, which the tx base computed, must be the
//!    archive's leaf at the anchor's number, an earlier block.
//!    - A private-only transaction inserts its nullifiers (none may exist) and appends its note
//!      hashes, both padded to the per-transaction maximum, and pays its fee from its fee payer's
//!      balance, which must cover it.
//!    - A public transaction is simulated on the trees.
//! 3. **Each block's end** computes the four roots, builds the header (its blob sponge hash and tx
//!    effects tree root are hints), hashes it and appends the hash to the archive.
//!
//! The trees check every read against the roots they start from; their witness, and each public
//! transaction's simulation, come from an [`Env`].

use alloc::vec::Vec;

use avm_sim_core::constants::{
    ARCHIVE_HEIGHT, FEE_JUICE_ADDRESS, MAX_NOTE_HASHES_PER_TX, MAX_NULLIFIERS_PER_TX,
};
use avm_sim_core::errors::DbError;
use avm_sim_core::hashing::{compute_leaf_slot, fee_juice_balance_slot};
use avm_sim_core::trees::{MERKLE, PartialTree, Permutations, Witness, WitnessReplay, WorldTrees};
use avm_sim_core::types::{
    AppendOnlyTreeSnapshot, GasFees, MerkleTreeId, RevertCode, TxSimulationResult,
};
use avm_sim_core::{BatchBytecodes, SimulationError, simulate_fast_in_batch};
use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::Advisor;
use avm_sim_guest::db_answers::Replay;
use avm_sim_guest::{GuestError, GuestInput};

use crate::EpochError;
use crate::header::BlockHeader;
use crate::input::Header;
use crate::kernel::{Half, Kernel};
use crate::tie;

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
        input: &GuestInput<'_>,
        trees: &mut WorldTrees,
        bytecodes: &mut BatchBytecodes,
        advisor: &dyn Advisor,
    ) -> Result<TxSimulationResult, EpochError>;
}

/// A transaction as the transition takes it: its verified kernel output and, for a public one,
/// its simulation input.
pub struct TxIn<'a> {
    pub kernel: Kernel<'a>,
    pub simulation: Option<GuestInput<'a>>,
}

/// What the transition computed.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct Transition {
    /// Each block's header, in order.
    pub headers: Vec<BlockHeader>,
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
}

fn first_touch(trees: &WorldTrees, archive: &PartialTree<Fr>) -> u64 {
    trees.permutations().iter().map(|p| p.first_touch).sum::<u64>()
        + archive.permutations().first_touch
}

/// Runs the transition of `header`'s blocks, whose transactions are `txs`.
pub fn run<E: Env>(
    header: &Header,
    txs: &[TxIn<'_>],
    env: &mut E,
    advisor: &dyn Advisor,
) -> Result<Transition, EpochError> {
    let previous = &header.previous_block;
    let previous_number = u64::from(previous.global_variables.block_number);
    let mut archive = PartialTree::<Fr>::new(
        MerkleTreeId::Archive,
        ARCHIVE_HEIGHT,
        MERKLE,
        AppendOnlyTreeSnapshot {
            root: header.hints.previous_archive_root,
            next_available_leaf_index: previous_number + 1,
        },
    );
    if archive.read(previous_number, &mut env.witness())? != previous.hash() {
        return Err(EpochError::Mismatch("the previous block's header"));
    }
    let mut trees = WorldTrees::new(&previous.state);
    let mut bytecodes = BatchBytecodes::new();
    let mut transition = Transition::default();
    let mut txs = txs.iter().enumerate();

    for block in header.blocks() {
        let gv = &block.global_variables;
        if u64::from(gv.block_number) != archive.next_index() {
            return Err(EpochError::Mismatch("a block's number"));
        }
        for message in &block.l1_to_l2_messages {
            trees.l1_to_l2.append(*message, &mut env.witness())?;
        }
        let last_archive = archive.snapshot()?;

        let (mut fees, mut mana) = (Fr::ZERO, 0u64);
        for _ in &block.txs {
            let (index, tx) =
                txs.next().ok_or(EpochError::Input("fewer transactions than blocks hold"))?;
            let before = first_touch(&trees, &archive);
            let anchor = u64::from(tx.kernel.anchor_block_number()?);
            if anchor >= archive.next_index()
                || archive.read(anchor, &mut env.witness())? != tx.kernel.anchor_block_header_hash()
            {
                return Err(EpochError::Mismatch("a transaction's anchor block"));
            }
            let (fee, l2_gas) = match &tx.simulation {
                None => private_only(&mut trees, &tx.kernel, &gv.gas_fees, &mut env.witness())?,
                Some(input) => {
                    let result = env.simulate(index, input, &mut trees, &mut bytecodes, advisor)?;
                    transition.reverted_txs += usize::from(result.revert_code != RevertCode::Ok);
                    (result.public_tx_effect.transaction_fee, result.gas_used.billed_gas.l2_gas)
                }
            };
            fees += fee;
            mana += u64::from(l2_gas);
            transition.tx_first_touch.push(first_touch(&trees, &archive) - before);
        }

        let header = BlockHeader {
            last_archive,
            state: trees.snapshots()?,
            sponge_blob_hash: block.sponge_blob_hash,
            tx_effects_tree_root: block.tx_effects_tree_root,
            global_variables: gv.clone(),
            total_fees: fees,
            total_mana_used: Fr::from_u64(mana),
        };
        archive.append(header.hash(), &mut env.witness())?;
        transition.headers.push(header);
    }
    if txs.next().is_some() {
        return Err(EpochError::Input("more transactions than blocks hold"));
    }

    transition.new_archive_root = archive.root()?;
    let [a, b, c, d] = trees.permutations();
    transition.permutations = [a, b, c, d, archive.permutations()];
    transition.nodes = trees.node_count() + archive.node_count();
    Ok(transition)
}

/// A private-only transaction's tree changes, as the private tx base makes them; returns its fee
/// and its L2 gas used.
fn private_only<W: Witness>(
    trees: &mut WorldTrees,
    kernel: &Kernel<'_>,
    gas_fees: &GasFees,
    w: &mut W,
) -> Result<(Fr, u32), EpochError> {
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
    let slot = compute_leaf_slot(&FEE_JUICE_ADDRESS, &fee_juice_balance_slot(&fee_payer));
    let balance = trees.public_data.read_slot(&slot, w)?;
    if fee.gt(&balance) {
        return Err(EpochError::Mismatch("a fee payer's balance below the fee"));
    }
    trees.public_data.write_slot(&slot, &(balance - fee), w)?;
    Ok((fee, gas_used.l2_gas))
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
        input: &GuestInput<'_>,
        trees: &mut WorldTrees,
        bytecodes: &mut BatchBytecodes,
        advisor: &dyn Advisor,
    ) -> Result<TxSimulationResult, EpochError> {
        let mut contract_db = Replay::new(&input.db_answers.contract_db);
        let result = simulate_fast_in_batch(
            &mut contract_db,
            &mut trees.db(&mut self.witness),
            &input.config,
            &input.tx,
            &input.global_variables,
            &input.protocol_contracts,
            advisor,
            bytecodes,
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
mod tests {
    use avm_sim_core::constants::{
        NOTE_HASH_TREE_HEIGHT, NULLIFIER_TREE_HEIGHT, PUBLIC_DATA_TREE_HEIGHT,
    };
    use avm_sim_core::trees::{
        EagerTree, LeafPreimage, LoadedLeaves, NULLIFIER, NullifierLeaf, PUBLIC_DATA,
        PublicDataLeaf, Recording, TreeError, WitnessSource,
    };
    use avm_sim_core::types::{
        GlobalVariables, IndexedLeaf, NullifierLeafValue, PublicDataLeafValue, TreeSnapshots,
    };
    use avm_sim_crypto::advice::InPlace;

    use super::*;
    use crate::input::{Block, Checkpoint};
    use crate::kernel::{PrivateFields, TxKind};

    /// Whole trees at the epoch's start: since a first touch is of an untouched subtree, their
    /// start state is a valid witness throughout.
    struct Start {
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

    struct Recorder {
        stream: Vec<u64>,
        start: Start,
    }

    impl Env for Recorder {
        type Witness<'w> = Recording<'w, &'w mut Start>;

        fn witness(&mut self) -> Recording<'_, &mut Start> {
            Recording { out: &mut self.stream, source: &mut self.start }
        }

        fn simulate(
            &mut self,
            _: usize,
            _: &GuestInput<'_>,
            _: &mut WorldTrees,
            _: &mut BatchBytecodes,
            _: &dyn Advisor,
        ) -> Result<TxSimulationResult, EpochError> {
            unreachable!("no public transactions here")
        }
    }

    const PREVIOUS: u32 = 9;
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
    fn world(balance: u64) -> (Start, Header) {
        let mut note_hash =
            EagerTree::new(MerkleTreeId::NoteHashTree, NOTE_HASH_TREE_HEIGHT, MERKLE);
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
        let l1_to_l2 = EagerTree::new(MerkleTreeId::L1ToL2MessageTree, 36, MERKLE);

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
            format_version: crate::input::FORMAT_VERSION,
            constants: Default::default(),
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
                ..Default::default()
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
        let txs = [TxIn { kernel: Kernel::new(TxKind::Private, &fields.0)?, simulation: None }];
        let mut env = Recorder { stream: Vec::new(), start };
        let transition = run(&header, &txs, &mut env, &InPlace)?;
        Ok((transition, env.start))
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
