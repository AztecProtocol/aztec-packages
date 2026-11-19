//! Contract instance lookup and bytecode retrieval.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use avm_sim_crypto::{Fr, FrKey};

use crate::constants::{MAX_PROTOCOL_CONTRACTS, MAX_PUBLIC_CALLS_TO_UNIQUE_CONTRACT_CLASS_IDS};
use crate::db::{ContractDb, LowLevelMerkleDb};
use crate::errors::{BytecodeRetrievalError, FetchError, SimulationError, StepError};
use crate::hashing::compute_public_bytecode_sha256;
use crate::instruction_cache::{CachedInstruction, InstructionCache};
use crate::types::{AztecAddress, ContractInstance, ProtocolContracts};
use crate::world_state::WorldState;

/// The canonical address of a protocol contract is its 1-based index in the protocol contracts.
fn protocol_contract_index(address: &AztecAddress) -> Option<usize> {
    let index = usize::try_from((*address - Fr::ONE).to_u32()?).ok()?;
    (index < MAX_PROTOCOL_CONTRACTS).then_some(index)
}

/// The deployed instance at `address`, if any.
///
/// Protocol contracts are deployed when the protocol contracts list has a derived address for
/// them. Any other contract is deployed when its deployment nullifier exists.
pub fn get_contract_instance<C: ContractDb, M: LowLevelMerkleDb>(
    contract_db: &C,
    world: &WorldState<M>,
    protocol_contracts: &ProtocolContracts,
    address: &AztecAddress,
) -> Result<Option<ContractInstance>, SimulationError> {
    let instance = contract_db.get_contract_instance(address)?;
    if let Some(index) = protocol_contract_index(address) {
        let derived = protocol_contracts.derived_addresses.get(index).copied().unwrap_or_default();
        if derived.is_zero() == instance.is_some() {
            return Err(SimulationError::Assertion(
                "protocol contract instance does not match its derived address",
            ));
        }
        if let Some(i) = &instance
            && i.current_contract_class_id != i.original_contract_class_id
        {
            return Err(SimulationError::Assertion("protocol contract class was updated"));
        }
        return Ok(instance);
    }
    if !world.contract_deployment_nullifier_exists(address)? {
        return Ok(None);
    }
    instance.map(Some).ok_or(SimulationError::Assertion("deployed contract instance not found"))
}

/// The bytecodes a batch of transactions, such as a checkpoint, has retrieved, by contract class,
/// with their decoded instructions. A transaction alone is a batch of one.
///
/// The class id identifies the bytecode, so a class that one transaction retrieved serves the
/// later ones: the contract DB is asked for it, and its bytecode hashed with SHA-256
/// ([`compute_public_bytecode_sha256`]) and decoded, once per batch. The digest is not checked.
#[derive(Default)]
pub struct BatchBytecodes {
    index_by_class: BTreeMap<FrKey, usize>,
    code: Vec<(Vec<u8>, InstructionCache)>,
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

    /// Retrieves the bytecode of the contract at `address` and returns its index.
    pub fn retrieve<C: ContractDb, M: LowLevelMerkleDb>(
        &mut self,
        contract_db: &C,
        world: &WorldState<M>,
        protocol_contracts: &ProtocolContracts,
        address: &AztecAddress,
    ) -> Result<usize, StepError> {
        let instance = get_contract_instance(contract_db, world, protocol_contracts, address)?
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
        // Nothing reads the digest, so without `black_box` the compiler could drop the hash.
        core::hint::black_box(compute_public_bytecode_sha256(&class.packed_bytecode));
        let index = batch.code.len();
        let cache = InstructionCache::new(class.packed_bytecode.len());
        batch.code.push((class.packed_bytecode, cache));
        batch.index_by_class.insert(key, index);
        Ok(index)
    }

    /// The instruction at `pc` of the bytecode at `index`.
    pub fn instruction(&mut self, index: usize, pc: u32) -> Result<&CachedInstruction, FetchError> {
        match self.batch.code.get_mut(index) {
            Some((code, cache)) => cache.get(code, pc),
            None => Err(FetchError::PcOutOfRange),
        }
    }
}
