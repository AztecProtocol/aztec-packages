//! BLAKE3's keyed hash mode on leanvm-bake's BLAKE3 compression (`verifier::blake3::compress`),
//! which a ZisK guest runs on ZisK's BLAKE3f precompile: the statement digest's hash
//! (SPEC-statement.md v1) costs a few dozen steps per 64-byte block there instead of a software
//! compression's ~1,000. Bit-for-bit the `blake3` crate's `keyed_hash` (tested against it).

const CHUNK_START: u32 = 1;
const CHUNK_END: u32 = 2;
const PARENT: u32 = 4;
const ROOT: u32 = 8;
const KEYED_HASH: u32 = 16;
const BLOCKS_PER_CHUNK: usize = 16;

fn compress(cv: &[u32; 8], block: &[u32; 16], counter: u64, len: u32, flags: u32) -> [u32; 8] {
    let mut input = [0u32; verifier::blake3::INPUT_WORDS];
    input[..8].copy_from_slice(cv);
    input[8..24].copy_from_slice(block);
    input[24..].copy_from_slice(&[counter as u32, (counter >> 32) as u32, len, flags]);
    let out = verifier::blake3::compress(&input);
    core::array::from_fn(|i| out[i])
}

fn words<const N: usize>(bytes: &[u8]) -> [u32; N] {
    core::array::from_fn(|i| u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()))
}

/// One chain step of TxStatement v3's effect chains (E-interface §2/§3a): a raw compression of a
/// 64-byte block, counter 0, block length 64, flags `KEYED_HASH` alone.
pub fn chain_compress(cv: &[u32; 8], block: &[u8; 64]) -> [u32; 8] {
    compress(cv, &words(block), 0, 64, KEYED_HASH)
}

/// BLAKE3's keyed hash of at most one chunk (1,024 bytes) of input, any length.
pub fn keyed_hash_short(key: &[u8; 32], data: &[u8]) -> [u8; 32] {
    assert!(data.len() <= 64 * BLOCKS_PER_CHUNK, "one chunk");
    let mut cv: [u32; 8] = words(key);
    let n_blocks = data.len().div_ceil(64).max(1);
    for b in 0..n_blocks {
        let part = &data[64 * b..(64 * b + 64).min(data.len())];
        let mut block = [0u8; 64];
        block[..part.len()].copy_from_slice(part);
        let mut flags = KEYED_HASH;
        if b == 0 {
            flags |= CHUNK_START;
        }
        if b == n_blocks - 1 {
            flags |= CHUNK_END | ROOT;
        }
        cv = compress(&cv, &words(&block), 0, part.len() as u32, flags);
    }
    let mut r = [0u8; 32];
    for (i, w) in cv.iter().enumerate() {
        r[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
    r
}

/// An incremental keyed BLAKE3 hasher (32-byte output) of input in 32-byte units, eight
/// little-endian words each: the statement digest's header and fields.
pub struct KeyedHasher {
    key: [u32; 8],
    cv: [u32; 8],
    chunk: u64,
    blocks: usize,
    /// The pending block, in 16-byte quarters: none to four.
    buf: [u32; 16],
    quarters: usize,
    stack: Vec<[u32; 8]>,
}

impl KeyedHasher {
    pub fn new(key: &[u8; 32]) -> KeyedHasher {
        let key = words(key);
        KeyedHasher { key, cv: key, chunk: 0, blocks: 0, buf: [0; 16], quarters: 0, stack: Vec::new() }
    }

    fn parent(&self, left: &[u32; 8], right: &[u32; 8], flags: u32) -> [u32; 8] {
        let mut block = [0u32; 16];
        block[..8].copy_from_slice(left);
        block[8..].copy_from_slice(right);
        compress(&self.key, &block, 0, 64, KEYED_HASH | PARENT | flags)
    }

    /// The pending (full) block, which is not the input's last.
    fn flush_block(&mut self) {
        let start = if self.blocks == 0 { CHUNK_START } else { 0 };
        let end = if self.blocks == BLOCKS_PER_CHUNK - 1 { CHUNK_END } else { 0 };
        self.cv = compress(&self.cv, &self.buf, self.chunk, 64, KEYED_HASH | start | end);
        self.quarters = 0;
        self.blocks += 1;
        if end != 0 {
            let mut cv = self.cv;
            let mut total = self.chunk + 1;
            while total & 1 == 0 {
                let left = self.stack.pop().expect("a left subtree");
                cv = self.parent(&left, &cv, 0);
                total >>= 1;
            }
            self.stack.push(cv);
            self.chunk += 1;
            self.cv = self.key;
            self.blocks = 0;
        }
    }

    /// 32 bytes of input as their eight little-endian words.
    pub fn update_words(&mut self, half: &[u32; 8]) {
        let (lo, hi) = half.split_at(4);
        self.update_quarter(lo.try_into().expect("4 words"));
        self.update_quarter(hi.try_into().expect("4 words"));
    }

    fn update_quarter(&mut self, q: &[u32; 4]) {
        if self.quarters == 4 {
            self.flush_block();
        }
        self.buf[4 * self.quarters..4 * self.quarters + 4].copy_from_slice(q);
        self.quarters += 1;
    }

    /// 16 bytes of input (one TxStatement v1a cell).
    pub fn update16(&mut self, bytes: &[u8; 16]) {
        self.update_quarter(&words(bytes));
    }

    /// 32 bytes of input.
    pub fn update32(&mut self, bytes: &[u8; 32]) {
        self.update_words(&words(bytes));
    }

    pub fn finalize(&self) -> [u8; 32] {
        let mut block = self.buf;
        block[4 * self.quarters..].fill(0);
        let len = 16 * self.quarters as u32;
        let start = if self.blocks == 0 { CHUNK_START } else { 0 };
        let flags = KEYED_HASH | start | CHUNK_END;
        let out = if self.stack.is_empty() {
            compress(&self.cv, &block, self.chunk, len, flags | ROOT)
        } else {
            let mut right = compress(&self.cv, &block, self.chunk, len, flags);
            for (i, left) in self.stack.iter().enumerate().rev() {
                right = self.parent(left, &right, if i == 0 { ROOT } else { 0 });
            }
            right
        };
        let mut r = [0u8; 32];
        for (i, w) in out.iter().enumerate() {
            r[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_blake3_crate() {
        let key: [u8; 32] = core::array::from_fn(|i| (7 * i + 3) as u8);
        let data: Vec<u8> = (0..100_000u32).map(|i| (i * 31 + i / 7) as u8).collect();
        for units in [0, 1, 2, 3, 31, 32, 33, 64, 65, 96, 128, 129, 160, 1000, 2786, 3000] {
            let len = 32 * units;
            let mut h = KeyedHasher::new(&key);
            for part in data[..len].as_chunks::<32>().0 {
                h.update32(part);
            }
            assert_eq!(h.finalize(), *blake3::keyed_hash(&key, &data[..len]).as_bytes(), "{len}");
        }
        for cells in [0, 1, 3, 4, 5, 63, 64, 65, 127, 129, 255, 1000] {
            let len = 16 * cells;
            let mut h = KeyedHasher::new(&key);
            for part in data[..len].as_chunks::<16>().0 {
                h.update16(part);
            }
            assert_eq!(h.finalize(), *blake3::keyed_hash(&key, &data[..len]).as_bytes(), "cells {cells}");
        }
        for len in [0, 1, 16, 63, 64, 65, 496, 1000, 1024] {
            assert_eq!(keyed_hash_short(&key, &data[..len]), *blake3::keyed_hash(&key, &data[..len]).as_bytes(), "{len}");
        }
    }
}
