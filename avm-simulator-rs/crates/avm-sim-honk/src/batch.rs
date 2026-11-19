//! Batches of proofs as the guest programs receive them, and the digest they commit.
//!
//! A batch is a list of `(VK, public inputs, proof)` triples, each as bb writes it (32 big-endian
//! bytes per field). Each distinct VK is decoded and hashed once, and one pairing check covers the
//! whole batch.

use alloc::vec::Vec;

use avm_sim_chonk::group::{GroupLike, KzgPairingCheck, PairingPoints};
use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::{Fr, G1, sha256};

use crate::codec::words;
use crate::transcript::Transcript;
use crate::{HonkVk, Reduced, VerifyError, reduce};

/// `P = P_0 + Σ_{i>0} c_i P_i` for both points of every pair, with 127-bit challenges `c_i` from a
/// Keccak transcript that absorbs all the points first (bb `PairingPoints::aggregate_multiple`, on
/// the Keccak transcript). One pairing check of the result stands for the checks of all of them.
pub fn aggregate_multiple(points: &[PairingPoints], advisor: &dyn Advisor) -> PairingPoints {
    if let [one] = points {
        return *one;
    }
    let mut t = Transcript::new();
    for p in points {
        t.add_g1("first_component", &p.p0);
        t.add_g1("second_component", &p.p1);
    }
    let mut scalars = alloc::vec![Fr::ONE];
    scalars.extend(t.short_challenges("pp_aggregation_challenge", points.len().saturating_sub(1)));
    let firsts: Vec<G1> = points.iter().map(|p| p.p0).collect();
    let seconds: Vec<G1> = points.iter().map(|p| p.p1).collect();
    PairingPoints {
        p0: G1::batch_mul(&firsts, &scalars, advisor),
        p1: G1::batch_mul(&seconds, &scalars, advisor),
    }
}

/// Verifies every proof of the batch and returns its digest ([`digest`]). The proofs' pairing
/// points are aggregated into one pair, checked with one pairing check.
pub fn verify_encoded(
    batch: &[(&[u8], &[u8], &[u8])],
    pairing: &dyn KzgPairingCheck,
    advisor: &dyn Advisor,
) -> Result<[u8; 32], VerifyError> {
    let mut vks: Vec<(&[u8], HonkVk)> = Vec::new();
    let mut digested = Vec::with_capacity(batch.len() * DIGESTED_BYTES);
    let mut pairing_points = Vec::with_capacity(batch.len());
    for (vk_bytes, public_inputs, proof) in batch {
        let index = match vks.iter().position(|(bytes, _)| bytes == vk_bytes) {
            Some(index) => index,
            None => {
                vks.push((vk_bytes, HonkVk::from_bytes(vk_bytes)?));
                vks.len() - 1
            }
        };
        let reduced = reduce(&vks[index].1, words(public_inputs)?, words(proof)?, advisor)?;
        append_digested(&reduced, &mut digested);
        pairing_points.push(reduced.pairing_points);
    }
    if !pairing_points.is_empty() && !aggregate_multiple(&pairing_points, advisor).check(pairing) {
        return Err(VerifyError::Rejected("pairing"));
    }
    Ok(sha256(&digested))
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
