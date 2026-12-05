//! The epoch input builder service: serves the schema in
//! `aztec-epoch-builder/epoch_builder_schema.jsonc` on a Unix-domain socket until it is told to
//! shut down (SIGTERM or SIGINT).

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use aztec_epoch_service::server;
use aztec_epoch_service::server::Handler;
use aztec_epoch_service::service::{Service, ServiceRoute};
use clap::Parser;
use ipc_runtime::IpcServer;

#[derive(Parser)]
#[command(about = "Builds the chonk-epoch program's input for an epoch, as a service on a socket")]
struct Cli {
    /// The socket to listen on, a path ending in `.sock`.
    #[arg(long)]
    socket: PathBuf,
    /// The epoch program's route: `chonk` (Chonk client proofs, the chonk-epoch program) or, with
    /// the `leanvm` feature, `leanvm-agg-v1a` (leanVM v1a statements and one epoch aggregate, the
    /// leanvm-agg-epoch program on real client programs).
    #[arg(long, default_value = "chonk")]
    route: String,
    /// The aggregate's verification key directory (`key.txt`, `merge.hdr`), for a leanVM route.
    #[arg(long)]
    agg_key: Option<PathBuf>,
    /// The kernels' VK tree root (hex, big-endian), which a v1a statement's kernel id must be.
    #[arg(long)]
    vk_tree_root: Option<String>,
}

fn serve<H: ServiceRoute>(path: &str, mut service: Service<H>) -> Result<()>
where
    Service<H>: Handler,
{
    let _ = std::fs::remove_file(path);
    let mut ipc = IpcServer::from_path(path).map_err(|e| anyhow::anyhow!("{path}: {e}"))?;
    ipc.install_default_signal_handlers();
    ipc.listen().map_err(|e| anyhow::anyhow!("{path}: {e}"))?;
    eprintln!("listening on {path} (route {})", H::NAME);
    ipc.run(|_client, request| server::handle_request(&mut service, request));
    Ok(())
}

#[cfg(feature = "leanvm")]
fn leanvm_v1a(cli: &Cli) -> Result<Service<aztec_epoch_builder::leanvm::HostLeanVmAggV1a>> {
    use aztec_epoch_leanvm::agg::{LeanVmAggEpochV1a, LeanVmAggVerifier};
    let key = cli.agg_key.as_ref().context("--agg-key is required by the leanVM route")?;
    let root =
        cli.vk_tree_root.as_ref().context("--vk-tree-root is required by the leanVM route")?;
    let root = hex_field(root)?;
    let verifier = LeanVmAggVerifier::from_dir_any(key)
        .map_err(|e| anyhow::anyhow!("{}: the aggregate's key: {e:?}", key.display()))?;
    let route = LeanVmAggEpochV1a { verifier, vk_tree_root: root };
    Ok(Service::with_route(aztec_epoch_builder::leanvm::HostLeanVmAgg { route }))
}

#[cfg(feature = "leanvm")]
fn hex_field(s: &str) -> Result<aztec_crypto::Fr> {
    let s = s.trim_start_matches("0x");
    anyhow::ensure!(
        s.len() <= 64 && s.chars().all(|c| c.is_ascii_hexdigit()),
        "not a hex field: {s}"
    );
    let padded = format!("{s:0>64}");
    let bytes: Vec<u8> =
        (0..32).map(|i| u8::from_str_radix(&padded[2 * i..2 * i + 2], 16).unwrap()).collect();
    aztec_crypto::Fr::from_be_bytes_canonical(&bytes.try_into().unwrap())
        .context("the VK tree root is not a canonical field element")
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
    match cli.route.as_str() {
        "chonk" => {
            let service = Service::new().map_err(anyhow::Error::msg)?;
            eprintln!(
                "loaded the KZG trusted setup and the kernels' keys in {:.1} s",
                loading.elapsed().as_secs_f64()
            );
            serve(path, service)
        }
        #[cfg(feature = "leanvm")]
        "leanvm-agg-v1a" => {
            let service = leanvm_v1a(&cli)?;
            eprintln!(
                "loaded the KZG trusted setup and the aggregate's key in {:.1} s",
                loading.elapsed().as_secs_f64()
            );
            serve(path, service)
        }
        other => {
            anyhow::bail!("unknown route {other} (chonk; leanvm-agg-v1a with the leanvm feature)")
        }
    }
}
