//! What the builder derives from a transaction's kernel output: the AVM's [`Tx`] a public
//! transaction is simulated with, field by field as [`aztec_epoch::tie::check`] checks it, and
//! the contract deployment data its logs carry.

use std::collections::BTreeMap;

use aztec_core::constants::MAX_ENQUEUED_CALLS_PER_TX;
use aztec_core::types::{
    AccumulatedData, ContractClassLog, ContractDeploymentData, GasFees, PrivateLog,
    PublicCallRequest, PublicCallRequestWithCalldata, Tx,
};
use aztec_crypto::{Fr, FrKey};
use aztec_epoch::EpochError;
use aztec_epoch::kernel::{Half, Kernel};
use aztec_epoch::tie::effective_gas_fees;

use crate::inputs::TxInput;

/// A tx hash as the AVM's `Tx` holds it: `0x` and 64 hexadecimal digits.
pub fn tx_hash_string(hash: &Fr) -> String {
    let digits: String = hash.to_be_bytes().iter().map(|b| format!("{b:02x}")).collect();
    format!("0x{digits}")
}

fn same_half(a: Half, b: Half) -> bool {
    matches!(
        (a, b),
        (Half::NonRevertible, Half::NonRevertible) | (Half::Revertible, Half::Revertible)
    )
}

/// The kernel's non-empty entries: those before the first zero.
fn leading_nonzero(padded: &[Fr]) -> Vec<Fr> {
    padded.iter().copied().take_while(|f| !f.is_zero()).collect()
}

/// The public transaction `kernel` as the AVM takes it in a block whose gas fees are `gas_fees`,
/// with its enqueued calls' calldata from `tx` (matched to the call requests by their hash) and
/// its contract deployment data: the private logs of each half, and the contract class log with
/// the fields `tx` gives, in the half the kernel has it in (the non-revertible one first, as the
/// effect takes it).
pub fn public_tx(kernel: &Kernel<'_>, gas_fees: &GasFees, tx: &TxInput) -> Result<Tx, EpochError> {
    let calldata: BTreeMap<FrKey, &[Fr]> =
        tx.calldata.iter().map(|c| (c.hash.key(), c.values.as_slice())).collect();
    let call = |request: PublicCallRequest| {
        calldata
            .get(&request.calldata_hash.key())
            .map(|values| PublicCallRequestWithCalldata { request, calldata: values.to_vec() })
            .ok_or(EpochError::Input("an enqueued call's calldata is missing"))
    };
    let calls = |half: Half| {
        let mut calls = Vec::new();
        for i in 0..MAX_ENQUEUED_CALLS_PER_TX {
            let request = kernel.public_call_request(Some(half), i);
            if request == PublicCallRequest::default() {
                break;
            }
            calls.push(call(request)?);
        }
        Ok::<_, EpochError>(calls)
    };
    let teardown = kernel.public_call_request(None, 0);
    let teardown_enqueued_call =
        (teardown != PublicCallRequest::default()).then(|| call(teardown)).transpose()?;

    let accumulated = |half: Half| AccumulatedData {
        note_hashes: leading_nonzero(kernel.note_hashes(half)),
        nullifiers: leading_nonzero(kernel.nullifiers(half)),
        l2_to_l1_messages: kernel.l2_to_l1_msgs(half).collect(),
    };
    let class_log_half = [Half::NonRevertible, Half::Revertible]
        .into_iter()
        .map(|half| kernel.contract_class_log(half).map(|log| log.map(|log| (half, log))))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .next();
    let deployment = |half: Half| -> Result<ContractDeploymentData, EpochError> {
        let contract_class_logs = match (&class_log_half, &tx.contract_class_log) {
            (Some((at, log)), Some(fields)) if same_half(*at, half) => vec![ContractClassLog {
                contract_address: log.contract_address,
                fields: fields.clone(),
                emitted_length: log.length,
            }],
            _ => Vec::new(),
        };
        let private_logs = kernel
            .private_logs(half)?
            .into_iter()
            .map(|fields| PrivateLog {
                fields: fields.to_vec(),
                emitted_length: fields.len() as u32,
            })
            .collect();
        Ok(ContractDeploymentData { contract_class_logs, private_logs })
    };

    let gas_settings = kernel.gas_settings()?;
    Ok(Tx {
        hash: tx_hash_string(&kernel.tx_hash()),
        effective_gas_fees: effective_gas_fees(gas_fees, &gas_settings)?,
        gas_settings,
        non_revertible_contract_deployment_data: deployment(Half::NonRevertible)?,
        revertible_contract_deployment_data: deployment(Half::Revertible)?,
        non_revertible_accumulated_data: accumulated(Half::NonRevertible),
        revertible_accumulated_data: accumulated(Half::Revertible),
        setup_enqueued_calls: calls(Half::NonRevertible)?,
        app_logic_enqueued_calls: calls(Half::Revertible)?,
        teardown_enqueued_call,
        gas_used_by_private: kernel.gas_used()?,
        fee_payer: kernel.fee_payer(),
    })
}
