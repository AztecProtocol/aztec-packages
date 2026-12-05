//! Contract instance lookup and bytecode retrieval.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use aztec_crypto::advice::Advisor;
use aztec_crypto::{Fr, FrKey};

use crate::db::{ContractDb, MerkleDb};
use crate::errors::{BytecodeRetrievalError, FetchError, SimulationError, StepError};
use crate::instruction_cache::{CachedInstruction, InstructionCache};
use crate::world_state::WorldState;
use aztec_core::constants::{
    CONTRACT_CLASS_LOG_HEADER_LENGTH, CONTRACT_CLASS_LOG_SIZE_IN_FIELDS, MAX_PROTOCOL_CONTRACTS,
    MAX_PUBLIC_CALLS_TO_UNIQUE_CONTRACT_CLASS_IDS, TIMESTAMP_OF_CHANGE_BIT_SIZE,
    UPDATES_DELAYED_PUBLIC_MUTABLE_METADATA_BIT_SIZE,
};
use aztec_core::hashing::{
    compute_contract_address, compute_contract_class_id, contract_update_hash_leaf_slot,
    delayed_public_mutable_values_hash, sha256_to_field,
};
use aztec_core::types::{AztecAddress, ContractClassId, ContractInstance, ProtocolContracts};

/// The canonical address of a protocol contract is its 1-based index in the protocol contracts.
pub fn protocol_contract_index(address: &AztecAddress) -> Option<usize> {
    let index = usize::try_from((*address - Fr::ONE).to_u32()?).ok()?;
    (index < MAX_PROTOCOL_CONTRACTS).then_some(index)
}

/// The deployed instance at `address`, if any, checked.
///
/// Protocol contracts are deployed when the protocol contracts list has a derived address for
/// them; their instance must derive that address and keep its original class. Any other contract
/// is deployed when its deployment nullifier exists; its instance must derive its address, and its
/// current class id must be the one its class updates give at `timestamp`
/// ([`check_current_class_id`]). Each address is derived once per batch, in `instances`.
pub fn get_contract_instance<C: ContractDb, M: MerkleDb>(
    contract_db: &C,
    world: &mut WorldState<M>,
    protocol_contracts: &ProtocolContracts,
    instances: &mut DerivedInstances,
    address: &AztecAddress,
    timestamp: u64,
    advisor: &dyn Advisor,
) -> Result<Option<ContractInstance>, SimulationError> {
    let instance = contract_db.get_contract_instance(address)?;
    if let Some(index) = protocol_contract_index(address) {
        let derived = protocol_contracts.derived_addresses.get(index).copied().unwrap_or_default();
        if derived.is_zero() == instance.is_some() {
            return Err(SimulationError::Assertion(
                "protocol contract instance does not match its derived address",
            ));
        }
        if let Some(i) = &instance {
            if i.current_contract_class_id != i.original_contract_class_id {
                return Err(SimulationError::Assertion("protocol contract class was updated"));
            }
            instances.check(address, i, &derived, advisor)?;
        }
        return Ok(instance);
    }
    if !world.contract_deployment_nullifier_exists(address)? {
        return Ok(None);
    }
    let instance =
        instance.ok_or(SimulationError::Assertion("deployed contract instance not found"))?;
    let update_hash_leaf_slot = instances.check(address, &instance, address, advisor)?;
    check_current_class_id(
        contract_db,
        world,
        address,
        &update_hash_leaf_slot,
        &instance,
        timestamp,
    )?;
    Ok(Some(instance))
}

/// The contract instances whose addresses a batch of transactions has derived, by the address
/// they were retrieved at, with the leaf slot of their class updates' hash.
#[derive(Clone, Default)]
pub struct DerivedInstances {
    by_address: BTreeMap<FrKey, (ContractInstance, Fr)>,
}

impl DerivedInstances {
    /// Checks that `instance`, retrieved at `address`, derives `derived`, and returns the leaf
    /// slot of its class updates' hash ([`contract_update_hash_leaf_slot`]). An instance this batch
    /// derived before, at the same address, is not derived again: its fields are compared, all but
    /// the current class id, which is not part of the address.
    fn check(
        &mut self,
        address: &AztecAddress,
        instance: &ContractInstance,
        derived: &AztecAddress,
        advisor: &dyn Advisor,
    ) -> Result<Fr, SimulationError> {
        let key = ContractInstance { current_contract_class_id: Fr::ZERO, ..*instance };
        if let Some((known, leaf_slot)) = self.by_address.get(&address.key())
            && *known == key
        {
            return Ok(*leaf_slot);
        }
        if compute_contract_address(instance, advisor) != Some(*derived) {
            return Err(SimulationError::InvalidContractInstance(
                "the instance does not derive its address",
            ));
        }
        let leaf_slot = contract_update_hash_leaf_slot(address);
        self.by_address.insert(address.key(), (key, leaf_slot));
        Ok(leaf_slot)
    }
}

/// Checks that `instance`'s current class id is the one that the class updates of the contract at
/// `address` give at `timestamp`. The instance registry stores the updates' hash at
/// `update_hash_leaf_slot` ([`contract_update_hash_leaf_slot`]), read from `world`; a zero hash
/// means no update, so the current class id must be the original one. Otherwise the contract DB
/// gives the preimage `(metadata, pre, post)`, which must hash to it: the metadata's low 32 bits
/// are the timestamp of the change, and the current class id must be `pre` before it and `post`
/// from it on, a zero standing for the original class id.
pub fn check_current_class_id<C: ContractDb, M: MerkleDb>(
    contract_db: &C,
    world: &mut WorldState<M>,
    address: &AztecAddress,
    update_hash_leaf_slot: &Fr,
    instance: &ContractInstance,
    timestamp: u64,
) -> Result<(), SimulationError> {
    let invalid = |reason| Err(SimulationError::InvalidContractInstance(reason));
    let hash = world.leaf_slot_read(update_hash_leaf_slot)?;
    let original = instance.original_contract_class_id;
    let expected = if hash.is_zero() {
        original
    } else {
        let Some([metadata, pre, post]) = contract_db.get_contract_update_preimage(address)? else {
            return invalid("the class updates' preimage is missing");
        };
        if delayed_public_mutable_values_hash(&[metadata, pre, post]) != hash {
            return invalid("the class updates' preimage does not hash to their hash");
        }
        if metadata.num_bits() > UPDATES_DELAYED_PUBLIC_MUTABLE_METADATA_BIT_SIZE {
            return invalid("the class updates' metadata does not fit its bit size");
        }
        let timestamp_of_change = metadata.low_u64() & ((1 << TIMESTAMP_OF_CHANGE_BIT_SIZE) - 1);
        let class = if timestamp_of_change > timestamp { pre } else { post };
        if class.is_zero() { original } else { class }
    };
    if instance.current_contract_class_id != expected {
        return invalid("the current class id is not the one the class updates give");
    }
    Ok(())
}

/// The bytes of a field of a contract class log's payload.
pub const PAYLOAD_FIELD_BYTES: usize = 32;

/// The bytes of bytecode that each field of a payload after the first holds: its low 31 bytes.
const BYTECODE_BYTES_PER_FIELD: usize = 31;

/// The payload a correct wallet publishes for `bytecode`, as 32 big-endian bytes per field: the
/// bytecode's length in bytes, then the bytecode in fields of 31 bytes, the last one padded with
/// zeros after its bytes.
pub fn canonical_bytecode_payload(bytecode: &[u8]) -> Vec<u8> {
    let fields = 1 + bytecode.len().div_ceil(BYTECODE_BYTES_PER_FIELD);
    let mut payload = Vec::with_capacity(fields * PAYLOAD_FIELD_BYTES);
    let mut length = [0u8; PAYLOAD_FIELD_BYTES];
    let declared = (bytecode.len() as u64).to_be_bytes();
    for (to, from) in length.iter_mut().skip(PAYLOAD_FIELD_BYTES - 8).zip(declared) {
        *to = from;
    }
    payload.extend_from_slice(&length);
    for chunk in bytecode.chunks(BYTECODE_BYTES_PER_FIELD) {
        let mut field = [0u8; PAYLOAD_FIELD_BYTES];
        for (to, from) in field.iter_mut().skip(1).zip(chunk) {
            *to = *from;
        }
        payload.extend_from_slice(&field);
    }
    payload
}

/// The bytecode that a published payload holds. Nobody validates a payload when it is published,
/// so every payload decodes to some bytecode: the first field is the length in bytes, cut to the
/// bytes the other fields hold; each other field holds its low 31 bytes. The top byte of each field
/// and the bytes after the length are ignored. No fields, or a length of zero, is empty bytecode.
pub fn decode_bytecode_payload(payload: &[[u8; PAYLOAD_FIELD_BYTES]]) -> Vec<u8> {
    let Some((length, chunks)) = payload.split_first() else {
        return Vec::new();
    };
    let available = chunks.len() * BYTECODE_BYTES_PER_FIELD;
    let declared = length.last_chunk::<8>().copied().unwrap_or_default();
    let len = if length.iter().take(PAYLOAD_FIELD_BYTES - 8).all(|b| *b == 0) {
        u64::from_be_bytes(declared).min(available as u64) as usize
    } else {
        available
    };
    let mut bytecode = Vec::with_capacity(len);
    for chunk in chunks {
        let take = (len - bytecode.len()).min(BYTECODE_BYTES_PER_FIELD);
        if take == 0 {
            break;
        }
        if let Some(bytes) = chunk.get(1..1 + take) {
            bytecode.extend_from_slice(bytes);
        }
    }
    bytecode
}

/// The most fields a contract class log's payload can have.
const MAX_PAYLOAD_FIELDS: usize =
    CONTRACT_CLASS_LOG_SIZE_IN_FIELDS - CONTRACT_CLASS_LOG_HEADER_LENGTH;

/// The bytecode of the class `class_id`, from the class's artifact hash, private functions root and
/// the payload of the log that published its bytecode, as published (32 bytes per field). The
/// payload's digest is the class's public bytecode commitment, from which, with the other two, the
/// class id must derive.
pub fn check_contract_class(
    class_id: &ContractClassId,
    artifact_hash: &Fr,
    private_functions_root: &Fr,
    payload: &[u8],
) -> Result<Vec<u8>, SimulationError> {
    let (fields, rest) = payload.as_chunks::<PAYLOAD_FIELD_BYTES>();
    if !rest.is_empty() {
        return Err(SimulationError::InvalidContractClass(
            "payload is not a whole number of fields",
        ));
    }
    if fields.len() > MAX_PAYLOAD_FIELDS {
        return Err(SimulationError::InvalidContractClass("payload is longer than a class log"));
    }
    let commitment = sha256_to_field(payload);
    if compute_contract_class_id(artifact_hash, private_functions_root, &commitment) != *class_id {
        return Err(SimulationError::InvalidContractClass(
            "class id does not derive from the class",
        ));
    }
    Ok(decode_bytecode_payload(fields))
}

/// The bytecodes a batch of transactions, such as a checkpoint, has retrieved, by contract class,
/// with their decoded instructions. A transaction alone is a batch of one.
///
/// The class id identifies the bytecode, so a class that one transaction retrieved serves the
/// later ones: the contract DB is asked for it, and its payload checked against the class id and
/// decoded into bytecode ([`check_contract_class`]), once per batch.
#[derive(Clone, Default)]
pub struct BatchBytecodes {
    index_by_class: BTreeMap<FrKey, usize>,
    code: Vec<(Vec<u8>, InstructionCache)>,
    instances: DerivedInstances,
}

impl BatchBytecodes {
    pub fn new() -> BatchBytecodes {
        BatchBytecodes::default()
    }
}

/// The bytecodes a transaction retrieves, from those of its batch. The number of distinct classes
/// whose bytecode a transaction retrieves is limited, whatever the batch retrieved before.
pub struct Bytecodes<'b> {
    retrieved_classes: BTreeSet<FrKey>,
    batch: &'b mut BatchBytecodes,
}

impl<'b> Bytecodes<'b> {
    pub fn new(batch: &'b mut BatchBytecodes) -> Bytecodes<'b> {
        Bytecodes { retrieved_classes: BTreeSet::new(), batch }
    }

    /// [`get_contract_instance`], with the instances this batch has derived.
    pub fn contract_instance<C: ContractDb, M: MerkleDb>(
        &mut self,
        contract_db: &C,
        world: &mut WorldState<M>,
        protocol_contracts: &ProtocolContracts,
        address: &AztecAddress,
        timestamp: u64,
        advisor: &dyn Advisor,
    ) -> Result<Option<ContractInstance>, SimulationError> {
        get_contract_instance(
            contract_db,
            world,
            protocol_contracts,
            &mut self.batch.instances,
            address,
            timestamp,
            advisor,
        )
    }

    /// Retrieves the bytecode of the contract at `address` and returns its index.
    pub fn retrieve<C: ContractDb, M: MerkleDb>(
        &mut self,
        contract_db: &C,
        world: &mut WorldState<M>,
        protocol_contracts: &ProtocolContracts,
        address: &AztecAddress,
        timestamp: u64,
        advisor: &dyn Advisor,
    ) -> Result<usize, StepError> {
        let instance = self
            .contract_instance(contract_db, world, protocol_contracts, address, timestamp, advisor)?
            .ok_or(StepError::Halt(crate::errors::OpcodeError::BytecodeRetrieval(
                BytecodeRetrievalError::ContractNotDeployed,
            )))?;
        let class_id = instance.current_contract_class_id;
        let key = class_id.key();
        if !self.retrieved_classes.contains(&key)
            && self.retrieved_classes.len() >= MAX_PUBLIC_CALLS_TO_UNIQUE_CONTRACT_CLASS_IDS
        {
            return Err(StepError::Halt(crate::errors::OpcodeError::BytecodeRetrieval(
                BytecodeRetrievalError::TooManyContractClasses,
            )));
        }
        self.retrieved_classes.insert(key);
        let batch = &mut *self.batch;
        if let Some(&index) = batch.index_by_class.get(&key) {
            return Ok(index);
        }
        let class = contract_db
            .get_contract_class(&class_id)?
            .ok_or(SimulationError::ContractClassNotFound)?;
        let bytecode = check_contract_class(
            &class_id,
            &class.artifact_hash,
            &class.private_functions_root,
            &class.payload,
        )?;
        let index = batch.code.len();
        let cache = InstructionCache::new(bytecode.len());
        batch.code.push((bytecode, cache));
        batch.index_by_class.insert(key, index);
        Ok(index)
    }

    /// Whether the bytecode at `index` is empty. A call to empty bytecode returns nothing at once.
    pub fn is_empty(&self, index: usize) -> bool {
        self.batch.code.get(index).is_some_and(|(code, _)| code.is_empty())
    }

    /// The instruction at `pc` of the bytecode at `index`.
    pub fn instruction(&mut self, index: usize, pc: u32) -> Result<&CachedInstruction, FetchError> {
        match self.batch.code.get_mut(index) {
            Some((code, cache)) => cache.get(code, pc),
            None => Err(FetchError::PcOutOfRange),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aztec_core::constants::CONTRACT_CLASS_LOG_HEADER_LENGTH;
    use aztec_core::hashing::{contract_class_log_hash, contract_class_log_payload_digest};

    fn fr(hex: &str) -> Fr {
        let digits = hex.trim_start_matches("0x");
        let mut bytes = [0u8; 32];
        let offset = 32 - digits.len().div_ceil(2);
        let padded = alloc::format!("{digits:0>width$}", width = 2 * (32 - offset));
        for (i, byte) in bytes[offset..].iter_mut().enumerate() {
            *byte = u8::from_str_radix(&padded[2 * i..2 * i + 2], 16).unwrap();
        }
        Fr::from_be_bytes_canonical(&bytes).unwrap()
    }

    fn fields(payload: &[u8]) -> Vec<[u8; PAYLOAD_FIELD_BYTES]> {
        let (fields, rest) = payload.as_chunks::<PAYLOAD_FIELD_BYTES>();
        assert!(rest.is_empty());
        fields.to_vec()
    }

    fn bytecode(len: usize) -> Vec<u8> {
        (0..len).map(|i| (7 * i + 3) as u8).collect()
    }

    /// A bytecode of 300 bytes, its payload of 11 fields and its log, whose digest, log hash and
    /// class id were computed with Python's hashlib and the TypeScript foundation's Poseidon2.
    #[test]
    fn test_vector() {
        let payload = canonical_bytecode_payload(&bytecode(300));
        let payload: Vec<Fr> =
            fields(&payload).iter().map(|f| Fr::from_be_bytes_canonical(f).unwrap()).collect();
        assert_eq!(payload.len(), 11);
        assert_eq!(payload[0], Fr::from_u64(300));
        assert_eq!(
            payload[1],
            fr("0x30a11181f262d343b424950575e656c737a81888f969da4abb2b9c0c7ced5")
        );
        assert_eq!(
            payload[10],
            fr("0xa4abb2b9c0c7ced5dce3eaf1f8ff060d141b22293000000000000000000000")
        );

        let digest = contract_class_log_payload_digest(&payload);
        assert_eq!(digest, fr("0xb81dfb8c7874d6ae26a777cc9f5834820d7614750982a7e2237d847cae25f4"));

        let header: [Fr; CONTRACT_CLASS_LOG_HEADER_LENGTH] =
            [0x1234, 0x5678, 1, 0xabc, 0xdef].map(Fr::from_u64);
        // Poseidon2, or with `pq1fr` the reference `pq1fr.py`'s H_CONTRACT_CLASS_LOG_HASH.
        let log_hash = if cfg!(feature = "pq1fr") {
            "0x0ff99555bd2cae1a46f2c2a6be355dcee81985df32e6c330b8dc8f1036fd8ec6"
        } else {
            "0x0d41c56a68bffc8d8de53b75ffd86f3f2d4e7408f823aad6afca7dc4600803d5"
        };
        assert_eq!(contract_class_log_hash(&header, &digest), fr(log_hash));
        // Poseidon2, or with `pq1fr` the reference `pq1fr.py`'s H_CONTRACT_CLASS_ID.
        let class_id = if cfg!(feature = "pq1fr") {
            "0x199e4c0db6dd8ff613937c534a93549cba7c06d07873d2d550ddbbe0e7670c7a"
        } else {
            "0x068a9ef81fff9fea058de0cd1dea0fef6c41d0452e78ed8ed301892db6921343"
        };
        assert_eq!(
            compute_contract_class_id(&Fr::from_u64(0xa11ce), &Fr::from_u64(0xb0b), &digest),
            fr(class_id)
        );
    }

    use crate::testing::{Contracts, Trees};
    use aztec_core::hashing::contract_update_hash_leaf_slot;

    /// The update check of an instance whose original class id is 1 and current one `current`, at
    /// timestamp 100, with the class updates `update`, their hash stored as `stored` if given.
    fn update_check(
        current: u64,
        update: Option<[Fr; 3]>,
        stored: Option<Fr>,
    ) -> Result<(), SimulationError> {
        let address = Fr::from_u64(0xadd);
        let (mut contracts, mut trees) = (Contracts::default(), Trees::default());
        let leaf_slot = contract_update_hash_leaf_slot(&address);
        if let Some(preimage) = update {
            contracts.updates.insert(address.key(), preimage);
            let hash = stored.unwrap_or_else(|| delayed_public_mutable_values_hash(&preimage));
            trees.public_data.insert(leaf_slot.key(), hash);
        }
        let instance = ContractInstance {
            current_contract_class_id: Fr::from_u64(current),
            original_contract_class_id: Fr::ONE,
            ..Default::default()
        };
        let mut world = WorldState::new(&mut trees, Fr::ONE);
        check_current_class_id(&contracts, &mut world, &address, &leaf_slot, &instance, 100)
    }

    fn update(timestamp_of_change: u64, pre: u64, post: u64) -> Option<[Fr; 3]> {
        Some([Fr::from_u64(timestamp_of_change), Fr::from_u64(pre), Fr::from_u64(post)])
    }

    const NOT_THE_UPDATES: Result<(), SimulationError> =
        Err(SimulationError::InvalidContractInstance(
            "the current class id is not the one the class updates give",
        ));

    #[test]
    fn a_contract_never_updated_has_its_original_class() {
        assert_eq!(update_check(1, None, None), Ok(()));
        assert_eq!(update_check(2, None, None), NOT_THE_UPDATES);
    }

    #[test]
    fn an_update_takes_effect_at_its_timestamp() {
        // After the block's timestamp: still the pre class.
        assert_eq!(update_check(2, update(101, 2, 3), None), Ok(()));
        assert_eq!(update_check(3, update(101, 2, 3), None), NOT_THE_UPDATES);
        // At it and before it: the post class.
        for timestamp in [100, 99, 0] {
            assert_eq!(update_check(3, update(timestamp, 2, 3), None), Ok(()), "{timestamp}");
            assert_eq!(update_check(2, update(timestamp, 2, 3), None), NOT_THE_UPDATES);
        }
        // Equal pre and post class ids.
        assert_eq!(update_check(4, update(101, 4, 4), None), Ok(()));
        assert_eq!(update_check(4, update(99, 4, 4), None), Ok(()));
    }

    #[test]
    fn a_zero_class_in_an_update_stands_for_the_original_class() {
        assert_eq!(update_check(1, update(101, 0, 3), None), Ok(()));
        assert_eq!(update_check(1, update(99, 2, 0), None), Ok(()));
        assert_eq!(update_check(0, update(99, 2, 0), None), NOT_THE_UPDATES);
    }

    #[test]
    fn the_metadata_above_the_timestamp_counts_only_for_its_bit_size() {
        let high = Fr::from_u128(7u128 << 64) + Fr::from_u64(99);
        let preimage = Some([high, Fr::from_u64(2), Fr::from_u64(3)]);
        assert_eq!(update_check(3, preimage, None), Ok(()));

        let mut too_large = [0u8; 32];
        too_large[32 - 19] = 1;
        too_large[31] = 99;
        let too_large = Fr::from_be_bytes_canonical(&too_large).unwrap();
        assert_eq!(too_large.num_bits(), 145);
        assert_eq!(
            update_check(3, Some([too_large, Fr::from_u64(2), Fr::from_u64(3)]), None),
            Err(SimulationError::InvalidContractInstance(
                "the class updates' metadata does not fit its bit size"
            ))
        );
    }

    #[test]
    fn a_preimage_must_hash_to_the_stored_hash() {
        assert_eq!(
            update_check(3, update(99, 2, 3), Some(Fr::from_u64(5))),
            Err(SimulationError::InvalidContractInstance(
                "the class updates' preimage does not hash to their hash"
            ))
        );
    }

    fn class(code: &[u8]) -> (ContractClassId, Fr, Fr, Vec<u8>) {
        let payload = canonical_bytecode_payload(code);
        let (artifact_hash, private_functions_root) = (Fr::from_u64(0xa11ce), Fr::from_u64(0xb0b));
        let class_id = compute_contract_class_id(
            &artifact_hash,
            &private_functions_root,
            &sha256_to_field(&payload),
        );
        (class_id, artifact_hash, private_functions_root, payload)
    }

    #[test]
    fn the_class_check_accepts_a_class_and_gives_its_bytecode() {
        for len in [0, 300, (MAX_PAYLOAD_FIELDS - 1) * BYTECODE_BYTES_PER_FIELD] {
            let (id, artifact, root, payload) = class(&bytecode(len));
            assert_eq!(check_contract_class(&id, &artifact, &root, &payload), Ok(bytecode(len)));
        }
    }

    #[test]
    fn the_class_check_rejects_another_class() {
        let (id, artifact, root, payload) = class(&bytecode(300));
        let invalid = |reason| Err(SimulationError::InvalidContractClass(reason));
        let other = invalid("class id does not derive from the class");
        for byte in [0, 31, 32, 33, payload.len() - 1] {
            let mut changed = payload.clone();
            changed[byte] ^= 1;
            assert_eq!(check_contract_class(&id, &artifact, &root, &changed), other, "{byte}");
        }
        let mut longer = payload.clone();
        longer.extend_from_slice(&[0; PAYLOAD_FIELD_BYTES]);
        assert_eq!(check_contract_class(&id, &artifact, &root, &longer), other);
        assert_eq!(check_contract_class(&id, &(artifact + Fr::ONE), &root, &payload), other);
        assert_eq!(check_contract_class(&id, &artifact, &(root + Fr::ONE), &payload), other);
        assert_eq!(
            check_contract_class(&id, &artifact, &root, &payload[..payload.len() - 1]),
            invalid("payload is not a whole number of fields")
        );
    }

    #[test]
    fn the_class_check_rejects_a_payload_longer_than_a_class_log() {
        let (id, artifact, root, payload) = class(&bytecode(MAX_PAYLOAD_FIELDS * 31));
        assert_eq!(payload.len(), (MAX_PAYLOAD_FIELDS + 1) * PAYLOAD_FIELD_BYTES);
        assert_eq!(
            check_contract_class(&id, &artifact, &root, &payload),
            Err(SimulationError::InvalidContractClass("payload is longer than a class log"))
        );
    }

    #[test]
    fn canonical_payloads_decode_to_their_bytecode() {
        for len in [0, 1, 30, 31, 32, 62, 300, 2_999 * BYTECODE_BYTES_PER_FIELD] {
            let code = bytecode(len);
            let payload = canonical_bytecode_payload(&code);
            assert_eq!(payload.len(), (1 + len.div_ceil(31)) * PAYLOAD_FIELD_BYTES, "{len}");
            assert_eq!(decode_bytecode_payload(&fields(&payload)), code, "{len}");
        }
    }

    #[test]
    fn a_payload_without_fields_is_empty_bytecode() {
        assert_eq!(decode_bytecode_payload(&[]), Vec::<u8>::new());
    }

    #[test]
    fn a_declared_length_above_the_published_bytes_is_cut() {
        let mut payload = fields(&canonical_bytecode_payload(&bytecode(40)));
        let mut all = bytecode(40);
        all.resize(62, 0);
        payload[0][31] = 100;
        assert_eq!(decode_bytecode_payload(&payload), all);
        payload[0] = [0xff; 32];
        assert_eq!(decode_bytecode_payload(&payload), all);
        payload[0] = [0; 32];
        payload[0][23] = 1;
        assert_eq!(decode_bytecode_payload(&payload), all);
        payload.truncate(1);
        assert_eq!(decode_bytecode_payload(&payload), Vec::<u8>::new());
    }

    #[test]
    fn top_bytes_and_bytes_after_the_end_are_ignored() {
        let code = bytecode(40);
        let mut payload = fields(&canonical_bytecode_payload(&code));
        payload[1][0] = 0xff;
        payload[2][0] = 0x01;
        payload[2][31] = 0xaa;
        payload.push([0x77; 32]);
        assert_eq!(decode_bytecode_payload(&payload), code);
    }
}
