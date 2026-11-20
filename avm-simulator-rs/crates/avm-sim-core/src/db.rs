//! The boundary between the simulator and its world state and contract data.
//!
//! The contract DB's operations mirror the hint kinds of
//! [`ExecutionHints`](crate::types::ExecutionHints), so that a hinted backend can answer them. The
//! world-state DB's are the simulator's own: a hinted backend ([`crate::hinted_db`]) and the
//! checked trees ([`crate::trees`]) both answer them.

use avm_sim_crypto::Fr;

use crate::errors::DbError;
use crate::types::{
    AztecAddress, ContractClass, ContractClassId, ContractDeploymentData, ContractInstance,
    MerkleTreeId, TreeSnapshots,
};

/// Contract instances and classes, as of the current contract-DB checkpoint.
pub trait ContractDb {
    fn get_contract_instance(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, DbError>;
    fn get_contract_class(
        &self,
        class_id: &ContractClassId,
    ) -> Result<Option<ContractClass>, DbError>;
    fn get_bytecode_commitment(&self, class_id: &ContractClassId) -> Result<Option<Fr>, DbError>;
    /// The preimage `(metadata, pre class id, post class id)` of the class updates of the contract
    /// at `address`, which the instance registry stores beside their hash.
    fn get_contract_update_preimage(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<[Fr; 3]>, DbError>;
    /// Registers the contracts deployed by the transaction's private part.
    fn add_contracts(&mut self, data: &ContractDeploymentData) -> Result<(), DbError>;
    fn create_checkpoint(&mut self) -> Result<(), DbError>;
    fn commit_checkpoint(&mut self) -> Result<(), DbError>;
    fn revert_checkpoint(&mut self) -> Result<(), DbError>;
}

/// The world-state trees as the simulator uses them: note hashes, nullifiers, public data,
/// L1-to-L2 messages. Reads take `&mut self`: a backend that checks what it reads may have to
/// load it first.
pub trait MerkleDb {
    /// The trees' snapshots. A backend that hashes lazily computes its roots here.
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError>;
    /// The value at a public data leaf slot; zero if it was never written.
    fn public_data_read(&mut self, leaf_slot: &Fr) -> Result<Fr, DbError>;
    fn public_data_write(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError>;
    fn nullifier_exists(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError>;
    /// Inserts a siloed nullifier; `false`, with nothing changed, if it exists.
    fn nullifier_insert(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError>;
    /// The leaf at `leaf_index` of the note hash or the L1-to-L2 message tree.
    fn leaf_value(&mut self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError>;
    fn note_hash_append(&mut self, unique_note_hash: &Fr) -> Result<(), DbError>;
    /// Advances the next leaf index of `tree` by `num_leaves` empty leaves.
    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError>;
    fn create_checkpoint(&mut self) -> Result<(), DbError>;
    fn commit_checkpoint(&mut self) -> Result<(), DbError>;
    fn revert_checkpoint(&mut self) -> Result<(), DbError>;
    /// An id of the current checkpoint, the same whenever the same checkpoints are open.
    fn checkpoint_id(&self) -> u32;
}

impl<T: ContractDb + ?Sized> ContractDb for &mut T {
    fn get_contract_instance(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, DbError> {
        (**self).get_contract_instance(address)
    }
    fn get_contract_class(
        &self,
        class_id: &ContractClassId,
    ) -> Result<Option<ContractClass>, DbError> {
        (**self).get_contract_class(class_id)
    }
    fn get_bytecode_commitment(&self, class_id: &ContractClassId) -> Result<Option<Fr>, DbError> {
        (**self).get_bytecode_commitment(class_id)
    }
    fn get_contract_update_preimage(
        &self,
        address: &AztecAddress,
    ) -> Result<Option<[Fr; 3]>, DbError> {
        (**self).get_contract_update_preimage(address)
    }
    fn add_contracts(&mut self, data: &ContractDeploymentData) -> Result<(), DbError> {
        (**self).add_contracts(data)
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        (**self).create_checkpoint()
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        (**self).commit_checkpoint()
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        (**self).revert_checkpoint()
    }
}

impl<T: MerkleDb + ?Sized> MerkleDb for &mut T {
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError> {
        (**self).tree_roots()
    }
    fn public_data_read(&mut self, leaf_slot: &Fr) -> Result<Fr, DbError> {
        (**self).public_data_read(leaf_slot)
    }
    fn public_data_write(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError> {
        (**self).public_data_write(leaf_slot, value)
    }
    fn nullifier_exists(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        (**self).nullifier_exists(siloed_nullifier)
    }
    fn nullifier_insert(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        (**self).nullifier_insert(siloed_nullifier)
    }
    fn leaf_value(&mut self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        (**self).leaf_value(tree, leaf_index)
    }
    fn note_hash_append(&mut self, unique_note_hash: &Fr) -> Result<(), DbError> {
        (**self).note_hash_append(unique_note_hash)
    }
    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError> {
        (**self).pad_tree(tree, num_leaves)
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        (**self).create_checkpoint()
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        (**self).commit_checkpoint()
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        (**self).revert_checkpoint()
    }
    fn checkpoint_id(&self) -> u32 {
        (**self).checkpoint_id()
    }
}
