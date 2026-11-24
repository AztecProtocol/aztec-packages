//! A live epoch's start through the service, against a reference world state database
//! (`wsdb-ref`) on a socket: the start block's state is checked against the previous block's header,
//! the epoch then starts over the database's paths. Both servers are child
//! processes in a temporary directory, killed when the test ends. The test skips, with a note,
//! when `wsdb-ref` is not built.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use aztec_core::constants::{
    ARCHIVE_HEIGHT, DOM_SEP__BLOCK_HEADER_HASH, L1_TO_L2_MSG_TREE_HEIGHT, NOTE_HASH_TREE_HEIGHT,
    NULLIFIER_TREE_HEIGHT, PUBLIC_DATA_TREE_HEIGHT,
};
use aztec_core::types::{AppendOnlyTreeSnapshot, MerkleTreeId, TreeSnapshots};
use aztec_crypto::Fr;
use aztec_epoch::header::BlockHeader;
use aztec_epoch_service::wire::{self, EpochBuilderApi};
use aztec_epoch_sources::wsdb_wire::{
    Bin32, TreeHeight, TreePrefill, TreeStateReference, WorldStateRevision, WsdbApi,
};
use ipc_runtime::IpcClient;

struct Process {
    child: Child,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn(binary: &Path, args: &[&str]) -> Process {
    let child = Command::new(binary)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawns");
    Process { child }
}

fn connect(process: &mut Process, socket: &str) -> IpcClient {
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Some(status) = process.child.try_wait().expect("polls") {
            panic!("a server exited at startup: {status}");
        }
        match IpcClient::from_path(socket) {
            Ok(client) => return client,
            Err(e) if Instant::now() > deadline => panic!("cannot connect to {socket}: {e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn wire_fr(value: Fr) -> Bin32 {
    Bin32(value.to_be_bytes())
}

fn svc(value: Fr) -> wire::Bin32 {
    wire::Bin32(value.to_be_bytes())
}

fn snapshot(root: Fr, size: u64) -> AppendOnlyTreeSnapshot {
    AppendOnlyTreeSnapshot { root, next_available_leaf_index: size }
}

fn tree(admin: &mut WsdbApi<IpcClient>, tree: MerkleTreeId, block: u32) -> AppendOnlyTreeSnapshot {
    let revision =
        WorldStateRevision { fork_id: 0, block_number: block, include_uncommitted: false };
    let info = admin.get_tree_info(tree as u32, revision).expect("tree info");
    snapshot(Fr::from_be_bytes_canonical(&info.root.0).expect("canonical"), info.size)
}

fn state_of(admin: &mut WsdbApi<IpcClient>, block: u32) -> TreeSnapshots {
    TreeSnapshots {
        l1_to_l2_message_tree: tree(admin, MerkleTreeId::L1ToL2MessageTree, block),
        note_hash_tree: tree(admin, MerkleTreeId::NoteHashTree, block),
        nullifier_tree: tree(admin, MerkleTreeId::NullifierTree, block),
        public_data_tree: tree(admin, MerkleTreeId::PublicDataTree, block),
    }
}

fn references(state: &TreeSnapshots) -> Vec<TreeStateReference> {
    let entry = |tree_id: MerkleTreeId, s: &AppendOnlyTreeSnapshot| TreeStateReference {
        tree_id: tree_id as u32,
        root: wire_fr(s.root),
        size: s.next_available_leaf_index,
    };
    vec![
        entry(MerkleTreeId::NullifierTree, &state.nullifier_tree),
        entry(MerkleTreeId::NoteHashTree, &state.note_hash_tree),
        entry(MerkleTreeId::PublicDataTree, &state.public_data_tree),
        entry(MerkleTreeId::L1ToL2MessageTree, &state.l1_to_l2_message_tree),
    ]
}

fn snapshot_wire(s: &AppendOnlyTreeSnapshot) -> wire::TreeSnapshot {
    wire::TreeSnapshot { root: svc(s.root), next_available_leaf_index: s.next_available_leaf_index }
}

fn header_wire(h: &BlockHeader) -> wire::BlockHeader {
    let g = &h.global_variables;
    let zero = || svc(Fr::ZERO);
    wire::BlockHeader {
        last_archive: snapshot_wire(&h.last_archive),
        state: wire::State {
            l1_to_l2_message_tree: snapshot_wire(&h.state.l1_to_l2_message_tree),
            partial: wire::PartialState {
                note_hash_tree: snapshot_wire(&h.state.note_hash_tree),
                nullifier_tree: snapshot_wire(&h.state.nullifier_tree),
                public_data_tree: snapshot_wire(&h.state.public_data_tree),
            },
        },
        sponge_blob_hash: zero(),
        tx_effects_tree_root: zero(),
        global_variables: wire::GlobalVariables {
            chain_id: zero(),
            version: zero(),
            block_number: g.block_number,
            slot_number: 0,
            timestamp: 0,
            coinbase: zero(),
            fee_recipient: zero(),
            gas_fees: wire::GasFees { fee_per_da_gas: zero(), fee_per_l2_gas: zero() },
        },
        total_fees: zero(),
        total_mana_used: zero(),
    }
}

#[test]
fn a_live_start_checks_the_start_state_and_reads_it_from_the_database() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let wsdb = root.join("barretenberg/cpp/build/bin/wsdb-ref");
    if !wsdb.exists() {
        eprintln!("{} is not built: skipping this test", wsdb.display());
        return;
    }
    let dir: PathBuf =
        std::env::temp_dir().join(format!("aztec-epoch-service-wsdb-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("creates the scratch directory");
    let wsdb_socket = dir.join("wsdb.sock").to_string_lossy().into_owned();
    let service_socket = dir.join("builder.sock").to_string_lossy().into_owned();
    let mut database = spawn(&wsdb, &["msgpack", "run", "-i", &wsdb_socket]);
    let mut service =
        spawn(Path::new(env!("CARGO_BIN_EXE_aztec-epoch-builder")), &["--socket", &service_socket]);
    let mut run = || {
        let mut admin = WsdbApi::new(connect(&mut database, &wsdb_socket));
        let heights = [
            (0, NULLIFIER_TREE_HEIGHT),
            (1, NOTE_HASH_TREE_HEIGHT),
            (2, PUBLIC_DATA_TREE_HEIGHT),
            (3, L1_TO_L2_MSG_TREE_HEIGHT),
            (4, ARCHIVE_HEIGHT),
        ];
        admin
            .init(
                heights
                    .iter()
                    .map(|(tree_id, height)| TreeHeight { tree_id: *tree_id, height: *height })
                    .collect(),
                vec![TreePrefill { tree_id: 0, size: 128 }, TreePrefill { tree_id: 2, size: 128 }],
                vec![],
                vec![],
                0,
                DOM_SEP__BLOCK_HEADER_HASH.low_u64() as u32,
            )
            .expect("initializes the genesis");

        // Block 1 appends nothing: the header of it, whose hash the archive then holds, is the
        // previous block of the epoch.
        let genesis = state_of(&mut admin, 0);
        let mut previous = BlockHeader {
            last_archive: tree(&mut admin, MerkleTreeId::Archive, 0),
            state: genesis,
            ..BlockHeader::default()
        };
        previous.global_variables.block_number = 1;
        admin
            .sync_block(
                1,
                references(&genesis),
                wire_fr(previous.hash()),
                vec![],
                vec![],
                vec![],
                vec![],
                None,
                None,
            )
            .expect("syncs the empty block");
        let archive = tree(&mut admin, MerkleTreeId::Archive, 1);

        let mut api = EpochBuilderApi::new(connect(&mut service, &service_socket));
        let sources = |wsdb: &str, cdb: &str| wire::Sources {
            wsdb_socket: Some(wsdb.into()),
            cdb_socket: Some(cdb.into()),
            cdb_fork_id: Some(1),
            seed_path: None,
        };
        let work = dir.join("work").to_string_lossy().into_owned();
        let start = |api: &mut EpochBuilderApi<IpcClient>,
                     header: &BlockHeader,
                     archive: Fr,
                     sources: wire::Sources| {
            let zero = || svc(Fr::ZERO);
            api.start_epoch(
                1,
                wire::Constants {
                    chain_id: zero(),
                    version: zero(),
                    vk_tree_root: zero(),
                    protocol_contracts_hash: zero(),
                    prover_id: zero(),
                },
                vec![zero(); 11],
                header_wire(header),
                svc(archive),
                zero(),
                sources,
                None,
                work.clone(),
                None,
                None,
            )
        };

        // A start state that is not the previous block's is refused with the tree named.
        let mut wrong = previous.clone();
        wrong.state.nullifier_tree.root = Fr::from_u64(5);
        let error = start(&mut api, &wrong, archive.root, sources(&wsdb_socket, &wsdb_socket))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("nullifierTree") && error.contains("not the previous block's"),
            "{error}"
        );
        let error =
            start(&mut api, &previous, Fr::from_u64(6), sources(&wsdb_socket, &wsdb_socket))
                .unwrap_err()
                .to_string();
        assert!(error.contains("previousArchiveRoot"), "{error}");

        // A start block the database does not have says its history is not there.
        let mut beyond = previous.clone();
        beyond.global_variables.block_number = 9;
        let error = start(&mut api, &beyond, archive.root, sources(&wsdb_socket, &wsdb_socket))
            .unwrap_err()
            .to_string();
        assert!(error.contains("start block 9") && error.contains("history"), "{error}");

        // A contract database that is not there is named.
        let missing = dir.join("missing-cdb.sock").to_string_lossy().into_owned();
        let error = start(&mut api, &previous, archive.root, sources(&wsdb_socket, &missing))
            .unwrap_err()
            .to_string();
        assert!(error.contains("cdb") && error.contains("missing-cdb.sock"), "{error}");
        assert!(api.status(None).unwrap().epochs.is_empty());

        // The epoch starts, reading the start state's paths from the database.
        let started = start(&mut api, &previous, archive.root, sources(&wsdb_socket, &wsdb_socket))
            .expect("starts");
        assert_eq!(started.first_block, 2);
        let status = api.status(Some(1)).unwrap().epochs.remove(0);
        assert!(status.wsdb_calls.is_some_and(|calls| calls >= 5), "{status:?}");
        assert!(status.wsdb_micros.is_some_and(|micros| micros > 0), "{status:?}");
        assert_eq!(status.cdb_calls, Some(0));
        assert_eq!(status.cdb_micros, Some(0));
    };
    run();
    let _ = fs::remove_dir_all(&dir);
}
