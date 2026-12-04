//! The leanvm-epoch program as a ZisK program (`aztec_epoch` on the route of
//! `aztec_epoch_leanvm`): the chonk-epoch program with every transaction's Chonk (BN254) proof
//! replaced by its kernel public inputs and a post-quantum leanVM proof of them. It reads the
//! epoch's input frame by frame (`aztec_epoch::input`), verifies each transaction's leanVM proof
//! with leanvm-bake's verifier against the compiled-in client programs' bytecodes, on the public
//! input `statement_digest(kind, kernel public inputs)`, computes the tx hashes as the node does
//! (SHA-256), and runs the rest of the epoch as the chonk-epoch program does: the ties of the
//! public transactions to their kernels, the state transition, the blobs, and the output. It
//! commits the output's Keccak-256 digest, the same as the chonk-epoch program's for the same
//! epoch. A rejected epoch panics, so no valid proof of the execution exists.
//!
//! The route makes no pairing check; the blobs' BLS12-381 arithmetic and the hashes run on ZisK's
//! precompiles as in the chonk-epoch program. The leanVM verifier is plain integer arithmetic
//! (BLAKE3, Goldilocks-style field and extension arithmetic) without precompiles.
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

fn main() {
    let route = aztec_epoch_leanvm::LeanVmEpoch::compiled_in()
        .unwrap_or_else(|e| panic!("epoch program failed: a client program's bytecode: {e:?}"));
    let digest = aztec_epoch::run_frames(&mut ZiskFrames, &route, &ZiskPairing, &FreeCalls)
        .unwrap_or_else(|e| panic!("epoch program failed: {e:?}"));
    ziskos::io::commit_slice(&digest);
}
