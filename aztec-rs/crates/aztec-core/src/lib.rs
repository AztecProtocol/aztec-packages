//! Aztec protocol types, constants, hashing and world-state trees, shared by the AVM simulator, the
//! proof verifiers and the epoch programs.
//!
//! The world-state [`trees`] are checked lazily against the roots they start from.
#![no_std]
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)
)]

extern crate alloc;

pub mod class_validator;
pub mod constants;
pub mod fixed_vec;
pub mod hashing;
#[cfg(feature = "pq1fr")]
pub mod pq1fr;
pub mod trees;
pub mod types;

pub use aztec_crypto as crypto;
pub use aztec_crypto::{Fr, FrKey, Point};
