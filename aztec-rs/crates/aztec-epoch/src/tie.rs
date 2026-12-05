//! Ties a public transaction's simulation input to its verified kernel output: what the protocol's
//! public tx base checks between the private kernel's output and the AVM's public inputs
//! (`public_tx_base_inputs_validator.nr`), here against the AVM's `Tx`, and the calldata of each
//! enqueued call against its request's calldata hash, which the simulator does not check.

use aztec_core::hashing::public_calldata_hash;
use aztec_core::types::{
    GasFees, GasSettings, PublicCallRequest, PublicCallRequestWithCalldata, Tx,
};
use aztec_crypto::Fr;

use crate::EpochError;
use crate::kernel::{Half, Kernel};

/// `compute_effective_gas_fees` (`tx_base/components/fees.nr`): the block's gas fees plus the
/// priority fees the transaction's settings allow. A transaction whose maximum fees are below the
/// block's gas fees is rejected, as `private_tail_validator.nr` rejects it.
pub fn effective_gas_fees(
    gas_fees: &GasFees,
    settings: &GasSettings,
) -> Result<GasFees, EpochError> {
    const LOW: EpochError = EpochError::Mismatch("max fees per gas below the block's gas fees");
    let max = &settings.max_fees_per_gas;
    let priority = &settings.max_priority_fees_per_gas;
    let da = max.fee_per_da_gas.checked_sub(gas_fees.fee_per_da_gas).ok_or(LOW)?;
    let l2 = max.fee_per_l2_gas.checked_sub(gas_fees.fee_per_l2_gas).ok_or(LOW)?;
    Ok(GasFees {
        fee_per_da_gas: gas_fees.fee_per_da_gas + priority.fee_per_da_gas.min(da),
        fee_per_l2_gas: gas_fees.fee_per_l2_gas + priority.fee_per_l2_gas.min(l2),
    })
}

/// The number of Poseidon2 permutations of a hash of `n` fields. With `pq1fr` the hashes this
/// counts (calldata, protocol contracts) are BLAKE3 hashes, so none.
pub fn permutations(n: usize) -> usize {
    if cfg!(feature = "pq1fr") { 0 } else { n.div_ceil(3).max(1) }
}

/// Checks `tx` against `kernel` and the block's gas fees, and returns the number of Poseidon2
/// permutations its calldata hashes took.
pub fn check(kernel: &Kernel<'_>, block_gas_fees: &GasFees, tx: &Tx) -> Result<usize, EpochError> {
    if parse_tx_hash(&tx.hash) != Some(kernel.tx_hash()) {
        return Err(EpochError::Mismatch("tx hash"));
    }
    let settings = kernel.gas_settings()?;
    if tx.gas_settings != settings {
        return Err(EpochError::Mismatch("gas settings"));
    }
    if tx.effective_gas_fees != effective_gas_fees(block_gas_fees, &settings)? {
        return Err(EpochError::Mismatch("effective gas fees"));
    }
    if tx.fee_payer != kernel.fee_payer() {
        return Err(EpochError::Mismatch("fee payer"));
    }
    if tx.gas_used_by_private != kernel.gas_used()? {
        return Err(EpochError::Mismatch("gas used by private"));
    }

    for (half, data, name) in [
        (Half::NonRevertible, &tx.non_revertible_accumulated_data, "non-revertible"),
        (Half::Revertible, &tx.revertible_accumulated_data, "revertible"),
    ] {
        if !padded_eq(kernel.note_hashes(half), &data.note_hashes) {
            return Err(EpochError::MismatchIn("note hashes", name));
        }
        if !padded_eq(kernel.nullifiers(half), &data.nullifiers) {
            return Err(EpochError::MismatchIn("nullifiers", name));
        }
        let msgs = &data.l2_to_l1_messages;
        let max = aztec_core::constants::MAX_L2_TO_L1_MSGS_PER_TX;
        if msgs.len() > max
            || (0..max)
                .any(|i| kernel.l2_to_l1_msg(half, i) != msgs.get(i).copied().unwrap_or_default())
        {
            return Err(EpochError::MismatchIn("L2 to L1 messages", name));
        }
    }

    let mut hashed = 0;
    for (half, calls, name) in [
        (Half::NonRevertible, &tx.setup_enqueued_calls, "setup"),
        (Half::Revertible, &tx.app_logic_enqueued_calls, "app logic"),
    ] {
        let max = aztec_core::constants::MAX_ENQUEUED_CALLS_PER_TX;
        if calls.len() > max
            || (0..max).any(|i| {
                kernel.public_call_request(Some(half), i)
                    != calls.get(i).map(|c| c.request).unwrap_or_default()
            })
        {
            return Err(EpochError::MismatchIn("public call requests", name));
        }
        for call in calls {
            hashed += check_calldata(call)?;
        }
    }
    let teardown = kernel.public_call_request(None, 0);
    match &tx.teardown_enqueued_call {
        Some(call) if call.request == teardown => hashed += check_calldata(call)?,
        None if teardown == PublicCallRequest::default() => {}
        _ => return Err(EpochError::MismatchIn("public call requests", "teardown")),
    }
    Ok(hashed)
}

/// Whether `padded`, a kernel array, holds `items` followed by zeros.
fn padded_eq(padded: &[Fr], items: &[Fr]) -> bool {
    items.len() <= padded.len()
        && padded.iter().zip(items).all(|(a, b)| a == b)
        && padded.iter().skip(items.len()).all(Fr::is_zero)
}

/// Checks a call's calldata against its request's hash (`compute_calldata_hash`) and returns the
/// number of permutations the hash took. Calldata holds the function selector first, so it is
/// never empty; the pq1-fr calldata hash refuses an empty list, so empty calldata is refused here.
fn check_calldata(call: &PublicCallRequestWithCalldata) -> Result<usize, EpochError> {
    if call.calldata.is_empty() {
        return Err(EpochError::Input("an enqueued call with empty calldata"));
    }
    if public_calldata_hash(&call.calldata) != call.request.calldata_hash {
        return Err(EpochError::Mismatch("calldata hash"));
    }
    Ok(permutations(1 + call.calldata.len()))
}

/// A tx hash as the AVM's `Tx` holds it: `0x` and up to 64 hexadecimal digits.
pub fn parse_tx_hash(hash: &str) -> Option<Fr> {
    let digits = hash.strip_prefix("0x")?.as_bytes();
    if digits.len() > 64 {
        return None;
    }
    let mut bytes = [0u8; 32];
    for (i, d) in digits.iter().rev().enumerate() {
        let v = match d {
            b'0'..=b'9' => d - b'0',
            b'a'..=b'f' => d - b'a' + 10,
            b'A'..=b'F' => d - b'A' + 10,
            _ => return None,
        };
        bytes[31 - i / 2] |= v << (4 * (i % 2));
    }
    Fr::from_be_bytes_canonical(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tx_hashes_parse() {
        assert_eq!(parse_tx_hash("0x2a"), Some(Fr::from_u64(42)));
        assert_eq!(
            parse_tx_hash("0x00000000000000000000000000000000000000000000000000000000000001ff"),
            Some(Fr::from_u64(511))
        );
        assert_eq!(parse_tx_hash("2a"), None);
        assert_eq!(parse_tx_hash("0xzz"), None);
    }

    #[test]
    fn effective_gas_fees_add_the_allowed_priority() {
        let settings = GasSettings {
            max_fees_per_gas: GasFees { fee_per_da_gas: 10, fee_per_l2_gas: 10 },
            max_priority_fees_per_gas: GasFees { fee_per_da_gas: 3, fee_per_l2_gas: 1 },
            ..Default::default()
        };
        let block = GasFees { fee_per_da_gas: 8, fee_per_l2_gas: 4 };
        assert_eq!(
            effective_gas_fees(&block, &settings),
            Ok(GasFees { fee_per_da_gas: 10, fee_per_l2_gas: 5 })
        );
        let block = GasFees { fee_per_da_gas: 11, fee_per_l2_gas: 4 };
        assert!(effective_gas_fees(&block, &settings).is_err());
    }

    /// Runs [`check`] on a public tx whose kernel and `Tx` agree everywhere, with one app logic call
    /// holding `calldata`, whose request in the kernel carries `calldata_hash`.
    fn check_one_call(
        calldata: alloc::vec::Vec<Fr>,
        calldata_hash: Fr,
    ) -> Result<usize, EpochError> {
        use crate::kernel::{PublicFields, TxKind};
        let request = PublicCallRequest {
            msg_sender: Fr::from_u64(1),
            contract_address: Fr::from_u64(2),
            is_static_call: false,
            calldata_hash,
        };
        let mut fields = PublicFields::new();
        fields.public_call_request(Some(Half::Revertible), 0, &request);
        let kernel = Kernel::new(TxKind::Public, &fields.0)?;
        let tx = Tx {
            hash: "0x0".into(),
            app_logic_enqueued_calls: alloc::vec![PublicCallRequestWithCalldata {
                request,
                calldata
            }],
            ..Default::default()
        };
        check(&kernel, &GasFees::default(), &tx)
    }

    #[test]
    fn empty_calldata_is_refused_before_it_is_hashed() {
        assert_eq!(
            check_one_call(alloc::vec![], Fr::ZERO),
            Err(EpochError::Input("an enqueued call with empty calldata"))
        );
    }

    #[test]
    fn calldata_is_checked_against_its_hash() {
        let calldata = alloc::vec![Fr::from_u64(0x1234_5678), Fr::from_u64(9)];
        let hash = public_calldata_hash(&calldata);
        assert!(check_one_call(calldata.clone(), hash).is_ok());
        assert_eq!(
            check_one_call(calldata, hash + Fr::ONE),
            Err(EpochError::Mismatch("calldata hash"))
        );
    }
}
