//! Transaction-level execution: private side effects, the setup, app-logic and teardown phases,
//! fee payment and tree padding.

use avm_sim_crypto::Fr;

use crate::constants::{
    FEE_JUICE_ADDRESS, MAX_L2_TO_L1_MSGS_PER_TX, MAX_NOTE_HASHES_PER_TX, MAX_NULLIFIERS_PER_TX,
};
use crate::context::CallResult;
use crate::db::{ContractDb, LowLevelMerkleDb};
use crate::errors::SimulationError;
use crate::execution::{EnqueuedCall, Machine};
use crate::hashing::fee_juice_balance_slot;
use crate::types::{AccumulatedData, Gas, GasUsed, PublicCallRequestWithCalldata, RevertCode, Tx};

pub struct TxOutcome {
    pub gas_used: GasUsed,
    pub revert_code: RevertCode,
    pub transaction_fee: Fr,
}

fn wrapping_add(a: Gas, b: Gas) -> Gas {
    Gas { l2_gas: a.l2_gas.wrapping_add(b.l2_gas), da_gas: a.da_gas.wrapping_add(b.da_gas) }
}

fn wrapping_sub(a: Gas, b: Gas) -> Gas {
    Gas { l2_gas: a.l2_gas.wrapping_sub(b.l2_gas), da_gas: a.da_gas.wrapping_sub(b.da_gas) }
}

/// Inserts the side effects of the private part of the transaction. `false` if a per-transaction
/// limit is reached.
fn insert_private_side_effects<C: ContractDb, M: LowLevelMerkleDb>(
    m: &mut Machine<'_, C, M>,
    data: &AccumulatedData,
    revertible: bool,
) -> Result<bool, SimulationError> {
    for nullifier in &data.nullifiers {
        if m.world.nullifier_count() == MAX_NULLIFIERS_PER_TX {
            return Ok(false);
        }
        if !m.world.siloed_nullifier_write(nullifier)? {
            return Err(SimulationError::NullifierCollision);
        }
    }
    for note_hash in &data.note_hashes {
        if m.world.note_hash_count() == MAX_NOTE_HASHES_PER_TX {
            return Ok(false);
        }
        if revertible {
            m.world.siloed_note_hash_write(note_hash)?;
        } else {
            m.world.unique_note_hash_write(note_hash)?;
        }
    }
    for message in &data.l2_to_l1_messages {
        if m.world.side_effects().l2_to_l1_messages.len() == MAX_L2_TO_L1_MSGS_PER_TX {
            return Ok(false);
        }
        m.world.add_l2_to_l1_message(*message);
    }
    Ok(true)
}

fn execute_call<'tx, C: ContractDb, M: LowLevelMerkleDb>(
    m: &mut Machine<'tx, C, M>,
    call: &'tx PublicCallRequestWithCalldata,
    transaction_fee: Fr,
    gas_limit: Gas,
    gas_used: Gas,
) -> Result<CallResult, SimulationError> {
    m.execute(EnqueuedCall {
        address: call.request.contract_address,
        msg_sender: call.request.msg_sender,
        transaction_fee,
        is_static: call.request.is_static_call,
        calldata: &call.calldata,
        gas_limit,
        gas_used,
    })
}

pub fn execute_tx<'tx, C: ContractDb, M: LowLevelMerkleDb>(
    m: &mut Machine<'tx, C, M>,
    tx: &'tx Tx,
    skip_fee_enforcement: bool,
) -> Result<TxOutcome, SimulationError> {
    let gas_limit = tx.gas_settings.gas_limits;
    let teardown_gas_limit = tx.gas_settings.teardown_gas_limits;
    let mut gas_used = tx.gas_used_by_private;
    let mut revert_code = RevertCode::Ok;

    if !insert_private_side_effects(m, &tx.non_revertible_accumulated_data, false)? {
        return Err(SimulationError::NonRevertibleInsertionFailed);
    }
    m.contract_db.add_contracts(&tx.non_revertible_contract_deployment_data)?;

    for call in &tx.setup_enqueued_calls {
        let result = execute_call(m, call, Fr::ZERO, gas_limit, gas_used)?;
        gas_used = result.gas_used;
        if !result.success {
            return Err(SimulationError::SetupFailed);
        }
    }

    m.world.create_checkpoint()?;
    m.contract_db.create_checkpoint()?;

    let app_logic_reverted = 'app_logic: {
        if !insert_private_side_effects(m, &tx.revertible_accumulated_data, true)? {
            break 'app_logic true;
        }
        m.contract_db.add_contracts(&tx.revertible_contract_deployment_data)?;
        for call in &tx.app_logic_enqueued_calls {
            let result = execute_call(m, call, Fr::ZERO, gas_limit, gas_used)?;
            gas_used = result.gas_used;
            if !result.success {
                break 'app_logic true;
            }
        }
        false
    };
    if app_logic_reverted {
        revert_code = RevertCode::AppLogicReverted;
        m.world.revert_checkpoint()?;
        m.contract_db.revert_checkpoint()?;
        m.world.create_checkpoint()?;
        m.contract_db.create_checkpoint()?;
    }

    let fees = &tx.effective_gas_fees;
    let fee = Fr::from_u128(fees.fee_per_da_gas) * Fr::from_u64(u64::from(gas_used.da_gas))
        + Fr::from_u128(fees.fee_per_l2_gas) * Fr::from_u64(u64::from(gas_used.l2_gas));

    let mut teardown_gas_used = Gas::default();
    let teardown_succeeded = match &tx.teardown_enqueued_call {
        None => true,
        Some(call) => {
            let result = execute_call(m, call, fee, teardown_gas_limit, Gas::default())?;
            teardown_gas_used = result.gas_used;
            result.success
        }
    };
    if teardown_succeeded {
        m.world.commit_checkpoint()?;
        m.contract_db.commit_checkpoint()?;
    } else {
        revert_code = if revert_code == RevertCode::AppLogicReverted {
            RevertCode::BothReverted
        } else {
            RevertCode::TeardownReverted
        };
        m.world.revert_checkpoint()?;
        m.contract_db.revert_checkpoint()?;
    }

    pay_fee(m, tx, &fee, skip_fee_enforcement)?;
    m.world.pad_trees()?;

    let total_gas = match tx.teardown_enqueued_call {
        Some(_) => wrapping_add(gas_used, wrapping_sub(teardown_gas_used, teardown_gas_limit)),
        None => gas_used,
    };
    Ok(TxOutcome {
        gas_used: GasUsed {
            total_gas,
            teardown_gas: teardown_gas_used,
            public_gas: wrapping_sub(
                wrapping_add(gas_used, teardown_gas_used),
                tx.gas_used_by_private,
            ),
            billed_gas: gas_used,
        },
        revert_code,
        transaction_fee: fee,
    })
}

/// Deducts the fee from the fee payer's fee juice balance.
fn pay_fee<C: ContractDb, M: LowLevelMerkleDb>(
    m: &mut Machine<'_, C, M>,
    tx: &Tx,
    fee: &Fr,
    skip_fee_enforcement: bool,
) -> Result<(), SimulationError> {
    if tx.fee_payer.is_zero() {
        return if skip_fee_enforcement { Ok(()) } else { Err(SimulationError::ZeroFeePayer) };
    }
    let slot = fee_juice_balance_slot(&tx.fee_payer);
    let mut balance = m.world.storage_read(&FEE_JUICE_ADDRESS, &slot)?;
    if fee.gt(&balance) {
        if !skip_fee_enforcement {
            return Err(SimulationError::InsufficientFeePayerBalance);
        }
        balance = *fee;
    }
    m.world.storage_write(&FEE_JUICE_ADDRESS, &slot, &(balance - *fee), true)?;
    Ok(())
}
