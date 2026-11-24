//! The epoch input builder service: serves the schema in
//! `aztec-epoch-builder/epoch_builder_schema.jsonc` on a Unix-domain socket until it is told to
//! shut down (SIGTERM or SIGINT).

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use aztec_epoch_service::server;
use aztec_epoch_service::service::Service;
use clap::Parser;
use ipc_runtime::IpcServer;

#[derive(Parser)]
#[command(about = "Builds the chonk-epoch program's input for an epoch, as a service on a socket")]
struct Cli {
    /// The socket to listen on, a path ending in `.sock`.
    #[arg(long)]
    socket: PathBuf,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let path = cli.socket.to_str().context("the socket path is not valid UTF-8")?;
    anyhow::ensure!(
        path.len() < 108,
        "the socket path is {} bytes, a Unix socket path holds at most 107",
        path.len()
    );
    let loading = Instant::now();
    let mut service = Service::new().map_err(anyhow::Error::msg)?;
    eprintln!(
        "loaded the KZG trusted setup and the kernels' keys in {:.1} s",
        loading.elapsed().as_secs_f64()
    );

    let _ = std::fs::remove_file(path);
    let mut ipc = IpcServer::from_path(path).map_err(|e| anyhow::anyhow!("{path}: {e}"))?;
    ipc.install_default_signal_handlers();
    ipc.listen().map_err(|e| anyhow::anyhow!("{path}: {e}"))?;
    eprintln!("listening on {path}");
    ipc.run(|_client, request| server::handle_request(&mut service, request));
    Ok(())
}
