//! Batches of proofs as the guest programs receive them, and the digest they commit.
//!
//! A batch is a list of `(VK, public inputs, proof)` triples, each as bb writes it (32 big-endian
//! bytes per field). Each distinct VK is decoded and hashed once, and one pairing check covers the
//! whole batch.

use alloc::vec::Vec;

use avm_sim_chonk::group::KzgPairingCheck;
use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::sha256;

use crate::codec::words;
use crate::{HonkVk, Reduced, VerifyError, pairing_points, reduce};

/// Verifies every proof of the batch and returns its digest ([`digest`]). One pairing check covers
/// all of them ([`pairing_points`]).
pub fn verify_encoded(
    batch: &[(&[u8], &[u8], &[u8])],
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<[u8; 32], VerifyError> {
    let mut vks: Vec<(&[u8], HonkVk)> = Vec::new();
    let mut proofs = Vec::with_capacity(batch.len());
    for (vk_bytes, public_inputs, proof) in batch {
        let index = match vks.iter().position(|(bytes, _)| bytes == vk_bytes) {
            Some(index) => index,
            None => {
                vks.push((vk_bytes, HonkVk::from_bytes(vk_bytes)?));
                vks.len() - 1
            }
        };
        proofs.push((index, *public_inputs, *proof));
    }
    let vks: Vec<HonkVk> = vks.into_iter().map(|(_, vk)| vk).collect();
    Ok(digest(&verify_with_vks(&vks, &proofs, pairing, advisor)?))
}

/// Verifies every proof of the batch, each a `(vk index, public inputs, proof)` against `vks`,
/// with one pairing check for all of them ([`pairing_points`]), and returns what each one reduces
/// to, in order: its public inputs and IPA claim.
pub fn verify_with_vks(
    vks: &[HonkVk],
    proofs: &[(usize, &[u8], &[u8])],
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<Vec<Reduced>, VerifyError> {
    let mut reduced = Vec::with_capacity(proofs.len());
    for (index, public_inputs, proof) in proofs {
        let vk = vks.get(*index).ok_or(VerifyError::Malformed("no VK at the proof's index"))?;
        reduced.push(reduce(vk, words(public_inputs)?, words(proof)?, advisor)?);
    }
    let terms: Vec<_> = proofs
        .iter()
        .zip(&reduced)
        .map(|((index, ..), r)| (&vks[*index], &r.pairing_terms))
        .collect();
    if !terms.is_empty() && !pairing_points(&terms, advisor).check(pairing) {
        return Err(VerifyError::Rejected("pairing"));
    }
    Ok(reduced)
}

/// The bytes of one proof's result that the digest covers.
const DIGESTED_BYTES: usize = 7 * 32;

/// The SHA-256 of each proof's VK hash and IPA claim (its six public-input fields), in order, each
/// field element as 32 big-endian bytes. The guests commit it as their public output.
pub fn digest(reduced: &[Reduced]) -> [u8; 32] {
    let mut digested = Vec::with_capacity(reduced.len() * DIGESTED_BYTES);
    for r in reduced {
        append_digested(r, &mut digested);
    }
    sha256(&digested)
}

fn append_digested(r: &Reduced, out: &mut Vec<u8>) {
    out.extend_from_slice(&r.vk_hash.to_be_bytes());
    for f in &r.rollup_io.ipa_claim.fields {
        out.extend_from_slice(&f.to_be_bytes());
    }
}
