//! The blob encoding of a checkpoint's transactions and blocks, field for field as the protocol's
//! (`types/src/blob_data/` in the protocol circuits, `blob-lib/src/encoding/` in TypeScript).
//!
//! A transaction's fields are its tx start marker (a prefix and its sections' sizes), its tx hash,
//! its fee, then its note hashes, nullifiers, L2-to-L1 message hashes, public data writes (slot and
//! value), private logs (length and fields each), the flat public log payload, and its contract
//! class log (address and fields). A block's transactions are followed by seven block-end fields,
//! and a checkpoint's blocks by its end marker (`blobs::checkpoint_end_marker`).

use alloc::vec::Vec;

use avm_sim_core::constants::generated::{BLOCK_END_PREFIX, TX_START_PREFIX};
use avm_sim_core::types::{
    GlobalVariables, PublicDataWrite, PublicLog, ScopedL2ToL1Message, TreeSnapshots,
};
use avm_sim_crypto::Fr;

use crate::EpochError;
use avm_sim_core::hashing::sha256_to_field;

/// The number of block-end fields.
pub const BLOCK_END_FIELDS: usize = 7;

/// A transaction's effects, as its blob fields encode them.
pub struct TxEffect<'a> {
    pub reverted: bool,
    pub tx_hash: Fr,
    pub transaction_fee: Fr,
    pub note_hashes: &'a [Fr],
    pub nullifiers: &'a [Fr],
    /// The hashes of the L2-to-L1 messages ([`l2_to_l1_message_hash`]).
    pub l2_to_l1_msgs: &'a [Fr],
    pub public_data_writes: &'a [PublicDataWrite],
    /// Each private log's fields, up to its length.
    pub private_logs: &'a [&'a [Fr]],
    pub public_logs: &'a [PublicLog],
    /// The contract class log's contract address and fields, up to its length.
    pub contract_class_log: Option<(Fr, &'a [Fr])>,
}

impl TxEffect<'_> {
    /// Appends the transaction's blob fields to `out`.
    pub fn write(&self, out: &mut Vec<Fr>) -> Result<(), EpochError> {
        let private_logs_length: usize = self.private_logs.iter().map(|log| log.len()).sum();
        let public_logs_length: usize =
            self.public_logs.iter().map(|log| 2 + log.fields.len()).sum();
        let class_log_length = self.contract_class_log.map_or(0, |(_, fields)| fields.len());
        let fields = 3
            + self.note_hashes.len()
            + self.nullifiers.len()
            + self.l2_to_l1_msgs.len()
            + 2 * self.public_data_writes.len()
            + self.private_logs.len()
            + private_logs_length
            + public_logs_length
            + self.contract_class_log.map_or(0, |_| 1 + class_log_length);

        let marker = pack(
            TX_START_PREFIX,
            &[
                (fields as u64, 32),
                (u64::from(self.reverted), 8),
                (class_log_length as u64, 16),
                (public_logs_length as u64, 32),
                (private_logs_length as u64, 16),
                (self.private_logs.len() as u64, 16),
                (self.public_data_writes.len() as u64, 16),
                (self.l2_to_l1_msgs.len() as u64, 16),
                (self.nullifiers.len() as u64, 16),
                (self.note_hashes.len() as u64, 16),
            ],
        )
        .ok_or(EpochError::Mismatch("a transaction's effects exceed its tx start marker"))?;

        out.reserve(fields);
        out.extend([marker, self.tx_hash, self.transaction_fee]);
        out.extend_from_slice(self.note_hashes);
        out.extend_from_slice(self.nullifiers);
        out.extend_from_slice(self.l2_to_l1_msgs);
        out.extend(self.public_data_writes.iter().flat_map(|w| [w.leaf_slot, w.value]));
        for log in self.private_logs {
            out.push(Fr::from_u64(log.len() as u64));
            out.extend_from_slice(log);
        }
        for log in self.public_logs {
            out.extend([Fr::from_u64(log.fields.len() as u64), log.contract_address]);
            out.extend_from_slice(&log.fields);
        }
        if let Some((address, fields)) = self.contract_class_log {
            out.push(address);
            out.extend_from_slice(fields);
        }
        Ok(())
    }
}

/// A block's end fields: its end marker (prefix, timestamp, number, transaction count), its state
/// field (the trees' next free indices and the mana used), the archive root before it, and the
/// four trees' roots after it.
pub fn block_end_fields(
    global_variables: &GlobalVariables,
    last_archive_root: Fr,
    state: &TreeSnapshots,
    num_txs: usize,
    total_mana_used: u64,
) -> Result<[Fr; BLOCK_END_FIELDS], EpochError> {
    const OVERFLOW: EpochError = EpochError::Mismatch("a block's end data exceeds its blob fields");
    let marker = pack(
        BLOCK_END_PREFIX,
        &[
            (num_txs as u64, 16),
            (u64::from(global_variables.block_number), 32),
            (global_variables.timestamp, 64),
        ],
    )
    .ok_or(OVERFLOW)?;
    let state_field = pack(
        u128::from(state.l1_to_l2_message_tree.next_available_leaf_index),
        &[
            (total_mana_used, 48),
            (state.public_data_tree.next_available_leaf_index, 40),
            (state.nullifier_tree.next_available_leaf_index, 42),
            (state.note_hash_tree.next_available_leaf_index, 42),
        ],
    )
    .filter(|_| state.l1_to_l2_message_tree.next_available_leaf_index < 1 << 36)
    .ok_or(OVERFLOW)?;
    Ok([
        marker,
        state_field,
        last_archive_root,
        state.note_hash_tree.root,
        state.nullifier_tree.root,
        state.public_data_tree.root,
        state.l1_to_l2_message_tree.root,
    ])
}

/// `(value, bits)` from the least significant bits up, then `top` above them; `None` if a value does
/// not fit its bits or the whole is not below `2^253`.
fn pack(top: u128, parts: &[(u64, u32)]) -> Option<Fr> {
    let mut limbs = [0u64; 4];
    let mut shift = 0u32;
    for (value, bits) in parts {
        let value = *value;
        if *bits < 64 && value >> bits != 0 {
            return None;
        }
        or_at(&mut limbs, u128::from(value), shift)?;
        shift += bits;
    }
    or_at(&mut limbs, top, shift)?;
    (limbs[3] >> 61 == 0).then(|| Fr::from_canonical_limbs(limbs)).flatten()
}

/// ORs `value` into `limbs` at bit `shift`; `None` if it does not fit 256 bits.
fn or_at(limbs: &mut [u64; 4], value: u128, shift: u32) -> Option<()> {
    let word = (shift / 64) as usize;
    let bit = shift % 64;
    let wide = [value as u64, (value >> 64) as u64, 0];
    let mut carry = 0u64;
    for (i, part) in wide.into_iter().enumerate() {
        let shifted = (part << bit) | carry;
        carry = if bit == 0 { 0 } else { part >> (64 - bit) };
        if shifted != 0 {
            *limbs.get_mut(word + i)? |= shifted;
        }
    }
    Some(())
}

/// The hash of an L2-to-L1 message in the transaction's effects: `sha256_to_field` of the contract
/// address, the rollup version, the recipient (20 bytes), the chain id and the content.
pub fn l2_to_l1_message_hash(message: &ScopedL2ToL1Message, version: Fr, chain_id: Fr) -> Fr {
    let mut bytes = [0u8; 148];
    bytes[..32].copy_from_slice(&message.contract_address.to_be_bytes());
    bytes[32..64].copy_from_slice(&version.to_be_bytes());
    bytes[64..84].copy_from_slice(&message.message.recipient.to_be_bytes()[12..]);
    bytes[84..116].copy_from_slice(&chain_id.to_be_bytes());
    bytes[116..].copy_from_slice(&message.message.content.to_be_bytes());
    sha256_to_field(&bytes)
}

/// Where field `index` of a checkpoint's blob fields is, by decoding them: its transaction or block
/// and section. For reports of a mismatch.
#[cfg(feature = "host")]
pub fn locate(fields: &[Fr], index: usize) -> alloc::string::String {
    use alloc::format;

    let bits = |f: &Fr, from: u32, count: u32| -> u64 {
        let limbs = f.to_canonical_limbs();
        let mut v = 0u128;
        for b in (0..count).rev() {
            let at = from + b;
            v = (v << 1) | u128::from((limbs[(at / 64) as usize] >> (at % 64)) & 1);
        }
        v as u64
    };
    let (mut at, mut tx, mut block) = (0usize, 0usize, 0usize);
    while at < fields.len() {
        let f = &fields[at];
        if u128::from(bits(f, 184, 64)) == TX_START_PREFIX {
            let total = bits(f, 0, 32) as usize;
            let counts = [
                ("note hashes", bits(f, 168, 16) as usize),
                ("nullifiers", bits(f, 152, 16) as usize),
                ("L2-to-L1 messages", bits(f, 136, 16) as usize),
                ("public data writes", 2 * bits(f, 120, 16) as usize),
                ("private logs", (bits(f, 104, 16) + bits(f, 88, 16)) as usize),
                ("public logs", bits(f, 56, 32) as usize),
            ];
            if index < at + total.max(1) {
                let mut start = at + 3;
                if index < start {
                    return format!(
                        "block {block}, tx {tx}: {}",
                        ["tx start marker", "tx hash", "transaction fee"][index - at]
                    );
                }
                for (name, count) in counts {
                    if index < start + count {
                        return format!("block {block}, tx {tx}: {name}, field {}", index - start);
                    }
                    start += count;
                }
                return format!(
                    "block {block}, tx {tx}: contract class log, field {}",
                    index - start
                );
            }
            at += total.max(1);
            tx += 1;
        } else if u128::from(bits(f, 112, 64)) == BLOCK_END_PREFIX {
            if index < at + BLOCK_END_FIELDS {
                return format!("block {block}: block end field {}", index - at);
            }
            at += BLOCK_END_FIELDS;
            block += 1;
            tx = 0;
        } else {
            return format!(
                "field {index}, after block {block}, tx {tx}: field {at} is not a marker"
            );
        }
    }
    format!("field {index}, past the {} fields", fields.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use avm_sim_core::types::{AppendOnlyTreeSnapshot, L2ToL1Message};

    fn bit_field(bits: &[(u64, u32)]) -> Fr {
        let mut v = Fr::ZERO;
        let mut shift = Fr::ONE;
        for (value, size) in bits {
            v += Fr::from_u64(*value) * shift;
            for _ in 0..*size {
                shift = shift.double();
            }
        }
        v
    }

    /// The layout of `create_tx_start_marker`, field by field from the least significant.
    #[test]
    fn the_tx_start_marker_packs_its_sizes() {
        let log: [Fr; 3] = [Fr::ONE; 3];
        let logs: [&[Fr]; 2] = [&log, &log[..1]];
        let writes = [PublicDataWrite { leaf_slot: Fr::from_u64(5), value: Fr::from_u64(6) }];
        let public =
            [PublicLog { fields: alloc::vec![Fr::from_u64(9)], contract_address: Fr::ONE }];
        let class_fields = [Fr::from_u64(77); 4];
        let effect = TxEffect {
            reverted: true,
            tx_hash: Fr::from_u64(1),
            transaction_fee: Fr::from_u64(2),
            note_hashes: &[Fr::from_u64(3)],
            nullifiers: &[Fr::from_u64(4), Fr::from_u64(44)],
            l2_to_l1_msgs: &[],
            public_data_writes: &writes,
            private_logs: &logs,
            public_logs: &public,
            contract_class_log: Some((Fr::from_u64(8), &class_fields)),
        };
        let mut out = Vec::new();
        effect.write(&mut out).expect("fits");
        // 3 + 1 + 2 + 0 + 2 + (2 + 4) + 3 + (1 + 4)
        assert_eq!(out.len(), 22);
        let expected = bit_field(&[
            (22, 32),
            (1, 8),
            (4, 16),
            (3, 32),
            (4, 16),
            (2, 16),
            (1, 16),
            (0, 16),
            (2, 16),
            (1, 16),
            (TX_START_PREFIX as u64, 32),
        ]);
        assert_eq!(out[0], expected);
        assert_eq!(out[8], Fr::from_u64(3));
        assert_eq!(&out[14..17], &[Fr::ONE, Fr::ONE, Fr::from_u64(9)]);
        assert_eq!(out[17], Fr::from_u64(8));
    }

    /// `correct_block_end_marker` and the state field's layout in `block_blob_data.nr`.
    #[test]
    fn the_block_end_fields_pack_their_values() {
        let gv = GlobalVariables { block_number: 123, timestamp: 456789, ..Default::default() };
        let snapshot = |root: u64, next: u64| AppendOnlyTreeSnapshot {
            root: Fr::from_u64(root),
            next_available_leaf_index: next,
        };
        let state = TreeSnapshots {
            l1_to_l2_message_tree: snapshot(1, 16),
            note_hash_tree: snapshot(2, 128),
            nullifier_tree: snapshot(3, 256),
            public_data_tree: snapshot(4, 64),
        };
        let fields = block_end_fields(&gv, Fr::from_u64(9), &state, 99, 1000).expect("fits");
        let marker = bit_field(&[(99, 16), (123, 32), (456789, 64), (BLOCK_END_PREFIX as u64, 32)]);
        assert_eq!(fields[0], marker);
        assert_eq!(fields[1], bit_field(&[(1000, 48), (64, 40), (256, 42), (128, 42), (16, 36)]));
        assert_eq!(
            &fields[2..],
            &[9, 2, 3, 4, 1].map(Fr::from_u64),
            "last archive, note hash, nullifier, public data, L1-to-L2 roots"
        );
    }

    #[test]
    fn oversized_values_are_rejected() {
        assert!(pack(1, &[(1 << 16, 16)]).is_none());
        assert!(pack(1 << 100, &[(0, 64), (0, 64), (0, 64)]).is_none());
        assert!(pack(TX_START_PREFIX, &[(5, 32)]).is_some());
    }

    /// `compute_l2_to_l1_message_hash` in `hash.nr`, with the byte layout of `Hash.sol`.
    #[test]
    fn the_message_hash_covers_its_parts_in_order() {
        let message = ScopedL2ToL1Message {
            message: L2ToL1Message { recipient: Fr::from_u64(0xabcd), content: Fr::from_u64(7) },
            contract_address: Fr::from_u64(3),
        };
        let mut bytes = alloc::vec![0u8; 148];
        bytes[31] = 3;
        bytes[63] = 5;
        bytes[82] = 0xab;
        bytes[83] = 0xcd;
        bytes[115] = 6;
        bytes[147] = 7;
        assert_eq!(
            l2_to_l1_message_hash(&message, Fr::from_u64(5), Fr::from_u64(6)),
            sha256_to_field(&bytes)
        );
    }
}
