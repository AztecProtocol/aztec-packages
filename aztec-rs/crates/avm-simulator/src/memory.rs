//! The memory of one call context: tagged values at 32-bit addresses, where unwritten cells read as
//! `FF(0)`.
//!
//! Addresses below [`PAGED_LIMIT`] live in pages of [`PAGE_SIZE`] cells, allocated on the first
//! write to the page, so a read or write is an indexed access. Compiled contracts keep a stack near
//! address 0 and a heap from 2^15, so a call touches a few pages. Higher addresses, which the AVM
//! allows but compiled contracts do not use, live in a sparse map.
//!
//! A page stores each cell as its tag and its value as a field element, in two arrays: 33 bytes a
//! cell instead of the 48 of a [`TaggedValue`], whose `u128` variant aligns it to 16 bytes.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use aztec_crypto::Fr;

use crate::tagged_value::{Tag, TaggedValue};

pub type MemoryAddress = u32;

/// The tag of values that can be used as memory addresses.
pub const ADDRESS_TAG: Tag = Tag::U32;

const PAGE_BITS: u32 = 8;
const PAGE_SIZE: usize = 1 << PAGE_BITS;

/// Addresses below this live in pages; the others in the sparse map.
const PAGED_LIMIT: MemoryAddress = 1 << 20;

#[derive(Clone, Debug, Default)]
pub struct Memory {
    /// The pages below [`PAGED_LIMIT`], up to the highest one written.
    pages: Vec<Option<Box<Page>>>,
    sparse: BTreeMap<MemoryAddress, TaggedValue>,
}

/// The cells of a page, unwritten ones as `FF(0)`. An integer cell holds its value in the field
/// element.
#[derive(Clone, Debug)]
struct Page {
    tags: [Tag; PAGE_SIZE],
    values: [Fr; PAGE_SIZE],
}

impl Page {
    fn new() -> Box<Page> {
        Box::new(Page { tags: [Tag::FF; PAGE_SIZE], values: [Fr::ZERO; PAGE_SIZE] })
    }
}

/// The page holding `address` and the address's index in it, for an address below
/// [`PAGED_LIMIT`].
fn page_and_offset(address: MemoryAddress) -> (usize, usize) {
    ((address >> PAGE_BITS) as usize, address as usize & (PAGE_SIZE - 1))
}

impl Memory {
    pub fn new() -> Memory {
        Memory::default()
    }

    // `get` and `set` are inlined into the interpreter for the common case, a written page; the
    // rest stays out of line.

    #[inline(always)]
    pub fn get(&self, address: MemoryAddress) -> TaggedValue {
        let (page, offset) = page_and_offset(address);
        match self.pages.get(page).and_then(Option::as_deref) {
            Some(page) if address < PAGED_LIMIT => {
                match (page.tags.get(offset), page.values.get(offset)) {
                    (Some(tag), Some(value)) => TaggedValue::from_tag_truncating(*tag, *value),
                    _ => TaggedValue::default(),
                }
            }
            _ => self.get_unpaged(address),
        }
    }

    #[inline(never)]
    fn get_unpaged(&self, address: MemoryAddress) -> TaggedValue {
        if address < PAGED_LIMIT {
            TaggedValue::default()
        } else {
            self.sparse.get(&address).copied().unwrap_or_default()
        }
    }

    #[inline(always)]
    pub fn set(&mut self, address: MemoryAddress, value: TaggedValue) {
        let (page, offset) = page_and_offset(address);
        match self.pages.get_mut(page).and_then(Option::as_deref_mut) {
            Some(page) if address < PAGED_LIMIT => {
                if let (Some(tag), Some(cell)) =
                    (page.tags.get_mut(offset), page.values.get_mut(offset))
                {
                    *tag = value.tag();
                    *cell = value.to_fr();
                }
            }
            _ => self.set_unpaged(address, value),
        }
    }

    /// `set` for an address in a page not allocated yet, or above the pages.
    #[inline(never)]
    fn set_unpaged(&mut self, address: MemoryAddress, value: TaggedValue) {
        if address < PAGED_LIMIT {
            let (page, offset) = page_and_offset(address);
            if self.pages.len() <= page {
                self.pages.resize(page + 1, None);
            }
            if let Some(page) = self.pages.get_mut(page) {
                let page = page.get_or_insert_with(Page::new);
                if let (Some(tag), Some(cell)) =
                    (page.tags.get_mut(offset), page.values.get_mut(offset))
                {
                    *tag = value.tag();
                    *cell = value.to_fr();
                }
            }
        } else {
            self.sparse.insert(address, value);
        }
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
            <= u64::from(aztec_core::constants::AVM_HIGHEST_MEM_ADDRESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwritten_cells_read_as_ff_zero() {
        let mut m = Memory::new();
        assert_eq!(m.get(12345), TaggedValue::FF(Fr::ZERO));
        m.set(12345, TaggedValue::U8(7));
        assert_eq!(m.get(12345), TaggedValue::U8(7));
        assert_eq!(m.get(12344), TaggedValue::FF(Fr::ZERO));
        m.set(u32::MAX, TaggedValue::U1(true));
        assert_eq!(m.get(u32::MAX), TaggedValue::U1(true));
    }

    #[test]
    fn reads_do_not_allocate() {
        let m = Memory::new();
        assert_eq!(m.get(PAGED_LIMIT - 1), TaggedValue::FF(Fr::ZERO));
        assert!(m.pages.is_empty());
    }

    #[test]
    fn page_and_region_boundaries() {
        let mut m = Memory::new();
        let addresses = [
            0,
            PAGE_SIZE as u32 - 1,
            PAGE_SIZE as u32,
            1 << 15,
            PAGED_LIMIT - 1,
            PAGED_LIMIT,
            PAGED_LIMIT + 1,
            u32::MAX - 1,
        ];
        for (i, a) in addresses.iter().enumerate() {
            m.set(*a, TaggedValue::U32(i as u32 + 1));
        }
        for (i, a) in addresses.iter().enumerate() {
            assert_eq!(m.get(*a), TaggedValue::U32(i as u32 + 1), "address {a}");
        }
        assert_eq!(m.pages.len(), (PAGED_LIMIT >> PAGE_BITS) as usize);
        assert_eq!(m.pages.iter().filter(|p| p.is_some()).count(), 4);
        assert_eq!(m.sparse.len(), 3);
        assert_eq!(m.get(PAGE_SIZE as u32 + 1), TaggedValue::FF(Fr::ZERO));
    }

    #[test]
    fn overwrites_keep_the_last_value() {
        let mut m = Memory::new();
        m.set(40, TaggedValue::U64(1));
        m.set(40, TaggedValue::FF(Fr::from_u64(2)));
        assert_eq!(m.get(40), TaggedValue::FF(Fr::from_u64(2)));
        let copy = m.clone();
        m.set(40, TaggedValue::U8(3));
        assert_eq!(copy.get(40), TaggedValue::FF(Fr::from_u64(2)));
    }

    #[test]
    fn ranges() {
        assert!(range_in_bounds(u32::MAX, 1));
        assert!(!range_in_bounds(u32::MAX, 2));
        assert!(range_in_bounds(u32::MAX, 0));
        assert!(range_in_bounds(0, u32::MAX));
    }
}
