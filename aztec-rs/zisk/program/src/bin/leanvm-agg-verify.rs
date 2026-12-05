//! The epoch aggregate's verification alone, as a ZisK program: what `leanvm-agg-epoch` spends in
//! `LeanVmAggVerifier` (key setup, then `AggKey::verify`). Input frames: the epoch statement
//! `L_n` (32 bytes), the aggregate proof. It commits `L_n` and panics on a refused aggregate. For
//! measuring the split of the epoch program's steps (leanvm-bake `aztec_turbo/EPOCH-AGG.md`).
#![no_main]
#![cfg_attr(feature = "no-dma", no_builtins)]
ziskos::entrypoint!(main);

#[cfg(feature = "no-dma")]
#[path = "../mem.rs"]
mod mem;
#[path = "../words.rs"]
mod words;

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
        .unwrap_or_else(|e| panic!("the aggregate's key: {e:?}"));
    let l_n: [u8; 32] = ziskos::io::read_slice().try_into().expect("a 32-byte statement");
    let proof = ziskos::io::read_slice();
    aztec_epoch_leanvm::agg::AggregateVerifier::verify(&verifier, &l_n, proof)
        .unwrap_or_else(|e| panic!("the aggregate is refused: {e:?}"));
    ziskos::io::commit_slice(&l_n);
}
