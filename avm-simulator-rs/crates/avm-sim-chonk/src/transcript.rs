//! The Fiat–Shamir transcript (bb `BaseTranscript<FrCodec, Poseidon2>`): a running duplex where
//! `c_{i+1} = H(c_i || round_data)`, over the BN254 scalar field with Poseidon2.
//!
//! From bb-ref `src/base/transcript.rs`, verifier side only. It reads the proof segment in place;
//! a read past its end is an error. Labels are not hashed: they are kept at the call sites to
//! match bb's and bb-ref's code, and printed with the `trace` feature.

use alloc::vec::Vec;

use avm_sim_crypto::Fr;
use avm_sim_crypto::poseidon2;

use crate::VerifyError;
use crate::codec::{FromChallenge, Transcriptable, split_challenge};
use crate::field::FieldLike;

pub struct Transcript<'a> {
    proof: &'a [Fr],
    num_read: usize,
    /// The previous challenge, if any, followed by the elements of the current round.
    round_data: Vec<Fr>,
}

impl Default for Transcript<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> Transcript<'a> {
    pub fn new() -> Self {
        Self { proof: &[], num_read: 0, round_data: Vec::new() }
    }

    pub fn from_proof(proof: &'a [Fr]) -> Self {
        let mut t = Self::new();
        t.proof = proof;
        t
    }

    /// The next proof segment of a shared transcript; the previous one must be fully read.
    pub fn load_proof(&mut self, proof: &'a [Fr]) -> Result<(), VerifyError> {
        self.enforce_proof_fully_consumed()?;
        self.proof = proof;
        self.num_read = 0;
        Ok(())
    }

    /// bb `enforce_proof_fully_consumed`: elements the verifier never read are not bound by
    /// Fiat–Shamir, so a proof with trailing data is rejected.
    pub fn enforce_proof_fully_consumed(&self) -> Result<(), VerifyError> {
        if self.num_read == self.proof.len() {
            Ok(())
        } else {
            Err(VerifyError::Malformed("proof segment has trailing data"))
        }
    }

    fn next_challenge_hash(&mut self) -> Fr {
        let c = poseidon2::hash(&self.round_data);
        crate::stats::hash(self.round_data.len());
        #[cfg(feature = "trace")]
        std::eprintln!("CHAL {c}");
        self.round_data.clear();
        self.round_data.push(c);
        c
    }

    /// Reads the next element from the proof and adds it to the hash buffer.
    pub fn receive<T: Transcriptable>(&mut self, label: &str) -> Result<T, VerifyError> {
        let fields = self.receive_fields(label, T::NUM_FIELDS)?;
        T::from_fields(fields)
    }

    /// Reads `count` consecutive elements sent as one object.
    pub fn receive_vec<T: Transcriptable>(
        &mut self,
        label: &str,
        count: usize,
    ) -> Result<Vec<T>, VerifyError> {
        let fields = self.receive_fields(label, count * T::NUM_FIELDS)?;
        fields.chunks_exact(T::NUM_FIELDS).map(T::from_fields).collect()
    }

    fn receive_fields(&mut self, label: &str, n: usize) -> Result<&'a [Fr], VerifyError> {
        let proof = self.proof;
        let fields = proof
            .get(self.num_read..self.num_read + n)
            .ok_or(VerifyError::Malformed("proof segment too short"))?;
        #[cfg(feature = "trace")]
        std::eprintln!("READ {} {n} {label}", self.num_read);
        let _ = label;
        self.num_read += n;
        self.round_data.extend_from_slice(fields);
        Ok(fields)
    }

    /// Adds to the hash buffer without reading from the proof (the VK hash).
    pub fn add_to_hash_buffer<T: Transcriptable>(&mut self, _label: &str, element: &T) {
        element.to_fields(&mut self.round_data);
    }

    /// One full-width challenge per label, each its own hash.
    pub fn challenges<C: FromChallenge>(&mut self, labels: &[&str]) -> Vec<C> {
        labels.iter().map(|_| C::full(self.next_challenge_hash())).collect()
    }

    pub fn challenge<C: FromChallenge>(&mut self, _label: &str) -> C {
        C::full(self.next_challenge_hash())
    }

    /// One challenge δ, then `[δ, δ², δ⁴, ...]` (n entries) by repeated squaring.
    pub fn dyadic_powers<C: FromChallenge + FieldLike>(&mut self, label: &str, n: usize) -> Vec<C> {
        let mut pows = Vec::with_capacity(n);
        pows.push(self.challenge::<C>(label));
        for i in 1..n {
            let next = pows[i - 1].sqr();
            pows.push(next);
        }
        pows
    }

    /// Short (127-bit) challenges: each hash output is split into two halves, giving two
    /// challenges.
    pub fn short_challenges<C: FromChallenge>(&mut self, labels: &[&str]) -> Vec<C> {
        let n = labels.len();
        let mut out = Vec::with_capacity(n);
        for _ in 0..n / 2 {
            let [lo, hi] = split_challenge(&self.next_challenge_hash());
            out.push(C::short(lo));
            out.push(C::short(hi));
        }
        if n % 2 == 1 {
            let [lo, _] = split_challenge(&self.next_challenge_hash());
            out.push(C::short(lo));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenges_chain_across_rounds() {
        let proof = [Fr::from_u64(1), Fr::from_u64(5), Fr::from_u64(2), Fr::from_u64(5)];
        let run = |proof: &[Fr]| {
            let mut t = Transcript::from_proof(proof);
            let _: Fr = t.receive("a").unwrap_or_default();
            let _: Fr = t.challenge("c1");
            let _: Fr = t.receive("b").unwrap_or_default();
            t.challenge::<Fr>("c2")
        };
        assert_ne!(run(&proof[..2]), run(&proof[2..]));
    }

    #[test]
    fn the_first_challenge_hashes_the_round_alone() {
        let proof = [Fr::from_u64(7), Fr::from_u64(8)];
        let mut t = Transcript::from_proof(&proof);
        let _: Vec<Fr> = t.receive_vec("a", 2).unwrap_or_default();
        let c: Fr = t.challenge("c");
        assert_eq!(c, poseidon2::hash(&[Fr::from_u64(7), Fr::from_u64(8)]));
        let d: Fr = t.challenge("d");
        assert_eq!(d, poseidon2::hash(&[c]));
    }

    #[test]
    fn short_reads_and_trailing_data_are_errors() {
        let proof = [Fr::ONE];
        let mut t = Transcript::from_proof(&proof);
        assert!(t.receive_vec::<Fr>("a", 2).is_err());
        assert!(t.enforce_proof_fully_consumed().is_err());
        assert_eq!(t.receive::<Fr>("a"), Ok(Fr::ONE));
        assert!(t.enforce_proof_fully_consumed().is_ok());
    }
}
