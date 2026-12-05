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

/// An incremental keyed BLAKE3 hasher (32-byte output).
pub struct KeyedHasher {
    key: [u32; 8],
    cv: [u32; 8],
    chunk: u64,
    blocks: usize,
    buf: [u8; 64],
    buf_len: usize,
    stack: Vec<[u32; 8]>,
}

impl KeyedHasher {
    pub fn new(key: &[u8; 32]) -> KeyedHasher {
        let key = words(key);
        KeyedHasher {
            key,
            cv: key,
            chunk: 0,
            blocks: 0,
            buf: [0; 64],
            buf_len: 0,
            stack: Vec::new(),
        }
    }

    fn parent(&self, left: &[u32; 8], right: &[u32; 8], flags: u32) -> [u32; 8] {
        let mut block = [0u32; 16];
        block[..8].copy_from_slice(left);
        block[8..].copy_from_slice(right);
        compress(&self.key, &block, 0, 64, KEYED_HASH | PARENT | flags)
    }

    /// The buffered (full) block, which is not the input's last.
    fn flush_block(&mut self) {
        let start = if self.blocks == 0 { CHUNK_START } else { 0 };
        let end = if self.blocks == BLOCKS_PER_CHUNK - 1 { CHUNK_END } else { 0 };
        self.cv = compress(&self.cv, &words(&self.buf), self.chunk, 64, KEYED_HASH | start | end);
        self.buf_len = 0;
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

    pub fn update(&mut self, mut input: &[u8]) {
        while !input.is_empty() {
            if self.buf_len == 64 {
                self.flush_block();
            }
            let take = (64 - self.buf_len).min(input.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&input[..take]);
            self.buf_len += take;
            input = &input[take..];
        }
    }

    pub fn finalize(&self) -> [u8; 32] {
        let mut block = [0u8; 64];
        block[..self.buf_len].copy_from_slice(&self.buf[..self.buf_len]);
        let start = if self.blocks == 0 { CHUNK_START } else { 0 };
        let flags = KEYED_HASH | start | CHUNK_END;
        let block = words(&block);
        let out = if self.stack.is_empty() {
            compress(&self.cv, &block, self.chunk, self.buf_len as u32, flags | ROOT)
        } else {
            let mut right = compress(&self.cv, &block, self.chunk, self.buf_len as u32, flags);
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
        let data: Vec<u8> = (0..20_000u32).map(|i| (i * 31 + i / 7) as u8).collect();
        for len in
            [0, 1, 63, 64, 65, 1023, 1024, 1025, 2048, 2049, 3072, 4096, 5000, 8192, 8193, 20_000]
        {
            for split in [1usize, 7, 64, 1000] {
                let mut h = KeyedHasher::new(&key);
                for part in data[..len].chunks(split) {
                    h.update(part);
                }
                assert_eq!(
                    h.finalize(),
                    *blake3::keyed_hash(&key, &data[..len]).as_bytes(),
                    "{len} {split}"
                );
            }
        }
    }
}
