//! Verification of a ZisK pilfflonk proof on the host: what `cargo-zisk-dev export-solidity-calldata`
//! writes, checked against the program key of a VK file, as L1's verifier checks it.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use aztec_crypto::advice::InPlace;
use clap::Args;
use zisk_pilfflonk_verifier::host::ArkworksPairing;
use zisk_pilfflonk_verifier::{
    PROOF_BYTES, PUBLIC_VALUES_BYTES, ROOT_C_VADCOP_FINAL, verify_program,
};

use crate::PUBLIC_OUTPUT_BYTES;

const DIGEST_BYTES: usize = 32;

#[derive(Args)]
pub struct VerifyArgs {
    /// The VK file of the program's ELF (`vkey -o`).
    #[arg(long)]
    vk: PathBuf,
    /// The JSON `cargo-zisk-dev export-solidity-calldata` wrote from the proof file.
    #[arg(long)]
    calldata: PathBuf,
    /// Where to write `proof` (the bytes L1's verifier takes) and `digest` (the 32 bytes the
    /// program committed).
    #[arg(long = "out-dir")]
    out_dir: PathBuf,
}

fn field(json: &serde_json::Value, path: &Path, key: &str) -> Result<Vec<u8>> {
    let text = json[key]
        .as_str()
        .with_context(|| format!("{} has no string \"{key}\"", path.display()))?;
    hex::decode(text.strip_prefix("0x").unwrap_or(text))
        .with_context(|| format!("\"{key}\" of {} is not hex", path.display()))
}

fn load(path: &Path) -> Result<serde_json::Value> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("{} is not JSON", path.display()))
}

/// The digest of the public values ZisK's Solidity verifier takes: each public output is a 32-bit
/// word of the guest's output in 8 little-endian bytes (the inverse of `solidity_public_values`
/// in `keys.rs`), and the output after the digest must be zero.
fn digest_of(public_values: &[u8]) -> Result<[u8; DIGEST_BYTES]> {
    if public_values.len() != PUBLIC_VALUES_BYTES {
        bail!("{} bytes of public values, not {PUBLIC_VALUES_BYTES}", public_values.len());
    }
    let mut outputs = Vec::with_capacity(PUBLIC_OUTPUT_BYTES);
    for word in public_values.chunks_exact(8) {
        if word[4..].iter().any(|b| *b != 0) {
            bail!("a public value is wider than 32 bits");
        }
        outputs.extend_from_slice(&word[..4]);
    }
    if outputs[DIGEST_BYTES..].iter().any(|b| *b != 0) {
        bail!("the program wrote non-zero output after its digest");
    }
    Ok(outputs[..DIGEST_BYTES].try_into().expect("32 bytes"))
}

/// Checks the proof in `calldata` against the program key in `vk` and the release's aggregation
/// key, and writes `proof` and `digest` to `out_dir`. Returns the digest.
fn verify_files(vk: &Path, calldata: &Path, out_dir: &Path) -> Result<[u8; DIGEST_BYTES]> {
    let (vk_json, calldata_json) = (load(vk)?, load(calldata)?);
    let program_vk = field(&calldata_json, calldata, "programVK")?;
    if program_vk != field(&vk_json, vk, "programVK")? {
        bail!("the proof is of another program: its programVK differs from {}'s", vk.display());
    }
    for (json, path) in [(&vk_json, vk), (&calldata_json, calldata)] {
        if field(json, path, "rootCVadcopFinal")? != ROOT_C_VADCOP_FINAL {
            bail!("rootCVadcopFinal of {} is not the release's", path.display());
        }
    }
    let public_values = field(&calldata_json, calldata, "publicValues")?;
    let proof = field(&calldata_json, calldata, "proofBytes")?;
    if proof.len() != PROOF_BYTES {
        bail!("{} bytes of proof, not {PROOF_BYTES}", proof.len());
    }
    let program_vk: [u8; 32] =
        program_vk.try_into().map_err(|_| anyhow::anyhow!("programVK is not 32 bytes"))?;
    verify_program(&program_vk, &public_values, &proof, &ArkworksPairing::new(), &InPlace)
        .map_err(|e| anyhow::anyhow!("the proof does not verify: {e:?}"))?;
    let digest = digest_of(&public_values)?;

    std::fs::create_dir_all(out_dir)
        .with_context(|| format!("cannot create {}", out_dir.display()))?;
    for (name, bytes) in [("proof", &proof[..]), ("digest", &digest[..])] {
        let path = out_dir.join(name);
        std::fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))?;
    }
    Ok(digest)
}

/// Verifies the proof and writes what L1 takes and the digest.
pub fn verify(args: &VerifyArgs) -> Result<bool> {
    let start = Instant::now();
    let digest = verify_files(&args.vk, &args.calldata, &args.out_dir)?;
    println!(
        "verified in {:.3}s, digest: 0x{}",
        start.elapsed().as_secs_f64(),
        hex::encode(digest)
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../l1-contracts/test/fixtures/zisk_epoch_pilfflonk.json"
    );

    /// A scratch directory holding the VK file made from the fixture's keys, and the fixture's JSON
    /// with `edit` applied.
    fn scratch(
        name: &str,
        edit: impl FnOnce(&mut serde_json::Value),
    ) -> (PathBuf, PathBuf, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("aztec-zisk-verify-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = load(Path::new(FIXTURE)).unwrap();
        let vk = serde_json::json!({
            "programVK": fixture["programVK"],
            "rootCVadcopFinal": fixture["rootCVadcopFinal"],
        });
        std::fs::write(dir.join("vk.json"), vk.to_string()).unwrap();
        let mut calldata = fixture;
        edit(&mut calldata);
        std::fs::write(dir.join("calldata.json"), calldata.to_string()).unwrap();
        (dir.join("vk.json"), dir.join("calldata.json"), dir.join("out"))
    }

    #[test]
    fn the_epoch_fixture_verifies_and_yields_its_digest() {
        let (vk, calldata, out) = scratch("ok", |_| {});
        let start = Instant::now();
        let digest = verify_files(&vk, &calldata, &out).unwrap();
        eprintln!("verify_files on the epoch fixture: {:?}", start.elapsed());
        let fixture = load(Path::new(FIXTURE)).unwrap();
        assert_eq!(digest.to_vec(), field(&fixture, Path::new(FIXTURE), "digest").unwrap());
        assert_eq!(std::fs::read(out.join("digest")).unwrap(), digest);
        assert_eq!(
            std::fs::read(out.join("proof")).unwrap(),
            field(&fixture, Path::new(FIXTURE), "proofBytes").unwrap()
        );
    }

    #[test]
    fn a_changed_proof_byte_fails() {
        let (vk, calldata, out) = scratch("proof", |json| {
            let mut proof = field(json, Path::new(FIXTURE), "proofBytes").unwrap();
            proof[100] ^= 1;
            json["proofBytes"] = format!("0x{}", hex::encode(proof)).into();
        });
        let err = verify_files(&vk, &calldata, &out).unwrap_err().to_string();
        assert!(err.contains("does not verify"), "{err}");
        assert!(!out.join("proof").exists());
    }

    #[test]
    fn another_program_key_fails() {
        let (vk, calldata, out) = scratch("vk", |json| {
            json["programVK"] = format!("0x{}", hex::encode([7u8; 32])).into();
        });
        let err = verify_files(&vk, &calldata, &out).unwrap_err().to_string();
        assert!(err.contains("another program"), "{err}");
    }

    #[test]
    fn the_digest_is_the_first_32_output_bytes() {
        let mut values = vec![0u8; PUBLIC_VALUES_BYTES];
        for i in 0..8 {
            values[8 * i] = i as u8 + 1;
        }
        assert_eq!(&digest_of(&values).unwrap()[..4], &[1, 0, 0, 0]);
        values[8 * 8] = 1;
        assert!(digest_of(&values).is_err());
    }
}
