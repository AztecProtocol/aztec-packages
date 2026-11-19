//! A verifier of UltraHonk rollup proofs with a Keccak transcript (bb
//! `UltraVerifier_<UltraKeccakFlavor, RollupIO>`) for the AVM simulator's zkVM guests.
//!
//! It follows bb's native verifier and the Solidity verifier of the same flavor
//! (`barretenberg/sol/src/honk`), which differs only in carrying no IPA claim. A proof reduces to
//! a KZG pairing check, aggregated with the one its public inputs carry, and to the deferred IPA
//! claim of its public inputs. The IPA claim is returned with the IPA proof, which is not read.
#![no_std]

extern crate alloc;
#[cfg(feature = "trace")]
extern crate std;

pub mod batch;
pub mod codec;
pub mod flavor;
pub mod pcs;
pub mod relations;
pub mod stats;
pub mod sumcheck;
pub mod transcript;
pub mod verifier;
pub mod vk;

pub use avm_sim_chonk::VerifyError;
pub use verifier::{IpaClaim, PairingTerms, Reduced, RollupIo, pairing_points, reduce, verify};
pub use vk::HonkVk;

/// The aztec-packages commit whose Keccak rollup proof format this verifier matches.
pub const BB_COMMIT: &str = "7e37790c46";
