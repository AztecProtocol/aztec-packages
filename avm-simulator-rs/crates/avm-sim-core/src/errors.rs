//! The three tiers of failure.
//!
//! - [`OpcodeError`]: an exceptional halt of the current call context. All its gas is consumed and
//!   its state changes are discarded.
//! - [`SimulationError`]: the transaction cannot be simulated (for example a missing hint, or a
//!   failure the protocol makes unprovable). The simulation returns `Err`.
//! - Phase reverts are handled inside the transaction execution and never escape it.

use crate::tagged_value::TaggedValueError;
use crate::trees::TreeError;
use crate::types::MerkleTreeId;
use serde::{Deserialize, Serialize};

/// Why an instruction could not be fetched.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FetchError {
    PcOutOfRange,
    OpcodeOutOfRange,
    InstructionOutOfRange,
    TagOutOfRange,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AddressingError {
    /// `mem[0]` is not tagged as an address.
    InvalidBaseAddress,
    /// Base address plus relative offset exceeds the address space.
    RelativeOutOfRange,
    /// The value at an indirect operand is not tagged as an address.
    InvalidIndirectAddress,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BytecodeRetrievalError {
    ContractNotDeployed,
    TooManyContractClasses,
}

/// A failure of an instruction's own semantics.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ExecutionError {
    Alu(TaggedValueError),
    /// A memory range extends past the highest address.
    MemoryOutOfRange,
    InvalidEnvironmentVariable,
    InvalidContractInstanceMember,
    /// A state-changing instruction in a static context.
    StaticCallViolation,
    /// A per-transaction side-effect limit was reached.
    SideEffectLimitReached,
    PointNotOnCurve,
    /// The nullifier already exists.
    NullifierCollision,
    InvalidRadix,
    InvalidToRadixDecomposition,
    /// INTERNALRETURN with an empty internal call stack.
    InternalCallStackEmpty,
    /// The call stack is too deep.
    CallStackTooDeep,
    /// Any other failure of a gadget that the C++ simulator reports as an opcode error.
    Other,
}

/// An exceptional halt of the current context.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpcodeError {
    BytecodeRetrieval(BytecodeRetrievalError),
    InstructionFetching(FetchError),
    Addressing(AddressingError),
    /// An input register does not have the expected tag.
    RegisterValidation,
    OutOfGas,
    Execution(ExecutionError),
}

impl From<ExecutionError> for OpcodeError {
    fn from(e: ExecutionError) -> OpcodeError {
        OpcodeError::Execution(e)
    }
}

impl From<TaggedValueError> for OpcodeError {
    fn from(e: TaggedValueError) -> OpcodeError {
        OpcodeError::Execution(ExecutionError::Alu(e))
    }
}

impl From<AddressingError> for OpcodeError {
    fn from(e: AddressingError) -> OpcodeError {
        OpcodeError::Addressing(e)
    }
}

impl From<FetchError> for OpcodeError {
    fn from(e: FetchError) -> OpcodeError {
        OpcodeError::InstructionFetching(e)
    }
}

/// A DB could not answer a query.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum DbError {
    /// No hint answers the query.
    MissingHint(DbQuery),
    /// A checkpoint action does not match the DB's checkpoint state.
    CheckpointMismatch,
    /// The query is not valid for the tree.
    InvalidTree(MerkleTreeId),
    /// Pad or append beyond the tree size.
    TreeFull(MerkleTreeId),
    /// A checked tree rejected an operation or its witness.
    Tree(TreeError),
    /// Two backends that follow the same operations answered a query differently.
    Diverged(DbQuery),
}

impl From<TreeError> for DbError {
    fn from(e: TreeError) -> DbError {
        DbError::Tree(e)
    }
}

/// The kind of DB query that failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum DbQuery {
    TreeRoots,
    PublicDataRead,
    NullifierExists,
    ContractInstance,
    ContractClass,
    BytecodeCommitment,
    ContractUpdatePreimage,
    AddContracts,
    SiblingPath,
    LowIndexedLeaf,
    LeafValue,
    LeafPreimagePublicData,
    LeafPreimageNullifier,
    InsertPublicData,
    InsertNullifier,
    AppendLeaves,
    PadTree,
    CreateCheckpoint,
    CommitCheckpoint,
    RevertCheckpoint,
}

/// The transaction cannot be simulated.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SimulationError {
    Db(DbError),
    /// The transaction has no non-revertible nullifier.
    NoNonRevertibleNullifier,
    /// A setup call failed.
    SetupFailed,
    /// A side effect from private failed to insert in the non-revertible phase.
    NonRevertibleInsertionFailed,
    /// A private nullifier already exists.
    NullifierCollision,
    /// The fee payer is zero and fee enforcement is on.
    ZeroFeePayer,
    /// The fee payer cannot pay the transaction fee.
    InsufficientFeePayerBalance,
    /// A contract instance exists but its class is missing.
    ContractClassNotFound,
    /// The contract DB's class does not derive the class id it was asked for.
    InvalidContractClass(&'static str),
    /// The contract DB's instance does not derive its address, or its current class id is not
    /// the one its class updates give.
    InvalidContractInstance(&'static str),
    /// An invariant the C++ simulator asserts does not hold.
    Assertion(&'static str),
}

impl From<DbError> for SimulationError {
    fn from(e: DbError) -> SimulationError {
        SimulationError::Db(e)
    }
}

/// The failure of one execution step.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StepError {
    Halt(OpcodeError),
    Fatal(SimulationError),
}

macro_rules! halt_from {
    ($($t:ty),*) => {$(
        impl From<$t> for StepError {
            fn from(e: $t) -> StepError {
                StepError::Halt(e.into())
            }
        }
    )*};
}
halt_from!(OpcodeError, ExecutionError, TaggedValueError, AddressingError, FetchError);

impl From<SimulationError> for StepError {
    fn from(e: SimulationError) -> StepError {
        StepError::Fatal(e)
    }
}

impl From<DbError> for StepError {
    fn from(e: DbError) -> StepError {
        StepError::Fatal(SimulationError::Db(e))
    }
}
