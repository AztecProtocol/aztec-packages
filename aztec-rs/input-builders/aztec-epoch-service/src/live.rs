//! The sources an epoch is started with: the node's world state database and contract database, or
//! a seed file, and the handles the service keeps on them for the reasons their errors lose and
//! for the seed a live epoch records.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use aztec_core::trees::{LeafPreimage, LoadedLeaves, TreeError, WitnessSource};
use aztec_core::types::{
    AztecAddress, ContractClassId, ContractInstance, MerkleTreeId, PublishedContractClass,
};
use aztec_crypto::Fr;
use aztec_epoch::header::BlockHeader;
use aztec_epoch::input::Hints;
use aztec_epoch_builder::builder::Sources;
use aztec_epoch_builder::seed::{
    ContractBase, Hinting, HintingContracts, Seed, SourceError, StartState,
};
use aztec_epoch_sources::cdb_wire::Backend as CdbBackend;
use aztec_epoch_sources::wsdb_wire::Backend as WsdbBackend;
use aztec_epoch_sources::{CdbContractBase, WsdbStartState};
use ipc_runtime::IpcClient;

use crate::wire;

/// A source the builder owns and the service keeps a handle to.
pub struct Shared<T>(Arc<Mutex<T>>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Shared(self.0.clone())
    }
}

impl<T> Shared<T> {
    pub fn new(value: T) -> Shared<T> {
        Shared(Arc::new(Mutex::new(value)))
    }

    fn lock(&self) -> MutexGuard<'_, T> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `f` on the source.
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.lock())
    }
}

impl<T: WitnessSource> WitnessSource for Shared<T> {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        self.lock().low_leaf_index(tree, key, loaded)
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        self.lock().leaf(tree, index)
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        self.lock().siblings(tree, index, out)
    }
}

impl<T: StartState> StartState for Shared<T> {
    fn public_data_value(&mut self, slot: &Fr) -> Result<Fr, TreeError> {
        self.lock().public_data_value(slot)
    }
}

impl<T: ContractBase> ContractBase for Shared<T> {
    fn instance(
        &mut self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, SourceError> {
        self.lock().instance(address)
    }

    fn class(
        &mut self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, SourceError> {
        self.lock().class(class_id)
    }
}

/// The live start state, recording its answers into a seed or not.
pub enum LiveStart<B: WsdbBackend> {
    Plain(WsdbStartState<B>),
    Recording(Hinting<WsdbStartState<B>>),
}

impl<B: WsdbBackend> LiveStart<B> {
    fn wsdb(&mut self) -> &mut WsdbStartState<B> {
        match self {
            LiveStart::Plain(wsdb) => wsdb,
            LiveStart::Recording(hinting) => hinting.inner_mut(),
        }
    }
}

impl<B: WsdbBackend> WitnessSource for LiveStart<B> {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        key: &Fr,
        loaded: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        match self {
            LiveStart::Plain(s) => s.low_leaf_index(tree, key, loaded),
            LiveStart::Recording(s) => s.low_leaf_index(tree, key, loaded),
        }
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        match self {
            LiveStart::Plain(s) => s.leaf(tree, index),
            LiveStart::Recording(s) => s.leaf(tree, index),
        }
    }

    fn siblings(
        &mut self,
        tree: MerkleTreeId,
        index: u64,
        out: &mut [Fr],
    ) -> Result<(), TreeError> {
        match self {
            LiveStart::Plain(s) => s.siblings(tree, index, out),
            LiveStart::Recording(s) => s.siblings(tree, index, out),
        }
    }
}

impl<B: WsdbBackend> StartState for LiveStart<B> {
    fn public_data_value(&mut self, slot: &Fr) -> Result<Fr, TreeError> {
        match self {
            LiveStart::Plain(s) => s.public_data_value(slot),
            LiveStart::Recording(s) => s.public_data_value(slot),
        }
    }
}

/// The live contract base, recording its answers into a seed or not.
pub enum LiveBase<C: CdbBackend> {
    Plain(CdbContractBase<C>),
    Recording(HintingContracts<CdbContractBase<C>>),
}

impl<C: CdbBackend> LiveBase<C> {
    fn cdb(&mut self) -> &mut CdbContractBase<C> {
        match self {
            LiveBase::Plain(cdb) => cdb,
            LiveBase::Recording(hinting) => hinting.inner_mut(),
        }
    }
}

impl<C: CdbBackend> ContractBase for LiveBase<C> {
    fn instance(
        &mut self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, SourceError> {
        match self {
            LiveBase::Plain(s) => s.instance(address),
            LiveBase::Recording(s) => s.instance(address),
        }
    }

    fn class(
        &mut self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, SourceError> {
        match self {
            LiveBase::Plain(s) => s.class(class_id),
            LiveBase::Recording(s) => s.class(class_id),
        }
    }
}

/// What the service keeps of an epoch's live sources, the builder owning the sources themselves.
pub struct Handles<B: WsdbBackend = IpcClient, C: CdbBackend = IpcClient> {
    start: Option<Shared<LiveStart<B>>>,
    base: Option<Shared<LiveBase<C>>>,
    start_block: u32,
}

impl<B: WsdbBackend, C: CdbBackend> Default for Handles<B, C> {
    fn default() -> Self {
        Handles { start: None, base: None, start_block: 0 }
    }
}

impl<B: WsdbBackend, C: CdbBackend> Handles<B, C> {
    /// The calls made to wsdb and cdb so far, for a live epoch.
    pub fn calls(&self) -> (Option<u64>, Option<u64>) {
        (
            self.start.as_ref().map(|s| s.with(|s| s.wsdb().calls())),
            self.base.as_ref().map(|b| b.with(|b| b.cdb().calls())),
        )
    }

    /// The time the calls to wsdb and cdb took so far, in microseconds, for a live epoch.
    pub fn micros(&self) -> (Option<u64>, Option<u64>) {
        (
            self.start.as_ref().map(|s| s.with(|s| s.wsdb().micros())),
            self.base.as_ref().map(|b| b.with(|b| b.cdb().micros())),
        )
    }

    /// What the live sources know about why a request failed, which the builder's own error
    /// loses: wsdb's reason for a failed read, and the contracts cdb was asked for and did not
    /// have. `None` when there is nothing to add.
    pub fn diagnostics(&self) -> Option<String> {
        let mut notes = Vec::new();
        if let Some(error) = self.start.as_ref().and_then(|s| s.with(|s| s.wsdb().take_error())) {
            notes.push(format!(
                "the world state database failed a read of the start block {}: {error}. If it \
                 says the block's history is unavailable, wsdb has pruned the history of the \
                 epoch's start block, which the caller must keep while the epoch is open; the \
                 epoch must restart",
                self.start_block
            ));
        }
        if let Some(base) = &self.base {
            let (instances, classes) =
                base.with(|b| (b.cdb().missing_instances(), b.cdb().missing_classes()));
            if !instances.is_empty() {
                notes.push(format!(
                    "the contract database was asked for these contract instances and does not \
                     have them (a node archiver that lags the epoch's blocks is the usual \
                     cause; the answer is kept for the epoch's life, so retrying means \
                     aborting and starting the epoch again): {}",
                    instances.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>().join(", ")
                ));
            }
            if !classes.is_empty() {
                notes.push(format!(
                    "the contract database was asked for these contract classes and does not \
                     have them: {}",
                    classes.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>().join(", ")
                ));
            }
        }
        (!notes.is_empty()).then(|| notes.join("; "))
    }

    /// The seed of what a recording live epoch was asked, `None` for any other epoch.
    pub fn seed(&self) -> Option<Seed> {
        let start = self.start.as_ref()?;
        let base = self.base.as_ref()?;
        let start = start.with(|s| match s {
            LiveStart::Recording(hinting) => Some(hinting.seed()),
            LiveStart::Plain(_) => None,
        })?;
        let contracts = base.with(|b| match b {
            LiveBase::Recording(hinting) => Some(hinting.seed()),
            LiveBase::Plain(_) => None,
        })?;
        Some(Seed { start, contracts })
    }
}

/// The builder's sources over a live start state and contract base, and the handles on them,
/// recording their answers into a seed if `record`.
pub fn live<B: WsdbBackend + 'static, C: CdbBackend + 'static>(
    state: WsdbStartState<B>,
    base: CdbContractBase<C>,
    record: bool,
) -> (Sources, Handles<B, C>) {
    let start_block = state.start_block();
    let (state, base) = if record {
        (
            LiveStart::Recording(Hinting::new(state)),
            LiveBase::Recording(HintingContracts::new(base)),
        )
    } else {
        (LiveStart::Plain(state), LiveBase::Plain(base))
    };
    let (state, base) = (Shared::new(state), Shared::new(base));
    let handles = Handles { start: Some(state.clone()), base: Some(base.clone()), start_block };
    (Sources { start: Box::new(state), base: Box::new(base) }, handles)
}

/// The builder's sources for the request's `sources`, with the service's handles on them.
/// `previous` and `hints` are the previous block's header and the epoch's start hints, which a live
/// start state must be the state of. `record` makes a live epoch record its seed.
pub fn open(
    sources: &wire::Sources,
    previous: &BlockHeader,
    hints: &Hints,
    record: bool,
) -> Result<(Sources, Handles), String> {
    let given = (&sources.wsdb_socket, &sources.cdb_socket, sources.cdb_fork_id);
    match (given, &sources.seed_path) {
        ((Some(wsdb), Some(cdb), Some(fork)), None) => {
            let start_block = previous.global_variables.block_number;
            let state = WsdbStartState::connect(wsdb, start_block).map_err(|e| {
                format!(
                    "cannot read the world state at the epoch's start block {start_block} from \
                     wsdb at {wsdb}: {e}. The epoch needs the history of that block while it is \
                     open: it may be pruned (the default keeps 64 finalized checkpoints) or not \
                     synced yet"
                )
            })?;
            check_start_state(&state, previous, hints)?;
            let base = CdbContractBase::connect(cdb, fork)
                .map_err(|e| format!("cannot connect to cdb at {cdb}: {e}"))?;
            let (sources, handles) = live(state, base, record);
            Ok((sources, handles))
        }
        ((None, None, None), Some(path)) => {
            if record {
                return Err("recordSeedPath is for a live epoch; this one replays a seed".into());
            }
            let seed = Seed::read(Path::new(path))?;
            let (start, base) = seed.sources();
            Ok((Sources { start: Box::new(start), base: Box::new(base) }, Handles::default()))
        }
        _ => Err("sources: give either wsdbSocket, cdbSocket and cdbForkId, or seedPath".into()),
    }
}

/// Checks that wsdb's state at the start block is the previous block's: the four state trees'
/// roots and sizes against the header's state reference, and the archive's root against the
/// start hints'.
fn check_start_state<B: WsdbBackend>(
    state: &WsdbStartState<B>,
    previous: &BlockHeader,
    hints: &Hints,
) -> Result<(), String> {
    let n = previous.global_variables.block_number;
    let trees = [
        (
            MerkleTreeId::L1ToL2MessageTree,
            "l1ToL2MessageTree",
            previous.state.l1_to_l2_message_tree,
        ),
        (MerkleTreeId::NoteHashTree, "noteHashTree", previous.state.note_hash_tree),
        (MerkleTreeId::NullifierTree, "nullifierTree", previous.state.nullifier_tree),
        (MerkleTreeId::PublicDataTree, "publicDataTree", previous.state.public_data_tree),
    ];
    let mut differences = Vec::new();
    for (tree, name, expected) in trees {
        let (root, size) = (state.root(tree), state.size(tree));
        if root != expected.root || size != expected.next_available_leaf_index {
            differences.push(format!(
                "{name} is {root:?} with {size} leaves in wsdb, {:?} with {} in the header",
                expected.root, expected.next_available_leaf_index
            ));
        }
    }
    let archive = state.root(MerkleTreeId::Archive);
    if archive != hints.previous_archive_root {
        differences.push(format!(
            "the archive's root is {archive:?} in wsdb, {:?} in previousArchiveRoot",
            hints.previous_archive_root
        ));
    }
    if differences.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "wsdb's state at block {n} is not the previous block's (is the node on the same \
             chain?): {}",
            differences.join("; ")
        ))
    }
}
