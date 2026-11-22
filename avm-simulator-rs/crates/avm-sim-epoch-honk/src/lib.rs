//! The honk-epoch programs' [`Route`]: every transaction comes with its tx base proof
//! (`noir/crates/tx_base_{private,public}`, a Keccak UltraHonk rollup proof, made outside the
//! program), whose public inputs are its kernel output.
//!
//! The program verifies every tx base proof against the tx base VK of its kind
//! ([`TX_BASE_VKS`]), with one pairing check for all ([`avm_sim_honk::batch::verify_with_vks`]),
//! and their IPA claims through their fold ([`avm_sim_ipa::verify_folded`]), whose IPA proof and
//! the slopes of whose SRS MSM the input carries.
//!
//! A transaction's proof frames are its tx base public inputs and proof, as bb writes them
//! (bytes). After the transactions' come:
//!
//! 1. the IPA proof of the fold of the tx base proofs' IPA claims (`avm_sim_ipa::fold`), which the
//!    host makes (`avm_sim_ipa::prover`), as bb writes fields (bytes); empty for an epoch without
//!    transactions;
//! 2. the slopes of the bucket additions of the folded claim's SRS MSM, which the host records
//!    (`avm_sim_ipa::prover::folded_slopes`), four limbs each (words); empty, the additions take
//!    inverses instead.
#![no_std]

extern crate alloc;
#[cfg(feature = "host")]
extern crate std;

#[cfg(feature = "host")]
pub mod fixture;

use alloc::vec::Vec;

use avm_sim_chonk::group::KzgPairingCheck;
use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::{Advisor, SlopeTape};
use avm_sim_epoch::input::{EpochInput, Frames, MISSING};
use avm_sim_epoch::{EpochError, Route};
use avm_sim_honk::{HonkVk, Reduced};
use avm_sim_ipa::Claim;

/// The tx base VKs, private then public, as bb writes them: every transaction's tx base proof is
/// verified against the one of its kind. `scripts/gen_tx_base_vks.sh` copies them from the epoch
/// fixture's.
pub const TX_BASE_VKS: [&[u8]; 2] =
    [include_bytes!("../vks/private"), include_bytes!("../vks/public")];

/// The route of the tx base proofs, with the tx base VKs, private then public, it verifies them
/// against.
pub struct HonkEpoch {
    pub vks: [HonkVk; 2],
}

impl HonkEpoch {
    /// The route with the compiled-in tx base VKs ([`TX_BASE_VKS`]), parsed and hashed: the
    /// programs'.
    pub fn compiled_in() -> Result<HonkEpoch, EpochError> {
        Ok(HonkEpoch {
            vks: [HonkVk::from_bytes(TX_BASE_VKS[0])?, HonkVk::from_bytes(TX_BASE_VKS[1])?],
        })
    }
}

/// A transaction's tx base proof, as bb writes its files.
#[derive(Clone, Copy, Debug)]
pub struct TxBaseProof<'a> {
    pub public_inputs: &'a [u8],
    pub proof: &'a [u8],
}

/// The IPA proof of the fold of the tx base proofs' IPA claims, and the slopes of its SRS MSM.
#[derive(Clone, Copy, Debug)]
pub struct FoldedIpa<'a> {
    pub proof: &'a [u8],
    pub slopes: &'a [[u64; 4]],
}

impl Route for HonkEpoch {
    type Tx<'a> = TxBaseProof<'a>;
    type Tail<'a> = FoldedIpa<'a>;

    fn read_tx<'a>(frames: &mut impl Frames<'a>) -> Result<TxBaseProof<'a>, EpochError> {
        Ok(TxBaseProof {
            public_inputs: frames.bytes().ok_or(MISSING)?,
            proof: frames.bytes().ok_or(MISSING)?,
        })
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
        input: &EpochInput<'_, HonkEpoch>,
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<Vec<Vec<Fr>>, EpochError> {
        let proofs: Vec<_> = input
            .header
            .txs()
            .zip(&input.txs)
            .map(|((_, kind), tx)| (kind.vk_index(), tx.proof.public_inputs, tx.proof.proof))
            .collect();
        let reduced = avm_sim_honk::batch::verify_with_vks(&self.vks, &proofs, pairing, advisor)?;
        check_ipa_claims(&reduced, &input.tail, advisor)?;
        Ok(reduced.into_iter().map(|r| r.public_inputs).collect())
    }
}

/// Checks the tx base proofs' IPA claims through their fold ([`avm_sim_ipa::verify_folded`]), with
/// `folded` the folded claim's IPA proof ([`avm_sim_ipa::decode_proof`]) and its SRS MSM's slopes
/// ([`SlopeTape`]), if any; without proofs, its proof must be empty.
fn check_ipa_claims<A: Advisor>(
    reduced: &[Reduced],
    folded: &FoldedIpa<'_>,
    advisor: &A,
) -> Result<(), EpochError> {
    if reduced.is_empty() {
        return match folded.proof {
            [] => Ok(()),
            _ => Err(EpochError::Input("an IPA proof without IPA claims")),
        };
    }
    let proofs = reduced
        .iter()
        .map(|r| r.ipa_proof.iter().map(avm_sim_honk::codec::fr).collect::<Result<Vec<_>, _>>())
        .collect::<Result<Vec<_>, _>>()?;
    let claims: Vec<(Claim, &[Fr])> = reduced
        .iter()
        .zip(&proofs)
        .map(|(r, proof)| {
            let c = &r.rollup_io.ipa_claim;
            let claim = Claim {
                challenge: c.challenge,
                evaluation: c.evaluation,
                commitment: c.commitment,
            };
            (claim, proof.as_slice())
        })
        .collect();
    let proof = avm_sim_ipa::decode_proof(folded.proof)?;
    if folded.slopes.is_empty() {
        avm_sim_ipa::verify_folded(&claims, &proof, advisor)?;
    } else {
        avm_sim_ipa::verify_folded(&claims, &proof, &SlopeTape::new(advisor, folded.slopes))?;
    }
    Ok(())
}
