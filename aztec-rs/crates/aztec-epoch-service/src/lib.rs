//! The epoch input builder as a service. The schema
//! (`aztec-epoch-builder/epoch_builder_schema.jsonc`) is the wire contract: its comments say which
//! TypeScript expression each field is copied from. This crate holds
//!
//! - [`wire`]: the types and the client generated from the schema by ipc-codegen (see `build.rs`);
//! - [`convert`]: the requests' conversion into the library's inputs;
//! - [`service`]: the open epochs and the generated server's handler;
//! - [`live`]: the live and seeded sources an epoch is started with, with the handles the service
//!   keeps for their errors and seeds.
//!
//! The `aztec-epoch-builder` binary serves it on a socket. The crate is host only.

pub mod convert;
pub mod live;
pub mod service;

#[rustfmt::skip]
#[allow(warnings, clippy::all)]
#[path = "../generated/api/mod.rs"]
mod api;

/// The generated wire types and client of the schema.
pub mod wire {
    pub use crate::api::backend::Backend;
    pub use crate::api::epoch_builder_client::EpochBuilderApi;
    pub use crate::api::epoch_builder_types::*;
    pub use crate::api::error::{IpcError, Result};
}

/// The generated server dispatch.
pub mod server {
    pub use crate::api::epoch_builder_server::{Handler, Responder, handle_request};
}
