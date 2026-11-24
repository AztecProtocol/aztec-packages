use aztec_core::constants::generated::{BLOCK_END_PREFIX, TX_START_PREFIX};
use aztec_crypto::Fr;
use aztec_epoch::blob_data::BLOCK_END_FIELDS;

/// Where field `index` of a checkpoint's blob fields is, by decoding them: its transaction or block
/// and section. For reports of a mismatch.
pub fn locate(fields: &[Fr], index: usize) -> String {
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
