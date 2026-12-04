//! In-memory DBs for unit tests that run contracts.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

#[cfg(not(feature = "pq1fr"))]
use aztec_crypto::Point;
use aztec_crypto::advice::InPlace;
use aztec_crypto::{Fr, FrKey};

use crate::contracts::canonical_bytecode_payload;
use crate::db::{ContractDb, MerkleDb};
use crate::errors::DbError;
use aztec_core::constants::CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS;
use aztec_core::hashing::{
    compute_contract_address, compute_contract_class_id, sha256_to_field, silo_nullifier,
};
use aztec_core::types::{
    AztecAddress, ContractClassId, ContractDeploymentData, ContractInstance, MerkleTreeId,
    PublishedContractClass, TreeSnapshots,
};

/// Contract instances and classes by address and class id.
#[derive(Default)]
pub struct Contracts {
    pub instances: BTreeMap<FrKey, ContractInstance>,
    pub classes: BTreeMap<FrKey, PublishedContractClass>,
    pub updates: BTreeMap<FrKey, [Fr; 3]>,
}

impl Contracts {
    /// Deploys `bytecode` in a class of its own, with its deployment nullifier in `trees`, and
    /// returns the instance's address.
    pub fn deploy(&mut self, trees: &mut Trees, bytecode: Vec<u8>) -> AztecAddress {
        let class = PublishedContractClass {
            artifact_hash: Fr::from_u64(self.classes.len() as u64),
            private_functions_root: Fr::ZERO,
            payload: canonical_bytecode_payload(&bytecode),
        };
        let id = compute_contract_class_id(
            &class.artifact_hash,
            &class.private_functions_root,
            &sha256_to_field(&class.payload),
        );
        let instance = ContractInstance {
            salt: Fr::from_u64(self.instances.len() as u64),
            current_contract_class_id: id,
            original_contract_class_id: id,
            // A Grumpkin address needs an incoming viewing key on the curve; pq1-fr's is a hash.
            #[cfg(not(feature = "pq1fr"))]
            public_keys: aztec_core::types::PublicKeys {
                incoming_viewing_key: Point::GENERATOR,
                ..Default::default()
            },
            ..Default::default()
        };
        let address = compute_contract_address(&instance, &InPlace).unwrap_or_default();
        self.instances.insert(address.key(), instance);
        self.classes.insert(id.key(), class);
        trees.deploy(&address);
        address
    }
}

impl ContractDb for Contracts {
    fn get_contract_instance(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, DbError> {
        Ok(self.instances.get(&address.key()).copied())
    }
    fn get_contract_class(
        &self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, DbError> {
        Ok(self.classes.get(&class_id.key()).cloned())
    }
    fn get_contract_update_preimage(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<[Fr; 3]>, DbError> {
        Ok(self.updates.get(&address.key()).copied())
    }
    fn add_contracts(&mut self, _: &ContractDeploymentData) -> Result<(), DbError> {
        Ok(())
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        Ok(())
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        Ok(())
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        Ok(())
    }
}

/// Nullifiers and public data in plain maps, without tree shapes or checkpoints.
#[derive(Default)]
pub struct Trees {
    pub nullifiers: BTreeSet<FrKey>,
    pub public_data: BTreeMap<FrKey, Fr>,
    checkpoint: u32,
}

impl Trees {
    /// Inserts the deployment nullifier of the contract at `address`.
    pub fn deploy(&mut self, address: &AztecAddress) {
        self.nullifiers
            .insert(silo_nullifier(&CONTRACT_INSTANCE_REGISTRY_CONTRACT_ADDRESS, address).key());
    }
}

impl MerkleDb for Trees {
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError> {
        Ok(TreeSnapshots::default())
    }
    fn public_data_read(&mut self, leaf_slot: &Fr) -> Result<Fr, DbError> {
        Ok(self.public_data.get(&leaf_slot.key()).copied().unwrap_or_default())
    }
    fn public_data_write(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError> {
        self.public_data.insert(leaf_slot.key(), *value);
        Ok(())
    }
    fn nullifier_exists(&mut self, nullifier: &Fr) -> Result<bool, DbError> {
        Ok(self.nullifiers.contains(&nullifier.key()))
    }
    fn nullifier_insert(&mut self, nullifier: &Fr) -> Result<bool, DbError> {
        Ok(self.nullifiers.insert(nullifier.key()))
    }
    fn leaf_value(&mut self, _: MerkleTreeId, _: u64) -> Result<Fr, DbError> {
        Ok(Fr::ZERO)
    }
    fn note_hash_append(&mut self, _: &Fr) -> Result<(), DbError> {
        Ok(())
    }
    fn pad_tree(&mut self, _: MerkleTreeId, _: u64) -> Result<(), DbError> {
        Ok(())
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        self.checkpoint += 1;
        Ok(())
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        self.checkpoint -= 1;
        Ok(())
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        self.checkpoint -= 1;
        Ok(())
    }
    fn checkpoint_id(&self) -> u32 {
        self.checkpoint
    }
}
