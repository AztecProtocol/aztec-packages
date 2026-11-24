//! Which leaf of an indexed tree a key's low-leaf witness must be.

use aztec_core::trees::LeafPreimage;
use aztec_crypto::Fr;

/// Whether a leaf covers `key`: its key is `key`, or below it with no next key or one above it.
pub fn covers(leaf: &LeafPreimage, key: &Fr) -> bool {
    let (Some(k), next) = (leaf.key(), next_key(leaf)) else { return false };
    k == *key || (key.gt(&k) && (next.is_zero() || next.gt(key)))
}

fn next_key(leaf: &LeafPreimage) -> Fr {
    match leaf {
        LeafPreimage::Value(_) => Fr::ZERO,
        LeafPreimage::Nullifier(l) => l.next_key,
        LeafPreimage::PublicData(l) => l.next_key,
    }
}
