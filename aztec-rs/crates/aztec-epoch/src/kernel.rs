//! The private kernels' outputs: the serialized `PrivateToRollupKernelCircuitPublicInputs` of a
//! private-only transaction, or `PrivateToPublicKernelCircuitPublicInputs` of one with public calls,
//! then the tx hash and the anchor block header's hash. Each route's kernel outputs have this
//! layout ([`crate::Route::verify`]).
//!
//! Only the fields the epoch program reads are decoded, at their offsets in the serialization.

use alloc::vec::Vec;

use aztec_core::constants::generated::{
    DOM_SEP__BLOCK_HEADER_HASH, DOM_SEP__PRIVATE_TX_HASH, DOM_SEP__PUBLIC_TX_HASH,
    MAX_CONTRACT_CLASS_LOGS_PER_TX, MAX_ENQUEUED_CALLS_PER_TX, MAX_L2_TO_L1_MSGS_PER_TX,
    MAX_NOTE_HASHES_PER_TX, MAX_NULLIFIERS_PER_TX, MAX_PRIVATE_LOGS_PER_TX,
    PRIVATE_LOG_SIZE_IN_FIELDS,
};
use aztec_core::hashing::sha256_to_field_with_separator;
use aztec_core::types::{
    AztecAddress, Gas, GasFees, GasSettings, L2ToL1Message, PublicCallRequest, ScopedL2ToL1Message,
};
use aztec_crypto::Fr;

use crate::EpochError;
use crate::header::BLOCK_HEADER_LENGTH;
use crate::tx_effects::hash_with_separator;

/// The kind of a transaction, and of the tx base circuit that proves it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum TxKind {
    /// Private-only: `PrivateToRollupKernelCircuitPublicInputs`.
    Private,
    /// With public calls: `PrivateToPublicKernelCircuitPublicInputs`.
    Public,
}

const fn n(constant: u128) -> usize {
    constant as usize
}

const BLOCK_HEADER: usize = 23;
const GAS_SETTINGS: usize = 8;
const TX_CONTEXT: usize = 2 + GAS_SETTINGS;
const TX_CONSTANT_DATA: usize = BLOCK_HEADER + TX_CONTEXT + 2;
const SCOPED_L2_TO_L1_MESSAGE: usize = 3;
const PRIVATE_LOG_FIELDS: usize = n(PRIVATE_LOG_SIZE_IN_FIELDS);
/// A private log's fields, then its length.
const PRIVATE_LOG: usize = PRIVATE_LOG_FIELDS + 1;
const SCOPED_LOG_HASH: usize = 3;
const PUBLIC_CALL_REQUEST: usize = 4;

const NOTE_HASHES: usize = 0;
const NULLIFIERS: usize = NOTE_HASHES + n(MAX_NOTE_HASHES_PER_TX);
const L2_TO_L1_MSGS: usize = NULLIFIERS + n(MAX_NULLIFIERS_PER_TX);
const PRIVATE_LOGS: usize = L2_TO_L1_MSGS + n(MAX_L2_TO_L1_MSGS_PER_TX) * SCOPED_L2_TO_L1_MESSAGE;
const CONTRACT_CLASS_LOGS: usize = PRIVATE_LOGS + n(MAX_PRIVATE_LOGS_PER_TX) * PRIVATE_LOG;
/// `PrivateToRollupAccumulatedData`.
const ROLLUP_ACCUMULATED_DATA: usize =
    CONTRACT_CLASS_LOGS + n(MAX_CONTRACT_CLASS_LOGS_PER_TX) * SCOPED_LOG_HASH;
const PUBLIC_CALL_REQUESTS: usize = ROLLUP_ACCUMULATED_DATA;
/// `PrivateToPublicAccumulatedData`.
const PUBLIC_ACCUMULATED_DATA: usize =
    PUBLIC_CALL_REQUESTS + n(MAX_ENQUEUED_CALLS_PER_TX) * PUBLIC_CALL_REQUEST;

/// The anchor block header's global variables' block number: after the last archive (2), the state
/// reference (8), the sponge blob hash and the tx effects tree root, then the chain id and version.
const ANCHOR_BLOCK_NUMBER: usize = 2 + 8 + 2 + 2;
const CHAIN_ID: usize = BLOCK_HEADER;
const VERSION: usize = CHAIN_ID + 1;
const GAS_SETTINGS_AT: usize = VERSION + 1;
const VK_TREE_ROOT: usize = BLOCK_HEADER + TX_CONTEXT;
const PROTOCOL_CONTRACTS_HASH: usize = VK_TREE_ROOT + 1;

const NON_REVERTIBLE: usize = TX_CONSTANT_DATA;
const REVERTIBLE: usize = NON_REVERTIBLE + PUBLIC_ACCUMULATED_DATA;
const TEARDOWN: usize = REVERTIBLE + PUBLIC_ACCUMULATED_DATA;

/// The fields after the accumulated data: gas used, fee payer, expiration timestamp.
const TAIL: usize = 2 + 1 + 1;

impl TxKind {
    /// The number of fields of the kernel's output.
    pub const fn kernel_length(self) -> usize {
        match self {
            TxKind::Private => TX_CONSTANT_DATA + ROLLUP_ACCUMULATED_DATA + TAIL,
            TxKind::Public => TEARDOWN + PUBLIC_CALL_REQUEST + TAIL,
        }
    }

    /// The number of the tx base circuit's public inputs: the kernel's, the tx hash and the anchor
    /// block header's hash.
    pub const fn public_inputs_length(self) -> usize {
        self.kernel_length() + 2
    }

    const fn tail(self) -> usize {
        self.kernel_length() - TAIL
    }

    const fn tx_hash_separator(self) -> u32 {
        match self {
            TxKind::Private => DOM_SEP__PRIVATE_TX_HASH as u32,
            TxKind::Public => DOM_SEP__PUBLIC_TX_HASH as u32,
        }
    }
}

/// The tx hash of a transaction of `kind` whose kernel's public inputs are `kernel`:
/// [`sha256_to_field_with_separator`] of `DOM_SEP__PRIVATE_TX_HASH` or `DOM_SEP__PUBLIC_TX_HASH`
/// and the fields, as the node and the PXE compute it (`hash()` of TypeScript's
/// `PrivateToRollupKernelCircuitPublicInputs` and `PrivateToPublicKernelCircuitPublicInputs`).
pub fn compute_tx_hash(kind: TxKind, kernel: &[Fr]) -> Result<Fr, EpochError> {
    if kernel.len() != kind.kernel_length() {
        return Err(EpochError::Input("kernel public inputs of the wrong length"));
    }
    Ok(sha256_to_field_with_separator(kind.tx_hash_separator(), kernel))
}

/// The tx base's output layout for a transaction of `kind` whose hiding kernel output `kernel`:
/// `kernel`, then its tx hash as the node computes it ([`compute_tx_hash`], not the tx base's
/// Poseidon2), and the anchor block header's hash. `kernel` must be exactly a kernel's output of
/// its kind. Every route's [`crate::Route::reduce`] returns this from the kernel public inputs its
/// proofs bind, so that the routes' outputs, and the epoch's digest, do not depend on the route.
pub fn tx_base_output(kind: TxKind, mut kernel: Vec<Fr>) -> Result<Vec<Fr>, EpochError> {
    let tx_hash = compute_tx_hash(kind, &kernel)?;
    let anchor = kernel
        .get(..BLOCK_HEADER_LENGTH)
        .ok_or(EpochError::Input("a kernel output shorter than a block header"))?;
    let anchor_hash = hash_with_separator(DOM_SEP__BLOCK_HEADER_HASH, anchor);
    kernel.extend([tx_hash, anchor_hash]);
    Ok(kernel)
}

/// A contract class log as the kernel holds it: the hash of its fields, its length, and the
/// contract that emitted it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ContractClassLogHash {
    pub value: Fr,
    pub length: u32,
    pub contract_address: Fr,
}

/// One half of a public transaction's accumulated data.
#[derive(Clone, Copy)]
pub enum Half {
    NonRevertible,
    Revertible,
}

/// A tx base circuit's public inputs.
pub struct Kernel<'a> {
    kind: TxKind,
    fields: &'a [Fr],
}

impl<'a> Kernel<'a> {
    /// The kernel output of a tx base circuit of `kind` whose public inputs are `public_inputs`.
    pub fn new(kind: TxKind, public_inputs: &'a [Fr]) -> Result<Kernel<'a>, EpochError> {
        if public_inputs.len() != kind.public_inputs_length() {
            return Err(EpochError::Input("tx base public inputs of the wrong length"));
        }
        Ok(Kernel { kind, fields: public_inputs })
    }

    fn at(&self, i: usize) -> Fr {
        self.fields[i]
    }

    fn u32_at(&self, i: usize) -> Result<u32, EpochError> {
        self.at(i).to_u32().ok_or(EpochError::Input("kernel output: integer out of range"))
    }

    fn u128_at(&self, i: usize) -> Result<u128, EpochError> {
        self.at(i).to_u128().ok_or(EpochError::Input("kernel output: integer out of range"))
    }

    fn gas_at(&self, i: usize) -> Result<Gas, EpochError> {
        Ok(Gas { da_gas: self.u32_at(i)?, l2_gas: self.u32_at(i + 1)? })
    }

    fn gas_fees_at(&self, i: usize) -> Result<GasFees, EpochError> {
        Ok(GasFees { fee_per_da_gas: self.u128_at(i)?, fee_per_l2_gas: self.u128_at(i + 1)? })
    }

    pub fn kind(&self) -> TxKind {
        self.kind
    }

    /// The tx hash, the node's ([`compute_tx_hash`]).
    pub fn tx_hash(&self) -> Fr {
        self.at(self.kind.kernel_length())
    }

    /// The hash of the anchor block header, computed by the chonk-epoch program in place of the tx
    /// base circuit.
    pub fn anchor_block_header_hash(&self) -> Fr {
        self.at(self.kind.kernel_length() + 1)
    }

    /// The number of the block the transaction's private part ran against.
    pub fn anchor_block_number(&self) -> Result<u32, EpochError> {
        self.u32_at(ANCHOR_BLOCK_NUMBER)
    }

    pub fn chain_id(&self) -> Fr {
        self.at(CHAIN_ID)
    }

    pub fn version(&self) -> Fr {
        self.at(VERSION)
    }

    pub fn vk_tree_root(&self) -> Fr {
        self.at(VK_TREE_ROOT)
    }

    pub fn protocol_contracts_hash(&self) -> Fr {
        self.at(PROTOCOL_CONTRACTS_HASH)
    }

    pub fn gas_settings(&self) -> Result<GasSettings, EpochError> {
        let at = GAS_SETTINGS_AT;
        Ok(GasSettings {
            gas_limits: self.gas_at(at)?,
            teardown_gas_limits: self.gas_at(at + 2)?,
            max_fees_per_gas: self.gas_fees_at(at + 4)?,
            max_priority_fees_per_gas: self.gas_fees_at(at + 6)?,
        })
    }

    pub fn gas_used(&self) -> Result<Gas, EpochError> {
        self.gas_at(self.kind.tail())
    }

    pub fn fee_payer(&self) -> AztecAddress {
        self.at(self.kind.tail() + 2)
    }

    /// The last timestamp of a block that may include the transaction.
    pub fn expiration_timestamp(&self) -> Result<u64, EpochError> {
        self.at(self.kind.tail() + 3)
            .to_u64()
            .ok_or(EpochError::Input("kernel output: integer out of range"))
    }

    /// The offset of a half's accumulated data; a private-only transaction has one, its `end`, at
    /// the offset of the non-revertible half.
    fn accumulated(&self, half: Half) -> usize {
        match half {
            Half::NonRevertible => NON_REVERTIBLE,
            Half::Revertible => REVERTIBLE,
        }
    }

    pub fn note_hashes(&self, half: Half) -> &'a [Fr] {
        let at = self.accumulated(half) + NOTE_HASHES;
        &self.fields[at..at + n(MAX_NOTE_HASHES_PER_TX)]
    }

    pub fn nullifiers(&self, half: Half) -> &'a [Fr] {
        let at = self.accumulated(half) + NULLIFIERS;
        &self.fields[at..at + n(MAX_NULLIFIERS_PER_TX)]
    }

    pub fn l2_to_l1_msg(&self, half: Half, i: usize) -> ScopedL2ToL1Message {
        let at = self.accumulated(half) + L2_TO_L1_MSGS + i * SCOPED_L2_TO_L1_MESSAGE;
        ScopedL2ToL1Message {
            message: L2ToL1Message { recipient: self.at(at), content: self.at(at + 1) },
            contract_address: self.at(at + 2),
        }
    }

    /// The L2-to-L1 messages of a half, up to the first empty one.
    pub fn l2_to_l1_msgs(&self, half: Half) -> impl Iterator<Item = ScopedL2ToL1Message> + '_ {
        (0..n(MAX_L2_TO_L1_MSGS_PER_TX))
            .map(move |i| self.l2_to_l1_msg(half, i))
            .take_while(|m| !m.contract_address.is_zero())
    }

    /// The private logs of a half, each's fields up to its length: the slots before the first of
    /// length zero. As the tx base counts them (`get_private_log_array_length`), every slot after
    /// that one must be of length zero too, or the blob would leave its log out.
    pub fn private_logs(&self, half: Half) -> Result<Vec<&'a [Fr]>, EpochError> {
        let at = self.accumulated(half) + PRIVATE_LOGS;
        let mut logs = Vec::new();
        let mut ended = false;
        for i in 0..n(MAX_PRIVATE_LOGS_PER_TX) {
            let log = &self.fields[at + i * PRIVATE_LOG..at + (i + 1) * PRIVATE_LOG];
            let length = self.u32_at(at + i * PRIVATE_LOG + PRIVATE_LOG_FIELDS)? as usize;
            if length == 0 {
                ended = true;
            } else if ended {
                return Err(EpochError::Mismatch("a private log after an empty slot"));
            } else {
                logs.push(
                    log.get(..length)
                        .filter(|_| length <= PRIVATE_LOG_FIELDS)
                        .ok_or(EpochError::Input("kernel output: a private log's length"))?,
                );
            }
        }
        Ok(logs)
    }

    /// Checks every private log slot of a half as the tx base does (`validate_private_logs`): its
    /// length is at most `PRIVATE_LOG_SIZE_IN_FIELDS`, and its fields from its length on are zero.
    /// The tx hash commits to all the fields of every slot, the blob holds only `length` of them.
    pub fn check_private_logs(&self, half: Half) -> Result<(), EpochError> {
        let at = self.accumulated(half) + PRIVATE_LOGS;
        let slots = &self.fields[at..at + n(MAX_PRIVATE_LOGS_PER_TX) * PRIVATE_LOG];
        for slot in slots.chunks_exact(PRIVATE_LOG) {
            let (fields, length) = slot.split_at(PRIVATE_LOG_FIELDS);
            let tail = length[0]
                .to_u64()
                .and_then(|length| fields.get(length as usize..))
                .ok_or(EpochError::Mismatch("a private log longer than a log's fields"))?;
            if tail.iter().any(|f| !f.is_zero()) {
                return Err(EpochError::Mismatch("a private log with a field after its length"));
            }
        }
        Ok(())
    }

    /// The contract class log of a half, if it has one (one of length above zero).
    pub fn contract_class_log(
        &self,
        half: Half,
    ) -> Result<Option<ContractClassLogHash>, EpochError> {
        let at = self.accumulated(half) + CONTRACT_CLASS_LOGS;
        let log = ContractClassLogHash {
            value: self.at(at),
            length: self.u32_at(at + 1)?,
            contract_address: self.at(at + 2),
        };
        Ok((log.length != 0).then_some(log))
    }

    /// The public call requests of a half (setup for the non-revertible one, app logic for the
    /// revertible one), or the teardown call request when `half` is `None`. Only for a public
    /// transaction.
    pub fn public_call_request(&self, half: Option<Half>, i: usize) -> PublicCallRequest {
        let at = match half {
            Some(half) => self.accumulated(half) + PUBLIC_CALL_REQUESTS + i * PUBLIC_CALL_REQUEST,
            None => TEARDOWN,
        };
        PublicCallRequest {
            msg_sender: self.at(at),
            contract_address: self.at(at + 1),
            is_static_call: !self.at(at + 2).is_zero(),
            calldata_hash: self.at(at + 3),
        }
    }
}

/// The public inputs of a private-only transaction's tx base, built field by field for tests.
#[cfg(test)]
pub(crate) struct PrivateFields(pub alloc::vec::Vec<Fr>);

#[cfg(test)]
impl PrivateFields {
    pub fn new() -> PrivateFields {
        PrivateFields(alloc::vec![Fr::ZERO; TxKind::Private.public_inputs_length()])
    }

    pub fn anchor(&mut self, number: u32, hash: Fr) {
        set_anchor(&mut self.0, TxKind::Private, number, hash);
    }

    pub fn expiration(&mut self, timestamp: u64) {
        set_expiration(&mut self.0, TxKind::Private, timestamp);
    }

    pub fn l2_gas_limit(&mut self, limit: u32) {
        self.0[GAS_SETTINGS_AT + 1] = Fr::from_u64(u64::from(limit));
    }

    /// Sets field `i` of private log slot `slot` without changing its length.
    pub fn private_log_field(&mut self, slot: usize, i: usize, v: Fr) {
        self.0[NON_REVERTIBLE + PRIVATE_LOGS + slot * PRIVATE_LOG + i] = v;
    }

    pub fn private_log_length(&mut self, slot: usize, length: u64) {
        self.0[NON_REVERTIBLE + PRIVATE_LOGS + slot * PRIVATE_LOG + PRIVATE_LOG_FIELDS] =
            Fr::from_u64(length);
    }

    pub fn nullifier(&mut self, i: usize, v: Fr) {
        self.0[NON_REVERTIBLE + NULLIFIERS + i] = v;
    }

    pub fn note_hash(&mut self, i: usize, v: Fr) {
        self.0[NON_REVERTIBLE + NOTE_HASHES + i] = v;
    }

    /// Gas used, its fee payer, and maximum fees per gas of one per unit of either gas.
    pub fn fee(&mut self, da_gas: u32, l2_gas: u32, fee_payer: Fr) {
        let tail = TxKind::Private.tail();
        self.0[tail] = Fr::from_u64(u64::from(da_gas));
        self.0[tail + 1] = Fr::from_u64(u64::from(l2_gas));
        self.0[tail + 2] = fee_payer;
        self.0[GAS_SETTINGS_AT + 4] = Fr::ONE;
        self.0[GAS_SETTINGS_AT + 5] = Fr::ONE;
    }

    pub fn private_log(&mut self, i: usize, fields: &[Fr]) {
        set_private_log(&mut self.0, NON_REVERTIBLE, i, fields);
    }

    pub fn class_log(&mut self, hash: Fr, length: u32, contract_address: Fr) {
        set_class_log(&mut self.0, NON_REVERTIBLE, hash, length, contract_address);
    }
}

#[cfg(test)]
fn set_anchor(fields: &mut [Fr], kind: TxKind, number: u32, hash: Fr) {
    fields[ANCHOR_BLOCK_NUMBER] = Fr::from_u64(u64::from(number));
    fields[kind.kernel_length() + 1] = hash;
}

#[cfg(test)]
fn set_expiration(fields: &mut [Fr], kind: TxKind, timestamp: u64) {
    fields[kind.tail() + 3] = Fr::from_u64(timestamp);
}

#[cfg(test)]
fn set_private_log(fields: &mut [Fr], half: usize, i: usize, log: &[Fr]) {
    let at = half + PRIVATE_LOGS + i * PRIVATE_LOG;
    fields[at..at + log.len()].copy_from_slice(log);
    fields[at + PRIVATE_LOG_FIELDS] = Fr::from_u64(log.len() as u64);
}

#[cfg(test)]
fn set_class_log(fields: &mut [Fr], half: usize, hash: Fr, length: u32, contract_address: Fr) {
    let at = half + CONTRACT_CLASS_LOGS;
    fields[at] = hash;
    fields[at + 1] = Fr::from_u64(u64::from(length));
    fields[at + 2] = contract_address;
}

/// The public inputs of a public transaction's tx base, built field by field for tests.
#[cfg(test)]
pub(crate) struct PublicFields(pub alloc::vec::Vec<Fr>);

#[cfg(test)]
impl PublicFields {
    pub fn new() -> PublicFields {
        PublicFields(alloc::vec![Fr::ZERO; TxKind::Public.public_inputs_length()])
    }

    pub fn private_log(&mut self, half: Half, i: usize, fields: &[Fr]) {
        set_private_log(&mut self.0, half_offset(half), i, fields);
    }

    pub fn anchor(&mut self, number: u32, hash: Fr) {
        set_anchor(&mut self.0, TxKind::Public, number, hash);
    }

    pub fn expiration(&mut self, timestamp: u64) {
        set_expiration(&mut self.0, TxKind::Public, timestamp);
    }

    pub fn l2_gas_limit(&mut self, limit: u32) {
        self.0[GAS_SETTINGS_AT + 1] = Fr::from_u64(u64::from(limit));
    }

    /// Sets field `i` of private log slot `slot` of `half` without changing its length.
    pub fn private_log_field(&mut self, half: Half, slot: usize, i: usize, v: Fr) {
        self.0[half_offset(half) + PRIVATE_LOGS + slot * PRIVATE_LOG + i] = v;
    }

    /// Sets public call request `i` of `half`, or the teardown call request when `half` is `None`.
    pub fn public_call_request(
        &mut self,
        half: Option<Half>,
        i: usize,
        request: &PublicCallRequest,
    ) {
        let at = match half {
            Some(half) => half_offset(half) + PUBLIC_CALL_REQUESTS + i * PUBLIC_CALL_REQUEST,
            None => TEARDOWN,
        };
        self.0[at] = request.msg_sender;
        self.0[at + 1] = request.contract_address;
        self.0[at + 2] = Fr::from_u64(u64::from(request.is_static_call));
        self.0[at + 3] = request.calldata_hash;
    }
}

#[cfg(test)]
fn half_offset(half: Half) -> usize {
    match half {
        Half::NonRevertible => NON_REVERTIBLE,
        Half::Revertible => REVERTIBLE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_match_the_protocol_constants() {
        // PRIVATE_TO_ROLLUP_KERNEL_CIRCUIT_PUBLIC_INPUTS_LENGTH and
        // PRIVATE_TO_PUBLIC_KERNEL_CIRCUIT_PUBLIC_INPUTS_LENGTH.
        assert_eq!(TxKind::Private.kernel_length(), 1282);
        assert_eq!(TxKind::Public.kernel_length(), 2785);
    }

    #[test]
    fn a_tx_hash_is_the_sha256_of_its_kinds_separator_and_the_kernel() {
        // DOM_SEP__PRIVATE_TX_HASH and DOM_SEP__PUBLIC_TX_HASH.
        for (kind, separator) in [(TxKind::Private, 1971680439u32), (TxKind::Public, 1630108851)] {
            let n = kind.kernel_length();
            let kernel: Vec<Fr> = (1..=n as u64).map(Fr::from_u64).collect();
            let mut bytes = alloc::vec![0u8; 4 + 32 * n];
            bytes[..4].copy_from_slice(&separator.to_be_bytes());
            for (i, chunk) in bytes[4..].chunks_exact_mut(32).enumerate() {
                chunk[24..].copy_from_slice(&(i as u64 + 1).to_be_bytes());
            }
            assert_eq!(
                compute_tx_hash(kind, &kernel).ok(),
                Some(aztec_core::hashing::sha256_to_field(&bytes)),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn a_tx_hash_takes_exactly_the_kernel() {
        let public_inputs = PrivateFields::new().0;
        assert!(compute_tx_hash(TxKind::Private, &public_inputs).is_err());
        assert!(compute_tx_hash(TxKind::Public, &public_inputs[..1282]).is_err());
        assert!(compute_tx_hash(TxKind::Private, &public_inputs[..1282]).is_ok());
    }
}
