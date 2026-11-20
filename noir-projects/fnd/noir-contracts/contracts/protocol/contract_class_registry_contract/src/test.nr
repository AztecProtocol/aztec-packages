use crate::ContractClassRegistry::publish;
use aztec::{
    context::inputs::PrivateContextInputs,
    protocol::{
        abis::{
            block_header::BlockHeader, call_context::CallContext,
            private_circuit_public_inputs::PrivateCircuitPublicInputs, transaction::tx_context::TxContext,
        },
        address::AztecAddress,
        constants::{
            CONTRACT_CLASS_LOG_HEADER_LENGTH, CONTRACT_CLASS_LOG_SIZE_IN_FIELDS, CONTRACT_CLASS_PUBLISHED_MAGIC_VALUE,
            MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS,
        },
        contract_class_id::ContractClassId,
        hash::{compute_contract_class_log_hash, compute_contract_class_log_payload_digest},
        traits::{Empty, FromField, ToField},
    },
};
use std::test::OracleMock;

global REGISTRY_ADDRESS: Field = 3;

/// The packed public bytecode of a 300-byte bytecode, `(7 * i + 3) % 256` for `i` in `0..300`: its length in bytes,
/// then 31-byte chunks, the last one zero-padded after its bytes.
global TEST_VECTOR_PACKED_BYTECODE: [Field; 11] = [
    0x12c,
    0x30a11181f262d343b424950575e656c737a81888f969da4abb2b9c0c7ced5,
    0xdce3eaf1f8ff060d141b222930373e454c535a61686f767d848b9299a0a7ae,
    0xb5bcc3cad1d8dfe6edf4fb020910171e252c333a41484f565d646b72798087,
    0x8e959ca3aab1b8bfc6cdd4dbe2e9f0f7fe050c131a21282f363d444b525960,
    0x676e757c838a91989fa6adb4bbc2c9d0d7dee5ecf3fa01080f161d242b3239,
    0x40474e555c636a71787f868d949ba2a9b0b7bec5ccd3dae1e8eff6fd040b12,
    0x1920272e353c434a51585f666d747b828990979ea5acb3bac1c8cfd6dde4eb,
    0xf2f900070e151c232a31383f464d545b626970777e858c939aa1a8afb6bdc4,
    0xcbd2d9e0e7eef5fc030a11181f262d343b424950575e656c737a81888f969d,
    0xa4abb2b9c0c7ced5dce3eaf1f8ff060d141b22293000000000000000000000,
];
global TEST_VECTOR_ARTIFACT_HASH: Field = 0xa11ce;
global TEST_VECTOR_PRIVATE_FUNCTIONS_ROOT: Field = 0xb0b;
// Computed independently of the Noir code, with Python's hashlib and TypeScript's `poseidon2Hash`.
global TEST_VECTOR_COMMITMENT: Field = 0xb81dfb8c7874d6ae26a777cc9f5834820d7614750982a7e2237d847cae25f4;
global TEST_VECTOR_CLASS_ID: Field = 0x068a9ef81fff9fea058de0cd1dea0fef6c41d0452e78ed8ed301892db6921343;

/// Mocks the oracles `publish` calls, with the test vector's bytecode in the capsule. Returns the mock of the oracle
/// that receives the contract class log's fields.
unconstrained fn mock_oracles() -> OracleMock {
    let mut packed_public_bytecode = [0; MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS];
    for i in 0..TEST_VECTOR_PACKED_BYTECODE.len() {
        packed_public_bytecode[i] = TEST_VECTOR_PACKED_BYTECODE[i];
    }
    let _ = OracleMock::mock("aztec_protocol_misc_assertCompatibleOracleVersion");
    let _ = OracleMock::mock("aztec_protocol_utl_getCapsule").returns(Option::some(packed_public_bytecode));
    let _ = OracleMock::mock("aztec_protocol_prv_notifyCreatedNullifier");
    let _ = OracleMock::mock("aztec_protocol_misc_log");
    OracleMock::mock("aztec_protocol_prv_notifyCreatedContractClassLog")
}

fn publish_with_commitment(public_bytecode_commitment: Field) -> PrivateCircuitPublicInputs {
    let mut call_context = CallContext::empty();
    call_context.contract_address = AztecAddress::from_field(REGISTRY_ADDRESS);
    let inputs = PrivateContextInputs {
        call_context,
        anchor_block_header: BlockHeader::empty(),
        tx_context: TxContext::empty(),
        start_side_effect_counter: 0,
        protocol_nullifier: 0,
    };
    publish(
        inputs,
        TEST_VECTOR_ARTIFACT_HASH,
        TEST_VECTOR_PRIVATE_FUNCTIONS_ROOT,
        public_bytecode_commitment,
    )
}

#[test]
fn publish_ties_the_class_id_nullifier_to_the_published_log() {
    // Safety: test setup.
    let log_mock = unsafe { mock_oracles() };

    let outputs = publish_with_commitment(TEST_VECTOR_COMMITMENT);

    let log_hash = outputs.contract_class_logs_hashes.array[0].inner;
    // Safety: test setup.
    let (_, fields, length, _): (AztecAddress, [Field; CONTRACT_CLASS_LOG_SIZE_IN_FIELDS], u32, u32) =
        unsafe { log_mock.get_last_params() };
    assert_eq(outputs.contract_class_logs_hashes.length, 1);
    assert_eq(length, log_hash.length);
    assert_eq(length, CONTRACT_CLASS_LOG_HEADER_LENGTH + TEST_VECTOR_PACKED_BYTECODE.len());

    // The published fields: the header, then the packed bytecode, and nothing after the log's length.
    let mut header = [0; CONTRACT_CLASS_LOG_HEADER_LENGTH];
    for i in 0..CONTRACT_CLASS_LOG_HEADER_LENGTH {
        header[i] = fields[i];
    }
    let mut payload = [0; CONTRACT_CLASS_LOG_SIZE_IN_FIELDS - CONTRACT_CLASS_LOG_HEADER_LENGTH];
    for i in 0..payload.len() {
        payload[i] = fields[CONTRACT_CLASS_LOG_HEADER_LENGTH + i];
    }
    for i in 0..TEST_VECTOR_PACKED_BYTECODE.len() {
        assert_eq(payload[i], TEST_VECTOR_PACKED_BYTECODE[i]);
    }
    for i in 0..CONTRACT_CLASS_LOG_SIZE_IN_FIELDS {
        if i >= length {
            assert_eq(fields[i], 0);
        }
    }

    // The log hash is the hash of the published header and the digest of the published payload, as the epoch program
    // checks it.
    // Safety: test computation.
    let payload_digest =
        unsafe { compute_contract_class_log_payload_digest(payload, length - CONTRACT_CLASS_LOG_HEADER_LENGTH) };
    assert_eq(log_hash.value, compute_contract_class_log_hash(header, payload_digest));

    // The nullifier is the class id derived from that digest, and the header holds the same class id.
    let class_id = ContractClassId::compute(
        TEST_VECTOR_ARTIFACT_HASH,
        TEST_VECTOR_PRIVATE_FUNCTIONS_ROOT,
        payload_digest,
    )
        .to_field();
    assert_eq(outputs.nullifiers.length, 1);
    assert_eq(outputs.nullifiers.array[0].inner.value, class_id);
    assert_eq(
        header,
        [
            CONTRACT_CLASS_PUBLISHED_MAGIC_VALUE,
            class_id,
            1,
            TEST_VECTOR_ARTIFACT_HASH,
            TEST_VECTOR_PRIVATE_FUNCTIONS_ROOT,
        ],
    );

    assert_eq(payload_digest, TEST_VECTOR_COMMITMENT);
    assert_eq(class_id, TEST_VECTOR_CLASS_ID);
}

#[test(should_fail_with = "Public bytecode does not match its commitment")]
fn publish_fails_with_a_wrong_commitment() {
    // Safety: test setup.
    let _ = unsafe { mock_oracles() };

    let _ = publish_with_commitment(TEST_VECTOR_COMMITMENT + 1);
}
