//! SHA-256: its compression function, and the hash, at once ([`sha256`]) or fed incrementally
//! ([`Sha256`]), which compresses each block with the zkVM's precompiles in SP1 and ZisK guests
//! built with the `sp1` or `zisk` feature.

#[cfg(zkvm = "sp1")]
use crate::sp1::Sha256State as State;
#[cfg(zkvm = "zisk")]
use crate::zisk::Sha256State as State;

const IV: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

const BLOCK_BYTES: usize = 64;
/// The bytes that end the last block: the message's length in bits.
const LENGTH_BYTES: usize = 8;

const ROUND_CONSTANTS: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Compresses one 512-bit block into the state, with ZisK's SHA256F precompile in ZisK guests (the
/// AVM's SHA256COMPRESSION opcode, whose gas is calibrated on that cost).
pub fn sha256_compression(state: &[u32; 8], input: &[u32; 16]) -> [u32; 8] {
    #[cfg(zkvm = "zisk")]
    {
        let mut block = [0u8; BLOCK_BYTES];
        for (chunk, w) in block.chunks_mut(4).zip(input) {
            chunk.copy_from_slice(&w.to_be_bytes());
        }
        let mut st = State::new(state);
        st.compress(&block);
        st.words()
    }
    #[cfg(not(zkvm = "zisk"))]
    sha256_compression_portable(state, input)
}

/// The portable compression.
#[cfg_attr(zkvm = "zisk", allow(dead_code))]
fn sha256_compression_portable(state: &[u32; 8], input: &[u32; 16]) -> [u32; 8] {
    let mut w = [0u32; 64];
    w[..16].copy_from_slice(input);
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (k, wi) in ROUND_CONSTANTS.iter().zip(w.iter()) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let temp1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(*k).wrapping_add(*wi);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    let mut out = *state;
    for (o, v) in out.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *o = o.wrapping_add(v);
    }
    out
}

/// The SHA-256 digest of `message`.
pub fn sha256(message: &[u8]) -> [u8; 32] {
    let mut state = State::new(&IV);
    let (blocks, rest) = message.as_chunks::<BLOCK_BYTES>();
    for block in blocks {
        state.compress(block);
    }
    finish(state, rest, message.len() as u64)
}

/// SHA-256 fed incrementally: [`Sha256::update`] compresses each block as soon as it is complete,
/// straight from the input where it can.
#[derive(Clone)]
pub struct Sha256 {
    state: State,
    /// The bytes of the current block absorbed so far, `block[..filled]`.
    block: [u8; BLOCK_BYTES],
    filled: usize,
    /// The bytes absorbed in all.
    length: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Sha256 {
        Sha256 { state: State::new(&IV), block: [0; BLOCK_BYTES], filled: 0, length: 0 }
    }

    /// Absorbs `data`.
    pub fn update(&mut self, mut data: &[u8]) {
        self.length += data.len() as u64;
        if self.filled > 0 {
            let take = data.len().min(BLOCK_BYTES - self.filled);
            self.block[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
            if self.filled < BLOCK_BYTES {
                return;
            }
            self.state.compress(&self.block);
            self.filled = 0;
        }
        let (blocks, rest) = data.as_chunks::<BLOCK_BYTES>();
        for block in blocks {
            self.state.compress(block);
        }
        self.block[..rest.len()].copy_from_slice(rest);
        self.filled = rest.len();
    }

    /// The digest of the bytes absorbed.
    pub fn finalize(self) -> [u8; 32] {
        finish(self.state, &self.block[..self.filled], self.length)
    }
}

/// The digest of a message of `length` bytes whose whole blocks `state` has compressed, and whose
/// last `rest.len() < 64` bytes are `rest`: pads them with the length and compresses the last
/// block or two.
fn finish(mut state: State, rest: &[u8], length: u64) -> [u8; 32] {
    let mut last = [0u8; BLOCK_BYTES];
    last[..rest.len()].copy_from_slice(rest);
    last[rest.len()] = 0x80;
    if rest.len() + 1 + LENGTH_BYTES > BLOCK_BYTES {
        state.compress(&last);
        last = [0; BLOCK_BYTES];
    }
    let bits = length.wrapping_mul(8);
    last[BLOCK_BYTES - LENGTH_BYTES..].copy_from_slice(&bits.to_be_bytes());
    state.compress(&last);

    let mut digest = [0u8; 32];
    let (out, _) = digest.as_chunks_mut::<4>();
    for (o, word) in out.iter_mut().zip(state.words()) {
        *o = word.to_be_bytes();
    }
    digest
}

/// A SHA-256 state, compressed in software.
#[cfg(not(any(zkvm = "sp1", zkvm = "zisk")))]
#[derive(Clone)]
struct State([u32; 8]);

#[cfg(not(any(zkvm = "sp1", zkvm = "zisk")))]
impl State {
    fn new(iv: &[u32; 8]) -> State {
        State(*iv)
    }

    fn compress(&mut self, block: &[u8; BLOCK_BYTES]) {
        let mut words = [0u32; 16];
        let (chunks, _) = block.as_chunks::<4>();
        for (w, chunk) in words.iter_mut().zip(chunks) {
            *w = u32::from_be_bytes(*chunk);
        }
        self.0 = sha256_compression(&self.0, &words);
    }

    fn words(&self) -> [u32; 8] {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(hex: &str) -> [u8; 32] {
        let mut out = [0u8; 32];
        for (byte, pair) in out.iter_mut().zip(hex.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap();
        }
        out
    }

    /// The test vectors of FIPS 180-2 and of the empty message.
    #[test]
    fn sha256_test_vectors() {
        let cases: [(&[u8], &str); 4] = [
            (b"", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            (b"abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
            (
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
                "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
            ),
            (
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu",
                "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1",
            ),
        ];
        for (message, expected) in cases {
            assert_eq!(sha256(message), digest(expected), "{message:?}");
        }
        assert_eq!(
            sha256(&alloc::vec![b'a'; 1_000_000]),
            digest("cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0")
        );
    }

    /// Messages whose padding fits in their last block or needs one more, against Python's hashlib.
    #[test]
    fn sha256_pads_either_side_of_a_block_boundary() {
        let cases = [
            (55, "e7313d333c272e639f790978283f9eb392e843d0f29b7016828bb1daa4aac70b"),
            (56, "4324d65f3c103567f5589c710bc08f8523f929a9272e3af36fc968e52abc6c27"),
            (63, "81c80242132f230c3bd41b3e63bbcff16107339549214a99614ff26664625055"),
            (64, "39e3d7b6b5d075d37d053ad89b24b41bef4f3c29760c84447cab3f3be1882241"),
            (65, "aacca6ff74fdbb296d165a45cecfa04e5127bc008770fbbdd48006f2d2fae95e"),
            (119, "9ce7368e4daf32341631b492e80359dc9f594b48453cd0dd5bf0b19279cc177e"),
            (120, "7836b787757e95e58b3ca5aec90b1b004e8deba1e50e9675af9cabf1a13a04b5"),
        ];
        for (len, expected) in cases {
            let message: alloc::vec::Vec<u8> = (0..len).map(|i: u32| (i * 7 + 3) as u8).collect();
            assert_eq!(sha256(&message), digest(expected), "length {len}");
        }
    }

    /// Fed in pieces of every size, across and along block boundaries, the hasher gives the
    /// one-shot digest.
    #[test]
    fn the_streaming_hasher_is_the_one_shot_hash() {
        let message: alloc::vec::Vec<u8> = (0..300u32).map(|i| (i * 13 + 5) as u8).collect();
        for len in [0, 1, 55, 56, 63, 64, 65, 128, 300] {
            let message = &message[..len];
            for piece in [1, 3, 31, 63, 64, 65, 200] {
                let mut hasher = Sha256::new();
                for chunk in message.chunks(piece) {
                    hasher.update(chunk);
                }
                assert_eq!(hasher.finalize(), sha256(message), "length {len}, pieces of {piece}");
            }
        }
        let mut hasher = Sha256::default();
        hasher.update(&[]);
        assert_eq!(hasher.finalize(), sha256(b""));
    }

    #[test]
    fn single_block_abc() {
        let mut block = [0u32; 16];
        block[0] = 0x61626380;
        block[15] = 0x18;
        assert_eq!(
            sha256_compression(&IV, &block),
            [
                0xba7816bf, 0x8f01cfea, 0x414140de, 0x5dae2223, 0xb00361a3, 0x96177a9c, 0xb410ff61,
                0xf20015ad
            ]
        );
    }

    #[test]
    fn single_block_empty_message() {
        let mut block = [0u32; 16];
        block[0] = 0x80000000;
        assert_eq!(
            sha256_compression(&IV, &block),
            [
                0xe3b0c442, 0x98fc1c14, 0x9afbf4c8, 0x996fb924, 0x27ae41e4, 0x649b934c, 0xa495991b,
                0x7852b855
            ]
        );
    }
}
