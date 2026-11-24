//! The epoch builder's real sources of what lives outside the epoch.
//!
//! - [`WsdbStartState`] is the builder's [`StartState`](aztec_epoch_builder::seed::StartState)
//!   over a world state database (wsdb): the trees at the block the epoch starts from, read-only.
//! - [`CdbContractBase`] is the builder's [`ContractBase`](aztec_epoch_builder::seed::ContractBase)
//!   over the node's contract database (cdb).
//!
//! Both are clients generated from the services' schemas by ipc-codegen (see `build.rs`), and
//! both cache every answer for their whole life, so a replay after a rollback asks the services
//! nothing and gets the same answers. Wrapped in
//! [`Hinting`](aztec_epoch_builder::seed::Hinting) and
//! [`HintingContracts`](aztec_epoch_builder::seed::HintingContracts) they record the seed that the
//! seeded sources replay.
//!
//! The crate is host only: no guest depends on it.

pub mod cdb;
pub mod wsdb;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// The time spent in a service's calls, shared between a source and the backend it wraps.
#[derive(Clone, Default)]
pub(crate) struct CallClock(Arc<AtomicU64>);

impl CallClock {
    pub(crate) fn time<T>(&self, call: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let result = call();
        self.0.fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
        result
    }

    pub(crate) fn micros(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

pub use cdb::CdbContractBase;
pub use wsdb::{WsdbError, WsdbStartState};

#[rustfmt::skip]
#[allow(warnings, clippy::all)]
#[path = "../generated/wsdb/mod.rs"]
mod wsdb_api;

#[rustfmt::skip]
#[allow(warnings, clippy::all)]
#[path = "../generated/cdb/mod.rs"]
mod cdb_api;

/// The generated wsdb client, its wire types and its error.
pub mod wsdb_wire {
    pub use crate::wsdb_api::backend::Backend;
    pub use crate::wsdb_api::error::{IpcError, Result};
    pub use crate::wsdb_api::wsdb_client::WsdbApi;
    pub use crate::wsdb_api::wsdb_types::*;
}

/// The generated cdb client, its wire types and its error.
pub mod cdb_wire {
    pub use crate::cdb_api::backend::Backend;
    pub use crate::cdb_api::cdb_client::CdbApi;
    pub use crate::cdb_api::cdb_types::*;
    pub use crate::cdb_api::error::{IpcError, Result};
}
