//! The Keccak-f[1600] permutation: the zkVM's precompile in SP1 and ZisK guests built with the
//! `sp1` or `zisk` feature, software everywhere else. Keccak-256 on top of it.

const ROUND_CONSTANTS: [u64; 24] = [
    0x0000000000000001,
    0x0000000000008082,
    0x800000000000808a,
    0x8000000080008000,
    0x000000000000808b,
    0x0000000080000001,
    0x8000000080008081,
    0x8000000000008009,
    0x000000000000008a,
    0x0000000000000088,
    0x0000000080008009,
    0x000000008000000a,
    0x000000008000808b,
    0x800000000000008b,
    0x8000000000008089,
    0x8000000000008003,
    0x8000000000008002,
    0x8000000000000080,
    0x000000000000800a,
    0x800000008000000a,
    0x8000000080008081,
    0x8000000000008080,
    0x0000000080000001,
    0x8000000080008008,
];

/// Rotation offsets of the rho step, in the lane order visited by the pi step.
const RHO: [u32; 24] =
    [1, 3, 6, 10, 15, 21, 28, 36, 45, 55, 2, 14, 27, 41, 56, 8, 25, 43, 62, 18, 39, 61, 20, 44];

/// Lane visited at each step of the combined rho and pi steps.
const PI: [usize; 24] =
    [10, 7, 11, 17, 18, 3, 5, 16, 8, 21, 24, 4, 15, 23, 19, 13, 12, 2, 20, 14, 22, 9, 6, 1];

/// Applies Keccak-f[1600] in place. Lane `(x, y)` is `state[x + 5 * y]`.
pub fn keccakf1600(state: &mut [u64; 25]) {
    #[cfg(zkvm = "sp1")]
    crate::sp1::keccakf1600(state);
    #[cfg(zkvm = "zisk")]
    crate::zisk::keccakf1600(state);
    #[cfg(not(any(zkvm = "sp1", zkvm = "zisk")))]
    keccakf1600_software(state);
}

#[cfg_attr(any(zkvm = "sp1", zkvm = "zisk"), allow(dead_code))]
fn keccakf1600_software(state: &mut [u64; 25]) {
    for rc in ROUND_CONSTANTS {
        // theta
        let mut c = [0u64; 5];
        for (x, cx) in c.iter_mut().enumerate() {
            *cx = state[x] ^ state[x + 5] ^ state[x + 10] ^ state[x + 15] ^ state[x + 20];
        }
        for x in 0..5 {
            let d = c[(x + 4) % 5] ^ c[(x + 1) % 5].rotate_left(1);
            for y in 0..5 {
                state[x + 5 * y] ^= d;
            }
        }

        // rho and pi
        let mut carried = state[1];
        for (&lane, &rotation) in PI.iter().zip(RHO.iter()) {
            let next = state[lane];
            state[lane] = carried.rotate_left(rotation);
            carried = next;
        }

        // chi
        for y in 0..5 {
            let row = [
                state[5 * y],
                state[5 * y + 1],
                state[5 * y + 2],
                state[5 * y + 3],
                state[5 * y + 4],
            ];
            for x in 0..5 {
                state[5 * y + x] = row[x] ^ (!row[(x + 1) % 5] & row[(x + 2) % 5]);
            }
        }

        // iota
        state[0] ^= rc;
    }
}

/// Keccak-256's rate in bytes.
const RATE: usize = 136;

/// Keccak-256 as Ethereum defines it (Keccak's original padding, not SHA-3's), fed incrementally:
/// [`Keccak256Blocks`] in SP1 guests, which have no unaligned loads but a `memcpy` that copies
/// whole words, and [`Keccak256Lanes`] everywhere else, ZisK guests among them, whose loads may be
/// unaligned and whose `memcpy` (without DMA) copies a byte at a time.
#[cfg(zkvm = "sp1")]
pub type Keccak256 = Keccak256Blocks;
#[cfg(not(zkvm = "sp1"))]
pub type Keccak256 = Keccak256Lanes;

/// Keccak-256 that XORs its input into the state's lanes as it comes, eight bytes at a time where
/// it can.
#[derive(Clone)]
pub struct Keccak256Lanes {
    state: [u64; 25],
    /// Bytes of the current block absorbed so far.
    filled: usize,
}

impl Default for Keccak256Lanes {
    fn default() -> Self {
        Self::new()
    }
}

impl Keccak256Lanes {
    pub fn new() -> Keccak256Lanes {
        Keccak256Lanes { state: [0; 25], filled: 0 }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        while self.filled % 8 != 0 {
            let Some((byte, rest)) = data.split_first() else { return };
            self.absorb_byte(*byte);
            data = rest;
        }
        let (mut lanes, rest) = data.as_chunks::<8>();
        while !lanes.is_empty() {
            if self.filled == 0 {
                // Whole blocks, each XORed in as a run of fixed length, which the compiler unrolls.
                let (blocks, tail) = lanes.as_chunks::<{ RATE / 8 }>();
                for block in blocks {
                    for (s, lane) in self.state.iter_mut().zip(block) {
                        *s ^= u64::from_le_bytes(*lane);
                    }
                    keccakf1600(&mut self.state);
                }
                lanes = tail;
                if lanes.is_empty() {
                    break;
                }
            }
            // The lanes up to the end of the block, XORed in one run.
            let start = self.filled / 8;
            let (now, later) = lanes.split_at((RATE / 8 - start).min(lanes.len()));
            for (s, lane) in self.state[start..].iter_mut().zip(now) {
                *s ^= u64::from_le_bytes(*lane);
            }
            self.filled += 8 * now.len();
            lanes = later;
            if self.filled == RATE {
                keccakf1600(&mut self.state);
                self.filled = 0;
            }
        }
        for byte in rest {
            self.absorb_byte(*byte);
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        self.state[self.filled / 8] ^= 0x01 << (8 * (self.filled % 8));
        self.state[RATE / 8 - 1] ^= 0x80 << 56;
        keccakf1600(&mut self.state);
        squeeze(&self.state)
    }

    fn absorb_byte(&mut self, byte: u8) {
        self.state[self.filled / 8] ^= u64::from(byte) << (8 * (self.filled % 8));
        self.filled += 1;
        if self.filled == RATE {
            keccakf1600(&mut self.state);
            self.filled = 0;
        }
    }
}

/// Keccak-256 that copies its input into a block buffer, whose lanes it XORs into the state once
/// the block is full: the buffer's lanes are aligned, wherever the input's bytes are.
#[derive(Clone)]
pub struct Keccak256Blocks {
    state: [u64; 25],
    block: [u8; RATE],
    filled: usize,
}

impl Default for Keccak256Blocks {
    fn default() -> Self {
        Self::new()
    }
}

impl Keccak256Blocks {
    pub fn new() -> Keccak256Blocks {
        Keccak256Blocks { state: [0; 25], block: [0; RATE], filled: 0 }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            let n = data.len().min(RATE - self.filled);
            self.block[self.filled..self.filled + n].copy_from_slice(&data[..n]);
            self.filled += n;
            data = &data[n..];
            if self.filled == RATE {
                self.absorb_block();
            }
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        self.block[self.filled..].fill(0);
        self.block[self.filled] ^= 0x01;
        self.block[RATE - 1] ^= 0x80;
        self.absorb_block();
        squeeze(&self.state)
    }

    fn absorb_block(&mut self) {
        let (lanes, _) = self.block.as_chunks::<8>();
        for (state, lane) in self.state.iter_mut().zip(lanes) {
            *state ^= u64::from_le_bytes(*lane);
        }
        keccakf1600(&mut self.state);
        self.filled = 0;
    }
}

/// The digest: the first four lanes, little-endian.
fn squeeze(state: &[u64; 25]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let (words, _) = out.as_chunks_mut::<8>();
    for (word, lane) in words.iter_mut().zip(state) {
        *word = lane.to_le_bytes();
    }
    out
}

/// Keccak-256 of `data`.
pub fn keccak256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Keccak256::new();
    hasher.update(data);
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(digest: [u8; 32]) -> alloc::string::String {
        digest.iter().map(|b| alloc::format!("{b:02x}")).collect()
    }

    /// Digests from Foundry's `cast keccak`; 135 and 136 bytes straddle the padding's block
    /// boundary, 300 bytes take three blocks.
    fn digests(data: &[u8]) -> [[u8; 32]; 2] {
        let mut lanes = Keccak256Lanes::new();
        lanes.update(data);
        let mut blocks = Keccak256Blocks::new();
        blocks.update(data);
        [lanes.finalize(), blocks.finalize()]
    }

    #[test]
    fn keccak256_known_digests() {
        let cases: [(&[u8], &str); 5] = [
            (b"", "c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470"),
            (b"abc", "4e03657aea45a94fc7d47ba826c8d667c0d1e6e33a64a036ec44f58fa12d6c45"),
            (&[b'z'; 135], "796f5184228df590c13bfb8992d2c10b6562903362103899249736357eb573fd"),
            (&[b'y'; 136], "299eb9c75467c19fbc1653d67b1f49ff3bb50fc9c1c9ce98c205e5ac6a05b9c8"),
            (&[b'x'; 300], "956875d0d3af4718863b89e475911881cebd1cd08cfe3c2fcd0890d29def1e37"),
        ];
        for (data, digest) in cases {
            assert_eq!(hex(keccak256(data)), digest);
            for d in digests(data) {
                assert_eq!(hex(d), digest);
            }
        }
    }

    #[test]
    fn keccak256_in_pieces_matches_one_update() {
        let data = [0x5au8; 300];
        let mut lanes = Keccak256Lanes::new();
        let mut blocks = Keccak256Blocks::new();
        for piece in data.chunks(7) {
            lanes.update(piece);
            blocks.update(piece);
        }
        assert_eq!(lanes.finalize(), keccak256(&data));
        assert_eq!(blocks.finalize(), keccak256(&data));
    }

    #[test]
    fn whole_blocks_after_a_partial_one() {
        let data: alloc::vec::Vec<u8> = (0..2000u32).map(|i| (i * 7 + 3) as u8).collect();
        for pieces in [&[32, 1000, 64, 3, 136, 765][..], &[136, 1864], &[5, 131, 1864], &[2000]] {
            let mut lanes = Keccak256Lanes::new();
            let mut blocks = Keccak256Blocks::new();
            let mut rest = &data[..];
            for n in pieces {
                let (piece, after) = rest.split_at(*n);
                lanes.update(piece);
                blocks.update(piece);
                rest = after;
            }
            assert_eq!(lanes.finalize(), blocks.finalize(), "{pieces:?}");
        }
    }

    const ZERO_STATE_OUTPUT: [u64; 25] = [
        0xF1258F7940E1DDE7,
        0x84D5CCF933C0478A,
        0xD598261EA65AA9EE,
        0xBD1547306F80494D,
        0x8B284E056253D057,
        0xFF97A42D7F8E6FD4,
        0x90FEE5A0A44647C4,
        0x8C5BDA0CD6192E76,
        0xAD30A6F71B19059C,
        0x30935AB7D08FFC64,
        0xEB5AA93F2317D635,
        0xA9A6E6260D712103,
        0x81A57C16DBCF555F,
        0x43B831CD0347C826,
        0x01F22F1A11A5569F,
        0x05E5635A21D9AE61,
        0x64BEFEF28CC970F2,
        0x613670957BC46611,
        0xB87C5A554FD00ECB,
        0x8C3EE88A1CCF32C8,
        0x940C7922AE3A2614,
        0x1841F924A2C509E4,
        0x16F53526E70465C2,
        0x75F644E97F30A13B,
        0xEAF1FF7B5CECA249,
    ];

    #[test]
    fn official_vector_zero_state() {
        let mut state = [0u64; 25];
        keccakf1600(&mut state);
        assert_eq!(state, ZERO_STATE_OUTPUT);
    }

    #[test]
    fn official_vector_second_application() {
        let mut state = ZERO_STATE_OUTPUT;
        keccakf1600(&mut state);
        assert_eq!(
            state,
            [
                0x2D5C954DF96ECB3C,
                0x6A332CD07057B56D,
                0x093D8D1270D76B6C,
                0x8A20D9B25569D094,
                0x4F9C4F99E5E7F156,
                0xF957B9A2DA65FB38,
                0x85773DAE1275AF0D,
                0xFAF4F247C3D810F7,
                0x1F1B9EE6F79A8759,
                0xE4FECC0FEE98B425,
                0x68CE61B6B9CE68A1,
                0xDEEA66C4BA8F974F,
                0x33C43D836EAFB1F5,
                0xE00654042719DBD9,
                0x7CF8A9F009831265,
                0xFD5449A6BF174743,
                0x97DDAD33D8994B40,
                0x48EAD5FC5D0BE774,
                0xE3B8C8EE55B7B03C,
                0x91A0226E649E42E9,
                0x900E3129E7BADD7B,
                0x202A9EC5FAA3CCE8,
                0x5B3402464E1C3DB6,
                0x609F4E62A44C1059,
                0x20D06CD26A8FBF5C,
            ]
        );
    }
}
