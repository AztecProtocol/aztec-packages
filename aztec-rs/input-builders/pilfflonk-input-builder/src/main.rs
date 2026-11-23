//! Makes the input of the pilfflonk verifier's guest (`zisk/program/src/bin/pilfflonk.rs`): the
//! program's key, the public values and the proof of a ZisK pilfflonk proof, then the host's witness
//! for the pairing check's final exponentiation, which the guest only checks.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::Parser;
use input_builder_common::{OutputArgs, read, run};
use zisk_pilfflonk_verifier::host::ArkworksPairing;

#[derive(Parser)]
#[command(
    name = "pilfflonk-input-builder",
    about = "Makes the input of the pilfflonk verifier's guest program"
)]
struct Cli {
    /// A JSON file of ZisK's pilfflonk proof, as the release's sample
    /// `l1-contracts/test/vendor/zisk/blake3_pilfflonk.json` (hex strings `programVK`,
    /// `publicValues` and `proofBytes`, and `rootCVadcopFinal`, which must be the release's).
    #[arg(long = "pilfflonk-proof")]
    pilfflonk_proof: PathBuf,
    #[command(flatten)]
    output: OutputArgs,
}

fn build(cli: &Cli) -> Result<()> {
    let path = &cli.pilfflonk_proof;
    let json: serde_json::Value = serde_json::from_slice(&read(path)?)
        .with_context(|| format!("cannot parse {}", path.display()))?;
    let field = |key: &str| -> Result<Vec<u8>> {
        let text = json[key].as_str().with_context(|| format!("no {key} in {}", path.display()))?;
        hex::decode(text.trim_start_matches("0x")).with_context(|| format!("bad {key}"))
    };
    if field("rootCVadcopFinal")? != zisk_pilfflonk_verifier::ROOT_C_VADCOP_FINAL {
        bail!("{} is not for the release's final aggregation key", path.display());
    }
    let (program_vk, public_values, proof) =
        (field("programVK")?, field("publicValues")?, field("proofBytes")?);
    let witness = match <&[u8; 32]>::try_from(program_vk.as_slice()) {
        Ok(vk) => zisk_pilfflonk_verifier::host_pairing::proof_witness(vk, &public_values, &proof),
        Err(_) => vec![0; 384],
    };
    let frames: [&[u8]; 4] = [&program_vk, &public_values, &proof, &witness];
    cli.output.write(&path.display().to_string(), &frames, || {
        let vk = <&[u8; 32]>::try_from(program_vk.as_slice())
            .map_err(|_| anyhow::anyhow!("the program key is not 32 bytes"))?;
        zisk_pilfflonk_verifier::verify_program(
            vk,
            &public_values,
            &proof,
            &ArkworksPairing::new(),
            &aztec_crypto::advice::InPlace,
        )
        .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        Ok([vk.as_slice(), &aztec_crypto::sha256(&public_values)].concat())
    })
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    run(|| build(&cli))
}
