//! Instructions decoded once per bytecode, the first time each program counter executes.
//!
//! The AVM can jump to any byte offset, and an undecodable instruction fails only when it executes,
//! so bytecode is not decoded ahead of time. The index from program counter to decoded instruction
//! is split into pages of [`PAGE_SIZE`] program counters, allocated when code in them first runs:
//! a dense index would cost four bytes per bytecode byte, most of it for code that never runs.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

use crate::errors::FetchError;
use crate::gas;
use crate::instruction::{Instruction, decode};
use crate::opcodes::ExecSpec;

const PAGE_BITS: u32 = 8;
const PAGE_SIZE: usize = 1 << PAGE_BITS;

/// A decoded instruction with what executing it needs that depends only on its encoding.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CachedInstruction {
    pub instruction: Instruction,
    pub spec: ExecSpec,
    /// L2 gas for resolving the operands with the instruction's addressing mode.
    pub addressing_gas: u32,
    /// The instruction's size in bytes.
    pub size: u32,
}

impl CachedInstruction {
    fn new(instruction: Instruction) -> CachedInstruction {
        CachedInstruction {
            instruction,
            spec: instruction.exec_opcode().spec(),
            addressing_gas: gas::addressing_gas(instruction.addressing_mode),
            size: instruction.size(),
        }
    }
}

/// The instructions of one bytecode decoded so far.
#[derive(Clone, Debug, Default)]
pub struct InstructionCache {
    /// One entry per page of program counters. In a page, each program counter's slot holds its
    /// instruction's position in `instructions` plus one, or 0 if it is not decoded yet.
    pages: Vec<Option<Box<[u32]>>>,
    instructions: Vec<CachedInstruction>,
}

impl InstructionCache {
    /// An empty cache for a bytecode of `len` bytes.
    pub fn new(len: usize) -> InstructionCache {
        InstructionCache { pages: vec![None; len.div_ceil(PAGE_SIZE)], instructions: Vec::new() }
    }

    /// The instruction at `pc` of `bytecode`, decoded on the first request for `pc`. A decoding
    /// error is not cached.
    pub fn get(&mut self, bytecode: &[u8], pc: u32) -> Result<&CachedInstruction, FetchError> {
        let page_index = usize::try_from(pc >> PAGE_BITS).map_err(|_| FetchError::PcOutOfRange)?;
        let slot_index = pc as usize & (PAGE_SIZE - 1);
        let page = self.pages.get_mut(page_index).ok_or(FetchError::PcOutOfRange)?;
        let slot = page
            .get_or_insert_with(|| vec![0; PAGE_SIZE].into_boxed_slice())
            .get_mut(slot_index)
            .ok_or(FetchError::PcOutOfRange)?;
        let position = match slot.checked_sub(1) {
            Some(position) => position as usize,
            None => {
                let cached = CachedInstruction::new(decode(bytecode, pc)?);
                let position = self.instructions.len();
                *slot = u32::try_from(position + 1).map_err(|_| FetchError::PcOutOfRange)?;
                self.instructions.push(cached);
                position
            }
        };
        self.instructions.get(position).ok_or(FetchError::PcOutOfRange)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opcodes::WireOpCode;

    /// `ADD_8` with addressing mode 0 and operands 1, 2, 3.
    const ADD8: [u8; 5] = [WireOpCode::Add8 as u8, 0, 1, 2, 3];

    #[test]
    fn decodes_on_first_request_and_reuses() {
        let mut bytecode = Vec::new();
        bytecode.extend_from_slice(&ADD8);
        bytecode.extend_from_slice(&ADD8);
        let mut cache = InstructionCache::new(bytecode.len());
        let first = cache.get(&bytecode, 5).copied();
        assert_eq!(first, decode(&bytecode, 5).map(CachedInstruction::new));
        assert_eq!(cache.instructions.len(), 1);
        assert_eq!(cache.get(&bytecode, 5).copied(), first);
        assert_eq!(cache.instructions.len(), 1);
        assert_eq!(cache.get(&bytecode, 0).copied(), first);
        assert_eq!(cache.instructions.len(), 2);
        assert_eq!(first.map(|c| c.instruction.opcode), Ok(WireOpCode::Add8));
        assert_eq!(first.map(|c| c.size), Ok(5));
    }

    #[test]
    fn errors_are_returned_and_not_cached() {
        let bytecode = ADD8[..3].to_vec();
        let mut cache = InstructionCache::new(bytecode.len());
        assert_eq!(cache.get(&bytecode, 0), Err(FetchError::InstructionOutOfRange));
        assert_eq!(cache.get(&bytecode, 0), Err(FetchError::InstructionOutOfRange));
        assert!(cache.instructions.is_empty());
        assert_eq!(cache.get(&bytecode, 3), Err(FetchError::PcOutOfRange));
        assert_eq!(cache.get(&bytecode, u32::MAX), Err(FetchError::PcOutOfRange));
    }

    #[test]
    fn program_counters_on_several_pages() {
        let bytecode: Vec<u8> = ADD8.iter().copied().cycle().take(5 * 200).collect();
        let mut cache = InstructionCache::new(bytecode.len());
        for pc in (0..bytecode.len() as u32).step_by(5) {
            assert_eq!(
                cache.get(&bytecode, pc).copied(),
                decode(&bytecode, pc).map(CachedInstruction::new)
            );
        }
        assert_eq!(cache.pages.len(), 4);
        assert!(cache.pages.iter().all(Option::is_some));
        assert_eq!(cache.instructions.len(), 200);
    }
}
