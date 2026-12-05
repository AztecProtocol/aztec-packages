//! The host's side of the route. [`HostRoute`] is what the builder needs of any route: what it
//! makes of each transaction's client proof ahead of its block, the route's frames of it, and the
//! epoch's tail at its finish. Two host routes:
//! - [`HostChonkEpoch`] (the default): what a builder makes of each transaction's Chonk proof
//!   ([`prepare`]), and a finish that folds the proofs' openings with arkworks' MSMs and proves the
//!   fold, instead of reading the fold's proof from an input;
//! - with the `leanvm` feature, [`crate::leanvm::HostLeanVmAgg`]: each transaction's leanVM
//!   statement (no proof: the prover node aggregates the client proofs), and the epoch's aggregate
//!   at the finish.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use aztec_chonk::group::KzgPairingCheck;
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::Fr;
use aztec_crypto::advice::BatchedSlopeRecorder;
use aztec_crypto::advice::{Advisor, InPlace};
use aztec_epoch::input::{Frame, Frames};
use aztec_epoch::kernel::TxKind;
use aztec_epoch::{Epoch, EpochError, Outcome, Route, VerifyError};
use aztec_epoch_chonk::{ChonkEpoch, ChonkReduced, ChonkTx, tx_base_output};
use aztec_ipa::triple_ipa::{AdvisedOpening, encode_advice};

use crate::file::FileFrames;
use crate::inputs::TxInput;

/// What [`HostRoute::finish`] made: the epoch's outcome, the route's tail frames as the input
/// carries them after the epoch's end, and how long the route's phases took.
pub struct HostFinish {
    pub outcome: Outcome,
    pub tail: Vec<Frame>,
    /// The route's own phases, in order (the stepper's finish counted apart from them).
    pub timings: Vec<(&'static str, Duration)>,
    /// The tail's advice words, for reports (the Chonk route's SRS MSM slopes; 0 elsewhere).
    pub slopes: usize,
}

/// What the builder needs of a route beyond the program's [`Route`]: the stepper runs
/// [`HostRoute::Route`], and the builder asks this for each transaction's preparation (ahead of its
/// block, cached by the proof's hash, in parallel), its frames, and the epoch's finish.
///
/// [`TxInput::proof`] holds the transaction's client proof as the route takes it: a Chonk proof for
/// [`HostChonkEpoch`]; for the leanVM routes, the payload of [`crate::leanvm`].
pub trait HostRoute: Sync {
    /// The route the builder's stepper runs the epoch with.
    type Route: Route;
    /// What [`HostRoute::prepare`] makes of one transaction, which depends on nothing else.
    type Prepared: Send + Sync;
    /// What [`HostRoute::finish`] takes besides the epoch: nothing for the Chonk route, the
    /// epoch's aggregate proof for the leanVM aggregate route.
    type FinishInput: ?Sized;
    /// The client proof's name, in errors.
    const PROOF: &'static str;

    /// The route the stepper runs.
    fn route(&self) -> &Self::Route;

    /// Reduces the transaction's client proof as [`Route::reduce`] does, with whatever the input
    /// needs beside it.
    fn prepare(&self, tx: &TxInput) -> Result<Self::Prepared, EpochError>;

    /// The tx base output of a prepared transaction ([`Route::reduce`]'s).
    fn kernel(prepared: &Self::Prepared) -> &[Fr];

    /// What a prepared transaction reduced to.
    fn reduced(prepared: &Self::Prepared) -> <Self::Route as Route>::Reduced;

    /// The transaction's route frames in the input ([`Route::TX_FRAMES`] of them).
    fn tx_frames(&self, tx: &TxInput, prepared: &Self::Prepared) -> Result<Vec<Frame>, String>;

    /// Finishes `epoch` (every checkpoint ended), with the route's finish input.
    fn finish(
        &self,
        epoch: Epoch<'_, Self::Route>,
        input: &Self::FinishInput,
    ) -> Result<HostFinish, String>;

    /// The digest the epoch program commits for the input of `frames`, run as the zkVM runs it,
    /// with the program's route.
    fn preflight(&self, frames: &FileFrames) -> Result<[u8; 32], String>;
}

/// What a builder makes of one Chonk proof, which depends on nothing else.
#[derive(Clone, Debug)]
pub struct PreparedTx {
    /// The tx base's output ([`tx_base_output`]).
    pub kernel: Vec<Fr>,
    /// What [`Route::finish`] checks with the other proofs'.
    pub reduced: ChonkReduced,
    /// The transaction's TripleIPA advice frame ([`encode_advice`]).
    pub advice: Vec<u8>,
}

/// The proof (a Chonk proof as bb writes it) of a transaction of `kind`, reduced once as
/// [`Route::reduce`] does, with its advice made by the host's MSMs
/// ([`aztec_ipa_prover::advice`]) instead of read from a frame.
///
/// The proof's own pairing check is made here, on its terms alone, as
/// [`aztec_chonk::verify`] does; [`HostChonkEpoch`]'s finish does not check the pairing again,
/// so a [`PreparedTx`] is a proof whose pairing holds.
pub fn prepare(route: &ChonkEpoch, kind: TxKind, proof: &[u8]) -> Result<PreparedTx, EpochError> {
    let fields = aztec_chonk::proof::fields_from_bytes(proof)?;
    let vk = &route.vks[kind.vk_index()];
    let reduced = aztec_chonk::reduce_deferred(vk, &fields, route.oracle, &InPlace)?;
    let points =
        aztec_chonk::pairing_points(&[(vk, &reduced.pairing_terms)], route.oracle, &InPlace);
    if !points.check(&ArkworksPairing::new()) {
        return Err(EpochError::Proof(VerifyError::Rejected("pairing")));
    }
    let advice = aztec_ipa_prover::advice(&reduced.triple_ipa, route.oracle)?;
    let binding = reduced.pairing_terms.binding;
    let opening = AdvisedOpening { opening: reduced.triple_ipa, binding, advice };
    let kernel = tx_base_output(kind, reduced.public_inputs)?;
    Ok(PreparedTx {
        kernel,
        reduced: ChonkReduced::new(kind, reduced.pairing_terms, opening),
        advice: encode_advice(&[advice]),
    })
}

/// What [`HostChonkEpoch`]'s finish makes: the IPA proof of the fold of the openings, as the input
/// carries it, and how long each phase took.
#[derive(Clone, Default, Debug)]
pub struct Fold {
    /// The encoded IPA proof; empty without transactions.
    pub proof: Vec<u8>,
    pub timings: Vec<(&'static str, Duration)>,
}

/// Where [`HostChonkEpoch`]'s finish leaves its [`Fold`]: the route's tail on the host.
#[derive(Default, Debug)]
pub struct FoldSink(RefCell<Fold>);

impl FoldSink {
    /// The fold the last finish made.
    pub fn take(&self) -> Fold {
        self.0.take()
    }
}

/// The route the host runs an epoch with: [`ChonkEpoch`]'s, except for its finish, which makes the
/// IPA proof of the openings' fold and checks it, in place of checking the proof an input carries.
///
/// The finish does not check the proofs' pairing: [`prepare`] checks each proof's, and
/// the finish takes the reduced proofs of prepared transactions. [`Route::reduce`] does not check
/// it, and the route cannot run an input's frames: it reads no tail.
///
/// The fold's two MSMs (the advice's check and the folded commitment) are arkworks', inside the
/// same `fold_advised_reads` the program runs, with the same identity check. The slopes of the
/// folded claim's SRS MSM are recorded by the advisor [`Route::finish`] is given, if it records
/// them ([`aztec_crypto::advice::BatchedSlopeRecorder`]): the program's fold takes none.
pub struct HostChonkEpoch {
    pub route: ChonkEpoch,
}

impl Route for HostChonkEpoch {
    const TX_FRAMES: usize = ChonkEpoch::TX_FRAMES;
    type Tx<'a> = ChonkTx<'a>;
    type Tail<'a> = FoldSink;
    type Reduced = ChonkReduced;

    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<ChonkTx<'a>, EpochError> {
        ChonkEpoch::read_tx(frames)
    }

    fn read_tail<'a>(_: &mut impl Frames<'a>) -> Result<FoldSink, EpochError> {
        Err(EpochError::Input("the host route makes the tail, it does not read one"))
    }

    fn reduce<A: Advisor>(
        &self,
        tx: &ChonkTx<'_>,
        kind: TxKind,
        advisor: &A,
    ) -> Result<(Vec<Fr>, ChonkReduced), EpochError> {
        self.route.reduce(tx, kind, advisor)
    }

    fn finish<A: Advisor>(
        &self,
        reduced: Vec<ChonkReduced>,
        sink: &FoldSink,
        _pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<(), EpochError> {
        let route = &self.route;
        let mut fold = Fold::default();
        let openings: Vec<AdvisedOpening> = reduced.into_iter().map(|r| r.into_opening()).collect();
        if openings.is_empty() {
            *sink.0.borrow_mut() = fold;
            return Ok(());
        }
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mut time = |name: &'static str, started: Instant| {
            fold.timings.push((name, started.elapsed()));
        };
        let started = Instant::now();
        let folded = aztec_ipa_prover::fold_advised(&openings, route.oracle)?;
        time("fold the openings", started);
        let started = Instant::now();
        let polynomial = aztec_ipa_prover::folded_polynomial(&folded, threads);
        time("folded polynomial", started);
        let started = Instant::now();
        let proof = aztec_ipa_prover::prove(&folded.claim, &polynomial, threads);
        time("folded IPA proof", started);
        let started = Instant::now();
        aztec_ipa::verify(&folded.claim, &proof, advisor)?;
        time("check the folded proof, slopes of its SRS MSM", started);
        fold.proof = aztec_ipa::encode_proof(&proof);
        *sink.0.borrow_mut() = fold;
        Ok(())
    }
}

impl HostRoute for HostChonkEpoch {
    type Route = HostChonkEpoch;
    type Prepared = PreparedTx;
    type FinishInput = ();
    const PROOF: &'static str = "a Chonk proof";

    fn route(&self) -> &HostChonkEpoch {
        self
    }

    fn prepare(&self, tx: &TxInput) -> Result<PreparedTx, EpochError> {
        prepare(&self.route, tx.kind, &tx.proof)
    }

    fn kernel(prepared: &PreparedTx) -> &[Fr] {
        &prepared.kernel
    }

    fn reduced(prepared: &PreparedTx) -> ChonkReduced {
        prepared.reduced.clone()
    }

    fn tx_frames(&self, tx: &TxInput, prepared: &PreparedTx) -> Result<Vec<Frame>, String> {
        Ok(vec![Frame::Bytes(tx.proof.clone()), Frame::Bytes(prepared.advice.clone())])
    }

    fn finish(&self, epoch: Epoch<'_, HostChonkEpoch>, _: &()) -> Result<HostFinish, String> {
        let sink = FoldSink::default();
        let recorder = BatchedSlopeRecorder::new(InPlace);
        let started = Instant::now();
        let outcome = epoch
            .finish(&sink, &ArkworksPairing::new(), &recorder)
            .map_err(|e| format!("{e:?}"))?;
        let finishing = started.elapsed();
        let slopes: Vec<u64> = recorder.into_slopes().into_iter().flatten().collect();
        let fold = sink.take();
        let mut timings = Vec::new();
        let mut folding = Duration::ZERO;
        for (name, time) in &fold.timings {
            folding += *time;
            timings.push((*name, *time));
        }
        timings.push(("the rest of the stepper's finish", finishing.saturating_sub(folding)));
        let slope_words = slopes.len() / 4;
        Ok(HostFinish {
            outcome,
            tail: vec![Frame::Bytes(fold.proof), Frame::Words(slopes)],
            timings,
            slopes: slope_words,
        })
    }

    fn preflight(&self, frames: &FileFrames) -> Result<[u8; 32], String> {
        aztec_epoch::run_frames(
            &mut frames.reader(),
            &self.route,
            &ArkworksPairing::new(),
            &InPlace,
        )
        .map_err(|e| format!("the program rejects the input: {e:?}"))
    }
}

impl HostChonkEpoch {
    /// The route with the compiled-in hiding kernels' VKs and the program's oracle.
    pub fn compiled_in() -> Result<HostChonkEpoch, EpochError> {
        Ok(HostChonkEpoch { route: ChonkEpoch::compiled_in()? })
    }
}
