//! The boundary between the simulator and its world state and contract data.
//!
//! The operations mirror the hint kinds of [`ExecutionHints`](crate::types::ExecutionHints), so that
//! a hinted backend can answer them. A live backend, or a wrapper that checks every answer against
//! the tree roots, implements the same traits.

use avm_sim_crypto::Fr;

use crate::errors::DbError;
use crate::types::{
    AztecAddress, ContractClass, ContractClassId, ContractDeploymentData, ContractInstance,
    EncodedFields, GetLowIndexedLeafResponse, IndexedLeaf, LeafUpdateWitnessData, MerkleTreeId,
    NullifierLeafValue, PublicDataLeafValue, TreeSnapshots,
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
    /// Registers the contracts deployed by the transaction's private part.
    fn add_contracts(&mut self, data: &ContractDeploymentData) -> Result<(), DbError>;
    fn create_checkpoint(&mut self) -> Result<(), DbError>;
    fn commit_checkpoint(&mut self) -> Result<(), DbError>;
    fn revert_checkpoint(&mut self) -> Result<(), DbError>;
}

/// The result of inserting one leaf in an indexed tree: the low leaf before its update and the
/// inserted leaf, with their sibling paths.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SequentialInsertionResult<L> {
    pub low_leaf_witness_data: LeafUpdateWitnessData<L>,
    pub insertion_witness_data: LeafUpdateWitnessData<L>,
}

/// The world-state trees: note hashes, nullifiers, public data, L1-to-L2 messages.
pub trait LowLevelMerkleDb {
    fn get_tree_roots(&self) -> TreeSnapshots;
    fn get_sibling_path(
        &self,
        tree: MerkleTreeId,
        leaf_index: u64,
    ) -> Result<EncodedFields, DbError>;
    /// The leaf with the largest key not above `value`, and whether its key equals `value`.
    fn get_low_indexed_leaf(
        &self,
        tree: MerkleTreeId,
        value: &Fr,
    ) -> Result<GetLowIndexedLeafResponse, DbError>;
    fn get_leaf_value(&self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError>;
    fn get_leaf_preimage_public_data_tree(
        &self,
        leaf_index: u64,
    ) -> Result<IndexedLeaf<PublicDataLeafValue>, DbError>;
    fn get_leaf_preimage_nullifier_tree(
        &self,
        leaf_index: u64,
    ) -> Result<IndexedLeaf<NullifierLeafValue>, DbError>;
    fn insert_indexed_leaves_public_data_tree(
        &mut self,
        leaf: &PublicDataLeafValue,
    ) -> Result<SequentialInsertionResult<PublicDataLeafValue>, DbError>;
    fn insert_indexed_leaves_nullifier_tree(
        &mut self,
        leaf: &NullifierLeafValue,
    ) -> Result<SequentialInsertionResult<NullifierLeafValue>, DbError>;
    fn append_leaves(&mut self, tree: MerkleTreeId, leaves: &[Fr]) -> Result<(), DbError>;
    /// Advances the next available leaf index of `tree` by `num_leaves` empty leaves.
    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError>;
    fn create_checkpoint(&mut self) -> Result<(), DbError>;
    fn commit_checkpoint(&mut self) -> Result<(), DbError>;
    fn revert_checkpoint(&mut self) -> Result<(), DbError>;
    fn get_checkpoint_id(&self) -> u32;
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

impl<T: LowLevelMerkleDb + ?Sized> LowLevelMerkleDb for &mut T {
    fn get_tree_roots(&self) -> TreeSnapshots {
        (**self).get_tree_roots()
    }
    fn get_sibling_path(
        &self,
        tree: MerkleTreeId,
        leaf_index: u64,
    ) -> Result<EncodedFields, DbError> {
        (**self).get_sibling_path(tree, leaf_index)
    }
    fn get_low_indexed_leaf(
        &self,
        tree: MerkleTreeId,
        value: &Fr,
    ) -> Result<GetLowIndexedLeafResponse, DbError> {
        (**self).get_low_indexed_leaf(tree, value)
    }
    fn get_leaf_value(&self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        (**self).get_leaf_value(tree, leaf_index)
    }
    fn get_leaf_preimage_public_data_tree(
        &self,
        leaf_index: u64,
    ) -> Result<IndexedLeaf<PublicDataLeafValue>, DbError> {
        (**self).get_leaf_preimage_public_data_tree(leaf_index)
    }
    fn get_leaf_preimage_nullifier_tree(
        &self,
        leaf_index: u64,
    ) -> Result<IndexedLeaf<NullifierLeafValue>, DbError> {
        (**self).get_leaf_preimage_nullifier_tree(leaf_index)
    }
    fn insert_indexed_leaves_public_data_tree(
        &mut self,
        leaf: &PublicDataLeafValue,
    ) -> Result<SequentialInsertionResult<PublicDataLeafValue>, DbError> {
        (**self).insert_indexed_leaves_public_data_tree(leaf)
    }
    fn insert_indexed_leaves_nullifier_tree(
        &mut self,
        leaf: &NullifierLeafValue,
    ) -> Result<SequentialInsertionResult<NullifierLeafValue>, DbError> {
        (**self).insert_indexed_leaves_nullifier_tree(leaf)
    }
    fn append_leaves(&mut self, tree: MerkleTreeId, leaves: &[Fr]) -> Result<(), DbError> {
        (**self).append_leaves(tree, leaves)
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
    fn get_checkpoint_id(&self) -> u32 {
        (**self).get_checkpoint_id()
    }
}
