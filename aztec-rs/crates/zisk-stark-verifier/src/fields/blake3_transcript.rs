//! Fiat-Shamir transcript that is a genuine BLAKE3 over the absorbed byte
//! stream, with challenges drawn from that hash's XOF.
//!
//! Wraps the reference `blake3` crate rather than reimplementing the
//! construction, so the verifier side is correct by definition and can serve as
//! the oracle for the C++ prover (`TranscriptGL` + `blake3core::Hasher`).
//!
//! Inside the ZisK guest it wraps [`crate::fields::blake3_core`] instead, which is the same construction
//! over the `blake3f` precompile. Only the `use` differs; `blake3_core`'s tests keep the two
//! identical.
//!
//! Why this is not a `Transcript<F, H: Hash<F>>`: that type is a sponge, with
//! `WIDTH`/`RATE`/`CAPACITY` and a state carried *as block content*. BLAKE3
//! carries its state in the chaining value, which no sponge signature can
//! express, so it gets its own type rather than a `Hash` impl pretending BLAKE3
//! is a width-8 permutation.

use alloc::vec::Vec;

use crate::fields::PrimeField64;

#[cfg(all(target_os = "zkvm", target_vendor = "zisk"))]
use crate::fields::blake3_core::Hasher as Blake3Hasher;
#[cfg(not(all(target_os = "zkvm", target_vendor = "zisk")))]
use ::blake3::Hasher as Blake3Hasher;

const GL_P: u64 = 0xFFFFFFFF00000001;

/// One conditional subtract, matching `blake3core::to_canonical`. A u64 is
/// always below 2p, so this is a full reduction.
#[inline]
pub(crate) fn canon(x: u64) -> u64 {
    if x >= GL_P { x - GL_P } else { x }
}

/// Words per 64-byte XOF output block.
const XOF_BLOCK_WORDS: usize = 8;

/// Words `get_state` returns: the 32-byte BLAKE3 digest, matching `HASH_SIZE`
/// on the C++ side (`TranscriptGL::transcriptStateSize`). Do not widen this: it is
/// the digest width, and publicsHash / evalsHash / lastPolFRIHash all depend on it.
pub const BLAKE3_TRANSCRIPT_STATE_WORDS: usize = 4;

/// Words a full XOF block carries, i.e. the width of `blake3core::permute8`.
pub const BLAKE3_TRANSCRIPT_XOF_WORDS: usize = XOF_BLOCK_WORDS;

pub struct Blake3Transcript<F: PrimeField64> {
    hasher: Blake3Hasher,
    /// The XOF output block currently loaded.
    xof: [u64; XOF_BLOCK_WORDS],
    /// Words already consumed from `xof`.
    offset: usize,
    /// Index of the output block held in `xof`.
    block: u64,
    /// Whether `xof` reflects the current absorbed stream.
    valid: bool,
    _marker: core::marker::PhantomData<F>,
}

impl<F: PrimeField64> Default for Blake3Transcript<F> {
    fn default() -> Self {
        Self::new()
    }
}

impl<F: PrimeField64> Blake3Transcript<F> {
    pub fn new() -> Self {
        Blake3Transcript {
            hasher: Blake3Hasher::new(),
            xof: [0u64; XOF_BLOCK_WORDS],
            offset: 0,
            block: 0,
            valid: false,
            _marker: core::marker::PhantomData,
        }
    }

    pub fn put(&mut self, inputs: &[F]) {
        for x in inputs {
            self.hasher.update(&x.as_canonical_u64().to_le_bytes());
        }
        // The stream changed, so XOF material from the old prefix is stale.
        self.valid = false;
        self.offset = 0;
        self.block = 0;
    }

    /// Load XOF output block `self.block`.
    fn load_block(&mut self) {
        let mut reader = self.hasher.finalize_xof();
        reader.set_position(self.block * 64);
        let mut buf = [0u8; 64];
        reader.fill(&mut buf);
        for i in 0..XOF_BLOCK_WORDS {
            let raw = u64::from_le_bytes(buf[8 * i..8 * i + 8].try_into().unwrap());
            self.xof[i] = canon(raw);
        }
        self.offset = 0;
        self.valid = true;
    }

    fn get_fields1(&mut self) -> F {
        if !self.valid {
            self.block = 0;
            self.load_block();
        } else if self.offset == XOF_BLOCK_WORDS {
            self.block += 1;
            self.load_block();
        }
        let v = self.xof[self.offset];
        self.offset += 1;
        F::from_u64(v)
    }

    /// The BLAKE3 digest of the transcript so far. Does **not** consume, matching
    /// the sponge version, which reads `state` rather than draining `out`.
    pub fn get_state(&mut self) -> Vec<F> {
        let mut reader = self.hasher.finalize_xof();
        let mut buf = [0u8; 8 * BLAKE3_TRANSCRIPT_STATE_WORDS];
        reader.fill(&mut buf);
        (0..BLAKE3_TRANSCRIPT_STATE_WORDS)
            .map(|i| {
                F::from_u64(canon(u64::from_le_bytes(buf[8 * i..8 * i + 8].try_into().unwrap())))
            })
            .collect()
    }

    /// A full 64-byte XOF block: the same eight words `blake3core::permute8` squeezes.
    ///
    /// `get_state` reads only the first four, because that is the digest width the C++
    /// `TranscriptGL::getState` returns. Anything that wants a width-8 permutation --
    /// the lattice chain -- wants this instead: the eight words cost the same single
    /// compression, so halving a chain's rounds is free.
    pub fn get_xof_block(&mut self) -> Vec<F> {
        let mut reader = self.hasher.finalize_xof();
        let mut buf = [0u8; 8 * XOF_BLOCK_WORDS];
        reader.fill(&mut buf);
        (0..XOF_BLOCK_WORDS)
            .map(|i| {
                F::from_u64(canon(u64::from_le_bytes(buf[8 * i..8 * i + 8].try_into().unwrap())))
            })
            .collect()
    }

    pub fn get_field(&mut self, value: &mut [F]) {
        for v in value.iter_mut().take(3) {
            *v = self.get_fields1();
        }
    }

    /// Verbatim port of `Transcript::get_permutations` so the bit-packing stays
    /// identical across hash families -- only the source of `fields` differs.
    pub fn get_permutations(&mut self, n: u64, n_bits: u64) -> Vec<u64> {
        let total_bits = n * n_bits;
        let n_fields = ((total_bits - 1) / 63) + 1;
        let mut fields = Vec::with_capacity(n_fields as usize);
        for _ in 0..n_fields {
            fields.push(self.get_fields1());
        }

        let mut cur_field = 0usize;
        let mut cur_bit = 0u64;

        let mut permutations = alloc::vec![0u64; n as usize];
        for slot in permutations.iter_mut() {
            let mut a = 0u64;
            for j in 0..n_bits {
                let bit = (fields[cur_field].as_canonical_u64() >> cur_bit) & 1;
                if bit == 1 {
                    a += 1 << j;
                }
                cur_bit += 1;
                if cur_bit == 63 {
                    cur_bit = 0;
                    cur_field += 1;
                }
            }
            *slot = a;
        }
        permutations
    }
}

impl<F: PrimeField64> crate::fields::transcript::TranscriptLike<F> for Blake3Transcript<F> {
    fn new_transcript() -> Self {
        Self::new()
    }
    fn put(&mut self, inputs: &[F]) {
        Blake3Transcript::put(self, inputs)
    }
    fn get_field(&mut self, value: &mut [F]) {
        Blake3Transcript::get_field(self, value)
    }
    fn get_state(&mut self) -> Vec<F> {
        Blake3Transcript::get_state(self)
    }
    fn get_permutations(&mut self, n: u64, n_bits: u64) -> Vec<u64> {
        Blake3Transcript::get_permutations(self, n, n_bits)
    }
}
