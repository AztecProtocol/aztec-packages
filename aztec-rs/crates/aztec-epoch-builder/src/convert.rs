//! The converter from a fixture directory the previous loader reads (`fixture.json`, the
//! transactions' directories with their AVM inputs) to the builder's inputs ([`Record`]s) and a
//! [`Seed`] that replays what the fixture knows of the start state and the contracts.
//!
//! The previous loader's input holds the witness each block's transition asked for, and the
//! contract DB answers of each simulation. The converter runs the epoch's transition again with
//! the builder's recording environment, over a source that gives the previous witness in the order
//! it was asked ([`StreamSource`]) and a contract base made of the AVM inputs' hints
//! ([`HintsBase`]), both wrapped to record their answers: the recorded answers are the seed. The
//! run must reproduce each block's witness and each simulation's contract DB answers of the
//! previous input.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Instant;

use avm_guest::decode_input;
use avm_simulator::contracts::canonical_bytecode_payload;
use aztec_core::trees::{
    Leaf, LeafPreimage, LoadedLeaves, NullifierLeaf, PublicDataLeaf, TreeError, WitnessSource,
    Words,
};
use aztec_core::types::{
    AvmProvingInputs, AztecAddress, ContractClassId, ContractInstance, GasFees, MerkleTreeId,
    ProtocolContracts, PublicCallRequestWithCalldata, PublishedContractClass,
};
use aztec_crypto::advice::InPlace;
use aztec_crypto::{Fr, FrKey};
use aztec_epoch::checkpoint::CheckpointHeader;
use aztec_epoch::fixture::{self, Timings, array, be_fields, field, integer, read_json};
use aztec_epoch::kernel::{Kernel, TxKind};
use aztec_epoch::state::{State, TxIn};

use crate::contracts::EpochContracts;
use crate::env::RecordingEnv;
use crate::inputs::{BlockInput, CalldataEntry, CheckpointInput, EpochStart, Record, TxInput};
use crate::seed::{ContractBase, Hinting, HintingContracts, Seed, SourceError, StartState};

/// Gives the witness a previous input holds in the order it was asked, as the trees' queries
/// consume it. It knows nothing of the start state beyond that, so a public data value read
/// outside the witness is zero.
#[derive(Debug)]
pub struct StreamSource {
    words: Vec<u64>,
    next: usize,
}

impl StreamSource {
    pub fn new(words: Vec<u64>) -> StreamSource {
        StreamSource { words, next: 0 }
    }

    /// Whether every word was given.
    pub fn is_finished(&self) -> bool {
        self.next == self.words.len()
    }

    fn read<T>(
        &mut self,
        tree: MerkleTreeId,
        read: impl FnOnce(&mut Words<'_>) -> Option<T>,
    ) -> Result<T, TreeError> {
        let rest = self.words.get(self.next..).unwrap_or_default();
        let mut words = Words::new(rest);
        let item = read(&mut words).ok_or(TreeError::WitnessMissing(tree))?;
        self.next += rest.len() - words.rest().len();
        Ok(item)
    }
}

impl WitnessSource for StreamSource {
    fn low_leaf_index(
        &mut self,
        tree: MerkleTreeId,
        _: &Fr,
        _: &dyn LoadedLeaves,
    ) -> Result<u64, TreeError> {
        self.read(tree, |w| w.word())
    }

    fn leaf(&mut self, tree: MerkleTreeId, index: u64) -> Result<LeafPreimage, TreeError> {
        let _ = index;
        self.read(tree, |w| {
            Some(match tree {
                MerkleTreeId::NullifierTree => LeafPreimage::Nullifier(NullifierLeaf::read(w)?),
                MerkleTreeId::PublicDataTree => LeafPreimage::PublicData(PublicDataLeaf::read(w)?),
                _ => LeafPreimage::Value(Fr::read(w)?),
            })
        })
    }

    fn siblings(&mut self, tree: MerkleTreeId, _: u64, out: &mut [Fr]) -> Result<(), TreeError> {
        for sibling in out {
            *sibling = self.read(tree, |w| w.fr())?;
        }
        Ok(())
    }
}

impl StartState for StreamSource {
    fn public_data_value(&mut self, _: &Fr) -> Result<Fr, TreeError> {
        Ok(Fr::ZERO)
    }
}

/// The contracts the AVM inputs' hints hold, for every transaction of the epoch.
#[derive(Default, Debug)]
pub struct HintsBase {
    instances: BTreeMap<FrKey, ContractInstance>,
    classes: BTreeMap<FrKey, PublishedContractClass>,
}

impl HintsBase {
    /// Adds the contracts of `inputs`' hints.
    pub fn add(&mut self, inputs: &AvmProvingInputs) {
        for hint in &inputs.hints.contract_instances {
            self.instances.insert(hint.address.key(), hint.instance);
        }
        for hint in &inputs.hints.contract_classes {
            let class = &hint.class;
            self.classes.insert(
                class.id.key(),
                PublishedContractClass {
                    artifact_hash: class.artifact_hash,
                    private_functions_root: class.private_functions_root,
                    payload: canonical_bytecode_payload(&class.packed_bytecode),
                },
            );
        }
    }
}

impl ContractBase for HintsBase {
    fn instance(
        &mut self,
        address: &AztecAddress,
    ) -> Result<Option<ContractInstance>, SourceError> {
        Ok(self.instances.get(&address.key()).copied())
    }

    fn class(
        &mut self,
        class_id: &ContractClassId,
    ) -> Result<Option<PublishedContractClass>, SourceError> {
        Ok(self.classes.get(&class_id.key()).cloned())
    }
}

/// What converting a fixture produced, with what the run that made the seed compared.
pub struct Converted {
    /// The epoch's requests, in order.
    pub records: Vec<Record>,
    pub seed: Seed,
    pub report: ConvertReport,
}

/// What the converter found.
#[derive(Clone, Default, Debug)]
pub struct ConvertReport {
    pub checkpoints: usize,
    pub blocks: usize,
    pub txs: usize,
    pub public_txs: usize,
    /// Words of the previous input's witness, which the run consumed.
    pub witness_words: usize,
    /// Where the run's witness or contract DB answers differ from the previous input's.
    pub differences: Vec<String>,
    pub seconds: f64,
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn calldata(calls: &[PublicCallRequestWithCalldata], out: &mut Vec<CalldataEntry>) {
    out.extend(
        calls
            .iter()
            .map(|c| CalldataEntry { hash: c.request.calldata_hash, values: c.calldata.clone() }),
    );
}

fn integer128(v: &serde_json::Value) -> Result<u128, String> {
    match v {
        serde_json::Value::String(s) => s.parse().map_err(|e| format!("{s:?}: {e}")),
        _ => v.as_u64().map(u128::from).ok_or_else(|| format!("not an integer: {v}")),
    }
}

/// A checkpoint header of `fixture.json`.
fn checkpoint_header(c: &serde_json::Value) -> Result<CheckpointHeader, String> {
    let h = &c["header"];
    let header = CheckpointHeader {
        last_archive_root: field(h, "lastArchiveRoot")?,
        block_headers_hash: field(h, "blockHeadersHash")?,
        blobs_hash: field(h, "blobsHash")?,
        inbox_rolling_hash: field(h, "inboxRollingHash")?,
        epoch_out_hash: field(h, "epochOutHash")?,
        slot_number: Fr::from_u64(integer(&h["slotNumber"])?),
        timestamp: integer(&h["timestamp"])?,
        coinbase: field(h, "coinbase")?,
        fee_recipient: field(h, "feeRecipient")?,
        gas_fees: GasFees {
            fee_per_da_gas: integer128(&h["feePerDaGas"])?,
            fee_per_l2_gas: integer128(&h["feePerL2Gas"])?,
        },
        total_mana_used: field(h, "totalManaUsed")?,
        accumulated_fees: field(h, "accumulatedFees")?,
    };
    if header.hash() != field(c, "headerHash")? {
        return Err("a checkpoint's header does not hash to its hash".into());
    }
    Ok(header)
}

/// Converts the fixture in `dir`, which the previous loader accepts.
pub fn convert(dir: &Path) -> Result<Converted, String> {
    let started = Instant::now();
    let loaded = fixture::load_timed(dir, &mut Timings::default())?;
    let fixture = read_json(&dir.join("fixture.json"))?;
    let input = &loaded.input;
    let kinds = loaded.kinds();

    let mut base = HintsBase::default();
    let mut tx_inputs = Vec::new();
    let mut protocol_contracts = ProtocolContracts::default();
    for (tx_dir, kind) in loaded.tx_dirs.iter().zip(&kinds) {
        let proof = read_file(&tx_dir.join("chonk_proof"))?;
        let mut calls = Vec::new();
        if *kind == TxKind::Public {
            let bytes = read_file(&tx_dir.join("avm_inputs.bin"))?;
            let inputs = aztec_wire::decode_avm_proving_inputs(&bytes)
                .map_err(|e| format!("{}: {e:?}", tx_dir.display()))?;
            protocol_contracts = inputs.hints.protocol_contracts.clone();
            let tx = &inputs.hints.tx;
            calldata(&tx.setup_enqueued_calls, &mut calls);
            calldata(&tx.app_logic_enqueued_calls, &mut calls);
            calldata(tx.teardown_enqueued_call.as_slice(), &mut calls);
            base.add(&inputs);
        }
        tx_inputs.push((proof, calls));
    }

    let start = EpochStart {
        constants: input.epoch.constants.clone(),
        protocol_contracts,
        previous_block: input.epoch.previous_block.clone(),
        hints: input.epoch.hints.clone(),
    };
    let mut records = vec![Record::Start(Box::new(start))];
    let mut tx_index = 0;
    let mut block_index = 0;
    let checkpoints = array(&fixture, "checkpoints")?;
    for (checkpoint, json) in input.checkpoints.iter().zip(checkpoints) {
        for block in &checkpoint.blocks {
            let mut txs = Vec::new();
            for (kind, frames) in block.block.txs.iter().zip(&block.txs) {
                let (proof, calldata) = std::mem::take(&mut tx_inputs[tx_index]);
                tx_index += 1;
                txs.push(TxInput {
                    kind: *kind,
                    proof,
                    calldata,
                    contract_class_log: (!frames.class_log.is_empty())
                        .then(|| frames.class_log.clone()),
                });
            }
            records.push(Record::Block(Box::new(BlockInput {
                header: loaded.transition.headers[block_index].clone(),
                l1_to_l2_messages: block.block.l1_to_l2_messages.clone(),
                txs,
            })));
            block_index += 1;
        }
        records.push(Record::EndCheckpoint(Box::new(CheckpointInput {
            header: checkpoint_header(json)?,
        })));
    }

    let mut report = ConvertReport {
        checkpoints: input.checkpoints.len(),
        blocks: block_index,
        txs: tx_index,
        public_txs: kinds.iter().filter(|k| **k == TxKind::Public).count(),
        ..ConvertReport::default()
    };
    let stream: Vec<u64> = input
        .start_witness
        .iter()
        .chain(input.blocks().flat_map(|b| b.witness.iter()))
        .copied()
        .collect();
    report.witness_words = stream.len();
    let seed = record_seed(&loaded, stream, base, &mut report)?;
    report.seconds = started.elapsed().as_secs_f64();
    Ok(Converted { records, seed, report })
}

/// The seed of the previous input's transition: runs it over the previous witness and the hints'
/// contracts, comparing what the run records with what the previous input holds.
fn record_seed(
    loaded: &fixture::Loaded,
    stream: Vec<u64>,
    base: HintsBase,
    report: &mut ConvertReport,
) -> Result<Seed, String> {
    let mut start = Hinting::new(StreamSource::new(stream));
    let mut contracts_base = HintingContracts::new(base);
    replay(loaded, &mut start, &mut contracts_base, report)?;
    let seed = Seed { start: start.seed(), contracts: contracts_base.seed() };
    if !start.into_inner().is_finished() {
        return Err("the run did not consume the previous witness".into());
    }
    Ok(seed)
}

/// Runs the transition of `loaded` with the recording environment over `start` and `base`, and
/// reports where its witness and contract DB answers differ from `loaded`'s input.
pub fn replay(
    loaded: &fixture::Loaded,
    start: &mut dyn StartState,
    base: &mut dyn ContractBase,
    report: &mut ConvertReport,
) -> Result<(), String> {
    let input = &loaded.input;
    let mut contracts = EpochContracts::default();
    let mut env = RecordingEnv::new(start, base, &mut contracts);
    let fail = |env: &RecordingEnv<'_>, e: String| -> String {
        env.error.borrow().clone().map_or(e.clone(), |cause| format!("{e}: {cause}"))
    };
    let mut state = State::start(&input.epoch.previous_block, &input.epoch.hints, &mut env)
        .map_err(|e| fail(&env, format!("the start: {e:?}")))?;
    if env.stream != input.start_witness {
        report.differences.push("the start's witness".into());
    }
    env.stream.clear();
    let mut tx_index = 0;
    for (n, block) in input.blocks().enumerate() {
        let mut kernels = Vec::new();
        for dir in &loaded.tx_dirs[tx_index..tx_index + block.txs.len()] {
            kernels.push(be_fields(&read_file(&dir.join("public_inputs"))?)?);
        }
        let simulations = block
            .txs
            .iter()
            .map(|t| t.simulation.as_deref().map(decode_input).transpose())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("block {n}: a simulation input: {e:?}"))?;
        let mut txs = Vec::new();
        for (((kind, frames), kernel), simulation) in
            block.block.txs.iter().zip(&block.txs).zip(&kernels).zip(simulations)
        {
            txs.push(TxIn {
                kernel: Kernel::new(*kind, kernel)
                    .map_err(|e| format!("block {n}: a kernel output: {e:?}"))?,
                class_log: (!frames.class_log.is_empty()).then_some(frames.class_log.as_slice()),
                simulation,
            });
        }
        tx_index += block.txs.len();
        state
            .block(&block.block, &txs, &mut env, &InPlace)
            .map_err(|e| fail(&env, format!("block {n}: {e:?}")))?;
        if env.stream != block.witness {
            report.differences.push(format!("block {n}: the witness"));
        }
        let simulated = txs.iter().filter_map(|t| t.simulation.as_ref());
        if env.answers.len() != simulated.clone().count() {
            report.differences.push(format!("block {n}: the number of simulations"));
        }
        for (k, (sim, answers)) in simulated.zip(&env.answers).enumerate() {
            if sim.db_answers.contract_db.as_ref() != answers.as_slice() {
                report
                    .differences
                    .push(format!("block {n}, public transaction {k}: the contract DB answers"));
            }
        }
        env.stream.clear();
        env.answers.clear();
    }
    Ok(())
}

/// Writes the converted fixture to `out`: the requests (`run.bin`) and the seed (`seed.bin`).
pub fn write(out: &Path, converted: &Converted) -> Result<(), String> {
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    crate::inputs::write_records(&out.join(RUN_FILE), &converted.records)?;
    converted.seed.write(&out.join(SEED_FILE))
}

/// The name of the file of an epoch's requests in a converted fixture.
pub const RUN_FILE: &str = "run.bin";
/// The name of the seed's file in a converted fixture.
pub const SEED_FILE: &str = "seed.bin";

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::seed::{SeededContracts, SeededStart};

    /// The local chonk fixture of 4 checkpoints, or `None` (with a note) when it is not there.
    fn local_fixture() -> Option<PathBuf> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/epoch-32-sha256");
        if dir.join("fixture.json").exists() {
            return Some(dir);
        }
        eprintln!("{} is not there: skipping (see scripts/gen_epoch_fixture.sh)", dir.display());
        None
    }

    #[test]
    fn a_converted_fixture_reproduces_the_previous_input() {
        let Some(fixture) = local_fixture() else { return };
        let converted = convert(&fixture).expect("converts");
        assert_eq!(converted.report.differences, Vec::<String>::new());
        assert_eq!(converted.report.blocks, 4);
        assert_eq!(converted.report.public_txs, 20);
        assert!(!converted.seed.start.paths.is_empty());
        assert!(!converted.seed.contracts.instances.is_empty());
    }

    #[test]
    fn the_seed_replays_without_its_sources_and_survives_a_file() {
        let Some(fixture) = local_fixture() else { return };
        let dir = std::env::temp_dir().join("aztec-epoch-builder-convert-test");
        let converted = convert(&fixture).expect("converts");
        write(&dir, &converted).expect("writes");
        let seed = Seed::read(&dir.join(SEED_FILE)).expect("reads");
        let records = crate::inputs::read_records(&dir.join(RUN_FILE)).expect("reads");
        fs::remove_dir_all(&dir).expect("removes");
        assert_eq!(seed, converted.seed);
        assert_eq!(records, converted.records);

        let loaded = fixture::load(&fixture).expect("loads");
        let (mut start, mut base) = seed.sources();
        let mut report = ConvertReport::default();
        replay(&loaded, &mut start, &mut base, &mut report).expect("replays");
        assert_eq!(report.differences, Vec::<String>::new());
    }

    #[test]
    fn a_changed_seed_answer_fails_the_replay() {
        let Some(fixture) = local_fixture() else { return };
        let converted = convert(&fixture).expect("converts");
        let loaded = fixture::load(&fixture).expect("loads");
        let run = |seed: &Seed| {
            let (mut start, mut base) =
                (SeededStart::new(&seed.start), SeededContracts::new(&seed.contracts));
            replay(&loaded, &mut start, &mut base, &mut ConvertReport::default())
        };
        assert!(run(&converted.seed).is_ok());

        let mut sibling = converted.seed.clone();
        sibling.start.paths[0].2[0] += Fr::ONE;
        assert!(run(&sibling).is_err());

        let mut index = converted.seed.clone();
        index.start.low_leaves[0].2 += 1;
        assert!(run(&index).is_err());

        let mut leaf = converted.seed.clone();
        if let LeafPreimage::Nullifier(l) = &mut leaf.start.leaves[0].2 {
            l.leaf.nullifier += Fr::ONE;
        } else if let LeafPreimage::PublicData(l) = &mut leaf.start.leaves[0].2 {
            l.leaf.value += Fr::ONE;
        } else if let LeafPreimage::Value(v) = &mut leaf.start.leaves[0].2 {
            *v += Fr::ONE;
        }
        assert!(run(&leaf).is_err());

        let mut missing = converted.seed.clone();
        missing.contracts.classes.clear();
        assert!(run(&missing).is_err());
    }
}
