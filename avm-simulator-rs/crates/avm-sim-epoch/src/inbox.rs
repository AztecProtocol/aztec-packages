//! The inbox rolling hash: the hash chain that L1's Inbox keeps over the leaves of the L1-to-L2
//! messages in the order they were sent (`Hash.sol::accumulateInboxRollingHash`,
//! `inbox_rolling_hash.ts`, `inbox_rolling_hash.nr`). A checkpoint header holds the chain's value
//! after the messages its blocks append to the L1-to-L2 message tree, and L1 accepts the header
//! only if that value is one its Inbox stored.

use avm_sim_core::constants::generated::DOM_SEP__INBOX_ROLLING_HASH;
use avm_sim_core::hashing::sha256_to_field;
use avm_sim_crypto::Fr;

/// The chain's value `h` extended by `leaf`: `sha256_to_field` of the separator's 4 big-endian
/// bytes, then `h` and `leaf` in 32 each.
pub fn link(h: Fr, leaf: Fr) -> Fr {
    let mut bytes = [0u8; 4 + 32 + 32];
    bytes[..4].copy_from_slice(&(DOM_SEP__INBOX_ROLLING_HASH as u32).to_be_bytes());
    bytes[4..36].copy_from_slice(&h.to_be_bytes());
    bytes[36..].copy_from_slice(&leaf.to_be_bytes());
    sha256_to_field(&bytes)
}

/// The chain's value `start` extended by `leaves`, in order.
pub fn accumulate(start: Fr, leaves: &[Fr]) -> Fr {
    leaves.iter().fold(start, |h, leaf| link(h, *leaf))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `single_leaf_matches_reference` in `inbox_rolling_hash.nr`.
    #[test]
    fn a_link_is_the_protocols() {
        let expected = Fr::from_canonical_limbs_const([
            0x2291c3060d441f04,
            0x555d2d82e4a5e33c,
            0xd50aae7d84f190e3,
            0x00066dfa22681f66,
        ]);
        assert_eq!(link(Fr::ZERO, Fr::from_u64(11)), expected);
        assert!(DOM_SEP__INBOX_ROLLING_HASH <= u128::from(u32::MAX));
    }
}
