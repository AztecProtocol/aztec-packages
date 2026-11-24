//! The checked trees on the precomputed corpus. Each transaction is simulated on partial trees that
//! start at its hints' roots and take their witnesses from the hints ([`HintedTrees`]); it must
//! reach the end snapshots the C++ simulator recorded and the hinted simulation's result. Then the
//! recorded witness alone must replay it on fresh trees.

use std::path::{Path, PathBuf};

use avm_simulator::TreesDb;
use avm_simulator::db::MerkleDb;
use avm_simulator::errors::DbError;
use avm_simulator::hinted_db::{HintedContractDb, HintedTrees};
use avm_simulator::{simulate_fast, simulate_fast_with_hinted_dbs};
use aztec_core::Fr;
use aztec_core::crypto::advice::InPlace;
use aztec_core::trees::{WitnessReplay, WorldTrees};
use aztec_core::types::{
    AvmProvingInputs, MerkleTreeId, SimulationConfig, TreeSnapshots, TxSimulationResult,
};
use aztec_tests::{CORPUS_DIR_VAR, corpus_inputs, load_inputs};

/// What the AVM's tree checks would hash for the operations a transaction made: each operation
/// checks full paths on the spot (`gadgets/merkle_check.cpp`), and a write hashes its path twice.
#[derive(Default)]
struct AvmCost {
    operations: u64,
    permutations: u64,
}

impl AvmCost {
    fn add(&mut self, permutations: u64) {
        self.operations += 1;
        self.permutations += permutations;
    }
}

/// Paths of 40 (public data), 42 (note hashes, nullifiers) or 36 (messages) levels; leaf hashes of
/// two permutations (public data) or one (nullifiers).
mod avm {
    pub const PUBLIC_DATA_READ: u64 = 40 + 2;
    pub const PUBLIC_DATA_UPDATE: u64 = 2 + 2 + 2 * 40;
    pub const PUBLIC_DATA_INSERT: u64 = PUBLIC_DATA_UPDATE + 2 + 2 * 40;
    pub const NULLIFIER_CHECK: u64 = 1 + 42;
    pub const NULLIFIER_INSERT: u64 = 1 + 1 + 2 * 42 + 1 + 2 * 42;
    pub const NOTE_HASH_READ: u64 = 42;
    pub const MESSAGE_READ: u64 = 36;
    pub const NOTE_HASH_APPEND: u64 = 2 * 42;
}

/// [`HintedTrees`], counting what the AVM's checks of the same operations would hash.
struct Counted<'a, 'h> {
    db: HintedTrees<'a, 'h>,
    avm: AvmCost,
}

impl MerkleDb for Counted<'_, '_> {
    fn tree_roots(&mut self) -> Result<TreeSnapshots, DbError> {
        self.db.tree_roots()
    }
    fn public_data_read(&mut self, leaf_slot: &Fr) -> Result<Fr, DbError> {
        self.avm.add(avm::PUBLIC_DATA_READ);
        self.db.public_data_read(leaf_slot)
    }
    fn public_data_write(&mut self, leaf_slot: &Fr, value: &Fr) -> Result<(), DbError> {
        let before = self.db.trees().public_data.tree.next_index();
        self.db.public_data_write(leaf_slot, value)?;
        let inserted = self.db.trees().public_data.tree.next_index() != before;
        self.avm.add(if inserted { avm::PUBLIC_DATA_INSERT } else { avm::PUBLIC_DATA_UPDATE });
        Ok(())
    }
    fn nullifier_exists(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        self.avm.add(avm::NULLIFIER_CHECK);
        self.db.nullifier_exists(siloed_nullifier)
    }
    fn nullifier_insert(&mut self, siloed_nullifier: &Fr) -> Result<bool, DbError> {
        let inserted = self.db.nullifier_insert(siloed_nullifier)?;
        self.avm.add(if inserted { avm::NULLIFIER_INSERT } else { avm::NULLIFIER_CHECK });
        Ok(inserted)
    }
    fn leaf_value(&mut self, tree: MerkleTreeId, leaf_index: u64) -> Result<Fr, DbError> {
        let messages = tree == MerkleTreeId::L1ToL2MessageTree;
        self.avm.add(if messages { avm::MESSAGE_READ } else { avm::NOTE_HASH_READ });
        self.db.leaf_value(tree, leaf_index)
    }
    fn note_hash_append(&mut self, unique_note_hash: &Fr) -> Result<(), DbError> {
        self.avm.add(avm::NOTE_HASH_APPEND);
        self.db.note_hash_append(unique_note_hash)
    }
    fn pad_tree(&mut self, tree: MerkleTreeId, num_leaves: u64) -> Result<(), DbError> {
        self.db.pad_tree(tree, num_leaves)
    }
    fn create_checkpoint(&mut self) -> Result<(), DbError> {
        self.db.create_checkpoint()
    }
    fn commit_checkpoint(&mut self) -> Result<(), DbError> {
        self.db.commit_checkpoint()
    }
    fn revert_checkpoint(&mut self) -> Result<(), DbError> {
        self.db.revert_checkpoint()
    }
    fn checkpoint_id(&self) -> u32 {
        self.db.checkpoint_id()
    }
}

fn config(inputs: &AvmProvingInputs) -> SimulationConfig {
    SimulationConfig {
        prover_id: inputs.public_inputs.prover_id,
        skip_fee_enforcement: false,
        collect_public_inputs: true,
    }
}

fn simulate(
    inputs: &AvmProvingInputs,
    db: &mut impl MerkleDb,
) -> Result<TxSimulationResult, String> {
    let hints = &inputs.hints;
    simulate_fast(
        &mut HintedContractDb::new(hints),
        db,
        &config(inputs),
        &hints.tx,
        &hints.global_variables,
        &hints.protocol_contracts,
        &InPlace,
    )
    .map_err(|e| format!("{e:?}"))
}

struct Run {
    instructions: u64,
    reverted: bool,
    avm: AvmCost,
    first_touch: u64,
    rehash: u64,
    nodes: usize,
    witness_words: usize,
}

/// Simulates `input` on the checked trees, recording their witness, then replays it on fresh trees.
fn check(input: &Path, check_roots: bool) -> Result<Run, String> {
    let inputs = load_inputs(input);
    let hints = &inputs.hints;
    let expected = simulate_fast_with_hinted_dbs(hints, &config(&inputs))
        .map_err(|e| format!("hinted simulation: {e:?}"))?;

    let mut trees = WorldTrees::new(&hints.starting_tree_roots);
    let mut stream = Vec::new();
    let mut hinted = HintedTrees::new(&mut trees, &mut stream, hints);
    if check_roots {
        hinted = hinted.checking_roots();
    }
    let mut db = Counted { db: hinted, avm: AvmCost::default() };
    let result = simulate(&inputs, &mut db).map_err(|e| format!("on the trees: {e}"))?;
    let avm = db.avm;
    if result != expected {
        return Err("the result on the trees differs from the hinted one".into());
    }
    let end = result.public_inputs.as_ref().map(|p| p.end_tree_snapshots);
    if end != Some(inputs.public_inputs.end_tree_snapshots) {
        return Err(format!(
            "end snapshots {end:?}, expected {:?}",
            inputs.public_inputs.end_tree_snapshots
        ));
    }
    let permutations = trees.permutations();

    let mut fresh = WorldTrees::new(&hints.starting_tree_roots);
    let mut replay = WitnessReplay::new(&stream);
    let replayed = simulate(&inputs, &mut TreesDb::new(&mut fresh, &mut replay))
        .map_err(|e| format!("replay: {e}"))?;
    if replayed != expected {
        return Err("the replayed result differs".into());
    }
    if !replay.is_finished() {
        return Err("the replay left witness items".into());
    }

    Ok(Run {
        instructions: result.instructions_executed,
        reverted: result.revert_code != aztec_core::types::RevertCode::Ok,
        avm,
        first_touch: permutations.iter().map(|p| p.first_touch).sum(),
        rehash: permutations.iter().map(|p| p.rehash).sum(),
        nodes: trees.node_count(),
        witness_words: stream.len(),
    })
}

fn corpus() -> Option<Vec<PathBuf>> {
    let Some(dir) = std::env::var_os(CORPUS_DIR_VAR) else {
        eprintln!("{CORPUS_DIR_VAR} is not set: skipping (see scripts/gen_corpus.sh)");
        return None;
    };
    let inputs = corpus_inputs(&PathBuf::from(dir));
    assert!(!inputs.is_empty(), "the corpus has no inputs");
    Some(inputs)
}

fn name(input: &Path) -> String {
    input.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string()
}

#[test]
fn the_corpus_runs_on_the_checked_trees() {
    let Some(inputs) = corpus() else { return };
    let mut failures = Vec::new();
    let (mut total_avm, mut total_ours) = (0, 0);
    eprintln!(
        "input,instructions,reverted,tree_operations,avm_permutations,first_touch,rehash,\
         permutations,ratio,nodes,witness_words"
    );
    for input in &inputs {
        match check(input, false) {
            Ok(run) => {
                let ours = run.first_touch + run.rehash;
                total_avm += run.avm.permutations;
                total_ours += ours;
                eprintln!(
                    "{},{},{},{},{},{},{},{ours},{:.3},{},{}",
                    name(input),
                    run.instructions,
                    run.reverted,
                    run.avm.operations,
                    run.avm.permutations,
                    run.first_touch,
                    run.rehash,
                    ours as f64 / run.avm.permutations.max(1) as f64,
                    run.nodes,
                    run.witness_words,
                );
            }
            Err(e) => {
                eprintln!("FAIL {}: {e}", name(input));
                failures.push(name(input));
            }
        }
    }
    eprintln!("total: {total_ours} permutations against {total_avm} the AVM's way");
    assert!(failures.is_empty(), "{} of {} differ: {failures:?}", failures.len(), inputs.len());
}

/// The same with the roots computed and compared after every change, so that a wrong tree rule
/// fails at the operation that broke it.
#[test]
fn the_corpus_matches_the_hinted_roots_after_every_change() {
    let Some(inputs) = corpus() else { return };
    let failures: Vec<String> = inputs
        .iter()
        .filter_map(|input| check(input, true).err().map(|e| format!("{}: {e}", name(input))))
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}
