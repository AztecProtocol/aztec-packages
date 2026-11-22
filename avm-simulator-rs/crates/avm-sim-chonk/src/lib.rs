//! A verifier of Chonk proofs (Aztec's client IVC proofs) for the AVM simulator's zkVM guests.
//!
//! Extracted from bb-ref (a Rust reimplementation of barretenberg) and adapted to `no_std` and to
//! `avm-sim-crypto`'s field and curve types, which use the zkVMs' precompiles. Each module names
//! the bb-ref file it follows. The verifier reduces a proof to its pairing checks and its TripleIPA
//! claim; the TripleIPA check itself is in `avm-sim-ipa` (`triple_ipa`), which holds the SRS.
//! [`reduce_deferred`] leaves the claim's commitments as their terms, for a caller that checks
//! them with other proofs' instead of computing them.
//!
//! The transcript derives its challenges with Poseidon2, as bb does by default, or with Keccak-256
//! or SHA-256, as bb does with `BB_CHONK_TRANSCRIPT=keccak` or `sha256` ([`Oracle`]). The zkVM
//! programs verify SHA-256 transcripts ([`PROGRAM_ORACLE`]): their SHA-256 precompiles make them
//! cheaper to prove than Keccak's, and both far cheaper than Poseidon2's.
#![no_std]

extern crate alloc;
#[cfg(any(feature = "trace", feature = "host"))]
extern crate std;

pub mod batch;
pub mod claim;
pub mod codec;
pub mod eccvm;
pub mod field;
pub mod flavor;
pub mod group;
#[cfg(feature = "host")]
pub mod host;
pub mod joint;
pub mod merge;
pub mod oink;
pub mod pcs;
pub mod proof;
pub mod relations;
pub mod stats;
pub mod sumcheck;
pub mod transcript;
pub mod translator;
pub mod verifier;
pub mod vk;

pub use transcript::{Oracle, PROGRAM_ORACLE};
pub use verifier::{
    DeferredTripleIpa, HidingKernelIo, HidingVk, PairingTerms, Reduced, pairing_points, reduce,
    reduce_deferred, verify,
};

/// The aztec-packages commit whose Chonk proof format this verifier matches.
pub const BB_COMMIT: &str = "764fd575e2";
/// The bb-ref commit the verifier was extracted from.
pub const BB_REF_COMMIT: &str = "acae7e3";

/// Why a proof is not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyError {
    /// The proof or the VK is not well formed: wrong lengths, a field element not below its
    /// modulus, a point not on its curve.
    Malformed(&'static str),
    /// A check of the verification failed; the text names it.
    Rejected(&'static str),
}
