//! The open epochs and the generated server's handler over them.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use aztec_epoch_builder::builder::{BuildError, DEFAULT_SNAPSHOTS, EpochBuilder, Options};
use aztec_epoch_builder::inputs::{RecordRef, TxInput, encode};
use aztec_epoch_builder::route::{HostChonkEpoch, HostRoute};
use sha2::{Digest, Sha256};

use crate::live::{self, Handles};
use crate::server::{Handler, Responder};
use crate::{convert, wire};

/// How many epochs the service holds at once.
pub const MAX_OPEN_EPOCHS: usize = 2;

fn micros(d: Duration) -> u64 {
    d.as_micros() as u64
}

/// The file the accepted requests are appended to, which a rollback cuts.
struct RequestLog {
    file: File,
    start_len: u64,
    /// The file's length after each accepted request.
    ends: Vec<u64>,
}

impl RequestLog {
    fn create(path: &Path, start: &[u8]) -> std::io::Result<RequestLog> {
        let mut file = OpenOptions::new().create(true).write(true).truncate(true).open(path)?;
        file.write_all(start)?;
        Ok(RequestLog { file, start_len: start.len() as u64, ends: Vec::new() })
    }

    fn append(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.file.write_all(bytes)?;
        let end = self.ends.last().copied().unwrap_or(self.start_len) + bytes.len() as u64;
        self.ends.push(end);
        Ok(())
    }

    /// Keeps the first `requests` requests.
    fn truncate_to(&mut self, requests: usize) -> std::io::Result<()> {
        if requests >= self.ends.len() {
            return Ok(());
        }
        let len = if requests == 0 { self.start_len } else { self.ends[requests - 1] };
        self.ends.truncate(requests);
        self.file.set_len(len)?;
        self.file.seek(SeekFrom::Start(len))?;
        Ok(())
    }
}

/// What the service needs of its builder's route besides [`HostRoute`]: the transaction it makes
/// of a wire transaction, and the route's finish input from a `Finish` request.
pub trait ServiceRoute: HostRoute + Send + 'static {
    /// The route's name, in errors.
    const NAME: &'static str;
    /// The builder's transaction of a wire transaction; `what` names it in errors.
    fn tx(t: &wire::Tx, what: &str) -> Result<TxInput, String>;
    /// The route's finish input of a `Finish` request.
    fn finish_input(r: &wire::EpochBuilderFinish) -> Result<Box<Self::FinishInput>, String>;
}

impl ServiceRoute for HostChonkEpoch {
    const NAME: &'static str = "chonk";

    fn tx(t: &wire::Tx, what: &str) -> Result<TxInput, String> {
        if t.lean_vm.is_some() {
            return Err(format!("{what}.leanVm: the service runs the Chonk route"));
        }
        convert::tx(t, what)
    }

    fn finish_input(r: &wire::EpochBuilderFinish) -> Result<Box<()>, String> {
        match &r.aggregate_path {
            Some(_) => {
                Err("aggregatePath: the service runs the Chonk route, which has no aggregate"
                    .into())
            }
            None => Ok(Box::new(())),
        }
    }
}

#[cfg(feature = "leanvm")]
impl ServiceRoute for aztec_epoch_builder::leanvm::HostLeanVmAggV1a {
    const NAME: &'static str = "leanvm-agg-v1a";

    fn tx(t: &wire::Tx, what: &str) -> Result<TxInput, String> {
        convert::leanvm_v1a_tx(t, what)
    }

    fn finish_input(r: &wire::EpochBuilderFinish) -> Result<Box<[u8]>, String> {
        match &r.aggregate_path {
            Some(path) => fs::read(path)
                .map(Vec::into_boxed_slice)
                .map_err(|e| format!("aggregatePath {path}: {e}")),
            None => Ok(Box::default()),
        }
    }
}

/// An open epoch.
struct Open<H: ServiceRoute> {
    builder: EpochBuilder<'static, H>,
    handles: Handles,
    log: Option<RequestLog>,
    /// Why the request log stopped following the builder; the epoch can only be aborted.
    log_error: Option<String>,
    frames: PathBuf,
    record_seed: Option<PathBuf>,
    /// The first failure that poisons the epoch until a rollback, with the live sources' reasons.
    failure: Option<String>,
    first_block: u32,
}

impl<H: ServiceRoute> Open<H> {
    fn usable(&self) -> Result<(), String> {
        match &self.log_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    /// The message of `error`, with what the live sources know. A failure that is not a refusal
    /// to start over (`poisons`) is kept for later requests.
    fn failed(&mut self, error: BuildError, poisons: bool) -> String {
        if let BuildError::Failed(first) = &error {
            let first = self.failure.clone().unwrap_or_else(|| first.to_string());
            return format!("the epoch failed earlier and a rollback is needed: {first}");
        }
        let mut message = error.to_string();
        if let Some(notes) = self.handles.diagnostics() {
            message = format!("{message}. {notes}");
        }
        if poisons && self.failure.is_none() {
            self.failure = Some(message.clone());
        }
        message
    }

    fn log_request(&mut self, bytes: Option<Vec<u8>>) {
        let (Some(log), Some(bytes)) = (&mut self.log, bytes) else { return };
        if let Err(e) = log.append(&bytes) {
            self.log = None;
            self.log_error =
                Some(format!("the request log stopped following the epoch ({e}); abort the epoch"));
        }
    }

    fn follow_rollback(&mut self) {
        let requests = self.builder.requests();
        if let Some(Err(e)) = self.log.as_mut().map(|log| log.truncate_to(requests)) {
            self.log = None;
            self.log_error = Some(format!(
                "the request log could not be cut after the rollback ({e}); abort the epoch"
            ));
        }
    }
}

/// The service: the epoch program's route, loaded once, and the open epochs by id.
pub struct Service<H: ServiceRoute = HostChonkEpoch> {
    route: &'static H,
    epochs: BTreeMap<u64, Open<H>>,
}

impl<H: ServiceRoute> Service<H> {
    /// The service of the route `route` (loads Ethereum's KZG trusted setup).
    pub fn with_route(route: H) -> Service<H> {
        aztec_kzg::preload();
        Service { route: Box::leak(Box::new(route)), epochs: BTreeMap::new() }
    }
}

impl Service<HostChonkEpoch> {
    /// Loads what every epoch shares: the hiding kernels' verification keys and Ethereum's KZG
    /// trusted setup (seconds), so that no epoch pays for them.
    pub fn new() -> Result<Service, String> {
        aztec_kzg::preload();
        let route = HostChonkEpoch::compiled_in()
            .map_err(|e| format!("a hiding kernel's verification key: {e:?}"))?;
        Ok(Service { route: Box::leak(Box::new(route)), epochs: BTreeMap::new() })
    }
}

impl<H: ServiceRoute> Service<H> {
    fn epoch(&mut self, id: u64) -> Result<&mut Open<H>, String> {
        let open: Vec<_> = self.epochs.keys().map(u64::to_string).collect();
        self.epochs
            .get_mut(&id)
            .ok_or_else(|| format!("epoch {id} is not open (open epochs: [{}])", open.join(", ")))
    }

    fn start_epoch(
        &mut self,
        r: wire::EpochBuilderStartEpoch,
    ) -> Result<wire::EpochBuilderStartEpochResponse, String> {
        let id = r.epoch_id;
        if self.epochs.contains_key(&id) {
            return Err(format!("epoch {id} is open already"));
        }
        if self.epochs.len() >= MAX_OPEN_EPOCHS {
            let open: Vec<_> = self.epochs.keys().map(u64::to_string).collect();
            return Err(format!(
                "{MAX_OPEN_EPOCHS} epochs are open already ({}): finish or abort one first",
                open.join(", ")
            ));
        }
        let start = convert::epoch_start(&r)?;
        let first_block = start.first_block();
        fs::create_dir_all(&r.work_dir).map_err(|e| format!("workDir {}: {e}", r.work_dir))?;
        let frames = Path::new(&r.work_dir).join(format!("epoch-{id}.frames"));
        let record_seed = r.record_seed_path.as_ref().map(PathBuf::from);
        let (sources, handles) =
            live::open(&r.sources, &start.previous_block, &start.hints, record_seed.is_some())?;
        let start_record = encode(&RecordRef::Start(&start))?;

        let mut options = Options::new(&frames);
        options.snapshots = match r.snapshots {
            Some(u32::MAX) => usize::MAX,
            Some(k) => k as usize,
            None => DEFAULT_SNAPSHOTS,
        };
        let builder = match EpochBuilder::start(self.route, start, sources, options) {
            Ok(builder) => builder,
            Err(error) => {
                let mut message = error.to_string();
                if let Some(notes) = handles.diagnostics() {
                    message = format!("{message}. {notes}");
                }
                let _ = fs::remove_file(&frames);
                return Err(message);
            }
        };
        let log = match &r.request_log_path {
            None => None,
            Some(path) => match RequestLog::create(Path::new(path), &start_record) {
                Ok(log) => Some(log),
                Err(e) => {
                    let _ = fs::remove_file(&frames);
                    return Err(format!("requestLogPath {path}: {e}"));
                }
            },
        };
        self.epochs.insert(
            id,
            Open {
                builder,
                handles,
                log,
                log_error: None,
                frames,
                record_seed,
                failure: None,
                first_block,
            },
        );
        Ok(wire::EpochBuilderStartEpochResponse {
            epoch_id: id,
            first_block,
            open_epochs: self.epochs.len() as u32,
        })
    }

    fn add_tx(
        &mut self,
        r: wire::EpochBuilderAddTx,
    ) -> Result<wire::EpochBuilderAddTxResponse, String> {
        let open = self.epoch(r.epoch_id)?;
        open.usable()?;
        let tx = H::tx(&r.tx, "tx")?;
        let started = Instant::now();
        open.builder.add_tx(&tx).map_err(|e| open.failed(e, false))?;
        Ok(wire::EpochBuilderAddTxResponse {
            cached_proofs: open.builder.cached_proofs() as u32,
            micros: micros(started.elapsed()),
        })
    }

    fn add_block(
        &mut self,
        r: wire::EpochBuilderAddBlock,
    ) -> Result<wire::EpochBuilderAddBlockResponse, String> {
        let open = self.epoch(r.epoch_id)?;
        open.usable()?;
        let block = convert::block_with(&r, H::tx)?;
        drop(r);
        let record = match open.log {
            Some(_) => Some(encode(&RecordRef::Block(&block))?),
            None => None,
        };
        let report = open.builder.add_block(block).map_err(|e| open.failed(e, true))?;
        open.log_request(record);
        let t = report.timings;
        Ok(wire::EpochBuilderAddBlockResponse {
            number: report.number,
            txs: report.txs as u32,
            public_txs: report.public_txs as u32,
            reduced: report.reduced as u32,
            witness_words: report.witness_words as u64,
            reduce_micros: micros(t.reduce),
            derive_micros: micros(t.derive),
            transition_micros: micros(t.transition),
            checks_micros: micros(t.checks),
            append_micros: micros(t.append),
        })
    }

    fn end_checkpoint(
        &mut self,
        r: wire::EpochBuilderEndCheckpoint,
    ) -> Result<wire::EpochBuilderEndCheckpointResponse, String> {
        let open = self.epoch(r.epoch_id)?;
        open.usable()?;
        let checkpoint = convert::checkpoint(open.builder.checkpoint_headers().len(), &r)?;
        let record = match open.log {
            Some(_) => Some(encode(&RecordRef::EndCheckpoint(&checkpoint))?),
            None => None,
        };
        let report = open.builder.end_checkpoint(checkpoint).map_err(|e| open.failed(e, true))?;
        open.log_request(record);
        Ok(wire::EpochBuilderEndCheckpointResponse {
            index: report.index as u32,
            blobs: report.blobs as u32,
            opening_micros: micros(report.opening),
            end_micros: micros(report.end),
            append_micros: micros(report.append),
            snapshot_micros: micros(report.snapshot),
        })
    }

    fn rollback(
        &mut self,
        r: wire::EpochBuilderRollback,
    ) -> Result<wire::EpochBuilderRollbackResponse, String> {
        let open = self.epoch(r.epoch_id)?;
        open.usable()?;
        let result = open.builder.rollback(r.to_block);
        open.follow_rollback();
        match result {
            Ok(report) => {
                open.failure = None;
                Ok(wire::EpochBuilderRollbackResponse {
                    kept_blocks: report.kept_blocks as u32,
                    restored_blocks: report.restored_blocks as u32,
                    from_start: report.from_start,
                    replayed_blocks: report.replayed_blocks as u32,
                    replayed_checkpoints: report.replayed_checkpoints as u32,
                    restore_micros: micros(report.restore),
                    replay_micros: micros(report.replay),
                })
            }
            Err(error) => {
                let poisons =
                    !matches!(error, BuildError::MustRestart(_) | BuildError::Rollback(_));
                if poisons {
                    open.failure = None;
                }
                Err(open.failed(error, poisons))
            }
        }
    }

    fn finish(
        &mut self,
        r: wire::EpochBuilderFinish,
    ) -> Result<wire::EpochBuilderFinishResponse, String> {
        let open = self.epoch(r.epoch_id)?;
        open.usable()?;
        open.builder.set_preflight(r.preflight.unwrap_or(false));
        let out = PathBuf::from(&r.out_path);
        let input = H::finish_input(&r)?;
        let report = open.builder.finish_with(&out, &input).map_err(|e| open.failed(e, false))?;
        let hashing = Instant::now();
        let sha256 = sha256_file(&out)?;
        let mut phases: Vec<wire::PhaseTime> = report
            .timings
            .iter()
            .map(|(name, time)| wire::PhaseTime { name: name.to_string(), micros: micros(*time) })
            .collect();
        phases.push(wire::PhaseTime { name: "sha256".into(), micros: micros(hashing.elapsed()) });
        if let (Some(path), Some(seed)) = (&open.record_seed, open.handles.seed()) {
            seed.write(path)?;
        }
        let response = wire::EpochBuilderFinishResponse {
            input_bytes: report.input_bytes,
            sha256: sha256.to_vec(),
            digest: report.digest.to_vec(),
            txs: open.builder.tx_count() as u32,
            slopes: report.slopes as u64,
            phases,
        };
        if r.close.unwrap_or(false) {
            self.close(r.epoch_id);
        }
        Ok(response)
    }

    fn close(&mut self, id: u64) {
        if let Some(open) = self.epochs.remove(&id) {
            let frames = open.frames.clone();
            drop(open);
            let _ = fs::remove_file(frames);
        }
    }

    fn abort_epoch(
        &mut self,
        r: wire::EpochBuilderAbortEpoch,
    ) -> Result<wire::EpochBuilderAbortEpochResponse, String> {
        self.epoch(r.epoch_id)?;
        self.close(r.epoch_id);
        Ok(wire::EpochBuilderAbortEpochResponse { open_epochs: self.epochs.len() as u32 })
    }

    fn status(
        &mut self,
        r: wire::EpochBuilderStatus,
    ) -> Result<wire::EpochBuilderStatusResponse, String> {
        if let Some(id) = r.epoch_id {
            self.epoch(id)?;
        }
        let epochs = self
            .epochs
            .iter()
            .filter(|(id, _)| r.epoch_id.is_none_or(|wanted| wanted == **id))
            .map(|(id, open)| {
                let (wsdb_calls, cdb_calls) = open.handles.calls();
                let (wsdb_micros, cdb_micros) = open.handles.micros();
                wire::EpochStatus {
                    epoch_id: *id,
                    first_block: open.first_block,
                    blocks: open.builder.blocks() as u32,
                    checkpoints: open.builder.checkpoint_headers().len() as u32,
                    snapshots: open.builder.snapshot_blocks().len() as u32,
                    cached_proofs: open.builder.cached_proofs() as u32,
                    frame_bytes: open.builder.frame_bytes(),
                    failure: open.failure.clone().or_else(|| open.log_error.clone()),
                    wsdb_calls,
                    cdb_calls,
                    wsdb_micros,
                    cdb_micros,
                }
            })
            .collect();
        Ok(wire::EpochBuilderStatusResponse { epochs })
    }
}

fn sha256_file(path: &Path) -> Result<[u8; 32], String> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut file = File::open(path).map_err(fail)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer).map_err(fail)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buffer[..n]);
    }
}

fn answer<R>(respond: Responder<R>, result: Result<R, String>) {
    match result {
        Ok(response) => respond.ok(response),
        Err(message) => respond.error(message),
    }
}

impl<H: ServiceRoute> Handler for Service<H> {
    fn start_epoch(
        &mut self,
        cmd: wire::EpochBuilderStartEpoch,
        respond: Responder<wire::EpochBuilderStartEpochResponse>,
    ) {
        answer(respond, Service::<H>::start_epoch(self, cmd));
    }

    fn add_tx(
        &mut self,
        cmd: wire::EpochBuilderAddTx,
        respond: Responder<wire::EpochBuilderAddTxResponse>,
    ) {
        answer(respond, Service::<H>::add_tx(self, cmd));
    }

    fn add_block(
        &mut self,
        cmd: wire::EpochBuilderAddBlock,
        respond: Responder<wire::EpochBuilderAddBlockResponse>,
    ) {
        answer(respond, Service::<H>::add_block(self, cmd));
    }

    fn end_checkpoint(
        &mut self,
        cmd: wire::EpochBuilderEndCheckpoint,
        respond: Responder<wire::EpochBuilderEndCheckpointResponse>,
    ) {
        answer(respond, Service::<H>::end_checkpoint(self, cmd));
    }

    fn rollback(
        &mut self,
        cmd: wire::EpochBuilderRollback,
        respond: Responder<wire::EpochBuilderRollbackResponse>,
    ) {
        answer(respond, Service::<H>::rollback(self, cmd));
    }

    fn finish(
        &mut self,
        cmd: wire::EpochBuilderFinish,
        respond: Responder<wire::EpochBuilderFinishResponse>,
    ) {
        answer(respond, Service::<H>::finish(self, cmd));
    }

    fn abort_epoch(
        &mut self,
        cmd: wire::EpochBuilderAbortEpoch,
        respond: Responder<wire::EpochBuilderAbortEpochResponse>,
    ) {
        answer(respond, Service::<H>::abort_epoch(self, cmd));
    }

    fn status(
        &mut self,
        cmd: wire::EpochBuilderStatus,
        respond: Responder<wire::EpochBuilderStatusResponse>,
    ) {
        answer(respond, Service::<H>::status(self, cmd));
    }
}
