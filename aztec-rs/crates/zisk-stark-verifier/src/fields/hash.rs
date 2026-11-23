use crate::fields::PrimeField64;

/// Generic Poseidon-family hash trait. The state width is encoded in the
/// associated `State` type (= `[F; WIDTH]`), so callers don't have to repeat
/// the width as a separate const generic.
pub trait Hash<F: PrimeField64> {
    const WIDTH: usize;
    const RATE: usize;
    const CAPACITY: usize;
    type State: Default + Copy + AsRef<[F]> + AsMut<[F]>;

    /// Hash the state in-place. `state.as_ref().len()` is `WIDTH` by construction.
    fn hash(state: &mut Self::State);

    /// Digest a variable-length run of field elements: the LEAF hash of a Merkle tree.
    ///
    /// Separated from `hash` because the two are not the same operation for every family. A sponge
    /// absorbs `RATE` elements at a time and carries the capacity between permutations, which is
    /// what the default below does. A compression function like BLAKE3 has no rate to absorb at --
    /// it takes a whole block per call and carries a chaining value in its own state -- so it
    /// overrides this with the primitive its prover actually used. Getting this wrong does not fail
    /// loudly: the verifier simply computes a different leaf digest and every proof is rejected.
    fn linear_hash(input: &[F]) -> [F; 4]
    where
        Self: Sized,
    {
        let state = crate::fields::merkle::linear_hash_seq::<F, Self>(input);
        let s = state.as_ref();
        [s[0], s[1], s[2], s[3]]
    }
}

// ── BLAKE3 ───────────────────────────────────────────────────────────────────

/// BLAKE3 as this tree's hash, at the one width the Merkle geometry needs.
///
/// Eight field elements is a 64-byte BLAKE3 block, and at arity 2 a Merkle node is exactly two
/// four-element digests -- so `WIDTH = 8` is not a chosen sponge width but the block itself.
///
/// The C++ prover hands both jobs to ONE primitive: `Blake3Goldilocks::linearHash` is
/// `blake3core::hash_le64(input, size)` and `permuteTrunc` is the same call with `size = 8`. So the
/// node hash here is the leaf hash of eight elements, and `blake3_node_and_leaf_agree_at_width_8`
/// pins that identity rather than trusting it.
///
/// `RATE` and `CAPACITY` are carried for the trait's sake and are not used: `linear_hash` is
/// overridden, so nothing here ever runs the sponge absorb loop those two drive.
#[derive(Clone, Copy, Debug, Default)]
pub struct Blake3_8;

/// BLAKE3-256 of `input` as canonical little-endian u64 words, first four words of the digest.
/// Mirrors `blake3core::hash_le64` + `pack4`, canonicalisation included.
fn blake3_hash_le64<F: PrimeField64>(input: &[F]) -> [F; 4] {
    #[cfg(all(target_os = "zkvm", target_vendor = "zisk"))]
    let digest = if input.len() == 8 {
        crate::fields::blake3_core::hash_le64_block(&core::array::from_fn(|i| {
            input[i].as_canonical_u64()
        }))
    } else {
        crate::fields::blake3_core::hash_le64_words(input.len(), |i| input[i].as_canonical_u64())
    };
    #[cfg(not(all(target_os = "zkvm", target_vendor = "zisk")))]
    let digest = {
        // Whole chunks per `update`: the crate's per-call overhead dominates 8-byte updates.
        let mut h = ::blake3::Hasher::new();
        let mut buf = [0u8; 1024];
        for part in input.chunks(128) {
            for (i, x) in part.iter().enumerate() {
                buf[8 * i..8 * i + 8].copy_from_slice(&x.as_canonical_u64().to_le_bytes());
            }
            h.update(&buf[..8 * part.len()]);
        }
        let out = h.finalize();
        let b = out.as_bytes();
        core::array::from_fn::<u64, 4, _>(|i| {
            u64::from_le_bytes(b[8 * i..8 * i + 8].try_into().unwrap())
        })
    };
    digest.map(|w| F::from_u64(crate::fields::blake3_transcript::canon(w)))
}

impl<F: PrimeField64> Hash<F> for Blake3_8 {
    const WIDTH: usize = 8;
    const RATE: usize = 4;
    const CAPACITY: usize = 4;
    type State = [F; 8];

    /// The node compression: eight elements in, the digest in cells 0..4. Cells 4..8 are cleared
    /// rather than left stale, because `calculate_root_from_proof` reuses the state across levels
    /// and a caller reading past the digest should see zeros, not the previous level's children.
    fn hash(state: &mut [F; 8]) {
        let dig = blake3_hash_le64::<F>(&state[..]);
        for j in 0..4 {
            state[j] = dig[j];
            state[4 + j] = F::ZERO;
        }
    }

    fn linear_hash(input: &[F]) -> [F; 4] {
        blake3_hash_le64::<F>(input)
    }
}
