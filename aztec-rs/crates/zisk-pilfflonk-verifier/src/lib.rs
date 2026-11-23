//! A verifier of the pilfflonk SNARK proofs ZisK makes with its blake3 proving key, for Aztec's
//! zkVM guests.
//!
//! It is a port of the Solidity verifier generated for the release's key
//! (`l1-contracts/src/vendor/zisk/blake3/PilfflonkVerifier.sol`), which accepts what the JS verifier
//! of `pilfflonk` accepts. The key's constants and the constraint check of its qVerifier are lifted
//! from that contract by `scripts/gen_from_solidity.py` (`generated.rs`). A proof is 211 words: the
//! commitments of the committed polynomials, `[W]` and `[W']`, the evaluations, and the inverses
//! `inv` and `invZh` the prover supplies and the verifier checks.
#![no_std]

extern crate alloc;
#[cfg(feature = "host")]
#[macro_use]
extern crate std;

pub mod fixed;
mod generated;
#[cfg(feature = "host")]
pub mod host;
#[cfg(feature = "host")]
pub mod host_pairing;
mod msm;
pub mod verifier;

pub use generated::{G2, G2_ONE, G2_X};
pub use verifier::{Error, PairingCheck, public_input, verify, verify_program};

/// The number of 32-byte words of a proof.
pub const PROOF_WORDS: usize = 211;
/// The size of a proof.
pub const PROOF_BYTES: usize = PROOF_WORDS * 32;
/// The size of the public values: ZisK's 64 public outputs, each as 8 little-endian bytes.
pub const PUBLIC_VALUES_BYTES: usize = 512;

/// The key of the release's final aggregation circuit (`vadcop_final`), which the public input
/// binds: a release constant, never a value taken from a proof.
pub const ROOT_C_VADCOP_FINAL: [u8; 32] = [
    0xed, 0xf3, 0xa1, 0xf8, 0x10, 0xd9, 0x57, 0x64, 0xe9, 0x9c, 0x0d, 0xb7, 0xaf, 0xfc, 0x52, 0x91,
    0x8f, 0x3b, 0xbc, 0x74, 0x44, 0xf2, 0x22, 0x89, 0x1d, 0x16, 0x75, 0x89, 0x7a, 0x63, 0xcb, 0x2d,
];
