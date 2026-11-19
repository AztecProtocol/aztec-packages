//! The epoch program: the work above the tx bases for a range of checkpoints, in one zkVM run.
#![no_std]

extern crate alloc;

pub mod kernel;

/// Why an epoch was rejected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EpochError {
    /// The input is malformed.
    Input(&'static str),
}
