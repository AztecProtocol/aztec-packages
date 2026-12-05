//! msgpack shapes of the core types, as declared in barretenberg's `vm2/common/avm_io.hpp` and
//! `vm2/common/aztec_types.hpp`.

use std::collections::BTreeMap;

use crate::msgpack::Value;
use aztec_core::types::*;

use crate::codec::{
    Bytes, Decode, DecodeError, Encode, Result, as_map, entry, field, msgpack_map, optional_field,
};

msgpack_map!(Gas { l2_gas: "l2Gas", da_gas: "daGas" });
msgpack_map!(GasFees { fee_per_da_gas: "feePerDaGas", fee_per_l2_gas: "feePerL2Gas" });
msgpack_map!(GasSettings {
    gas_limits: "gasLimits",
    teardown_gas_limits: "teardownGasLimits",
    max_fees_per_gas: "maxFeesPerGas",
    max_priority_fees_per_gas: "maxPriorityFeesPerGas",
});
msgpack_map!(GasUsed {
    total_gas: "totalGas",
    teardown_gas: "teardownGas",
    public_gas: "publicGas",
    billed_gas: "billedGas",
});
msgpack_map!(GlobalVariables {
    chain_id: "chainId",
    version: "version",
    block_number: "blockNumber",
    slot_number: "slotNumber",
    timestamp: "timestamp",
    coinbase: "coinbase",
    fee_recipient: "feeRecipient",
    gas_fees: "gasFees",
});
msgpack_map!(AppendOnlyTreeSnapshot {
    root: "root",
    next_available_leaf_index: "nextAvailableLeafIndex"
});
msgpack_map!(TreeSnapshots {
    l1_to_l2_message_tree: "l1ToL2MessageTree",
    note_hash_tree: "noteHashTree",
    nullifier_tree: "nullifierTree",
    public_data_tree: "publicDataTree",
});
msgpack_map!(ProtocolContracts { derived_addresses: "derivedAddresses" });
msgpack_map!(PublicCallRequest {
    msg_sender: "msgSender",
    contract_address: "contractAddress",
    is_static_call: "isStaticCall",
    calldata_hash: "calldataHash",
});
msgpack_map!(PublicCallRequestArrayLengths {
    setup_calls: "setupCalls",
    app_logic_calls: "appLogicCalls",
    teardown_call: "teardownCall",
});
msgpack_map!(L2ToL1Message { recipient: "recipient", content: "content" });
msgpack_map!(ScopedL2ToL1Message { message: "message", contract_address: "contractAddress" });
msgpack_map!(PublicLog { fields: "fields", contract_address: "contractAddress" });
msgpack_map!(PublicLogs { length: "length", payload: "payload" });
msgpack_map!(PublicDataWrite { leaf_slot: "leafSlot", value: "value" });
msgpack_map!(PrivateToAvmAccumulatedDataArrayLengths {
    note_hashes: "noteHashes",
    nullifiers: "nullifiers",
    l2_to_l1_msgs: "l2ToL1Msgs",
});
msgpack_map!(PrivateToAvmAccumulatedData {
    note_hashes: "noteHashes",
    nullifiers: "nullifiers",
    l2_to_l1_msgs: "l2ToL1Msgs",
});
msgpack_map!(AvmAccumulatedDataArrayLengths {
    note_hashes: "noteHashes",
    nullifiers: "nullifiers",
    l2_to_l1_msgs: "l2ToL1Msgs",
    public_data_writes: "publicDataWrites",
});
msgpack_map!(AvmAccumulatedData {
    note_hashes: "noteHashes",
    nullifiers: "nullifiers",
    l2_to_l1_msgs: "l2ToL1Msgs",
    public_logs: "publicLogs",
    public_data_writes: "publicDataWrites",
});
msgpack_map!(PublicInputs {
    global_variables: "globalVariables",
    protocol_contracts: "protocolContracts",
    start_tree_snapshots: "startTreeSnapshots",
    start_gas_used: "startGasUsed",
    gas_settings: "gasSettings",
    effective_gas_fees: "effectiveGasFees",
    fee_payer: "feePayer",
    prover_id: "proverId",
    public_call_request_array_lengths: "publicCallRequestArrayLengths",
    public_setup_call_requests: "publicSetupCallRequests",
    public_app_logic_call_requests: "publicAppLogicCallRequests",
    public_teardown_call_request: "publicTeardownCallRequest",
    previous_non_revertible_accumulated_data_array_lengths: "previousNonRevertibleAccumulatedDataArrayLengths",
    previous_revertible_accumulated_data_array_lengths: "previousRevertibleAccumulatedDataArrayLengths",
    previous_non_revertible_accumulated_data: "previousNonRevertibleAccumulatedData",
    previous_revertible_accumulated_data: "previousRevertibleAccumulatedData",
    end_tree_snapshots: "endTreeSnapshots",
    end_gas_used: "endGasUsed",
    accumulated_data_array_lengths: "accumulatedDataArrayLengths",
    accumulated_data: "accumulatedData",
    transaction_fee: "transactionFee",
    reverted: "reverted",
});
#[cfg(not(feature = "pq1fr"))]
msgpack_map!(PublicKeys {
    nullifier_key_hash: "npkMHash",
    incoming_viewing_key: "ivpkM",
    outgoing_viewing_key_hash: "ovpkMHash",
    tagging_key_hash: "tpkMHash",
    message_signing_key_hash: "mspkMHash",
    fallback_key_hash: "fbpkMHash",
});
// pq1-fr (SPEC §4): the incoming viewing key is the hash of an ML-KEM key, one field, under its own
// key `ivpkMHash` where the point `ivpkM` was, so that a decoder of the other format fails on it
// rather than reading a point out of a hash.
#[cfg(feature = "pq1fr")]
msgpack_map!(PublicKeys {
    nullifier_key_hash: "npkMHash",
    incoming_viewing_key_hash: "ivpkMHash",
    outgoing_viewing_key_hash: "ovpkMHash",
    tagging_key_hash: "tpkMHash",
    message_signing_key_hash: "mspkMHash",
    fallback_key_hash: "fbpkMHash",
});
msgpack_map!(PrivateLog { fields: "fields", emitted_length: "emittedLength" });
msgpack_map!(ContractDeploymentData {
    contract_class_logs: "contractClassLogs",
    private_logs: "privateLogs"
});
msgpack_map!(PublicCallRequestWithCalldata { request: "request", calldata: "calldata" });
msgpack_map!(AccumulatedData {
    note_hashes: "noteHashes",
    nullifiers: "nullifiers",
    l2_to_l1_messages: "l2ToL1Messages",
});
msgpack_map!(Tx {
    hash: "hash",
    gas_settings: "gasSettings",
    effective_gas_fees: "effectiveGasFees",
    non_revertible_contract_deployment_data: "nonRevertibleContractDeploymentData",
    revertible_contract_deployment_data: "revertibleContractDeploymentData",
    non_revertible_accumulated_data: "nonRevertibleAccumulatedData",
    revertible_accumulated_data: "revertibleAccumulatedData",
    setup_enqueued_calls: "setupEnqueuedCalls",
    app_logic_enqueued_calls: "appLogicEnqueuedCalls",
    teardown_enqueued_call: "teardownEnqueuedCall",
    gas_used_by_private: "gasUsedByPrivate",
    fee_payer: "feePayer",
});
msgpack_map!(NullifierLeafValue { nullifier: "nullifier" });
msgpack_map!(PublicDataLeafValue { slot: "slot", value: "value" });
msgpack_map!(IndexedLeaf<L> { leaf: "leaf", next_index: "nextIndex", next_key: "nextKey" });
msgpack_map!(LeafUpdateWitnessData<L> { leaf: "leaf", index: "index", path: "path" });
msgpack_map!(BytecodeCommitmentHint {
    hint_key: "hintKey",
    class_id: "classId",
    commitment: "commitment"
});
msgpack_map!(GetSiblingPathHint {
    hint_key: "hintKey",
    tree_id: "treeId",
    index: "index",
    path: "path"
});
msgpack_map!(GetPreviousValueIndexHint {
    hint_key: "hintKey",
    tree_id: "treeId",
    value: "value",
    index: "index",
    already_present: "alreadyPresent",
});
msgpack_map!(GetLeafPreimageHint<L> { hint_key: "hintKey", index: "index", leaf_preimage: "leafPreimage" });
msgpack_map!(GetLeafValueHint {
    hint_key: "hintKey",
    tree_id: "treeId",
    index: "index",
    value: "value"
});
msgpack_map!(SequentialInsertHint<L> {
    hint_key: "hintKey",
    tree_id: "treeId",
    leaf: "leaf",
    low_leaves_witness_data: "lowLeavesWitnessData",
    insertion_witness_data: "insertionWitnessData",
    state_after: "stateAfter",
});
msgpack_map!(AppendLeavesHint {
    hint_key: "hintKey",
    state_after: "stateAfter",
    tree_id: "treeId",
    leaves: "leaves"
});
msgpack_map!(CheckpointActionHint {
    action_counter: "actionCounter",
    old_checkpoint_id: "oldCheckpointId",
    new_checkpoint_id: "newCheckpointId",
});
msgpack_map!(RevertCheckpointHint {
    action_counter: "actionCounter",
    old_checkpoint_id: "oldCheckpointId",
    new_checkpoint_id: "newCheckpointId",
    state_before: "stateBefore",
    state_after: "stateAfter",
});
msgpack_map!(AvmProvingInputs { public_inputs: "publicInputs", hints: "hints" });
msgpack_map!(PublicTxEffect {
    transaction_fee: "transactionFee",
    note_hashes: "noteHashes",
    nullifiers: "nullifiers",
    l2_to_l1_msgs: "l2ToL1Msgs",
    public_logs: "publicLogs",
    public_data_writes: "publicDataWrites",
});

/// `fields` is wrapped in a `ContractClassLogFields { fields }` struct.
impl Decode for ContractClassLog {
    fn decode(value: &Value) -> Result<ContractClassLog> {
        let map = as_map(value)?;
        let fields_map = map
            .iter()
            .find(|(k, _)| k.as_str() == Some("fields"))
            .map(|(_, v)| v)
            .ok_or_else(|| DecodeError::new("missing key 'fields'"))?;
        let fields =
            as_map(fields_map).and_then(|m| field(m, "fields")).map_err(|e| e.at("fields"))?;
        Ok(ContractClassLog {
            contract_address: field(map, "contractAddress")?,
            fields,
            emitted_length: field(map, "emittedLength")?,
        })
    }
}

impl Encode for ContractClassLog {
    fn encode(&self) -> Value {
        Value::Map(vec![
            entry("contractAddress", self.contract_address.encode()),
            entry("fields", Value::Map(vec![entry("fields", self.fields.encode())])),
            entry("emittedLength", self.emitted_length.encode()),
        ])
    }
}

/// The instance fields are flattened into the hint, and the public keys use their hint names.
impl Decode for ContractInstanceHint {
    fn decode(value: &Value) -> Result<ContractInstanceHint> {
        let map = as_map(value)?;
        Ok(ContractInstanceHint {
            hint_key: field(map, "hintKey")?,
            address: field(map, "address")?,
            instance: ContractInstance {
                salt: field(map, "salt")?,
                deployer: field(map, "deployer")?,
                current_contract_class_id: field(map, "currentContractClassId")?,
                original_contract_class_id: field(map, "originalContractClassId")?,
                initialization_hash: field(map, "initializationHash")?,
                immutables_hash: field(map, "immutablesHash")?,
                public_keys: field(map, "publicKeys")?,
            },
        })
    }
}

impl Encode for ContractInstanceHint {
    fn encode(&self) -> Value {
        let i = &self.instance;
        Value::Map(vec![
            entry("hintKey", self.hint_key.encode()),
            entry("address", self.address.encode()),
            entry("salt", i.salt.encode()),
            entry("deployer", i.deployer.encode()),
            entry("currentContractClassId", i.current_contract_class_id.encode()),
            entry("originalContractClassId", i.original_contract_class_id.encode()),
            entry("initializationHash", i.initialization_hash.encode()),
            entry("immutablesHash", i.immutables_hash.encode()),
            entry("publicKeys", i.public_keys.encode()),
        ])
    }
}

impl Decode for ContractClassHint {
    fn decode(value: &Value) -> Result<ContractClassHint> {
        let map = as_map(value)?;
        Ok(ContractClassHint {
            hint_key: field(map, "hintKey")?,
            class: ContractClass {
                id: field(map, "classId")?,
                artifact_hash: field(map, "artifactHash")?,
                private_functions_root: field(map, "privateFunctionsRoot")?,
                packed_bytecode: field::<Bytes>(map, "packedBytecode")?.0,
            },
        })
    }
}

impl Encode for ContractClassHint {
    fn encode(&self) -> Value {
        let c = &self.class;
        Value::Map(vec![
            entry("hintKey", self.hint_key.encode()),
            entry("classId", c.id.encode()),
            entry("artifactHash", c.artifact_hash.encode()),
            entry("privateFunctionsRoot", c.private_functions_root.encode()),
            entry("packedBytecode", Bytes(c.packed_bytecode.clone()).encode()),
        ])
    }
}

/// `debugFunctionNames` is accepted and dropped: the simulator does not use it.
impl Decode for ExecutionHints {
    fn decode(value: &Value) -> Result<ExecutionHints> {
        let map = as_map(value)?;
        Ok(ExecutionHints {
            global_variables: field(map, "globalVariables")?,
            tx: field(map, "tx")?,
            protocol_contracts: field(map, "protocolContracts")?,
            contract_instances: field(map, "contractInstances")?,
            contract_classes: field(map, "contractClasses")?,
            bytecode_commitments: field(map, "bytecodeCommitments")?,
            contract_db_create_checkpoint_hints: field(map, "contractDbCreateCheckpointHints")?,
            contract_db_commit_checkpoint_hints: field(map, "contractDbCommitCheckpointHints")?,
            contract_db_revert_checkpoint_hints: field(map, "contractDbRevertCheckpointHints")?,
            starting_tree_roots: field(map, "startingTreeRoots")?,
            get_sibling_path_hints: field(map, "getSiblingPathHints")?,
            get_previous_value_index_hints: field(map, "getPreviousValueIndexHints")?,
            get_leaf_preimage_hints_public_data_tree: field(
                map,
                "getLeafPreimageHintsPublicDataTree",
            )?,
            get_leaf_preimage_hints_nullifier_tree: field(
                map,
                "getLeafPreimageHintsNullifierTree",
            )?,
            get_leaf_value_hints: field(map, "getLeafValueHints")?,
            sequential_insert_hints_public_data_tree: field(
                map,
                "sequentialInsertHintsPublicDataTree",
            )?,
            sequential_insert_hints_nullifier_tree: field(
                map,
                "sequentialInsertHintsNullifierTree",
            )?,
            append_leaves_hints: field(map, "appendLeavesHints")?,
            create_checkpoint_hints: field(map, "createCheckpointHints")?,
            commit_checkpoint_hints: field(map, "commitCheckpointHints")?,
            revert_checkpoint_hints: field(map, "revertCheckpointHints")?,
        })
    }
}

impl Encode for ExecutionHints {
    fn encode(&self) -> Value {
        Value::Map(vec![
            entry("globalVariables", self.global_variables.encode()),
            entry("tx", self.tx.encode()),
            entry("protocolContracts", self.protocol_contracts.encode()),
            entry("contractInstances", self.contract_instances.encode()),
            entry("contractClasses", self.contract_classes.encode()),
            entry("bytecodeCommitments", self.bytecode_commitments.encode()),
            entry("debugFunctionNames", Value::Array(Vec::new())),
            entry(
                "contractDbCreateCheckpointHints",
                self.contract_db_create_checkpoint_hints.encode(),
            ),
            entry(
                "contractDbCommitCheckpointHints",
                self.contract_db_commit_checkpoint_hints.encode(),
            ),
            entry(
                "contractDbRevertCheckpointHints",
                self.contract_db_revert_checkpoint_hints.encode(),
            ),
            entry("startingTreeRoots", self.starting_tree_roots.encode()),
            entry("getSiblingPathHints", self.get_sibling_path_hints.encode()),
            entry("getPreviousValueIndexHints", self.get_previous_value_index_hints.encode()),
            entry(
                "getLeafPreimageHintsPublicDataTree",
                self.get_leaf_preimage_hints_public_data_tree.encode(),
            ),
            entry(
                "getLeafPreimageHintsNullifierTree",
                self.get_leaf_preimage_hints_nullifier_tree.encode(),
            ),
            entry("getLeafValueHints", self.get_leaf_value_hints.encode()),
            entry(
                "sequentialInsertHintsPublicDataTree",
                self.sequential_insert_hints_public_data_tree.encode(),
            ),
            entry(
                "sequentialInsertHintsNullifierTree",
                self.sequential_insert_hints_nullifier_tree.encode(),
            ),
            entry("appendLeavesHints", self.append_leaves_hints.encode()),
            entry("createCheckpointHints", self.create_checkpoint_hints.encode()),
            entry("commitCheckpointHints", self.commit_checkpoint_hints.encode()),
            entry("revertCheckpointHints", self.revert_checkpoint_hints.encode()),
        ])
    }
}

const INSTRUCTIONS_EXECUTED_STAT: &str = "total_instructions_executed";

/// Decodes the fields of a C++ `TxSimulationResult` that this simulator also produces. Call stack
/// metadata, debug logs and hints are ignored.
impl Decode for TxSimulationResult {
    fn decode(value: &Value) -> Result<TxSimulationResult> {
        let map = as_map(value)?;
        let stats: Option<Value> =
            map.iter().find(|(k, _)| k.as_str() == Some("stats")).map(|(_, v)| v.clone());
        let instructions_executed = match stats {
            Some(Value::Map(entries)) => entries
                .iter()
                .find(|(k, _)| k.as_str() == Some(INSTRUCTIONS_EXECUTED_STAT))
                .and_then(|(_, v)| v.as_str())
                .and_then(|s| s.parse().ok())
                .unwrap_or_default(),
            _ => 0,
        };
        Ok(TxSimulationResult {
            gas_used: field(map, "gasUsed")?,
            revert_code: field(map, "revertCode")?,
            public_tx_effect: field(map, "publicTxEffect")?,
            public_inputs: optional_field(map, "publicInputs")?,
            instructions_executed,
        })
    }
}

/// Encodes with the keys of the C++ result: no call stack metadata, no debug logs, no hints.
impl Encode for TxSimulationResult {
    fn encode(&self) -> Value {
        let stats: BTreeMap<&str, String> =
            [(INSTRUCTIONS_EXECUTED_STAT, self.instructions_executed.to_string())]
                .into_iter()
                .collect();
        Value::Map(vec![
            entry("gasUsed", self.gas_used.encode()),
            entry("revertCode", self.revert_code.encode()),
            entry("publicTxEffect", self.public_tx_effect.encode()),
            entry("callStackMetadata", Value::Array(Vec::new())),
            entry("logs", Value::Array(Vec::new())),
            entry("publicInputs", self.public_inputs.encode()),
            entry("hints", Value::Nil),
            entry(
                "stats",
                Value::Map(
                    stats.into_iter().map(|(k, v)| (Value::from(k), Value::from(v))).collect(),
                ),
            ),
        ])
    }
}
