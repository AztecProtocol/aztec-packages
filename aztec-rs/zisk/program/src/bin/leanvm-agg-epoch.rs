//! The leanvm-agg-epoch program as a ZisK program (`aztec_epoch` on the route of
//! `aztec_epoch_leanvm::agg`): the chonk-epoch program with every transaction's Chonk (BN254)
//! proof replaced by its kernel public inputs alone, and the epoch's IPA tail by ONE post-quantum
//! leanVM proof, the aggregate of the epoch's client proofs. Per transaction it computes the
//! statement digest `D` of the kernel public inputs; at the end the epoch statement `L_n` over
//! `(kind, D)` in epoch order, and verifies the aggregate against it with leanvm-bake's
//! `turbo-agg-verifier`. Everything else (trees, AVM, blobs, output) is the chonk-epoch
//! program's, so it commits the same digest. A rejected epoch panics.
//!
//! The aggregate's verification key is compiled in from `AZTEC_LEANVM_AGG_KEY_DIR` (leanvm-bench
//! `turbo-agg-key`): `key.txt` (the pinned `BAKE_*` switches, the client seeds, the merge
//! program's IV) and the four programs of the deferred claim as prepared words, read where the
//! image holds them (`verifier::Bytecode::from_static_prepared`: no decoding, no heap). The
//! switches are pinned and the environment is never read (the verifier's `no-env`).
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

use aztec_epoch::input::Frames;
use free_calls::FreeCalls;
use pairing::ZiskPairing;

/// The input's frames, where ZisK maps them.
struct ZiskFrames;

impl Frames<'static> for ZiskFrames {
    fn bytes(&mut self) -> Option<&'static [u8]> {
        Some(ziskos::io::read_slice())
    }

    fn words(&mut self) -> Option<&'static [u64]> {
        Some(words::as_words(ziskos::io::read_slice()))
    }
}

/// Bytes aligned for words, so that the prepared programs are read in place as `u64`s.
#[repr(C, align(8))]
struct Aligned<T: ?Sized>(T);

macro_rules! key_file {
    ($name:literal) => {{
        static FILE: &Aligned<[u8]> =
            &Aligned(*include_bytes!(concat!(env!("AZTEC_LEANVM_AGG_KEY_DIR"), "/", $name)));
        words::as_words(&FILE.0)
    }};
}

const KEY_TXT: &str = include_str!(concat!(env!("AZTEC_LEANVM_AGG_KEY_DIR"), "/key.txt"));

fn main() {
    #[cfg(not(feature = "agg-bc"))]
    let programs: [&'static [u64]; 4] = [
        key_file!("leaf.prep"),
        key_file!("merge.prep"),
        key_file!("lib0.prep"),
        key_file!("lib1.prep"),
    ];
    // Key v2 (D5): the merge program's header alone; the aggregate's opening discharges every
    // bytecode claim against the key's root.
    #[cfg(feature = "agg-bc")]
    let programs: [&'static [u64]; 1] = [key_file!("merge.hdr")];
    let verifier = aztec_epoch_leanvm::LeanVmAggVerifier::from_parts_trusted(KEY_TXT, &programs)
        .unwrap_or_else(|e| panic!("epoch program failed: the aggregate's key: {e:?}"));
    let route = aztec_epoch_leanvm::LeanVmAggEpoch { verifier };
    let digest = aztec_epoch::run_frames(&mut ZiskFrames, &route, &ZiskPairing, &FreeCalls)
        .unwrap_or_else(|e| panic!("epoch program failed: {e:?}"));
    ziskos::io::commit_slice(&digest);
}
