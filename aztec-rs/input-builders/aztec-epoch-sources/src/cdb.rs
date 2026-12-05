//! The contracts deployed before the epoch, read from the node's contract database.

use std::collections::BTreeMap;

use avm_simulator::contracts::canonical_bytecode_payload;
use aztec_core::types::{
    AztecAddress, ContractClassId, ContractInstance, PublicKeys, PublishedContractClass,
};
#[cfg(not(feature = "pq1fr"))]
use aztec_crypto::Point;
use aztec_crypto::{Fr, FrKey};
use aztec_epoch_builder::seed::{ContractBase, SourceError};
use serde::Deserialize;

use crate::CallClock;
#[cfg(feature = "ipc-runtime")]
use crate::cdb_wire::IpcError;
use crate::cdb_wire::{Backend, Bin32, CdbApi};

/// A byte string that msgpack carries as `bin`, as a string or as an array of integers,
/// whichever the sender's encoder chose.
struct Bytes(Vec<u8>);

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Bytes, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Bytes;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a byte string")
            }

            fn visit_bytes<E>(self, v: &[u8]) -> Result<Bytes, E> {
                Ok(Bytes(v.to_vec()))
            }

            fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Bytes, E> {
                Ok(Bytes(v))
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Bytes, A::Error> {
                let mut bytes = Vec::new();
                while let Some(byte) = seq.next_element::<u8>()? {
                    bytes.push(byte);
                }
                Ok(Bytes(bytes))
            }
        }

        deserializer.deserialize_byte_buf(Visitor)
    }
}

impl Bytes {
    fn field(&self, what: &str) -> Result<Fr, String> {
        let bytes: [u8; 32] = self
            .0
            .as_slice()
            .try_into()
            .map_err(|_| format!("{what} is {} bytes, not 32", self.0.len()))?;
        Fr::from_be_bytes_canonical(&bytes).ok_or_else(|| format!("{what} is not canonical"))
    }
}

#[cfg(not(feature = "pq1fr"))]
#[derive(Deserialize)]
struct WirePoint {
    x: Bytes,
    y: Bytes,
}

#[derive(Deserialize)]
struct WirePublicKeys {
    #[serde(rename = "npkMHash")]
    npk_m_hash: Bytes,
    #[cfg(not(feature = "pq1fr"))]
    #[serde(rename = "ivpkM")]
    ivpk_m: WirePoint,
    /// pq1-fr: the hash of the account's ML-KEM key, one field, under its own key (aztec-wire's
    /// `PublicKeys`).
    #[cfg(feature = "pq1fr")]
    #[serde(rename = "ivpkMHash")]
    ivpk_m_hash: Bytes,
    #[serde(rename = "ovpkMHash")]
    ovpk_m_hash: Bytes,
    #[serde(rename = "tpkMHash")]
    tpk_m_hash: Bytes,
    #[serde(rename = "mspkMHash")]
    mspk_m_hash: Bytes,
    #[serde(rename = "fbpkMHash")]
    fbpk_m_hash: Bytes,
}

/// What the node's contract database answers to `GetContractInstance`, a msgpack map.
#[derive(Deserialize)]
struct WireInstance {
    salt: Bytes,
    deployer: Bytes,
    #[serde(rename = "originalContractClassId")]
    original_contract_class_id: Bytes,
    #[serde(rename = "initializationHash")]
    initialization_hash: Bytes,
    #[serde(rename = "immutablesHash")]
    immutables_hash: Bytes,
    #[serde(rename = "publicKeys")]
    public_keys: WirePublicKeys,
}

/// What the node's contract database answers to `GetContractClass`, a msgpack map.
#[derive(Deserialize)]
struct WireClass {
    id: Bytes,
    #[serde(rename = "artifactHash")]
    artifact_hash: Bytes,
    #[serde(rename = "privateFunctionsRoot")]
    private_functions_root: Bytes,
    #[serde(rename = "packedBytecode")]
    packed_bytecode: Bytes,
}

/// Decodes a `GetContractInstance` answer. The instance's current class id is not the answer's
/// to give (it depends on the registered timestamp, and the epoch computes it from its own
/// storage), so it is set to the original class id.
pub fn decode_instance(bytes: &[u8]) -> Result<ContractInstance, String> {
    let wire: WireInstance = rmp_serde::from_slice(bytes).map_err(|e| e.to_string())?;
    let keys = &wire.public_keys;
    let original = wire.original_contract_class_id.field("originalContractClassId")?;
    Ok(ContractInstance {
        salt: wire.salt.field("salt")?,
        deployer: wire.deployer.field("deployer")?,
        current_contract_class_id: original,
        original_contract_class_id: original,
        initialization_hash: wire.initialization_hash.field("initializationHash")?,
        immutables_hash: wire.immutables_hash.field("immutablesHash")?,
        public_keys: PublicKeys {
            nullifier_key_hash: keys.npk_m_hash.field("npkMHash")?,
            #[cfg(not(feature = "pq1fr"))]
            incoming_viewing_key: Point {
                x: keys.ivpk_m.x.field("ivpkM.x")?,
                y: keys.ivpk_m.y.field("ivpkM.y")?,
            },
            #[cfg(feature = "pq1fr")]
            incoming_viewing_key_hash: keys.ivpk_m_hash.field("ivpkMHash")?,
            outgoing_viewing_key_hash: keys.ovpk_m_hash.field("ovpkMHash")?,
            tagging_key_hash: keys.tpk_m_hash.field("tpkMHash")?,
            message_signing_key_hash: keys.mspk_m_hash.field("mspkMHash")?,
            fallback_key_hash: keys.fbpk_m_hash.field("fbpkMHash")?,
        },
    })
}

/// Decodes a `GetContractClass` answer for the class `expected`: the class's published payload
/// is the canonical one for its bytecode. The id the answer carries must be `expected`.
pub fn decode_class(
    expected: &ContractClassId,
    bytes: &[u8],
) -> Result<PublishedContractClass, String> {
    let wire: WireClass = rmp_serde::from_slice(bytes).map_err(|e| e.to_string())?;
    let id = wire.id.field("id")?;
    if id != *expected {
        return Err(format!("the answer is for class {id:?}"));
    }
    Ok(PublishedContractClass {
        artifact_hash: wire.artifact_hash.field("artifactHash")?,
        private_functions_root: wire.private_functions_root.field("privateFunctionsRoot")?,
        payload: canonical_bytecode_payload(&wire.packed_bytecode.0),
    })
}

/// A backend that adds the time of its calls to a clock.
struct Timed<B> {
    inner: B,
    clock: CallClock,
}

impl<B: Backend> Backend for Timed<B> {
    fn call(&mut self, input: &[u8]) -> crate::cdb_wire::Result<Vec<u8>> {
        let Timed { inner, clock } = self;
        clock.time(|| inner.call(input))
    }

    fn destroy(&mut self) -> crate::cdb_wire::Result<()> {
        self.inner.destroy()
    }
}

/// The contracts deployed before the epoch, read from the node's contract database (cdb) under a
/// fork key the node registered for the builder. It asks `GetContractInstance` and
/// `GetContractClass` only: never `AddContracts`, never a checkpoint.
///
/// Every answer, an absence included, is cached for the life of the source, because these
/// answers never change once the contract is deployed, a replay after a rollback must get the
/// same answers, and a miss is a round trip into the node. What to know about the service:
///
/// 1. **Latency.** cdb's server runs on the node's JavaScript event loop, so each miss is a round
///    trip whose latency depends on the node's load.
/// 2. **The fork key.** It must not collide with the wsdb fork ids that the node's own AVM
///    simulations register; the node registers and unregisters it.
/// 3. **The registered timestamp** shapes the answer's `currentContractClassId` only, which this
///    source ignores: the epoch computes the current class id from its own storage. The archiver
///    finds an instance by address whatever block deployed it, so no timestamp filters it.
/// 4. **The archiver lags the blocks the builder processes.** Contracts deployed within the epoch
///    come from the builder's overlay, not from here. An answer that is "too new" is harmless
///    (the overlay answers first); an absent instance of a contract whose deployment nullifier
///    exists is fatal to the simulation, and [`missing_instances`](CdbContractBase::missing_instances)
///    names the addresses that were asked and not found.
/// 5. **Bytecode** crosses JavaScript as msgpack, so a class is cached by id, and the
///    simulation's `check_contract_class` checks every class against its id; the payload given is
///    the canonical one for the bytecode.
pub struct CdbContractBase<B: Backend> {
    api: CdbApi<Timed<B>>,
    clock: CallClock,
    fork_id: u64,
    instances: BTreeMap<FrKey, (AztecAddress, Option<ContractInstance>)>,
    classes: BTreeMap<FrKey, (ContractClassId, Option<PublishedContractClass>)>,
    calls: u64,
}

#[cfg(feature = "ipc-runtime")]
impl CdbContractBase<ipc_runtime::IpcClient> {
    /// Connects to the contract database listening on the socket at `path`, under the fork key
    /// `fork_id`.
    pub fn connect(path: &str, fork_id: u64) -> Result<Self, SourceError> {
        let backend = ipc_runtime::IpcClient::from_path(path).map_err(|e| {
            SourceError(format!("cdb connect: {}", IpcError::Connection(e.to_string())))
        })?;
        Ok(CdbContractBase::new(backend, fork_id))
    }
}

impl<B: Backend> CdbContractBase<B> {
    /// A contract base over `backend`, under the fork key `fork_id`.
    pub fn new(backend: B, fork_id: u64) -> Self {
        let clock = CallClock::default();
        CdbContractBase {
            api: CdbApi::new(Timed { inner: backend, clock: clock.clone() }),
            clock,
            fork_id,
            instances: BTreeMap::new(),
            classes: BTreeMap::new(),
            calls: 0,
        }
    }

    /// The calls made to the database so far.
    pub fn calls(&self) -> u64 {
        self.calls
    }

    /// The time the calls so far took, in microseconds.
    pub fn micros(&self) -> u64 {
        self.clock.micros()
    }

    /// The addresses that were asked for and that the database does not know.
    pub fn missing_instances(&self) -> Vec<AztecAddress> {
        self.instances.values().filter(|(_, i)| i.is_none()).map(|(a, _)| *a).collect()
    }

    /// The class ids that were asked for and that the database does not know.
    pub fn missing_classes(&self) -> Vec<ContractClassId> {
        self.classes.values().filter(|(_, c)| c.is_none()).map(|(id, _)| *id).collect()
    }
}

impl<B: Backend> ContractBase for CdbContractBase<B> {
    fn instance(
        &mut self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, SourceError> {
        if let Some((_, answer)) = self.instances.get(&address.key()) {
            return Ok(*answer);
        }
        self.calls += 1;
        let reply = self
            .api
            .get_contract_instance(Bin32(address.to_be_bytes()), self.fork_id)
            .map_err(|e| SourceError(format!("cdb GetContractInstance for {address:?}: {e}")))?;
        let answer = reply
            .instance
            .map(|bytes| decode_instance(&bytes))
            .transpose()
            .map_err(|e| SourceError(format!("cdb instance at {address:?}: {e}")))?;
        self.instances.insert(address.key(), (*address, answer));
        Ok(answer)
    }

    fn class(
        &mut self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, SourceError> {
        if let Some((_, answer)) = self.classes.get(&class_id.key()) {
            return Ok(answer.clone());
        }
        self.calls += 1;
        let reply = self
            .api
            .get_contract_class(Bin32(class_id.to_be_bytes()), self.fork_id)
            .map_err(|e| SourceError(format!("cdb GetContractClass for {class_id:?}: {e}")))?;
        let answer = reply
            .contract_class
            .map(|bytes| decode_class(class_id, &bytes))
            .transpose()
            .map_err(|e| SourceError(format!("cdb class {class_id:?}: {e}")))?;
        self.classes.insert(class_id.key(), (*class_id, answer.clone()));
        Ok(answer)
    }
}
