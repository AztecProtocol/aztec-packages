//! Inputs and runs of the programs that commit a digest: the Chonk verifier's
//! (`zisk/program/src/bin/chonk.rs`), the Keccak UltraHonk verifier's (`.../honk.rs`), the epoch
//! programs (`.../honk-epoch.rs` and `.../chonk-epoch.rs`) and the IPA check's (`.../ipa.rs`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, anyhow, bail};
use avm_guest::advice::InPlace;
use aztec_chonk::host::ArkworksPairing;
use aztec_epoch::Route;
use aztec_epoch::input::{EpochInput, Frame, FrameReader};
use aztec_epoch_chonk::ChonkEpoch;
use aztec_epoch_honk::HonkEpoch;

use crate::{
    GuestArgs, InputArgs, IpaArgs, outputs_match, parse_metrics, parse_report, read, run,
    write_zisk_input,
};

/// The program a batch is for.
#[derive(Clone, Copy)]
pub enum Verifier {
    Chonk,
    Honk,
    HonkEpoch,
    ChonkEpoch,
    Ipa,
    /// A ZisK proof of the blake3 key's `vadcop_final` stage (`zisk-final.rs`).
    ZiskFinal,
    /// A ZisK proof of the blake3 key's compressed stage (`zisk-final-compressed.rs`).
    ZiskFinalCompressed,
    Pilfflonk,
}

impl Verifier {
    /// The files of a proof's directory, in the order the program reads them.
    fn files(self) -> &'static [&'static str] {
        match self {
            Verifier::Chonk => &["vk", "proof"],
            Verifier::Honk => &["vk", "public_inputs", "proof"],
            Verifier::HonkEpoch | Verifier::ChonkEpoch | Verifier::Pilfflonk => &[],
            // The tx base proof, from which `load` extracts the claim and the IPA proof.
            Verifier::Ipa => &["proof"],
            Verifier::ZiskFinal | Verifier::ZiskFinalCompressed => &[],
        }
    }

    /// The start of the program's panic message on a rejected proof.
    fn rejection(self) -> &'static str {
        match self {
            Verifier::Chonk => "Chonk verification failed",
            Verifier::Honk => "Honk verification failed",
            Verifier::HonkEpoch | Verifier::ChonkEpoch => "epoch program failed",
            Verifier::Ipa => "IPA verification failed",
            Verifier::ZiskFinal | Verifier::ZiskFinalCompressed => "ZisK proof rejected",
            Verifier::Pilfflonk => "pilfflonk verification failed",
        }
    }

    /// What the batch's items are.
    fn unit(self) -> &'static str {
        match self {
            Verifier::Chonk | Verifier::Honk => "proof",
            Verifier::HonkEpoch | Verifier::ChonkEpoch => "transaction",
            Verifier::Ipa => "claim",
            Verifier::ZiskFinal | Verifier::ZiskFinalCompressed => "proof",
            Verifier::Pilfflonk => "proof",
        }
    }
}

/// A batch of proofs with their VKs (and public inputs), as bb writes them, or an epoch.
pub struct Batch {
    pub verifier: Verifier,
    pub name: String,
    /// Each proof's files, in [`Verifier::files`] order; for an epoch, its transactions' count.
    pub proofs: Vec<Vec<Vec<u8>>>,
    /// An epoch's input.
    pub epoch: Vec<Frame>,
    /// For the IPA check: the IPA proof of the claims' fold, if they are checked through it.
    pub folded_proof: Option<Vec<u8>>,
    /// For the IPA check through the fold: the slopes of its SRS MSM's bucket additions, if given.
    pub slopes: Option<Vec<u8>>,
}

/// The batch of `--chonk`, `--honk`, `--honk-epoch`, `--chonk-epoch` or `--ipa`, if one is given.
pub fn from_args(input: &InputArgs, ipa: &IpaArgs) -> Result<Option<Batch>> {
    if !input.chonk.is_empty() {
        load(Verifier::Chonk, &input.chonk).map(Some)
    } else if !input.honk.is_empty() {
        load(Verifier::Honk, &input.honk).map(Some)
    } else if let Some(fixture) = &input.honk_epoch {
        load_epoch(Verifier::HonkEpoch, fixture).map(Some)
    } else if let Some(fixture) = &input.chonk_epoch {
        load_epoch(Verifier::ChonkEpoch, fixture).map(Some)
    } else if let Some(proof) = &input.zisk_proof {
        load_zisk_proof(proof).map(Some)
    } else if let Some(path) = &input.pilfflonk_proof {
        load_pilfflonk(path).map(Some)
    } else if !input.ipa.is_empty() {
        let mut batch = load(Verifier::Ipa, &input.ipa)?;
        if ipa.fold {
            let (proof, slopes) = prove_folded(&batch, ipa.fold_threads, ipa.slopes)?;
            (batch.folded_proof, batch.slopes) = (Some(proof), slopes);
        }
        Ok(Some(batch))
    } else {
        Ok(None)
    }
}

/// The ZisK proof file `path`, as the guests of `zisk-final` and `zisk-final-compressed` read it:
/// the flat layout without the seed trailer. The program is that of the proof's stage.
pub fn load_zisk_proof(path: &Path) -> Result<Batch> {
    let bytes = read(path)?;
    let saved = zisk_verifier::decode_saved(&bytes)
        .map_err(|e| anyhow!("{}: not a flat ZisK proof: {e}", path.display()))?;
    let flat = match saved.random_seed {
        Some(_) => &bytes[..bytes.len() - (zisk_verifier::SEED_LEN_WORDS + 1) * 8],
        None => &bytes[..],
    };
    let verifier =
        if saved.proof.compressed { Verifier::ZiskFinalCompressed } else { Verifier::ZiskFinal };
    let stage = if saved.proof.compressed { "compressed" } else { "vadcop_final" };
    let name = format!(
        "{} ({} stage, {} hash, {} publics, {} proof words)",
        path.display(),
        stage,
        saved.proof.hash,
        saved.proof.public_values.len(),
        saved.proof.proof.len()
    );
    Ok(Batch {
        verifier,
        name,
        proofs: vec![vec![flat.to_vec()]],
        epoch: Vec::new(),
        folded_proof: None,
        slopes: None,
    })
}

/// The epoch of the fixture directory `fixture`, for the epoch program `verifier`.
pub fn load_epoch(verifier: Verifier, fixture: &Path) -> Result<Batch> {
    fn txs<R: Route>(frames: &[Frame]) -> Result<usize> {
        let input = EpochInput::<R>::read(&mut FrameReader::new(frames))
            .map_err(|e| anyhow!("bad epoch input: {e:?}"))?;
        Ok(input.txs.len())
    }
    let (epoch, txs) = match verifier {
        Verifier::HonkEpoch => {
            let frames = aztec_epoch_honk::fixture::load(fixture).map_err(|e| anyhow!(e))?;
            let txs = txs::<HonkEpoch>(&frames)?;
            (frames, txs)
        }
        Verifier::ChonkEpoch => {
            let frames = aztec_epoch_chonk::fixture::load(fixture).map_err(|e| anyhow!(e))?;
            let txs = txs::<ChonkEpoch>(&frames)?;
            (frames, txs)
        }
        _ => bail!("not an epoch program"),
    };
    let name = format!("{} ({txs} transactions)", fixture.display());
    Ok(Batch {
        verifier,
        name,
        proofs: vec![Vec::new(); txs],
        epoch,
        folded_proof: None,
        slopes: None,
    })
}

/// The pilfflonk proof of the JSON file `path`, as the release's sample
/// (`blake3_pilfflonk.json`): the program's key, its public values and the proof, then the host's
/// witness for the pairing check's final exponentiation, which the program reads in this order.
pub fn load_pilfflonk(path: &Path) -> Result<Batch> {
    let json: serde_json::Value = serde_json::from_slice(&read(path)?)
        .with_context(|| format!("cannot parse {}", path.display()))?;
    let field = |key: &str| -> Result<Vec<u8>> {
        let text = json[key].as_str().with_context(|| format!("no {key} in {}", path.display()))?;
        hex::decode(text.trim_start_matches("0x")).with_context(|| format!("bad {key}"))
    };
    let root_c = field("rootCVadcopFinal")?;
    if root_c != zisk_pilfflonk_verifier::ROOT_C_VADCOP_FINAL {
        bail!("{} is not for the release's final aggregation key", path.display());
    }
    let (program_vk, public_values, proof) =
        (field("programVK")?, field("publicValues")?, field("proofBytes")?);
    let witness = match <&[u8; 32]>::try_from(program_vk.as_slice()) {
        Ok(vk) => zisk_pilfflonk_verifier::host_pairing::proof_witness(vk, &public_values, &proof),
        Err(_) => vec![0; 384],
    };
    let files = vec![program_vk, public_values, proof, witness];
    Ok(Batch {
        verifier: Verifier::Pilfflonk,
        name: path.display().to_string(),
        proofs: vec![files],
        epoch: Vec::new(),
        folded_proof: None,
        slopes: None,
    })
}

/// The vectors of `dirs`, each with the verifier's files; for the IPA check, each with its tx base
/// proof's claim and IPA proof, as the program reads them.
pub fn load(verifier: Verifier, dirs: &[PathBuf]) -> Result<Batch> {
    let proofs = dirs
        .iter()
        .map(|dir| {
            let files = verifier.files().iter().map(|f| read(&dir.join(f)));
            match verifier {
                Verifier::Ipa => files
                    .map(|proof| {
                        aztec_ipa::encode_tx_base_proof(&proof?)
                            .map_err(|e| anyhow!("{}: {e:?}", dir.display()))
                    })
                    .collect(),
                _ => files.collect(),
            }
        })
        .collect::<Result<Vec<Vec<_>>>>()?;
    let given: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
    let name = format!("{} ({} proofs)", given.join(" "), proofs.len());
    Ok(Batch { verifier, name, proofs, epoch: Vec::new(), folded_proof: None, slopes: None })
}

/// The IPA proof of the fold of an IPA batch's claims, and with `slopes` the slopes of the folded
/// claim's SRS MSM, encoded as the program reads them; prints the time each took.
fn prove_folded(batch: &Batch, threads: usize, slopes: bool) -> Result<(Vec<u8>, Option<Vec<u8>>)> {
    let decoded = batch
        .proofs
        .iter()
        .map(|files| aztec_ipa::decode(&files[0]))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| anyhow!("a claim does not decode: {e:?}"))?;
    let claims: Vec<_> = decoded.iter().map(|(claim, proof)| (*claim, proof.as_slice())).collect();
    let start = Instant::now();
    let proof = aztec_ipa::prover::prove_folded(&claims, threads)
        .map_err(|e| anyhow!("the claims do not fold: {e:?}"))?;
    println!(
        "folded claim's IPA proof: {:.0} ms on {threads} threads",
        start.elapsed().as_secs_f64() * 1e3
    );
    let slopes = if slopes {
        let start = Instant::now();
        let slopes = aztec_ipa::prover::folded_slopes(&claims, &proof)
            .map_err(|e| anyhow!("the fold does not verify: {e:?}"))?;
        println!(
            "slopes: {} recorded in {:.0} ms",
            slopes.len(),
            start.elapsed().as_secs_f64() * 1e3
        );
        Some(slopes.iter().flatten().flat_map(|w| w.to_le_bytes()).collect())
    } else {
        None
    };
    Ok((aztec_ipa::encode_proof(&proof), slopes))
}

/// Writes the program's input: the number of proofs as 8 little-endian bytes, then each proof's
/// files, and for the IPA check the IPA proof of the claims' fold, empty if they are not checked
/// through it, then its SRS MSM's slopes, empty if not given; or an epoch's frames.
pub fn write_input(batch: &Batch, work_dir: &Path) -> Result<PathBuf> {
    let count = (batch.proofs.len() as u64).to_le_bytes();
    let epoch: Vec<Vec<u8>> = batch.epoch.iter().map(Frame::to_bytes).collect();
    let mut frames: Vec<&[u8]> = Vec::new();
    if let Verifier::HonkEpoch | Verifier::ChonkEpoch = batch.verifier {
        frames.extend(epoch.iter().map(Vec::as_slice));
    } else if let Verifier::ZiskFinal | Verifier::ZiskFinalCompressed = batch.verifier {
        frames.push(&batch.proofs[0][0]);
    } else if let Verifier::Pilfflonk = batch.verifier {
        frames.extend(batch.proofs[0].iter().map(Vec::as_slice));
    } else {
        frames.push(&count);
        for files in &batch.proofs {
            frames.extend(files.iter().map(Vec::as_slice));
        }
        if let Verifier::Ipa = batch.verifier {
            frames.push(batch.folded_proof.as_deref().unwrap_or_default());
            frames.push(batch.slopes.as_deref().unwrap_or_default());
        }
    }
    std::fs::create_dir_all(work_dir)
        .with_context(|| format!("cannot create {}", work_dir.display()))?;
    let path = work_dir.join("input.bin");
    write_zisk_input(&path, &frames)?;
    Ok(path)
}

/// The public output the program commits (a digest, or for the pilfflonk verifier the program key
/// and the digest of the public values), from a native run, or the native verifier's error; and
/// that run's time in milliseconds.
pub fn native_digest(batch: &Batch) -> (Result<Vec<u8>>, f64) {
    let pairing = ArkworksPairing::new();
    let start = Instant::now();
    let digest: Result<Vec<u8>, String> = match batch.verifier {
        Verifier::Chonk => {
            let encoded: Vec<(&[u8], &[u8])> =
                batch.proofs.iter().map(|f| (f[0].as_slice(), f[1].as_slice())).collect();
            let oracle = aztec_chonk::PROGRAM_ORACLE;
            aztec_chonk::batch::verify_encoded(&encoded, oracle, &pairing, &InPlace)
                .map(|d| d.to_vec())
                .map_err(|e| format!("{e:?}"))
        }
        Verifier::Honk => {
            let encoded: Vec<(&[u8], &[u8], &[u8])> = batch
                .proofs
                .iter()
                .map(|f| (f[0].as_slice(), f[1].as_slice(), f[2].as_slice()))
                .collect();
            aztec_honk::batch::verify_encoded(&encoded, &pairing, &InPlace)
                .map(|d| d.to_vec())
                .map_err(|e| format!("{e:?}"))
        }
        Verifier::HonkEpoch => HonkEpoch::compiled_in()
            .and_then(|route| {
                aztec_epoch::run_frames(
                    &mut FrameReader::new(&batch.epoch),
                    &route,
                    &pairing,
                    &InPlace,
                )
            })
            .map(|d| d.to_vec())
            .map_err(|e| format!("{e:?}")),
        Verifier::ChonkEpoch => ChonkEpoch::compiled_in()
            .and_then(|route| {
                aztec_epoch::run_frames(
                    &mut FrameReader::new(&batch.epoch),
                    &route,
                    &pairing,
                    &InPlace,
                )
            })
            .map(|d| d.to_vec())
            .map_err(|e| format!("{e:?}")),
        Verifier::ZiskFinal | Verifier::ZiskFinalCompressed => {
            let proof = &batch.proofs[0][0];
            zisk_verifier::decode_saved(proof)
                .map_err(|e| format!("{e}"))
                .and_then(|saved| {
                    if saved.proof.hash != "blake3" {
                        return Err(format!("a {} proof, not blake3", saved.proof.hash));
                    }
                    zisk_verifier::verify_saved(proof, None).map_err(|e| format!("{e}"))
                })
                .map(|verified| {
                    let mut digest = [0u8; 32];
                    for (chunk, word) in digest.chunks_exact_mut(8).zip(verified.program_vk) {
                        chunk.copy_from_slice(&word.to_le_bytes());
                    }
                    digest.to_vec()
                })
        }
        Verifier::Ipa => {
            let encoded: Vec<&[u8]> = batch.proofs.iter().map(|f| f[0].as_slice()).collect();
            match &batch.folded_proof {
                Some(proof) => aztec_ipa::verify_encoded_folded(&encoded, proof, &InPlace),
                None => aztec_ipa::verify_encoded(&encoded, &InPlace),
            }
            .map(|d| d.to_vec())
            .map_err(|e| format!("{e:?}"))
        }
        Verifier::Pilfflonk => {
            let [vk, public_values, proof, _witness] = batch.proofs[0].as_slice() else {
                unreachable!("a pilfflonk batch has four files")
            };
            let pairing = zisk_pilfflonk_verifier::host::ArkworksPairing::new();
            match <&[u8; 32]>::try_from(vk.as_slice()) {
                Ok(vk) => zisk_pilfflonk_verifier::verify_program(
                    vk,
                    public_values,
                    proof,
                    &pairing,
                    &InPlace,
                )
                .map(|()| [vk.as_slice(), &aztec_crypto::sha256(public_values)].concat())
                .map_err(|e| format!("{e:?}")),
                Err(_) => Err("the program key is not 32 bytes".to_string()),
            }
        }
    };
    let digest = digest.map_err(|e| anyhow!("the native verifier rejects the batch: {e}"));
    (digest, start.elapsed().as_secs_f64() * 1e3)
}

/// Executes the program on the batch in ziskemu, prints its cost and compares its public output
/// with the native digest; returns the input file and whether they are equal. A batch the native
/// verifier rejects must make the program fail; that is the expected outcome then. With `stats`,
/// the cost is ziskemu's statistics (steps, precompile counts, free calls and its cost estimate);
/// without, its metrics (steps and the emulation time), which it emulates about twice as fast.
pub fn execute(batch: &Batch, guest: &GuestArgs, stats: bool) -> Result<(PathBuf, bool)> {
    let input_file = write_input(batch, &guest.work_dir)?;
    let (digest, native_ms) = native_digest(batch);
    let digest = match digest {
        Ok(digest) => digest,
        Err(rejection) => {
            println!("input: {}", batch.name);
            println!("{rejection}");
            let output = Command::new("ziskemu")
                .arg("-e")
                .arg(&guest.elf)
                .arg("-i")
                .arg(&input_file)
                .output()
                .context("cannot run ziskemu")?;
            let stdout = String::from_utf8_lossy(&output.stdout);
            let panic = stdout
                .lines()
                .chain(String::from_utf8_lossy(&output.stderr).lines())
                .find(|l| l.contains(batch.verifier.rejection()))
                .map(str::to_string);
            println!(
                "ziskemu: {} ({})",
                if output.status.success() { "ACCEPTED" } else { "rejected" },
                panic.as_deref().unwrap_or("no panic message")
            );
            return Ok((input_file, !output.status.success()));
        }
    };
    let outputs_file = guest.work_dir.join("outputs.bin");
    let start = Instant::now();
    let printed = run(Command::new("ziskemu")
        .arg("-e")
        .arg(&guest.elf)
        .arg("-i")
        .arg(&input_file)
        .arg(if stats { "-X" } else { "-m" })
        .arg("-o")
        .arg(&outputs_file))?;
    let wall_ms = start.elapsed().as_secs_f64() * 1e3;
    let report = if stats { parse_report(&printed)? } else { parse_metrics(&printed)? };
    let matched = outputs_match(&read(&outputs_file)?, &digest);
    let proofs = batch.proofs.len() as u64;
    println!("input: {}", batch.name);
    let run = if stats { "ziskemu with statistics" } else { "ziskemu" };
    println!("native verifier: {native_ms:.1} ms; {run}: {wall_ms:.0} ms");
    println!(
        "steps: {} ({} per {})",
        report.steps,
        report.steps / proofs.max(1),
        batch.verifier.unit()
    );
    if stats {
        let precompiles: Vec<String> =
            report.precompiles.iter().map(|(name, n)| format!("{name} {n}")).collect();
        println!("precompiled opcodes: {}", precompiles.join(", "));
        println!("free calls: {}", report.fcalls);
        println!("ZisK cost: {} variable, {} total", report.variable_cost, report.total_cost);
    } else {
        println!("emulation: {:.0} ms", report.emulation_ms);
    }
    if matched {
        println!("public output: equal to the native digest");
    } else {
        println!("public output: DIFFERS from the native digest");
    }
    if report.steps == 0 {
        bail!("no steps");
    }
    Ok((input_file, matched))
}
