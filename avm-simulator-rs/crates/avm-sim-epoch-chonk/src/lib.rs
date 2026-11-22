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
//! ([`avm_sim_chonk::pairing_points`]). The transcript's oracle is a parameter: the program's is
//! [`PROGRAM_ORACLE`], Keccak, which bb uses with `BB_CHONK_TRANSCRIPT=keccak`; a tx base verifies
//! Poseidon2 ones in-circuit. **The TripleIPA claims are not checked yet.**
//!
//! A transaction's proof frame is its Chonk proof, as bb writes it (bytes), which holds the
//! kernel's public inputs. No frame comes after the transactions'.
#![no_std]

extern crate alloc;
#[cfg(feature = "host")]
extern crate std;

#[cfg(feature = "host")]
pub mod fixture;

use alloc::vec::Vec;

use avm_sim_chonk::group::KzgPairingCheck;
use avm_sim_chonk::verifier::EMBEDDED_VKS;
use avm_sim_chonk::{HidingVk, Oracle, PROGRAM_ORACLE};
use avm_sim_core::constants::generated::DOM_SEP__BLOCK_HEADER_HASH;
use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::Advisor;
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

impl Route for ChonkEpoch {
    /// The Chonk proof.
    type Tx<'a> = &'a [u8];
    type Tail<'a> = ();

    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<&'a [u8], EpochError> {
        frames.bytes().ok_or(MISSING)
    }

    fn read_tail<'a>(_: &mut impl Frames<'a>) -> Result<(), EpochError> {
        Ok(())
    }

    fn verify<A: Advisor>(
        &self,
        input: &EpochInput<'_, ChonkEpoch>,
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<Vec<Vec<Fr>>, EpochError> {
        let mut outputs = Vec::with_capacity(input.txs.len());
        let mut terms = Vec::with_capacity(input.txs.len());
        for ((_, kind), tx) in input.header.txs().zip(&input.txs) {
            let proof = avm_sim_chonk::proof::fields_from_bytes(tx.proof)?;
            let vk = &self.vks[kind.vk_index()];
            let reduced = avm_sim_chonk::reduce(vk, &proof, self.oracle, advisor)?;
            outputs.push(tx_base_output(kind, reduced.public_inputs)?);
            terms.push((vk, reduced.pairing_terms));
        }
        let terms: Vec<_> = terms.iter().map(|(vk, terms)| (*vk, terms)).collect();
        if !terms.is_empty()
            && !avm_sim_chonk::pairing_points(&terms, self.oracle, advisor).check(pairing)
        {
            return Err(EpochError::Proof(VerifyError::Rejected("pairing")));
        }
        Ok(outputs)
    }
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
