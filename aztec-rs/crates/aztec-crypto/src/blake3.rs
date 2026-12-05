//! BLAKE3's compression function (the AVM's `BLAKE3COMPRESSION`), with ZisK's `BLAKE3F`
//! precompile in ZisK guests built with the `zisk` feature, software everywhere else.

/// BLAKE3's IV (SHA-256's).
pub const BLAKE3_IV: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

/// Domain flags of the compression function's `flags` word.
pub mod flags {
    pub const CHUNK_START: u32 = 1 << 0;
    pub const CHUNK_END: u32 = 1 << 1;
    pub const PARENT: u32 = 1 << 2;
    pub const ROOT: u32 = 1 << 3;
    pub const KEYED_HASH: u32 = 1 << 4;
    pub const DERIVE_KEY_CONTEXT: u32 = 1 << 5;
    pub const DERIVE_KEY_MATERIAL: u32 = 1 << 6;
}

const MSG_PERMUTATION: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];

#[inline(always)]
fn g(v: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, mx: u32, my: u32) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(mx);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(12);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(my);
    v[d] = (v[d] ^ v[a]).rotate_right(8);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(7);
}

/// The seven rounds of BLAKE3 on the 16-word state `v` with message block `m` (ZisK's `blake3_f`).
#[cfg_attr(zkvm = "zisk", allow(dead_code))]
fn rounds(v: &mut [u32; 16], m: &[u32; 16]) {
    let mut m = *m;
    for round in 0..7 {
        g(v, 0, 4, 8, 12, m[0], m[1]);
        g(v, 1, 5, 9, 13, m[2], m[3]);
        g(v, 2, 6, 10, 14, m[4], m[5]);
        g(v, 3, 7, 11, 15, m[6], m[7]);
        g(v, 0, 5, 10, 15, m[8], m[9]);
        g(v, 1, 6, 11, 12, m[10], m[11]);
        g(v, 2, 7, 8, 13, m[12], m[13]);
        g(v, 3, 4, 9, 14, m[14], m[15]);
        if round < 6 {
            m = MSG_PERMUTATION.map(|i| m[i]);
        }
    }
}

/// BLAKE3's compression function, truncated to the chaining value: compresses the 16-word
/// `block` (little-endian words, zero-padded past `block_len` bytes) into the chaining value
/// `cv` with the 64-bit block `counter`, `block_len` and `flags`, and returns the first eight
/// output words, `v[i] ^ v[i + 8]`. Every input is taken as it is: a `block_len` above 64 or
/// undefined flag bits are not refused, as in the specification's `compress`.
pub fn blake3_compression(
    cv: &[u32; 8],
    block: &[u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u32; 8] {
    let mut v = [
        cv[0],
        cv[1],
        cv[2],
        cv[3],
        cv[4],
        cv[5],
        cv[6],
        cv[7],
        BLAKE3_IV[0],
        BLAKE3_IV[1],
        BLAKE3_IV[2],
        BLAKE3_IV[3],
        counter as u32,
        (counter >> 32) as u32,
        block_len,
        flags,
    ];
    #[cfg(zkvm = "zisk")]
    crate::zisk::blake3_f(&mut v, block);
    #[cfg(not(zkvm = "zisk"))]
    rounds(&mut v, block);
    core::array::from_fn(|i| v[i] ^ v[i + 8])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(bytes: &[u8]) -> [u32; 16] {
        let mut padded = [0u8; 64];
        padded[..bytes.len()].copy_from_slice(bytes);
        core::array::from_fn(|i| u32::from_le_bytes(padded[4 * i..4 * i + 4].try_into().unwrap()))
    }

    fn bytes(cv: &[u32; 8]) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (chunk, w) in out.chunks_mut(4).zip(cv) {
            chunk.copy_from_slice(&w.to_le_bytes());
        }
        out
    }

    /// BLAKE3("") and BLAKE3("abc") are each one compression of one block from the IV.
    #[test]
    fn one_block_hashes() {
        let f = flags::CHUNK_START | flags::CHUNK_END | flags::ROOT;
        let empty = blake3_compression(&BLAKE3_IV, &words(b""), 0, 0, f);
        assert_eq!(
            bytes(&empty),
            [
                0xaf, 0x13, 0x49, 0xb9, 0xf5, 0xf9, 0xa1, 0xa6, 0xa0, 0x40, 0x4d, 0xea, 0x36, 0xdc,
                0xc9, 0x49, 0x9b, 0xcb, 0x25, 0xc9, 0xad, 0xc1, 0x12, 0xb7, 0xcc, 0x9a, 0x93, 0xca,
                0xe4, 0x1f, 0x32, 0x62
            ]
        );
        let abc = blake3_compression(&BLAKE3_IV, &words(b"abc"), 0, 3, f);
        assert_eq!(
            bytes(&abc),
            [
                0x64, 0x37, 0xb3, 0xac, 0x38, 0x46, 0x51, 0x33, 0xff, 0xb6, 0x3b, 0x75, 0x27, 0x3a,
                0x8d, 0xb5, 0x48, 0xc5, 0x58, 0x46, 0x5d, 0x79, 0xdb, 0x03, 0xfd, 0x35, 0x9c, 0x6c,
                0xd5, 0xbd, 0x9d, 0x85
            ]
        );
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }
        fn bytes<const N: usize>(&mut self) -> [u8; N] {
            core::array::from_fn(|_| self.next() as u8)
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn cv_words(bytes: &[u8; 32]) -> [u32; 8] {
        core::array::from_fn(|i| u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()))
    }

    /// The chaining value of one chunk (at most 1024 bytes) at `counter`, one compression per
    /// block, as the specification's `ChunkState` computes it.
    fn chunk_cv(key: &[u32; 8], chunk: &[u8], counter: u64, mode: u32, root: bool) -> [u32; 8] {
        let blocks: alloc::vec::Vec<&[u8]> =
            if chunk.is_empty() { alloc::vec![&[][..]] } else { chunk.chunks(64).collect() };
        let mut cv = *key;
        for (i, block) in blocks.iter().enumerate() {
            let mut f = mode;
            if i == 0 {
                f |= flags::CHUNK_START;
            }
            if i == blocks.len() - 1 {
                f |= flags::CHUNK_END;
                if root {
                    f |= flags::ROOT;
                }
            }
            cv = blake3_compression(&cv, &words(block), counter, block.len() as u32, f);
        }
        cv
    }

    /// Random inputs against the official `blake3` crate: every flag the hash modes set, block
    /// lengths 0 to 64, and counters across both 32-bit halves.
    #[test]
    fn matches_the_official_blake3() {
        use ::blake3::hazmat::{HasherExt, Mode, merge_subtrees_non_root};
        let mut rng = Rng(0x5eed);
        for _ in 0..300 {
            let key: [u8; 32] = rng.bytes();
            let key_words = cv_words(&key);
            let data: [u8; 1024] = rng.bytes();

            // Root of a one-chunk input, every mode.
            let len = rng.below(1025) as usize;
            let msg = &data[..len];
            assert_eq!(
                chunk_cv(&BLAKE3_IV, msg, 0, 0, true),
                cv_words(::blake3::hash(msg).as_bytes()),
            );
            assert_eq!(
                chunk_cv(&key_words, msg, 0, flags::KEYED_HASH, true),
                cv_words(::blake3::keyed_hash(&key, msg).as_bytes()),
            );
            let context = "aztec-pq/fr1 test context";
            let context_key =
                chunk_cv(&BLAKE3_IV, context.as_bytes(), 0, flags::DERIVE_KEY_CONTEXT, true);
            let derived = ::blake3::derive_key(context, msg);
            assert_eq!(
                chunk_cv(&context_key, msg, 0, flags::DERIVE_KEY_MATERIAL, true),
                cv_words(&derived),
            );

            // Non-root chunk chaining values at a random chunk counter (up to 2^54).
            let counter = rng.next() >> 10;
            let len = 1 + rng.below(1024) as usize;
            let mut hasher = ::blake3::Hasher::new_keyed(&key);
            hasher.set_input_offset(counter * 1024).update(&data[..len]);
            assert_eq!(
                chunk_cv(&key_words, &data[..len], counter, flags::KEYED_HASH, false),
                cv_words(&hasher.finalize_non_root()),
            );

            // A parent node.
            let (left, right): ([u8; 32], [u8; 32]) = (rng.bytes(), rng.bytes());
            let mut block = [0u8; 64];
            block[..32].copy_from_slice(&left);
            block[32..].copy_from_slice(&right);
            assert_eq!(
                blake3_compression(
                    &key_words,
                    &words(&block),
                    0,
                    64,
                    flags::PARENT | flags::KEYED_HASH
                ),
                cv_words(&merge_subtrees_non_root(&left, &right, Mode::KeyedHash(&key))),
            );

            // Extended output at a random output block counter (up to 2^58): the root compression
            // with that counter.
            let len = rng.below(65) as usize;
            let output_block = rng.next() >> 6;
            let mut reader = ::blake3::Hasher::new_keyed(&key).update(&data[..len]).finalize_xof();
            reader.set_position(output_block * 64);
            let mut out = [0u8; 32];
            reader.fill(&mut out);
            let f = flags::CHUNK_START | flags::CHUNK_END | flags::ROOT | flags::KEYED_HASH;
            assert_eq!(
                blake3_compression(&key_words, &words(&data[..len]), output_block, len as u32, f),
                cv_words(&out),
            );
        }
    }
}
