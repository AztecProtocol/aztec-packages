//! The host's side of the route: what a builder makes of each transaction's Chonk proof, and the
//! route it runs the epoch with ([`HostChonkEpoch`]), whose finish folds the proofs' openings with
//! arkworks' MSMs and proves the fold, instead of reading the fold's proof from an input.

use std::cell::RefCell;
use std::time::{Duration, Instant};
use std::vec::Vec;

use aztec_chonk::group::KzgPairingCheck;
use aztec_chonk::host::ArkworksPairing;
use aztec_crypto::Fr;
use aztec_crypto::advice::{Advisor, InPlace};
use aztec_epoch::input::Frames;
use aztec_epoch::kernel::TxKind;
use aztec_epoch::{EpochError, Route, VerifyError};
use aztec_ipa::triple_ipa::{AdvisedOpening, encode_advice};

use crate::{ChonkEpoch, ChonkReduced, ChonkTx, tx_base_output};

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

impl ChonkEpoch {
    /// The proof (a Chonk proof as bb writes it) of a transaction of `kind`, reduced once as
    /// [`Route::reduce`] does, with its advice made by the host's MSMs
    /// ([`aztec_ipa::prover::advice`]) instead of read from a frame.
    ///
    /// The proof's own pairing check is made here, on its terms alone, as
    /// [`aztec_chonk::verify`] does; [`HostChonkEpoch`]'s finish does not check the pairing again,
    /// so a [`PreparedTx`] is a proof whose pairing holds.
    pub fn prepare(&self, kind: TxKind, proof: &[u8]) -> Result<PreparedTx, EpochError> {
        let fields = aztec_chonk::proof::fields_from_bytes(proof)?;
        let vk = &self.vks[kind.vk_index()];
        let reduced = aztec_chonk::reduce_deferred(vk, &fields, self.oracle, &InPlace)?;
        let points =
            aztec_chonk::pairing_points(&[(vk, &reduced.pairing_terms)], self.oracle, &InPlace);
        if !points.check(&ArkworksPairing::new()) {
            return Err(EpochError::Proof(VerifyError::Rejected("pairing")));
        }
        let advice = aztec_ipa::prover::advice(&reduced.triple_ipa, self.oracle)?;
        let binding = reduced.pairing_terms.binding;
        let opening = AdvisedOpening { opening: reduced.triple_ipa, binding, advice };
        let kernel = tx_base_output(kind, reduced.public_inputs)?;
        Ok(PreparedTx {
            kernel,
            reduced: ChonkReduced { kind, terms: reduced.pairing_terms, opening },
            advice: encode_advice(&[advice]),
        })
    }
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
/// The finish does not check the proofs' pairing: [`ChonkEpoch::prepare`] checks each proof's, and
/// the finish takes the reduced proofs of prepared transactions. [`Route::reduce`] does not check
/// it, which is why this route cannot run an input's frames (it has no tail to read).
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
        let openings: Vec<AdvisedOpening> = reduced.into_iter().map(|r| r.opening).collect();
        if openings.is_empty() {
            *sink.0.borrow_mut() = fold;
            return Ok(());
        }
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mut time = |name: &'static str, started: Instant| {
            fold.timings.push((name, started.elapsed()));
        };
        let started = Instant::now();
        let folded = aztec_ipa::prover::fold_advised(&openings, route.oracle)?;
        time("fold the openings", started);
        let started = Instant::now();
        let polynomial = aztec_ipa::prover::folded_polynomial(&folded, threads);
        time("folded polynomial", started);
        let started = Instant::now();
        let proof = aztec_ipa::prover::prove(&folded.claim, &polynomial, threads);
        time("folded IPA proof", started);
        let started = Instant::now();
        aztec_ipa::verify(&folded.claim, &proof, advisor)?;
        time("check the folded proof, slopes of its SRS MSM", started);
        fold.proof = aztec_ipa::encode_proof(&proof);
        *sink.0.borrow_mut() = fold;
        Ok(())
    }
}

impl ChonkReduced {
    /// How many points of its own the proof adds to the first MSM of the batched pairing check.
    pub fn pairing_msm_len(&self) -> usize {
        self.terms.points.len()
    }
}

impl HostChonkEpoch {
    /// The route with the compiled-in hiding kernels' VKs and the program's oracle.
    pub fn compiled_in() -> Result<HostChonkEpoch, EpochError> {
        Ok(HostChonkEpoch { route: ChonkEpoch::compiled_in()? })
    }
}
