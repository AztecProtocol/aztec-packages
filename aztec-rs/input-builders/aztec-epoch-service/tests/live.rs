//! The live sources' wiring in the service, over backends that answer from memory: what the
//! service reports when a read fails, and the seed a recording epoch keeps.

use aztec_core::types::MerkleTreeId;
use aztec_crypto::Fr;
use aztec_epoch_builder::seed::ContractBase;
use aztec_epoch_service::live::live;
use aztec_epoch_sources::cdb_wire::{
    self, CdbGetContractClassResponse, CdbGetContractInstanceResponse,
};
use aztec_epoch_sources::wsdb_wire::{self, Bin32, IpcError, WsdbGetTreeInfoResponse};
use aztec_epoch_sources::{CdbContractBase, WsdbStartState};

/// A wsdb that answers the five `GetTreeInfo` calls a start state makes when it is created, and
/// fails every call after them as a database that pruned the block's history does.
#[derive(Default)]
struct PrunedWsdb {
    calls: usize,
}

impl wsdb_wire::Backend for PrunedWsdb {
    fn call(&mut self, _: &[u8]) -> wsdb_wire::Result<Vec<u8>> {
        self.calls += 1;
        if self.calls > 5 {
            return Err(IpcError::Backend("unknown block 5: its history was pruned".into()));
        }
        let info = WsdbGetTreeInfoResponse { tree_id: 0, root: Bin32([0; 32]), size: 1, depth: 40 };
        Ok(rmp_serde::to_vec_named(&wsdb_wire::Response::WsdbGetTreeInfoResponse(info)).unwrap())
    }

    fn destroy(&mut self) -> wsdb_wire::Result<()> {
        Ok(())
    }
}

/// A cdb that knows no contract.
struct EmptyCdb;

impl cdb_wire::Backend for EmptyCdb {
    fn call(&mut self, request: &[u8]) -> cdb_wire::Result<Vec<u8>> {
        let asks_for_a_class = request.windows(16).any(|w| w == b"CdbGetContractCl");
        let response = if asks_for_a_class {
            cdb_wire::Response::CdbGetContractClassResponse(CdbGetContractClassResponse {
                contract_class: None,
            })
        } else {
            cdb_wire::Response::CdbGetContractInstanceResponse(CdbGetContractInstanceResponse {
                instance: None,
            })
        };
        Ok(rmp_serde::to_vec_named(&response).unwrap())
    }

    fn destroy(&mut self) -> cdb_wire::Result<()> {
        Ok(())
    }
}

#[test]
fn a_failed_read_names_the_database_and_the_start_block() {
    let state = WsdbStartState::new(PrunedWsdb::default(), 5).expect("the tree infos");
    let (mut sources, handles) = live(state, CdbContractBase::new(EmptyCdb, 1), false);
    assert!(handles.diagnostics().is_none(), "nothing failed yet");

    let mut path = [Fr::ZERO; 42];
    let result = sources.start.siblings(MerkleTreeId::NoteHashTree, 3, &mut path);
    assert!(result.is_err(), "the trees see a failed read");
    let notes = handles.diagnostics().expect("the reason is kept");
    assert!(notes.contains("start block 5"), "{notes}");
    assert!(notes.contains("history was pruned"), "{notes}");
    assert!(notes.contains("must restart"), "{notes}");
}

#[test]
fn a_contract_the_database_does_not_have_is_named() {
    let state = WsdbStartState::new(PrunedWsdb::default(), 5).expect("the tree infos");
    let (mut sources, handles) = live(state, CdbContractBase::new(EmptyCdb, 1), false);
    let address = Fr::from_u64(0x1234abcd);
    assert!(sources.base.instance(&address).expect("an answer").is_none());
    let notes = handles.diagnostics().expect("the missing instance is listed");
    assert!(notes.contains(&format!("{address:?}")), "{notes}");
    assert!(notes.contains("aborting and starting the epoch again"), "{notes}");
    assert_eq!(handles.calls().1, Some(1));

    let class = Fr::from_u64(0x77);
    assert!(sources.base.class(&class).expect("an answer").is_none());
    let notes = handles.diagnostics().expect("the missing class is listed");
    assert!(notes.contains(&format!("{class:?}")), "{notes}");
}

#[test]
fn a_recording_epoch_keeps_a_seed_of_its_answers() {
    let state = WsdbStartState::new(PrunedWsdb::default(), 5).expect("the tree infos");
    let (mut sources, handles) = live(state, CdbContractBase::new(EmptyCdb, 1), true);
    assert!(sources.base.instance(&Fr::from_u64(9)).expect("an answer").is_none());
    let seed = handles.seed().expect("a recording epoch has a seed");
    let (_, mut replay) = seed.sources();
    assert!(replay.instance(&Fr::from_u64(9)).expect("the recorded answer").is_none());
    assert!(replay.instance(&Fr::from_u64(10)).is_err(), "what was not asked is not answered");

    let (_, plain) = live(
        WsdbStartState::new(PrunedWsdb::default(), 5).unwrap(),
        CdbContractBase::new(EmptyCdb, 1),
        false,
    );
    assert!(plain.seed().is_none());
}
