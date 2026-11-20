//! The checkpoints' blobs, and their opening on L1 with one call of the point-evaluation
//! precompile.
//!
//! **The data.** A checkpoint's blob data is an array of BN254 fields: its blocks' fields, then an
//! end marker that holds the array's length. Field `i` is slot `i mod 4096` of blob `i / 4096`, and
//! the slots after the data are zero. Keccak-256 (`K`) hashes the data in a chain, from `h_0` = 32
//! zero bytes:
//!
//! ```text
//! h_b = K(BLOCK || h_{b-1} || block b's fields)        F = K(CHECKPOINT || h_B || end marker)
//! ```
//!
//! **The opening.** With the checkpoint's `n` blob commitments `C_l` and a KZG proof `Q`, both
//! hints, and the previous checkpoint's `alpha` (zero before the first):
//!
//! ```text
//! z     = K31(Z || F || C_0 .. C_{n-1})           y_l = p_l(z), from the data
//! gamma = K31(GAMMA || z || y_0 .. y_{n-1})
//! alpha = K31(ALPHA || previous alpha || gamma || Q)
//! D    += alpha (Σ_l gamma^l C_l - (Σ_l gamma^l y_l) G + z Q)
//! E    += alpha Q
//! ```
//!
//! `K31` is the first 31 bytes of `K`, a big-endian integer below `2^248`; a point is hashed in its
//! 48-byte compressed form, a scalar as 32 big-endian bytes, and each hash starts with its tag.
//! `p_l` is the polynomial that interpolates blob `l`'s fields over the roots of unity.
//!
//! L1's point-evaluation precompile on `(D, 0, 0, E)` checks `e(D, [1]_2) = e(E, [s]_2)`: with
//! `Q` the combined KZG proof `Σ_l gamma^l π_l` of the checkpoint's blobs at `z`, each
//! checkpoint's term of `D - s E` is zero, and a checkpoint whose blobs differ from its data gives a
//! term that is not. The commitments are bound to the blobs L1 saw through the checkpoint header
//! hash, whose `blobs_hash` is computed from them ([`blobs_hash`]).

use alloc::vec::Vec;

use avm_sim_core::constants::generated::{
    BLOBS_PER_CHECKPOINT, CHECKPOINT_END_PREFIX, FIELDS_PER_BLOB,
};
use avm_sim_crypto::advice::Advisor;
use avm_sim_crypto::bls12_381::blob::BlobPoint;
use avm_sim_crypto::bls12_381::{G1, Scalar};
use avm_sim_crypto::msm::msm_unmerged;
use avm_sim_crypto::{Fr, Keccak256, sha256};

use crate::EpochError;

/// The domain tags of the hashes.
pub mod tag {
    pub const BLOCK: u8 = 0x01;
    pub const CHECKPOINT: u8 = 0x02;
    pub const Z: u8 = 0x03;
    pub const GAMMA: u8 = 0x04;
    pub const ALPHA: u8 = 0x05;
}

/// The most fields a checkpoint's blobs hold.
pub const MAX_BLOB_FIELDS: usize = (BLOBS_PER_CHECKPOINT * FIELDS_PER_BLOB) as usize;
const BLOB_FIELDS: usize = FIELDS_PER_BLOB as usize;

/// The checkpoint end marker: `CHECKPOINT_END_PREFIX`, then the number of the checkpoint's blob
/// fields, the marker included, in 32 bits.
pub fn checkpoint_end_marker(fields: u32) -> Fr {
    Fr::from_u128((CHECKPOINT_END_PREFIX << 32) | u128::from(fields))
}

/// A checkpoint's blob data as it is made, block by block, with its Keccak chain.
pub struct DataChain {
    fields: Vec<Fr>,
    block: Keccak256,
    /// The fields absorbed since the last block ended.
    open: usize,
    block_hashes: Vec<[u8; 32]>,
    block_ends: Vec<usize>,
}

impl Default for DataChain {
    fn default() -> Self {
        Self::new()
    }
}

fn block_hasher(previous: &[u8; 32]) -> Keccak256 {
    let mut hasher = Keccak256::new();
    hasher.update(&[tag::BLOCK]);
    hasher.update(previous);
    hasher
}

impl DataChain {
    pub fn new() -> DataChain {
        DataChain {
            fields: Vec::new(),
            block: block_hasher(&[0; 32]),
            open: 0,
            block_hashes: Vec::new(),
            block_ends: Vec::new(),
        }
    }

    /// Appends `fields` to the current block.
    pub fn absorb(&mut self, fields: &[Fr]) {
        // One update for all the fields: the block's hash starts with a one-byte tag, so each
        // field's bytes start off a lane boundary, which costs an update byte by byte at its ends.
        let bytes: Vec<u8> = fields.iter().flat_map(Fr::to_be_bytes).collect();
        self.block.update(&bytes);
        self.fields.extend_from_slice(fields);
        self.open += fields.len();
    }

    /// Ends the current block, and returns its chain value `h_b`.
    pub fn end_block(&mut self) -> [u8; 32] {
        let hash = core::mem::take(&mut self.block).finalize();
        self.block = block_hasher(&hash);
        self.block_hashes.push(hash);
        self.block_ends.push(self.fields.len());
        self.open = 0;
        hash
    }

    /// The fields so far.
    pub fn fields(&self) -> &[Fr] {
        &self.fields
    }

    /// Ends the checkpoint after its last block: appends the end marker and hashes the data.
    pub fn end_checkpoint(mut self) -> Result<CheckpointData, EpochError> {
        if self.open != 0 || self.block_hashes.is_empty() {
            return Err(EpochError::Input("a checkpoint's blob data does not end with a block"));
        }
        let count = self.fields.len() + 1;
        if count > MAX_BLOB_FIELDS {
            return Err(EpochError::Mismatch("a checkpoint's blob fields exceed its blobs"));
        }
        let marker = checkpoint_end_marker(count as u32);
        self.fields.push(marker);
        let mut hasher = Keccak256::new();
        hasher.update(&[tag::CHECKPOINT]);
        hasher.update(self.block_hashes.last().unwrap_or(&[0; 32]));
        hasher.update(&marker.to_be_bytes());
        Ok(CheckpointData {
            fields: self.fields,
            block_hashes: self.block_hashes,
            block_ends: self.block_ends,
            data_hash: hasher.finalize(),
        })
    }
}

/// A checkpoint's blob data, hashed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CheckpointData {
    /// The fields, the end marker included.
    pub fields: Vec<Fr>,
    /// Each block's chain value `h_b`.
    pub block_hashes: Vec<[u8; 32]>,
    /// The number of fields up to the end of each block.
    pub block_ends: Vec<usize>,
    /// `F`.
    pub data_hash: [u8; 32],
}

impl CheckpointData {
    /// The number of blobs the fields fill.
    pub fn blob_count(&self) -> usize {
        self.fields.len().div_ceil(BLOB_FIELDS)
    }

    /// The fields of each blob.
    pub fn blobs(&self) -> impl Iterator<Item = &[Fr]> {
        self.fields.chunks(BLOB_FIELDS)
    }
}

fn k31(hasher: Keccak256) -> Scalar {
    let hash = hasher.finalize();
    let mut bytes = [0u8; 31];
    bytes.copy_from_slice(&hash[..31]);
    Scalar::from_be_bytes_31(&bytes)
}

/// The challenges of a checkpoint whose data is `data` and whose blob commitments are
/// `commitments`, and the evaluations they are derived from.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Challenges {
    pub z: Scalar,
    /// Each blob's polynomial at `z`.
    pub ys: Vec<Scalar>,
    pub gamma: Scalar,
}

impl Challenges {
    /// `z`, the evaluations of the data's blobs at it, and `gamma`.
    pub fn new(
        data: &CheckpointData,
        commitments: &[G1],
        advisor: &dyn Advisor,
    ) -> Result<Challenges, EpochError> {
        if commitments.len() != data.blob_count() {
            return Err(EpochError::Input("a checkpoint's blob commitments are not one per blob"));
        }
        let mut hasher = Keccak256::new();
        hasher.update(&[tag::Z]);
        hasher.update(&data.data_hash);
        for c in commitments {
            hasher.update(&c.compress());
        }
        let z = k31(hasher);
        let point = BlobPoint::new(z, data.fields.len(), advisor)
            .ok_or(EpochError::Mismatch("a blob challenge that is a root of unity"))?;
        let ys: Vec<Scalar> = data.blobs().map(|blob| point.evaluate(blob)).collect();

        let mut hasher = Keccak256::new();
        hasher.update(&[tag::GAMMA]);
        hasher.update(&z.to_be_bytes());
        for y in &ys {
            hasher.update(&y.to_be_bytes());
        }
        Ok(Challenges { z, ys, gamma: k31(hasher) })
    }

    /// `Σ_l gamma^l y_l`.
    pub fn combined_y(&self) -> Scalar {
        let mut power = Scalar::ONE;
        let mut y = Scalar::ZERO;
        for y_l in &self.ys {
            y = y_l.mul_add(power, y);
            power *= self.gamma;
        }
        y
    }
}

/// The epoch's opening so far: `alpha` after the checkpoints folded in, and the terms of `D` and
/// `E`, which [`Accumulator::finish`] sums with one multi-scalar multiplication each, so that the
/// checkpoints share its doublings.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Accumulator {
    pub alpha: Scalar,
    /// `D`'s terms but `G`'s: each checkpoint's commitments, then its proof.
    d_points: Vec<G1>,
    d_scalars: Vec<Scalar>,
    /// `G`'s scalar in `D`, the sum of every checkpoint's.
    g_scalar: Scalar,
    /// `E`'s terms: each checkpoint's proof, times its `alpha`.
    proofs: Vec<G1>,
    alphas: Vec<Scalar>,
}

impl Accumulator {
    /// Folds in a checkpoint whose challenges are `challenges`, whose blob commitments are
    /// `commitments` and whose KZG proof is `proof`, and returns its `alpha`. `D` gains terms of
    /// the commitments, `G` and `Q`, and `E` a term of `Q`.
    pub fn fold(&mut self, challenges: &Challenges, commitments: &[G1], proof: &G1) -> Scalar {
        let mut hasher = Keccak256::new();
        hasher.update(&[tag::ALPHA]);
        hasher.update(&self.alpha.to_be_bytes());
        hasher.update(&challenges.gamma.to_be_bytes());
        hasher.update(&proof.compress());
        let alpha = k31(hasher);

        let mut power = alpha;
        for c in commitments {
            self.d_points.push(*c);
            self.d_scalars.push(power);
            power *= challenges.gamma;
        }
        self.g_scalar -= alpha * challenges.combined_y();
        self.d_points.push(*proof);
        self.d_scalars.push(alpha * challenges.z);
        self.proofs.push(*proof);
        self.alphas.push(alpha);
        self.alpha = alpha;
        alpha
    }

    /// `D` and `E`.
    pub fn finish(mut self, advisor: &dyn Advisor) -> (G1, G1) {
        self.d_points.push(G1::GENERATOR);
        self.d_scalars.push(self.g_scalar);
        let d = msm_unmerged(&self.d_points, &self.d_scalars, advisor);
        let e = msm_unmerged(&self.proofs, &self.alphas, advisor);
        (d, e)
    }
}

/// EIP-4844's versioned hash of a commitment: its SHA-256 with the first byte the version, 1.
pub fn versioned_hash(commitment: &G1) -> [u8; 32] {
    let mut hash = sha256(&commitment.compress());
    hash[0] = 0x01;
    hash
}

/// The SHA-256 of `bytes` with its last byte dropped, as a field: L1's `sha256ToField`.
pub fn sha256_to_field(bytes: &[u8]) -> Fr {
    let hash = sha256(bytes);
    let mut truncated = [0u8; 31];
    truncated.copy_from_slice(&hash[..31]);
    Fr::from_be_bytes_31(&truncated)
}

/// The checkpoint header's `blobs_hash`: [`sha256_to_field`] of the blobs' versioned hashes, which
/// L1 checks against the blobs of the transaction that proposes the checkpoint.
pub fn blobs_hash(commitments: &[G1]) -> Fr {
    let bytes: Vec<u8> = commitments.iter().flat_map(versioned_hash).collect();
    sha256_to_field(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use avm_sim_crypto::advice::InPlace;

    #[test]
    fn the_end_marker_is_the_protocols() {
        // `correct_checkpoint_end_marker` in checkpoint_blob_data.nr.
        let expected = Fr::from_u128(0x8c637443000004d2);
        assert_eq!(checkpoint_end_marker(1234), expected);
    }

    #[test]
    fn the_chain_hashes_each_block_after_the_previous() {
        let mut chain = DataChain::new();
        chain.absorb(&[Fr::from_u64(1), Fr::from_u64(2)]);
        let h1 = chain.end_block();
        chain.absorb(&[Fr::from_u64(3)]);
        let h2 = chain.end_block();
        let data = chain.end_checkpoint().expect("ends with a block");

        let concat = |parts: &[&[u8]]| parts.concat();
        let f = |v: u64| Fr::from_u64(v).to_be_bytes();
        let e1 = avm_sim_crypto::keccak256(&concat(&[&[tag::BLOCK], &[0; 32], &f(1), &f(2)]));
        let e2 = avm_sim_crypto::keccak256(&concat(&[&[tag::BLOCK], &e1, &f(3)]));
        assert_eq!((h1, h2), (e1, e2));
        let marker = checkpoint_end_marker(4);
        assert_eq!(data.fields.last(), Some(&marker));
        assert_eq!(
            data.data_hash,
            avm_sim_crypto::keccak256(&concat(&[&[tag::CHECKPOINT], &e2, &marker.to_be_bytes()]))
        );
        assert_eq!(data.blob_count(), 1);
    }

    #[test]
    fn fields_after_the_last_block_are_rejected() {
        let mut chain = DataChain::new();
        chain.absorb(&[Fr::ONE]);
        assert!(chain.end_checkpoint().is_err());
        assert!(DataChain::new().end_checkpoint().is_err());
    }

    #[test]
    fn commitments_must_be_one_per_blob() {
        let mut chain = DataChain::new();
        chain.absorb(&[Fr::ONE; 4096]);
        chain.end_block();
        let data = chain.end_checkpoint().expect("ends with a block");
        assert_eq!(data.blob_count(), 2);
        let one = [G1::GENERATOR];
        assert!(Challenges::new(&data, &one, &InPlace).is_err());
        assert!(Challenges::new(&data, &[G1::GENERATOR; 2], &InPlace).is_ok());
    }
}
