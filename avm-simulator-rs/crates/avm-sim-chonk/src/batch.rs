//! Batches of proofs as the guest programs receive them, and the digest they commit.
//!
//! A batch is a list of `(VK, proof)` pairs, each as bb writes it (32 big-endian bytes per field).
//! Each distinct VK is decoded and hashed once; the proofs are decoded and reduced one at a time,
//! so memory holds one proof's fields and every proof's pairing terms at a time, and one pairing
//! check covers them all.

use alloc::vec::Vec;

use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::sha256;

use crate::group::KzgPairingCheck;
use crate::proof::fields_from_bytes;
use crate::transcript::Oracle;
use crate::{HidingVk, Reduced, VerifyError, pairing_points, reduce};

/// Verifies every proof of the batch and returns its digest ([`digest`]). One pairing check covers
/// all of them ([`pairing_points`]). Every transcript is derived with `oracle`.
pub fn verify_encoded(
    batch: &[(&[u8], &[u8])],
    oracle: Oracle,
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<[u8; 32], VerifyError> {
    let mut vks: Vec<(&[u8], HidingVk)> = Vec::new();
    let mut digested = Vec::with_capacity(batch.len() * DIGESTED_BYTES);
    let mut terms = Vec::with_capacity(batch.len());
    for (vk_bytes, proof_bytes) in batch {
        let index = match vks.iter().position(|(bytes, _)| bytes == vk_bytes) {
            Some(index) => index,
            None => {
                vks.push((vk_bytes, HidingVk::from_bytes(vk_bytes)?));
                vks.len() - 1
            }
        };
        let proof = fields_from_bytes(proof_bytes)?;
        let reduced = reduce(&vks[index].1, &proof, oracle, advisor)?;
        append_digested(&reduced, &mut digested);
        terms.push((index, reduced.pairing_terms));
    }
    let terms: Vec<_> = terms.iter().map(|(index, terms)| (&vks[*index].1, terms)).collect();
    if !terms.is_empty() && !pairing_points(&terms, oracle, advisor).check(pairing) {
        return Err(VerifyError::Rejected("pairing"));
    }
    Ok(sha256(&digested))
}

/// The bytes of one proof's result that the digest covers.
const DIGESTED_BYTES: usize = 11 * 32;

/// The SHA-256 of each proof's VK hash and TripleIPA claim (its three commitments, their
/// evaluations and the univariate challenge), in order, each field element as 32 big-endian
/// bytes. The guests commit it as their public output.
pub fn digest(reduced: &[Reduced]) -> [u8; 32] {
    let mut digested = Vec::with_capacity(reduced.len() * DIGESTED_BYTES);
    for r in reduced {
        append_digested(r, &mut digested);
    }
    sha256(&digested)
}

fn append_digested(r: &Reduced, out: &mut Vec<u8>) {
    let c = &r.triple_ipa.claim;
    let fields: [Fr; 4] =
        [r.vk_hash, c.unshifted_commitment.x, c.unshifted_commitment.y, c.shifted_commitment.x];
    for f in fields {
        out.extend_from_slice(&f.to_be_bytes());
    }
    for f in [c.shifted_commitment.y, c.univariate_commitment.x, c.univariate_commitment.y] {
        out.extend_from_slice(&f.to_be_bytes());
    }
    for f in [
        c.unshifted_evaluation,
        c.shifted_evaluation,
        c.univariate_challenge,
        c.univariate_evaluation,
    ] {
        out.extend_from_slice(&f.to_be_bytes());
    }
}
