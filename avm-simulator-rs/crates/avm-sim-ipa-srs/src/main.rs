//! `avm-sim-ipa-srs <bb's grumpkin_g1_v2.flat.dat> <output directory>`: writes the Grumpkin SRS
//! data that `avm-sim-ipa` compiles in (`scripts/gen_ipa_srs.sh` runs it).
//!
//! The IPA uses the first 2^15 points of bb's Grumpkin SRS file: 64 bytes per point, `x` then `y`,
//! big-endian. bb pins the file by chunks of exactly that many points; the SHA-256 of the first is
//! [`CHUNK_SHA256`] (`GRUMPKIN_G1_CHUNK_HASHES[0]` in
//! `barretenberg/cpp/src/barretenberg/srs/factories/grumpkin_crs_data.hpp`). This tool checks it,
//! checks that every point is on the curve, and writes into the output directory:
//!
//! - `table.bin`: for each point `P` in the order of the file, its multiples `2^(WINDOW·j)·P` for
//!   `j < TABLE_WINDOWS`, in order of `j`, each as `x` then `y`, each coordinate as four
//!   little-endian 64-bit limbs, little-endian: the layout of `avm_sim_crypto::Point`. With signed
//!   digits of `WINDOW` bits, every digit of the MSM's scalars then adds a table entry to a bucket
//!   without doublings (see `avm-sim-ipa`'s `msm`);
//! - `manifest`: what was written ([`manifest`]), last, so that an interrupted run leaves no valid
//!   directory. `avm-sim-ipa`'s build script compares it with the manifest it expects.
//!
//! The output depends only on the file's first chunk, so it is the same on every machine.

use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use ark_ec::{AffineRepr, CurveGroup};
use ark_ff::{AdditiveGroup, BigInteger, PrimeField};
use avm_sim_crypto::{Fr, Point, sha256};

/// The number of SRS points the IPA uses, `2^15`.
const POINTS: usize = 1 << 15;
/// The bytes of one point in bb's file and in the table.
const POINT_BYTES: usize = 64;
/// The bits of the MSM's digits: the table's entries are `2^WINDOW` apart.
const WINDOW: usize = 16;
/// The multiples of each point in the table (`avm-sim-ipa`'s `TABLE_WINDOWS`).
const TABLE_WINDOWS: usize = 8;

/// The SHA-256 of the first `2^15` points of bb's file.
const CHUNK_SHA256: [u8; 32] = [
    0x72, 0xb8, 0xcd, 0xad, 0x9d, 0xa8, 0x2b, 0x66, 0x69, 0x87, 0xe5, 0xfe, 0x6f, 0x5a, 0x08, 0x04,
    0xe3, 0xa9, 0xb5, 0xba, 0x75, 0x0a, 0xa5, 0xd4, 0x51, 0xb5, 0x14, 0x44, 0x2f, 0xe1, 0x57, 0xb2,
];

/// The manifest of the output. `avm-sim-ipa`'s build script expects exactly this text: change the
/// format line whenever the output changes in another way.
fn manifest() -> String {
    let hash: String = CHUNK_SHA256.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "avm-sim-ipa-srs format 2\nsource sha256 {hash}\npoints {POINTS}\nwindow {WINDOW}\n\
         table windows {TABLE_WINDOWS}\n"
    )
}

/// The points of the file's first chunk, checked.
fn read_points(path: &Path) -> Result<Vec<Point>> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let chunk = bytes
        .get(..POINTS * POINT_BYTES)
        .with_context(|| format!("{} has fewer than {POINTS} points", path.display()))?;
    ensure!(
        sha256(chunk) == CHUNK_SHA256,
        "the first {POINTS} points of {} are not bb's: their SHA-256 differs from \
         GRUMPKIN_G1_CHUNK_HASHES[0]",
        path.display()
    );
    let (points, _) = chunk.as_chunks::<POINT_BYTES>();
    points
        .iter()
        .enumerate()
        .map(|(i, bytes)| {
            let (x, y) = bytes.split_at(32);
            let coordinate = |b: &[u8]| {
                b.try_into().ok().and_then(Fr::from_be_bytes_canonical).context("not canonical")
            };
            let point = Point::new(coordinate(x)?, coordinate(y)?);
            if point.is_infinity() || !point.is_on_curve() {
                bail!("point {i} is not a finite point of the curve");
            }
            Ok(point)
        })
        .collect()
}

fn to_ark(p: &Point) -> ark_grumpkin::Projective {
    let coordinate = |v: Fr| ark_grumpkin::Fq::from_be_bytes_mod_order(&v.to_be_bytes());
    ark_grumpkin::Affine::new(coordinate(p.x), coordinate(p.y)).into_group()
}

fn from_ark(p: &ark_grumpkin::Affine) -> Result<Point> {
    let (x, y) = p.xy().context("a multiple of an SRS point is the point at infinity")?;
    let coordinate = |v: ark_grumpkin::Fq| {
        let bytes: [u8; 32] = v
            .into_bigint()
            .to_bytes_be()
            .try_into()
            .map_err(|_| anyhow::anyhow!("not 32 bytes"))?;
        Fr::from_be_bytes_canonical(&bytes).context("not canonical")
    };
    Ok(Point::new(coordinate(x)?, coordinate(y)?))
}

/// The table: for each point, its multiples `2^(WINDOW·j)·P` for `j < TABLE_WINDOWS`.
fn table(points: &[Point]) -> Result<Vec<Point>> {
    let mut multiples: Vec<ark_grumpkin::Projective> = points.iter().map(to_ark).collect();
    let mut table = vec![Point::INFINITY; points.len() * TABLE_WINDOWS];
    for j in 0..TABLE_WINDOWS {
        if j > 0 {
            for m in &mut multiples {
                for _ in 0..WINDOW {
                    m.double_in_place();
                }
            }
        }
        let affine = ark_grumpkin::Projective::normalize_batch(&multiples);
        for (i, p) in affine.iter().enumerate() {
            table[i * TABLE_WINDOWS + j] = from_ark(p)?;
        }
    }
    Ok(table)
}

/// Points as `table.bin` holds them.
fn points_bytes(points: &[Point]) -> Vec<u8> {
    let mut out = Vec::with_capacity(points.len() * POINT_BYTES);
    for p in points {
        for limb in p.x.to_canonical_limbs().into_iter().chain(p.y.to_canonical_limbs()) {
            out.extend_from_slice(&limb.to_le_bytes());
        }
    }
    out
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::write(path, bytes).with_context(|| format!("cannot write {}", path.display()))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, source, out] = args.as_slice() else {
        bail!("usage: avm-sim-ipa-srs <grumpkin_g1_v2.flat.dat> <output directory>");
    };
    let out = Path::new(out);
    let manifest_path = out.join("manifest");
    if std::fs::read_to_string(&manifest_path).is_ok_and(|m| m == manifest()) {
        println!("{} is up to date", out.display());
        return Ok(());
    }
    let points = read_points(Path::new(source))?;
    let table = table(&points)?;
    std::fs::create_dir_all(out).with_context(|| format!("cannot create {}", out.display()))?;
    let _ = std::fs::remove_file(&manifest_path);
    let _ = std::fs::remove_file(out.join("points.bin"));
    write(&out.join("table.bin"), &points_bytes(&table))?;
    write(&manifest_path, manifest().as_bytes())?;
    println!(
        "wrote {} points' tables of {TABLE_WINDOWS} multiples to {}",
        points.len(),
        out.display()
    );
    Ok(())
}
