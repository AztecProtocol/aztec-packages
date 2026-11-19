//! Field and hash primitives for the AVM simulator.
//!
//! No code outside this crate names an arkworks type, so the backend can be replaced (for example
//! by a zkVM-accelerated field) without touching the simulator.
#![no_std]

#[cfg(test)]
extern crate alloc;

pub mod advice;
mod fq;
mod fr;
pub mod grumpkin;
pub mod keccak;
pub mod poseidon2;
pub mod sha256;
#[cfg(zkvm = "sp1")]
mod sp1;
#[cfg(zkvm = "zisk")]
mod zisk;

pub use fq::Fq;
pub use fr::{Fr, FrKey};
pub use grumpkin::Point;
pub use keccak::keccakf1600;
pub use sha256::{sha256, sha256_compression};
