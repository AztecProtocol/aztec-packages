//! The cdb client against the schema: what it sends, how it decodes the node's answers and what
//! it caches. The node's own contract database server is TypeScript inside the node and cannot
//! run here, so the exchange with the real server is checked by the end-to-end run, not in this
//! crate.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use avm_simulator::contracts::canonical_bytecode_payload;
use aztec_core::types::{ContractClassId, ContractInstance, PublicKeys};
use aztec_crypto::Fr;
#[cfg(not(feature = "pq1fr"))]
use aztec_crypto::Point;
use aztec_epoch_builder::seed::{ContractBase, HintingContracts};
use aztec_epoch_sources::CdbContractBase;
use aztec_epoch_sources::cdb::{decode_class, decode_instance};
use aztec_epoch_sources::cdb_wire::{
    Backend, CdbGetContractClassResponse, CdbGetContractInstanceResponse, IpcError, Response,
    Result,
};
use rmpv::Value;

fn bin(value: Fr) -> Value {
    Value::Binary(value.to_be_bytes().to_vec())
}

fn key(name: &str, value: Value) -> (Value, Value) {
    (Value::String(name.into()), value)
}

fn encode(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, value).unwrap();
    bytes
}

fn instance() -> ContractInstance {
    let f = |n: u64| Fr::from_u64(n);
    ContractInstance {
        salt: f(11),
        deployer: f(12),
        current_contract_class_id: f(13),
        original_contract_class_id: f(13),
        initialization_hash: f(14),
        immutables_hash: f(15),
        public_keys: PublicKeys {
            nullifier_key_hash: f(21),
            #[cfg(not(feature = "pq1fr"))]
            incoming_viewing_key: Point { x: f(22), y: f(23) },
            #[cfg(feature = "pq1fr")]
            incoming_viewing_key_hash: f(22),
            outgoing_viewing_key_hash: f(24),
            tagging_key_hash: f(25),
            message_signing_key_hash: f(26),
            fallback_key_hash: f(27),
        },
    }
}

/// An instance as the node's server sends it, with a current class id that is not the original.
fn instance_map(i: &ContractInstance) -> Value {
    let keys = &i.public_keys;
    Value::Map(vec![
        key("salt", bin(i.salt)),
        key("deployer", bin(i.deployer)),
        key("currentContractClassId", bin(Fr::from_u64(999))),
        key("originalContractClassId", bin(i.original_contract_class_id)),
        key("initializationHash", bin(i.initialization_hash)),
        key("immutablesHash", bin(i.immutables_hash)),
        key(
            "publicKeys",
            Value::Map(vec![
                key("npkMHash", bin(keys.nullifier_key_hash)),
                #[cfg(not(feature = "pq1fr"))]
                key(
                    "ivpkM",
                    Value::Map(vec![
                        key("x", bin(keys.incoming_viewing_key.x)),
                        key("y", bin(keys.incoming_viewing_key.y)),
                    ]),
                ),
                #[cfg(feature = "pq1fr")]
                key("ivpkMHash", bin(keys.incoming_viewing_key_hash)),
                key("ovpkMHash", bin(keys.outgoing_viewing_key_hash)),
                key("tpkMHash", bin(keys.tagging_key_hash)),
                key("mspkMHash", bin(keys.message_signing_key_hash)),
                key("fbpkMHash", bin(keys.fallback_key_hash)),
            ]),
        ),
    ])
}

fn bytecode() -> Vec<u8> {
    (0..100u8).collect()
}

fn class_map(id: Fr) -> Value {
    Value::Map(vec![
        key("id", bin(id)),
        key("artifactHash", bin(Fr::from_u64(31))),
        key("privateFunctionsRoot", bin(Fr::from_u64(32))),
        key("packedBytecode", Value::Binary(bytecode())),
    ])
}

#[derive(Default)]
struct Script {
    requests: Vec<Vec<u8>>,
    replies: VecDeque<Result<Vec<u8>>>,
}

/// A backend that records requests and plays back scripted replies.
struct Scripted(Rc<RefCell<Script>>);

impl Backend for Scripted {
    fn call(&mut self, input: &[u8]) -> Result<Vec<u8>> {
        let mut script = self.0.borrow_mut();
        script.requests.push(input.to_vec());
        script.replies.pop_front().expect("a scripted reply")
    }

    fn destroy(&mut self) -> Result<()> {
        Ok(())
    }
}

fn instance_reply(bytes: Option<Vec<u8>>) -> Result<Vec<u8>> {
    let response = Response::CdbGetContractInstanceResponse(CdbGetContractInstanceResponse {
        instance: bytes,
    });
    Ok(rmp_serde::to_vec_named(&response).unwrap())
}

fn class_reply(bytes: Option<Vec<u8>>) -> Result<Vec<u8>> {
    let response = Response::CdbGetContractClassResponse(CdbGetContractClassResponse {
        contract_class: bytes,
    });
    Ok(rmp_serde::to_vec_named(&response).unwrap())
}

fn scripted() -> (CdbContractBase<Scripted>, Rc<RefCell<Script>>) {
    let script = Rc::new(RefCell::new(Script::default()));
    (CdbContractBase::new(Scripted(script.clone()), 7), script)
}

#[test]
fn an_instance_decodes_with_the_original_class_as_its_current_one() {
    let expected = instance();
    let decoded = decode_instance(&encode(&instance_map(&expected))).unwrap();
    assert_eq!(decoded, expected);
    assert_eq!(decoded.current_contract_class_id, decoded.original_contract_class_id);
}

#[test]
fn a_class_decodes_with_the_canonical_payload() {
    let id = Fr::from_u64(5);
    let class = decode_class(&id, &encode(&class_map(id))).unwrap();
    assert_eq!(class.artifact_hash, Fr::from_u64(31));
    assert_eq!(class.private_functions_root, Fr::from_u64(32));
    assert_eq!(class.payload, canonical_bytecode_payload(&bytecode()));
}

#[test]
fn malformed_answers_are_errors_that_say_what_is_wrong() {
    let id = Fr::from_u64(5);
    let wrong_id = decode_class(&Fr::from_u64(6), &encode(&class_map(id))).unwrap_err();
    assert!(wrong_id.contains("is for class"), "{wrong_id}");

    let Value::Map(mut fields) = instance_map(&instance()) else { unreachable!() };
    fields[0] = key("salt", Value::Binary(vec![1, 2, 3]));
    let short = decode_instance(&encode(&Value::Map(fields))).unwrap_err();
    assert!(short.contains("salt is 3 bytes"), "{short}");

    let Value::Map(mut fields) = instance_map(&instance()) else { unreachable!() };
    fields.remove(5);
    assert!(decode_instance(&encode(&Value::Map(fields))).is_err());

    let not_canonical = [0xffu8; 32];
    let Value::Map(mut fields) = instance_map(&instance()) else { unreachable!() };
    fields[0] = key("salt", Value::Binary(not_canonical.to_vec()));
    let big = decode_instance(&encode(&Value::Map(fields))).unwrap_err();
    assert!(big.contains("not canonical"), "{big}");

    assert!(decode_instance(&[0xc1]).is_err());
}

#[test]
fn a_request_names_the_command_the_address_and_the_fork() {
    let (mut base, script) = scripted();
    script.borrow_mut().replies.push_back(instance_reply(None));
    let address = Fr::from_u64(0x1234);
    assert_eq!(base.instance(&address).unwrap(), None);

    let request = rmpv::decode::read_value(&mut script.borrow().requests[0].as_slice()).unwrap();
    let Value::Array(commands) = request else { panic!("a request is an array of commands") };
    let Value::Array(command) = &commands[0] else { panic!("a command is [name, payload]") };
    assert_eq!(command[0], Value::String("CdbGetContractInstance".into()));
    let Value::Map(payload) = &command[1] else { panic!("a payload is a map") };
    let field =
        |name: &str| payload.iter().find(|(k, _)| k.as_str() == Some(name)).unwrap().1.clone();
    assert_eq!(field("address"), bin(address));
    assert_eq!(field("forkId").as_u64(), Some(7));
}

#[test]
fn every_answer_is_cached_for_the_life_of_the_source() {
    let (mut base, script) = scripted();
    let expected = instance();
    let address = Fr::from_u64(0x1234);
    let id: ContractClassId = Fr::from_u64(5);
    {
        let mut script = script.borrow_mut();
        script.replies.push_back(instance_reply(Some(encode(&instance_map(&expected)))));
        script.replies.push_back(instance_reply(None));
        script.replies.push_back(class_reply(Some(encode(&class_map(id)))));
        script.replies.push_back(class_reply(None));
    }
    let absent = Fr::from_u64(0x9999);
    let other_class = Fr::from_u64(6);
    for _ in 0..3 {
        assert_eq!(base.instance(&address).unwrap(), Some(expected));
        assert_eq!(base.instance(&absent).unwrap(), None);
        assert!(base.class(&id).unwrap().is_some());
        assert_eq!(base.class(&other_class).unwrap(), None);
    }
    assert_eq!(base.calls(), 4);
    assert_eq!(script.borrow().requests.len(), 4);
    assert_eq!(base.missing_instances(), vec![absent]);
    assert_eq!(base.missing_classes(), vec![other_class]);
}

#[test]
fn a_failed_call_names_the_query_and_is_not_cached() {
    let (mut base, script) = scripted();
    let address = Fr::from_u64(0x1234);
    script.borrow_mut().replies.push_back(Err(IpcError::Backend("node is busy".into())));
    let error = base.instance(&address).unwrap_err();
    assert!(error.0.contains("GetContractInstance") && error.0.contains("node is busy"), "{error}");
    assert!(base.missing_instances().is_empty());

    script.borrow_mut().replies.push_back(instance_reply(Some(encode(&instance_map(&instance())))));
    assert_eq!(base.instance(&address).unwrap(), Some(instance()));
}

#[test]
fn the_recorded_seed_replays_what_the_database_answered() {
    let (base, script) = scripted();
    let expected = instance();
    let id = Fr::from_u64(5);
    {
        let mut script = script.borrow_mut();
        script.replies.push_back(instance_reply(Some(encode(&instance_map(&expected)))));
        script.replies.push_back(class_reply(Some(encode(&class_map(id)))));
        script.replies.push_back(class_reply(None));
    }
    let address = Fr::from_u64(0x1234);
    let unknown = Fr::from_u64(6);
    let mut hinting = HintingContracts::new(base);
    let instance = hinting.instance(&address).unwrap();
    let class = hinting.class(&id).unwrap();
    assert_eq!(hinting.class(&unknown).unwrap(), None);
    assert_eq!(hinting.instance(&address).unwrap(), instance);

    let mut seeded = aztec_epoch_builder::seed::SeededContracts::new(&hinting.seed());
    assert_eq!(seeded.instance(&address).unwrap(), instance);
    assert_eq!(seeded.class(&id).unwrap(), class);
    assert_eq!(seeded.class(&unknown).unwrap(), None);
}
