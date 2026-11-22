//! The chonk-epoch program's [`Route`]: every transaction comes with its Chonk proof, which the
//! program verifies itself, without a tx base, and the program computes what the tx base would
//! have added to the kernel's output ([`tx_base_output`]): the tx hash, as the node computes it
//! (SHA-256, [`compute_tx_hash`]), and the anchor block header's hash. The tx base circuits
//! compute a Poseidon2 tx hash, so this program and the honk-epoch programs do not accept the same
//! epochs: an epoch's tx hashes are its node's, in its blobs and its public transactions' AVM
//! inputs.
//!
//! Every Chonk proof is verified against the hiding kernel's VK of its kind, compiled into the
//! Chonk verifier ([`EMBEDDED_VKS`]), with one pairing check for all
//! ([`avm_sim_chonk::pairing_points`]), and their TripleIPA openings through their fold
//! ([`avm_sim_ipa::verify_folded_triple_ipa`]), whose IPA proof and the slopes of whose SRS MSM the
//! input carries. The transcripts' oracle is a parameter: the program's is [`PROGRAM_ORACLE`],
//! Keccak, which bb uses with `BB_CHONK_TRANSCRIPT=keccak`; a tx base verifies Poseidon2 ones
//! in-circuit.
//!
//! A transaction's proof frame is its Chonk proof, as bb writes it (bytes), which holds the
//! kernel's public inputs. After the transactions' come:
//!
//! 1. the IPA proof of the fold of the Chonk proofs' TripleIPA openings
//!    (`avm_sim_ipa::fold_triple_ipa`), which the host makes (`avm_sim_ipa::prover`), as bb writes
//!    fields (bytes); empty for an epoch without transactions;
//! 2. the slopes of the bucket additions of the folded claim's SRS MSM, which the host records
//!    (`avm_sim_ipa::prover::folded_triple_ipa_slopes`), four limbs each (words); empty, the
//!    additions take inverses instead.
#![no_std]

extern crate alloc;
#[cfg(feature = "host")]
extern crate std;

#[cfg(feature = "host")]
pub mod fixture;

use alloc::vec::Vec;

use avm_sim_chonk::group::KzgPairingCheck;
use avm_sim_chonk::verifier::EMBEDDED_VKS;
use avm_sim_chonk::{DeferredTripleIpa, HidingVk, Oracle, PROGRAM_ORACLE};
use avm_sim_core::constants::generated::DOM_SEP__BLOCK_HEADER_HASH;
use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::{Advisor, SlopeTape};
use avm_sim_epoch::header::BLOCK_HEADER_LENGTH;
use avm_sim_epoch::input::{EpochInput, Frames, MISSING};
use avm_sim_epoch::kernel::{TxKind, compute_tx_hash};
use avm_sim_epoch::tx_effects::hash_with_separator;
use avm_sim_epoch::{EpochError, Route, VerifyError};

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

/// The IPA proof of the fold of the Chonk proofs' TripleIPA openings, and the slopes of its SRS
/// MSM.
#[derive(Clone, Copy, Debug)]
pub struct FoldedIpa<'a> {
    pub proof: &'a [u8],
    pub slopes: &'a [[u64; 4]],
}

impl Route for ChonkEpoch {
    /// The Chonk proof.
    type Tx<'a> = &'a [u8];
    type Tail<'a> = FoldedIpa<'a>;

    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<&'a [u8], EpochError> {
        frames.bytes().ok_or(MISSING)
    }

    fn read_tail<'a>(frames: &mut impl Frames<'a>) -> Result<FoldedIpa<'a>, EpochError> {
        let proof = frames.bytes().ok_or(MISSING)?;
        let (slopes, rest) = frames.words().ok_or(MISSING)?.as_chunks::<4>();
        if !rest.is_empty() {
            return Err(EpochError::Input("the slopes are not whole"));
        }
        Ok(FoldedIpa { proof, slopes })
    }

    fn verify<A: Advisor>(
        &self,
        input: &EpochInput<'_, ChonkEpoch>,
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<Vec<Vec<Fr>>, EpochError> {
        let mut outputs = Vec::with_capacity(input.txs.len());
        let mut terms = Vec::with_capacity(input.txs.len());
        let mut openings = Vec::with_capacity(input.txs.len());
        for ((_, kind), tx) in input.header.txs().zip(&input.txs) {
            let proof = avm_sim_chonk::proof::fields_from_bytes(tx.proof)?;
            let vk = &self.vks[kind.vk_index()];
            let reduced = avm_sim_chonk::reduce(vk, &proof, self.oracle, advisor)?;
            outputs.push(tx_base_output(kind, reduced.public_inputs)?);
            terms.push((vk, reduced.pairing_terms));
            openings.push(reduced.triple_ipa);
        }
        let terms: Vec<_> = terms.iter().map(|(vk, terms)| (*vk, terms)).collect();
        if !terms.is_empty()
            && !avm_sim_chonk::pairing_points(&terms, self.oracle, advisor).check(pairing)
        {
            return Err(EpochError::Proof(VerifyError::Rejected("pairing")));
        }
        check_triple_ipa(&openings, self.oracle, &input.tail, advisor)?;
        Ok(outputs)
    }
}

/// Checks the Chonk proofs' TripleIPA openings through their fold
/// ([`avm_sim_ipa::verify_folded_triple_ipa`]), with `folded` the folded claim's IPA proof
/// ([`avm_sim_ipa::decode_proof`]) and its SRS MSM's slopes ([`SlopeTape`]), if any; without
/// openings, its proof must be empty.
fn check_triple_ipa<A: Advisor>(
    openings: &[DeferredTripleIpa],
    oracle: Oracle,
    folded: &FoldedIpa<'_>,
    advisor: &A,
) -> Result<(), EpochError> {
    if openings.is_empty() {
        return match folded.proof {
            [] => Ok(()),
            _ => Err(EpochError::Input("an IPA proof without IPA claims")),
        };
    }
    let proof = avm_sim_ipa::decode_proof(folded.proof)?;
    if folded.slopes.is_empty() {
        avm_sim_ipa::verify_folded_triple_ipa(openings, oracle, &proof, advisor)?;
    } else {
        let tape = SlopeTape::new(advisor, folded.slopes);
        avm_sim_ipa::verify_folded_triple_ipa(openings, oracle, &proof, &tape)?;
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
