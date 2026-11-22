//! Counts of the verifier's operations, with the `stats` feature (native only); without it the
//! counting functions do nothing.
//!
//! Curve additions and doublings are not counted here: each one takes one advised inverse, so an
//! advisor that counts its requests by modulus counts them, less the field inversions below.

#[cfg(feature = "stats")]
mod counters {
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub static PERMUTATIONS: AtomicU64 = AtomicU64::new(0);
    pub static KECCAK_PERMUTATIONS: AtomicU64 = AtomicU64::new(0);
    pub static SHA256_COMPRESSIONS: AtomicU64 = AtomicU64::new(0);
    pub static G1_MSMS: AtomicU64 = AtomicU64::new(0);
    pub static G1_MSM_TERMS: AtomicU64 = AtomicU64::new(0);
    pub static GRUMPKIN_MSMS: AtomicU64 = AtomicU64::new(0);
    pub static GRUMPKIN_MSM_TERMS: AtomicU64 = AtomicU64::new(0);
    pub static FR_INVERSIONS: AtomicU64 = AtomicU64::new(0);
    pub static FQ_INVERSIONS: AtomicU64 = AtomicU64::new(0);
    pub static PAIRINGS: AtomicU64 = AtomicU64::new(0);

    pub fn add(counter: &AtomicU64, n: u64) {
        counter.fetch_add(n, Relaxed);
    }
}

/// The counts since the last [`take`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub poseidon2_permutations: u64,
    /// Keccak-f permutations of the transcript's Keccak-256 hashes ([`crate::transcript::Oracle`]).
    pub keccak_permutations: u64,
    /// SHA-256 compressions of the transcript's SHA-256 hashes.
    pub sha256_compressions: u64,
    pub g1_msms: u64,
    pub g1_msm_terms: u64,
    pub grumpkin_msms: u64,
    pub grumpkin_msm_terms: u64,
    pub fr_inversions: u64,
    pub fq_inversions: u64,
    /// Pairing checks, each of two pairings.
    pub pairing_checks: u64,
}

/// Returns the counts and resets them. All zeros without the `stats` feature.
pub fn take() -> Stats {
    #[cfg(feature = "stats")]
    {
        use core::sync::atomic::Ordering::Relaxed;
        use counters::*;
        Stats {
            poseidon2_permutations: PERMUTATIONS.swap(0, Relaxed),
            keccak_permutations: KECCAK_PERMUTATIONS.swap(0, Relaxed),
            sha256_compressions: SHA256_COMPRESSIONS.swap(0, Relaxed),
            g1_msms: G1_MSMS.swap(0, Relaxed),
            g1_msm_terms: G1_MSM_TERMS.swap(0, Relaxed),
            grumpkin_msms: GRUMPKIN_MSMS.swap(0, Relaxed),
            grumpkin_msm_terms: GRUMPKIN_MSM_TERMS.swap(0, Relaxed),
            fr_inversions: FR_INVERSIONS.swap(0, Relaxed),
            fq_inversions: FQ_INVERSIONS.swap(0, Relaxed),
            pairing_checks: PAIRINGS.swap(0, Relaxed),
        }
    }
    #[cfg(not(feature = "stats"))]
    Stats::default()
}

/// A Poseidon2 sponge hash of `len` elements: rate 3, so `⌈len / 3⌉` permutations, at least one.
pub(crate) fn hash(len: usize) {
    #[cfg(feature = "stats")]
    counters::add(&counters::PERMUTATIONS, len.div_ceil(3).max(1) as u64);
    let _ = len;
}

/// A Keccak-256 hash of `len` 32-byte elements: rate 136 bytes, padding included.
pub(crate) fn keccak(len: usize) {
    #[cfg(feature = "stats")]
    counters::add(&counters::KECCAK_PERMUTATIONS, (32 * len / 136 + 1) as u64);
    let _ = len;
}

/// A SHA-256 hash of `len` 32-byte elements: 64-byte blocks, with at least 9 bytes of padding.
pub(crate) fn sha256(len: usize) {
    #[cfg(feature = "stats")]
    counters::add(&counters::SHA256_COMPRESSIONS, (32 * len + 9).div_ceil(64) as u64);
    let _ = len;
}

/// Counts an MSM of `terms` terms.
pub fn msm<P: 'static>(terms: usize) {
    #[cfg(feature = "stats")]
    {
        use counters::*;
        let g1 = core::any::TypeId::of::<P>() == core::any::TypeId::of::<avm_sim_crypto::G1>();
        let (msms, total) =
            if g1 { (&G1_MSMS, &G1_MSM_TERMS) } else { (&GRUMPKIN_MSMS, &GRUMPKIN_MSM_TERMS) };
        add(msms, 1);
        add(total, terms as u64);
    }
    let _ = terms;
}

pub(crate) fn inversion<F: 'static>() {
    #[cfg(feature = "stats")]
    {
        use counters::*;
        let fr = core::any::TypeId::of::<F>() == core::any::TypeId::of::<avm_sim_crypto::Fr>();
        add(if fr { &FR_INVERSIONS } else { &FQ_INVERSIONS }, 1);
    }
}

pub(crate) fn pairing() {
    #[cfg(feature = "stats")]
    counters::add(&counters::PAIRINGS, 1);
}
