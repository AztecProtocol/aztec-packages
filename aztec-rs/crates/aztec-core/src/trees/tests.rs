//! The partial trees against [`EagerTree`]s that apply the same operations.

use alloc::vec::Vec;

use aztec_crypto::Fr;

use super::*;
use crate::types::{IndexedLeaf, MerkleTreeId, NullifierLeafValue, PublicDataLeafValue};

/// xorshift64*, for reproducible random operations.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn fr(&mut self) -> Fr {
        Fr::from_u128((u128::from(self.next()) << 64) | u128::from(self.next()))
    }
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Read(Fr),
    Write(Fr, Fr),
    Append(Fr),
    Pad(u64),
    ReadIndex(u64),
    Create,
    Commit,
    Revert,
    Root,
}

fn public_data_leaf(slot: Fr, value: Fr) -> PublicDataLeaf {
    IndexedLeaf { leaf: PublicDataLeafValue { slot, value }, ..Default::default() }
}

fn nullifier_leaf(nullifier: Fr) -> NullifierLeaf {
    IndexedLeaf { leaf: NullifierLeafValue { nullifier }, ..Default::default() }
}

/// An indexed tree that starts as the protocol's do, with leaves of keys 0 and 1 linked (a lone
/// all-zero leaf would be the empty leaf), then `prefill` random keys.
fn indexed_start<L: KeyedLeaf>(
    id: MerkleTreeId,
    height: u32,
    flavour: Flavour,
    head: L,
    make: impl Fn(Fr, &mut Rng) -> L,
    prefill: usize,
    rng: &mut Rng,
) -> EagerTree<L> {
    let mut tree = EagerTree::new(id, height, flavour);
    let mut first = head;
    first.set_next(Fr::ONE, 1);
    tree.append(first);
    let mut second = make(Fr::ONE, rng);
    second.set_next(TAIL_NEXT_KEY, 0);
    tree.append(second);
    for _ in 0..prefill {
        let leaf = make(rng.fr(), rng);
        tree.insert(leaf);
    }
    tree
}

/// Random operations over `keys`, with balanced checkpoints.
fn random_ops(rng: &mut Rng, keys: &[Fr], count: usize, indexed: bool) -> Vec<Op> {
    let mut ops = Vec::new();
    let mut depth = 0;
    for _ in 0..count {
        let key = keys[rng.below(keys.len() as u64) as usize];
        let op = match rng.below(20) {
            0..=5 if indexed => Op::Read(key),
            0..=5 => Op::ReadIndex(rng.below(64)),
            6..=11 if indexed => Op::Write(key, rng.fr()),
            6..=11 => Op::Append(rng.fr()),
            12 if !indexed => Op::Pad(rng.below(5)),
            12 | 13 => {
                depth += 1;
                Op::Create
            }
            14 | 15 if depth > 0 => {
                depth -= 1;
                Op::Commit
            }
            16 if depth > 0 => {
                depth -= 1;
                Op::Revert
            }
            _ => Op::Root,
        };
        ops.push(op);
    }
    ops.extend((0..depth).map(|_| Op::Commit));
    ops.push(Op::Root);
    ops
}

/// The partial tree's side of an operation, and what it reads or the root.
trait Model<L: Leaf> {
    fn tree(&mut self) -> &mut PartialTree<L>;
    fn apply<W: Witness>(&mut self, op: Op, w: &mut W) -> Result<Option<Fr>, TreeError>;
}

impl Model<PublicDataLeaf> for PublicDataTree {
    fn tree(&mut self) -> &mut PartialTree<PublicDataLeaf> {
        &mut self.tree
    }

    fn apply<W: Witness>(&mut self, op: Op, w: &mut W) -> Result<Option<Fr>, TreeError> {
        match op {
            Op::Read(slot) => self.read_slot(&slot, w).map(Some),
            Op::Write(slot, value) => self.write_slot(&slot, &value, w).map(|_| None),
            _ => apply_common(&mut self.tree, op),
        }
    }
}

impl Model<NullifierLeaf> for NullifierTree {
    fn tree(&mut self) -> &mut PartialTree<NullifierLeaf> {
        &mut self.tree
    }

    fn apply<W: Witness>(&mut self, op: Op, w: &mut W) -> Result<Option<Fr>, TreeError> {
        match op {
            Op::Read(key) => self.exists(&key, w).map(|e| Some(Fr::from_bool(e))),
            Op::Write(key, _) => self.insert_nullifier(&key, w).map(|e| Some(Fr::from_bool(e))),
            _ => apply_common(&mut self.tree, op),
        }
    }
}

impl Model<Fr> for PartialTree<Fr> {
    fn tree(&mut self) -> &mut PartialTree<Fr> {
        self
    }

    fn apply<W: Witness>(&mut self, op: Op, w: &mut W) -> Result<Option<Fr>, TreeError> {
        match op {
            Op::Append(v) => self.append(v, w).map(|_| None),
            Op::ReadIndex(i) if i < self.next_index() => self.read(i, w).map(Some),
            Op::ReadIndex(_) => Ok(Some(Fr::ZERO)),
            _ => apply_common(self, op),
        }
    }
}

fn apply_common<L: Leaf>(tree: &mut PartialTree<L>, op: Op) -> Result<Option<Fr>, TreeError> {
    match op {
        Op::Pad(n) => tree.pad(n).map(|_| None),
        Op::Create => {
            tree.create_checkpoint();
            Ok(None)
        }
        Op::Commit => tree.commit_checkpoint().map(|_| None),
        Op::Revert => tree.revert_checkpoint().map(|_| None),
        Op::Root => tree.root().map(Some),
        _ => unreachable!("{op:?}"),
    }
}

/// The eager tree's side: applies `op` and returns what the partial tree must return.
fn apply_eager<L: KeyedLeaf>(
    eager: &mut EagerTree<L>,
    stack: &mut Vec<EagerTree<L>>,
    op: Op,
    leaf: impl Fn(Fr, Fr) -> L,
    nullifiers: bool,
) -> Option<Fr> {
    match op {
        Op::Read(key) => Some(match (eager.find(&key), nullifiers) {
            (found, true) => Fr::from_bool(found.is_some()),
            (Some((_, l)), false) => value_of(&l.into()),
            (None, false) => Fr::ZERO,
        }),
        Op::Write(key, value) => match eager.find(&key) {
            Some(_) if nullifiers => Some(Fr::from_bool(false)),
            Some((index, _)) => {
                let mut l = eager.get(index);
                let replaced = leaf(key, value);
                l = with_value(l, replaced);
                eager.set(index, l);
                None
            }
            None => {
                eager.insert(leaf(key, value));
                nullifiers.then_some(Fr::from_bool(true))
            }
        },
        _ => apply_eager_common(eager, stack, op),
    }
}

fn value_of(preimage: &LeafPreimage) -> Fr {
    match preimage {
        LeafPreimage::PublicData(l) => l.leaf.value,
        _ => Fr::ZERO,
    }
}

/// `leaf` with the key and value of `replacement` and its own links.
fn with_value<L: KeyedLeaf>(leaf: L, replacement: L) -> L {
    let mut out = replacement;
    out.set_next(leaf.next_key(), leaf.next_index());
    out
}

fn apply_eager_common<L: Leaf>(
    eager: &mut EagerTree<L>,
    stack: &mut Vec<EagerTree<L>>,
    op: Op,
) -> Option<Fr> {
    match op {
        Op::Pad(n) => {
            eager.pad(n);
            None
        }
        Op::Create => {
            stack.push(eager.clone());
            None
        }
        Op::Commit => {
            stack.pop();
            None
        }
        Op::Revert => {
            *eager = stack.pop().expect("an open checkpoint");
            None
        }
        Op::Root => Some(eager.root()),
        _ => unreachable!("{op:?}"),
    }
}

/// Runs `ops` on a partial tree recording its witness from `eager`, which applies them too, and
/// requires the same results; then replays the stream on a fresh partial tree.
fn check<L: Leaf, T: Model<L>>(
    mut eager_apply: impl FnMut(&mut EagerTree<L>, &mut Vec<EagerTree<L>>, Op) -> Option<Fr>,
    eager: EagerTree<L>,
    fresh: impl Fn(AppendOnlyTreeSnapshot) -> T,
    ops: &[Op],
) -> (Vec<u64>, Permutations) {
    let mut eager = eager;
    let mut stack = Vec::new();
    let start = eager.snapshot();
    let mut partial = fresh(start);
    let mut stream = Vec::new();
    let mut results = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let got = partial
            .apply(*op, &mut Recording { out: &mut stream, source: &mut eager })
            .unwrap_or_else(|e| panic!("op {i} {op:?}: {e:?}"));
        let expected = eager_apply(&mut eager, &mut stack, *op);
        assert_eq!(got, expected, "op {i} {op:?}");
        results.push(got);
    }

    let mut replayed = fresh(start);
    let mut replay = WitnessReplay::new(&stream);
    for (i, op) in ops.iter().enumerate() {
        let got = replayed.apply(*op, &mut replay).unwrap_or_else(|e| panic!("replay {i}: {e:?}"));
        assert_eq!(got, results[i], "replay op {i} {op:?}");
    }
    assert!(replay.is_finished(), "the replay left items");
    (stream, partial.tree().permutations())
}

use crate::types::AppendOnlyTreeSnapshot;

fn public_data(height: u32, start: AppendOnlyTreeSnapshot) -> PublicDataTree {
    IndexedTree::new(PartialTree::new(MerkleTreeId::PublicDataTree, height, PUBLIC_DATA, start))
}

fn nullifiers(height: u32, start: AppendOnlyTreeSnapshot) -> NullifierTree {
    IndexedTree::new(PartialTree::new(MerkleTreeId::NullifierTree, height, NULLIFIER, start))
}

fn note_hashes(height: u32, start: AppendOnlyTreeSnapshot) -> PartialTree<Fr> {
    PartialTree::new(MerkleTreeId::NoteHashTree, height, NOTE_HASH, start)
}

fn public_data_start(
    height: u32,
    prefill: usize,
    rng: &mut Rng,
) -> (EagerTree<PublicDataLeaf>, Vec<Fr>) {
    let eager = indexed_start(
        MerkleTreeId::PublicDataTree,
        height,
        PUBLIC_DATA,
        public_data_leaf(Fr::ZERO, Fr::ZERO),
        |slot, rng| public_data_leaf(slot, rng.fr()),
        prefill,
        rng,
    );
    let mut keys: Vec<Fr> =
        (2..prefill as u64 + 2).map(|i| eager.get(i).leaf.slot).filter(|k| !k.is_zero()).collect();
    keys.extend((0..prefill.max(4)).map(|_| rng.fr()));
    (eager, keys)
}

#[test]
fn public_data_operations_match_the_eager_tree() {
    for seed in 1..=20u64 {
        let mut rng = Rng(seed * 0x9e37_79b9);
        let height = 8;
        let (eager, keys) = public_data_start(height, 20, &mut rng);
        let ops = random_ops(&mut rng, &keys, 120, true);
        check(
            |e, s, op| apply_eager(e, s, op, public_data_leaf, false),
            eager,
            |start| public_data(height, start),
            &ops,
        );
    }
}

#[test]
fn nullifier_operations_match_the_eager_tree() {
    for seed in 1..=20u64 {
        let mut rng = Rng(seed * 0x51_7cc1);
        let height = 8;
        let eager = indexed_start(
            MerkleTreeId::NullifierTree,
            height,
            NULLIFIER,
            nullifier_leaf(Fr::ZERO),
            |k, _| nullifier_leaf(k),
            20,
            &mut rng,
        );
        let mut keys: Vec<Fr> = (2..22).map(|i| eager.get(i).leaf.nullifier).collect();
        keys.extend((0..20).map(|_| rng.fr()));
        let ops = random_ops(&mut rng, &keys, 120, true);
        check(
            |e, s, op| apply_eager(e, s, op, |k, _| nullifier_leaf(k), true),
            eager,
            |start| nullifiers(height, start),
            &ops,
        );
    }
}

#[test]
fn append_only_operations_match_the_eager_tree() {
    for seed in 1..=20u64 {
        let mut rng = Rng(seed * 0x2545_f491);
        let height = 7;
        let mut eager = EagerTree::new(MerkleTreeId::NoteHashTree, height, NOTE_HASH);
        for _ in 0..rng.below(30) {
            eager.append(rng.fr());
        }
        let ops = random_ops(&mut rng, &[Fr::ZERO], 80, false);
        check(
            |e, s, op| match op {
                Op::Append(v) => {
                    e.append(v);
                    None
                }
                Op::ReadIndex(i) => Some(e.get(i)),
                _ => apply_eager_common(e, s, op),
            },
            eager,
            |start| note_hashes(height, start),
            &ops,
        );
    }
}

/// A transaction's tree work at the protocol's heights, over a tree of many leaves.
#[test]
fn full_height_trees_match_and_share_paths() {
    let mut rng = Rng(7);
    let (eager, keys) = public_data_start(40, 200, &mut rng);
    let ops: Vec<Op> = [
        Op::Read(keys[0]),
        Op::Read(keys[1]),
        Op::Write(keys[0], Fr::from_u64(5)),
        Op::Write(keys[210], Fr::from_u64(6)),
        Op::Read(keys[210]),
        Op::Root,
    ]
    .to_vec();
    let (_, permutations) = check(
        |e, s, op| apply_eager(e, s, op, public_data_leaf, false),
        eager,
        |start| public_data(40, start),
        &ops,
    );
    // Three first touches (two low leaves and the new leaf); the first walks all 40 levels.
    assert!(permutations.first_touch < 3 * 42, "{permutations:?}");
}

#[test]
fn a_wrong_sibling_is_rejected() {
    let mut rng = Rng(11);
    let (eager, keys) = public_data_start(8, 20, &mut rng);
    let start = eager.snapshot();
    let mut source = eager;
    let mut stream = Vec::new();
    public_data(8, start)
        .read_slot(&keys[0], &mut Recording { out: &mut stream, source: &mut source })
        .unwrap();
    // The last word is the top limb of the highest sibling.
    let last = stream.len() - 1;
    stream[last] ^= 1;
    let result = public_data(8, start).read_slot(&keys[0], &mut WitnessReplay::new(&stream));
    assert_eq!(result, Err(TreeError::WitnessMismatch(MerkleTreeId::PublicDataTree)));
}

#[test]
fn a_wrong_low_leaf_is_rejected() {
    let mut rng = Rng(13);
    let (eager, _) = public_data_start(8, 20, &mut rng);
    let start = eager.snapshot();
    // A key below every prefilled one: its low leaf is the second head leaf, key 1.
    let key = Fr::from_u64(2);
    let mut source = eager.clone();
    let mut stream = Vec::new();
    public_data(8, start)
        .read_slot(&key, &mut Recording { out: &mut stream, source: &mut source })
        .unwrap();
    assert_eq!(stream[0], 1);
    // Leaves of larger keys, with valid witnesses.
    for wrong in [2u64, 5] {
        let mut wrong_stream = alloc::vec![wrong];
        let mut leaf_source = eager.clone();
        let mut recording = Recording { out: &mut wrong_stream, source: &mut leaf_source };
        let leaf: PublicDataLeaf = recording.leaf(MerkleTreeId::PublicDataTree, wrong).unwrap();
        let mut siblings = [Fr::ZERO; 8];
        recording.siblings(MerkleTreeId::PublicDataTree, wrong, &mut siblings).unwrap();
        assert!(leaf.leaf.slot.gt(&key));
        let result = public_data(8, start).read_slot(&key, &mut WitnessReplay::new(&wrong_stream));
        assert_eq!(result, Err(TreeError::InvalidLowLeaf(MerkleTreeId::PublicDataTree)));
    }
    // Past the tree's leaves: empty, so not a low leaf.
    let result = public_data(8, start).read_slot(&key, &mut WitnessReplay::new(&[200]));
    assert_eq!(result, Err(TreeError::InvalidLowLeaf(MerkleTreeId::PublicDataTree)));
}

#[test]
fn indices_and_capacity_are_bounded() {
    let empty = AppendOnlyTreeSnapshot { root: NOTE_HASH.zeros[3], next_available_leaf_index: 0 };
    let mut tree = note_hashes(3, empty);
    let mut none = WitnessReplay::new(&[]);
    assert_eq!(
        tree.read(8, &mut none),
        Err(TreeError::IndexOutOfRange(MerkleTreeId::NoteHashTree))
    );
    for i in 0..8 {
        assert_eq!(tree.append(Fr::from_u64(i + 1), &mut none), Ok(i));
    }
    assert_eq!(
        tree.append(Fr::ONE, &mut none),
        Err(TreeError::TreeFull(MerkleTreeId::NoteHashTree))
    );
    assert_eq!(tree.pad(1), Err(TreeError::TreeFull(MerkleTreeId::NoteHashTree)));
    // The empty tree expanded with no witness at all.
    assert!(none.is_finished());
    let mut eager = EagerTree::<Fr>::new(MerkleTreeId::NoteHashTree, 3, NOTE_HASH);
    (1..=8).for_each(|v| {
        eager.append(Fr::from_u64(v));
    });
    assert_eq!(tree.root(), Ok(eager.root()));
}

/// A written leaf has one node, so reading it again cannot take a witness: a stale copy of it,
/// which would still hash to the last computed root, has no way in.
#[test]
fn a_written_leaf_is_read_from_its_node() {
    let mut rng = Rng(17);
    let (eager, keys) = public_data_start(8, 20, &mut rng);
    let start = eager.snapshot();
    let mut source = eager;
    let mut stream = Vec::new();
    let mut tree = public_data(8, start);
    tree.write_slot(
        &keys[0],
        &Fr::from_u64(99),
        &mut Recording { out: &mut stream, source: &mut source },
    )
    .unwrap();
    let mut none = WitnessReplay::new(&[]);
    assert_eq!(
        tree.read_slot(&keys[0], &mut none),
        Err(TreeError::WitnessMissing(MerkleTreeId::PublicDataTree))
    );
    // Only the low leaf's index is asked again; the leaf comes from its node.
    let index = source.low_leaf_index(MerkleTreeId::PublicDataTree, &keys[0], &tree.tree).unwrap();
    let mut replay = WitnessReplay::new(core::slice::from_ref(&index));
    assert_eq!(tree.read_slot(&keys[0], &mut replay), Ok(Fr::from_u64(99)));
    assert!(replay.is_finished());
}

#[test]
fn node_hashes_are_poseidon2_hashes_of_three() {
    let (a, b) = (Fr::from_u64(3), Fr::from_u64(4));
    assert_eq!(
        node_hash(MERKLE.separator, a, b),
        aztec_crypto::poseidon2::hash(&[MERKLE.separator, a, b])
    );
}

/// A genesis as bb's reference world state builds it: padding keys, then the prefill, one chain
/// ending at the tail sentinel; inserts after it match through a partial tree.
#[test]
fn the_genesis_links_padding_then_prefill_to_the_tail() {
    let prefill = [nullifier_leaf(Fr::from_u64(10)), nullifier_leaf(Fr::from_u64(20))];
    let eager = EagerTree::genesis(
        MerkleTreeId::NullifierTree,
        8,
        NULLIFIER,
        5,
        |i| nullifier_leaf(Fr::from_u64(i)),
        &prefill,
    );
    let links: Vec<(Fr, Fr, u64)> = (0..5)
        .map(|i| {
            let leaf = eager.get(i);
            (leaf.key(), leaf.next_key(), leaf.next_index())
        })
        .collect();
    let f = Fr::from_u64;
    assert_eq!(
        links,
        [
            (f(0), f(1), 1),
            (f(1), f(2), 2),
            (f(2), f(10), 3),
            (f(10), f(20), 4),
            (f(20), TAIL_NEXT_KEY, 0)
        ]
    );
    let ops = [Op::Write(f(15), Fr::ZERO), Op::Write(f(30), Fr::ZERO), Op::Read(f(25)), Op::Root];
    check(
        |e, s, op| apply_eager(e, s, op, |k, _| nullifier_leaf(k), true),
        eager,
        |start| nullifiers(8, start),
        &ops,
    );
}
