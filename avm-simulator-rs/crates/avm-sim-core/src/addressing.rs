//! Resolution of address operands: relative to the base address in `mem[0]`, then indirect.

use crate::errors::AddressingError;
use crate::memory::{Memory, MemoryAddress};

pub fn is_relative(addressing_mode: u16, operand: usize) -> bool {
    operand < 8 && (addressing_mode >> (operand * 2 + 1)) & 1 == 1
}

pub fn is_indirect(addressing_mode: u16, operand: usize) -> bool {
    operand < 8 && (addressing_mode >> (operand * 2)) & 1 == 1
}

/// Resolves `addresses` in place. Operand `i` of the instruction is `addresses[i]`. The base address
/// is read at most once.
pub fn resolve(
    addressing_mode: u16,
    addresses: &mut [MemoryAddress],
    memory: &Memory,
) -> Result<(), AddressingError> {
    let mut base: Option<MemoryAddress> = None;
    for (i, address) in addresses.iter_mut().enumerate() {
        if is_relative(addressing_mode, i) {
            let base = match base {
                Some(b) => b,
                None => {
                    let b = Memory::as_address(&memory.get(0))
                        .ok_or(AddressingError::InvalidBaseAddress)?;
                    base = Some(b);
                    b
                }
            };
            *address = address.checked_add(base).ok_or(AddressingError::RelativeOutOfRange)?;
        }
        if is_indirect(addressing_mode, i) {
            *address = Memory::as_address(&memory.get(*address))
                .ok_or(AddressingError::InvalidIndirectAddress)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tagged_value::TaggedValue;

    #[test]
    fn direct_operands_are_unchanged() {
        let mut addrs = [5, 6, 7];
        assert_eq!(resolve(0, &mut addrs, &Memory::new()), Ok(()));
        assert_eq!(addrs, [5, 6, 7]);
    }

    #[test]
    fn relative_then_indirect() {
        let mut m = Memory::new();
        m.set(0, TaggedValue::U32(100));
        m.set(105, TaggedValue::U32(42));
        // Operand 0 relative and indirect, operand 1 relative, operand 2 indirect.
        let mode = 0b00_01_10_11;
        m.set(7, TaggedValue::U32(9));
        let mut addrs = [5, 6, 7];
        assert_eq!(resolve(mode, &mut addrs, &m), Ok(()));
        assert_eq!(addrs, [42, 106, 9]);
    }

    #[test]
    fn errors() {
        let mut m = Memory::new();
        assert_eq!(resolve(0b10, &mut [1], &m), Err(AddressingError::InvalidBaseAddress));
        m.set(0, TaggedValue::U32(u32::MAX));
        assert_eq!(resolve(0b10, &mut [1], &m), Err(AddressingError::RelativeOutOfRange));
        assert_eq!(resolve(0b10, &mut [0], &m), Ok(()));
        m.set(3, TaggedValue::U64(1));
        assert_eq!(resolve(0b1, &mut [3], &m), Err(AddressingError::InvalidIndirectAddress));
    }

    #[test]
    fn base_address_errors_only_when_used() {
        let m = Memory::new();
        // mem[0] is FF(0): only a relative operand reads it.
        assert_eq!(resolve(0b01, &mut [0], &m), Err(AddressingError::InvalidIndirectAddress));
        assert_eq!(resolve(0b00, &mut [0], &m), Ok(()));
    }
}
