//! The state of one call: its environment, machine state and the result of its last nested call.

use alloc::vec::Vec;

use aztec_crypto::Fr;

use crate::memory::{Memory, MemoryAddress};
use aztec_core::types::{AztecAddress, Gas};

/// Where a call's calldata comes from.
#[derive(Clone, Copy, Debug)]
pub enum Calldata<'tx> {
    /// An enqueued call's calldata, from the transaction.
    Enqueued(&'tx [Fr]),
    /// A nested call's calldata: a range of the caller's memory.
    Nested { offset: MemoryAddress, size: u32 },
}

impl Calldata<'_> {
    pub fn size(&self) -> u64 {
        match self {
            Calldata::Enqueued(data) => data.len() as u64,
            Calldata::Nested { size, .. } => u64::from(*size),
        }
    }

    pub fn offset(&self) -> MemoryAddress {
        match self {
            Calldata::Enqueued(_) => 0,
            Calldata::Nested { offset, .. } => *offset,
        }
    }
}

/// The outcome of the last nested call. Its returndata is read lazily from its memory.
#[derive(Debug, Default)]
pub struct LastChild {
    pub rd_offset: MemoryAddress,
    pub rd_size: u32,
    pub success: bool,
    pub memory: Option<Memory>,
}

/// How a call ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CallResult {
    pub success: bool,
    pub gas_used: Gas,
    /// The returndata (or revertdata) range in the call's memory.
    pub rd_offset: MemoryAddress,
    pub rd_size: u32,
}

#[derive(Debug)]
pub struct Frame<'tx> {
    pub address: AztecAddress,
    pub msg_sender: AztecAddress,
    pub transaction_fee: Fr,
    pub is_static: bool,
    pub calldata: Calldata<'tx>,
    pub gas_limit: Gas,
    pub gas_used: Gas,
    pub pc: u32,
    pub next_pc: u32,
    pub halted: bool,
    pub memory: Memory,
    /// Return PCs of the pending internal calls.
    pub internal_calls: Vec<u32>,
    /// The index of the call's bytecode, once retrieved.
    pub bytecode: Option<usize>,
    pub last_child: LastChild,
    /// The world-state checkpoint id when the call started.
    pub checkpoint_id: u32,
}

impl<'tx> Frame<'tx> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        address: AztecAddress,
        msg_sender: AztecAddress,
        transaction_fee: Fr,
        is_static: bool,
        calldata: Calldata<'tx>,
        gas_limit: Gas,
        gas_used: Gas,
        checkpoint_id: u32,
    ) -> Frame<'tx> {
        Frame {
            address,
            msg_sender,
            transaction_fee,
            is_static,
            calldata,
            gas_limit,
            gas_used,
            pc: 0,
            next_pc: 0,
            halted: false,
            memory: Memory::new(),
            internal_calls: Vec::new(),
            bytecode: None,
            last_child: LastChild::default(),
            checkpoint_id,
        }
    }

    pub fn gas_left(&self) -> Gas {
        Gas {
            l2_gas: self.gas_limit.l2_gas.wrapping_sub(self.gas_used.l2_gas),
            da_gas: self.gas_limit.da_gas.wrapping_sub(self.gas_used.da_gas),
        }
    }
}
