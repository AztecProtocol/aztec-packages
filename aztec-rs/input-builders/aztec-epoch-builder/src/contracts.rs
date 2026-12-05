//! The contracts of an epoch as the builder's simulations see them.
//!
//! [`EpochContracts`] holds what the epoch's own transactions deploy, parsed from their logs (a
//! class's publication by the class registry and an instance's by the instance registry), with the
//! checkpoints of the AVM's contract DB. Everything deployed before the epoch is the
//! [`ContractBase`]'s, which never changes. What depends on where in the epoch the simulation is,
//! an instance's current class id and the preimage of its class updates, is computed from the
//! registry's public storage ([`ContractView`]), as the trees hold it now, without the witness.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;

use avm_simulator::contracts::protocol_contract_index;
use avm_simulator::db::ContractDb;
use avm_simulator::errors::{DbError, DbQuery};
use aztec_core::constants::generated::CONTRACT_CLASS_REGISTRY_CONTRACT_ADDRESS;
use aztec_core::constants::{
    CONTRACT_CLASS_LOG_HEADER_LENGTH, CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS,
    TIMESTAMP_OF_CHANGE_BIT_SIZE,
};
use aztec_core::hashing::{
    compute_leaf_slot, contract_update_hash_leaf_slot, contract_update_slot,
};
use aztec_core::trees::TreeError;
use aztec_core::types::{
    AztecAddress, ContractClassId, ContractClassLog, ContractDeploymentData, ContractInstance,
    PrivateLog, PublicKeys, PublishedContractClass,
};
#[cfg(not(feature = "pq1fr"))]
use aztec_crypto::Point;
use aztec_crypto::{Fr, FrKey};
use aztec_epoch::tie::parse_tx_hash;

use crate::seed::ContractBase;

/// The first field of a class registry log that publishes a class.
fn class_published_magic() -> Fr {
    parse_tx_hash("0x20f5895a4e837356c2d551743df6bf642756dcd93cd31cbd37c556c90bf7f244")
        .unwrap_or_default()
}

/// The first field of an instance registry log that publishes an instance.
fn instance_published_tag() -> Fr {
    parse_tx_hash("0x1a7e1badb79abdd38c684b3c8306ffe7ecb33c69e3380d9855730aaaa83a21a8")
        .unwrap_or_default()
}

/// The version an instance event must carry.
const INSTANCE_VERSION: u64 = 2;
/// The fields of an instance registry event: tag, address, version, salt, class id,
/// initialization hash, immutables hash, the public keys (the incoming viewing key a point of two
/// fields, or with pq1-fr its hash, one field) and the deployer.
#[cfg(not(feature = "pq1fr"))]
const INSTANCE_EVENT_FIELDS: usize = 15;
#[cfg(feature = "pq1fr")]
const INSTANCE_EVENT_FIELDS: usize = 14;

/// A published event the contract DB cannot take.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EventError(pub String);

impl fmt::Display for EventError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EventError {}

#[derive(Clone, Default, Debug)]
struct Layer {
    instances: BTreeMap<FrKey, ContractInstance>,
    classes: BTreeMap<FrKey, PublishedContractClass>,
}

/// The contracts the epoch's transactions deployed, with the contract DB's checkpoints: the AVM
/// adds a transaction's non-revertible deployments outside any checkpoint, opens one for the
/// revertible part, and commits it or drops it as the transaction ends. Cloning it takes a
/// snapshot.
#[derive(Clone, Debug)]
pub struct EpochContracts {
    /// The committed contracts first, then one layer for each open checkpoint.
    layers: Vec<Layer>,
}

impl Default for EpochContracts {
    fn default() -> Self {
        EpochContracts { layers: vec![Layer::default()] }
    }
}

impl EpochContracts {
    /// The instance the epoch deployed at `address`, as deployed (its current class id is the
    /// original one).
    pub fn instance(&self, address: &AztecAddress) -> Option<ContractInstance> {
        self.layers.iter().rev().find_map(|l| l.instances.get(&address.key()).copied())
    }

    /// The class the epoch published.
    pub fn class(&self, class_id: &ContractClassId) -> Option<PublishedContractClass> {
        self.layers.iter().rev().find_map(|l| l.classes.get(&class_id.key()).cloned())
    }

    /// Registers the contracts a transaction's logs publish, in the open checkpoint: its class
    /// logs first, then its instance logs.
    pub fn add_contracts(&mut self, data: &ContractDeploymentData) -> Result<(), EventError> {
        let mut classes = Vec::new();
        for log in &data.contract_class_logs {
            if let Some(class) = parse_class(log) {
                classes.push(class);
            }
        }
        let mut instances = Vec::new();
        for log in &data.private_logs {
            if let Some(instance) = parse_instance(log)? {
                instances.push(instance);
            }
        }
        let top = self.layers.last_mut().ok_or_else(|| EventError("no layer".into()))?;
        for (id, class) in classes {
            top.classes.insert(id.key(), class);
        }
        for (address, instance) in instances {
            top.instances.insert(address.key(), instance);
        }
        Ok(())
    }

    /// Opens a checkpoint.
    pub fn create_checkpoint(&mut self) {
        self.layers.push(Layer::default());
    }

    /// Merges the open checkpoint into the one below.
    pub fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        if self.layers.len() < 2 {
            return Err(DbError::CheckpointMismatch);
        }
        let top = self.layers.pop().ok_or(DbError::CheckpointMismatch)?;
        let below = self.layers.last_mut().ok_or(DbError::CheckpointMismatch)?;
        below.instances.extend(top.instances);
        below.classes.extend(top.classes);
        Ok(())
    }

    /// Drops the open checkpoint.
    pub fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        if self.layers.len() < 2 {
            return Err(DbError::CheckpointMismatch);
        }
        self.layers.pop();
        Ok(())
    }

    /// The number of open checkpoints.
    pub fn checkpoint_depth(&self) -> usize {
        self.layers.len() - 1
    }
}

/// The class a class registry log publishes: its id and the class with the payload as published.
/// `None` for any other log.
fn parse_class(log: &ContractClassLog) -> Option<(ContractClassId, PublishedContractClass)> {
    if log.contract_address != Fr::from_u128(CONTRACT_CLASS_REGISTRY_CONTRACT_ADDRESS)
        || log.fields.first() != Some(&class_published_magic())
    {
        return None;
    }
    let header = CONTRACT_CLASS_LOG_HEADER_LENGTH;
    let [_, id, _version, artifact_hash, private_functions_root] = *log.fields.get(..header)?
    else {
        return None;
    };
    let end = (log.emitted_length as usize).min(log.fields.len());
    let payload = log.fields.get(header..end).unwrap_or_default();
    let payload = payload.iter().flat_map(|f| f.to_be_bytes()).collect();
    Some((id, PublishedContractClass { artifact_hash, private_functions_root, payload }))
}

/// The instance an instance registry log publishes, `None` for any other log.
fn parse_instance(
    log: &PrivateLog,
) -> Result<Option<(AztecAddress, ContractInstance)>, EventError> {
    if log.fields.first() != Some(&instance_published_tag()) {
        return Ok(None);
    }
    #[cfg(not(feature = "pq1fr"))]
    let Some(
        &[
            _,
            address,
            version,
            salt,
            class_id,
            initialization_hash,
            immutables_hash,
            npk,
            ivpk_x,
            ivpk_y,
            ovpk,
            tpk,
            mspk,
            fbpk,
            deployer,
        ],
    ) = log.fields.get(..INSTANCE_EVENT_FIELDS)
    else {
        return Err(EventError("an instance event of fewer than 15 fields".into()));
    };
    // pq1-fr: the incoming viewing key hash, one field, where the point's two were.
    #[cfg(feature = "pq1fr")]
    let Some(
        &[
            _,
            address,
            version,
            salt,
            class_id,
            initialization_hash,
            immutables_hash,
            npk,
            ivpk_hash,
            ovpk,
            tpk,
            mspk,
            fbpk,
            deployer,
        ],
    ) = log.fields.get(..INSTANCE_EVENT_FIELDS)
    else {
        return Err(EventError("an instance event of fewer than 14 fields".into()));
    };
    if version.to_u64() != Some(INSTANCE_VERSION) {
        return Err(EventError(format!("an instance event of version {version:?}")));
    }
    let instance = ContractInstance {
        salt,
        deployer,
        current_contract_class_id: class_id,
        original_contract_class_id: class_id,
        initialization_hash,
        immutables_hash,
        public_keys: PublicKeys {
            nullifier_key_hash: npk,
            #[cfg(not(feature = "pq1fr"))]
            incoming_viewing_key: Point { x: ivpk_x, y: ivpk_y },
            #[cfg(feature = "pq1fr")]
            incoming_viewing_key_hash: ivpk_hash,
            outgoing_viewing_key_hash: ovpk,
            tagging_key_hash: tpk,
            message_signing_key_hash: mspk,
            fallback_key_hash: fbpk,
        },
    };
    Ok(Some((address, instance)))
}

/// Reads a public data leaf slot as the trees hold it now, without the witness
/// ([`crate::seed::public_data_value`]).
pub type Peek<'a> = &'a dyn Fn(&Fr) -> Result<Fr, TreeError>;

/// The registry's public storage slots of the class updates of the contract at `address`:
/// the preimage's three slots and the hash's.
fn update_leaf_slots(address: &AztecAddress) -> ([Fr; 3], Fr) {
    let slot = contract_update_slot(address);
    let leaf = |i: u64| {
        compute_leaf_slot(&CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS, &(slot + Fr::from_u64(i)))
    };
    ([leaf(0), leaf(1), leaf(2)], contract_update_hash_leaf_slot(address))
}

/// The contract DB of a simulation: the epoch's deployments, then the contract base, with the
/// answers that depend on the epoch's state computed from the registry's storage. The instance's
/// current class id is the one its class updates give at the block's timestamp, so the base's own
/// is not used.
///
/// A failed lookup of the base or the storage answers the query with a missing-hint error, and
/// keeps the first cause in `error`.
pub struct ContractView<'a, 'b> {
    pub contracts: &'a mut EpochContracts,
    pub base: &'a RefCell<&'b mut dyn ContractBase>,
    pub peek: Peek<'a>,
    /// The timestamp of the block the simulation runs in.
    pub timestamp: u64,
    pub error: &'a RefCell<Option<String>>,
}

impl ContractView<'_, '_> {
    fn fail<T>(&self, query: DbQuery, cause: impl fmt::Display) -> Result<T, DbError> {
        self.error.borrow_mut().get_or_insert_with(|| cause.to_string());
        Err(DbError::MissingHint(query))
    }

    fn preimage(&self, address: &AztecAddress) -> Result<[Fr; 3], TreeError> {
        let (slots, _) = update_leaf_slots(address);
        Ok([(self.peek)(&slots[0])?, (self.peek)(&slots[1])?, (self.peek)(&slots[2])?])
    }

    /// The class id the updates give at the block's timestamp, `original` if there are none.
    fn current_class(&self, address: &AztecAddress, original: Fr) -> Result<Fr, TreeError> {
        let (_, hash_slot) = update_leaf_slots(address);
        if (self.peek)(&hash_slot)?.is_zero() {
            return Ok(original);
        }
        let [metadata, pre, post] = self.preimage(address)?;
        let timestamp_of_change = metadata.low_u64() & ((1 << TIMESTAMP_OF_CHANGE_BIT_SIZE) - 1);
        let class = if timestamp_of_change > self.timestamp { pre } else { post };
        Ok(if class.is_zero() { original } else { class })
    }
}

impl ContractDb for ContractView<'_, '_> {
    fn get_contract_instance(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, DbError> {
        let found = match self.contracts.instance(address) {
            Some(instance) => Some(instance),
            None => match self.base.borrow_mut().instance(address) {
                Ok(instance) => instance,
                Err(e) => return self.fail(DbQuery::ContractInstance, e),
            },
        };
        let Some(instance) = found else { return Ok(None) };
        if protocol_contract_index(address).is_some() {
            return Ok(Some(instance));
        }
        match self.current_class(address, instance.original_contract_class_id) {
            Ok(current) => {
                Ok(Some(ContractInstance { current_contract_class_id: current, ..instance }))
            }
            Err(e) => self.fail(DbQuery::ContractInstance, format!("class updates: {e:?}")),
        }
    }

    fn get_contract_class(
        &self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, DbError> {
        if let Some(class) = self.contracts.class(class_id) {
            return Ok(Some(class));
        }
        match self.base.borrow_mut().class(class_id) {
            Ok(class) => Ok(class),
            Err(e) => self.fail(DbQuery::ContractClass, e),
        }
    }

    fn get_contract_update_preimage(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<[Fr; 3]>, DbError> {
        match self.preimage(address) {
            Ok(preimage) => Ok(Some(preimage)),
            Err(e) => self.fail(DbQuery::ContractUpdatePreimage, format!("class updates: {e:?}")),
        }
    }

    fn add_contracts(&mut self, data: &ContractDeploymentData) -> Result<(), DbError> {
        match self.contracts.add_contracts(data) {
            Ok(()) => Ok(()),
            Err(e) => self.fail(DbQuery::AddContracts, e),
        }
    }

    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        self.contracts.create_checkpoint();
        Ok(())
    }

    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        self.contracts.commit_checkpoint()
    }

    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        self.contracts.revert_checkpoint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed::SourceError;

    fn class_log(id: u64, payload: &[u64]) -> ContractClassLog {
        let mut fields = vec![
            class_published_magic(),
            Fr::from_u64(id),
            Fr::from_u64(1),
            Fr::from_u64(11),
            Fr::from_u64(12),
        ];
        fields.extend(payload.iter().map(|p| Fr::from_u64(*p)));
        fields.resize(fields.len() + 3, Fr::ZERO);
        ContractClassLog {
            contract_address: Fr::from_u128(CONTRACT_CLASS_REGISTRY_CONTRACT_ADDRESS),
            emitted_length: (5 + payload.len()) as u32,
            fields,
        }
    }

    fn instance_log(address: u64, version: u64, class_id: u64) -> PrivateLog {
        let mut fields = vec![
            instance_published_tag(),
            Fr::from_u64(address),
            Fr::from_u64(version),
            Fr::from_u64(100),
            Fr::from_u64(class_id),
            Fr::from_u64(101),
            Fr::from_u64(102),
            Fr::from_u64(103),
            Fr::from_u64(104),
            #[cfg(not(feature = "pq1fr"))]
            Fr::from_u64(105),
            Fr::from_u64(106),
            Fr::from_u64(107),
            Fr::from_u64(108),
            Fr::from_u64(109),
            Fr::from_u64(110),
        ];
        let length = fields.len() as u32;
        fields.resize(16, Fr::ZERO);
        PrivateLog { fields, emitted_length: length }
    }

    fn data(
        class: Option<ContractClassLog>,
        instance: Option<PrivateLog>,
    ) -> ContractDeploymentData {
        ContractDeploymentData {
            contract_class_logs: class.into_iter().collect(),
            private_logs: instance.into_iter().collect(),
        }
    }

    #[test]
    fn a_class_event_gives_the_class_with_its_payload_as_published() {
        let mut contracts = EpochContracts::default();
        contracts.add_contracts(&data(Some(class_log(7, &[3, 4])), None)).unwrap();
        let class = contracts.class(&Fr::from_u64(7)).unwrap();
        assert_eq!(class.artifact_hash, Fr::from_u64(11));
        assert_eq!(class.private_functions_root, Fr::from_u64(12));
        let mut payload = Fr::from_u64(3).to_be_bytes().to_vec();
        payload.extend(Fr::from_u64(4).to_be_bytes());
        assert_eq!(class.payload, payload);
        assert!(contracts.class(&Fr::from_u64(8)).is_none());
    }

    #[test]
    fn a_log_that_is_no_event_is_ignored() {
        let mut contracts = EpochContracts::default();
        let mut other = class_log(7, &[3]);
        other.contract_address = Fr::from_u64(5);
        let mut untagged = instance_log(9, 2, 7);
        untagged.fields[0] = Fr::from_u64(1);
        contracts.add_contracts(&data(Some(other), Some(untagged))).unwrap();
        assert!(contracts.class(&Fr::from_u64(7)).is_none());
        assert!(contracts.instance(&Fr::from_u64(9)).is_none());
    }

    #[test]
    fn an_instance_event_gives_the_instance_with_its_class_as_both_ids() {
        let mut contracts = EpochContracts::default();
        contracts.add_contracts(&data(None, Some(instance_log(9, 2, 7)))).unwrap();
        let instance = contracts.instance(&Fr::from_u64(9)).unwrap();
        assert_eq!(instance.salt, Fr::from_u64(100));
        assert_eq!(instance.current_contract_class_id, Fr::from_u64(7));
        assert_eq!(instance.original_contract_class_id, Fr::from_u64(7));
        assert_eq!(instance.initialization_hash, Fr::from_u64(101));
        assert_eq!(instance.immutables_hash, Fr::from_u64(102));
        assert_eq!(instance.public_keys.nullifier_key_hash, Fr::from_u64(103));
        #[cfg(not(feature = "pq1fr"))]
        assert_eq!(instance.public_keys.incoming_viewing_key.y, Fr::from_u64(105));
        #[cfg(feature = "pq1fr")]
        assert_eq!(instance.public_keys.incoming_viewing_key_hash, Fr::from_u64(104));
        assert_eq!(instance.public_keys.fallback_key_hash, Fr::from_u64(109));
        assert_eq!(instance.deployer, Fr::from_u64(110));
    }

    #[test]
    fn an_instance_event_of_another_version_is_rejected() {
        let mut contracts = EpochContracts::default();
        assert!(contracts.add_contracts(&data(None, Some(instance_log(9, 1, 7)))).is_err());
        assert!(contracts.instance(&Fr::from_u64(9)).is_none());
    }

    #[test]
    fn checkpoints_commit_and_revert_deployments() {
        let mut contracts = EpochContracts::default();
        contracts.add_contracts(&data(None, Some(instance_log(1, 2, 7)))).unwrap();
        contracts.create_checkpoint();
        contracts.add_contracts(&data(None, Some(instance_log(2, 2, 7)))).unwrap();
        assert!(contracts.instance(&Fr::from_u64(2)).is_some());
        contracts.revert_checkpoint().unwrap();
        assert!(contracts.instance(&Fr::from_u64(2)).is_none());
        assert!(contracts.instance(&Fr::from_u64(1)).is_some());
        contracts.create_checkpoint();
        contracts.add_contracts(&data(None, Some(instance_log(3, 2, 7)))).unwrap();
        contracts.commit_checkpoint().unwrap();
        assert_eq!(contracts.checkpoint_depth(), 0);
        assert!(contracts.instance(&Fr::from_u64(3)).is_some());
        assert_eq!(contracts.commit_checkpoint(), Err(DbError::CheckpointMismatch));
        assert_eq!(contracts.revert_checkpoint(), Err(DbError::CheckpointMismatch));
    }

    /// A base with one instance, and a storage that holds class updates for it.
    struct Base(ContractInstance);

    impl ContractBase for Base {
        fn instance(&mut self, a: &AztecAddress) -> Result<Option<ContractInstance>, SourceError> {
            Ok((*a == Fr::from_u64(1000)).then_some(self.0))
        }

        fn class(
            &mut self,
            _: &ContractClassId,
        ) -> Result<Option<PublishedContractClass>, SourceError> {
            Err(SourceError("no classes".into()))
        }
    }

    #[test]
    fn the_current_class_follows_the_class_updates_at_the_blocks_timestamp() {
        let address = Fr::from_u64(1000);
        let original = Fr::from_u64(7);
        let instance = ContractInstance {
            current_contract_class_id: Fr::from_u64(99),
            original_contract_class_id: original,
            ..Default::default()
        };
        let (slots, hash_slot) = update_leaf_slots(&address);
        let (pre, post) = (Fr::from_u64(8), Fr::from_u64(9));
        // The class changes at timestamp 50, from `pre` to `post`.
        let metadata = Fr::from_u64(50);
        let values: Vec<(Fr, Fr)> = vec![
            (slots[0], metadata),
            (slots[1], pre),
            (slots[2], post),
            (hash_slot, Fr::from_u64(1)),
        ];
        let peek = |slot: &Fr| -> Result<Fr, TreeError> {
            Ok(values.iter().find(|(s, _)| s == slot).map_or(Fr::ZERO, |(_, v)| *v))
        };
        let mut contracts = EpochContracts::default();
        let mut base = Base(instance);
        let base_cell = RefCell::new(&mut base as &mut dyn ContractBase);
        let error = RefCell::new(None);
        let class_at = |timestamp: u64, contracts: &mut EpochContracts| {
            let view =
                ContractView { contracts, base: &base_cell, peek: &peek, timestamp, error: &error };
            view.get_contract_instance(&address).unwrap().unwrap().current_contract_class_id
        };
        assert_eq!(class_at(49, &mut contracts), pre);
        assert_eq!(class_at(50, &mut contracts), post);
        let view = ContractView {
            contracts: &mut contracts,
            base: &base_cell,
            peek: &peek,
            timestamp: 0,
            error: &error,
        };
        assert_eq!(view.get_contract_update_preimage(&address), Ok(Some([metadata, pre, post])));
        assert!(view.get_contract_instance(&Fr::from_u64(1001)).unwrap().is_none());

        let no_updates = |_: &Fr| -> Result<Fr, TreeError> { Ok(Fr::ZERO) };
        let view = ContractView {
            contracts: &mut contracts,
            base: &base_cell,
            peek: &no_updates,
            timestamp: 0,
            error: &error,
        };
        let current = view.get_contract_instance(&address).unwrap().unwrap();
        assert_eq!(current.current_contract_class_id, original);
        assert_eq!(
            view.get_contract_class(&Fr::from_u64(1)),
            Err(DbError::MissingHint(DbQuery::ContractClass))
        );
        assert_eq!(error.borrow().as_deref(), Some("no classes"));
    }
}
