//! The public API: simulate a transaction and collect its result and public inputs.

use aztec_crypto::Fr;
use aztec_crypto::advice::{Advisor, InPlace};

use crate::contracts::BatchBytecodes;
use crate::db::{ContractDb, MerkleDb};
use crate::errors::SimulationError;
use crate::execution::Machine;
use crate::hinted_db::{HintedContractDb, HintedMerkleDb};
use crate::tx_execution::execute_tx;
use crate::world_state::SideEffects;
use aztec_core::constants::{
    MAX_ENQUEUED_CALLS_PER_TX, MAX_L2_TO_L1_MSGS_PER_TX, MAX_NOTE_HASHES_PER_TX,
    MAX_NULLIFIERS_PER_TX,
};
use aztec_core::fixed_vec::FixedVec;
use aztec_core::hashing::HashMemo;
use aztec_core::types::{
    AccumulatedData, AvmAccumulatedData, AvmAccumulatedDataArrayLengths, ExecutionHints,
    GlobalVariables, PrivateToAvmAccumulatedData, PrivateToAvmAccumulatedDataArrayLengths,
    ProtocolContracts, PublicCallRequestArrayLengths, PublicInputs, PublicTxEffect, RevertCode,
    SimulationConfig, TreeSnapshots, Tx, TxSimulationResult,
};

fn exceeds_limits(data: &AccumulatedData) -> bool {
    data.note_hashes.len() > MAX_NOTE_HASHES_PER_TX
        || data.nullifiers.len() > MAX_NULLIFIERS_PER_TX
        || data.l2_to_l1_messages.len() > MAX_L2_TO_L1_MSGS_PER_TX
}

fn private_data(
    data: &AccumulatedData,
) -> Result<(PrivateToAvmAccumulatedDataArrayLengths, PrivateToAvmAccumulatedData), SimulationError>
{
    let too_many = SimulationError::Assertion("too many side effects from private");
    Ok((
        PrivateToAvmAccumulatedDataArrayLengths {
            note_hashes: data.note_hashes.len() as u32,
            nullifiers: data.nullifiers.len() as u32,
            l2_to_l1_msgs: data.l2_to_l1_messages.len() as u32,
        },
        PrivateToAvmAccumulatedData {
            note_hashes: FixedVec::padded(&data.note_hashes).ok_or(too_many)?,
            nullifiers: FixedVec::padded(&data.nullifiers).ok_or(too_many)?,
            l2_to_l1_msgs: FixedVec::padded(&data.l2_to_l1_messages).ok_or(too_many)?,
        },
    ))
}

/// Checks the limits the public inputs impose on the transaction.
fn validate_tx(tx: &Tx) -> Result<(), SimulationError> {
    if tx.setup_enqueued_calls.len() > MAX_ENQUEUED_CALLS_PER_TX
        || tx.app_logic_enqueued_calls.len() > MAX_ENQUEUED_CALLS_PER_TX
    {
        return Err(SimulationError::Assertion("too many enqueued calls"));
    }
    if exceeds_limits(&tx.non_revertible_accumulated_data)
        || exceeds_limits(&tx.revertible_accumulated_data)
    {
        return Err(SimulationError::Assertion("too many side effects from private"));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_public_inputs(
    tx: &Tx,
    global_variables: &GlobalVariables,
    protocol_contracts: &ProtocolContracts,
    prover_id: Fr,
    start_tree_snapshots: TreeSnapshots,
    end_tree_snapshots: TreeSnapshots,
    side_effects: &SideEffects,
    result: &TxSimulationResult,
) -> Result<PublicInputs, SimulationError> {
    let requests = |calls: &[aztec_core::types::PublicCallRequestWithCalldata]| {
        let requests: alloc::vec::Vec<_> = calls.iter().map(|c| c.request).collect();
        FixedVec::padded(&requests).ok_or(SimulationError::Assertion("too many enqueued calls"))
    };
    let (nr_lengths, nr_data) = private_data(&tx.non_revertible_accumulated_data)?;
    let (r_lengths, r_data) = private_data(&tx.revertible_accumulated_data)?;
    let too_many = SimulationError::Assertion("too many side effects");
    let public_data_writes = side_effects.public_data_writes();
    Ok(PublicInputs {
        global_variables: global_variables.clone(),
        protocol_contracts: protocol_contracts.clone(),
        start_tree_snapshots,
        start_gas_used: tx.gas_used_by_private,
        gas_settings: tx.gas_settings,
        effective_gas_fees: tx.effective_gas_fees,
        fee_payer: tx.fee_payer,
        prover_id,
        public_call_request_array_lengths: PublicCallRequestArrayLengths {
            setup_calls: tx.setup_enqueued_calls.len() as u32,
            app_logic_calls: tx.app_logic_enqueued_calls.len() as u32,
            teardown_call: tx.teardown_enqueued_call.is_some(),
        },
        public_setup_call_requests: requests(&tx.setup_enqueued_calls)?,
        public_app_logic_call_requests: requests(&tx.app_logic_enqueued_calls)?,
        public_teardown_call_request: tx
            .teardown_enqueued_call
            .as_ref()
            .map(|c| c.request)
            .unwrap_or_default(),
        previous_non_revertible_accumulated_data_array_lengths: nr_lengths,
        previous_revertible_accumulated_data_array_lengths: r_lengths,
        previous_non_revertible_accumulated_data: nr_data,
        previous_revertible_accumulated_data: r_data,
        end_tree_snapshots,
        end_gas_used: result.gas_used.billed_gas,
        accumulated_data_array_lengths: AvmAccumulatedDataArrayLengths {
            note_hashes: side_effects.note_hashes.len() as u32,
            nullifiers: side_effects.nullifiers.len() as u32,
            l2_to_l1_msgs: side_effects.l2_to_l1_messages.len() as u32,
            public_data_writes: public_data_writes.len() as u32,
        },
        accumulated_data: AvmAccumulatedData {
            note_hashes: FixedVec::padded(&side_effects.note_hashes).ok_or(too_many)?,
            nullifiers: FixedVec::padded(&side_effects.nullifiers).ok_or(too_many)?,
            l2_to_l1_msgs: FixedVec::padded(&side_effects.l2_to_l1_messages).ok_or(too_many)?,
            public_logs: side_effects.flat_public_logs().ok_or(too_many)?,
            public_data_writes: FixedVec::padded(&public_data_writes).ok_or(too_many)?,
        },
        transaction_fee: result.public_tx_effect.transaction_fee,
        reverted: result.revert_code != RevertCode::Ok,
    })
}

/// Simulates a transaction against the given DBs. Values that are cheaper to check than to compute
/// (field inverses) come through `advisor`.
pub fn simulate_fast<C: ContractDb, M: MerkleDb>(
    contract_db: &mut C,
    merkle_db: &mut M,
    config: &SimulationConfig,
    tx: &Tx,
    global_variables: &GlobalVariables,
    protocol_contracts: &ProtocolContracts,
    advisor: &dyn Advisor,
) -> Result<TxSimulationResult, SimulationError> {
    simulate_fast_in_batch(
        contract_db,
        merkle_db,
        config,
        tx,
        global_variables,
        protocol_contracts,
        advisor,
        &mut BatchCache::default(),
    )
}

/// What the transactions of a batch, such as an epoch, share: the bytecodes they retrieved and the
/// hashes they computed. A transaction alone is a batch of one.
#[derive(Clone, Default)]
pub struct BatchCache {
    pub bytecodes: BatchBytecodes,
    pub hashes: HashMemo,
}

/// [`simulate_fast`] for a transaction of a batch, whose earlier transactions filled `batch`. It
/// retrieves the classes they did not from the contract DB, and adds them.
#[allow(clippy::too_many_arguments)]
pub fn simulate_fast_in_batch<C: ContractDb, M: MerkleDb>(
    contract_db: &mut C,
    merkle_db: &mut M,
    config: &SimulationConfig,
    tx: &Tx,
    global_variables: &GlobalVariables,
    protocol_contracts: &ProtocolContracts,
    advisor: &dyn Advisor,
    batch: &mut BatchCache,
) -> Result<TxSimulationResult, SimulationError> {
    let first_nullifier = *tx
        .non_revertible_accumulated_data
        .nullifiers
        .first()
        .ok_or(SimulationError::NoNonRevertibleNullifier)?;
    validate_tx(tx)?;
    // Only the public inputs need the roots, which a lazily hashing DB would compute here.
    let start_tree_snapshots =
        if config.collect_public_inputs { Some(merkle_db.tree_roots()?) } else { None };

    let world = crate::world_state::WorldState::new(merkle_db, first_nullifier);
    let mut machine =
        Machine::new(contract_db, world, batch, global_variables, protocol_contracts, advisor);
    let outcome = execute_tx(&mut machine, tx, config.skip_fee_enforcement)?;

    let end_tree_snapshots = match start_tree_snapshots {
        Some(start) => Some((start, machine.world.tree_roots()?)),
        None => None,
    };
    let side_effects = machine.world.side_effects();
    let mut result = TxSimulationResult {
        gas_used: outcome.gas_used,
        revert_code: outcome.revert_code,
        public_tx_effect: PublicTxEffect {
            transaction_fee: outcome.transaction_fee,
            note_hashes: side_effects.note_hashes.clone(),
            nullifiers: side_effects.nullifiers.clone(),
            l2_to_l1_msgs: side_effects.l2_to_l1_messages.clone(),
            public_logs: side_effects.public_logs.clone(),
            public_data_writes: side_effects.public_data_writes(),
        },
        public_inputs: None,
        instructions_executed: machine.instructions_executed,
    };
    if let Some((start_tree_snapshots, end_tree_snapshots)) = end_tree_snapshots {
        result.public_inputs = Some(build_public_inputs(
            tx,
            global_variables,
            protocol_contracts,
            config.prover_id,
            start_tree_snapshots,
            end_tree_snapshots,
            side_effects,
            &result,
        )?);
    }
    Ok(result)
}

/// Simulates the transaction of `hints` against DBs that answer from the hints, computing
/// everything in place.
pub fn simulate_fast_with_hinted_dbs(
    hints: &ExecutionHints,
    config: &SimulationConfig,
) -> Result<TxSimulationResult, SimulationError> {
    simulate_fast_with_hinted_dbs_and_advisor(hints, config, &InPlace)
}

/// [`simulate_fast_with_hinted_dbs`], with the values that are cheaper to check than to compute
/// coming through `advisor`.
pub fn simulate_fast_with_hinted_dbs_and_advisor(
    hints: &ExecutionHints,
    config: &SimulationConfig,
    advisor: &dyn Advisor,
) -> Result<TxSimulationResult, SimulationError> {
    let mut contract_db = HintedContractDb::new(hints);
    let mut merkle_db = HintedMerkleDb::new(hints);
    simulate_fast(
        &mut contract_db,
        &mut merkle_db,
        config,
        &hints.tx,
        &hints.global_variables,
        &hints.protocol_contracts,
        advisor,
    )
}
