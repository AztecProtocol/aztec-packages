//! The builder's scenarios through the service: the `aztec-epoch-builder` binary on a socket in a
//! temporary directory, driven by the client generated from the same schema. The epochs are the
//! local corpus's recorded fixtures (see `scripts/gen_epoch_fixture.sh`); a test skips with a note
//! when its fixture is absent. The server is killed when its test ends.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use aztec_core::types::{AppendOnlyTreeSnapshot, GasFees};
use aztec_crypto::Fr;
use aztec_crypto::sha256::sha256;
use aztec_epoch::checkpoint::CheckpointHeader;
use aztec_epoch::header::BlockHeader;
use aztec_epoch::kernel::TxKind;
use aztec_epoch_builder::inputs::{
    BlockInput, CheckpointInput, EpochStart, Record, TxInput, read_records,
};
use aztec_epoch_service::convert as inverse;
use aztec_epoch_service::wire::{self, EpochBuilderApi};
use ipc_runtime::IpcClient;

/// The digest the epoch program commits for epoch-32-sha256 and epoch-72-sha256.
const EPOCH_32_DIGEST: &str = "b2ffd93df367abba7a65588d1928aa3ceee357cad51f2a6a791db0b9c7038fdb";
const EPOCH_72_DIGEST: &str = "ee5ad00bac1e647e9420d151a7e05f8c582442c5803c6e342a689df33033d7ab";

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus")
}

fn fixture(name: &str) -> Option<PathBuf> {
    let dir = corpus().join(name);
    if dir.join("run.bin").exists() {
        return Some(dir);
    }
    eprintln!("{} is not there: skipping (see scripts/gen_epoch_fixture.sh)", dir.display());
    None
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A scratch directory of this test, removed (with the server) when dropped.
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

type Api = EpochBuilderApi<IpcClient>;

impl Server {
    fn spawn(name: &str) -> Server {
        Server::spawn_with(name, &[])
    }

    fn spawn_with(name: &str, args: &[&str]) -> Server {
        let dir =
            std::env::temp_dir().join(format!("aztec-epoch-service-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("creates the scratch directory");
        let socket = dir.join("builder.sock").to_string_lossy().into_owned();
        let child = Command::new(env!("CARGO_BIN_EXE_aztec-epoch-builder"))
            .args(["--socket", &socket])
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawns the service");
        let mut server = Server { child, dir, socket };
        server.wait_until_listening();
        server
    }

    fn wait_until_listening(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            if let Some(status) = self.child.try_wait().expect("polls the service") {
                panic!("the service exited at startup: {status}");
            }
            match IpcClient::from_path(&self.socket) {
                Ok(_) => return,
                Err(e) if Instant::now() > deadline => panic!("cannot connect to the service: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    fn api(&self) -> Api {
        EpochBuilderApi::new(IpcClient::from_path(&self.socket).expect("connects"))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

fn w(value: Fr) -> wire::Fr {
    wire::Bin32(value.to_be_bytes())
}

fn snapshot(s: &AppendOnlyTreeSnapshot) -> wire::TreeSnapshot {
    wire::TreeSnapshot { root: w(s.root), next_available_leaf_index: s.next_available_leaf_index }
}

fn gas(g: &GasFees) -> wire::GasFees {
    wire::GasFees {
        fee_per_da_gas: w(Fr::from_u128(g.fee_per_da_gas)),
        fee_per_l2_gas: w(Fr::from_u128(g.fee_per_l2_gas)),
    }
}

fn header(h: &BlockHeader) -> wire::BlockHeader {
    let g = &h.global_variables;
    wire::BlockHeader {
        last_archive: snapshot(&h.last_archive),
        state: wire::State {
            l1_to_l2_message_tree: snapshot(&h.state.l1_to_l2_message_tree),
            partial: wire::PartialState {
                note_hash_tree: snapshot(&h.state.note_hash_tree),
                nullifier_tree: snapshot(&h.state.nullifier_tree),
                public_data_tree: snapshot(&h.state.public_data_tree),
            },
        },
        sponge_blob_hash: w(h.sponge_blob_hash),
        tx_effects_tree_root: w(h.tx_effects_tree_root),
        global_variables: wire::GlobalVariables {
            chain_id: w(g.chain_id),
            version: w(g.version),
            block_number: g.block_number,
            slot_number: g.slot_number.to_u64().expect("a slot number fits 64 bits"),
            timestamp: g.timestamp,
            coinbase: w(g.coinbase),
            fee_recipient: w(g.fee_recipient),
            gas_fees: gas(&g.gas_fees),
        },
        total_fees: w(h.total_fees),
        total_mana_used: w(h.total_mana_used),
    }
}

fn checkpoint_header(h: &CheckpointHeader) -> wire::CheckpointHeader {
    wire::CheckpointHeader {
        last_archive_root: w(h.last_archive_root),
        block_headers_hash: w(h.block_headers_hash),
        blobs_hash: w(h.blobs_hash),
        inbox_rolling_hash: w(h.inbox_rolling_hash),
        epoch_out_hash: w(h.epoch_out_hash),
        slot_number: h.slot_number.to_u64().expect("a slot number fits 64 bits"),
        timestamp: h.timestamp,
        coinbase: w(h.coinbase),
        fee_recipient: w(h.fee_recipient),
        gas_fees: gas(&h.gas_fees),
        total_mana_used: w(h.total_mana_used),
        accumulated_fees: w(h.accumulated_fees),
    }
}

fn field(bytes: &[u8]) -> wire::Fr {
    wire::Bin32(bytes.try_into().expect("32 bytes"))
}

/// The message of `tx`: the Chonk proof file's fields cut after the kernel's output, as the node's
/// `tx.data.publicInputs()` and `tx.chonkProof.fields` are.
fn tx(t: &TxInput) -> wire::Tx {
    let kernel = 32 * t.kind.kernel_length();
    wire::Tx {
        is_public: t.kind == TxKind::Public,
        public_inputs: t.proof[..kernel].chunks(32).map(field).collect(),
        proof: t.proof[kernel..].chunks(32).map(field).collect(),
        calldata: t
            .calldata
            .iter()
            .map(|c| wire::Calldata {
                hash: w(c.hash),
                values: c.values.iter().map(|v| w(*v)).collect(),
            })
            .collect(),
        contract_class_log_fields: t
            .contract_class_log
            .iter()
            .map(|log| log.iter().map(|f| w(*f)).collect())
            .collect(),
        lean_vm: None,
    }
}

fn seeded(path: &Path) -> wire::Sources {
    wire::Sources {
        wsdb_socket: None,
        cdb_socket: None,
        cdb_fork_id: None,
        seed_path: Some(path.to_string_lossy().into_owned()),
    }
}

/// What a test chooses when it starts an epoch.
#[derive(Default)]
struct Setup {
    snapshots: Option<u32>,
    request_log: Option<PathBuf>,
    record_seed: Option<PathBuf>,
}

fn start_request(
    id: u64,
    start: &EpochStart,
    sources: wire::Sources,
    work_dir: &Path,
    setup: &Setup,
) -> wire::EpochBuilderStartEpoch {
    let c = &start.constants;
    wire::EpochBuilderStartEpoch::new(
        id,
        wire::Constants {
            chain_id: w(c.chain_id),
            version: w(c.version),
            vk_tree_root: w(c.vk_tree_root),
            protocol_contracts_hash: w(c.protocol_contracts_hash),
            prover_id: w(c.prover_id),
        },
        start.protocol_contracts.derived_addresses.iter().map(|a| w(*a)).collect(),
        header(&start.previous_block),
        w(start.hints.previous_archive_root),
        w(start.hints.previous_inbox_rolling_hash),
        sources,
        setup.snapshots,
        work_dir.to_string_lossy().into_owned(),
        setup.request_log.as_ref().map(|p| p.to_string_lossy().into_owned()),
        setup.record_seed.as_ref().map(|p| p.to_string_lossy().into_owned()),
    )
}

fn start_epoch(
    api: &mut Api,
    id: u64,
    start: &EpochStart,
    sources: wire::Sources,
    server: &Server,
    setup: &Setup,
) -> aztec_epoch_service::wire::Result<wire::EpochBuilderStartEpochResponse> {
    let r = start_request(id, start, sources, &server.path("work"), setup);
    api.start_epoch(
        r.epoch_id,
        r.constants,
        r.protocol_contracts,
        r.previous_block,
        r.previous_archive_root,
        r.previous_inbox_rolling_hash,
        r.sources,
        r.snapshots,
        r.work_dir,
        r.request_log_path,
        r.record_seed_path,
    )
}

fn add_block(
    api: &mut Api,
    id: u64,
    b: &BlockInput,
) -> aztec_epoch_service::wire::Result<wire::EpochBuilderAddBlockResponse> {
    api.add_block(
        id,
        header(&b.header),
        b.l1_to_l2_messages.iter().map(|m| w(*m)).collect(),
        b.txs.iter().map(tx).collect(),
    )
}

fn end_checkpoint(
    api: &mut Api,
    id: u64,
    c: &CheckpointInput,
) -> aztec_epoch_service::wire::Result<wire::EpochBuilderEndCheckpointResponse> {
    api.end_checkpoint(id, checkpoint_header(&c.header))
}

/// Feeds the records after the start to epoch `id`, each request answered.
fn feed(api: &mut Api, id: u64, records: &[Record]) {
    for record in records {
        match record {
            Record::Start(_) => panic!("a start in the middle"),
            Record::Block(b) => {
                add_block(api, id, b).unwrap_or_else(|e| panic!("block {}: {e}", number(b)));
            }
            Record::EndCheckpoint(c) => {
                end_checkpoint(api, id, c).unwrap_or_else(|e| panic!("a checkpoint: {e}"));
            }
        }
    }
}

fn number(b: &BlockInput) -> u32 {
    b.header.global_variables.block_number
}

fn parts(records: &[Record]) -> (EpochStart, &[Record]) {
    let Some(Record::Start(start)) = records.first() else { panic!("no start") };
    ((**start).clone(), &records[1..])
}

/// The records of each checkpoint: its blocks and its end.
fn checkpoints(rest: &[Record]) -> Vec<&[Record]> {
    let mut out = Vec::new();
    let mut from = 0;
    for (i, record) in rest.iter().enumerate() {
        if matches!(record, Record::EndCheckpoint(_)) {
            out.push(&rest[from..=i]);
            from = i + 1;
        }
    }
    out
}

fn last_block(checkpoint: &[Record]) -> u32 {
    checkpoint
        .iter()
        .rev()
        .find_map(|r| match r {
            Record::Block(b) => Some(number(b)),
            _ => None,
        })
        .expect("a block")
}

struct Recorded {
    records: Vec<Record>,
    seed_path: PathBuf,
}

fn recorded(name: &str) -> Option<Recorded> {
    let dir = fixture(name)?;
    let records = read_records(&dir.join("run.bin")).expect("reads the request log");
    Some(Recorded { records, seed_path: dir.join("seed.bin") })
}

fn finish(
    api: &mut Api,
    id: u64,
    out: &Path,
    close: bool,
) -> aztec_epoch_service::wire::Result<wire::EpochBuilderFinishResponse> {
    api.finish(id, out.to_string_lossy().into_owned(), Some(true), Some(close), None)
}

/// The input recorded with the fixture `name`, which the builder's input must equal byte for byte.
fn recorded_input(name: &str) -> Option<Vec<u8>> {
    let path = fixture(name)?.join("input.bin");
    Some(fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
}

fn full_epoch(name: &str, digest: &str) {
    let mut server = Server::spawn(name);
    let Some(c) = recorded(name) else { return };
    let mut api = server.api();
    let (start, rest) = parts(&c.records);
    let log = server.path("requests.bin");
    let setup = Setup { request_log: Some(log.clone()), ..Setup::default() };
    let started =
        start_epoch(&mut api, 7, &start, seeded(&c.seed_path), &server, &setup).expect("starts");
    assert_eq!(started.first_block, start.first_block());
    feed(&mut api, 7, rest);
    let out = server.path("input.bin");
    let finished = finish(&mut api, 7, &out, true).expect("finishes, the program accepts it");
    assert_eq!(hex(&finished.digest), digest);
    let bytes = fs::read(&out).expect("reads the input");
    assert_eq!(finished.input_bytes, bytes.len() as u64);
    assert_eq!(finished.sha256, sha256(&bytes));
    if let Some(want) = recorded_input(name) {
        assert!(bytes == want, "the input differs from the recorded one");
    }
    let txs: usize =
        rest.iter().map(|r| if let Record::Block(b) = r { b.txs.len() } else { 0 }).sum();
    assert_eq!(finished.txs as usize, txs);
    for phase in &finished.phases {
        eprintln!("{name} finish: {}: {:.1} ms", phase.name, phase.micros as f64 / 1e3);
    }
    assert!(
        api.status(Some(7)).is_err() && api.status(None).expect("status").epochs.is_empty(),
        "closed with the finish"
    );
    assert!(!server.path("work/epoch-7.frames").exists(), "the frame file is gone");

    // The log holds the requests that were fed, and replays to the same input.
    let logged = read_records(&log).expect("reads the log");
    assert!(logged == c.records, "the request log is not the requests fed");
    let (start, rest) = parts(&logged);
    start_epoch(&mut api, 8, &start, seeded(&c.seed_path), &server, &Setup::default())
        .expect("starts the replay");
    feed(&mut api, 8, rest);
    let replayed = server.path("replayed.bin");
    let again = finish(&mut api, 8, &replayed, true).expect("finishes the replay");
    assert_eq!(again.digest, finished.digest);
    assert!(fs::read(&replayed).expect("reads") == bytes, "the replay's input differs");
    server.child.kill().ok();
}

#[test]
fn epoch_72_through_the_service_is_the_recorded_input_and_its_log_replays() {
    full_epoch("epoch-72-sha256", EPOCH_72_DIGEST);
}

#[test]
fn epoch_32_through_the_service_is_the_recorded_input_and_its_log_replays() {
    full_epoch("epoch-32-sha256", EPOCH_32_DIGEST);
}

#[test]
fn a_prefix_finish_equals_a_second_epoch_fed_only_those_checkpoints_and_the_epoch_goes_on() {
    let name = "epoch-32-sha256";
    let server = Server::spawn("prefix");
    let Some(c) = recorded(name) else { return };
    let mut api = server.api();
    let (start, rest) = parts(&c.records);
    let by_checkpoint = checkpoints(rest);
    let setup = Setup::default();
    start_epoch(&mut api, 1, &start, seeded(&c.seed_path), &server, &setup).expect("starts");
    start_epoch(&mut api, 2, &start, seeded(&c.seed_path), &server, &setup).expect("starts");
    assert!(
        start_epoch(&mut api, 3, &start, seeded(&c.seed_path), &server, &setup)
            .unwrap_err()
            .to_string()
            .contains("2 epochs are open"),
        "a third epoch is refused"
    );

    // Proofs ahead of their block are cached, and the block then reduces none.
    for checkpoint in &by_checkpoint[..2] {
        for record in *checkpoint {
            if let Record::Block(b) = record {
                for t in &b.txs {
                    api.add_tx(1, tx(t)).expect("reduces ahead");
                }
                let report = add_block(&mut api, 1, b).expect("adds the block");
                assert_eq!(report.reduced, 0, "the block's proofs were reduced ahead");
            } else if let Record::EndCheckpoint(end) = record {
                end_checkpoint(&mut api, 1, end).expect("ends the checkpoint");
            }
        }
        let prefix = server.path("prefix.bin");
        let after = finish(&mut api, 1, &prefix, false).expect("a prefix finish");
        let status = &api.status(Some(1)).expect("status").epochs[0];
        assert_eq!(after.input_bytes, fs::metadata(&prefix).expect("the file").len());
        assert!(status.blocks >= 1 && status.cached_proofs > 0);
    }

    // Epoch 2 is fed only the two checkpoints, and finishes to the same bytes as epoch 1's prefix.
    for checkpoint in &by_checkpoint[..2] {
        feed(&mut api, 2, checkpoint);
    }
    let only = server.path("only.bin");
    let fed_only = finish(&mut api, 2, &only, true).expect("finishes");
    let prefix = fs::read(server.path("prefix.bin")).expect("reads");
    assert!(
        fs::read(&only).expect("reads") == prefix,
        "the prefix is not the input of those checkpoints"
    );
    assert_eq!(
        fed_only.digest,
        finish(&mut api, 1, &server.path("prefix2.bin"), false).unwrap().digest
    );

    // Epoch 1 went on after the finish.
    for checkpoint in &by_checkpoint[2..] {
        feed(&mut api, 1, checkpoint);
    }
    let out = server.path("input.bin");
    let full = finish(&mut api, 1, &out, true).expect("finishes the epoch");
    assert_eq!(hex(&full.digest), EPOCH_32_DIGEST);
    if let Some(want) = recorded_input(name) {
        assert!(fs::read(&out).expect("reads") == want);
    }
}

#[test]
fn rollbacks_through_the_service_give_the_input_of_what_is_kept_and_cut_the_log() {
    let name = "epoch-32-sha256";
    let server = Server::spawn("rollback");
    let Some(c) = recorded(name) else { return };
    let mut api = server.api();
    let (start, rest) = parts(&c.records);
    let by_checkpoint = checkpoints(rest);
    let want = recorded_input(name);
    let log = server.path("requests.bin");

    // K = 1 keeps one snapshot, so the rollback below reaches past it to the epoch's start.
    for (snapshots, id) in [(None, 1u64), (Some(1), 2), (Some(0), 3)] {
        let setup = Setup { snapshots, request_log: Some(log.clone()), ..Setup::default() };
        start_epoch(&mut api, id, &start, seeded(&c.seed_path), &server, &setup).expect("starts");
        for checkpoint in &by_checkpoint[..3] {
            feed(&mut api, id, checkpoint);
        }
        // Back to the first checkpoint's last block (the checkpoint stays ended) and on again.
        let to = last_block(by_checkpoint[0]);
        let report = api.rollback(id, to).expect("rolls back");
        assert_eq!(report.kept_blocks as usize, by_checkpoint[0].len() - 1);
        if snapshots == Some(0) {
            assert!(report.from_start, "no snapshot is kept: the replay is from the start");
        }
        let kept = read_records(&log).expect("reads the cut log");
        assert_eq!(
            kept.len(),
            1 + by_checkpoint[0].len(),
            "the log holds the start and the kept requests"
        );
        for checkpoint in &by_checkpoint[1..] {
            feed(&mut api, id, checkpoint);
        }
        let out = server.path("input.bin");
        let finished = finish(&mut api, id, &out, true).expect("finishes");
        assert_eq!(hex(&finished.digest), EPOCH_32_DIGEST, "K = {snapshots:?}");
        if let Some(want) = &want {
            assert!(fs::read(&out).expect("reads") == *want, "K = {snapshots:?}");
        }
        let logged = read_records(&log).expect("reads the log");
        assert!(
            logged == c.records,
            "the log after the rollback is the requests kept and fed: K = {snapshots:?}"
        );
    }

    // A rollback below the first block says the epoch must restart, and changes nothing.
    start_epoch(&mut api, 4, &start, seeded(&c.seed_path), &server, &Setup::default())
        .expect("starts");
    feed(&mut api, 4, by_checkpoint[0]);
    let first = start.first_block();
    let error = api.rollback(4, first - 1).unwrap_err().to_string();
    assert!(error.contains("must restart"), "{error}");
    assert_eq!(api.status(Some(4)).unwrap().epochs[0].blocks as usize, by_checkpoint[0].len() - 1);
    let error = api.rollback(4, first + 1000).unwrap_err().to_string();
    assert!(error.contains("not one the builder holds"), "{error}");
}

#[test]
fn a_failure_poisons_the_epoch_until_a_rollback() {
    let name = "epoch-32-sha256";
    let server = Server::spawn("poison");
    let Some(c) = recorded(name) else { return };
    let mut api = server.api();
    let (start, rest) = parts(&c.records);
    let by_checkpoint = checkpoints(rest);
    start_epoch(&mut api, 1, &start, seeded(&c.seed_path), &server, &Setup::default())
        .expect("starts");
    feed(&mut api, 1, by_checkpoint[0]);

    let Record::Block(second) = &by_checkpoint[1][0] else { panic!("a block") };
    let mut wrong = (**second).clone();
    wrong.header.total_fees += Fr::ONE;
    let error = add_block(&mut api, 1, &wrong).unwrap_err().to_string();
    assert!(error.contains(&format!("block {}", number(second))), "{error}");
    assert!(error.contains("total fees"), "{error}");
    let status = &api.status(Some(1)).unwrap().epochs[0];
    assert!(status.failure.as_deref().is_some_and(|f| f.contains("block")), "{:?}", status.failure);

    // Every later request but a rollback answers with the first failure.
    for error in [
        add_block(&mut api, 1, second).unwrap_err().to_string(),
        end_checkpoint(
            &mut api,
            1,
            match &by_checkpoint[0][by_checkpoint[0].len() - 1] {
                Record::EndCheckpoint(c) => c,
                _ => panic!("a checkpoint end"),
            },
        )
        .unwrap_err()
        .to_string(),
        api.add_tx(1, tx(&second.txs[0])).unwrap_err().to_string(),
    ] {
        assert!(error.contains("failed earlier") && error.contains("total fees"), "{error}");
    }

    let to = last_block(by_checkpoint[0]);
    api.rollback(1, to).expect("rolls back");
    assert!(api.status(Some(1)).unwrap().epochs[0].failure.is_none());
    for checkpoint in &by_checkpoint[1..] {
        feed(&mut api, 1, checkpoint);
    }
    let out = server.path("input.bin");
    let finished = finish(&mut api, 1, &out, true).expect("finishes");
    assert_eq!(hex(&finished.digest), EPOCH_32_DIGEST);

    // A checkpoint header that differs is reported at its checkpoint.
    start_epoch(&mut api, 2, &start, seeded(&c.seed_path), &server, &Setup::default())
        .expect("starts");
    let (blocks, end) = by_checkpoint[0].split_at(by_checkpoint[0].len() - 1);
    let Record::EndCheckpoint(end) = &end[0] else { panic!("a checkpoint end") };
    feed(&mut api, 2, blocks);
    let mut wrong = (**end).clone();
    wrong.header.epoch_out_hash += Fr::ONE;
    let error = end_checkpoint(&mut api, 2, &wrong).unwrap_err().to_string();
    assert!(error.contains("checkpoint 0") && error.contains("epoch_out_hash"), "{error}");
}

#[test]
fn epochs_are_limited_named_and_released() {
    let server = Server::spawn("limits");
    let Some(c) = recorded("epoch-32-sha256") else { return };
    let mut api = server.api();
    let (start, rest) = parts(&c.records);
    let by_checkpoint = checkpoints(rest);
    let setup = Setup::default();
    start_epoch(&mut api, 10, &start, seeded(&c.seed_path), &server, &setup).expect("starts");
    let error =
        start_epoch(&mut api, 10, &start, seeded(&c.seed_path), &server, &setup).unwrap_err();
    assert!(error.to_string().contains("epoch 10 is open already"), "{error}");
    start_epoch(&mut api, 11, &start, seeded(&c.seed_path), &server, &setup).expect("starts");
    feed(&mut api, 11, by_checkpoint[0]);

    let nothing = wire::Tx {
        is_public: false,
        public_inputs: Vec::new(),
        proof: Vec::new(),
        calldata: Vec::new(),
        contract_class_log_fields: Vec::new(),
        lean_vm: None,
    };
    let error = api.add_tx(12, nothing).unwrap_err();
    assert!(error.to_string().contains("epoch 12 is not open (open epochs: [10, 11])"), "{error}");

    let status = api.status(None).unwrap().epochs;
    assert_eq!(status.iter().map(|s| s.epoch_id).collect::<Vec<_>>(), [10, 11]);
    assert_eq!(status[0].blocks, 0);
    assert_eq!(status[1].blocks as usize, by_checkpoint[0].len() - 1);
    assert_eq!(status[1].checkpoints, 1);
    assert_eq!(status[1].first_block, start.first_block());
    assert!(status[1].frame_bytes > status[0].frame_bytes);

    assert_eq!(api.abort_epoch(10).unwrap().open_epochs, 1);
    assert!(!server.path("work/epoch-10.frames").exists());
    assert!(api.abort_epoch(10).is_err());
    assert!(
        start_epoch(&mut api, 12, &start, seeded(&c.seed_path), &server, &setup).is_ok(),
        "an aborted epoch frees its place"
    );
}

#[test]
fn sources_and_requests_are_checked_with_errors_that_name_the_field() {
    let server = Server::spawn("errors");
    let Some(c) = recorded("epoch-32-sha256") else { return };
    let mut api = server.api();
    let (start, rest) = parts(&c.records);
    let setup = Setup::default();

    let live_only = wire::Sources {
        wsdb_socket: Some("/nonexistent/wsdb.sock".into()),
        cdb_socket: Some("/nonexistent/cdb.sock".into()),
        cdb_fork_id: Some(1),
        seed_path: None,
    };
    let both = wire::Sources { seed_path: Some("x".into()), ..live_only.clone() };
    let neither =
        wire::Sources { wsdb_socket: None, cdb_socket: None, cdb_fork_id: None, seed_path: None };
    for (sources, expected) in [
        (both, "either wsdbSocket"),
        (neither, "either wsdbSocket"),
        (live_only.clone(), "wsdb at /nonexistent/wsdb.sock"),
        (seeded(Path::new("/nonexistent/seed.bin")), "seed.bin"),
    ] {
        let error = start_epoch(&mut api, 1, &start, sources, &server, &setup).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
    let record = Setup { record_seed: Some(server.path("seed-out.bin")), ..Setup::default() };
    let error =
        start_epoch(&mut api, 1, &start, seeded(&c.seed_path), &server, &record).unwrap_err();
    assert!(error.to_string().contains("recordSeedPath"), "{error}");
    assert!(api.status(None).unwrap().epochs.is_empty(), "none of these opened an epoch");

    let mut request = start_request(1, &start, seeded(&c.seed_path), &server.path("work"), &setup);
    request.constants.vk_tree_root = wire::Bin32([0xff; 32]);
    let error = inverse::epoch_start(&request).unwrap_err();
    assert!(error.contains("constants.vkTreeRoot") && error.contains("canonical"), "{error}");
    request = start_request(1, &start, seeded(&c.seed_path), &server.path("work"), &setup);
    request.protocol_contracts.pop();
    let error = inverse::epoch_start(&request).unwrap_err();
    assert!(error.contains("protocolContracts"), "{error}");

    start_epoch(&mut api, 2, &start, seeded(&c.seed_path), &server, &setup).expect("starts");
    let Some(Record::Block(first)) =
        rest.iter().find(|r| matches!(r, Record::Block(b) if !b.txs.is_empty()))
    else {
        panic!("a block with transactions")
    };
    let call = |api: &mut Api, f: &dyn Fn(&mut wire::Tx)| {
        let mut t = tx(&first.txs[0]);
        f(&mut t);
        api.add_tx(2, t).unwrap_err().to_string()
    };
    let error = call(&mut api, &|t| t.proof[3] = wire::Bin32([0xff; 32]));
    assert!(error.contains("proof[3]") && error.contains("canonical"), "{error}");
    let error = call(&mut api, &|t| {
        t.public_inputs.pop();
    });
    assert!(error.contains("publicInputs") && error.contains("kernel"), "{error}");
    let error = call(&mut api, &|t| {
        t.contract_class_log_fields = vec![Vec::new(), Vec::new()];
    });
    assert!(error.contains("at most one"), "{error}");
    assert!(
        api.status(Some(2)).unwrap().epochs[0].failure.is_none(),
        "a request that is refused before it runs does not poison the epoch"
    );
}

/// The conversion back from the messages is lossless: every record of the recorded epochs gives
/// the library input it was made from.
#[test]
fn the_messages_convert_back_to_the_same_library_inputs() {
    for name in ["epoch-32-sha256", "epoch-72-sha256"] {
        let Some(dir) = fixture(name) else { continue };
        let records = read_records(&dir.join("run.bin")).expect("reads the request log");
        let (start, rest) = parts(&records);
        let request =
            start_request(1, &start, seeded(Path::new("seed")), Path::new("w"), &Setup::default());
        assert!(inverse::epoch_start(&request).expect("converts") == start, "{name}: the start");
        let mut blocks = 0;
        for record in rest {
            match record {
                Record::Block(b) => {
                    let request = wire::EpochBuilderAddBlock::new(
                        1,
                        header(&b.header),
                        b.l1_to_l2_messages.iter().map(|m| w(*m)).collect(),
                        b.txs.iter().map(tx).collect(),
                    );
                    assert!(
                        inverse::block(&request).expect("converts") == **b,
                        "{name}: block {}",
                        number(b)
                    );
                    blocks += 1;
                }
                Record::EndCheckpoint(c) => {
                    let request =
                        wire::EpochBuilderEndCheckpoint::new(1, checkpoint_header(&c.header));
                    assert!(
                        inverse::checkpoint(0, &request).expect("converts") == **c,
                        "{name}: a checkpoint"
                    );
                }
                Record::Start(_) => unreachable!(),
            }
        }
        assert!(blocks > 0);
    }
}

/// The wire transaction of a leanVM v1a transaction (`aztec_epoch_builder::leanvm::V1aTx`'s
/// payload): its kernel public inputs are its anchor header then zeros (the service reads the
/// header alone), its leanVM statement and program, and no Chonk proof.
#[cfg(feature = "leanvm")]
fn leanvm_tx(t: &TxInput) -> wire::Tx {
    let v1a = aztec_epoch_builder::leanvm::V1aTx::decode(&t.proof).expect("a v1a payload");
    let mut public_inputs: Vec<wire::Fr> = v1a.anchor_header.iter().map(|f| w(*f)).collect();
    public_inputs.resize(TxKind::Private.kernel_length(), w(Fr::ZERO));
    wire::Tx {
        is_public: false,
        public_inputs,
        proof: Vec::new(),
        calldata: Vec::new(),
        contract_class_log_fields: Vec::new(),
        lean_vm: Some(wire::LeanVmTx { program: u32::from(v1a.program), statement: v1a.statement }),
    }
}

/// The synthetic epoch around real v1a client a (`aztec-epoch-leanvm` `tests/builder_agg.rs`, which
/// records it with `AZTEC_LEANVM_REAL_RECORD_DIR`) through the service started with
/// `--route leanvm-agg-v1a`: the digest is the builder's, with the real aggregate of the client
/// proof given at Finish; a Chonk-shaped transaction and a finish without the aggregate are
/// refused. Variables: `AZTEC_LEANVM_REAL_RUN` (the recorded directory), `AZTEC_LEANVM_REAL_AGG1`
/// (the aggregate), `AZTEC_LEANVM_REAL_KEY` (the key directory).
#[cfg(feature = "leanvm")]
#[test]
fn a_leanvm_v1a_epoch_through_the_leanvm_route_service() {
    let vars = ["AZTEC_LEANVM_REAL_RUN", "AZTEC_LEANVM_REAL_AGG1", "AZTEC_LEANVM_REAL_KEY"];
    let Some([run, agg, key]) = vars
        .iter()
        .map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect::<Option<Vec<_>>>()
        .map(|v| <[PathBuf; 3]>::try_from(v).unwrap())
    else {
        eprintln!("{vars:?} are not all set: skipped");
        return;
    };
    let records = read_records(&run.join("run.bin")).expect("reads the request log");
    let (start, rest) = parts(&records);
    let root = hex(&start.constants.vk_tree_root.to_be_bytes());
    let key = key.to_string_lossy().into_owned();
    let server = Server::spawn_with(
        "leanvm",
        &["--route", "leanvm-agg-v1a", "--agg-key", &key, "--vk-tree-root", &root],
    );
    let mut api = server.api();
    start_epoch(&mut api, 1, &start, seeded(&run.join("seed.bin")), &server, &Setup::default())
        .expect("starts");
    for record in rest {
        match record {
            Record::Block(b) => {
                let chonk_shaped = wire::Tx { lean_vm: None, ..leanvm_tx(&b.txs[0]) };
                let chonk_shaped = api.add_tx(1, chonk_shaped).unwrap_err();
                assert!(chonk_shaped.to_string().contains("leanVm: missing"), "{chonk_shaped}");
                let added = api.add_tx(1, leanvm_tx(&b.txs[0])).expect("adds the tx");
                assert_eq!(added.cached_proofs, 1);
                api.add_block(
                    1,
                    header(&b.header),
                    b.l1_to_l2_messages.iter().map(|m| w(*m)).collect(),
                    b.txs.iter().map(leanvm_tx).collect(),
                )
                .unwrap_or_else(|e| panic!("block {}: {e}", number(b)));
            }
            Record::EndCheckpoint(c) => {
                end_checkpoint(&mut api, 1, c).expect("ends the checkpoint");
            }
            Record::Start(_) => panic!("a start in the middle"),
        }
    }
    let out = server.path("input.bin");
    let missing = api
        .finish(1, out.to_string_lossy().into_owned(), Some(true), Some(false), None)
        .unwrap_err();
    eprintln!("finish without the aggregate: {missing}");
    let response = api
        .finish(
            1,
            out.to_string_lossy().into_owned(),
            Some(true),
            Some(true),
            Some(agg.to_string_lossy().into_owned()),
        )
        .expect("finishes with the aggregate, and the program accepts the input");
    let expected = fs::read(run.join("input.out")).expect("reads the digest");
    eprintln!(
        "leanVM route service: digest {} ({} B)",
        hex(&response.digest),
        response.input_bytes
    );
    assert_eq!(response.digest, expected);
    assert_eq!(response.txs, 1);
}
