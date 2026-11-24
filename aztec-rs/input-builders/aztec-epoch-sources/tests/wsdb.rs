//! The start state against a real world state database: blocks synced into wsdb-ref (and into
//! aztec-wsdb, when its binary is there), then the next blocks' operations applied to the epoch's
//! trees over [`WsdbStartState`] at a historical revision. The trees' roots must be the
//! database's.
//!
//! The database is a child process on a socket in a temporary directory, killed when the test
//! ends. A test skips, with a note, when its binary is not built.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use aztec_core::constants::{
    ARCHIVE_HEIGHT, DOM_SEP__BLOCK_HEADER_HASH, L1_TO_L2_MSG_TREE_HEIGHT, NOTE_HASH_TREE_HEIGHT,
    NULLIFIER_TREE_HEIGHT, PUBLIC_DATA_TREE_HEIGHT,
};
use aztec_core::trees::{
    LeafPreimage, MERKLE, Recording, TreeError, WitnessSource, WorldTrees, node_hash,
};
use aztec_core::types::{AppendOnlyTreeSnapshot, MerkleTreeId, TreeSnapshots};
use aztec_crypto::Fr;
use aztec_epoch_builder::seed::{Hinting, SeededStart, StartState};
use aztec_epoch_sources::WsdbStartState;
use aztec_epoch_sources::wsdb_wire::{
    Bin32, NullifierLeafValue, PublicDataLeafValue, TreeHeight, TreePrefill, TreeStateReference,
    WorldStateRevision, WsdbApi,
};
use ipc_runtime::IpcClient;

const BLOCKS: u32 = 6;

fn bin(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../barretenberg/cpp/build/bin").join(name)
}

fn wire(value: Fr) -> Bin32 {
    Bin32(value.to_be_bytes())
}

/// A database process on a socket, killed and cleaned up when dropped.
struct Server {
    child: Child,
    dir: PathBuf,
    socket: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Reference,
    Lmdb,
}

fn heights() -> Vec<(u32, u32)> {
    vec![
        (0, NULLIFIER_TREE_HEIGHT),
        (1, NOTE_HASH_TREE_HEIGHT),
        (2, PUBLIC_DATA_TREE_HEIGHT),
        (3, L1_TO_L2_MSG_TREE_HEIGHT),
        (4, ARCHIVE_HEIGHT),
    ]
}

fn header_generator_point() -> u32 {
    DOM_SEP__BLOCK_HEADER_HASH.low_u64() as u32
}

fn spawn(kind: Kind, name: &str) -> Option<Server> {
    let binary = match kind {
        Kind::Reference => bin("wsdb-ref"),
        Kind::Lmdb => Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../native-packages/wsdb/cpp/build/bin/aztec-wsdb"),
    };
    if !binary.exists() {
        eprintln!("{} is not built: skipping this test", binary.display());
        return None;
    }
    let dir =
        std::env::temp_dir().join(format!("aztec-epoch-sources-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("creates the scratch directory");
    let socket = dir.join("wsdb.sock").to_string_lossy().into_owned();
    let mut command = Command::new(&binary);
    command.args(["msgpack", "run", "-i", &socket]);
    if kind == Kind::Lmdb {
        let heights: Vec<String> = heights().iter().map(|(t, h)| format!("{t}:{h}")).collect();
        command
            .arg("-d")
            .arg(dir.join("data"))
            .args(["--tree-heights", &format!("{{{}}}", heights.join(","))])
            .args(["--tree-prefill", "{0:128,2:128}"])
            .args(["--initial-header-generator-point", &header_generator_point().to_string()]);
    }
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawns the database");
    Some(Server { child, dir, socket })
}

fn client(server: &mut Server) -> IpcClient {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = server.child.try_wait().expect("polls the database") {
            panic!("the database exited at startup: {status}");
        }
        match IpcClient::from_path(&server.socket) {
            Ok(client) => return client,
            Err(e) if Instant::now() > deadline => panic!("cannot connect to the database: {e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn init(api: &mut WsdbApi<IpcClient>) {
    api.init(
        heights().into_iter().map(|(tree_id, height)| TreeHeight { tree_id, height }).collect(),
        vec![TreePrefill { tree_id: 0, size: 128 }, TreePrefill { tree_id: 2, size: 128 }],
        vec![],
        vec![],
        0,
        header_generator_point(),
    )
    .expect("initializes the reference genesis");
}

/// What a block does to the world state.
struct Ops {
    note_hashes: Vec<Fr>,
    messages: Vec<Fr>,
    nullifiers: Vec<Fr>,
    writes: Vec<(Fr, Fr)>,
}

fn ops(block: u32) -> Ops {
    let b = u64::from(block);
    let n = |i: u64| Fr::from_u64(((b * 7919 + i * 104_729 + 13) * 15_485_863) % 1_000_000_007 + 1);
    Ops {
        note_hashes: (0..3 + b).map(|i| Fr::from_u64(10_000 * b + i + 1)).collect(),
        messages: (0..(b % 2) * 2).map(|i| Fr::from_u64(20_000 * b + i + 1)).collect(),
        nullifiers: (0..4).map(n).collect(),
        writes: vec![
            (Fr::from_u64(1000 + b % 3), Fr::from_u64(77 + b)),
            (Fr::from_u64(1000 + (b + 1) % 3), Fr::from_u64(177 + b)),
            (Fr::from_u64(5000 + 10 * b), Fr::from_u64(5 + b)),
        ],
    }
}

fn header_hash(block: u32) -> Fr {
    Fr::from_u64(900_000 + u64::from(block))
}

fn trees_of(start: &WsdbStartState<IpcClient>) -> WorldTrees {
    let snapshot = |tree| AppendOnlyTreeSnapshot {
        root: start.root(tree),
        next_available_leaf_index: start.size(tree),
    };
    WorldTrees::new(&TreeSnapshots {
        l1_to_l2_message_tree: snapshot(MerkleTreeId::L1ToL2MessageTree),
        note_hash_tree: snapshot(MerkleTreeId::NoteHashTree),
        nullifier_tree: snapshot(MerkleTreeId::NullifierTree),
        public_data_tree: snapshot(MerkleTreeId::PublicDataTree),
    })
}

/// Applies a block's operations to `trees`, with `source` answering what the trees don't hold.
fn apply<S: WitnessSource>(
    trees: &mut WorldTrees,
    source: S,
    block: u32,
) -> Result<TreeSnapshots, TreeError> {
    let ops = ops(block);
    let mut out = Vec::new();
    let mut w = Recording { out: &mut out, source };
    for nullifier in &ops.nullifiers {
        assert!(trees.nullifier.insert_nullifier(nullifier, &mut w)?);
    }
    for hash in &ops.note_hashes {
        trees.note_hash.append(*hash, &mut w)?;
    }
    for message in &ops.messages {
        trees.l1_to_l2.append(*message, &mut w)?;
    }
    for (slot, value) in &ops.writes {
        trees.public_data.write_slot(slot, value, &mut w)?;
    }
    trees.snapshots()
}

fn state_reference(snapshots: &TreeSnapshots) -> Vec<TreeStateReference> {
    let entry = |tree_id: MerkleTreeId, s: &AppendOnlyTreeSnapshot| TreeStateReference {
        tree_id: tree_id as u32,
        root: wire(s.root),
        size: s.next_available_leaf_index,
    };
    vec![
        entry(MerkleTreeId::NullifierTree, &snapshots.nullifier_tree),
        entry(MerkleTreeId::NoteHashTree, &snapshots.note_hash_tree),
        entry(MerkleTreeId::PublicDataTree, &snapshots.public_data_tree),
        entry(MerkleTreeId::L1ToL2MessageTree, &snapshots.l1_to_l2_message_tree),
    ]
}

/// Syncs block `block` into the database, whose roots the epoch's trees compute over the block
/// before it.
fn sync(server: &mut Server, admin: &mut WsdbApi<IpcClient>, block: u32) {
    let mut start = WsdbStartState::new(client(server), block - 1).expect("opens the start state");
    let mut trees = trees_of(&start);
    let after = apply(&mut trees, &mut start, block).expect("applies the block");
    let ops = ops(block);
    admin
        .sync_block(
            block,
            state_reference(&after),
            wire(header_hash(block)),
            ops.note_hashes.iter().copied().map(wire).collect(),
            ops.messages.iter().copied().map(wire).collect(),
            ops.nullifiers.iter().map(|n| NullifierLeafValue { nullifier: wire(*n) }).collect(),
            ops.writes
                .iter()
                .map(|(slot, value)| PublicDataLeafValue { slot: wire(*slot), value: wire(*value) })
                .collect(),
            None,
            None,
        )
        .unwrap_or_else(|e| panic!("the database rejects block {block}: {e}"));
}

fn database_snapshots(admin: &mut WsdbApi<IpcClient>, block: u32) -> TreeSnapshots {
    let revision =
        WorldStateRevision { fork_id: 0, block_number: block, include_uncommitted: false };
    let mut get = |tree: MerkleTreeId| {
        let info = admin.get_tree_info(tree as u32, revision.clone()).expect("tree info");
        AppendOnlyTreeSnapshot {
            root: Fr::from_be_bytes_canonical(&info.root.0).expect("a canonical root"),
            next_available_leaf_index: info.size,
        }
    };
    TreeSnapshots {
        l1_to_l2_message_tree: get(MerkleTreeId::L1ToL2MessageTree),
        note_hash_tree: get(MerkleTreeId::NoteHashTree),
        nullifier_tree: get(MerkleTreeId::NullifierTree),
        public_data_tree: get(MerkleTreeId::PublicDataTree),
    }
}

/// The root that leaf `leaf` at `index` and its `siblings` (leaf level first) make.
fn root_of(mut node: Fr, mut index: u64, siblings: &[Fr]) -> Fr {
    for sibling in siblings {
        node = if index & 1 == 0 {
            node_hash(MERKLE.separator, node, *sibling)
        } else {
            node_hash(MERKLE.separator, *sibling, node)
        };
        index >>= 1;
    }
    node
}

fn scenario(kind: Kind, name: &str) {
    let Some(mut server) = spawn(kind, name) else { return };
    let mut admin = WsdbApi::new(client(&mut server));
    if kind == Kind::Reference {
        init(&mut admin);
    }
    for block in 1..=BLOCKS {
        sync(&mut server, &mut admin, block);
    }

    // The epoch of blocks 3..=5 starts from the end of block 2, which the database holds as
    // history under three later blocks.
    let first = 3;
    let last = 5;
    let mut start = WsdbStartState::new(client(&mut server), first - 1).expect("opens");
    assert_eq!(start.start_block(), first - 1);
    assert_eq!(
        database_snapshots(&mut admin, first - 1).nullifier_tree,
        AppendOnlyTreeSnapshot {
            root: start.root(MerkleTreeId::NullifierTree),
            next_available_leaf_index: start.size(MerkleTreeId::NullifierTree),
        }
    );

    let mut trees = trees_of(&start);
    let mut hinting = Hinting::new(&mut start);
    let mut roots = Vec::new();
    for block in first..=last {
        let ours = apply(&mut trees, &mut hinting, block).expect("applies the block");
        assert_eq!(ours, database_snapshots(&mut admin, block), "block {block} on {kind:?}");
        roots.push(ours);
    }
    let seed = hinting.seed();
    drop(hinting);
    let calls = start.calls();

    // A replay from the same start state is answered from its cache.
    let mut replay = trees_of(&start);
    for (block, expected) in (first..=last).zip(&roots) {
        assert_eq!(&apply(&mut replay, &mut start, block).unwrap(), expected);
    }
    assert_eq!(start.calls(), calls, "the replay asked the database");

    // The recorded seed replays the same blocks without the database.
    let mut seeded = SeededStart::new(&seed);
    let mut replay = trees_of(&start);
    for (block, expected) in (first..=last).zip(&roots) {
        assert_eq!(&apply(&mut replay, &mut seeded, block).unwrap(), expected);
    }

    // Leaves and paths at the start block: a note hash's path and the archive's lead to the
    // roots, leaf level first; a position past the size is the empty leaf, and its path leads to
    // the root too.
    let note_tree = MerkleTreeId::NoteHashTree;
    let note_leaf = match start.leaf(note_tree, 1).unwrap() {
        LeafPreimage::Value(v) => v,
        other => panic!("a note hash leaf is {other:?}"),
    };
    assert_eq!(note_leaf, Fr::from_u64(10_000 + 2));
    let mut path = vec![Fr::ZERO; NOTE_HASH_TREE_HEIGHT as usize];
    start.siblings(note_tree, 1, &mut path).unwrap();
    assert_eq!(root_of(note_leaf, 1, &path), start.root(note_tree));
    let next = start.size(note_tree);
    assert_eq!(start.leaf(note_tree, next).unwrap(), LeafPreimage::Value(Fr::ZERO));
    start.siblings(note_tree, next, &mut path).unwrap();
    assert_eq!(root_of(Fr::ZERO, next, &path), start.root(note_tree));

    let archive = MerkleTreeId::Archive;
    assert_eq!(start.size(archive), u64::from(first));
    let hash = match start.leaf(archive, 2).unwrap() {
        LeafPreimage::Value(v) => v,
        other => panic!("an archive leaf is {other:?}"),
    };
    assert_eq!(hash, header_hash(2));
    let mut path = vec![Fr::ZERO; ARCHIVE_HEIGHT as usize];
    start.siblings(archive, 2, &mut path).unwrap();
    assert_eq!(root_of(hash, 2, &path), start.root(archive));
    let mut short = [Fr::ZERO; 3];
    start.siblings(archive, 2, &mut short).unwrap();
    assert_eq!(short, path[..3]);

    // The low leaf of a key present in the start state is its own leaf, and of one that is not,
    // its predecessor's, in both indexed trees.
    let slot = Fr::from_u64(1002);
    let index = start.low_leaf_index(MerkleTreeId::PublicDataTree, &slot, &NoLoaded).unwrap();
    match start.leaf(MerkleTreeId::PublicDataTree, index).unwrap() {
        LeafPreimage::PublicData(leaf) => {
            assert_eq!(leaf.leaf.slot, slot);
            assert_eq!(leaf.leaf.value, Fr::from_u64(77 + 2));
        }
        other => panic!("a public data leaf is {other:?}"),
    }
    assert_eq!(
        start.public_data_value(&slot).unwrap(),
        Fr::from_u64(77 + 2),
        "{kind:?} public data value"
    );
    assert_eq!(start.public_data_value(&Fr::from_u64(424_242)).unwrap(), Fr::ZERO);
    let absent = Fr::from_u64(1_000_000_005);
    let index = start.low_leaf_index(MerkleTreeId::NullifierTree, &absent, &NoLoaded).unwrap();
    match start.leaf(MerkleTreeId::NullifierTree, index).unwrap() {
        LeafPreimage::Nullifier(leaf) => {
            assert!(leaf.leaf.nullifier.key() <= absent.key());
            assert!(leaf.next_key.key() > absent.key() || leaf.next_key == Fr::ZERO);
        }
        other => panic!("a nullifier leaf is {other:?}"),
    }
    assert!(start.take_error().is_none());

    // A block the database does not have is an error, with the reason kept.
    let missing = WsdbStartState::new(client(&mut server), BLOCKS + 10);
    assert!(missing.is_err(), "a revision past the tip opens");
}

struct NoLoaded;

impl aztec_core::trees::LoadedLeaves for NoLoaded {
    fn loaded_low_leaf(&self, _: &Fr) -> Option<(u64, LeafPreimage)> {
        None
    }
}

#[test]
fn trees_over_wsdb_ref_match_its_roots() {
    scenario(Kind::Reference, "ref");
}

#[test]
fn trees_over_aztec_wsdb_match_its_roots() {
    scenario(Kind::Lmdb, "lmdb");
}
