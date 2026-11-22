use alloc::vec::Vec;

use crate::fields::PrimeField64;

/// What a verifier needs of a transcript, so `stark_verify` can be generic over the CONSTRUCTION
/// and not over a hash it then wraps in a sponge.
///
/// The distinction is load-bearing: `Transcript<F, H>` is a rate-4 sponge, while BLAKE3's transcript
/// absorbs eight words per compression with the state in the chaining value. Parameterising the
/// verifier by `Blake3_8` and building a sponge from it produces different challenges from the
/// prover's -- see the test in `blake3_transcript.rs`.
pub trait TranscriptLike<F: PrimeField64> {
    fn new_transcript() -> Self;
    fn put(&mut self, inputs: &[F]);
    fn get_field(&mut self, value: &mut [F]);
    fn get_state(&mut self) -> Vec<F>;
    fn get_permutations(&mut self, n: u64, n_bits: u64) -> Vec<u64>;
}
