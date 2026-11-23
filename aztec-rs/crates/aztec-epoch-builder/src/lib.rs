//! The host's epoch input builder: it drives the epoch program's stepper ([`aztec_epoch::Epoch`])
//! with recording readers, from the epoch's blocks as the node has them, so that the input it
//! makes holds exactly what the program replays.
//!
//! - [`inputs`]: what the builder takes, and its serialization;
//! - [`seed`]: the sources of what lives outside the epoch (the start state's witness and the
//!   contracts deployed before it), the recorders of their answers and the seed that replays them;
//! - [`contracts`]: the contracts the epoch's own transactions deploy, and the contract DB of a
//!   simulation;
//! - [`env`]: the recording environment the stepper runs in;
//! - [`convert`]: the converter from the fixture directories the previous loader reads.

pub mod contracts;
pub mod convert;
pub mod env;
pub mod inputs;
pub mod seed;
