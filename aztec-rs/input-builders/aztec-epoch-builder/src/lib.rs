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
//! - [`file`]: an input file read back as the program's frames;
//! - [`derive`]: what the builder derives of a public transaction from its kernel output;
//! - [`route`]: the route the builder runs the epoch with, and what it makes of each transaction's
//!   Chonk proof ([`route::prepare`]);
//! - [`low_leaf`]: which leaf of an indexed tree a key's low-leaf witness must be;
//! - [`blob_fields`]: where a field of a checkpoint's blob is, for reports of a mismatch;
//! - [`builder`]: [`builder::EpochBuilder`], which drives the stepper block by block and writes
//!   the input;
//! - `leanvm` (feature `leanvm`): the leanVM aggregate host route and its transaction payloads;
//! - [`genesis`]: a start state held whole in memory, for epochs made up on a host.

pub mod blob_fields;
pub mod builder;
pub mod contracts;
pub mod derive;
pub mod env;
pub mod file;
pub mod genesis;
pub mod inputs;
#[cfg(feature = "leanvm")]
pub mod leanvm;
pub mod low_leaf;
pub mod route;
pub mod seed;
