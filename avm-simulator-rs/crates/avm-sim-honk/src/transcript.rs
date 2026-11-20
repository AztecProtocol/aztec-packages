//! The Fiat–Shamir transcript (bb `BaseTranscript<U256Codec, Keccak>`): `c_{i+1} = H(c_i || round)`,
//! where `H` is Keccak-256 of the words' big-endian bytes reduced modulo `r`, and the first
//! challenge hashes its round alone.
//!
//! The current round is absorbed as it is read, so the hasher holds it instead of a buffer. Labels
//! are not hashed: they are kept at the call sites to match bb's, and printed with the `trace`
//! feature.

use alloc::vec::Vec;

use avm_sim_crypto::{Fr, G1, Keccak256};

use crate::VerifyError;
use crate::codec::{Word, fr, fr_from_hash, g1, g1_words};

pub struct Transcript<'a> {
    segment: &'a [Word],
    num_read: usize,
    hasher: Keccak256,
    /// Bytes absorbed since the last challenge, for the permutation count.
    absorbed: usize,
}

impl Default for Transcript<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'a> Transcript<'a> {
    pub fn new() -> Self {
        Self { segment: &[], num_read: 0, hasher: Keccak256::new(), absorbed: 0 }
    }

    /// The next segment of the proof; the previous one must be fully read.
    pub fn load(&mut self, segment: &'a [Word]) -> Result<(), VerifyError> {
        self.enforce_fully_consumed()?;
        self.segment = segment;
        self.num_read = 0;
        Ok(())
    }

    /// bb `enforce_proof_fully_consumed`: words the verifier never read are not bound by
    /// Fiat–Shamir, so a proof with trailing data is rejected.
    pub fn enforce_fully_consumed(&self) -> Result<(), VerifyError> {
        if self.num_read == self.segment.len() {
            Ok(())
        } else {
            Err(VerifyError::Malformed("proof segment has trailing data"))
        }
    }

    fn absorb(&mut self, word: &Word) {
        self.hasher.update(word);
        self.absorbed += 32;
    }

    fn read(&mut self, label: &str, n: usize) -> Result<&'a [Word], VerifyError> {
        let segment = self.segment;
        let words = segment
            .get(self.num_read..self.num_read + n)
            .ok_or(VerifyError::Malformed("proof segment too short"))?;
        #[cfg(feature = "trace")]
        std::eprintln!("READ {} {n} {label}", self.num_read);
        let _ = label;
        self.num_read += n;
        self.hasher.update(words.as_flattened());
        self.absorbed += 32 * n;
        Ok(words)
    }

    pub fn receive_fr(&mut self, label: &str) -> Result<Fr, VerifyError> {
        fr(&self.read(label, 1)?[0])
    }

    /// `n` scalars sent as one object.
    pub fn receive_frs(&mut self, label: &str, n: usize) -> Result<Vec<Fr>, VerifyError> {
        let mut out = Vec::with_capacity(n);
        self.receive_frs_into(label, n, &mut out)?;
        Ok(out)
    }

    /// [`Transcript::receive_frs`], appended to `out`.
    pub fn receive_frs_into(
        &mut self,
        label: &str,
        n: usize,
        out: &mut Vec<Fr>,
    ) -> Result<(), VerifyError> {
        let words = self.read(label, n)?;
        out.reserve(words.len());
        for word in words {
            out.push(fr(word)?);
        }
        Ok(())
    }

    pub fn receive_g1(&mut self, label: &str) -> Result<G1, VerifyError> {
        let w = self.read(label, 2)?;
        g1(&w[0], &w[1])
    }

    /// Adds to the hash buffer without reading from the proof (the VK hash).
    pub fn add_fr(&mut self, _label: &str, element: &Fr) {
        self.absorb(&element.to_be_bytes());
    }

    pub fn add_g1(&mut self, _label: &str, element: &G1) {
        for w in g1_words(element) {
            self.absorb(&w);
        }
    }

    fn next_challenge_hash(&mut self) -> Fr {
        let hasher = core::mem::take(&mut self.hasher);
        crate::stats::keccak(self.absorbed);
        let c = fr_from_hash(&hasher.finalize());
        #[cfg(feature = "trace")]
        std::eprintln!("CHAL {c}");
        self.absorbed = 0;
        self.absorb(&c.to_be_bytes());
        c
    }

    /// One full-width challenge.
    pub fn challenge(&mut self, _label: &str) -> Fr {
        self.next_challenge_hash()
    }

    /// One full-width challenge per label, each its own hash.
    pub fn challenges<const N: usize>(&mut self, _labels: [&str; N]) -> [Fr; N] {
        core::array::from_fn(|_| self.next_challenge_hash())
    }

    /// One challenge `δ`, then `[δ, δ², δ⁴, ...]` (`n` entries) by repeated squaring (bb
    /// `get_dyadic_powers_of_challenge`).
    pub fn dyadic_powers(&mut self, label: &str, n: usize) -> Vec<Fr> {
        let mut powers = Vec::with_capacity(n);
        let mut power = self.challenge(label);
        for _ in 0..n {
            powers.push(power);
            power = power.square();
        }
        powers
    }

    /// `n` short challenges: each hash is split into its low 127 bits and the 127 above them, for
    /// two challenges (bb `get_short_challenges`).
    pub fn short_challenges(&mut self, _label: &str, n: usize) -> Vec<Fr> {
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            let [low, high] = avm_sim_chonk::codec::split_challenge(&self.next_challenge_hash());
            out.push(low);
            if out.len() < n {
                out.push(high);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use avm_sim_crypto::keccak256;

    fn word(v: u64) -> Word {
        Fr::from_u64(v).to_be_bytes()
    }

    #[test]
    fn challenges_chain_through_the_previous_one() {
        let proof = [word(7), word(8)];
        let mut t = Transcript::new();
        t.load(&proof).unwrap_or_default();
        let _ = t.receive_frs("a", 2);
        let c = t.challenge("c");
        assert_eq!(c, fr_from_hash(&keccak256(&[word(7), word(8)].concat())));
        let d = t.challenge("d");
        assert_eq!(d, fr_from_hash(&keccak256(&c.to_be_bytes())));
        t.add_fr("e", &Fr::ONE);
        let e = t.challenge("e");
        assert_eq!(e, fr_from_hash(&keccak256(&[d.to_be_bytes(), word(1)].concat())));
    }

    #[test]
    fn short_reads_and_trailing_data_are_errors() {
        let proof = [word(1)];
        let mut t = Transcript::new();
        assert!(t.load(&proof).is_ok());
        assert!(t.receive_frs("a", 2).is_err());
        assert!(t.load(&proof).is_err());
        assert_eq!(t.receive_fr("a"), Ok(Fr::ONE));
        assert!(t.enforce_fully_consumed().is_ok());
    }
}
