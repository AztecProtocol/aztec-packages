//! The host's side of the epoch program's blob opening (`aztec_epoch::blobs`): the blobs' KZG
//! commitments and proofs, made with c-kzg with Ethereum's trusted setup, and the check of the
//! program's `D` and `E` that L1's point-evaluation precompile makes.
//!
//! The program takes each checkpoint's commitments and its combined proof `Q` as hints: [`open`]
//! makes them for the blobs a checkpoint publishes, at the challenges the program derives, and
//! [`fixture_openings`] for each checkpoint of an epoch fixture, from the node's blob fields.

use std::path::Path;

use ark_ec::AffineRepr;
use ark_ff::{BigInteger, PrimeField};
use ark_serialize::CanonicalDeserialize;
use aztec_crypto::Fr;
use aztec_crypto::advice::InPlace;
use aztec_crypto::bls12_381::blob::FIELDS_PER_BLOB;
use aztec_crypto::bls12_381::{G1, Scalar};
use aztec_crypto::msm::msm;
use aztec_epoch::blobs::{Challenges, CheckpointData};
use c_kzg::{Blob, Bytes32, Bytes48, KzgSettings};

/// Ethereum's KZG settings.
fn settings() -> &'static KzgSettings {
    c_kzg::ethereum_kzg_settings(0)
}

/// Loads Ethereum's trusted setup now (it takes seconds), so that the first blob operation does
/// not pay for it.
pub fn preload() {
    settings();
}

/// What went wrong in the KZG library or with a point it returned.
#[derive(Debug)]
pub struct KzgError(pub String);

impl From<c_kzg::Error> for KzgError {
    fn from(e: c_kzg::Error) -> KzgError {
        KzgError(format!("{e:?}"))
    }
}

/// The blob whose first slots hold `fields`, 32 big-endian bytes each, and whose other slots are
/// zero.
pub fn blob(fields: &[Fr]) -> Result<Box<Blob>, KzgError> {
    if fields.len() > FIELDS_PER_BLOB {
        return Err(KzgError(format!("{} fields do not fit a blob", fields.len())));
    }
    let mut bytes = vec![0u8; FIELDS_PER_BLOB * 32];
    for (slot, f) in bytes.chunks_exact_mut(32).zip(fields) {
        slot.copy_from_slice(&f.to_be_bytes());
    }
    Ok(Box::new(Blob::from_bytes(&bytes)?))
}

/// The point of a 48-byte compressed encoding.
pub fn decompress(bytes: &[u8; 48]) -> Result<G1, KzgError> {
    let p = ark_bls12_381::G1Affine::deserialize_compressed(&bytes[..])
        .map_err(|e| KzgError(format!("a compressed point: {e}")))?;
    let Some((x, y)) = ark_ec_xy(&p) else { return Ok(G1::INFINITY) };
    G1::from_xy_bytes(&x, &y).ok_or_else(|| KzgError("a point off the curve".into()))
}

fn ark_ec_xy(p: &ark_bls12_381::G1Affine) -> Option<([u8; 48], [u8; 48])> {
    let (x, y) = p.xy()?;
    let bytes = |v: ark_bls12_381::Fq| -> [u8; 48] {
        let mut out = [0u8; 48];
        out.copy_from_slice(&v.into_bigint().to_bytes_be());
        out
    };
    Some((bytes(x), bytes(y)))
}

/// The commitment to the blob whose first slots hold `fields`.
pub fn commitment(fields: &[Fr]) -> Result<G1, KzgError> {
    let c = settings().blob_to_kzg_commitment(&*blob(fields)?)?;
    decompress(&c.to_bytes().into_inner())
}

/// The commitments to the blobs that `fields` fill, 4096 to a blob.
pub fn commitments(fields: &[Fr]) -> Result<Vec<G1>, KzgError> {
    fields.chunks(FIELDS_PER_BLOB).map(commitment).collect()
}

/// The KZG proof of the blob whose first slots hold `fields` at `z`, and the blob's polynomial at
/// `z`, as the library computes them.
pub fn proof(fields: &[Fr], z: &Scalar) -> Result<(G1, Scalar), KzgError> {
    let (proof, y) =
        settings().compute_kzg_proof(&*blob(fields)?, &Bytes32::new(z.to_be_bytes()))?;
    let y = Scalar::from_be_bytes_canonical(&y_bytes(&y))
        .ok_or_else(|| KzgError("an evaluation out of range".into()))?;
    Ok((decompress(&proof.to_bytes().into_inner())?, y))
}

fn y_bytes(y: &Bytes32) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(y.as_slice());
    out
}

/// A checkpoint's blob hints: its blobs' commitments, and the combined KZG proof `Q`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Opening {
    pub commitments: Vec<G1>,
    pub proof: G1,
}

/// The hints of a checkpoint whose published blobs hold `published`, for the program whose own
/// data for the checkpoint is `data`: the commitments to the published blobs, and
/// `Q = Σ_l gamma^l π_l`, where `π_l` is the KZG proof of published blob `l` at the program's `z`,
/// and `gamma` is the program's. When the published blobs hold the program's data, `Q` opens
/// the program's combined evaluation, and L1's check passes.
pub fn open(published: &[Fr], data: &CheckpointData) -> Result<Opening, KzgError> {
    let commitments = commitments(published)?;
    let challenges = Challenges::new(data, &commitments, &InPlace)
        .map_err(|e| KzgError(format!("the challenges: {e:?}")))?;
    let mut proofs = Vec::with_capacity(commitments.len());
    let mut powers = Vec::with_capacity(commitments.len());
    let mut power = Scalar::ONE;
    for blob in published.chunks(FIELDS_PER_BLOB) {
        proofs.push(proof(blob, &challenges.z)?.0);
        powers.push(power);
        power *= challenges.gamma;
    }
    Ok(Opening { commitments, proof: msm(&proofs, &powers, &InPlace) })
}

/// L1's check of the program's opening: the point-evaluation precompile on `(D, 0, 0, E)`, which
/// verifies `e(D, [1]_2) = e(E, [s]_2)`.
pub fn verify(d: &G1, e: &G1) -> Result<bool, KzgError> {
    let zero = Bytes32::new([0; 32]);
    Ok(settings().verify_kzg_proof(
        &Bytes48::new(d.compress()),
        &zero,
        &zero,
        &Bytes48::new(e.compress()),
    )?)
}

/// The hints of each checkpoint of the epoch fixture in `dir`: the commitments to the blobs the node
/// made of the checkpoint's blob fields, and the proofs at the challenges of the program, whose
/// blob data comes from running the fixture's transition natively.
pub fn fixture_openings(dir: &Path) -> Result<Vec<Opening>, String> {
    let loaded = aztec_epoch::fixture::load_with_report(dir)?;
    if !loaded.mismatches.is_empty() {
        return Err(loaded.mismatches.join("; "));
    }
    let published = aztec_epoch::fixture::node_blob_fields(dir)?;
    if published.len() != loaded.transition.blobs.len() {
        return Err("the fixture's checkpoints and the transition's differ".into());
    }
    loaded
        .transition
        .blobs
        .iter()
        .zip(&published)
        .map(|(data, published)| open(published, data).map_err(|e| e.0))
        .collect()
}

/// Writes `openings` as the fixture's `blobs.json`, which `aztec_epoch::fixture` reads: each
/// point as its affine coordinates, 48-byte big-endian hex strings, `(0, 0)` for the point at
/// infinity.
pub fn write_fixture_openings(dir: &Path, openings: &[Opening]) -> Result<(), String> {
    let point =
        |p: &G1| serde_json::json!({ "x": hex(&p.x.to_be_bytes()), "y": hex(&p.y.to_be_bytes()) });
    let checkpoints: Vec<_> = openings
        .iter()
        .map(|o| {
            serde_json::json!({
                "commitments": o.commitments.iter().map(point).collect::<Vec<_>>(),
                "proof": point(&o.proof),
            })
        })
        .collect();
    let json = serde_json::to_string_pretty(&serde_json::json!({ "checkpoints": checkpoints }))
        .map_err(|e| e.to_string())?;
    let path = dir.join(aztec_epoch::fixture::BLOBS_FILE);
    std::fs::write(&path, json + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

/// `bytes` as lowercase hex, with `0x`.
fn hex(bytes: &[u8]) -> String {
    let digits: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("0x{digits}")
}
