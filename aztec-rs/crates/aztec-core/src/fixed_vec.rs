//! A vector whose length is fixed by its type.

use alloc::vec::Vec;
use core::marker::PhantomData;

/// A heap-allocated array of exactly `N` elements. Serializes as a sequence; deserialization
/// rejects any other length. Used for the fixed-size arrays of the public inputs, which are larger
/// than what `serde` derives for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FixedVec<T, const N: usize>(Vec<T>);

impl<T: Default + Clone, const N: usize> Default for FixedVec<T, N> {
    fn default() -> Self {
        FixedVec(alloc::vec![T::default(); N])
    }
}

impl<T, const N: usize> FixedVec<T, N> {
    pub const LEN: usize = N;

    /// `None` if `items` does not have exactly `N` elements.
    pub fn from_vec(items: Vec<T>) -> Option<Self> {
        (items.len() == N).then_some(FixedVec(items))
    }

    pub fn as_slice(&self) -> &[T] {
        &self.0
    }

    pub fn get(&self, i: usize) -> Option<&T> {
        self.0.get(i)
    }

    pub fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        self.0.get_mut(i)
    }

    pub fn iter(&self) -> core::slice::Iter<'_, T> {
        self.0.iter()
    }

    pub fn into_vec(self) -> Vec<T> {
        self.0
    }
}

impl<T: Default + Clone, const N: usize> FixedVec<T, N> {
    /// Copies `items` into a default-filled array; `None` if there are more than `N`.
    pub fn padded(items: &[T]) -> Option<Self> {
        let mut out = Self::default();
        out.0.get_mut(..items.len())?.clone_from_slice(items);
        Some(out)
    }
}

impl<'a, T, const N: usize> IntoIterator for &'a FixedVec<T, N> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<T: serde::Serialize, const N: usize> serde::Serialize for FixedVec<T, N> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter())
    }
}

impl<'de, T: serde::Deserialize<'de>, const N: usize> serde::Deserialize<'de> for FixedVec<T, N> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor<T, const N: usize>(PhantomData<T>);

        impl<'de, T: serde::Deserialize<'de>, const N: usize> serde::de::Visitor<'de> for Visitor<T, N> {
            type Value = FixedVec<T, N>;

            fn expecting(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                write!(f, "a sequence of {N} elements")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut items = Vec::with_capacity(N);
                while let Some(item) = seq.next_element()? {
                    if items.len() == N {
                        return Err(serde::de::Error::invalid_length(N + 1, &self));
                    }
                    items.push(item);
                }
                FixedVec::from_vec(items).ok_or_else(|| serde::de::Error::custom("wrong length"))
            }
        }

        deserializer.deserialize_seq(Visitor::<T, N>(PhantomData))
    }
}
