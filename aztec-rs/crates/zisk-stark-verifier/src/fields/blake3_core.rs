//! BLAKE3 over a swappable permutation, so the ZisK guest reaches the `blake3f` precompile.
//!
//! A drop-in for the three `blake3::Hasher` methods `Blake3Transcript` uses, so switching backends
//! is a `use`. The crate stays the implementation everywhere else and the test oracle here.

use core::mem::MaybeUninit;

const BLOCK_LEN: usize = 64;
const CHUNK_LEN: usize = 1024;

const CHUNK_START: u32 = 1 << 0;
const CHUNK_END: u32 = 1 << 1;
const PARENT: u32 = 1 << 2;
const ROOT: u32 = 1 << 3;

const IV: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];

/// Stack depth is `popcount(chunks)`, so this bounds it at 2^54 chunks (the reference's figure).
const CV_STACK_LEN: usize = 54;

/// ZisK's `syscall_blake3f(state, input)`: two direct operands. It reads both `[u64; 8]` as
/// `[u32; 16]`, so `pack` is a little-endian view rather than a conversion. The symbol links by
/// name alone, so a signature that drifts from ZisK's is not a build error: it runs the precompile
/// on the wrong addresses.
#[cfg(all(target_os = "zkvm", target_vendor = "zisk"))]
extern "C" {
    fn syscall_blake3f(state: *mut [u64; 8], input: *const [u64; 8]);
}

#[cfg(all(target_os = "zkvm", target_vendor = "zisk"))]
#[inline]
fn pack(words: &[u32; 16]) -> [u64; 8] {
    core::array::from_fn(|i| (words[2 * i] as u64) | ((words[2 * i + 1] as u64) << 32))
}

/// The seven rounds alone: `blake3_f` is the permutation the precompile proves, so state init and
/// feedforward stay with the caller.
#[inline]
fn permute7(v: &mut [u32; 16], m: &[u32; 16]) {
    #[cfg(all(target_os = "zkvm", target_vendor = "zisk"))]
    {
        // Packed into owned buffers, not cast in place: `[u32; 16]` is 4-aligned, `[u64; 8]` is 8.
        let mut state = pack(v);
        let input = pack(m);
        unsafe { syscall_blake3f(&mut state, &input) };
        for i in 0..8 {
            v[2 * i] = state[i] as u32;
            v[2 * i + 1] = (state[i] >> 32) as u32;
        }
    }
    #[cfg(not(all(target_os = "zkvm", target_vendor = "zisk")))]
    {
        /// Verbatim from `blake3_core.hpp` and ZisK's `round.rs`, so the two paths cannot diverge.
        const SIGMA: [[usize; 16]; 7] = [
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
            [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8],
            [3, 4, 10, 12, 13, 2, 7, 14, 6, 5, 9, 0, 11, 15, 8, 1],
            [10, 7, 12, 9, 14, 3, 13, 15, 4, 0, 11, 2, 5, 8, 1, 6],
            [12, 13, 9, 11, 15, 10, 14, 8, 7, 2, 5, 3, 0, 1, 6, 4],
            [9, 14, 11, 5, 8, 12, 15, 1, 13, 3, 0, 10, 2, 6, 4, 7],
            [11, 15, 5, 0, 1, 9, 8, 6, 14, 10, 2, 12, 3, 4, 7, 13],
        ];

        #[inline]
        #[allow(clippy::too_many_arguments)]
        fn g(v: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, x: u32, y: u32) {
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
            v[d] = (v[d] ^ v[a]).rotate_right(16);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(12);
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
            v[d] = (v[d] ^ v[a]).rotate_right(8);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(7);
        }

        for s in SIGMA.iter() {
            g(v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
    }
}

/// `[0..8]` is the chaining value; all 16 are the XOF block.
#[inline]
fn compress(
    cv: &[u32; 8],
    block: &[u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u32; 16] {
    let mut v = [
        cv[0],
        cv[1],
        cv[2],
        cv[3],
        cv[4],
        cv[5],
        cv[6],
        cv[7],
        IV[0],
        IV[1],
        IV[2],
        IV[3],
        counter as u32,
        (counter >> 32) as u32,
        block_len,
        flags,
    ];
    permute7(&mut v, block);
    for i in 0..8 {
        v[i] ^= v[i + 8];
        v[i + 8] ^= cv[i];
    }
    v
}

#[inline]
fn first8(v: &[u32; 16]) -> [u32; 8] {
    core::array::from_fn(|i| v[i])
}

#[inline]
fn words_from_le_bytes(bytes: &[u8; BLOCK_LEN]) -> [u32; 16] {
    core::array::from_fn(|i| {
        u32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]])
    })
}

/// [`compress`] over u64 lanes: `cv` is `[u32; 8]` and `block` `[u32; 16]` read little-endian in
/// pairs, which is the precompile's own operand layout, so the guest packs nothing.
#[inline]
fn compress64(
    cv: &[u64; 4],
    block: &[u64; 8],
    counter: u64,
    block_len: u32,
    flags: u32,
) -> [u64; 8] {
    let iv = |i: usize| IV[2 * i] as u64 | (IV[2 * i + 1] as u64) << 32;
    let mut s = [
        cv[0],
        cv[1],
        cv[2],
        cv[3],
        iv(0),
        iv(1),
        counter,
        block_len as u64 | (flags as u64) << 32,
    ];
    permute7_64(&mut s, block);
    for i in 0..4 {
        s[i] ^= s[i + 4];
        s[i + 4] ^= cv[i];
    }
    s
}

/// [`permute7`] on the precompile's operand layout. Only this differs between guest and host, so
/// the state layout and feedforward above are what `compress64_matches_compress` tests.
#[inline]
fn permute7_64(s: &mut [u64; 8], block: &[u64; 8]) {
    #[cfg(all(target_os = "zkvm", target_vendor = "zisk"))]
    unsafe {
        syscall_blake3f(s, block)
    };
    #[cfg(not(all(target_os = "zkvm", target_vendor = "zisk")))]
    {
        let mut v: [u32; 16] = core::array::from_fn(|i| (s[i / 2] >> (32 * (i % 2))) as u32);
        let m: [u32; 16] = core::array::from_fn(|i| (block[i / 2] >> (32 * (i % 2))) as u32);
        permute7(&mut v, &m);
        *s = core::array::from_fn(|i| v[2 * i] as u64 | (v[2 * i + 1] as u64) << 32);
    }
}

#[inline]
fn first4(v: &[u64; 8]) -> [u64; 4] {
    [v[0], v[1], v[2], v[3]]
}

const CHUNK_WORDS: usize = CHUNK_LEN / 8;
const IV64: [u64; 4] = [
    IV[0] as u64 | (IV[1] as u64) << 32,
    IV[2] as u64 | (IV[3] as u64) << 32,
    IV[4] as u64 | (IV[5] as u64) << 32,
    IV[6] as u64 | (IV[7] as u64) << 32,
];

/// A compression not applied yet, so the root flag can still be added: (cv, block, counter, len, flags).
type Pending = ([u64; 4], [u64; 8], u64, u32, u32);

fn apply(p: Pending) -> [u64; 4] {
    first4(&compress64(&p.0, &p.1, p.2, p.3, p.4))
}

/// BLAKE3-256 of `n` u64 words, `word(i)` each, absorbed as little-endian bytes: the first four
/// digest words. One-shot, so no byte buffering and no XOF machinery.
pub fn hash_le64_words(n: usize, word: impl Fn(usize) -> u64) -> [u64; 4] {
    let (cv, block, counter, len, flags) = subtree(&word, n, 0, n.div_ceil(CHUNK_WORDS).max(1));
    first4(&compress64(&cv, &block, counter, len, flags | ROOT))
}

/// BLAKE3-256 of one block of eight words, the node compression's case of [`hash_le64_words`]: the
/// first four digest words.
#[inline]
pub fn hash_le64_block(words: &[u64; 8]) -> [u64; 4] {
    first4(&compress64(&IV64, words, 0, BLOCK_LEN as u32, CHUNK_START | CHUNK_END | ROOT))
}

/// Chunks `[c0, c0 + nc)` of the input, as their pending top compression.
fn subtree<W: Fn(usize) -> u64>(word: &W, n: usize, c0: usize, nc: usize) -> Pending {
    if nc == 1 {
        return chunk_tail(word, c0 * CHUNK_WORDS, ((c0 + 1) * CHUNK_WORDS).min(n), c0 as u64);
    }
    // The spec's split: the left subtree takes the largest power of two chunks below `nc`.
    let left = 1usize << (usize::BITS - 1 - (nc - 1).leading_zeros());
    let (l, r) = (apply(subtree(word, n, c0, left)), apply(subtree(word, n, c0 + left, nc - left)));
    (IV64, [l[0], l[1], l[2], l[3], r[0], r[1], r[2], r[3]], 0, BLOCK_LEN as u32, PARENT)
}

/// Words `[start, end)` as one chunk: every block but the last applied.
fn chunk_tail<W: Fn(usize) -> u64>(word: &W, start: usize, end: usize, counter: u64) -> Pending {
    let n_blocks = (end - start).div_ceil(8).max(1);
    let mut cv = IV64;
    for b in 0..n_blocks {
        let at = start + 8 * b;
        let block: [u64; 8] = core::array::from_fn(|k| if at + k < end { word(at + k) } else { 0 });
        let flags = if b == 0 { CHUNK_START } else { 0 };
        if b + 1 == n_blocks {
            return (cv, block, counter, ((end - at) * 8) as u32, flags | CHUNK_END);
        }
        cv = apply((cv, block, counter, BLOCK_LEN as u32, flags));
    }
    unreachable!()
}

/// Kept unapplied so the root can be squeezed at any output block.
#[derive(Clone, Copy)]
struct Output {
    input_cv: [u32; 8],
    block_words: [u32; 16],
    counter: u64,
    block_len: u32,
    flags: u32,
}

impl Output {
    fn chaining_value(&self) -> [u32; 8] {
        first8(&compress(
            &self.input_cv,
            &self.block_words,
            self.counter,
            self.block_len,
            self.flags,
        ))
    }

    /// The root compression re-run with `block` as the output-block counter.
    fn root_block(&self, block: u64) -> [u8; BLOCK_LEN] {
        let words =
            compress(&self.input_cv, &self.block_words, block, self.block_len, self.flags | ROOT);
        let mut out = [0u8; BLOCK_LEN];
        for (i, w) in words.iter().enumerate() {
            out[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        out
    }
}

#[derive(Clone, Copy)]
struct ChunkState {
    cv: [u32; 8],
    counter: u64,
    block: [u8; BLOCK_LEN],
    block_len: u8,
    blocks_compressed: u8,
}

impl ChunkState {
    fn new(cv: [u32; 8], counter: u64) -> Self {
        ChunkState { cv, counter, block: [0; BLOCK_LEN], block_len: 0, blocks_compressed: 0 }
    }

    fn len(&self) -> usize {
        BLOCK_LEN * self.blocks_compressed as usize + self.block_len as usize
    }

    /// CHUNK_START rides only the chunk's first block.
    fn start_flag(&self) -> u32 {
        if self.blocks_compressed == 0 { CHUNK_START } else { 0 }
    }

    fn update(&mut self, mut input: &[u8]) {
        while !input.is_empty() {
            // Deferred: the chunk's last block carries CHUNK_END, unknowable until more arrives.
            if self.block_len as usize == BLOCK_LEN {
                let words = words_from_le_bytes(&self.block);
                self.cv = first8(&compress(
                    &self.cv,
                    &words,
                    self.counter,
                    BLOCK_LEN as u32,
                    self.start_flag(),
                ));
                self.blocks_compressed += 1;
                self.block = [0; BLOCK_LEN];
                self.block_len = 0;
            }
            let want = BLOCK_LEN - self.block_len as usize;
            let take = want.min(input.len());
            self.block[self.block_len as usize..self.block_len as usize + take]
                .copy_from_slice(&input[..take]);
            self.block_len += take as u8;
            input = &input[take..];
        }
    }

    fn output(&self) -> Output {
        Output {
            input_cv: self.cv,
            block_words: words_from_le_bytes(&self.block),
            counter: self.counter,
            block_len: self.block_len as u32,
            flags: self.start_flag() | CHUNK_END,
        }
    }
}

fn parent_output(left: [u32; 8], right: [u32; 8]) -> Output {
    let mut block_words = [0u32; 16];
    block_words[..8].copy_from_slice(&left);
    block_words[8..].copy_from_slice(&right);
    Output { input_cv: IV, block_words, counter: 0, block_len: BLOCK_LEN as u32, flags: PARENT }
}

/// Drop-in for `blake3::Hasher` at the surface `Blake3Transcript` uses.
#[derive(Clone)]
pub struct Hasher {
    chunk: ChunkState,
    /// Uninitialised, not zeroed: zeroing 1.7 KB costs the guest more than the node hash it
    /// precedes, and nothing at or above `cv_stack_len` is ever read.
    cv_stack: [MaybeUninit<[u32; 8]>; CV_STACK_LEN],
    cv_stack_len: u8,
}

impl Default for Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Hasher {
    pub fn new() -> Self {
        Hasher {
            chunk: ChunkState::new(IV, 0),
            cv_stack: [MaybeUninit::uninit(); CV_STACK_LEN],
            cv_stack_len: 0,
        }
    }

    /// The entry at `cv_stack_len`, which callers have just decremented past.
    #[inline]
    fn pop(&self) -> [u32; 8] {
        // SAFETY: `push_cv` writes before incrementing, so everything below the len is initialised.
        unsafe { self.cv_stack[self.cv_stack_len as usize].assume_init() }
    }

    fn push_cv(&mut self, mut cv: [u32; 8], mut total_chunks: u64) {
        // A trailing zero bit means the subtree to the left is full, so the two are siblings.
        while total_chunks & 1 == 0 {
            self.cv_stack_len -= 1;
            cv = parent_output(self.pop(), cv).chaining_value();
            total_chunks >>= 1;
        }
        self.cv_stack[self.cv_stack_len as usize] = MaybeUninit::new(cv);
        self.cv_stack_len += 1;
    }

    pub fn update(&mut self, mut input: &[u8]) {
        while !input.is_empty() {
            if self.chunk.len() == CHUNK_LEN {
                let cv = self.chunk.output().chaining_value();
                let total = self.chunk.counter + 1;
                self.push_cv(cv, total);
                self.chunk = ChunkState::new(IV, total);
            }
            let want = CHUNK_LEN - self.chunk.len();
            let take = want.min(input.len());
            self.chunk.update(&input[..take]);
            input = &input[take..];
        }
    }

    /// `&self` like the crate's: the transcript finalizes repeatedly and absorbs afterwards.
    pub fn finalize_xof(&self) -> OutputReader {
        let mut output = self.chunk.output();
        for i in (0..self.cv_stack_len as usize).rev() {
            // SAFETY: i < cv_stack_len, so a push wrote this entry.
            output =
                parent_output(unsafe { self.cv_stack[i].assume_init() }, output.chaining_value());
        }
        OutputReader { output, position: 0 }
    }
}

/// Drop-in for `blake3::OutputReader`.
pub struct OutputReader {
    output: Output,
    position: u64,
}

impl OutputReader {
    pub fn set_position(&mut self, position: u64) {
        self.position = position;
    }

    pub fn fill(&mut self, buf: &mut [u8]) {
        let mut written = 0;
        while written < buf.len() {
            let block = self.output.root_block(self.position / BLOCK_LEN as u64);
            let offset = (self.position % BLOCK_LEN as u64) as usize;
            let take = (BLOCK_LEN - offset).min(buf.len() - written);
            buf[written..written + take].copy_from_slice(&block[offset..offset + take]);
            written += take;
            self.position += take as u64;
        }
    }
}
