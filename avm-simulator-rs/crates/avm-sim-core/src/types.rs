//! Inputs and outputs of a public transaction simulation.

use alloc::string::String;
use alloc::vec::Vec;

use avm_sim_crypto::{Fr, Point};
use serde::{Deserialize, Serialize};

use crate::constants::{
    FLAT_PUBLIC_LOGS_PAYLOAD_LENGTH, MAX_ENQUEUED_CALLS_PER_TX, MAX_L2_TO_L1_MSGS_PER_TX,
    MAX_NOTE_HASHES_PER_TX, MAX_NULLIFIERS_PER_TX, MAX_PROTOCOL_CONTRACTS,
    MAX_TOTAL_PUBLIC_DATA_UPDATE_REQUESTS_PER_TX, PUBLIC_LOG_HEADER_LENGTH,
};
use crate::fixed_vec::FixedVec;

pub type AztecAddress = Fr;
pub type ContractClassId = Fr;
pub type EthAddress = Fr;
pub type FunctionSelector = Fr;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Gas {
    pub l2_gas: u32,
    pub da_gas: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct GasFees {
    pub fee_per_da_gas: u128,
    pub fee_per_l2_gas: u128,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct GasSettings {
    pub gas_limits: Gas,
    pub teardown_gas_limits: Gas,
    pub max_fees_per_gas: GasFees,
    pub max_priority_fees_per_gas: GasFees,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct GasUsed {
    pub total_gas: Gas,
    pub teardown_gas: Gas,
    pub public_gas: Gas,
    pub billed_gas: Gas,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct GlobalVariables {
    pub chain_id: Fr,
    pub version: Fr,
    pub block_number: u32,
    pub slot_number: Fr,
    pub timestamp: u64,
    pub coinbase: EthAddress,
    pub fee_recipient: AztecAddress,
    pub gas_fees: GasFees,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct AppendOnlyTreeSnapshot {
    pub root: Fr,
    pub next_available_leaf_index: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct TreeSnapshots {
    pub l1_to_l2_message_tree: AppendOnlyTreeSnapshot,
    pub note_hash_tree: AppendOnlyTreeSnapshot,
    pub nullifier_tree: AppendOnlyTreeSnapshot,
    pub public_data_tree: AppendOnlyTreeSnapshot,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
pub enum MerkleTreeId {
    NullifierTree = 0,
    NoteHashTree = 1,
    PublicDataTree = 2,
    L1ToL2MessageTree = 3,
    Archive = 4,
}

impl MerkleTreeId {
    pub fn from_u8(v: u8) -> Option<MerkleTreeId> {
        Some(match v {
            0 => MerkleTreeId::NullifierTree,
            1 => MerkleTreeId::NoteHashTree,
            2 => MerkleTreeId::PublicDataTree,
            3 => MerkleTreeId::L1ToL2MessageTree,
            4 => MerkleTreeId::Archive,
            _ => return None,
        })
    }
}

impl TreeSnapshots {
    /// The snapshot of `tree`; `None` for the archive, which is not part of the simulated state.
    pub fn get(&self, tree: MerkleTreeId) -> Option<&AppendOnlyTreeSnapshot> {
        match tree {
            MerkleTreeId::NullifierTree => Some(&self.nullifier_tree),
            MerkleTreeId::NoteHashTree => Some(&self.note_hash_tree),
            MerkleTreeId::PublicDataTree => Some(&self.public_data_tree),
            MerkleTreeId::L1ToL2MessageTree => Some(&self.l1_to_l2_message_tree),
            MerkleTreeId::Archive => None,
        }
    }

    pub fn get_mut(&mut self, tree: MerkleTreeId) -> Option<&mut AppendOnlyTreeSnapshot> {
        match tree {
            MerkleTreeId::NullifierTree => Some(&mut self.nullifier_tree),
            MerkleTreeId::NoteHashTree => Some(&mut self.note_hash_tree),
            MerkleTreeId::PublicDataTree => Some(&mut self.public_data_tree),
            MerkleTreeId::L1ToL2MessageTree => Some(&mut self.l1_to_l2_message_tree),
            MerkleTreeId::Archive => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub enum RevertCode {
    #[default]
    Ok = 0,
    AppLogicReverted = 1,
    TeardownReverted = 2,
    BothReverted = 3,
}

impl RevertCode {
    pub fn from_u8(v: u8) -> Option<RevertCode> {
        Some(match v {
            0 => RevertCode::Ok,
            1 => RevertCode::AppLogicReverted,
            2 => RevertCode::TeardownReverted,
            3 => RevertCode::BothReverted,
            _ => return None,
        })
    }
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ProtocolContracts {
    pub derived_addresses: FixedVec<AztecAddress, MAX_PROTOCOL_CONTRACTS>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicCallRequest {
    pub msg_sender: AztecAddress,
    pub contract_address: AztecAddress,
    pub is_static_call: bool,
    pub calldata_hash: Fr,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicCallRequestArrayLengths {
    pub setup_calls: u32,
    pub app_logic_calls: u32,
    pub teardown_call: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct L2ToL1Message {
    pub recipient: EthAddress,
    pub content: Fr,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ScopedL2ToL1Message {
    pub message: L2ToL1Message,
    pub contract_address: AztecAddress,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicLog {
    pub fields: Vec<Fr>,
    pub contract_address: AztecAddress,
}

/// Public logs flattened as `[length, contract_address, fields...]` records into a fixed payload.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicLogs {
    pub length: u32,
    pub payload: FixedVec<Fr, FLAT_PUBLIC_LOGS_PAYLOAD_LENGTH>,
}

impl PublicLogs {
    /// Flattens `logs`; `None` if they do not fit the payload.
    pub fn from_logs(logs: &[PublicLog]) -> Option<PublicLogs> {
        let mut flat = Vec::new();
        for log in logs {
            flat.push(Fr::from_u64(u64::try_from(log.fields.len()).ok()?));
            flat.push(log.contract_address);
            flat.extend_from_slice(&log.fields);
        }
        Some(PublicLogs {
            length: u32::try_from(flat.len()).ok()?,
            payload: FixedVec::padded(&flat)?,
        })
    }

    /// The logs in the payload; `None` if the payload is malformed.
    pub fn to_logs(&self) -> Option<Vec<PublicLog>> {
        let flat = self.payload.as_slice().get(..usize::try_from(self.length).ok()?)?;
        let mut logs = Vec::new();
        let mut rest = flat;
        while let [len, address, tail @ ..] = rest {
            let len = usize::try_from(len.to_u32()?).ok()?;
            let fields = tail.get(..len)?;
            logs.push(PublicLog { fields: fields.to_vec(), contract_address: *address });
            rest = tail.get(len..)?;
        }
        rest.is_empty().then_some(logs)
    }

    pub const HEADER_LENGTH: u32 = PUBLIC_LOG_HEADER_LENGTH;
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicDataWrite {
    pub leaf_slot: Fr,
    pub value: Fr,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PrivateToAvmAccumulatedDataArrayLengths {
    pub note_hashes: u32,
    pub nullifiers: u32,
    pub l2_to_l1_msgs: u32,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PrivateToAvmAccumulatedData {
    pub note_hashes: FixedVec<Fr, MAX_NOTE_HASHES_PER_TX>,
    pub nullifiers: FixedVec<Fr, MAX_NULLIFIERS_PER_TX>,
    pub l2_to_l1_msgs: FixedVec<ScopedL2ToL1Message, MAX_L2_TO_L1_MSGS_PER_TX>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct AvmAccumulatedDataArrayLengths {
    pub note_hashes: u32,
    pub nullifiers: u32,
    pub l2_to_l1_msgs: u32,
    pub public_data_writes: u32,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct AvmAccumulatedData {
    pub note_hashes: FixedVec<Fr, MAX_NOTE_HASHES_PER_TX>,
    pub nullifiers: FixedVec<Fr, MAX_NULLIFIERS_PER_TX>,
    pub l2_to_l1_msgs: FixedVec<ScopedL2ToL1Message, MAX_L2_TO_L1_MSGS_PER_TX>,
    pub public_logs: PublicLogs,
    pub public_data_writes: FixedVec<PublicDataWrite, MAX_TOTAL_PUBLIC_DATA_UPDATE_REQUESTS_PER_TX>,
}

/// The public inputs of the AVM circuit.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicInputs {
    pub global_variables: GlobalVariables,
    pub protocol_contracts: ProtocolContracts,
    pub start_tree_snapshots: TreeSnapshots,
    pub start_gas_used: Gas,
    pub gas_settings: GasSettings,
    pub effective_gas_fees: GasFees,
    pub fee_payer: AztecAddress,
    pub prover_id: Fr,
    pub public_call_request_array_lengths: PublicCallRequestArrayLengths,
    pub public_setup_call_requests: FixedVec<PublicCallRequest, MAX_ENQUEUED_CALLS_PER_TX>,
    pub public_app_logic_call_requests: FixedVec<PublicCallRequest, MAX_ENQUEUED_CALLS_PER_TX>,
    pub public_teardown_call_request: PublicCallRequest,
    pub previous_non_revertible_accumulated_data_array_lengths:
        PrivateToAvmAccumulatedDataArrayLengths,
    pub previous_revertible_accumulated_data_array_lengths: PrivateToAvmAccumulatedDataArrayLengths,
    pub previous_non_revertible_accumulated_data: PrivateToAvmAccumulatedData,
    pub previous_revertible_accumulated_data: PrivateToAvmAccumulatedData,
    pub end_tree_snapshots: TreeSnapshots,
    pub end_gas_used: Gas,
    pub accumulated_data_array_lengths: AvmAccumulatedDataArrayLengths,
    pub accumulated_data: AvmAccumulatedData,
    pub transaction_fee: Fr,
    pub reverted: bool,
}

// Contracts.

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicKeys {
    pub nullifier_key_hash: Fr,
    pub incoming_viewing_key: Point,
    pub outgoing_viewing_key_hash: Fr,
    pub tagging_key_hash: Fr,
    pub message_signing_key_hash: Fr,
    pub fallback_key_hash: Fr,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ContractInstance {
    pub salt: Fr,
    pub deployer: AztecAddress,
    pub current_contract_class_id: ContractClassId,
    pub original_contract_class_id: ContractClassId,
    pub initialization_hash: Fr,
    pub immutables_hash: Fr,
    pub public_keys: PublicKeys,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ContractClass {
    pub id: ContractClassId,
    pub artifact_hash: Fr,
    pub private_functions_root: Fr,
    #[serde(with = "byte_string")]
    pub packed_bytecode: Vec<u8>,
}

/// Serializes a byte vector as one byte string rather than as a sequence of single bytes, so that a
/// format can copy it in one piece.
mod byte_string {
    use alloc::vec::Vec;
    use core::fmt;

    pub fn serialize<S: serde::Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(bytes)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        struct ByteString;

        impl serde::de::Visitor<'_> for ByteString {
            type Value = Vec<u8>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a byte string")
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Vec<u8>, E> {
                Ok(bytes.to_vec())
            }

            fn visit_byte_buf<E>(self, bytes: Vec<u8>) -> Result<Vec<u8>, E> {
                Ok(bytes)
            }
        }

        deserializer.deserialize_byte_buf(ByteString)
    }
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ContractClassLog {
    pub contract_address: AztecAddress,
    pub fields: EncodedFields,
    pub emitted_length: u32,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PrivateLog {
    pub fields: EncodedFields,
    pub emitted_length: u32,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ContractDeploymentData {
    pub contract_class_logs: Vec<ContractClassLog>,
    pub private_logs: Vec<PrivateLog>,
}

// Transaction.

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicCallRequestWithCalldata {
    pub request: PublicCallRequest,
    pub calldata: Vec<Fr>,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct AccumulatedData {
    pub note_hashes: Vec<Fr>,
    pub nullifiers: Vec<Fr>,
    pub l2_to_l1_messages: Vec<ScopedL2ToL1Message>,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Tx {
    pub hash: String,
    pub gas_settings: GasSettings,
    pub effective_gas_fees: GasFees,
    pub non_revertible_contract_deployment_data: ContractDeploymentData,
    pub revertible_contract_deployment_data: ContractDeploymentData,
    pub non_revertible_accumulated_data: AccumulatedData,
    pub revertible_accumulated_data: AccumulatedData,
    pub setup_enqueued_calls: Vec<PublicCallRequestWithCalldata>,
    pub app_logic_enqueued_calls: Vec<PublicCallRequestWithCalldata>,
    pub teardown_enqueued_call: Option<PublicCallRequestWithCalldata>,
    pub gas_used_by_private: Gas,
    pub fee_payer: AztecAddress,
}

// Merkle tree leaves.

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct NullifierLeafValue {
    pub nullifier: Fr,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicDataLeafValue {
    pub slot: Fr,
    pub value: Fr,
}

/// A leaf of an indexed tree with its link to the next leaf in key order.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct IndexedLeaf<L> {
    pub leaf: L,
    pub next_index: u64,
    pub next_key: Fr,
}

/// Field elements that the simulation does not read: hint data that later checks will bind, such
/// as sibling paths (to the tree roots) and the logs of contracts deployed in private.
///
/// They keep their encoded form, each element's canonical integer as four little-endian 64-bit
/// limbs, and an element is decoded only when read: decoding the input copies the list in one
/// piece instead of parsing every element. Elements are not checked until they are read.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub struct EncodedFields(Vec<u8>);

const FR_BYTES: usize = 32;

impl EncodedFields {
    pub fn from_fields(fields: &[Fr]) -> EncodedFields {
        let limbs = fields.iter().flat_map(|f| f.to_canonical_limbs());
        EncodedFields(limbs.flat_map(u64::to_le_bytes).collect())
    }

    /// The number of elements.
    pub fn len(&self) -> usize {
        self.0.len() / FR_BYTES
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Element `i`; `None` if there is no such element or it is not below the modulus.
    pub fn get(&self, i: usize) -> Option<Fr> {
        let bytes = self.0.get(i.checked_mul(FR_BYTES)?..)?.get(..FR_BYTES)?;
        let mut limbs = [0u64; 4];
        for (limb, chunk) in limbs.iter_mut().zip(bytes.chunks_exact(8)) {
            *limb = u64::from_le_bytes(chunk.try_into().ok()?);
        }
        Fr::from_canonical_limbs(limbs)
    }

    /// The elements; `None` if one is not below the modulus.
    pub fn to_fields(&self) -> Option<Vec<Fr>> {
        (0..self.len()).map(|i| self.get(i)).collect()
    }

    /// The encoded elements, 32 little-endian bytes each.
    pub fn encoded(&self) -> &[u8] {
        &self.0
    }
}

/// The list serializes as one byte string, its encoded elements.
impl Serialize for EncodedFields {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> Deserialize<'de> for EncodedFields {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<EncodedFields, D::Error> {
        let bytes = byte_string::deserialize(deserializer)?;
        if bytes.len() % FR_BYTES != 0 {
            return Err(serde::de::Error::custom("not a whole number of field elements"));
        }
        Ok(EncodedFields(bytes))
    }
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct LeafUpdateWitnessData<L> {
    pub leaf: IndexedLeaf<L>,
    pub index: u64,
    pub path: EncodedFields,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct GetLowIndexedLeafResponse {
    pub is_already_present: bool,
    pub index: u64,
}

// Execution hints.

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ContractInstanceHint {
    pub hint_key: u32,
    pub address: AztecAddress,
    pub instance: ContractInstance,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ContractClassHint {
    pub hint_key: u32,
    pub class: ContractClass,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct BytecodeCommitmentHint {
    pub hint_key: u32,
    pub class_id: ContractClassId,
    pub commitment: Fr,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GetSiblingPathHint {
    pub hint_key: AppendOnlyTreeSnapshot,
    pub tree_id: MerkleTreeId,
    pub index: u64,
    pub path: EncodedFields,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GetPreviousValueIndexHint {
    pub hint_key: AppendOnlyTreeSnapshot,
    pub tree_id: MerkleTreeId,
    pub value: Fr,
    pub index: u64,
    pub already_present: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct GetLeafPreimageHint<L> {
    pub hint_key: AppendOnlyTreeSnapshot,
    pub index: u64,
    pub leaf_preimage: IndexedLeaf<L>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GetLeafValueHint {
    pub hint_key: AppendOnlyTreeSnapshot,
    pub tree_id: MerkleTreeId,
    pub index: u64,
    pub value: Fr,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SequentialInsertHint<L> {
    pub hint_key: AppendOnlyTreeSnapshot,
    pub tree_id: MerkleTreeId,
    pub leaf: L,
    pub low_leaves_witness_data: LeafUpdateWitnessData<L>,
    pub insertion_witness_data: LeafUpdateWitnessData<L>,
    pub state_after: AppendOnlyTreeSnapshot,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct AppendLeavesHint {
    pub hint_key: AppendOnlyTreeSnapshot,
    pub state_after: AppendOnlyTreeSnapshot,
    pub tree_id: MerkleTreeId,
    pub leaves: Vec<Fr>,
}

/// A checkpoint action that does not change the trees (create or commit, and every contract DB
/// action).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct CheckpointActionHint {
    pub action_counter: u32,
    pub old_checkpoint_id: u32,
    pub new_checkpoint_id: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct RevertCheckpointHint {
    pub action_counter: u32,
    pub old_checkpoint_id: u32,
    pub new_checkpoint_id: u32,
    pub state_before: TreeSnapshots,
    pub state_after: TreeSnapshots,
}

/// Everything needed to simulate a transaction against hinted DBs.
///
/// Debug function name hints are not part of this type: the simulator does not use them.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ExecutionHints {
    pub global_variables: GlobalVariables,
    pub tx: Tx,
    pub protocol_contracts: ProtocolContracts,
    pub contract_instances: Vec<ContractInstanceHint>,
    pub contract_classes: Vec<ContractClassHint>,
    pub bytecode_commitments: Vec<BytecodeCommitmentHint>,
    pub contract_db_create_checkpoint_hints: Vec<CheckpointActionHint>,
    pub contract_db_commit_checkpoint_hints: Vec<CheckpointActionHint>,
    pub contract_db_revert_checkpoint_hints: Vec<CheckpointActionHint>,
    pub starting_tree_roots: TreeSnapshots,
    pub get_sibling_path_hints: Vec<GetSiblingPathHint>,
    pub get_previous_value_index_hints: Vec<GetPreviousValueIndexHint>,
    pub get_leaf_preimage_hints_public_data_tree: Vec<GetLeafPreimageHint<PublicDataLeafValue>>,
    pub get_leaf_preimage_hints_nullifier_tree: Vec<GetLeafPreimageHint<NullifierLeafValue>>,
    pub get_leaf_value_hints: Vec<GetLeafValueHint>,
    pub sequential_insert_hints_public_data_tree: Vec<SequentialInsertHint<PublicDataLeafValue>>,
    pub sequential_insert_hints_nullifier_tree: Vec<SequentialInsertHint<NullifierLeafValue>>,
    pub append_leaves_hints: Vec<AppendLeavesHint>,
    pub create_checkpoint_hints: Vec<CheckpointActionHint>,
    pub commit_checkpoint_hints: Vec<CheckpointActionHint>,
    pub revert_checkpoint_hints: Vec<RevertCheckpointHint>,
}

/// The input file of `avm_simulate`: the hints and the public inputs the C++ simulator computed.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct AvmProvingInputs {
    pub public_inputs: PublicInputs,
    pub hints: ExecutionHints,
}

// Outputs.

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct PublicTxEffect {
    pub transaction_fee: Fr,
    pub note_hashes: Vec<Fr>,
    pub nullifiers: Vec<Fr>,
    pub l2_to_l1_msgs: Vec<ScopedL2ToL1Message>,
    pub public_logs: Vec<PublicLog>,
    pub public_data_writes: Vec<PublicDataWrite>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct SimulationConfig {
    pub prover_id: Fr,
    pub skip_fee_enforcement: bool,
    pub collect_public_inputs: bool,
}

#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct TxSimulationResult {
    pub gas_used: GasUsed,
    pub revert_code: RevertCode,
    pub public_tx_effect: PublicTxEffect,
    pub public_inputs: Option<PublicInputs>,
    /// Instructions executed across all enqueued calls.
    pub instructions_executed: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_logs_round_trip() {
        let logs = alloc::vec![
            PublicLog {
                fields: alloc::vec![Fr::from_u64(1), Fr::from_u64(2)],
                contract_address: Fr::from_u64(7)
            },
            PublicLog { fields: Vec::new(), contract_address: Fr::from_u64(8) },
        ];
        let flat = PublicLogs::from_logs(&logs).unwrap_or_default();
        assert_eq!(flat.length, 6);
        assert_eq!(flat.to_logs(), Some(logs));
    }

    #[test]
    fn encoded_fields_decode_when_read() {
        let fields = [Fr::ONE, -Fr::ONE, Fr::from_u128(u128::MAX)];
        let path = EncodedFields::from_fields(&fields);
        assert_eq!(path.len(), 3);
        assert_eq!(path.get(1), Some(-Fr::ONE));
        assert_eq!(path.get(3), None);
        assert_eq!(path.to_fields(), Some(fields.to_vec()));

        let mut modulus: Vec<u8> = Fr::MODULUS_LIMBS.iter().flat_map(|l| l.to_le_bytes()).collect();
        let mut encoded = path.encoded().to_vec();
        encoded.append(&mut modulus);
        let invalid = EncodedFields(encoded);
        assert_eq!(invalid.get(2), Some(Fr::from_u128(u128::MAX)));
        assert_eq!(invalid.get(3), None);
        assert_eq!(invalid.to_fields(), None);
    }
}
