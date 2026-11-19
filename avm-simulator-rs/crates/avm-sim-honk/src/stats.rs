//! Counts of the verifier's operations, with the `stats` feature (native only); without it the
//! counting does nothing. The MSMs, inversions and pairing checks are counted by `avm-sim-chonk`,
//! whose field and group code this crate uses; Keccak-f permutations are counted here.

#[cfg(feature = "stats")]
static PERMUTATIONS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// The counts since the last [`take`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub keccak_permutations: u64,
    pub g1_msms: u64,
    pub g1_msm_terms: u64,
    pub fr_inversions: u64,
    pub fq_inversions: u64,
    /// Pairing checks, each of two pairings.
    pub pairing_checks: u64,
}

/// Returns the counts and resets them, `avm-sim-chonk`'s included. All zeros without the `stats`
/// feature.
pub fn take() -> Stats {
    let chonk = avm_sim_chonk::stats::take();
    #[cfg(feature = "stats")]
    let keccak_permutations = PERMUTATIONS.swap(0, core::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "stats"))]
    let keccak_permutations = 0;
    Stats {
        keccak_permutations,
        g1_msms: chonk.g1_msms,
        g1_msm_terms: chonk.g1_msm_terms,
        fr_inversions: chonk.fr_inversions,
        fq_inversions: chonk.fq_inversions,
        pairing_checks: chonk.pairing_checks,
    }
}

/// A Keccak-256 hash of `bytes` bytes: rate 136, so `⌊bytes / 136⌋ + 1` permutations.
pub(crate) fn keccak(bytes: usize) {
    #[cfg(feature = "stats")]
    PERMUTATIONS.fetch_add((bytes / 136 + 1) as u64, core::sync::atomic::Ordering::Relaxed);
    let _ = bytes;
}
