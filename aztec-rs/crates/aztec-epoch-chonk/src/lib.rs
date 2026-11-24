//! The chonk-epoch program's [`Route`]: every transaction comes with its Chonk proof, which the
//! program verifies itself, without a tx base, and the program computes what the tx base would
//! have added to the kernel's output ([`tx_base_output`]): the tx hash, as the node computes it
//! (SHA-256, [`compute_tx_hash`]), and the anchor block header's hash. An epoch's tx hashes are
//! its node's, in its blobs and its public transactions' AVM inputs.
//!
//! Every Chonk proof is verified against the hiding kernel's VK of its kind, compiled into the
//! Chonk verifier ([`EMBEDDED_VKS`]), with one pairing check for all
//! ([`aztec_chonk::pairing_points`]). Their TripleIPA openings are checked through their fold
//! ([`aztec_ipa::triple_ipa::verify_folded_advised`]): each proof is reduced with its TripleIPA
//! claim's commitments left as their terms ([`aztec_chonk::reduce_deferred`]), the input gives
//! the commitments, and the fold's one MSM checks them for all the proofs. The input also carries
//! the folded claim's IPA proof and the slopes of its SRS MSM. The transcripts' oracle is a
//! parameter: the program's is [`PROGRAM_ORACLE`], SHA-256, which is bb's default transcript
//! for the final Chonk proof.
//!
//! A transaction's proof frames are its Chonk proof, as bb writes it (bytes), which holds the
//! kernel's public inputs, then its TripleIPA advice (`aztec_ipa::triple_ipa::advice`): its
//! claim's three commitments and their combination, as bb writes points (256 bytes). After the
//! transactions' come:
//!
//! 1. the IPA proof of the fold of the TripleIPA openings (`aztec_ipa::triple_ipa::fold_advised`),
//!    which the host makes (`aztec-ipa-prover`), as bb writes fields (bytes); empty for an epoch
//!    without transactions;
//! 2. the slopes of the bucket additions of the folded claim's SRS MSM, which the host records
//!    (`aztec_ipa_prover::folded_claim_slopes`), four limbs each (words); empty only for an epoch
//!    without transactions, and the check takes exactly these.
#![no_std]

extern crate alloc;

use alloc::vec::Vec;

use aztec_chonk::group::KzgPairingCheck;
use aztec_chonk::verifier::EMBEDDED_VKS;
use aztec_chonk::{HidingVk, Oracle, PROGRAM_ORACLE, PairingTerms};
use aztec_core::constants::generated::DOM_SEP__BLOCK_HEADER_HASH;
use aztec_crypto::Fr;
use aztec_crypto::advice::{Advisor, SlopeTape};
use aztec_epoch::header::BLOCK_HEADER_LENGTH;
use aztec_epoch::input::{Frames, MISSING};
use aztec_epoch::kernel::{TxKind, compute_tx_hash};
use aztec_epoch::tx_effects::hash_with_separator;
use aztec_epoch::{EpochError, Route, VerifyError};
use aztec_ipa::triple_ipa::{AdvisedOpening, decode_advice};

/// The route of the Chonk proofs, with the hiding kernels' VKs, private-only then public, it
/// verifies them against, and the oracle of their transcripts.
pub struct ChonkEpoch {
    pub vks: [HidingVk; 2],
    pub oracle: Oracle,
}

impl ChonkEpoch {
    /// The route with the compiled-in hiding kernels' VKs and the program's oracle: the program's.
    pub fn compiled_in() -> Result<ChonkEpoch, EpochError> {
        ChonkEpoch::with_oracle(PROGRAM_ORACLE)
    }

    /// The route with the compiled-in hiding kernels' VKs and transcripts of `oracle`.
    pub fn with_oracle(oracle: Oracle) -> Result<ChonkEpoch, EpochError> {
        Ok(ChonkEpoch {
            vks: [
                HidingVk::from_bytes(EMBEDDED_VKS[0].0)?,
                HidingVk::from_bytes(EMBEDDED_VKS[1].0)?,
            ],
            oracle,
        })
    }
}

/// A transaction's proof frames: its Chonk proof and its TripleIPA advice.
#[derive(Clone, Copy, Debug)]
pub struct ChonkTx<'a> {
    pub proof: &'a [u8],
    pub advice: &'a [u8],
}

/// What a Chonk proof reduces to: what [`ChonkEpoch::finish`] checks with the other proofs'.
#[derive(Clone, Debug)]
pub struct ChonkReduced {
    kind: TxKind,
    terms: PairingTerms,
    opening: AdvisedOpening,
}

impl ChonkReduced {
    /// What a Chonk proof of a transaction of `kind` reduces to, with its pairing `terms` and its
    /// TripleIPA `opening`.
    pub fn new(kind: TxKind, terms: PairingTerms, opening: AdvisedOpening) -> ChonkReduced {
        ChonkReduced { kind, terms, opening }
    }

    /// The TripleIPA opening, which [`ChonkEpoch::finish`] folds with the other proofs'.
    pub fn into_opening(self) -> AdvisedOpening {
        self.opening
    }
}

/// What the input carries for the check of the Chonk proofs' TripleIPA openings: the IPA proof of
/// their fold, and the slopes of its SRS MSM.
#[derive(Clone, Copy, Debug)]
pub struct TripleIpaTail<'a> {
    pub proof: &'a [u8],
    pub slopes: &'a [[u64; 4]],
}

impl Route for ChonkEpoch {
    const TX_FRAMES: usize = 2;
    type Tx<'a> = ChonkTx<'a>;
    type Tail<'a> = TripleIpaTail<'a>;
    type Reduced = ChonkReduced;

    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<ChonkTx<'a>, EpochError> {
        Ok(ChonkTx {
            proof: frames.bytes().ok_or(MISSING)?,
            advice: frames.bytes().ok_or(MISSING)?,
        })
    }

    fn read_tail<'a>(frames: &mut impl Frames<'a>) -> Result<TripleIpaTail<'a>, EpochError> {
        let proof = frames.bytes().ok_or(MISSING)?;
        let (slopes, rest) = frames.words().ok_or(MISSING)?.as_chunks::<4>();
        if !rest.is_empty() {
            return Err(EpochError::Input("the slopes are not whole"));
        }
        Ok(TripleIpaTail { proof, slopes })
    }

    fn reduce<A: Advisor>(
        &self,
        tx: &ChonkTx<'_>,
        kind: TxKind,
        advisor: &A,
    ) -> Result<(Vec<Fr>, ChonkReduced), EpochError> {
        let proof = aztec_chonk::proof::fields_from_bytes(tx.proof)?;
        let vk = &self.vks[kind.vk_index()];
        let reduced = aztec_chonk::reduce_deferred(vk, &proof, self.oracle, advisor)?;
        let advice = match decode_advice(tx.advice)?.as_slice() {
            [advice] => *advice,
            _ => return Err(EpochError::Input("a transaction's TripleIPA advice is not one")),
        };
        let binding = reduced.pairing_terms.binding;
        let opening = AdvisedOpening { opening: reduced.triple_ipa, binding, advice };
        let output = tx_base_output(kind, reduced.public_inputs)?;
        Ok((output, ChonkReduced { kind, terms: reduced.pairing_terms, opening }))
    }

    fn finish<A: Advisor>(
        &self,
        reduced: Vec<ChonkReduced>,
        tail: &TripleIpaTail<'_>,
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<(), EpochError> {
        let terms: Vec<_> =
            reduced.iter().map(|r| (&self.vks[r.kind.vk_index()], &r.terms)).collect();
        if !terms.is_empty()
            && !aztec_chonk::pairing_points(&terms, self.oracle, advisor).check(pairing)
        {
            return Err(EpochError::Proof(VerifyError::Rejected("pairing")));
        }
        let openings: Vec<AdvisedOpening> = reduced.into_iter().map(|r| r.opening).collect();
        check_triple_ipa(&openings, self.oracle, tail, advisor)
    }
}

/// Checks the Chonk proofs' TripleIPA openings, each with its proof's binding challenge, through
/// their fold ([`aztec_ipa::triple_ipa::verify_folded_advised`]), with `tail`'s folded claim's IPA
/// proof ([`aztec_ipa::decode_proof`]) and its SRS MSM's slopes ([`SlopeTape`]), which the check
/// must take exactly; without openings, the proof must be empty.
pub fn check_triple_ipa<A: Advisor>(
    openings: &[AdvisedOpening],
    oracle: Oracle,
    tail: &TripleIpaTail<'_>,
    advisor: &A,
) -> Result<(), EpochError> {
    if openings.is_empty() {
        return match (tail.proof, tail.slopes) {
            ([], []) => Ok(()),
            ([], _) => Err(EpochError::Input("slopes beyond the SRS MSM's")),
            _ => Err(EpochError::Input("an IPA proof without IPA claims")),
        };
    }
    if tail.slopes.is_empty() {
        return Err(EpochError::Input("an IPA proof without its SRS MSM's slopes"));
    }
    let proof = aztec_ipa::decode_proof(tail.proof)?;
    let tape = SlopeTape::new(advisor, tail.slopes);
    aztec_ipa::triple_ipa::verify_folded_advised(openings, oracle, &proof, &tape)?;
    if !tape.is_exhausted() {
        return Err(EpochError::Input("slopes beyond the SRS MSM's"));
    }
    Ok(())
}

/// The tx base's output layout for a transaction of `kind` whose hiding kernel output `kernel`:
/// `kernel`, then its tx hash as the node computes it ([`compute_tx_hash`], not the tx base's
/// Poseidon2), and the anchor block header's hash. `kernel` must be exactly a kernel's output of
/// its kind.
pub fn tx_base_output(kind: TxKind, mut kernel: Vec<Fr>) -> Result<Vec<Fr>, EpochError> {
    let tx_hash = compute_tx_hash(kind, &kernel)?;
    let anchor = kernel
        .get(..BLOCK_HEADER_LENGTH)
        .ok_or(EpochError::Input("a kernel output shorter than a block header"))?;
    let anchor_hash = hash_with_separator(DOM_SEP__BLOCK_HEADER_HASH, anchor);
    kernel.extend([tx_hash, anchor_hash]);
    Ok(kernel)
}
