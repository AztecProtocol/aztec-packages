//! The AVM fast simulator.
//!
//! This simulator is unconstrained: it trusts the answers of its world-state and contract DBs and
//! performs no Merkle, hashing or derivation checks, exactly like the C++ fast simulator.
#![no_std]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)
)]

extern crate alloc;

pub mod addressing;
pub mod alu;
pub mod constants;
pub mod errors;
pub mod fixed_vec;
pub mod gas;
pub mod instruction;
pub mod memory;
pub mod opcodes;
pub mod tagged_value;
pub mod types;

pub use avm_sim_crypto as crypto;
pub use avm_sim_crypto::{Fr, FrKey, Point};
