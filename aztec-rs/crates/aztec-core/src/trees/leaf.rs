//! What a tree's leaves hold, how they hash, and how a witness carries them.

use alloc::vec::Vec;

use aztec_crypto::Fr;
#[cfg(not(feature = "pq1fr"))]
use aztec_crypto::poseidon2;
use serde::{Deserialize, Serialize};

#[cfg(not(feature = "pq1fr"))]
use super::partial::IV3;
use super::witness::Words;
use crate::types::{IndexedLeaf, NullifierLeafValue, PublicDataLeafValue};

/// A leaf of the nullifier tree.
pub type NullifierLeaf = IndexedLeaf<NullifierLeafValue>;
/// A leaf of the public data tree.
pub type PublicDataLeaf = IndexedLeaf<PublicDataLeafValue>;

/// A leaf's content as a [`super::WitnessSource`] gives it, whatever the tree.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum LeafPreimage {
    /// A leaf of an append-only tree: its value is its hash.
    Value(Fr),
    Nullifier(NullifierLeaf),
    PublicData(PublicDataLeaf),
}

impl LeafPreimage {
    /// An indexed leaf's key.
    pub fn key(&self) -> Option<Fr> {
        match self {
            LeafPreimage::Value(_) => None,
            LeafPreimage::Nullifier(leaf) => Some(leaf.leaf.nullifier),
            LeafPreimage::PublicData(leaf) => Some(leaf.leaf.slot),
        }
    }

    pub fn is_empty(&self) -> bool {
        match self {
            LeafPreimage::Value(v) => v.is_zero(),
            LeafPreimage::Nullifier(leaf) => *leaf == NullifierLeaf::default(),
            LeafPreimage::PublicData(leaf) => *leaf == PublicDataLeaf::default(),
        }
    }
}

impl From<Fr> for LeafPreimage {
    fn from(v: Fr) -> LeafPreimage {
        LeafPreimage::Value(v)
    }
}

impl From<NullifierLeaf> for LeafPreimage {
    fn from(leaf: NullifierLeaf) -> LeafPreimage {
        LeafPreimage::Nullifier(leaf)
    }
}

impl From<PublicDataLeaf> for LeafPreimage {
    fn from(leaf: PublicDataLeaf) -> LeafPreimage {
        LeafPreimage::PublicData(leaf)
    }
}

/// The content of a tree's leaf. The default is the empty leaf.
pub trait Leaf: Copy + Default + PartialEq + core::fmt::Debug + Into<LeafPreimage> {
    /// The leaf's hash in the tree; zero for the empty leaf.
    fn hash(&self) -> Fr;
    /// The Poseidon2 permutations [`Leaf::hash`] takes.
    fn hash_permutations(&self) -> u64;
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    /// Reads the leaf from a witness, as [`Leaf::write`] wrote it.
    fn read(words: &mut Words<'_>) -> Option<Self>;
    fn write(&self, out: &mut Vec<u64>);
    fn from_preimage(preimage: &LeafPreimage) -> Option<Self>;
}

/// A leaf of an indexed tree: a key, and the next key in ascending order with its leaf's index.
pub trait KeyedLeaf: Leaf {
    fn key(&self) -> Fr;
    fn next_key(&self) -> Fr;
    fn next_index(&self) -> u64;
    fn set_next(&mut self, key: Fr, index: u64);
}

impl Leaf for Fr {
    fn hash(&self) -> Fr {
        *self
    }

    fn hash_permutations(&self) -> u64 {
        0
    }

    fn read(words: &mut Words<'_>) -> Option<Fr> {
        words.fr()
    }

    fn write(&self, out: &mut Vec<u64>) {
        out.extend(self.to_canonical_limbs());
    }

    fn from_preimage(preimage: &LeafPreimage) -> Option<Fr> {
        match preimage {
            LeafPreimage::Value(v) => Some(*v),
            _ => None,
        }
    }
}

impl Leaf for NullifierLeaf {
    fn hash(&self) -> Fr {
        if self.is_empty() {
            return Fr::ZERO;
        }
        #[cfg(feature = "pq1fr")]
        {
            let input = [self.leaf.nullifier, self.next_key, Fr::from_u64(self.next_index)];
            crate::pq1fr::hash(crate::pq1fr::Domain::NullifierLeaf, &input)
        }
        #[cfg(not(feature = "pq1fr"))]
        {
            let input = [self.leaf.nullifier, self.next_key, Fr::from_u64(self.next_index), IV3];
            let [hash, ..] = poseidon2::permutation(input);
            hash
        }
    }

    /// With `pq1fr`, BLAKE3 compressions: 96 bytes are two blocks.
    fn hash_permutations(&self) -> u64 {
        if self.is_empty() {
            0
        } else if cfg!(feature = "pq1fr") {
            2
        } else {
            1
        }
    }

    fn read(words: &mut Words<'_>) -> Option<NullifierLeaf> {
        let nullifier = words.fr()?;
        let next_key = words.fr()?;
        let next_index = words.word()?;
        Some(IndexedLeaf { leaf: NullifierLeafValue { nullifier }, next_index, next_key })
    }

    fn write(&self, out: &mut Vec<u64>) {
        out.extend(self.leaf.nullifier.to_canonical_limbs());
        out.extend(self.next_key.to_canonical_limbs());
        out.push(self.next_index);
    }

    fn from_preimage(preimage: &LeafPreimage) -> Option<NullifierLeaf> {
        match preimage {
            LeafPreimage::Nullifier(leaf) => Some(*leaf),
            _ => None,
        }
    }
}

impl KeyedLeaf for NullifierLeaf {
    fn key(&self) -> Fr {
        self.leaf.nullifier
    }

    fn next_key(&self) -> Fr {
        self.next_key
    }

    fn next_index(&self) -> u64 {
        self.next_index
    }

    fn set_next(&mut self, key: Fr, index: u64) {
        self.next_key = key;
        self.next_index = index;
    }
}

impl Leaf for PublicDataLeaf {
    fn hash(&self) -> Fr {
        if self.is_empty() {
            return Fr::ZERO;
        }
        let PublicDataLeafValue { slot, value } = self.leaf;
        let input = [slot, value, self.next_key, Fr::from_u64(self.next_index)];
        #[cfg(feature = "pq1fr")]
        return crate::pq1fr::hash(crate::pq1fr::Domain::PublicDataLeaf, &input);
        #[cfg(not(feature = "pq1fr"))]
        poseidon2::hash(&input)
    }

    /// With `pq1fr`, BLAKE3 compressions: 128 bytes are two blocks.
    fn hash_permutations(&self) -> u64 {
        if self.is_empty() { 0 } else { 2 }
    }

    fn read(words: &mut Words<'_>) -> Option<PublicDataLeaf> {
        let slot = words.fr()?;
        let value = words.fr()?;
        let next_key = words.fr()?;
        let next_index = words.word()?;
        Some(IndexedLeaf { leaf: PublicDataLeafValue { slot, value }, next_index, next_key })
    }

    fn write(&self, out: &mut Vec<u64>) {
        out.extend(self.leaf.slot.to_canonical_limbs());
        out.extend(self.leaf.value.to_canonical_limbs());
        out.extend(self.next_key.to_canonical_limbs());
        out.push(self.next_index);
    }

    fn from_preimage(preimage: &LeafPreimage) -> Option<PublicDataLeaf> {
        match preimage {
            LeafPreimage::PublicData(leaf) => Some(*leaf),
            _ => None,
        }
    }
}

impl KeyedLeaf for PublicDataLeaf {
    fn key(&self) -> Fr {
        self.leaf.slot
    }

    fn next_key(&self) -> Fr {
        self.next_key
    }

    fn next_index(&self) -> u64 {
        self.next_index
    }

    fn set_next(&mut self, key: Fr, index: u64) {
        self.next_key = key;
        self.next_index = index;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "pq1fr"))]
    #[test]
    fn indexed_leaves_hash_as_the_protocol_does() {
        let nullifier = IndexedLeaf {
            leaf: NullifierLeafValue { nullifier: Fr::from_u64(5) },
            next_index: 9,
            next_key: Fr::from_u64(7),
        };
        let expected = poseidon2::hash(&[Fr::from_u64(5), Fr::from_u64(7), Fr::from_u64(9)]);
        assert_eq!(nullifier.hash(), expected);
        assert_eq!(NullifierLeaf::default().hash(), Fr::ZERO);
        assert_eq!(PublicDataLeaf::default().hash(), Fr::ZERO);
    }

    #[cfg(feature = "pq1fr")]
    #[test]
    fn indexed_leaves_hash_with_pq1fr() {
        use crate::pq1fr::{Domain, hash};
        let f = Fr::from_u64;
        let nullifier = IndexedLeaf {
            leaf: NullifierLeafValue { nullifier: f(5) },
            next_index: 9,
            next_key: f(7),
        };
        assert_eq!(nullifier.hash(), hash(Domain::NullifierLeaf, &[f(5), f(7), f(9)]));
        let public_data = IndexedLeaf {
            leaf: PublicDataLeafValue { slot: f(1), value: f(2) },
            next_index: 4,
            next_key: f(3),
        };
        assert_eq!(public_data.hash(), hash(Domain::PublicDataLeaf, &[f(1), f(2), f(3), f(4)]));
        assert_eq!(NullifierLeaf::default().hash(), Fr::ZERO);
        assert_eq!(PublicDataLeaf::default().hash(), Fr::ZERO);
    }
}
