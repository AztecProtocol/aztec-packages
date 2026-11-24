//! The epoch's start state, read from a world state database.

use std::collections::BTreeMap;

use aztec_core::trees::{LeafPreimage, LoadedLeaves, TreeError, WitnessSource};
use aztec_core::types::{
    IndexedLeaf, MerkleTreeId, NullifierLeafValue as CoreNullifierValue,
    PublicDataLeafValue as CorePublicDataValue,
};
use aztec_crypto::{Fr, FrKey};
use aztec_epoch_builder::low_leaf::covers;
use aztec_epoch_builder::seed::StartState;

use crate::CallClock;
use crate::wsdb_wire::{Backend, Bin32, IpcError, WorldStateRevision, WsdbApi};

/// Why the world state database could not answer.
#[derive(Debug, thiserror::Error)]
pub enum WsdbError {
    /// The call failed: the connection, the encoding or the service's own error.
    #[error("wsdb {call}: {source}")]
    Call { call: &'static str, source: IpcError },
    /// The service answered something the start state cannot be.
    #[error("wsdb {call}: {reason}")]
    Malformed { call: &'static str, reason: String },
}

/// The trees the start state serves, in the order of [`MerkleTreeId`].
const TREES: [MerkleTreeId; 5] = [
    MerkleTreeId::NullifierTree,
    MerkleTreeId::NoteHashTree,
    MerkleTreeId::PublicDataTree,
    MerkleTreeId::L1ToL2MessageTree,
    MerkleTreeId::Archive,
];

/// What a tree was at the start block.
#[derive(Clone, Copy, Debug)]
struct TreeInfo {
    root: Fr,
    size: u64,
    depth: usize,
}

fn to_wire(value: &Fr) -> Bin32 {
    Bin32(value.to_be_bytes())
}

fn from_wire(call: &'static str, value: &Bin32) -> Result<Fr, WsdbError> {
    Fr::from_be_bytes_canonical(&value.0).ok_or_else(|| WsdbError::Malformed {
        call,
        reason: "a field element is not canonical".into(),
    })
}

/// The leaf that a position past the tree's size holds.
fn empty_leaf(tree: MerkleTreeId) -> LeafPreimage {
    match tree {
        MerkleTreeId::NullifierTree => LeafPreimage::Nullifier(IndexedLeaf::default()),
        MerkleTreeId::PublicDataTree => LeafPreimage::PublicData(IndexedLeaf::default()),
        _ => LeafPreimage::Value(Fr::ZERO),
    }
}

/// A backend that adds the time of its calls to a clock.
struct Timed<B> {
    inner: B,
    clock: CallClock,
}

impl<B: Backend> Backend for Timed<B> {
    fn call(&mut self, input: &[u8]) -> crate::wsdb_wire::Result<Vec<u8>> {
        let Timed { inner, clock } = self;
        clock.time(|| inner.call(input))
    }

    fn destroy(&mut self) -> crate::wsdb_wire::Result<()> {
        self.inner.destroy()
    }
}

/// The world state the epoch starts from, read from a world state database (wsdb) at one
/// committed block: `WorldStateRevision { forkId: 0, blockNumber: start_block,
/// includeUncommitted: false }`. It never writes to the database and never forks it.
///
/// - **Low leaves:** `FindLowLeaf` returns the leaf of the largest key not above the key, whether
///   or not the key is present, which is what the trees want.
/// - **Leaves:** the indexed trees' through `GetNullifierLeafPreimage` and
///   `GetPublicDataLeafPreimage`, the others' through `GetLeafValue`. The database fails for a
///   position past the tree's size, so this source answers those itself with the empty leaf, from
///   the sizes it read when it was made.
/// - **Sibling paths:** `GetSiblingPath` gives all the tree's levels, leaf level first, also for
///   the next free position. The whole path is cached and any prefix of it served.
///
/// Every answer is cached for the life of the source, so a replay of blocks after a rollback asks
/// the database nothing, and gives the same answers, whatever the database does meanwhile. A call
/// that fails makes the [`TreeError`] the trees see (`WitnessMissing`); the reason is kept for
/// [`take_error`](WsdbStartState::take_error).
pub struct WsdbStartState<B: Backend> {
    api: WsdbApi<Timed<B>>,
    clock: CallClock,
    revision: WorldStateRevision,
    start_block: u32,
    info: BTreeMap<MerkleTreeId, TreeInfo>,
    low_leaves: BTreeMap<(MerkleTreeId, FrKey), u64>,
    leaves: BTreeMap<(MerkleTreeId, u64), LeafPreimage>,
    paths: BTreeMap<(MerkleTreeId, u64), Vec<Fr>>,
    error: Option<WsdbError>,
    calls: u64,
}

#[cfg(feature = "ipc-runtime")]
impl WsdbStartState<ipc_runtime::IpcClient> {
    /// Connects to the database listening on the socket at `path` and reads the state at the end
    /// of block `start_block`: the block before the epoch's first.
    pub fn connect(path: &str, start_block: u32) -> Result<Self, WsdbError> {
        let backend = ipc_runtime::IpcClient::from_path(path).map_err(|e| WsdbError::Call {
            call: "connect",
            source: IpcError::Connection(e.to_string()),
        })?;
        WsdbStartState::new(backend, start_block)
    }
}

impl<B: Backend> WsdbStartState<B> {
    /// A start state over `backend`, at the end of block `start_block`.
    pub fn new(backend: B, start_block: u32) -> Result<Self, WsdbError> {
        let clock = CallClock::default();
        let mut start = WsdbStartState {
            api: WsdbApi::new(Timed { inner: backend, clock: clock.clone() }),
            clock,
            revision: WorldStateRevision {
                fork_id: 0,
                block_number: start_block,
                include_uncommitted: false,
            },
            start_block,
            info: BTreeMap::new(),
            low_leaves: BTreeMap::new(),
            leaves: BTreeMap::new(),
            paths: BTreeMap::new(),
            error: None,
            calls: 0,
        };
        for tree in TREES {
            start.calls += 1;
            let reply = start
                .api
                .get_tree_info(tree as u32, start.revision.clone())
                .map_err(|source| WsdbError::Call { call: "GetTreeInfo", source })?;
            let root = from_wire("GetTreeInfo", &reply.root)?;
            start
                .info
                .insert(tree, TreeInfo { root, size: reply.size, depth: reply.depth as usize });
        }
        Ok(start)
    }

    /// The block whose end state this is.
    pub fn start_block(&self) -> u32 {
        self.start_block
    }

    /// The root of `tree` at the start block.
    pub fn root(&self, tree: MerkleTreeId) -> Fr {
        self.info[&tree].root
    }

    /// The number of leaves of `tree` at the start block, empty ones that were padded in included.
    pub fn size(&self, tree: MerkleTreeId) -> u64 {
        self.info[&tree].size
    }

    /// The calls made to the database so far, the ones that opened this source included.
    pub fn calls(&self) -> u64 {
        self.calls
    }

    /// The time the calls so far took, in microseconds.
    pub fn micros(&self) -> u64 {
        self.clock.micros()
    }

    /// The reason of the last failed call, if any since the last time.
    pub fn take_error(&mut self) -> Option<WsdbError> {
        self.error.take()
    }

    fn fail(&mut self, tree: MerkleTreeId, error: WsdbError) -> TreeError {
        self.error = Some(error);
        TreeError::WitnessMissing(tree)
    }

    fn fetch_low_leaf(&mut self, tree: MerkleTreeId, key: &Fr) -> Result<u64, WsdbError> {
        if !matches!(tree, MerkleTreeId::NullifierTree | MerkleTreeId::PublicDataTree) {
            return Err(WsdbError::Malformed {
                call: "FindLowLeaf",
                reason: format!("{tree:?} is not an indexed tree"),
            });
        }
        self.calls += 1;
        let reply = self
            .api
            .find_low_leaf(tree as u32, self.revision.clone(), to_wire(key))
            .map_err(|source| WsdbError::Call { call: "FindLowLeaf", source })?;
        if reply.index >= self.info[&tree].size {
            return Err(WsdbError::Malformed {
                call: "FindLowLeaf",
                reason: format!(
                    "index {} is past the tree's {} leaves",
                    reply.index, self.info[&tree].size
                ),
            });
        }
        Ok(reply.index)
    }

    fn fetch_leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, WsdbError> {
        if index >= self.info[&tree].size {
            return Ok(empty_leaf(tree));
        }
        self.calls += 1;
        let revision = self.revision.clone();
        let missing = |call| WsdbError::Malformed {
            call,
            reason: format!(
                "no leaf {index} of {tree:?}, which has {} leaves",
                self.info[&tree].size
            ),
        };
        match tree {
            MerkleTreeId::NullifierTree => {
                let call = "GetNullifierLeafPreimage";
                let reply = self
                    .api
                    .get_nullifier_leaf_preimage(revision, index)
                    .map_err(|source| WsdbError::Call { call, source })?;
                let p = reply.preimage.ok_or_else(|| missing(call))?;
                Ok(LeafPreimage::Nullifier(IndexedLeaf {
                    leaf: CoreNullifierValue { nullifier: from_wire(call, &p.leaf.nullifier)? },
                    next_index: p.next_index,
                    next_key: from_wire(call, &p.next_key)?,
                }))
            }
            MerkleTreeId::PublicDataTree => {
                let call = "GetPublicDataLeafPreimage";
                let reply = self
                    .api
                    .get_public_data_leaf_preimage(revision, index)
                    .map_err(|source| WsdbError::Call { call, source })?;
                let p = reply.preimage.ok_or_else(|| missing(call))?;
                Ok(LeafPreimage::PublicData(IndexedLeaf {
                    leaf: CorePublicDataValue {
                        slot: from_wire(call, &p.leaf.slot)?,
                        value: from_wire(call, &p.leaf.value)?,
                    },
                    next_index: p.next_index,
                    next_key: from_wire(call, &p.next_key)?,
                }))
            }
            _ => {
                let call = "GetLeafValue";
                let reply = self
                    .api
                    .get_leaf_value(tree as u32, revision, index)
                    .map_err(|source| WsdbError::Call { call, source })?;
                let value = reply.value.ok_or_else(|| missing(call))?;
                Ok(LeafPreimage::Value(from_wire(call, &value)?))
            }
        }
    }

    fn fetch_path(&mut self, tree: MerkleTreeId, index: u64) -> Result<Vec<Fr>, WsdbError> {
        self.calls += 1;
        let call = "GetSiblingPath";
        let reply = self
            .api
            .get_sibling_path(tree as u32, self.revision.clone(), index)
            .map_err(|source| WsdbError::Call { call, source })?;
        let depth = self.info[&tree].depth;
        if reply.path.len() != depth {
            return Err(WsdbError::Malformed {
                call,
                reason: format!("{} siblings for a tree of depth {depth}", reply.path.len()),
            });
        }
        reply.path.iter().map(|sibling| from_wire(call, sibling)).collect()
    }
}

impl<B: Backend> WitnessSource for WsdbStartState<B> {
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
        if let Some(index) = self.low_leaves.get(&(tree, key.key())) {
            return Ok(*index);
        }
        match self.fetch_low_leaf(tree, key) {
            Ok(index) => {
                self.low_leaves.insert((tree, key.key()), index);
                Ok(index)
            }
            Err(e) => Err(self.fail(tree, e)),
        }
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        if let Some(leaf) = self.leaves.get(&(tree, index)) {
            return Ok(*leaf);
        }
        match self.fetch_leaf(tree, index) {
            Ok(leaf) => {
                self.leaves.insert((tree, index), leaf);
                Ok(leaf)
            }
            Err(e) => Err(self.fail(tree, e)),
        }
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        if !self.paths.contains_key(&(tree, index)) {
            match self.fetch_path(tree, index) {
                Ok(path) => {
                    self.paths.insert((tree, index), path);
                }
                Err(e) => return Err(self.fail(tree, e)),
            }
        }
        let path = &self.paths[&(tree, index)];
        if out.len() > path.len() {
            return Err(TreeError::WitnessMissing(tree));
        }
        out.copy_from_slice(&path[..out.len()]);
        Ok(())
    }
}

impl<B: Backend> StartState for WsdbStartState<B> {}
