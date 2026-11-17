//! The memory of one call context: a sparse map from 32-bit addresses to tagged values, where
//! unwritten cells read as `FF(0)`.

use alloc::collections::BTreeMap;

use crate::tagged_value::{Tag, TaggedValue};

pub type MemoryAddress = u32;

/// The tag of values that can be used as memory addresses.
pub const ADDRESS_TAG: Tag = Tag::U32;

#[derive(Clone, Debug, Default)]
pub struct Memory {
    cells: BTreeMap<MemoryAddress, TaggedValue>,
}

impl Memory {
    pub fn new() -> Memory {
        Memory::default()
    }

    pub fn get(&self, address: MemoryAddress) -> TaggedValue {
        self.cells.get(&address).copied().unwrap_or_default()
    }

    pub fn set(&mut self, address: MemoryAddress, value: TaggedValue) {
        self.cells.insert(address, value);
    }

    /// The address held by `value`, if it is tagged as an address.
    pub fn as_address(value: &TaggedValue) -> Option<MemoryAddress> {
        match value {
            TaggedValue::U32(v) => Some(*v),
            _ => None,
        }
    }
}

/// Whether the range `[start, start + len)` lies within the address space.
pub fn range_in_bounds(start: MemoryAddress, len: u32) -> bool {
    len == 0
        || u64::from(start) + u64::from(len) - 1
            <= u64::from(crate::constants::AVM_HIGHEST_MEM_ADDRESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use avm_sim_crypto::Fr;

    #[test]
    fn unwritten_cells_read_as_ff_zero() {
        let mut m = Memory::new();
        assert_eq!(m.get(12345), TaggedValue::FF(Fr::ZERO));
        m.set(12345, TaggedValue::U8(7));
        assert_eq!(m.get(12345), TaggedValue::U8(7));
        m.set(u32::MAX, TaggedValue::U1(true));
        assert_eq!(m.get(u32::MAX), TaggedValue::U1(true));
    }

    #[test]
    fn ranges() {
        assert!(range_in_bounds(u32::MAX, 1));
        assert!(!range_in_bounds(u32::MAX, 2));
        assert!(range_in_bounds(u32::MAX, 0));
        assert!(range_in_bounds(0, u32::MAX));
    }
}
