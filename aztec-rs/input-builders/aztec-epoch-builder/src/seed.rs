//! The builder's sources of what lives outside the epoch, and the seed that records their answers.
//!
//! A [`StartState`] answers the trees' witness queries at the state the epoch starts from, and a
//! [`ContractBase`] gives the contracts deployed before the epoch. A source that is a real
//! database is wrapped in [`Hinting`] or [`HintingContracts`], which record every answer; the
//! recorded [`Seed`] makes a [`SeededStart`] and [`SeededContracts`] that give the same answers
//! to the same queries without the database, as the C++ AVM's hinting and hinted DBs do.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::Path;

use aztec_core::trees::{LeafPreimage, LoadedLeaves, TreeError, WitnessSource, WorldTrees};
use aztec_core::types::{
    AztecAddress, ContractClassId, ContractInstance, MerkleTreeId, PublishedContractClass,
};
use aztec_crypto::{Fr, FrKey};
use aztec_epoch::snapshot::covers;
use serde::{Deserialize, Serialize};

use crate::inputs::{decode_all, encode};

/// Why a source could not answer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SourceError(pub String);

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SourceError {}

/// Loaded leaves that hold nothing.
struct NoLoaded;

impl LoadedLeaves for NoLoaded {
    fn loaded_low_leaf(&self, _: &Fr) -> Option<(u64, LeafPreimage)> {
        None
    }
}

/// The world state the epoch starts from, as a witness source, which also gives public data
/// values for what the guest does not read through its witness.
pub trait StartState: WitnessSource {
    /// The value of the public data tree at leaf slot `slot` in the start state, zero if it was
    /// never written.
    fn public_data_value(&mut self, slot: &Fr) -> Result<Fr, TreeError> {
        let tree = MerkleTreeId::PublicDataTree;
        let index = self.low_leaf_index(tree, slot, &NoLoaded)?;
        match self.leaf(tree, index)? {
            LeafPreimage::PublicData(leaf) if leaf.leaf.slot == *slot => Ok(leaf.leaf.value),
            _ => Ok(Fr::ZERO),
        }
    }
}

impl<S: StartState + ?Sized> StartState for &mut S {
    fn public_data_value(&mut self, slot: &Fr) -> Result<Fr, TreeError> {
        (**self).public_data_value(slot)
    }
}

/// The value at public data leaf slot `slot` as the epoch's trees have it now, which the guest
/// does not read through its witness: the held leaf if the trees hold one that covers the slot,
/// otherwise the start state's value.
pub fn public_data_value(
    trees: &WorldTrees,
    start: &mut dyn StartState,
    slot: &Fr,
) -> Result<Fr, TreeError> {
    if let Some((_, leaf)) = trees.public_data.tree.loaded_low_leaf(slot)
        && covers(&leaf, slot)
    {
        return Ok(match leaf {
            LeafPreimage::PublicData(l) if l.leaf.slot == *slot => l.leaf.value,
            _ => Fr::ZERO,
        });
    }
    start.public_data_value(slot)
}

/// Everything a [`Hinting`] source was asked of the start state, with the answers.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct StartSeed {
    /// The index of the low leaf of a key.
    pub low_leaves: Vec<(MerkleTreeId, Fr, u64)>,
    /// The content of a leaf.
    pub leaves: Vec<(MerkleTreeId, u64, LeafPreimage)>,
    /// The lowest siblings of a leaf's path, as many as were asked for; the longest if a leaf's
    /// path was asked for more than once.
    pub paths: Vec<(MerkleTreeId, u64, Vec<Fr>)>,
    /// The public data values read without the witness ([`StartState::public_data_value`]), by
    /// slot.
    pub public_data_values: Vec<(Fr, Fr)>,
}

/// A seed in the form the sources search it.
#[derive(Clone, Default, Debug)]
struct SeedMaps {
    low_leaves: BTreeMap<(MerkleTreeId, FrKey), (Fr, u64)>,
    leaves: BTreeMap<(MerkleTreeId, u64), LeafPreimage>,
    paths: BTreeMap<(MerkleTreeId, u64), Vec<Fr>>,
    values: BTreeMap<FrKey, (Fr, Fr)>,
}

impl SeedMaps {
    fn of(seed: &StartSeed) -> SeedMaps {
        SeedMaps {
            low_leaves: seed.low_leaves.iter().map(|(t, k, i)| ((*t, k.key()), (*k, *i))).collect(),
            leaves: seed.leaves.iter().map(|(t, i, l)| ((*t, *i), *l)).collect(),
            paths: seed.paths.iter().map(|(t, i, p)| ((*t, *i), p.clone())).collect(),
            values: seed.public_data_values.iter().map(|(s, v)| (s.key(), (*s, *v))).collect(),
        }
    }

    fn seed(&self) -> StartSeed {
        StartSeed {
            low_leaves: self.low_leaves.iter().map(|((t, _), (k, i))| (*t, *k, *i)).collect(),
            leaves: self.leaves.iter().map(|((t, i), l)| (*t, *i, *l)).collect(),
            paths: self.paths.iter().map(|((t, i), p)| (*t, *i, p.clone())).collect(),
            public_data_values: self.values.values().copied().collect(),
        }
    }

    fn low_leaf(&self, tree: MerkleTreeId, key: &Fr) -> Result<u64, TreeError> {
        self.low_leaves
            .get(&(tree, key.key()))
            .map(|(_, i)| *i)
            .ok_or(TreeError::WitnessMissing(tree))
    }

    fn leaf(&self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        self.leaves.get(&(tree, index)).copied().ok_or(TreeError::WitnessMissing(tree))
    }

    fn siblings(&self, tree: MerkleTreeId, index: u64, out: &mut [Fr]) -> Result<(), TreeError> {
        let path = self.paths.get(&(tree, index)).ok_or(TreeError::WitnessMissing(tree))?;
        let held = path.get(..out.len()).ok_or(TreeError::WitnessMissing(tree))?;
        out.copy_from_slice(held);
        Ok(())
    }

    /// The low leaf of a key is the same wherever in the epoch it is asked: a value that differs
    /// is a source that does not answer at one state.
    fn record_low_leaf(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        index: u64,
    ) -> Result<(), TreeError> {
        match self.low_leaves.insert((tree, key.key()), (*key, index)) {
            Some((_, held)) if held != index => Err(TreeError::WitnessMismatch(tree)),
            _ => Ok(()),
        }
    }

    fn record_leaf(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        leaf: LeafPreimage,
    ) -> Result<(), TreeError> {
        match self.leaves.insert((tree, index), leaf) {
            Some(held) if held != leaf => Err(TreeError::WitnessMismatch(tree)),
            _ => Ok(()),
        }
    }

    fn record_path(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        siblings: &[Fr],
    ) -> Result<(), TreeError> {
        let held = self.paths.entry((tree, index)).or_default();
        let common = held.len().min(siblings.len());
        if held[..common] != siblings[..common] {
            return Err(TreeError::WitnessMismatch(tree));
        }
        if siblings.len() > held.len() {
            *held = siblings.to_vec();
        }
        Ok(())
    }
}

/// The start state as a seed recorded it: it answers the queries the seed's source was asked, and
/// nothing else.
#[derive(Clone, Debug)]
pub struct SeededStart {
    maps: SeedMaps,
}

impl SeededStart {
    pub fn new(seed: &StartSeed) -> SeededStart {
        SeededStart { maps: SeedMaps::of(seed) }
    }
}

impl WitnessSource for SeededStart {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        if let Some((index, leaf)) = loaded.loaded_low_leaf(key)
            && covers(&leaf, key)
        {
            return Ok(index);
        }
        self.maps.low_leaf(tree, key)
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        self.maps.leaf(tree, index)
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        self.maps.siblings(tree, index, out)
    }
}

impl StartState for SeededStart {
    fn public_data_value(&mut self, slot: &Fr) -> Result<Fr, TreeError> {
        self.maps
            .values
            .get(&slot.key())
            .map(|(_, v)| *v)
            .ok_or(TreeError::WitnessMissing(MerkleTreeId::PublicDataTree))
    }
}

/// A start state that records every answer of `inner` into a seed. A low leaf the epoch's own
/// trees answer, because they hold a leaf that covers the key, is not the start state's and is
/// not recorded.
#[derive(Debug)]
pub struct Hinting<S> {
    inner: S,
    maps: SeedMaps,
}

impl<S> Hinting<S> {
    pub fn new(inner: S) -> Hinting<S> {
        Hinting { inner, maps: SeedMaps::default() }
    }

    /// What the source was asked, with the answers.
    pub fn seed(&self) -> StartSeed {
        self.maps.seed()
    }

    /// The source it wraps.
    pub fn into_inner(self) -> S {
        self.inner
    }

    /// The source it wraps, to read what it holds besides its answers.
    pub fn inner_mut(&mut self) -> &mut S {
        &mut self.inner
    }
}

impl<S: WitnessSource> WitnessSource for Hinting<S> {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        let index = self.inner.low_leaf_index(tree, key, loaded)?;
        let from_trees = loaded.loaded_low_leaf(key).is_some_and(|(_, leaf)| covers(&leaf, key));
        if !from_trees {
            self.maps.record_low_leaf(tree, key, index)?;
        }
        Ok(index)
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        let leaf = self.inner.leaf(tree, index)?;
        self.maps.record_leaf(tree, index, leaf)?;
        Ok(leaf)
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        self.inner.siblings(tree, index, out)?;
        self.maps.record_path(tree, index, out)
    }
}

impl<S: StartState> StartState for Hinting<S> {
    fn public_data_value(&mut self, slot: &Fr) -> Result<Fr, TreeError> {
        let value = self.inner.public_data_value(slot)?;
        self.maps.values.insert(slot.key(), (*slot, value));
        Ok(value)
    }
}

/// The contracts deployed before the epoch, which never change once deployed: an instance's
/// preimage (salt, deployer, original class id, initialization hash, public keys; its current
/// class id is the epoch's to compute) and a class's published payload.
pub trait ContractBase {
    /// The instance deployed at `address`, if any.
    fn instance(&mut self, address: &AztecAddress)
    -> Result<Option<ContractInstance>, SourceError>;

    /// The class `class_id`, if it was published.
    fn class(
        &mut self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, SourceError>;
}

impl<B: ContractBase + ?Sized> ContractBase for &mut B {
    fn instance(
        &mut self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, SourceError> {
        (**self).instance(address)
    }

    fn class(
        &mut self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, SourceError> {
        (**self).class(class_id)
    }
}

impl<B: ContractBase + ?Sized> ContractBase for Box<B> {
    fn instance(
        &mut self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, SourceError> {
        (**self).instance(address)
    }

    fn class(
        &mut self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, SourceError> {
        (**self).class(class_id)
    }
}

/// Every answer of a contract base, the negative ones too.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct ContractSeed {
    pub instances: Vec<(AztecAddress, Option<ContractInstance>)>,
    pub classes: Vec<(ContractClassId, Option<PublishedContractClass>)>,
}

#[derive(Clone, Default, Debug)]
struct ContractMaps {
    instances: BTreeMap<FrKey, (AztecAddress, Option<ContractInstance>)>,
    classes: BTreeMap<FrKey, (ContractClassId, Option<PublishedContractClass>)>,
}

impl ContractMaps {
    fn of(seed: &ContractSeed) -> ContractMaps {
        ContractMaps {
            instances: seed.instances.iter().map(|(a, i)| (a.key(), (*a, *i))).collect(),
            classes: seed.classes.iter().map(|(c, p)| (c.key(), (*c, p.clone()))).collect(),
        }
    }

    fn seed(&self) -> ContractSeed {
        ContractSeed {
            instances: self.instances.values().cloned().collect(),
            classes: self.classes.values().cloned().collect(),
        }
    }
}

/// A contract base as a seed recorded it.
#[derive(Clone, Debug)]
pub struct SeededContracts {
    maps: ContractMaps,
}

impl SeededContracts {
    pub fn new(seed: &ContractSeed) -> SeededContracts {
        SeededContracts { maps: ContractMaps::of(seed) }
    }
}

impl ContractBase for SeededContracts {
    fn instance(
        &mut self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, SourceError> {
        self.maps.instances.get(&address.key()).map(|(_, i)| *i).ok_or_else(|| {
            SourceError(format!("the seed has no answer for the instance at {address:?}"))
        })
    }

    fn class(
        &mut self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, SourceError> {
        self.maps.classes.get(&class_id.key()).map(|(_, c)| c.clone()).ok_or_else(|| {
            SourceError(format!("the seed has no answer for the class {class_id:?}"))
        })
    }
}

/// A contract base that records every answer of `inner` into a seed.
#[derive(Debug)]
pub struct HintingContracts<B> {
    inner: B,
    maps: ContractMaps,
}

impl<B> HintingContracts<B> {
    pub fn new(inner: B) -> HintingContracts<B> {
        HintingContracts { inner, maps: ContractMaps::default() }
    }

    /// What the base was asked, with the answers.
    pub fn seed(&self) -> ContractSeed {
        self.maps.seed()
    }

    /// The base it wraps.
    pub fn into_inner(self) -> B {
        self.inner
    }

    /// The base it wraps, to read what it holds besides its answers.
    pub fn inner_mut(&mut self) -> &mut B {
        &mut self.inner
    }
}

impl<B: ContractBase> ContractBase for HintingContracts<B> {
    fn instance(
        &mut self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, SourceError> {
        let answer = self.inner.instance(address)?;
        self.maps.instances.insert(address.key(), (*address, answer));
        Ok(answer)
    }

    fn class(
        &mut self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, SourceError> {
        let answer = self.inner.class(class_id)?;
        self.maps.classes.insert(class_id.key(), (*class_id, answer.clone()));
        Ok(answer)
    }
}

/// The seed of an epoch: the start state's answers and the contract base's.
#[derive(Clone, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
pub struct Seed {
    pub start: StartSeed,
    pub contracts: ContractSeed,
}

impl Seed {
    /// Writes the seed to `path`.
    pub fn write(&self, path: &Path) -> Result<(), String> {
        fs::write(path, encode(self)?).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The seed in the file at `path`.
    pub fn read(path: &Path) -> Result<Seed, String> {
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut seeds =
            decode_all::<Seed>(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        match (seeds.pop(), seeds.is_empty()) {
            (Some(seed), true) => Ok(seed),
            _ => Err(format!("{}: not one seed", path.display())),
        }
    }

    /// The sources that answer as the seed's recorded.
    pub fn sources(&self) -> (SeededStart, SeededContracts) {
        (SeededStart::new(&self.start), SeededContracts::new(&self.contracts))
    }
}

#[cfg(test)]
mod tests {
    use aztec_core::types::{IndexedLeaf, PublicDataLeafValue};

    use super::*;

    /// A start state of one public data leaf, whose answers it counts.
    struct Fake {
        asked: usize,
    }

    const TREE: MerkleTreeId = MerkleTreeId::PublicDataTree;

    fn leaf() -> LeafPreimage {
        LeafPreimage::PublicData(IndexedLeaf {
            leaf: PublicDataLeafValue { slot: Fr::from_u64(5), value: Fr::from_u64(50) },
            next_index: 0,
            next_key: Fr::ZERO,
        })
    }

    impl WitnessSource for Fake {
        fn low_leaf_index(
            &mut self,
            _: MerkleTreeId,
            _: &Fr,
            _: &dyn LoadedLeaves,
        ) -> Result<u64, TreeError> {
            self.asked += 1;
            Ok(3)
        }

        fn leaf(&mut self, _: MerkleTreeId, _: u64) -> Result<LeafPreimage, TreeError> {
            self.asked += 1;
            Ok(leaf())
        }

        fn siblings(&mut self, _: MerkleTreeId, _: u64, out: &mut [Fr]) -> Result<(), TreeError> {
            self.asked += 1;
            for (i, s) in out.iter_mut().enumerate() {
                *s = Fr::from_u64(10 + i as u64);
            }
            Ok(())
        }
    }

    impl StartState for Fake {}

    /// Loaded leaves that cover every key, as a held leaf does.
    struct Covering;

    impl LoadedLeaves for Covering {
        fn loaded_low_leaf(&self, _: &Fr) -> Option<(u64, LeafPreimage)> {
            Some((9, leaf()))
        }
    }

    #[test]
    fn a_seed_gives_the_answers_it_recorded_and_no_others() {
        let mut hinting = Hinting::new(Fake { asked: 0 });
        let key = Fr::from_u64(6);
        assert_eq!(hinting.low_leaf_index(TREE, &key, &NoLoaded), Ok(3));
        assert_eq!(hinting.leaf(TREE, 3), Ok(leaf()));
        let mut path = [Fr::ZERO; 4];
        hinting.siblings(TREE, 3, &mut path).unwrap();
        let mut longer = [Fr::ZERO; 6];
        hinting.siblings(TREE, 3, &mut longer).unwrap();
        assert_eq!(hinting.public_data_value(&Fr::from_u64(5)), Ok(Fr::from_u64(50)));
        assert_eq!(hinting.public_data_value(&Fr::from_u64(6)), Ok(Fr::ZERO));
        let seed = hinting.seed();

        let mut seeded = SeededStart::new(&seed);
        assert_eq!(seeded.low_leaf_index(TREE, &key, &NoLoaded), Ok(3));
        assert_eq!(seeded.leaf(TREE, 3), Ok(leaf()));
        let mut again = [Fr::ZERO; 5];
        seeded.siblings(TREE, 3, &mut again).unwrap();
        assert_eq!(again, longer[..5]);
        assert_eq!(seeded.public_data_value(&Fr::from_u64(5)), Ok(Fr::from_u64(50)));
        let mut too_long = [Fr::ZERO; 7];
        assert!(seeded.siblings(TREE, 3, &mut too_long).is_err());
        assert!(seeded.siblings(TREE, 4, &mut path).is_err());
        assert!(seeded.leaf(TREE, 4).is_err());
        assert!(seeded.low_leaf_index(TREE, &Fr::from_u64(7), &NoLoaded).is_err());
        assert!(seeded.public_data_value(&Fr::from_u64(7)).is_err());
    }

    #[test]
    fn a_low_leaf_the_trees_answer_is_not_the_start_states_and_is_not_recorded() {
        let mut hinting = Hinting::new(Fake { asked: 0 });
        assert_eq!(hinting.low_leaf_index(TREE, &Fr::from_u64(6), &Covering), Ok(3));
        assert!(hinting.seed().low_leaves.is_empty());

        let mut seeded = SeededStart::new(&hinting.seed());
        assert_eq!(seeded.low_leaf_index(TREE, &Fr::from_u64(6), &Covering), Ok(9));
    }

    #[test]
    fn answers_that_change_between_queries_are_rejected() {
        struct Moving(u64);

        impl WitnessSource for Moving {
            fn low_leaf_index(
                &mut self,
                _: MerkleTreeId,
                _: &Fr,
                _: &dyn LoadedLeaves,
            ) -> Result<u64, TreeError> {
                self.0 += 1;
                Ok(self.0)
            }

            fn leaf(&mut self, _: MerkleTreeId, _: u64) -> Result<LeafPreimage, TreeError> {
                self.0 += 1;
                Ok(LeafPreimage::Value(Fr::from_u64(self.0)))
            }

            fn siblings(
                &mut self,
                _: MerkleTreeId,
                _: u64,
                out: &mut [Fr],
            ) -> Result<(), TreeError> {
                self.0 += 1;
                out.iter_mut().for_each(|s| *s = Fr::from_u64(self.0));
                Ok(())
            }
        }

        let mut hinting = Hinting::new(Moving(0));
        let key = Fr::from_u64(1);
        assert!(hinting.low_leaf_index(TREE, &key, &NoLoaded).is_ok());
        assert_eq!(
            hinting.low_leaf_index(TREE, &key, &NoLoaded),
            Err(TreeError::WitnessMismatch(TREE))
        );
        assert!(hinting.leaf(TREE, 1).is_ok());
        assert_eq!(hinting.leaf(TREE, 1), Err(TreeError::WitnessMismatch(TREE)));
        let mut path = [Fr::ZERO; 2];
        assert!(hinting.siblings(TREE, 1, &mut path).is_ok());
        assert_eq!(hinting.siblings(TREE, 1, &mut path), Err(TreeError::WitnessMismatch(TREE)));
    }

    #[test]
    fn a_contract_base_seed_keeps_negative_answers() {
        struct Empty;

        impl ContractBase for Empty {
            fn instance(
                &mut self,
                _: &AztecAddress,
            ) -> Result<Option<ContractInstance>, SourceError> {
                Ok(None)
            }

            fn class(
                &mut self,
                _: &ContractClassId,
            ) -> Result<Option<PublishedContractClass>, SourceError> {
                Ok(None)
            }
        }

        let mut hinting = HintingContracts::new(Empty);
        assert_eq!(hinting.instance(&Fr::from_u64(1)), Ok(None));
        assert_eq!(hinting.class(&Fr::from_u64(2)), Ok(None));
        let mut seeded = SeededContracts::new(&hinting.seed());
        assert_eq!(seeded.instance(&Fr::from_u64(1)), Ok(None));
        assert_eq!(seeded.class(&Fr::from_u64(2)), Ok(None));
        assert!(seeded.instance(&Fr::from_u64(3)).is_err());
        assert!(seeded.class(&Fr::from_u64(3)).is_err());
    }
}
