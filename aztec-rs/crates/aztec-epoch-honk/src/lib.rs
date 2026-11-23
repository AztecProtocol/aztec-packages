//! The honk-epoch programs' [`Route`]: every transaction comes with its tx base proof
//! (`noir/crates/tx_base_{private,public}`, a Keccak UltraHonk rollup proof, made outside the
//! program), whose public inputs are its kernel output.
//!
//! The program verifies every tx base proof against the tx base VK of its kind
//! ([`TX_BASE_VKS`]), with one pairing check for all ([`aztec_honk::batch::verify_with_vks`]),
//! and their IPA claims through their fold ([`aztec_ipa::verify_folded`]), whose IPA proof and
//! the slopes of whose SRS MSM the input carries.
//!
//! A transaction's proof frames are its tx base public inputs and proof, as bb writes them
//! (bytes). After the transactions' come:
//!
//! 1. the IPA proof of the fold of the tx base proofs' IPA claims (`aztec_ipa::fold`), which the
//!    host makes (`aztec_ipa::prover`), as bb writes fields (bytes); empty for an epoch without
//!    transactions;
//! 2. the slopes of the bucket additions of the folded claim's SRS MSM, which the host records
//!    (`aztec_ipa::prover::folded_slopes`), four limbs each (words); empty, the additions take
//!    inverses instead.
#![no_std]

extern crate alloc;
#[cfg(feature = "host")]
extern crate std;

#[cfg(feature = "host")]
pub mod fixture;

use alloc::vec::Vec;

use aztec_chonk::group::KzgPairingCheck;
use aztec_crypto::Fr;
use aztec_crypto::advice::{Advisor, SlopeTape};
use aztec_epoch::input::{Frames, MISSING};
use aztec_epoch::kernel::TxKind;
use aztec_epoch::{EpochError, Route};
use aztec_honk::{HonkVk, Reduced};
use aztec_ipa::Claim;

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

/// What a tx base proof reduces to: its IPA claim and the pairing check left, which
/// [`HonkEpoch::finish`] checks with the other proofs'.
#[derive(Clone, Debug)]
pub struct HonkReduced {
    vk_index: usize,
    reduced: Reduced,
}

impl Route for HonkEpoch {
    const TX_FRAMES: usize = 2;
    type Tx<'a> = TxBaseProof<'a>;
    type Tail<'a> = FoldedIpa<'a>;
    type Reduced = HonkReduced;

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

    fn reduce<A: Advisor>(
        &self,
        tx: &TxBaseProof<'_>,
        kind: TxKind,
        advisor: &A,
    ) -> Result<(Vec<Fr>, HonkReduced), EpochError> {
        let vk_index = kind.vk_index();
        let vk =
            self.vks.get(vk_index).ok_or(EpochError::Input("no VK of the transaction's kind"))?;
        let mut reduced = aztec_honk::reduce(
            vk,
            aztec_honk::codec::words(tx.public_inputs)?,
            aztec_honk::codec::words(tx.proof)?,
            advisor,
        )?;
        let output = core::mem::take(&mut reduced.public_inputs);
        Ok((output, HonkReduced { vk_index, reduced }))
    }

    fn finish<A: Advisor>(
        &self,
        reduced: Vec<HonkReduced>,
        tail: &FoldedIpa<'_>,
        pairing: &dyn KzgPairingCheck,
        advisor: &A,
    ) -> Result<(), EpochError> {
        let terms: Vec<_> =
            reduced.iter().map(|r| (&self.vks[r.vk_index], &r.reduced.pairing_terms)).collect();
        if !terms.is_empty() && !aztec_honk::pairing_points(&terms, advisor).check(pairing) {
            return Err(EpochError::Proof(aztec_honk::VerifyError::Rejected("pairing")));
        }
        let reduced: Vec<Reduced> = reduced.into_iter().map(|r| r.reduced).collect();
        check_ipa_claims(&reduced, tail, advisor)
    }
}

/// Checks the tx base proofs' IPA claims through their fold ([`aztec_ipa::verify_folded`]), with
/// `folded` the folded claim's IPA proof ([`aztec_ipa::decode_proof`]) and its SRS MSM's slopes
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
        .map(|r| r.ipa_proof.iter().map(aztec_honk::codec::fr).collect::<Result<Vec<_>, _>>())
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
    let proof = aztec_ipa::decode_proof(folded.proof)?;
    if folded.slopes.is_empty() {
        aztec_ipa::verify_folded(&claims, &proof, advisor)?;
    } else {
        aztec_ipa::verify_folded(&claims, &proof, &SlopeTape::new(advisor, folded.slopes))?;
    }
    Ok(())
}
