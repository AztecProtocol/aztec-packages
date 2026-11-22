//! The test vectors of the blobs' opening for the node's blob library, which computes `D` and `E`
//! as the epoch program does (`avm_sim_epoch::blobs`): the file [`PATH`], written by
//! `avm-sim epoch blob-vectors`.
//!
//! Each case is a range of checkpoints from `alpha = 0`. For each checkpoint it holds its blocks'
//! blob fields, every value the opening derives from them (the chain values `h_b`, the end marker,
//! `F`, `z`, the evaluations `y_l`, `gamma`, `alpha`), the commitments `C_l` and the combined proof
//! `Q` that the host makes for blobs holding the checkpoint's data ([`open`]), and the range's `D`
//! and `E`, which L1's point-evaluation precompile accepts.

use std::path::Path;

use avm_sim_crypto::Fr;
use avm_sim_crypto::advice::InPlace;
use avm_sim_crypto::bls12_381::{G1, Scalar};
use avm_sim_epoch::blobs::{Accumulator, Challenges, DataChain};
use serde_json::{Value, json};

use crate::{hex, open, verify};

/// The vector file, relative to the repository's root.
pub const PATH: &str = "labs/yarn-project/blob-lib/fixtures/epoch_blob_opening.json";

const DESCRIPTION: &str = "Test vectors of the epoch program's blob opening \
(avm-simulator-rs/crates/avm-sim-epoch/src/blobs.rs), written by `avm-sim epoch blob-vectors \
testdata/epoch -o ../labs/yarn-project/blob-lib/fixtures/epoch_blob_opening.json` in \
avm-simulator-rs; do not edit by hand. Each case is a range of checkpoints whose opening starts \
from alpha = 0. For each checkpoint: its blocks' blob fields in order, without the checkpoint end \
marker; the SHA-256 chain value h_b after each block (blockHashes); the end marker; F; the KZG \
commitments C_l to its blobs; z; each blob's evaluation y_l at z (ys); gamma; the combined KZG \
proof Q; and alpha. Then the range's D and E, which the point-evaluation precompile accepts as \
(D, 0, 0, E). Points are 48-byte compressed G1 points; z, ys, gamma and alpha are 32-byte \
big-endian scalars; fields and chain values are 32 bytes. A block is either an array of its \
fields or {\"count\": N, \"seed\": S}, which stands for the N fields S+1, S+2, ..., S+N. The first \
case is the committed epoch fixture (avm-simulator-rs/testdata/epoch); the others are synthetic.";

/// A block's blob fields.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Block {
    Fields(Vec<Fr>),
    /// The `count` fields `seed + 1, seed + 2, ..., seed + count`.
    Synthetic {
        count: u64,
        seed: u64,
    },
}

impl Block {
    pub fn fields(&self) -> Vec<Fr> {
        match self {
            Block::Fields(fields) => fields.clone(),
            Block::Synthetic { count, seed } => {
                (1..=*count).map(|i| Fr::from_u64(seed + i)).collect()
            }
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Block::Fields(fields) => fields.iter().map(|f| hex(&f.to_be_bytes())).collect(),
            Block::Synthetic { count, seed } => json!({ "count": count, "seed": seed }),
        }
    }
}

/// A case: a range of checkpoints, each a list of blocks.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Case {
    pub name: String,
    pub checkpoints: Vec<Vec<Block>>,
}

/// A synthetic checkpoint's blocks, as `(count, seed)`.
type Synthetic = &'static [(u64, u64)];

/// The synthetic cases.
const SYNTHETIC: &[(&str, &[Synthetic])] = &[
    (
        "one checkpoint of three blobs, whose first block ends in its second blob",
        &[&[(4000, 0), (4000, 10_000), (300, 20_000)]],
    ),
    (
        "one checkpoint of five blocks in one blob",
        &[&[(30, 0), (50, 100), (1, 200), (7, 300), (100, 400)]],
    ),
    (
        "an epoch of four checkpoints, the second of three blobs",
        &[
            &[(30, 0), (50, 100)],
            &[(4000, 1_000), (4000, 10_000), (300, 20_000)],
            &[(7, 30_000)],
            &[(200, 40_000)],
        ],
    ),
    (
        "two checkpoints whose data ends at the last slot of a blob: of one blob, then of two",
        &[&[(4095, 0)], &[(5000, 10_000), (3191, 20_000)]],
    ),
];

/// The cases: the epoch fixture in `fixture`, then the synthetic ones.
pub fn cases(fixture: &Path) -> Result<Vec<Case>, String> {
    let mut cases = vec![Case {
        name: "the committed epoch fixture".into(),
        checkpoints: fixture_blocks(fixture)?,
    }];
    cases.extend(SYNTHETIC.iter().map(|(name, checkpoints)| {
        Case {
            name: (*name).into(),
            checkpoints: checkpoints
                .iter()
                .map(|blocks| {
                    blocks.iter().map(|&(count, seed)| Block::Synthetic { count, seed }).collect()
                })
                .collect(),
        }
    }));
    Ok(cases)
}

/// Each checkpoint's blocks' blob fields of the epoch fixture in `dir`, as the program builds
/// them; they must be the node's.
fn fixture_blocks(dir: &Path) -> Result<Vec<Vec<Block>>, String> {
    let loaded = avm_sim_epoch::fixture::load_with_report(dir)?;
    if !loaded.mismatches.is_empty() {
        return Err(loaded.mismatches.join("; "));
    }
    let blocks = loaded
        .transition
        .blobs
        .iter()
        .map(|data| {
            let mut start = 0;
            data.block_ends
                .iter()
                .map(|&end| {
                    let block = Block::Fields(data.fields[start..end].to_vec());
                    start = end;
                    block
                })
                .collect()
        })
        .collect();
    Ok(blocks)
}

/// A checkpoint's values in a case.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CheckpointValues {
    pub block_hashes: Vec<[u8; 32]>,
    pub end_marker: Fr,
    pub data_hash: [u8; 32],
    pub commitments: Vec<G1>,
    pub z: Scalar,
    pub ys: Vec<Scalar>,
    pub gamma: Scalar,
    pub q: G1,
    pub alpha: Scalar,
}

/// A case's values.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CaseValues {
    pub checkpoints: Vec<CheckpointValues>,
    pub d: G1,
    pub e: G1,
}

/// The values of `case`, computed with the program's functions and the host's commitments and
/// proofs. Fails if L1's check would reject its `D` and `E`.
pub fn compute(case: &Case) -> Result<CaseValues, String> {
    let mut acc = Accumulator::default();
    let mut checkpoints = Vec::with_capacity(case.checkpoints.len());
    for blocks in &case.checkpoints {
        let mut chain = DataChain::new();
        for block in blocks {
            chain.absorb(&block.fields());
            chain.end_block();
        }
        let data = chain.end_checkpoint().map_err(|e| format!("{}: {e:?}", case.name))?;
        let opening = open(&data.fields, &data).map_err(|e| format!("{}: {}", case.name, e.0))?;
        let challenges = Challenges::new(&data, &opening.commitments, &InPlace)
            .map_err(|e| format!("{}: {e:?}", case.name))?;
        let alpha = acc.fold(&challenges, &opening.commitments, &opening.proof);
        checkpoints.push(CheckpointValues {
            end_marker: *data.fields.last().ok_or("a checkpoint without fields")?,
            block_hashes: data.block_hashes,
            data_hash: data.data_hash,
            commitments: opening.commitments,
            z: challenges.z,
            ys: challenges.ys,
            gamma: challenges.gamma,
            q: opening.proof,
            alpha,
        });
    }
    let (d, e) = acc.finish(&InPlace);
    if !verify(&d, &e).map_err(|e| e.0)? {
        return Err(format!("{}: L1's check rejects D and E", case.name));
    }
    Ok(CaseValues { checkpoints, d, e })
}

/// The vector file's contents for `cases`.
pub fn file(cases: &[Case]) -> Result<String, String> {
    let point = |p: &G1| hex(&p.compress());
    let scalar = |s: &Scalar| hex(&s.to_be_bytes());
    let cases = cases
        .iter()
        .map(|case| {
            let values = compute(case)?;
            let checkpoints: Vec<Value> = case
                .checkpoints
                .iter()
                .zip(&values.checkpoints)
                .map(|(blocks, v)| {
                    json!({
                        "blocks": blocks.iter().map(Block::to_json).collect::<Vec<_>>(),
                        "blockHashes": v.block_hashes.iter().map(|h| hex(h)).collect::<Vec<_>>(),
                        "endMarker": hex(&v.end_marker.to_be_bytes()),
                        "f": hex(&v.data_hash),
                        "commitments": v.commitments.iter().map(point).collect::<Vec<_>>(),
                        "z": scalar(&v.z),
                        "ys": v.ys.iter().map(scalar).collect::<Vec<_>>(),
                        "gamma": scalar(&v.gamma),
                        "q": point(&v.q),
                        "alpha": scalar(&v.alpha),
                    })
                })
                .collect();
            Ok(json!({
                "name": case.name,
                "checkpoints": checkpoints,
                "d": point(&values.d),
                "e": point(&values.e),
            }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let json = json!({ "description": DESCRIPTION, "cases": cases });
    Ok(serde_json::to_string_pretty(&json).map_err(|e| e.to_string())? + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_synthetic_block_counts_from_its_seed_plus_one() {
        let block = Block::Synthetic { count: 3, seed: 10 };
        assert_eq!(block.fields(), [11, 12, 13].map(Fr::from_u64));
        assert_eq!(block.to_json(), json!({ "count": 3, "seed": 10 }));
    }

    #[test]
    fn the_synthetic_cases_have_the_shapes_they_are_named_for() {
        let blob_counts = |checkpoints: &[Synthetic]| -> Vec<(u64, u64)> {
            checkpoints
                .iter()
                .map(|blocks| {
                    let fields = blocks.iter().map(|(count, _)| count).sum::<u64>() + 1;
                    (fields.div_ceil(4096), fields % 4096)
                })
                .collect()
        };
        let shapes: Vec<_> = SYNTHETIC.iter().map(|(_, c)| blob_counts(c)).collect();
        assert_eq!(shapes[0], [(3, 8301 % 4096)]);
        assert_eq!(shapes[1], [(1, 189)]);
        assert_eq!(shapes[2], [(1, 81), (3, 8301 % 4096), (1, 8), (1, 201)]);
        assert_eq!(shapes[3], [(1, 0), (2, 0)]);
    }
}
