//! The keys ZisK's Solidity verifier takes for a program, derived without proving: the program's
//! key from its ROM setup, the key of the release's final aggregation circuit from the proving
//! key, and a program's public values on an input from an emulator run.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Args;

use crate::{GuestArgs, PUBLIC_OUTPUT_BYTES, check_outputs, emulate, read};

/// The hash family of the pilfflonk verifier contract L1 uses (`l1-contracts/src/vendor/zisk`).
const HASH_FAMILY: &str = "blake3";

#[derive(Args)]
pub struct VkeyArgs {
    #[command(flatten)]
    guest: GuestArgs,
    /// ZisK's proving key; `~/.zisk/provingKey` by default.
    #[arg(long = "proving-key")]
    proving_key: Option<PathBuf>,
    /// The guest's input, a ZisK input file as the program's input builder writes it: also
    /// executes the guest on it in ZisK's emulator, and reports the public values it commits.
    #[arg(long)]
    input: Option<PathBuf>,
    /// With --input: the public output the guest must commit (see `execute --expected-output`).
    #[arg(long = "expected-output", requires = "input")]
    expected_output: Option<PathBuf>,
    /// Writes the keys as JSON (`programVK`, `rootCVadcopFinal`), and with --input also the public
    /// values and the digest they are for.
    #[arg(short = 'o', long = "output")]
    output: Option<PathBuf>,
}

fn hex(bytes: &[u8]) -> String {
    let digits: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("0x{digits}")
}

/// A verifying key as ZisK's Solidity verifier takes it: its four 64-bit words big-endian. ZisK
/// writes them little-endian in its `*.verkey.bin` files.
fn verkey_to_solidity(path: &Path) -> Result<[u8; 32]> {
    let bytes = read(path)?;
    if bytes.len() != 32 {
        bail!("{} has {} bytes, not 32", path.display(), bytes.len());
    }
    let mut key = [0u8; 32];
    for (word, le) in key.chunks_exact_mut(8).zip(bytes.chunks_exact(8)) {
        let value = u64::from_le_bytes(le.try_into().expect("8 bytes"));
        word.copy_from_slice(&value.to_be_bytes());
    }
    Ok(key)
}

/// The program key of the ELF `elf`: the root of its ROM's Merkle tree, which ZisK's ROM setup
/// (`cargo-zisk-dev program-setup`, the setup `cargo-zisk prove` runs first) writes to
/// `<blake3 of the ELF>_<pilout>_<rows>_<hash family>_<blowup>_<arity>.verkey.bin`. The setup runs
/// in `dir`, not in ZisK's cache.
fn program_vk(elf: &Path, proving_key: &Path, dir: &Path) -> Result<[u8; 32]> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).with_context(|| format!("cannot remove {}", dir.display()))?;
    }
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let output = Command::new("cargo-zisk-dev")
        .arg("program-setup")
        .arg("-e")
        .arg(elf)
        .arg("-k")
        .arg(proving_key)
        .arg("-o")
        .arg(dir)
        .output()
        .context("cannot run cargo-zisk-dev program-setup")?;
    let verkeys: Vec<PathBuf> = std::fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .filter(|p| p.to_string_lossy().ends_with(".verkey.bin"))
        .collect();
    let [verkey] = verkeys.as_slice() else {
        bail!(
            "cargo-zisk-dev program-setup wrote {} verkey files ({}):\n{}{}",
            verkeys.len(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    };
    // The setup goes on to build the assembly emulator, which the key does not depend on and which
    // needs libgmp to link.
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        eprintln!(
            "note: cargo-zisk-dev program-setup failed after writing the ROM's key ({}): {}",
            output.status,
            stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("")
        );
    }
    let name = verkey.file_name().and_then(|n| n.to_str()).context("verkey file name")?;
    let fields: Vec<&str> = name.trim_end_matches(".verkey.bin").split('_').collect();
    let [elf_hash, _, _, family, _, _] = fields.as_slice() else {
        bail!("unexpected verkey file name {name}");
    };
    if *family != HASH_FAMILY {
        bail!(
            "the proving key's hash family is {family}, not the verifier contract's {HASH_FAMILY}"
        );
    }
    println!("ELF: {} (blake3 {elf_hash})", elf.display());
    let key = verkey_to_solidity(verkey)?;
    std::fs::remove_dir_all(dir).with_context(|| format!("cannot remove {}", dir.display()))?;
    Ok(key)
}

/// ZisK's public values as its Solidity verifier takes them: each of the 64 public outputs, 32-bit
/// words in `outputs` as ziskemu writes them, as 8 little-endian bytes.
fn solidity_public_values(outputs: &[u8]) -> Result<Vec<u8>> {
    if outputs.len() != PUBLIC_OUTPUT_BYTES {
        bail!("{} bytes of public outputs, not {PUBLIC_OUTPUT_BYTES}", outputs.len());
    }
    Ok(outputs.chunks_exact(4).flat_map(|word| [word, &[0; 4]].concat()).collect())
}

/// Prints, or writes, the program key of the guest and the aggregation key of the proving key; with
/// an input, executes the guest on it and also prints, or writes, the public values it commits.
pub fn vkey(args: &VkeyArgs) -> Result<bool> {
    let proving_key = match &args.proving_key {
        Some(path) => path.clone(),
        None => PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?)
            .join(".zisk/provingKey"),
    };
    let program_vk =
        program_vk(&args.guest.elf, &proving_key, &args.guest.work_dir.join("program-setup"))?;
    let root_c =
        verkey_to_solidity(&proving_key.join("zisk/vadcop_final/vadcop_final.verkey.bin"))?;
    println!("programVK: {}", hex(&program_vk));
    println!("rootCVadcopFinal: {}", hex(&root_c));

    let Some(input) = &args.input else {
        if let Some(path) = &args.output {
            let json = format!(
                "{{\n  \"programVK\": \"{}\",\n  \"rootCVadcopFinal\": \"{}\"\n}}\n",
                hex(&program_vk),
                hex(&root_c)
            );
            std::fs::write(path, json)
                .with_context(|| format!("cannot write {}", path.display()))?;
            println!("written to {}", path.display());
        }
        return Ok(true);
    };
    let emulation = emulate(&args.guest, input, false)?;
    let outputs = emulation.outputs;
    if check_outputs(args.expected_output.as_deref(), &outputs)? == Some(false) {
        println!("public output: DIFFERS from the expected output");
        return Ok(false);
    }
    let digest = &outputs[..32];
    let public_values = solidity_public_values(&outputs)?;
    println!("digest: {}", hex(digest));
    println!("publicValues: {}", hex(&public_values));

    if let Some(path) = &args.output {
        let json = format!(
            "{{\n  \"digest\": \"{}\",\n  \"programVK\": \"{}\",\n  \"rootCVadcopFinal\": \"{}\",\n  \
             \"publicValues\": \"{}\"\n}}\n",
            hex(digest),
            hex(&program_vk),
            hex(&root_c),
            hex(&public_values)
        );
        std::fs::write(path, json).with_context(|| format!("cannot write {}", path.display()))?;
        println!("written to {}", path.display());
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_values_are_the_outputs_as_little_endian_64_bit_words() {
        let mut outputs = vec![0u8; PUBLIC_OUTPUT_BYTES];
        outputs[..8].copy_from_slice(&[0x64, 0xe9, 0x02, 0x00, 0xdd, 0xcc, 0xbb, 0xaa]);
        let values = solidity_public_values(&outputs).unwrap();
        assert_eq!(values.len(), 512);
        assert_eq!(&values[..8], &0x0002_e964u64.to_le_bytes());
        assert_eq!(&values[8..16], &0xaabb_ccddu64.to_le_bytes());
        assert!(values[16..].iter().all(|b| *b == 0));
    }
}
