//! The AVM fast simulator.
//!
//! The simulator trusts the answers of its world-state and contract DBs and performs no hashing or
//! derivation checks, like the C++ fast simulator. Its world-state DB can be the checked trees of
//! [`trees`], which check every read against the roots they start from; the contract DB is not
//! checked. Unlike the C++ simulator, it hashes each bytecode it retrieves, with SHA-256 rather
//! than the Poseidon2 of its public bytecode commitment, from which the class id derives, but
//! checks nothing against the hash.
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
pub mod trees;
pub mod tx_execution;
pub mod types;
pub mod world_state;

#[cfg(test)]
mod testing;

pub use avm_sim_crypto as crypto;
pub use avm_sim_crypto::{Fr, FrKey, Point};
pub use contracts::BatchBytecodes;
pub use errors::SimulationError;
pub use simulate::{
    BatchCache, simulate_fast, simulate_fast_in_batch, simulate_fast_with_hinted_dbs,
    simulate_fast_with_hinted_dbs_and_advisor,
};
