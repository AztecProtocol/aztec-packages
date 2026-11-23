//! Loads an epoch fixture directory (`scripts/gen_epoch_fixture.sh`): what the routes share of an
//! input. Each route's crate adds its proof frames ([`Loaded::frames`]).
//!
//! The directory holds `fixture.json` (the epoch's constants, the hinted output fields, the header
//! of the block before the epoch, the checkpoints with their headers, blob fields and blocks and
//! transactions, and the witnesses of the world state the epoch starts from), for each transaction
//! its directory, and `blobs.json`: each checkpoint's blob commitments and KZG proof, which the
//! host makes (`aztec-rs epoch blobs`, crate `aztec-kzg`) from the transition this loader runs.
//! A transaction's directory holds `public_inputs`, what its tx base outputs (its kernel output),
//! `avm_inputs.bin` for a public one, and its proofs: `proof`, its tx base proof, for the
//! honk-epoch programs, and `chonk_proof`, its Chonk proof, for the chonk-epoch program. A
//! fixture of `gen_epoch_fixture.sh -c` has no tx base proofs. `vks/{private,public}` are the tx
//! base VKs its tx base proofs were made with, which are not part of the input: the honk-epoch
//! programs verify the proofs against their own.
//!
//! Each public transaction's simulation input is made here from its AVM inputs, by simulating it
//! natively to record its contract DB's answers. The trees' witness is recorded by running the
//! state transition natively ([`crate::state::run`]): for a public transaction from its AVM hints,
//! beside a DB that answers from them, and for the rest from the start state ([`SnapshotSource`]).
//! Each public transaction must end in the snapshots its AVM inputs recorded, each block's header
//! must be the node's, and each checkpoint's blob fields the node's.

use std::borrow::Cow;
use std::format;
use std::fs;
use std::path::{Path, PathBuf};
use std::string::{String, ToString};
use std::time::{Duration, Instant};
use std::vec::Vec;

use avm_guest::GuestInput;
use avm_simulator::BatchCache;
use avm_simulator::hinted_db::{HintedContractDb, HintedTrees};
use avm_simulator::simulate_fast_in_batch;
use aztec_core::crypto::advice::{Advisor, InPlace};
use aztec_core::trees::{
    Flavour, LeafPreimage, MERKLE, NULLIFIER, PUBLIC_DATA, Recording, WorldTrees,
};
use aztec_core::types::{AvmProvingInputs, MerkleTreeId, TxSimulationResult};
use aztec_crypto::Fr;
use serde_json::Value;

use crate::EpochError;
use crate::blob_data::locate;
use crate::header::{BLOCK_HEADER_LENGTH, BlockHeader};
use crate::input::{
    BlockFrame, BlockFrames, BlsPoint, CheckpointEnd, CheckpointFrames, Constants, EpochFrame,
    FORMAT_VERSION, Frame, Hints, Input, TxFrames,
};
use crate::kernel::{Kernel, TxKind};
use crate::snapshot::{SnapshotSource, StartTree, leaf_from_fields};
use crate::state::{self, Env, State, Transition, TxIn};
use crate::tie::parse_tx_hash;

/// How long the phases of making an input took, in the order they ran. A phase nested in another
/// ([`Timings::nested`]) is part of what its enclosing phase measured.
#[derive(Clone, Debug, Default)]
pub struct Timings {
    phases: Vec<Phase>,
}

#[derive(Clone, Debug)]
struct Phase {
    name: String,
    time: Duration,
    nested: bool,
}

impl Timings {
    /// Runs `f` and records how long it took as the phase `name`.
    pub fn time<T>(&mut self, name: &str, f: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = f();
        self.record(name, start.elapsed());
        result
    }

    /// Records the phase `name`, which took `time`.
    pub fn record(&mut self, name: &str, time: Duration) {
        self.phases.push(Phase { name: name.to_string(), time, nested: false });
    }

    /// Records `time` as part of the phase before it, which `name` says what of it it is.
    pub fn nested(&mut self, name: &str, time: Duration) {
        self.phases.push(Phase { name: name.to_string(), time, nested: true });
    }

    /// The sum of the phases that are not nested in another.
    pub fn total(&self) -> Duration {
        self.phases.iter().filter(|p| !p.nested).map(|p| p.time).sum()
    }

    /// A table of the phases, in milliseconds, with their total.
    pub fn table(&self) -> String {
        let width = self.phases.iter().map(|p| p.name.len() + 2 * usize::from(p.nested)).max();
        let width = width.unwrap_or(0).max("total".len());
        let mut out = String::new();
        for p in &self.phases {
            let name = if p.nested { format!("  {}", p.name) } else { p.name.clone() };
            out.push_str(&format!("{name:<width$}  {:>9.1} ms\n", p.time.as_secs_f64() * 1e3));
        }
        out.push_str(&format!(
            "{:<width$}  {:>9.1} ms\n",
            "total",
            self.total().as_secs_f64() * 1e3
        ));
        out
    }
}

/// A loaded fixture, without the transactions' proofs, with what recording its witness found.
pub struct Loaded {
    /// The input, but for the transactions' proof frames and the route's tail.
    pub input: Input,
    /// Each transaction's directory, in order.
    pub tx_dirs: Vec<PathBuf>,
    pub transition: Transition,
    /// The witness items of public transactions that their hints lacked, taken from the start
    /// state.
    pub fallbacks: u32,
    /// Where the computed blocks differ from the node's: their headers, the archive after them,
    /// and the checkpoints' blob fields.
    pub mismatches: Vec<String>,
    /// Whether the directory holds the blobs' commitments and proofs (`blobs.json`).
    pub has_blobs: bool,
}

impl Loaded {
    /// The kinds of the transactions, in order.
    pub fn kinds(&self) -> Vec<TxKind> {
        self.input.blocks().flat_map(|b| b.block.txs.iter().copied()).collect()
    }

    /// The input, with `txs` each transaction's proof frames and `tail` the route's frames after
    /// the transactions'.
    pub fn with_proofs(&self, txs: Vec<Vec<Frame>>, tail: Vec<Frame>) -> Result<Input, String> {
        if txs.len() != self.tx_dirs.len() {
            return Err(format!("{} transactions' proofs for {}", txs.len(), self.tx_dirs.len()));
        }
        let mut input = self.input.clone();
        let mut proofs = txs.into_iter();
        for block in input.checkpoints.iter_mut().flat_map(|c| c.blocks.iter_mut()) {
            for tx in &mut block.txs {
                tx.route = proofs.next().unwrap_or_default();
            }
        }
        input.tail = tail;
        Ok(input)
    }

    /// The frames of the input, with `txs` each transaction's proof frames and `tail` the route's
    /// frames after the transactions' ([`Loaded::with_proofs`]).
    pub fn frames(&self, txs: Vec<Vec<Frame>>, tail: Vec<Frame>) -> Result<Vec<Frame>, String> {
        self.with_proofs(txs, tail)?.to_frames().map_err(|e| format!("{e:?}"))
    }

    /// The files `names` of each transaction's directory, in order.
    pub fn tx_files(&self, names: &[&str]) -> Result<Vec<Vec<Vec<u8>>>, String> {
        let read = |path: PathBuf| fs::read(&path).map_err(|e| format!("{}: {e}", path.display()));
        self.tx_dirs
            .iter()
            .map(|dir| names.iter().map(|name| read(dir.join(name))).collect())
            .collect()
    }
}

/// The name of the file of each checkpoint's blob commitments and proof.
pub const BLOBS_FILE: &str = "blobs.json";

/// The fixture in `dir`, whose computed blocks must be the node's, with its blobs' commitments and
/// proofs.
pub fn load(dir: &Path) -> Result<Loaded, String> {
    load_timed(dir, &mut Timings::default())
}

/// [`load`], recording the phases of loading in `timings`.
pub fn load_timed(dir: &Path, timings: &mut Timings) -> Result<Loaded, String> {
    let loaded = load_with_report_timed(dir, timings)?;
    if !loaded.mismatches.is_empty() {
        return Err(loaded.mismatches.join("; "));
    }
    if !loaded.has_blobs {
        return Err(format!(
            "{}: no {BLOBS_FILE}; make it with `aztec-rs epoch blobs {}`",
            dir.display(),
            dir.display()
        ));
    }
    Ok(loaded)
}

/// The node's blob fields of each checkpoint of the fixture in `dir`.
pub fn node_blob_fields(dir: &Path) -> Result<Vec<Vec<Fr>>, String> {
    let fixture = read_json(&dir.join("fixture.json"))?;
    array(&fixture, "checkpoints")?.iter().map(|c| fields(&c["blobFields"])).collect()
}

/// The JSON file at `path`.
pub fn read_json(path: &Path) -> Result<Value, String> {
    let json = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&json).map_err(|e| format!("{}: {e}", path.display()))
}

/// Each checkpoint's blob commitments and proof.
type BlobHints = Vec<(Vec<BlsPoint>, BlsPoint)>;

/// Each checkpoint's commitments and proof from `blobs.json`, or none if there is no such file.
fn blob_hints(dir: &Path) -> Result<Option<BlobHints>, String> {
    let path = dir.join(BLOBS_FILE);
    if !path.exists() {
        return Ok(None);
    }
    let blobs = read_json(&path)?;
    let hints = array(&blobs, "checkpoints")?
        .iter()
        .map(|c| {
            let commitments =
                array(c, "commitments")?.iter().map(point).collect::<Result<_, _>>()?;
            Ok((commitments, point(&c["proof"])?))
        })
        .collect::<Result<_, String>>()?;
    Ok(Some(hints))
}

/// A point's affine coordinates, 48-byte big-endian hex strings each; not checked to be on the
/// curve.
fn point(v: &Value) -> Result<BlsPoint, String> {
    let coordinate = |key: &str| -> Result<[u64; 6], String> {
        let text = v[key].as_str().ok_or_else(|| format!("no coordinate `{key}`"))?;
        let bytes: [u8; 48] = hex_bytes(text)?
            .try_into()
            .map_err(|_| format!("a coordinate of other than 48 bytes: {text}"))?;
        let mut limbs = [0u64; 6];
        for (limb, chunk) in limbs.iter_mut().rev().zip(bytes.chunks_exact(8)) {
            *limb = u64::from_be_bytes(chunk.try_into().unwrap_or_default());
        }
        Ok(limbs)
    };
    Ok(BlsPoint { x: coordinate("x")?, y: coordinate("y")? })
}

/// The bytes of a hexadecimal string.
pub fn hex_bytes(text: &str) -> Result<Vec<u8>, String> {
    let digits = text.trim_start_matches("0x");
    (0..digits.len())
        .step_by(2)
        .map(|i| {
            digits
                .get(i..i + 2)
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(|| format!("not hex: {text}"))
        })
        .collect()
}

/// The fixture in `dir`, with what recording the witness found, and the blocks computed whatever
/// they are.
pub fn load_with_report(dir: &Path) -> Result<Loaded, String> {
    load_with_report_timed(dir, &mut Timings::default())
}

/// [`load_with_report`], recording the phases of loading in `timings`.
pub fn load_with_report_timed(dir: &Path, timings: &mut Timings) -> Result<Loaded, String> {
    let parse = Instant::now();
    let fixture = read_json(&dir.join("fixture.json"))?;
    let blobs = blob_hints(dir)?;
    let constants = Constants {
        chain_id: field(&fixture, "chainId")?,
        version: field(&fixture, "version")?,
        vk_tree_root: field(&fixture, "vkTreeRoot")?,
        protocol_contracts_hash: field(&fixture, "protocolContractsHash")?,
        prover_id: field(&fixture, "proverId")?,
    };
    let hints = Hints {
        previous_archive_root: field(&fixture, "previousArchiveRoot")?,
        previous_inbox_rolling_hash: field(&fixture, "previousInboxRollingHash")?,
    };
    let previous_block = block_header(&fixture["previousBlockHeader"])?;

    let mut layout = Vec::new();
    let mut node_headers = Vec::new();
    let mut tx_dirs = Vec::new();
    for c in array(&fixture, "checkpoints")? {
        let mut blocks = Vec::new();
        for b in array(c, "blocks")? {
            let node_header = block_header(&b["header"])?;
            if node_header.hash() != field(b, "headerHash")? {
                return Err(format!("block {}: its header does not hash to its hash", b["number"]));
            }
            let mut kinds = Vec::new();
            let mut class_logs = Vec::new();
            for t in array(b, "txs")? {
                let kind = match t["kind"].as_str() {
                    Some("private") => TxKind::Private,
                    Some("public") => TxKind::Public,
                    _ => return Err("a transaction's kind is neither private nor public".into()),
                };
                let tx_dir = t["dir"].as_str().ok_or("a transaction has no directory")?;
                kinds.push(kind);
                tx_dirs.push((kind, dir.join(tx_dir)));
                class_logs.push(if t["contractClassLogFields"].is_array() {
                    fields(&t["contractClassLogFields"])?
                } else {
                    Vec::new()
                });
            }
            blocks.push((
                BlockFrame {
                    global_variables: node_header.global_variables.clone(),
                    l1_to_l2_messages: fields(&b["l1ToL2Messages"])?,
                    txs: kinds,
                },
                class_logs,
            ));
            node_headers.push(node_header);
        }
        layout.push(blocks);
    }
    let epoch = EpochFrame {
        format_version: FORMAT_VERSION,
        constants: constants.clone(),
        hints,
        previous_block,
    };

    let read = |path: &Path| fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let mut batch = BatchCache::default();
    let mut public_inputs = Vec::new();
    let mut avm_inputs = Vec::new();
    let mut simulations = Vec::new();
    for (kind, tx_dir) in &tx_dirs {
        public_inputs.push(read(&tx_dir.join("public_inputs"))?);
        let (inputs, simulation) = match kind {
            TxKind::Private => (None, None),
            TxKind::Public => {
                let bytes = read(&tx_dir.join("avm_inputs.bin"))?;
                let inputs = aztec_wire::decode_avm_proving_inputs(&bytes)
                    .map_err(|e| format!("{}: {e:?}", tx_dir.display()))?;
                let mut input = GuestInput::from_proving_inputs_in_batch(
                    inputs.clone(),
                    Some(constants.prover_id),
                    false,
                    &mut batch,
                )
                .map_err(|e| format!("{}: {e:?}", tx_dir.display()))?;
                // The program simulates on its own trees, with no roots between blocks.
                input.config.collect_public_inputs = false;
                input.db_answers.merkle_db = Cow::Owned(Vec::new());
                (Some(inputs), Some(input))
            }
        };
        avm_inputs.push(inputs);
        simulations.push(simulation);
    }

    let kernel_fields =
        public_inputs.iter().map(|bytes| be_fields(bytes)).collect::<Result<Vec<_>, _>>()?;
    timings.record("parse fixture, blobs, header and AVM inputs", parse.elapsed());

    let start = timings.time("start state's witness paths", || {
        start_state(&fixture["start"], &epoch.previous_block)
    })?;
    let mut recorder = Recorder {
        stream: Vec::new(),
        start,
        avm_inputs: &avm_inputs,
        fallbacks: 0,
        failure: None,
        simulating: Duration::ZERO,
        snapshotting: Duration::ZERO,
    };
    let transition_start = Instant::now();
    let mut input = Input { epoch, ..Input::default() };
    let transition =
        record(&mut input, &layout, &kernel_fields, &simulations, &mut recorder, blobs.as_ref())
            .map_err(|e| recorder.failure.take().unwrap_or_else(|| format!("{e:?}")))?;
    timings.record("transition, recording the witness", transition_start.elapsed());
    timings.nested("public transactions' simulations", recorder.simulating);
    timings.nested("public transactions' end state checks", recorder.snapshotting);
    let checks = Instant::now();
    let mut mismatches: Vec<String> = transition
        .headers
        .iter()
        .zip(&node_headers)
        .filter(|(computed, node)| computed != node)
        .map(|(computed, node)| {
            format!(
                "block {}: the computed header differs from the node's: {}",
                node.global_variables.block_number,
                header_diff(computed, node)
            )
        })
        .collect();
    if transition.new_archive_root != field(&fixture, "newArchiveRoot")? {
        mismatches.push("the computed archive root differs from the node's".into());
    }
    for (k, (data, c)) in transition.blobs.iter().zip(array(&fixture, "checkpoints")?).enumerate() {
        let node = fields(&c["blobFields"])?;
        let first = data.fields.iter().zip(&node).position(|(a, b)| a != b);
        if let Some(i) =
            first.or((data.fields.len() != node.len()).then_some(node.len().min(data.fields.len())))
        {
            mismatches.push(format!(
                "checkpoint {k}: the computed blob fields ({}) differ from the node's ({}) first at \
                 field {i}, {} (node: {})",
                data.fields.len(),
                node.len(),
                locate(&data.fields, i),
                locate(&node, i)
            ));
        }
    }
    timings.record("checks against the node's blocks and encoding", checks.elapsed());
    Ok(Loaded {
        input,
        tx_dirs: tx_dirs.into_iter().map(|(_, dir)| dir).collect(),
        transition,
        fallbacks: recorder.fallbacks,
        mismatches,
        has_blobs: blobs.is_some(),
    })
}

/// A block of the fixture, with each of its transactions' contract class log fields.
type LayoutBlock = (BlockFrame, Vec<Vec<Fr>>);

/// Runs the epoch's transition on `recorder`, with each block's witness as its segment of `input`,
/// whose epoch frame is set: `layout` is each checkpoint's blocks with each transaction's contract
/// class log, `kernels` each transaction's kernel output, and `simulations` each public one's
/// input.
fn record(
    input: &mut Input,
    layout: &[Vec<LayoutBlock>],
    kernels: &[Vec<Fr>],
    simulations: &[Option<GuestInput<'static>>],
    recorder: &mut Recorder<'_>,
    blobs: Option<&BlobHints>,
) -> Result<Transition, EpochError> {
    let mut state = State::start(&input.epoch.previous_block, &input.epoch.hints, recorder)?;
    input.start_witness = std::mem::take(&mut recorder.stream);
    let mut next = 0;
    for (k, blocks) in layout.iter().enumerate() {
        let mut checkpoint = CheckpointFrames::default();
        for (block, class_logs) in blocks {
            let range = next..next + block.txs.len();
            next = range.end;
            let mut txs = Vec::new();
            for ((kind, class_log), (kernel, simulation)) in block
                .txs
                .iter()
                .zip(class_logs)
                .zip(kernels[range.clone()].iter().zip(&simulations[range]))
            {
                txs.push(TxIn {
                    kernel: Kernel::new(*kind, kernel)?,
                    class_log: (!class_log.is_empty()).then_some(class_log.as_slice()),
                    simulation: simulation.clone(),
                });
            }
            state.block(block, &txs, recorder, &InPlace)?;
            let mut frames = Vec::new();
            for (tx, class_log) in txs.iter().zip(class_logs) {
                let simulation = tx
                    .simulation
                    .as_ref()
                    .map(encode_simulation)
                    .transpose()
                    .map_err(|_| EpochError::Input("a simulation input does not encode"))?;
                frames.push(TxFrames {
                    route: Vec::new(),
                    class_log: class_log.clone(),
                    simulation,
                });
            }
            checkpoint.blocks.push(BlockFrames {
                block: block.clone(),
                txs: frames,
                witness: std::mem::take(&mut recorder.stream),
            });
        }
        state.end_checkpoint()?;
        let (blob_commitments, blob_proof) =
            blobs.and_then(|b| b.get(k)).cloned().unwrap_or_default();
        checkpoint.end = CheckpointEnd { blob_commitments, blob_proof };
        input.checkpoints.push(checkpoint);
    }
    state.finish()
}

/// A simulation input as the input's frame holds it.
fn encode_simulation(input: &GuestInput<'_>) -> Result<Vec<u64>, String> {
    let bytes = avm_guest::encode_input(input).map_err(|e| format!("{e:?}"))?;
    avm_guest::codec::from_bytes(&bytes).map_err(|e| format!("{e:?}"))
}

/// Records the trees' witness: from each public transaction's AVM hints, and the start state.
struct Recorder<'a> {
    stream: Vec<u64>,
    start: SnapshotSource,
    avm_inputs: &'a [Option<AvmProvingInputs>],
    fallbacks: u32,
    /// What a failed public transaction did, for the error.
    failure: Option<String>,
    /// The time spent simulating public transactions, and checking their end states.
    simulating: Duration,
    snapshotting: Duration,
}

impl Env for Recorder<'_> {
    type Witness<'w>
        = Recording<'w, &'w mut SnapshotSource>
    where
        Self: 'w;

    fn witness(&mut self) -> Recording<'_, &mut SnapshotSource> {
        Recording { out: &mut self.stream, source: &mut self.start }
    }

    fn simulate(
        &mut self,
        index: usize,
        input: &GuestInput<'_>,
        trees: &mut WorldTrees,
        batch: &mut BatchCache,
        advisor: &dyn Advisor,
    ) -> Result<TxSimulationResult, EpochError> {
        let inputs = self
            .avm_inputs
            .get(index)
            .and_then(Option::as_ref)
            .ok_or(EpochError::Input("a public transaction without AVM inputs"))?;
        let hints = &inputs.hints;
        let started = Instant::now();
        let mut db =
            HintedTrees::new(trees, &mut self.stream, hints).with_fallback(&mut self.start);
        let result = simulate_fast_in_batch(
            &mut HintedContractDb::new(hints),
            &mut db,
            &input.config,
            &input.tx,
            &input.global_variables,
            &input.protocol_contracts,
            advisor,
            batch,
        );
        self.fallbacks += db.fallbacks();
        self.simulating += started.elapsed();
        let result = result.map_err(|e| {
            self.failure = Some(format!("transaction {index}: {e:?}"));
            state::simulation_error(e)
        })?;
        let started = Instant::now();
        let end = trees.snapshots()?;
        self.snapshotting += started.elapsed();
        if end != inputs.public_inputs.end_tree_snapshots {
            self.failure = Some(format!(
                "transaction {index}: the trees end at {end:?}, its AVM inputs at {:?}",
                inputs.public_inputs.end_tree_snapshots
            ));
            return Err(EpochError::Mismatch("a public transaction's end state"));
        }
        Ok(result)
    }
}

/// The trees `start` in `fixture.json` dumps, as `previous` leaves them: the dump's name, the
/// tree, its flavour and its next index.
fn start_trees(previous: &BlockHeader) -> [(&'static str, MerkleTreeId, Flavour, u64); 5] {
    let s = &previous.state;
    [
        (
            "noteHash",
            MerkleTreeId::NoteHashTree,
            MERKLE,
            s.note_hash_tree.next_available_leaf_index,
        ),
        (
            "nullifier",
            MerkleTreeId::NullifierTree,
            NULLIFIER,
            s.nullifier_tree.next_available_leaf_index,
        ),
        (
            "publicData",
            MerkleTreeId::PublicDataTree,
            PUBLIC_DATA,
            s.public_data_tree.next_available_leaf_index,
        ),
        (
            "l1ToL2",
            MerkleTreeId::L1ToL2MessageTree,
            MERKLE,
            s.l1_to_l2_message_tree.next_available_leaf_index,
        ),
        (
            "archive",
            MerkleTreeId::Archive,
            MERKLE,
            u64::from(previous.global_variables.block_number) + 1,
        ),
    ]
}

/// The start state's witnesses (`start` in `fixture.json`), for the trees as `previous` leaves
/// them.
fn start_state(start: &Value, previous: &BlockHeader) -> Result<SnapshotSource, String> {
    let mut source = SnapshotSource::default();
    for (name, id, flavour, next_index) in start_trees(previous) {
        source.insert(id, start_tree(&start[name], id, flavour, next_index)?);
    }
    Ok(source)
}

/// One tree's dumped paths: the leaf's index, the leaf and its sibling path.
fn start_paths(
    dump: &Value,
    id: MerkleTreeId,
) -> Result<Vec<(u64, LeafPreimage, Vec<Fr>)>, String> {
    array(dump, "paths")?
        .iter()
        .map(|p| {
            let leaf = leaf_from_fields(id, &fields(&p["leaf"])?)?;
            Ok((integer(&p["index"])?, leaf, fields(&p["siblingPath"])?))
        })
        .collect()
}

/// One tree's start state from its dump.
fn start_tree(
    dump: &Value,
    id: MerkleTreeId,
    flavour: Flavour,
    next_index: u64,
) -> Result<StartTree, String> {
    let mut tree = StartTree::new(flavour, next_index);
    for (index, leaf, path) in start_paths(dump, id)? {
        tree.add_path(index, leaf, &path)?;
    }
    if let Some(low_leaves) = dump["lowLeaves"].as_array() {
        for l in low_leaves {
            tree.add_low_leaf(field(l, "key")?, integer(&l["index"])?);
        }
    }
    Ok(tree)
}

/// The fields where `computed` and `node` differ.
pub fn header_diff(computed: &BlockHeader, node: &BlockHeader) -> String {
    const NAMES: [&str; BLOCK_HEADER_LENGTH] = [
        "last archive root",
        "last archive next index",
        "L1-to-L2 root",
        "L1-to-L2 next index",
        "note hash root",
        "note hash next index",
        "nullifier root",
        "nullifier next index",
        "public data root",
        "public data next index",
        "sponge blob hash",
        "tx effects tree root",
        "chain id",
        "version",
        "block number",
        "slot number",
        "timestamp",
        "coinbase",
        "fee recipient",
        "fee per DA gas",
        "fee per L2 gas",
        "total fees",
        "total mana used",
    ];
    let (a, b) = (computed.fields(), node.fields());
    NAMES
        .iter()
        .zip(a.iter().zip(&b))
        .filter(|(_, (x, y))| x != y)
        .map(|(name, (x, y))| format!("{name} {x:?} (node: {y:?})"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A block header from its JSON array of fields.
pub fn block_header(v: &Value) -> Result<BlockHeader, String> {
    let fields: [Fr; BLOCK_HEADER_LENGTH] = fields(v)?
        .try_into()
        .map_err(|f: Vec<Fr>| format!("a block header of {} fields", f.len()))?;
    BlockHeader::from_fields(&fields)
        .ok_or_else(|| "a block header field is out of range".to_string())
}

/// 32-byte big-endian fields.
/// Fields from 32-byte big-endian chunks.
pub fn be_fields(bytes: &[u8]) -> Result<Vec<Fr>, String> {
    let (chunks, rest) = bytes.as_chunks::<32>();
    if !rest.is_empty() {
        return Err("public inputs that are not whole fields".into());
    }
    chunks
        .iter()
        .map(|c| {
            Fr::from_be_bytes_canonical(c).ok_or_else(|| "a public input out of range".to_string())
        })
        .collect()
}

/// The array at `key` of `v`.
pub fn array<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    v[key].as_array().ok_or_else(|| format!("no array `{key}`"))
}

/// A JSON array of hexadecimal field elements.
pub fn fields(v: &Value) -> Result<Vec<Fr>, String> {
    v.as_array()
        .ok_or("not an array of fields")?
        .iter()
        .map(|x| parse(x.as_str().unwrap_or_default()))
        .collect()
}

/// The hexadecimal field element at `key` of `v`.
pub fn field(v: &Value, key: &str) -> Result<Fr, String> {
    parse(v[key].as_str().ok_or_else(|| format!("no field `{key}`"))?)
}

/// A decimal integer, as a string or a number.
pub fn integer(v: &Value) -> Result<u64, String> {
    match v {
        Value::String(s) => s.parse().map_err(|e| format!("{s:?}: {e}")),
        _ => v.as_u64().ok_or_else(|| format!("not an integer: {v}")),
    }
}

fn parse(hex: &str) -> Result<Fr, String> {
    parse_tx_hash(hex).ok_or_else(|| format!("not a field element: {hex:?}"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn committed_fixture() -> (Value, BlockHeader) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/epoch");
        let fixture: Value = serde_json::from_slice(
            &std::fs::read(dir.join("fixture.json")).expect("the fixture's file"),
        )
        .expect("the fixture's JSON");
        let loaded = load(&dir).expect("the fixture loads");
        (fixture, loaded.input.epoch.previous_block)
    }

    /// Stopping each path at the first node an earlier path made gives the nodes and leaves that
    /// every path in full gives, on the committed fixture's start state.
    #[test]
    fn paths_that_stop_early_give_the_nodes_of_paths_in_full() {
        let (fixture, previous) = committed_fixture();
        for (name, id, flavour, next_index) in start_trees(&previous) {
            let dump = &fixture["start"][name];
            let early = start_tree(dump, id, flavour.clone(), next_index).expect("the paths agree");
            let mut full = StartTree::new(flavour, next_index);
            let paths = start_paths(dump, id).expect("the paths");
            assert!(!paths.is_empty(), "{name}");
            for (index, leaf, path) in paths {
                full.add_path_in_full(index, leaf, &path);
            }
            if let Some(low_leaves) = dump["lowLeaves"].as_array() {
                for l in low_leaves {
                    full.add_low_leaf(
                        field(l, "key").expect("a key"),
                        integer(&l["index"]).expect("an index"),
                    );
                }
            }
            assert!(early.same_contents(&full), "{name}");
        }
    }

    /// A path whose node or sibling is not the value an earlier path gave is an error.
    #[test]
    fn paths_that_disagree_are_rejected() {
        let (fixture, previous) = committed_fixture();
        let (name, id, flavour, next_index) = start_trees(&previous)[1].clone();
        let paths = start_paths(&fixture["start"][name], id).expect("the paths");
        assert!(paths.len() > 1);
        let mut disagreeing = 0;
        for k in 0..paths.len().min(4) {
            for level in [0, 3, 10, 20] {
                let mut changed = paths.clone();
                let (_, _, path) = &mut changed[k];
                if level >= path.len() {
                    continue;
                }
                path[level] = path[level] + Fr::ONE;
                let mut tree = StartTree::new(flavour.clone(), next_index);
                let verdict: Result<Vec<()>, String> = changed
                    .into_iter()
                    .map(|(index, leaf, path)| tree.add_path(index, leaf, &path))
                    .collect();
                if verdict.is_err() {
                    disagreeing += 1;
                }
            }
        }
        assert!(disagreeing > 0, "a changed sibling is never noticed");
    }
}
