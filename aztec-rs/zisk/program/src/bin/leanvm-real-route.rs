//! The aggregate route over REAL leanVM client proofs (`aztec_epoch_leanvm::agg::LeanVmAggEpochV1a`)
//! as a ZisK program, at route level: per transaction `reduce` (v1a decode, anchor opening, kernel
//! map, `D`, tx base output), then `finish` (the epoch statement over `(program, D)` and ONE
//! aggregate verified with the compiled-in key v3, `AZTEC_LEANVM_AGG_KEY_DIR`: `key.txt` and
//! `merge.hdr`). No world state: the epoch around the transactions is not run.
//!
//! Input frames: a mode byte. Mode 0, the aggregate alone: `L_n` (32 bytes), the aggregate. Mode 1,
//! the route: `vk_tree_root` (32 bytes big-endian), the transaction count (u32 LE), per transaction
//! its first frame (program index || v1a statement) and its anchor header (23 fields, 32 bytes
//! big-endian each), then the aggregate. It commits `L_n` and, in mode 1, every transaction's tx
//! hash. A refused input panics.
#![no_main]
ziskos::entrypoint!(main);

#[path = "../words.rs"]
mod words;

use aztec_chonk::group::KzgPairingCheck;
use aztec_crypto::advice::InPlace;
use aztec_epoch::kernel::TxKind;
use aztec_epoch::Route;
use aztec_epoch_leanvm::agg::{AggregateVerifier, LeanVmAggEpochV1a};

#[repr(C, align(8))]
struct Aligned<T: ?Sized>(T);

const KEY_TXT: &str = include_str!(concat!(env!("AZTEC_LEANVM_AGG_KEY_DIR"), "/key.txt"));
static MERGE_HDR: &Aligned<[u8]> =
    &Aligned(*include_bytes!(concat!(env!("AZTEC_LEANVM_AGG_KEY_DIR"), "/merge.hdr")));

/// The route's `finish` checks no pairing.
struct NoPairing;

impl KzgPairingCheck for NoPairing {
    fn check(&self, _: &aztec_crypto::G1, _: &aztec_crypto::G1) -> bool {
        panic!("the leanVM aggregate route checks no pairing")
    }
}

fn main() {
    let verifier = aztec_epoch_leanvm::LeanVmAggVerifier::from_parts_trusted_any(
        KEY_TXT,
        &[words::as_words(&MERGE_HDR.0)],
    )
    .unwrap_or_else(|e| panic!("the aggregate's key: {e:?}"));
    let mode = ziskos::io::read_slice()[0];
    if mode == 0 {
        let l_n: [u8; 32] = ziskos::io::read_slice().try_into().expect("a 32-byte statement");
        let proof = ziskos::io::read_slice();
        verifier.verify(&l_n, proof).unwrap_or_else(|e| panic!("the aggregate is refused: {e:?}"));
        ziskos::io::commit_slice(&l_n);
        return;
    }
    let vk = aztec_epoch_leanvm::decode_fields(ziskos::io::read_slice()).expect("vk_tree_root");
    let route = LeanVmAggEpochV1a { verifier, vk_tree_root: vk[0] };
    let n = u32::from_le_bytes(ziskos::io::read_slice().try_into().expect("a u32 count"));
    let mut reduced = Vec::new();
    let mut tx_hashes = Vec::new();
    for _ in 0..n {
        let first = ziskos::io::read_slice();
        let header = aztec_epoch_leanvm::decode_fields(ziskos::io::read_slice()).expect("a header");
        let words = aztec_epoch_leanvm::encode_field_words(&header);
        let (out, r) = route
            .reduce(&(first, words.as_slice()), TxKind::Private, &InPlace)
            .unwrap_or_else(|e| panic!("a transaction is refused: {e:?}"));
        tx_hashes.push(out[TxKind::Private.kernel_length()]);
        reduced.push(r);
    }
    let agg = ziskos::io::read_slice();
    let l_n = aztec_epoch_leanvm::agg::epoch_statement(route.verifier.seeds(), &reduced)
        .expect("every program has a seed");
    route
        .finish(reduced, &agg, &NoPairing, &InPlace)
        .unwrap_or_else(|e| panic!("the epoch's aggregate is refused: {e:?}"));
    ziskos::io::commit_slice(&l_n);
    for h in tx_hashes {
        ziskos::io::commit_slice(&h.to_be_bytes());
    }
}
