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
pub mod context;
pub mod contracts;
pub mod db;
pub mod errors;
pub mod execution;
pub mod fixed_vec;
pub mod gas;
pub mod hashing;
pub mod hinted_db;
pub mod instruction;
pub mod instruction_cache;
pub mod memory;
pub mod opcodes;
pub mod simulate;
pub mod tagged_value;
pub mod to_radix;
pub mod tx_execution;
pub mod types;
pub mod world_state;

pub use avm_sim_crypto as crypto;
pub use avm_sim_crypto::{Fr, FrKey, Point};
pub use errors::SimulationError;
pub use simulate::{
    simulate_fast, simulate_fast_with_hinted_dbs, simulate_fast_with_hinted_dbs_and_advisor,
};
