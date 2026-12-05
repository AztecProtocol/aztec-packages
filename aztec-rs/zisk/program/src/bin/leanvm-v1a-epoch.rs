//! The epoch program over REAL leanVM client proofs as a ZisK program: `aztec_epoch` on the route
//! `aztec_epoch_leanvm::agg::LeanVmAggEpochV1a`. Each transaction is its v1a TxStatement (with the
//! index of its client program in the aggregate's library) and its 23-field anchor header; the
//! route decodes the statement, checks the anchor opening, maps it to the private kernel's public
//! inputs and computes its `D`. At the end the epoch statement `L_n` over `(program, D)` in epoch
//! order is checked against ONE post-quantum leanVM proof, the aggregate of the epoch's client
//! proofs (leanvm-bake's `turbo-agg-verifier`). Everything else (trees, blobs, output) is the
//! chonk-epoch program's. It commits the epoch's digest; a rejected epoch panics.
//!
//! The aggregate's key is compiled in from `AZTEC_LEANVM_AGG_KEY_DIR` (leanvm-bench
//! `turbo-agg-key`, v3 for plain library-form children or v4 for ZK-PCS ones): `key.txt` (the
//! pinned `BAKE_*` switches, the client programs' seeds, the merge program's IV) and `merge.hdr`.
//! The switches are pinned and the environment is never read (the verifier's `no-env`).
//!
//! The route's `vk_tree_root` (every statement's kernel id must equal it) is the epoch's own
//! `constants.vk_tree_root`, read from the epoch frame: the epoch program checks every kernel's
//! `vk_tree_root` against the same constant and commits it in the output, which L1 compares with
//! its configuration.
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[path = "../free_calls.rs"]
mod free_calls;
#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;
#[path = "../pairing.rs"]
mod pairing;
#[path = "../words.rs"]
mod words;

use aztec_epoch::input::{EpochFrame, Frames};
use aztec_epoch_leanvm::agg::LeanVmAggEpochV1a;
use free_calls::FreeCalls;
use pairing::ZiskPairing;

/// The input's frames, where ZisK maps them; the first (the epoch frame, which the program reads
/// once to take its `vk_tree_root`) is given back before the rest.
struct ZiskFrames {
    first: Option<&'static [u8]>,
}

impl ZiskFrames {
    fn next(&mut self) -> &'static [u8] {
        self.first.take().unwrap_or_else(ziskos::io::read_slice)
    }
}

impl Frames<'static> for ZiskFrames {
    fn bytes(&mut self) -> Option<&'static [u8]> {
        Some(self.next())
    }

    fn words(&mut self) -> Option<&'static [u64]> {
        Some(words::as_words(self.next()))
    }
}

/// Bytes aligned for words, so that the merge header is read in place as `u64`s.
#[repr(C, align(8))]
struct Aligned<T: ?Sized>(T);

const KEY_TXT: &str = include_str!(concat!(env!("AZTEC_LEANVM_AGG_KEY_DIR"), "/key.txt"));
static MERGE_HDR: &Aligned<[u8]> =
    &Aligned(*include_bytes!(concat!(env!("AZTEC_LEANVM_AGG_KEY_DIR"), "/merge.hdr")));

fn main() {
    let verifier = aztec_epoch_leanvm::LeanVmAggVerifier::from_parts_trusted_any(
        KEY_TXT,
        &[words::as_words(&MERGE_HDR.0)],
    )
    .unwrap_or_else(|e| panic!("epoch program failed: the aggregate's key: {e:?}"));
    let first = ziskos::io::read_slice();
    let frame: EpochFrame = avm_guest::codec::decode(words::as_words(first))
        .unwrap_or_else(|_| panic!("epoch program failed: the epoch frame does not decode"));
    let route = LeanVmAggEpochV1a { verifier, vk_tree_root: frame.constants.vk_tree_root };
    let mut frames = ZiskFrames { first: Some(first) };
    let digest = aztec_epoch::run_frames(&mut frames, &route, &ZiskPairing, &FreeCalls)
        .unwrap_or_else(|e| panic!("epoch program failed: {e:?}"));
    ziskos::io::commit_slice(&digest);
}
