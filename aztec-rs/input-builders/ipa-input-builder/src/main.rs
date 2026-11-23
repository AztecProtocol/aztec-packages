//! Makes the input of the IPA check's guest (`zisk/program/src/bin/ipa.rs`): the number of claims,
//! then the IPA claim and IPA proof of each tx base proof, then the IPA proof of the claims' fold and
//! the slopes of its SRS MSM's bucket additions, each empty when not given.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::{Result, anyhow};
use aztec_crypto::advice::InPlace;
use clap::Parser;
use input_builder_common::{OutputArgs, counted_files, names, run};

#[derive(Parser)]
#[command(name = "ipa-input-builder", about = "Makes the input of the IPA check's guest program")]
struct Cli {
    /// Tx base proofs, each a directory with the `proof` (as for the Keccak UltraHonk verifier),
    /// whose IPA claims and IPA proofs the program checks: one alone, several as one batch.
    #[arg(long = "ipa", num_args = 1.., required = true)]
    ipa: Vec<PathBuf>,
    /// Check the claims through their fold (`aztec_ipa::verify_folded`): the builder folds them,
    /// proves the folded claim and puts its IPA proof in the input, which the program checks.
    /// Without it, several claims are checked as one combination (`aztec_ipa::verify_combined`).
    #[arg(long = "ipa-fold")]
    fold: bool,
    /// The threads of the folded claim's prover; by default one for each CPU available.
    #[arg(long = "ipa-fold-threads")]
    fold_threads: Option<usize>,
    /// With --ipa-fold: also records the slopes of the SRS MSM's bucket additions
    /// (`aztec_ipa::prover::folded_slopes`), whose additions in the program then take them instead
    /// of inverses.
    #[arg(long = "ipa-slopes", requires = "fold")]
    slopes: bool,
    #[command(flatten)]
    output: OutputArgs,
}

/// The IPA proof of the fold of the claims, and with `slopes` the slopes of the folded claim's SRS
/// MSM, encoded as the program reads them; prints the time each took.
fn prove_folded(
    claims: &[Vec<u8>],
    threads: usize,
    slopes: bool,
) -> Result<(Vec<u8>, Option<Vec<u8>>)> {
    let decoded = claims
        .iter()
        .map(|claim| aztec_ipa::decode(claim))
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

fn build(cli: &Cli) -> Result<()> {
    let proofs = counted_files(&cli.ipa, &["proof"])?;
    let claims = proofs[1..]
        .iter()
        .zip(&cli.ipa)
        .map(|(proof, dir)| {
            aztec_ipa::encode_tx_base_proof(proof).map_err(|e| anyhow!("{}: {e:?}", dir.display()))
        })
        .collect::<Result<Vec<_>>>()?;
    let (folded_proof, slopes) = if cli.fold {
        let (proof, slopes) = prove_folded(
            &claims,
            cli.fold_threads
                .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get())),
            cli.slopes,
        )?;
        (Some(proof), slopes)
    } else {
        (None, None)
    };
    let count = proofs[0].as_slice();
    let mut frames: Vec<&[u8]> = vec![count];
    frames.extend(claims.iter().map(Vec::as_slice));
    frames.push(folded_proof.as_deref().unwrap_or_default());
    frames.push(slopes.as_deref().unwrap_or_default());
    let name = format!("{} ({} claims)", names(&cli.ipa), claims.len());
    cli.output.write(&name, &frames, || {
        let encoded: Vec<&[u8]> = claims.iter().map(Vec::as_slice).collect();
        match &folded_proof {
            Some(proof) => aztec_ipa::verify_encoded_folded(&encoded, proof, &InPlace),
            None => aztec_ipa::verify_encoded(&encoded, &InPlace),
        }
        .map(|digest| digest.to_vec())
        .map_err(|e| anyhow!("{e:?}"))
    })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    run(|| build(&cli))
}
