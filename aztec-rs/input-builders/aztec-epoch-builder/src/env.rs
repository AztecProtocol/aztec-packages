//! The recording [`Env`]: what the epoch program replays in the zkVM, recorded as the host runs
//! it. The trees' witness comes from a [`StartState`] and is written to a tape of words, and each
//! public transaction is simulated on the epoch's trees with a [`ContractView`] whose answers are
//! recorded in the order of the queries, as the program's contract DB replays them.

use std::cell::RefCell;

use avm_guest::GuestError;
use avm_guest::PublicSimulationInput;
use avm_guest::codec;
use avm_guest::db_answers::Recorder;
use avm_simulator::db::MerkleDb;
use avm_simulator::errors::DbError;
use avm_simulator::{BatchCache, TreesDb, simulate_fast_in_batch};
use aztec_core::trees::{
    LeafPreimage, LoadedLeaves, Recording, TreeError, Witness, WitnessSource, WorldTrees,
};
use aztec_core::types::{MerkleTreeId, TreeSnapshots, TxSimulationResult};
use aztec_crypto::Fr;
use aztec_crypto::advice::Advisor;
use aztec_epoch::EpochError;
use aztec_epoch::state::{Env, simulation_error};

use crate::contracts::{ContractView, EpochContracts};
use crate::seed::{ContractBase, StartState, public_data_value};

/// Records the witness and the public transactions' contract DB answers of the epoch's blocks.
pub struct RecordingEnv<'a> {
    /// The witness tape of the step being run, which the caller takes after each step.
    pub stream: Vec<u64>,
    /// The contract DB answers of each public transaction simulated since the caller last took
    /// them, in order.
    pub answers: Vec<Vec<u64>>,
    /// The first cause the contract DB gave of a failed query.
    pub error: RefCell<Option<String>>,
    start: &'a mut dyn StartState,
    base: &'a mut dyn ContractBase,
    contracts: &'a mut EpochContracts,
}

impl<'a> RecordingEnv<'a> {
    pub fn new(
        start: &'a mut dyn StartState,
        base: &'a mut dyn ContractBase,
        contracts: &'a mut EpochContracts,
    ) -> RecordingEnv<'a> {
        RecordingEnv {
            stream: Vec::new(),
            answers: Vec::new(),
            error: RefCell::new(None),
            start,
            base,
            contracts,
        }
    }
}

/// A start state that several holders borrow in turn.
struct SharedStart<'a, 'b>(&'a RefCell<&'b mut dyn StartState>);

impl WitnessSource for SharedStart<'_, '_> {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        self.0.borrow_mut().low_leaf_index(tree, key, loaded)
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        self.0.borrow_mut().leaf(tree, index)
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        self.0.borrow_mut().siblings(tree, index, out)
    }
}

/// The simulation's trees, which the contract DB also reads.
struct SharedTrees<'a, 'b, W>(&'a RefCell<TreesDb<'b, W>>);

impl<W: Witness> MerkleDb for SharedTrees<'_, '_, W> {
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError> {
        self.0.borrow_mut().tree_roots()
    }
    fn public_data_read(&mut self, leaf_slot: &Fr) -> Result<Fr, DbError> {
        self.0.borrow_mut().public_data_read(leaf_slot)
    }
    fn public_data_write(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError> {
        self.0.borrow_mut().public_data_write(leaf_slot, value)
    }
    fn nullifier_exists(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        self.0.borrow_mut().nullifier_exists(siloed_nullifier)
    }
    fn nullifier_insert(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        self.0.borrow_mut().nullifier_insert(siloed_nullifier)
    }
    fn leaf_value(&mut self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        self.0.borrow_mut().leaf_value(tree, leaf_index)
    }
    fn note_hash_append(&mut self, unique_note_hash: &Fr) -> Result<(), DbError> {
        self.0.borrow_mut().note_hash_append(unique_note_hash)
    }
    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError> {
        self.0.borrow_mut().pad_tree(tree, num_leaves)
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        self.0.borrow_mut().create_checkpoint()
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        self.0.borrow_mut().commit_checkpoint()
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        self.0.borrow_mut().revert_checkpoint()
    }
    fn checkpoint_id(&self) -> u32 {
        self.0.borrow().checkpoint_id()
    }
}

impl Env for RecordingEnv<'_> {
    type Witness<'w>
        = Recording<'w, &'w mut dyn StartState>
    where
        Self: 'w;

    fn witness(&mut self) -> Recording<'_, &mut dyn StartState> {
        Recording { out: &mut self.stream, source: &mut *self.start }
    }

    fn simulate(
        &mut self,
        _: usize,
        input: &PublicSimulationInput<'_>,
        trees: &mut WorldTrees,
        batch: &mut BatchCache,
        advisor: &dyn Advisor,
    ) -> Result<TxSimulationResult, EpochError> {
        let start: RefCell<&mut dyn StartState> = RefCell::new(&mut *self.start);
        let mut witness = Recording { out: &mut self.stream, source: SharedStart(&start) };
        let db = RefCell::new(TreesDb::new(trees, &mut witness));
        let base: RefCell<&mut dyn ContractBase> = RefCell::new(&mut *self.base);
        let peek = |slot: &Fr| -> Result<Fr, TreeError> {
            let db = db.borrow();
            public_data_value(&*db.trees, &mut **start.borrow_mut(), slot)
        };
        let view = ContractView {
            contracts: &mut *self.contracts,
            base: &base,
            peek: &peek,
            timestamp: input.global_variables.timestamp,
            error: &self.error,
        };
        let mut contract_db = Recorder::new(view);
        let result = simulate_fast_in_batch(
            &mut contract_db,
            &mut SharedTrees(&db),
            &input.config,
            &input.tx,
            &input.global_variables,
            &input.protocol_contracts,
            advisor,
            batch,
        );
        let result = result.map_err(simulation_error)?;
        let answers = contract_db
            .answers()
            .map_err(|_: codec::Error| EpochError::Simulation(GuestError::Encoding))?;
        self.answers.push(answers);
        Ok(result)
    }
}
